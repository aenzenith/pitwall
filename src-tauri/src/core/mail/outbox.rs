//! The outbox: a message the user sends waits 10 s in memory (the undo strip), then goes on a
//! thread of its own. A nonce whose send began is never sent again in this run; "send now" while it
//! goes does nothing; undo takes back only what still waits (or failed). A quit while a message
//! waits puts it into its account's Drafts instead, and never sends it: an entry stays until its
//! APPEND succeeded, and one that couldn't be parked is said so (`Core::mail_outbox_park`) and
//! kept as failed, never sent by itself.
//!
//! A message keeps its Message-ID from the moment it is handed in (`MailDraft::message_id`): a
//! send that failed where the server may have taken it (`Problem::Timeout`) goes again, when the
//! user sends it again, as the same message.

use super::*;
use crate::mail::compose::{Attachment, Outgoing};

/// How long a message waits before it goes.
pub(super) const WAIT_MS: u64 = 10_000;
/// A quit waits this long at most for what waited to reach the Drafts.
pub(super) const QUIT_MOST: Duration = Duration::from_secs(10);
/// The page's "park now" (a quit held for it) waits this long at most.
const PARK_MOST: Duration = Duration::from_secs(20);
/// A sent message stays in the list this long, for the strip to say so.
const SENT_KEPT_MS: u64 = 60_000;
/// A parking thread connects within this long.
const PARK_CONNECT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplyTo {
    pub id: String,
    #[serde(default)]
    pub all: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftFile {
    pub token: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub size: usize,
}

/// What the composer holds (`docs/MAIL.md` §5). In memory only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MailDraft {
    pub nonce: String,
    pub account: String,
    #[serde(default)]
    pub to: Vec<Addr>,
    #[serde(default)]
    pub cc: Vec<Addr>,
    #[serde(default)]
    pub bcc: Vec<Addr>,
    #[serde(default)]
    pub subject: String,
    #[serde(default)]
    pub markdown: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply: Option<ReplyTo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forward: Option<String>,
    #[serde(default)]
    pub attachments: Vec<DraftFile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draft_id: Option<String>,
    /// The Message-ID it is sent under, given by the core as it is handed in (`mail_send`) and
    /// handed back with it by an undo or a failed send, so that a new try is the same message.
    /// One that isn't a bare Message-ID, or one already sent in this run, is replaced.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_id: Option<String>,
    /// The thread its server draft answered (In-Reply-To, References), carried for a draft
    /// opened again whose original isn't held here, so that the reply stays in its thread.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub in_reply_to: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub references: Vec<String>,
    /// "Gönder ve arşivle": once it went, the conversation it answers is archived.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub archive: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum OutState {
    Waiting,
    Sending,
    Sent,
    Failed,
}

/// An outbox entry as the windows see it: its subject, never its text or recipients.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutboxView {
    pub nonce: String,
    pub account: String,
    pub subject: String,
    /// When it goes (ms).
    pub at: u64,
    pub state: OutState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<Problem>,
    /// Sent and its conversation archived: what takes the archive back (`Core::mail_undo`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub undo: Option<String>,
}

/// A message that couldn't be put into its Drafts (`mail_outbox_park`): it stays in the outbox.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ParkFailure {
    pub nonce: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<Problem>,
}

struct Item {
    draft: MailDraft,
    at: u64,
    state: OutState,
    problem: Option<Problem>,
    ended: Option<u64>,
    /// On its way into the Drafts: neither sent, taken back nor parked again meanwhile.
    parking: bool,
    undo: Option<String>,
}

impl Item {
    fn view(&self) -> OutboxView {
        OutboxView { nonce: self.draft.nonce.clone(), account: self.draft.account.clone(), subject: self.draft.subject.clone(), at: self.at, state: self.state, problem: self.problem, undo: self.undo.clone() }
    }

    fn waits(&self) -> bool {
        self.state == OutState::Waiting && !self.parking
    }
}

/// The outbox's state, apart from how a message is sent: every rule of the double send is here.
#[derive(Default)]
pub(super) struct Outbox {
    items: Vec<Item>,
    /// The nonces whose send began in this run, failed ones taken out: never sent again.
    began: HashSet<String>,
    /// The Message-IDs sent in this run: never given to another message.
    sent_ids: HashSet<String>,
    /// How each park ended, by nonce (cleared as a new park of it begins).
    parks: HashMap<String, Result<(), Problem>>,
}

impl Outbox {
    /// A message to send at `at`. The same nonce while it waits is the one that waits; one whose
    /// send began or went is refused; one that failed waits again.
    pub(super) fn put(&mut self, draft: MailDraft, at: u64) -> Result<OutboxView, Problem> {
        if self.began.contains(&draft.nonce) {
            return Err(Problem::Refused);
        }
        if let Some(item) = self.items.iter().find(|item| item.draft.nonce == draft.nonce && item.state == OutState::Waiting) {
            return Ok(item.view());
        }
        self.items.retain(|item| item.draft.nonce != draft.nonce);
        let item = Item { draft, at, state: OutState::Waiting, problem: None, ended: None, parking: false, undo: None };
        let view = item.view();
        self.items.push(item);
        Ok(view)
    }

    /// A sent message's conversation archived: its undo, shown on its strip.
    pub(super) fn set_undo(&mut self, nonce: &str, undo: String) {
        if let Some(item) = self.items.iter_mut().find(|item| item.draft.nonce == nonce && item.state == OutState::Sent) {
            item.undo = Some(undo);
        }
    }

    /// Whether a Message-ID went out in this run.
    pub(super) fn was_sent(&self, message_id: &str) -> bool {
        self.sent_ids.contains(message_id)
    }

    /// "Send now": what waits goes at once, its draft handed back to be sent. Anything else
    /// stays as it is and nothing is handed back.
    pub(super) fn now(&mut self, nonce: &str, now: u64) -> Result<(OutboxView, Option<MailDraft>), Problem> {
        let item = self.items.iter_mut().find(|item| item.draft.nonce == nonce).ok_or(Problem::NotFound)?;
        if !item.waits() {
            return Ok((item.view(), None));
        }
        item.state = OutState::Sending;
        item.at = now;
        self.began.insert(nonce.to_string());
        Ok((item.view(), Some(item.draft.clone())))
    }

    /// "Geri al": a message that still waits (or failed) comes back to the composer. One whose
    /// send began, or that is on its way into the Drafts, is refused.
    pub(super) fn undo(&mut self, nonce: &str) -> Result<MailDraft, Problem> {
        let at = self.items.iter().position(|item| item.draft.nonce == nonce).ok_or(Problem::NotFound)?;
        let item = &self.items[at];
        if item.parking || !matches!(item.state, OutState::Waiting | OutState::Failed) {
            return Err(Problem::Busy);
        }
        Ok(self.items.remove(at).draft)
    }

    /// What is due at `now`, marked as going and handed back to be sent.
    pub(super) fn due(&mut self, now: u64) -> Vec<MailDraft> {
        self.items.retain(|item| !(item.state == OutState::Sent && item.ended.is_some_and(|ended| now.saturating_sub(ended) > SENT_KEPT_MS)));
        let mut due = Vec::new();
        for item in self.items.iter_mut().filter(|item| item.waits() && item.at <= now) {
            item.state = OutState::Sending;
            self.began.insert(item.draft.nonce.clone());
            due.push(item.draft.clone());
        }
        due
    }

    /// How a send ended. A failure waits for the composer, its nonce free to be sent again.
    pub(super) fn ended(&mut self, nonce: &str, came: Result<(), Problem>, now: u64) {
        let Some(item) = self.items.iter_mut().find(|item| item.draft.nonce == nonce && item.state == OutState::Sending) else {
            return;
        };
        item.ended = Some(now);
        match came {
            Ok(()) => {
                item.state = OutState::Sent;
                if let Some(id) = &item.draft.message_id {
                    self.sent_ids.insert(id.clone());
                }
            }
            Err(problem) => {
                item.state = OutState::Failed;
                item.problem = Some(problem);
                self.began.remove(nonce);
            }
        }
    }

    /// A quit (or Posta, or the account, switched off): what still waits, and what failed (to be
    /// sent or parked) and would otherwise end with the app, is marked as going into the Drafts,
    /// never to be sent meanwhile, and handed back to be parked. It stays until `park_ended`.
    /// `account`: only that account's.
    pub(super) fn park_begin(&mut self, account: Option<&str>) -> Vec<MailDraft> {
        self.park_begin_where(|item| account.is_none_or(|account| item.draft.account == account))
    }

    /// The same, of `nonces` alone: those that were on their way to their server as a quit began
    /// and failed meanwhile.
    pub(super) fn park_begin_of(&mut self, nonces: &[String]) -> Vec<MailDraft> {
        self.park_begin_where(|item| nonces.contains(&item.draft.nonce))
    }

    fn park_begin_where(&mut self, of: impl Fn(&Item) -> bool) -> Vec<MailDraft> {
        let begun: Vec<MailDraft> = self
            .items
            .iter_mut()
            .filter(|item| !item.parking && matches!(item.state, OutState::Waiting | OutState::Failed) && of(item))
            .map(|item| {
                item.parking = true;
                item.draft.clone()
            })
            .collect();
        for draft in &begun {
            self.parks.remove(&draft.nonce);
        }
        begun
    }

    /// The nonces on their way to their server now (`account`: only that account's).
    pub(super) fn going(&self, account: Option<&str>) -> Vec<String> {
        self.items.iter().filter(|item| item.state == OutState::Sending && account.is_none_or(|account| item.draft.account == account)).map(|item| item.draft.nonce.clone()).collect()
    }

    /// The nonces on their way into the Drafts (`account`: only that account's), those an earlier
    /// park left going too.
    pub(super) fn parking(&self, account: Option<&str>) -> Vec<String> {
        self.items.iter().filter(|item| item.parking && account.is_none_or(|account| item.draft.account == account)).map(|item| item.draft.nonce.clone()).collect()
    }

    /// How the park of `nonce` ended; none while it goes.
    pub(super) fn park_outcome(&self, nonce: &str) -> Option<Result<(), Problem>> {
        if self.items.iter().any(|item| item.draft.nonce == nonce && item.parking) {
            return None;
        }
        self.parks.get(nonce).copied()
    }

    /// The picked files the entries still name (a sent one's no longer), and the mail a forward's
    /// were taken from (`forward_key`): kept while they wait.
    pub(super) fn tokens(&self) -> HashSet<String> {
        self.items.iter().filter(|item| item.state != OutState::Sent).flat_map(|item| item.draft.attachments.iter().map(|file| file.token.clone()).chain(item.draft.forward.clone())).collect()
    }

    /// How a park ended: in the Drafts, the entry goes; else it stays, failed with its reason,
    /// never sent by itself (the user takes it back to the composer).
    pub(super) fn park_ended(&mut self, nonce: &str, came: Result<(), Problem>, now: u64) {
        let Some(at) = self.items.iter().position(|item| item.draft.nonce == nonce && item.parking) else {
            return;
        };
        self.parks.insert(nonce.to_string(), came);
        match came {
            Ok(()) => {
                self.items.remove(at);
            }
            Err(problem) => {
                let item = &mut self.items[at];
                item.parking = false;
                item.state = OutState::Failed;
                item.problem = Some(problem);
                item.ended = Some(now);
            }
        }
    }

    /// What still waits, or failed, is dropped, never sent nor parked (`account`: only that
    /// account's). What goes or is on its way into the Drafts stays.
    pub(super) fn drop_waiting(&mut self, account: Option<&str>) -> Vec<MailDraft> {
        let (dropped, kept): (Vec<Item>, Vec<Item>) = std::mem::take(&mut self.items)
            .into_iter()
            .partition(|item| !item.parking && matches!(item.state, OutState::Waiting | OutState::Failed) && account.is_none_or(|account| item.draft.account == account));
        self.items = kept;
        dropped.into_iter().map(|item| item.draft).collect()
    }

    pub(super) fn view(&self) -> Vec<OutboxView> {
        self.items.iter().map(Item::view).collect()
    }

    /// Waiting or going.
    pub(super) fn sending(&self) -> usize {
        self.items.iter().filter(|item| matches!(item.state, OutState::Waiting | OutState::Sending)).count()
    }
}

/// A message of an account a parking thread reaches on a connection of its own: the one a forward
/// carries the attachments of, or the draft it came from in another account.
pub(super) struct Source {
    account: MailAccount,
    /// The access token in memory, while it holds.
    cached: Option<Access>,
    id: ItemId,
}

/// A message to put into the Drafts with nothing of the core: what a quit hands a thread.
pub(super) struct Parked {
    pub account: MailAccount,
    /// The access token in memory, while it holds.
    cached: Option<Access>,
    pub draft: MailDraft,
    attachments: Vec<Attachment>,
    forward: Option<Source>,
    /// The draft it came from, kept in another account.
    old: Option<Source>,
    in_reply_to: Option<String>,
    references: Vec<String>,
    refreshing: Arc<Mutex<()>>,
    unsaved: Arc<Mutex<HashMap<String, String>>>,
}

/// How a message is sent and parked: the engine, or the tests' stand-in.
pub(super) trait Post: Send + Sync {
    fn send(&self, core: &Arc<Core>, draft: &MailDraft) -> Result<(), Problem>;
    fn park(&self, parked: Parked) -> Result<(), Problem>;
}

pub(super) struct Engine;

impl Post for Engine {
    fn send(&self, core: &Arc<Core>, draft: &MailDraft) -> Result<(), Problem> {
        core.mail_deliver(draft)
    }

    fn park(&self, parked: Parked) -> Result<(), Problem> {
        park(parked)
    }
}

/// The composer's text as a message to keep as a draft (a Message-ID of its own each time it is
/// kept).
pub(super) fn outgoing(account: &MailAccount, draft: &MailDraft, attachments: Vec<Attachment>, in_reply_to: Option<String>, references: Vec<String>) -> Outgoing {
    Outgoing {
        // The account's own name ("İş") is the user's label for it, and stays here.
        from: Addr { name: account.sender.clone(), address: account.address.clone() },
        to: draft.to.clone(),
        cc: draft.cc.clone(),
        bcc: draft.bcc.clone(),
        subject: draft.subject.clone(),
        markdown: draft.markdown.clone(),
        signature: account.signature.clone(),
        in_reply_to,
        references,
        attachments,
        message_id: None,
    }
}

/// The composer's text as the message sent: under the Message-ID it was handed in with.
pub(super) fn to_send(account: &MailAccount, draft: &MailDraft, attachments: Vec<Attachment>, in_reply_to: Option<String>, references: Vec<String>) -> Outgoing {
    Outgoing { message_id: draft.message_id.clone(), ..outgoing(account, draft, attachments, in_reply_to, references) }
}

/// A login of a parking thread's, as the core's own (`Core::mail_login`): the refresh token the
/// keyring didn't take is read under the trading lock, never from an earlier copy, so a token a
/// renewal replaced meanwhile is never brought back; what it learned is kept as the core keeps it.
fn park_login(account: &MailAccount, cached: Option<Access>, refreshing: &Mutex<()>, unsaved: &Mutex<HashMap<String, String>>) -> Result<engine::Auth, Problem> {
    let _trading = locked(refreshing);
    let pending = locked(unsaved).get(&account.id).cloned();
    let login = watch::login_of(account, cached, pending.as_deref())?;
    watch::note_unsaved(unsaved, &account.id, pending.as_deref(), login.unsaved);
    Ok(login.auth)
}

/// A connection of the source's account, logged in.
fn source_connection(source: &Source, refreshing: &Mutex<()>, unsaved: &Mutex<HashMap<String, String>>) -> Result<engine::imap::Imap, Problem> {
    let auth = park_login(&source.account, source.cached.clone(), refreshing, unsaved)?;
    engine::imap::Imap::connect(&watch::imap_server(&source.account)?, &auth, PARK_CONNECT)
}

/// A message into its account's Drafts, on a connection of its own: a forward with the forwarded
/// mail's attachments (read on that connection, or one of the forwarded mail's account), an
/// APPEND the connection dropped under looked for before it is made again, and the older copy it
/// came from deleted in its own account. Another account's copy is deleted on a thread of its own
/// once the new one is kept, so that the park's end is told at once; one it can't delete stays
/// (two copies, nothing lost).
fn park(parked: Parked) -> Result<(), Problem> {
    let Parked { account, cached, draft, mut attachments, forward, old, in_reply_to, references, refreshing, unsaved } = parked;
    let auth = park_login(&account, cached, &refreshing, &unsaved)?;
    let server = watch::imap_server(&account)?;
    let mut imap = engine::imap::Imap::connect(&server, &auth, PARK_CONNECT)?;
    let came = (|| {
        if let Some(forward) = forward {
            let files = if forward.account.id == account.id {
                imap.attachments(&forward.id.folder, forward.id.validity, forward.id.uid)?
            } else {
                let mut other = source_connection(&forward, &refreshing, &unsaved)?;
                let files = other.attachments(&forward.id.folder, forward.id.validity, forward.id.uid);
                other.logout();
                files?
            };
            attachments.extend(files.into_iter().map(|(part, data)| Attachment { name: engine::names::safe_file_name(&part.name), mime: part.mime, data }));
        }
        let folders = imap.folders()?;
        let drafts = folders.iter().find(|folder| folder.role == Some(Role::Drafts) && folder.selectable).map(|folder| folder.path.clone()).ok_or(Problem::NoFolder)?;
        let built = engine::compose::build(&outgoing(&account, &draft, attachments, in_reply_to, references), true)?;
        watch::append_once(&mut imap, || engine::imap::Imap::connect(&server, &auth, PARK_CONNECT), &drafts, &built, true)?;
        Ok(())
    })();
    if came.is_ok() {
        if let Some(same) = draft.draft_id.as_deref().and_then(ItemId::parse).filter(|old| old.account == account.id) {
            let _ = imap.delete(&same.folder, same.validity, &[same.uid]);
        }
        if let Some(old) = old {
            std::thread::spawn(move || {
                if let Ok(mut other) = source_connection(&old, &refreshing, &unsaved) {
                    let _ = other.delete(&old.id.folder, old.id.validity, &[old.id.uid]);
                    other.logout();
                }
            });
        }
    }
    imap.logout();
    came
}

/// What follows a send, by the ids the draft names: the mail it answers (marked `\Answered` in
/// its own account, whichever account sent the reply) and the draft it came from (deleted in its
/// own account).
pub(super) fn follow_ups(draft: &MailDraft) -> (Option<ItemId>, Option<ItemId>) {
    (draft.reply.as_ref().and_then(|reply| ItemId::parse(&reply.id)), draft.draft_id.as_deref().and_then(ItemId::parse))
}

impl Core {
    /// Replaces how a message is sent and parked (the tests' stand-in).
    #[cfg(test)]
    pub(super) fn mail_post_with(&self, post: Arc<dyn Post>) {
        *locked(&self.mail.post) = post;
    }

    fn mail_post(&self) -> Arc<dyn Post> {
        Arc::clone(&locked(&self.mail.post))
    }

    fn mail_outbox_told(&self) {
        let view = locked(&self.mail.outbox).view();
        self.emit(CoreEvent::MailOutbox(view));
        self.mail_recount();
    }

    /// "Gönder": the message waits `WAIT_MS`, then goes. It is given its Message-ID now (or keeps
    /// the one it came back with), which every try of it is sent under.
    pub fn mail_send(&self, mut draft: MailDraft) -> Result<OutboxView, Problem> {
        if draft.nonce.trim().is_empty() || draft.nonce.len() > 100 {
            return Err(Problem::Refused);
        }
        let account = self.mail_account_on(&draft.account)?;
        if draft.to.iter().chain(&draft.cc).chain(&draft.bcc).all(|addr| addr.address.trim().is_empty()) {
            return Err(Problem::Refused);
        }
        let mut outbox = locked(&self.mail.outbox);
        let kept = draft.message_id.as_deref().and_then(engine::compose::message_id_of).filter(|id| !outbox.was_sent(id));
        draft.message_id = Some(match kept {
            Some(id) => id,
            None => engine::compose::new_message_id(&account.address)?,
        });
        let view = outbox.put(draft, now_ms() + WAIT_MS)?;
        drop(outbox);
        self.mail_outbox_told();
        Ok(view)
    }

    /// "Şimdi gönder": what waits goes now; while it goes, nothing is done.
    pub fn mail_send_now(self: &Arc<Self>, nonce: &str) -> Result<OutboxView, Problem> {
        let (view, draft) = locked(&self.mail.outbox).now(nonce, now_ms())?;
        if let Some(draft) = draft {
            self.mail_outbox_told();
            self.mail_deliver_off(draft);
        }
        Ok(view)
    }

    /// "Geri al": the message back to the composer, while it hasn't begun to go.
    pub fn mail_send_undo(&self, nonce: &str) -> Result<MailDraft, Problem> {
        let draft = locked(&self.mail.outbox).undo(nonce)?;
        self.mail_outbox_told();
        Ok(draft)
    }

    pub fn mail_outbox(&self) -> Vec<OutboxView> {
        locked(&self.mail.outbox).view()
    }

    /// What is due goes, each on a thread of its own.
    pub(super) fn mail_outbox_due(self: &Arc<Self>) {
        let due = locked(&self.mail.outbox).due(now_ms());
        if due.is_empty() {
            return;
        }
        self.mail_outbox_told();
        for draft in due {
            self.mail_deliver_off(draft);
        }
    }

    fn mail_deliver_off(self: &Arc<Self>, draft: MailDraft) {
        let core = Arc::clone(self);
        let post = self.mail_post();
        std::thread::spawn(move || {
            let came = post.send(&core, &draft);
            locked(&core.mail.outbox).ended(&draft.nonce, came, now_ms());
            if let Err(problem) = came {
                core.mail_tell_failed(&draft, problem);
            } else {
                core.mail_drop_picked(&draft);
                if let Some(reply) = draft.reply.as_ref().filter(|_| draft.archive) {
                    if let Some(undo) = core.mail_archive_answered(&reply.id) {
                        locked(&core.mail.outbox).set_undo(&draft.nonce, undo);
                    }
                }
            }
            core.mail_outbox_told();
        });
    }

    /// A message that didn't go is told of, since the page it was written on may be long left:
    /// whom it was for, never its subject. Not while Posta tells of nothing.
    fn mail_tell_failed(&self, draft: &MailDraft, problem: Problem) {
        if self.mail_settings().notify == MailNotify::Off {
            return;
        }
        let Some(to) = draft.to.iter().chain(&draft.cc).chain(&draft.bcc).find(|to| !to.address.trim().is_empty()) else {
            return;
        };
        let who = sender(to);
        // One whose answer never came may have gone (`Problem::Timeout`).
        let (title, body) = match problem {
            Problem::Timeout => (t!("core.mail.unsure"), t!("core.mail.unsureBody", name = who)),
            _ => (t!("core.mail.failed"), t!("core.mail.failedBody", name = who)),
        };
        let signal = crate::core::signals::Signal { kind: SignalKind::MailFailed, path: String::new(), name: t!("core.mail.posta"), detail: Some(who), agent: Agent::default() };
        self.signal_mail_failed(signal, &draft.nonce, title, body);
    }

    /// The page's word when a quit is held (`mail_outbox_park`): every message that waits goes
    /// into its account's Drafts now, never sent; those that couldn't be parked are handed back
    /// (and stay in the outbox, failed), for the page to ask the user.
    pub fn mail_outbox_park(&self) -> Vec<ParkFailure> {
        self.mail_park_all(None, PARK_MOST)
    }

    /// The user quits anyway (`mail_outbox_drop`): what still waits, or failed, is dropped, neither
    /// sent nor parked.
    pub fn mail_outbox_drop(&self) {
        let dropped = locked(&self.mail.outbox).drop_waiting(None);
        for draft in &dropped {
            self.mail_drop_picked(draft);
        }
        self.mail_outbox_told();
    }

    /// What waits (or failed, and would end with the app) goes into the Drafts instead of being
    /// sent (`account`: only that account's; none: every one), each on a thread of its own, `most`
    /// at most for them all. Never sent. A message on its way to its server is waited for: one that
    /// went is sent, one that failed is parked with the rest, and one still going when the time is
    /// up is named with `Timeout` (it may have gone). An entry stays until its APPEND succeeded;
    /// one that failed stays as failed. A park an earlier call left going is waited for too, never
    /// counted as done: one that didn't end in time is named with `Timeout` (it settles when its
    /// thread ends). What failed comes back.
    pub(super) fn mail_park_all(&self, account: Option<&str>, most: Duration) -> Vec<ParkFailure> {
        let until = Instant::now() + most;
        // What waits stops at once (its timer never fires while it parks), then what goes is waited
        // for and what of it failed is parked too.
        let (begun, going, mut watched) = {
            let mut outbox = locked(&self.mail.outbox);
            let begun = outbox.park_begin(account);
            (begun, outbox.going(account), outbox.parking(account))
        };
        self.mail_parks_start(begun);
        let still_going = || locked(&self.mail.outbox).going(account).into_iter().filter(|nonce| going.contains(nonce)).collect::<Vec<_>>();
        while Instant::now() < until && !still_going().is_empty() {
            std::thread::sleep(Duration::from_millis(20));
        }
        let failed_on_way = locked(&self.mail.outbox).park_begin_of(&going);
        watched.extend(failed_on_way.iter().map(|draft| draft.nonce.clone()));
        self.mail_parks_start(failed_on_way);
        let still = still_going().into_iter().map(|nonce| ParkFailure { nonce, problem: Some(Problem::Timeout) });
        if watched.is_empty() {
            return still.collect();
        }
        while Instant::now() < until && watched.iter().any(|nonce| locked(&self.mail.outbox).park_outcome(nonce).is_none()) {
            std::thread::sleep(Duration::from_millis(20));
        }
        let failed = {
            let outbox = locked(&self.mail.outbox);
            watched
                .iter()
                .filter_map(|nonce| match outbox.park_outcome(nonce) {
                    Some(Ok(())) => None,
                    Some(Err(problem)) => Some(ParkFailure { nonce: nonce.clone(), problem: Some(problem) }),
                    None => Some(ParkFailure { nonce: nonce.clone(), problem: Some(Problem::Timeout) }),
                })
                .chain(still)
                .collect()
        };
        self.mail_outbox_told();
        failed
    }

    /// Each of `begun` (marked as parking) put into its Drafts on a thread of its own.
    fn mail_parks_start(&self, begun: Vec<MailDraft>) {
        if begun.is_empty() {
            return;
        }
        let post = self.mail_post();
        for draft in begun {
            let nonce = draft.nonce.clone();
            let parked = match self.mail_parked(draft.clone()) {
                Ok(parked) => parked,
                Err(problem) => {
                    locked(&self.mail.outbox).park_ended(&nonce, Err(problem), now_ms());
                    continue;
                }
            };
            let (post, outbox, picked, sink) = (Arc::clone(&post), Arc::clone(&self.mail.outbox), Arc::clone(&self.mail.picked), Arc::clone(&self.sink));
            std::thread::spawn(move || {
                let came = post.park(parked);
                locked(&outbox).park_ended(&nonce, came, now_ms());
                if came.is_ok() {
                    let mut picked = locked(&picked);
                    for file in &draft.attachments {
                        picked.remove(&file.token);
                    }
                    if let Some(forwarded) = &draft.forward {
                        picked.retain(|token, _| super::read::forward_of(token) != Some(forwarded));
                    }
                }
                sink(CoreEvent::MailOutbox(locked(&outbox).view()));
            });
        }
    }

    /// The quit's part, the last resort: what still waits in the outbox goes into the Drafts,
    /// never sent, `QUIT_MOST` at most.
    pub(in crate::core) fn mail_quit(&self) {
        self.mail_park_all(None, QUIT_MOST);
    }

    /// What a thread needs to park `draft` with nothing of the core: its account, the token in
    /// memory, its picked files, the mail it forwards, the draft it came from in another account
    /// and what it answers, as far as they are known here. A picked file no longer held fails it
    /// (`NotFound`): a draft never goes without a file the user attached.
    fn mail_parked(&self, draft: MailDraft) -> Result<Parked, Problem> {
        let account = self.mail_account(&draft.account).ok_or(Problem::NotFound)?;
        let mut attachments = self.mail_picked_files(&draft)?;
        let taken = draft.forward.as_deref().and_then(|forwarded| self.mail_forward_held(forwarded));
        let source = |id: ItemId| {
            let account = self.mail_account(&id.account)?;
            let cached = locked(&self.mail.tokens).get(&account.id).cloned();
            Some(Source { account, cached, id })
        };
        let forward = match draft.forward.as_deref().filter(|_| taken.is_none()) {
            Some(forwarded) => Some(source(ItemId::parse(forwarded).ok_or(Problem::NotFound)?).ok_or(Problem::NotFound)?),
            None => None,
        };
        attachments.extend(taken.into_iter().flatten());
        let old = draft.draft_id.as_deref().and_then(ItemId::parse).filter(|old| old.account != account.id).and_then(source);
        let answered = draft.reply.as_ref().and_then(|reply| self.mail_header_known(&reply.id));
        let (in_reply_to, references) = thread_of(&draft, answered.as_ref());
        Ok(Parked {
            cached: locked(&self.mail.tokens).get(&account.id).cloned(),
            account,
            draft,
            attachments,
            forward,
            old,
            in_reply_to,
            references,
            refreshing: Arc::clone(&self.mail.refreshing),
            unsaved: Arc::clone(&self.mail.unsaved),
        })
    }

    /// The files picked for `draft`, as the message takes them; one no longer held is `NotFound`.
    pub(super) fn mail_picked_files(&self, draft: &MailDraft) -> Result<Vec<Attachment>, Problem> {
        let picked = locked(&self.mail.picked);
        draft
            .attachments
            .iter()
            .map(|file| picked.get(&file.token).map(|held| Attachment { name: held.name.clone(), mime: held.mime.clone(), data: held.data.clone() }).ok_or(Problem::NotFound))
            .collect()
    }

    pub(super) fn mail_drop_picked(&self, draft: &MailDraft) {
        let mut picked = locked(&self.mail.picked);
        for file in &draft.attachments {
            picked.remove(&file.token);
        }
        if let Some(forwarded) = &draft.forward {
            picked.retain(|token, _| super::read::forward_of(token) != Some(forwarded));
        }
    }

    /// The message sent: built under its own Message-ID, handed to SMTP, kept in Sent (an `imap`
    /// account's; Gmail and Outlook keep their own), the mail it answers marked `\Answered` in that
    /// mail's own account and the draft it came from deleted in its own. Once SMTP took it, what
    /// follows is done as far as it goes. `Timeout` only when SMTP may have taken it: a step
    /// before SMTP that ran out of time is `Offline`.
    pub(super) fn mail_deliver(self: &Arc<Self>, draft: &MailDraft) -> Result<(), Problem> {
        let before = |problem: Problem| if problem == Problem::Timeout { Problem::Offline } else { problem };
        let account = self.mail_account_on(&draft.account)?;
        let auth = self.mail_login(&account).map_err(before)?;
        let smtp = watch::smtp_server(&account)?;
        // A reply carries its thread from when it was opened; the mail it answers may have left its
        // folder since (archived, moved elsewhere), which keeps no reply from going.
        let answered = match &draft.reply {
            Some(reply) if draft.in_reply_to.is_none() => match self.mail_header(&reply.id) {
                Ok(header) => Some(header),
                Err(Problem::NotFound) => None,
                Err(problem) => return Err(before(problem)),
            },
            Some(reply) => self.mail_header_known(&reply.id),
            None => None,
        };
        let (in_reply_to, references) = thread_of(draft, answered.as_ref());
        let mut attachments = self.mail_picked_files(draft)?;
        if let Some(forwarded) = &draft.forward {
            attachments.extend(self.mail_forwarded_files(forwarded).map_err(before)?);
        }
        let built = engine::compose::build(&to_send(&account, draft, attachments, in_reply_to, references), false)?;
        engine::smtp::send(&smtp, &auth, &account.address, &built.recipients, &built.bytes)?;

        let (reply, mut old) = follow_ups(draft);
        if account.provider == MailProvider::Imap {
            let sent = locked(&self.mail.runs).get(&account.id).and_then(|run| run.folder(Role::Sent).map(|folder| folder.path.clone()));
            if let Some(folder) = sent {
                if self.mail_append(&account.id, &folder, &built, false).is_err() {
                    // Tried again in a while (`mail_sent_retry`); the draft it came from stays
                    // until the copy is kept, the user's copy of what went meanwhile.
                    locked(&self.mail.sent_copies).push(SentCopy { account: account.id.clone(), folder, built, old: old.take(), tries: 0 });
                }
            }
        }
        if let Some(id) = reply {
            if self.mail_work(&id.account, |imap| imap.mark(&id.folder, id.validity, &[id.uid], engine::imap::Flag::Answered, true)).is_ok() {
                self.mail_flag_known(&id.text(), |known| known.answered = true);
            }
        }
        if let Some(old) = old {
            if self.mail_work(&old.account, |imap| imap.delete(&old.folder, old.validity, &[old.uid])).is_ok() {
                self.mail_drop_known(&[old]);
            }
        }
        self.mail_recount();
        Ok(())
    }
}

/// The thread a message of `draft` answers: the answered mail's own headers when that mail is
/// known here, else what its server draft named as it was opened again.
pub(super) fn thread_of(draft: &MailDraft, answered: Option<&Header>) -> (Option<String>, Vec<String>) {
    match answered {
        Some(header) => threading(header),
        None => (draft.in_reply_to.clone(), draft.references.clone()),
    }
}

/// How many times a Sent copy the server didn't take is tried again.
const SENT_TRIES: u8 = 10;

/// A sent message's copy for its account's Sent folder that the server didn't take: held in
/// memory and tried again (`Core::mail_sent_retry`), with the draft it came from, deleted once
/// the copy is kept.
pub(super) struct SentCopy {
    account: String,
    folder: String,
    built: engine::compose::Built,
    old: Option<ItemId>,
    tries: u8,
}

impl SentCopy {
    pub(super) fn of(&self, account: &str) -> bool {
        self.account == account
    }
}

impl Core {
    /// The Sent copies a server didn't take, tried again: one kept lets the draft it came from
    /// go; one still refused after `SENT_TRIES` tries is let go, its draft staying as the user's
    /// copy. An account switched off or gone drops its own.
    pub(super) fn mail_sent_retry(&self) {
        let copies = std::mem::take(&mut *locked(&self.mail.sent_copies));
        let mut left = Vec::new();
        for mut copy in copies {
            if self.mail_account_on(&copy.account).is_err() {
                continue;
            }
            if self.mail_append_missing(&copy.account, &copy.folder, &copy.built).is_err() {
                copy.tries += 1;
                if copy.tries < SENT_TRIES {
                    left.push(copy);
                }
                continue;
            }
            if let Some(old) = copy.old.take() {
                if self.mail_work(&old.account, |imap| imap.delete(&old.folder, old.validity, &[old.uid])).is_ok() {
                    self.mail_drop_known(&[old]);
                }
            }
        }
        locked(&self.mail.sent_copies).extend(left);
    }
}

/// The headers a reply to `header` carries: In-Reply-To its id, References its own and its id.
pub(super) fn threading(header: &Header) -> (Option<String>, Vec<String>) {
    let mut references = header.references.clone();
    if let Some(id) = &header.message_id {
        if !references.contains(id) {
            references.push(id.clone());
        }
    }
    (header.message_id.clone(), references)
}
