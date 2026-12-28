//! Posta's tools (`docs/MAIL.md` §5): every mail of a folder marked read, a move to any folder
//! (spam too) and its undo, the flagged list, a list left, every attachment saved at once, the
//! addresses a composer offers and the unread mail summed up by an agent. In memory only, as the
//! rest of Posta: an undo holds the Message-IDs it moved and nothing else, ten minutes at most.

use std::io::Write;
use std::path::Path;

use super::*;
use crate::mail::imap::{Flag, Seek};
use crate::mail::unsubscribe::Way;

/// The undos held, the newest last.
const UNDO_KEPT: usize = 10;
/// An undo is taken this long at most after its move.
const UNDO_FOR: Duration = Duration::from_secs(10 * 60);
/// A move of more messages than this has no undo (each is looked for by its Message-ID).
const UNDO_MOST: usize = 200;
/// Out of Gmail's All Mail a move is a label put on, whose undo looks first for each message
/// where it goes: a move of more has no undo.
const COPY_UNDO_MOST: usize = 50;
/// The addresses a composer is offered at once.
const CONTACTS_MOST: usize = 8;
/// The mails an agent sums up at once.
const DIGEST_MOST: usize = 50;
/// A line of the summary is cut to this.
const DIGEST_LINE: usize = 200;
/// A name taken is tried with " (2)" up to this.
const NAME_TRIES: usize = 999;

/// Where a move goes.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum MoveTarget {
    Archive,
    Trash,
    Junk,
    Inbox,
    /// A folder of the messages' own account.
    Folder { path: String },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveDone {
    pub moved: usize,
    /// What `mail_undo` takes back; none when a message can't be found again (no Message-ID).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub undo: Option<String>,
    /// Why an account's messages didn't move after another's did: those that went keep their undo.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failed: Option<Problem>,
    /// The messages that stayed where they were when `failed` says why.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub kept: Vec<String>,
}

/// A folder of an account (`mail_mark_all`).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MailPlace {
    pub account: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Unsubscribed {
    /// How it went: `post`, `mail` or `web` (the list's page, opened in the browser).
    pub way: &'static str,
    /// Left for sure (a page opened in the browser is the user's to finish).
    pub done: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedAll {
    pub count: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Contact {
    pub name: String,
    pub address: String,
    /// The mails held that name it.
    pub count: usize,
    /// The account of the newest of them.
    pub account: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DigestLine {
    pub id: String,
    pub line: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Digest {
    /// The mails that ask the user for something.
    pub asks: Vec<DigestLine>,
    pub info: Vec<DigestLine>,
}

/// How a message went where it is: moved, or copied (a Gmail label put on, its message left in
/// `\All`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum How {
    Moved,
    Copied,
}

#[derive(Debug, Clone)]
struct Went {
    account: String,
    from: String,
    to: String,
    message_id: String,
    how: How,
    /// The folder it went to is Gmail's `\All`: what is taken out of it is copied back (a MOVE
    /// out of `\All` trashes it).
    to_all: bool,
}

pub(super) struct Undo {
    token: String,
    at: Instant,
    went: Vec<Went>,
}

/// The summary's answer as the agent writes it.
#[derive(Deserialize)]
struct Summed {
    #[serde(default)]
    asks: Vec<SummedLine>,
    #[serde(default)]
    info: Vec<SummedLine>,
}

#[derive(Deserialize)]
struct SummedLine {
    n: usize,
    #[serde(default)]
    line: String,
}

/// The fixed instruction of a summary.
const DIGEST_INSTRUCTION: &str = "Sum up the unread emails below for the user, who reads this instead of opening each of them. Put each email into one of two groups: \"asks\", the emails that ask the user for something (an answer, a decision, a review, a payment, a meeting), and \"info\", all the others. For each email write one short line, at most 120 characters, that says what it is about and, for an ask, what is asked. Answer with JSON alone, nothing before or after it, in this shape: {\"asks\":[{\"n\":1,\"line\":\"...\"}],\"info\":[{\"n\":2,\"line\":\"...\"}]}, where n is the email's number below. Leave none out. Below each email are only its sender, its subject and the first words of its text.";

/// The app's language by its English name, for the summary's lines.
pub(in crate::core) fn language() -> &'static str {
    match crate::i18n::current() {
        "tr" => "Turkish",
        "de" => "German",
        "es" => "Spanish",
        "ru" => "Russian",
        "ja" => "Japanese",
        "zh-Hans" => "Simplified Chinese",
        _ => "English",
    }
}

/// What a summary's agent is given: the instruction, then of each mail its number, sender,
/// subject and snippet (the first 200 characters the list already holds), nothing else.
pub(super) fn digest_prompt(mails: &[Header]) -> String {
    let mut given = format!("{DIGEST_INSTRUCTION} Write the lines in {}.\n", language());
    for (at, header) in mails.iter().enumerate() {
        let from = if header.from.name.trim().is_empty() { header.from.address.clone() } else { format!("{} <{}>", header.from.name.trim(), header.from.address) };
        let snippet: String = header.snippet.chars().take(200).collect();
        given.push_str(&format!("\n{}. From: {from}\nSubject: {}\nStart: {snippet}\n", at + 1, header.subject));
    }
    given
}

/// A line of the agent's as one line, cut.
fn one_line(text: &str) -> String {
    let clean: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    clean.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(DIGEST_LINE).collect()
}

/// The agent's answer read: its JSON (what stands between the first `{` and the last `}`), each
/// number taken once and named by the mail's id.
pub(super) fn digest_of(answer: &str, ids: &[String]) -> Result<Digest, Problem> {
    let start = answer.find('{').ok_or(Problem::Agent)?;
    let end = answer.rfind('}').filter(|end| *end > start).ok_or(Problem::Agent)?;
    let summed: Summed = serde_json::from_str(&answer[start..=end]).map_err(|_| Problem::Agent)?;
    let mut taken: HashSet<usize> = HashSet::new();
    let mut lines = |given: Vec<SummedLine>| -> Vec<DigestLine> {
        given
            .into_iter()
            .filter_map(|each| {
                let id = ids.get(each.n.checked_sub(1)?)?.clone();
                let line = one_line(&each.line);
                (taken.insert(each.n) && !line.is_empty()).then_some(DigestLine { id, line })
            })
            .collect()
    };
    let asks = lines(summed.asks);
    let info = lines(summed.info);
    if asks.is_empty() && info.is_empty() {
        return Err(Problem::Agent);
    }
    Ok(Digest { asks, info })
}

/// Writes `data` under `name` (made safe) in `dir`, never over what is there: a name taken gets
/// " (2)", " (3)"… before its extension. Opened with `create_new`, so a link standing there is
/// never followed. The file's path.
pub(super) fn write_new(dir: &Path, name: &str, data: &[u8]) -> std::io::Result<PathBuf> {
    let safe = engine::names::safe_file_name(name);
    let (stem, extension) = match safe.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => (stem.to_string(), format!(".{extension}")),
        _ => (safe.clone(), String::new()),
    };
    for try_at in 1..=NAME_TRIES {
        let candidate = if try_at == 1 { safe.clone() } else { numbered(&stem, &extension, try_at) };
        let file = dir.join(&candidate);
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&file) {
            Ok(mut opened) => {
                opened.write_all(data)?;
                return Ok(file);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(std::io::Error::from(std::io::ErrorKind::AlreadyExists))
}

/// `stem (n).ext`, the stem cut first so that the number always fits the name's bound.
fn numbered(stem: &str, extension: &str, n: usize) -> String {
    let suffix = format!(" ({n})");
    let mut end = engine::names::MOST.saturating_sub(suffix.len() + extension.len()).min(stem.len());
    while !stem.is_char_boundary(end) {
        end -= 1;
    }
    engine::names::safe_file_name(&format!("{}{suffix}{extension}", stem[..end].trim_end()))
}

/// A list's key for "Abonelikten çıkıldı": its List-Id, else its sender.
fn list_key(header: &Header) -> String {
    header.list_id.clone().unwrap_or_else(|| header.from.address.trim().to_lowercase())
}

impl Core {
    /* ---------- all read ---------- */

    /// Every unread mail of the folders marked read on their servers (not only those held): how
    /// many were.
    pub fn mail_mark_all(&self, places: &[MailPlace]) -> Result<usize, Problem> {
        let mut marked = 0;
        for place in places {
            self.mail_account_on(&place.account)?;
            let (validity, uids) = self.mail_work(&place.account, |imap| imap.seek(&place.path, Seek::Unseen))?;
            if uids.is_empty() {
                continue;
            }
            self.mail_work(&place.account, |imap| imap.mark(&place.path, validity, &uids, Flag::Seen, true))?;
            marked += uids.len();
            for uid in &uids {
                self.mail_flag_known(&ItemId::new(&place.account, &place.path, validity, *uid).text(), |header| header.seen = true);
            }
            if let Some(run) = locked(&self.mail.runs).get_mut(&place.account) {
                run.counts.insert(place.path.clone(), 0);
            }
            self.emit(CoreEvent::MailChanged(place.account.clone()));
        }
        self.mail_recount();
        Ok(marked)
    }

    /* ---------- moves and their undo ---------- */

    /// Moves messages (each account's to a folder of its own), and holds what takes them back.
    pub fn mail_move_to(&self, ids: &[String], target: &MoveTarget) -> Result<MoveDone, Problem> {
        let mut went: Vec<Went> = Vec::new();
        let mut moved = 0;
        let mut undoable = ids.len() <= UNDO_MOST;
        let mut failed = None;
        let mut kept = Vec::new();
        let groups = Self::mail_grouped(ids)?;
        for (at, ((account, folder, validity), items)) in groups.iter().enumerate() {
            let (before, could) = (went.len(), undoable);
            match self.mail_move_group(account, folder, *validity, items, target, &mut went, &mut undoable) {
                Ok(count) => moved += count,
                // Another account's went already: theirs keep their undo, and the rest is told,
                // with the messages that stayed (this group's and those not tried).
                Err(problem) if moved > 0 => {
                    went.truncate(before);
                    undoable = could;
                    failed = Some(problem);
                    kept = groups[at..].iter().flat_map(|(_, items)| items.iter().map(ItemId::text)).collect();
                    break;
                }
                Err(problem) => {
                    self.mail_recount();
                    return Err(problem);
                }
            }
        }
        self.mail_recount();
        let undo = (undoable && !went.is_empty()).then(|| {
            let token = crate::start::new_uuid();
            let mut undos = locked(&self.mail.undos);
            undos.push_back(Undo { token: token.clone(), at: Instant::now(), went });
            while undos.len() > UNDO_KEPT {
                undos.pop_front();
            }
            token
        });
        Ok(MoveDone { moved, undo, failed, kept })
    }

    /// One account's messages of one folder moved where `target` names, what takes them back
    /// added to `went`. How many went.
    #[allow(clippy::too_many_arguments)]
    fn mail_move_group(&self, account: &str, folder: &str, validity: u32, items: &[ItemId], target: &MoveTarget, went: &mut Vec<Went>, undoable: &mut bool) -> Result<usize, Problem> {
        let (to, gmail, from_all, to_all) = {
            let runs = locked(&self.mail.runs);
            let run = runs.get(account).ok_or(Problem::NotFound)?;
            let to = match target {
                MoveTarget::Archive => run.archive(),
                MoveTarget::Trash => run.folder(Role::Trash),
                MoveTarget::Junk => run.folder(Role::Junk),
                MoveTarget::Inbox => run.folder(Role::Inbox).or_else(|| run.folders.iter().find(|known| known.path.eq_ignore_ascii_case("INBOX"))),
                MoveTarget::Folder { path } => run.folders.iter().find(|known| known.path == *path && known.selectable),
            };
            let to = to.map(|known| known.path.clone()).ok_or(Problem::NoFolder)?;
            let all = run.folder(Role::All).map(|known| known.path.clone());
            let from_all = run.gmail && all.as_deref() == Some(folder);
            let to_all = run.gmail && all.as_deref() == Some(to.as_str());
            (to, run.gmail, from_all, to_all)
        };
        if to == folder {
            return Ok(0);
        }
        let uids: Vec<u32> = items.iter().map(|item| item.uid).collect();
        // Out of Gmail's `\All` only the Trash and Spam move a message; anywhere else a label
        // is put on and the message stays in `\All`.
        let how = if gmail && from_all && !matches!(target, MoveTarget::Trash | MoveTarget::Junk) { How::Copied } else { How::Moved };
        // A label is taken off again by the undo only where this copy put it on: a message that
        // had it already keeps it. Looked for one by one, so a copy of many has no undo.
        if how == How::Copied && items.len() > COPY_UNDO_MOST {
            *undoable = false;
        }
        if *undoable {
            for item in items {
                let Some(message_id) = self.mail_header_known(&item.text()).and_then(|header| header.message_id) else {
                    *undoable = false;
                    break;
                };
                if how == How::Copied {
                    match self.mail_work(account, |imap| imap.find(&to, &message_id)) {
                        Ok(Some(_)) => continue,
                        Ok(None) => {}
                        // Not known whether it had the label: the move goes, without its undo.
                        Err(_) => {
                            *undoable = false;
                            break;
                        }
                    }
                }
                went.push(Went { account: account.to_string(), from: folder.to_string(), to: to.clone(), message_id, how, to_all });
            }
        }
        // Never tried twice: a move a dropped connection may have made goes again only by the
        // user's word.
        match how {
            How::Moved => {
                self.mail_work_once(account, |imap| imap.move_to(folder, validity, &uids, &to))?;
                self.mail_drop_known(items);
            }
            How::Copied => self.mail_work_once(account, |imap| imap.copy_to(folder, validity, &uids, &to))?,
        }
        self.emit(CoreEvent::MailChanged(account.to_string()));
        Ok(items.len())
    }

    /// "Geri al": the messages a move took, each found again by its Message-ID where it went, back
    /// where they were. How many came back. One that failed can be tried again: a message that is
    /// back already isn't found where it went any more, and stays as it is.
    pub fn mail_undo(&self, token: &str) -> Result<usize, Problem> {
        let undo = {
            let mut undos = locked(&self.mail.undos);
            let at = undos.iter().position(|undo| undo.token == token).ok_or(Problem::NotFound)?;
            undos.remove(at).ok_or(Problem::NotFound)?
        };
        if undo.at.elapsed() > UNDO_FOR {
            return Err(Problem::NotFound);
        }
        let came = self.mail_undo_went(undo.went.clone());
        if came.is_err() {
            locked(&self.mail.undos).push_back(undo);
        }
        self.mail_recount();
        came
    }

    fn mail_undo_went(&self, all: Vec<Went>) -> Result<usize, Problem> {
        let mut back = 0;
        let mut groups: Vec<(String, String, String, How, bool, Vec<String>)> = Vec::new();
        for went in all {
            match groups.iter_mut().find(|(account, from, to, how, ..)| *account == went.account && *from == went.from && *to == went.to && *how == went.how) {
                Some(group) => group.5.push(went.message_id),
                None => groups.push((went.account, went.from, went.to, went.how, went.to_all, vec![went.message_id])),
            }
        }
        for (account, from, to, how, to_all, message_ids) in groups {
            let mut found: Vec<(u32, u32)> = Vec::new();
            for message_id in &message_ids {
                if let Some(at) = self.mail_work(&account, |imap| imap.find(&to, message_id))? {
                    found.push(at);
                }
            }
            let mut validities: Vec<u32> = found.iter().map(|(validity, _)| *validity).collect();
            validities.dedup();
            for validity in validities {
                let uids: Vec<u32> = found.iter().filter(|(each, _)| *each == validity).map(|(_, uid)| *uid).collect();
                match how {
                    // A label put on is taken off: the copy deleted where it went.
                    How::Copied => self.mail_work_once(&account, |imap| imap.delete(&to, validity, &uids))?,
                    How::Moved if to_all => self.mail_work_once(&account, |imap| imap.copy_to(&to, validity, &uids, &from))?,
                    How::Moved => self.mail_work_once(&account, |imap| imap.move_to(&to, validity, &uids, &from))?,
                }
                back += uids.len();
            }
            self.emit(CoreEvent::MailChanged(account.clone()));
        }
        Ok(back)
    }

    /// After "Gönder ve arşivle": the conversation the reply answered, as the account's INBOX
    /// holds it, archived. Its undo, when there is one.
    pub(super) fn mail_archive_answered(&self, reply: &str) -> Option<String> {
        let id = ItemId::parse(reply)?;
        let header = self.mail_header_known(reply)?;
        let root = thread_root(&header);
        // The INBOX's newest page and what was read below it, as the list shows them.
        let ids: Vec<String> = {
            let runs = locked(&self.mail.runs);
            let run = runs.get(&id.account)?;
            let page = run.inbox.as_ref()?;
            let held = page.headers.iter().map(|header| (ItemId::new(&id.account, &page.path, page.validity, header.uid), header.clone()));
            let below = super::older::known_of(&id.account, run).filter(|(each, _)| each.folder == page.path && each.validity == page.validity);
            let mut seen = HashSet::new();
            held.chain(below)
                .filter(|(each, header)| (each.uid == id.uid && each.folder == id.folder) || (root.is_some() && thread_root(header) == root))
                .filter(|(each, _)| seen.insert(each.uid))
                .map(|(each, _)| each.text())
                .collect()
        };
        if ids.is_empty() {
            return None;
        }
        self.mail_move_to(&ids, &MoveTarget::Archive).ok()?.undo
    }

    /* ---------- the flagged list ---------- */

    /// An account's flagged mail without a folder for it: its INBOX searched for `\Flagged` (or
    /// for what was typed, of which the flagged), the newest `PAGE`.
    pub(super) fn mail_flagged_inbox(&self, account: &str, query: Option<&str>) -> Result<Vec<(ItemId, Header)>, Problem> {
        let path = locked(&self.mail.runs).get(account).map(Run::inbox_path).ok_or(Problem::NotFound)?;
        let (validity, headers) = self.mail_work(account, |imap| {
            let (validity, mut uids) = imap.seek(&path, Seek::Flagged)?;
            uids.truncate(PAGE);
            if uids.is_empty() {
                return Ok((validity, Vec::new()));
            }
            Ok((validity, imap.headers(&path, validity, &uids)?))
        })?;
        let query = query.map(str::to_lowercase);
        let found: Vec<(ItemId, Header)> = headers
            .into_iter()
            .filter(|header| query.as_ref().is_none_or(|query| header.subject.to_lowercase().contains(query) || header.from.address.to_lowercase().contains(query) || header.from.name.to_lowercase().contains(query)))
            .map(|header| (ItemId::new(account, &path, validity, header.uid), header))
            .collect();
        for (id, header) in &found {
            self.mail_keep_extra(&id.text(), header.clone());
        }
        Ok(found)
    }

    /* ---------- a list left ---------- */

    /// The lists left in this run, by List-Id or sender. Memory only.
    pub(super) fn mail_unsubscribed(&self) -> HashSet<String> {
        locked(&self.mail.unsubscribed).clone()
    }

    pub(super) fn mail_is_unsubscribed(header: &Header, left: &HashSet<String>) -> bool {
        left.contains(&list_key(header))
    }

    /// "Abonelikten çık", once the user said yes: the one request RFC 8058 asks for, else an empty
    /// mail to the list's address from the mail's own account, else the list's page in the browser.
    pub fn mail_unsubscribe(self: &Arc<Self>, id: &str) -> Result<Unsubscribed, Problem> {
        let header = self.mail_header(id)?;
        let item = ItemId::parse(id).ok_or(Problem::NotFound)?;
        let way = header.unsubscribe.clone().ok_or(Problem::NotFound)?;
        match &way {
            Way::Post { url } => engine::unsubscribe::post(url)?,
            Way::Mail { to, subject, body } => {
                let account = self.mail_account_on(&item.account)?;
                let auth = self.mail_login(&account)?;
                let smtp = watch::smtp_server(&account)?;
                let outgoing = engine::compose::Outgoing {
                    from: Addr { name: account.name.clone(), address: account.address.clone() },
                    to: vec![Addr { name: String::new(), address: to.clone() }],
                    cc: Vec::new(),
                    bcc: Vec::new(),
                    subject: subject.clone(),
                    markdown: body.clone(),
                    signature: String::new(),
                    in_reply_to: None,
                    references: Vec::new(),
                    attachments: Vec::new(),
                    message_id: None,
                };
                let built = engine::compose::build(&outgoing, false)?;
                engine::smtp::send(&smtp, &auth, &account.address, &built.recipients, &built.bytes)?;
            }
            Way::Web { url } => {
                self.open_url(url).map_err(|_| Problem::Refused)?;
                return Ok(Unsubscribed { way: way.name(), done: false });
            }
        }
        locked(&self.mail.unsubscribed).insert(list_key(&header));
        self.emit(CoreEvent::MailChanged(item.account));
        Ok(Unsubscribed { way: way.name(), done: true })
    }

    /* ---------- every attachment saved ---------- */

    /// Every attachment of a mail written into the folder the user picked (one fetch of the
    /// message), each under its name made safe and never over a file there.
    pub fn mail_save_all(&self, id: &str, dir: &Path) -> Result<SavedAll, Problem> {
        let item = ItemId::parse(id).ok_or(Problem::NotFound)?;
        let files = self.mail_work(&item.account, |imap| imap.attachments(&item.folder, item.validity, item.uid))?;
        if files.is_empty() {
            return Err(Problem::NotFound);
        }
        let mut first: Option<PathBuf> = None;
        let mut count = 0;
        for (part, data) in files {
            let file = write_new(dir, &part.name, &data).map_err(|_| Problem::Refused)?;
            first.get_or_insert(file);
            count += 1;
        }
        self.mail_saved(first);
        Ok(SavedAll { count })
    }

    /* ---------- the addresses a composer offers ---------- */

    /// The people of the mail held whose name or address holds what was typed: those it begins
    /// with first, then the most written to or from. Never an address of the user's own, nor of a
    /// mail from no person.
    pub fn mail_contacts(&self, query: &str) -> Vec<Contact> {
        let query = query.trim().to_lowercase();
        if query.is_empty() || query.chars().count() > 100 {
            return Vec::new();
        }
        let own: HashSet<String> = self.mail_settings().accounts.iter().map(|account| account.address.trim().to_lowercase()).collect();
        let mut people: HashMap<String, (String, usize, i64, String)> = HashMap::new();
        for (id, header) in self.mail_known() {
            if header.bulk {
                continue;
            }
            for addr in std::iter::once(&header.from).chain(&header.to).chain(&header.cc).chain(&header.reply_to) {
                let address = addr.address.trim().to_lowercase();
                if address.is_empty() || !address.contains('@') || own.contains(&address) {
                    continue;
                }
                let entry = people.entry(address).or_insert_with(|| (String::new(), 0, i64::MIN, id.account.clone()));
                entry.1 += 1;
                if header.date >= entry.2 {
                    entry.2 = header.date;
                    entry.3.clone_from(&id.account);
                    if !addr.name.trim().is_empty() {
                        entry.0 = addr.name.trim().to_string();
                    }
                } else if entry.0.is_empty() {
                    entry.0 = addr.name.trim().to_string();
                }
            }
        }
        let begins = |address: &str, name: &str| address.starts_with(&query) || name.to_lowercase().split_whitespace().any(|word| word.starts_with(&query));
        let mut found: Vec<(bool, Contact, i64)> = people
            .into_iter()
            .filter(|(address, (name, ..))| address.contains(&query) || name.to_lowercase().contains(&query))
            .map(|(address, (name, count, latest, account))| (begins(&address, &name), Contact { name, address, count, account }, latest))
            .collect();
        found.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.count.cmp(&a.1.count)).then(b.2.cmp(&a.2)));
        found.into_iter().take(CONTACTS_MOST).map(|(_, contact, _)| contact).collect()
    }

    /* ---------- the unread summed up ---------- */

    /// "Özetle": the first agent that is on, in Pitwall's own empty folder with no tool, given
    /// each mail's sender, subject and the snippet the list holds (never a body), sums them up in
    /// two groups. Nothing of it is kept.
    pub fn mail_agent_digest(&self, ids: &[String]) -> Result<Digest, Problem> {
        let mut kept: Vec<String> = Vec::new();
        let mut mails: Vec<Header> = Vec::new();
        for id in ids.iter().take(DIGEST_MOST) {
            if let Some(header) = self.mail_header_known(id) {
                kept.push(id.clone());
                mails.push(header);
            }
        }
        if mails.is_empty() {
            return Err(Problem::NotFound);
        }
        let answer = self.mail_agent_ask(None, &digest_prompt(&mails))?;
        digest_of(&answer, &kept)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_all_stays_in_its_folder_and_never_writes_over_a_file() {
        let dir = std::env::temp_dir().join(format!("pitwall-save-all-{}", crate::start::new_uuid()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("report.pdf"), b"mine").unwrap();
        let first = write_new(&dir, "report.pdf", b"new").unwrap();
        let second = write_new(&dir, "report.pdf", b"newer").unwrap();
        assert_eq!(std::fs::read(dir.join("report.pdf")).unwrap(), b"mine");
        assert_eq!(first, dir.join("report (2).pdf"));
        assert_eq!(second, dir.join("report (3).pdf"));
        for name in ["../../escape.txt", "/etc/passwd", "..\\..\\win.ini", "sub/dir/file.txt"] {
            let file = write_new(&dir, name, b"x").unwrap();
            assert_eq!(file.parent(), Some(dir.as_path()), "{name}");
        }
        #[cfg(unix)]
        {
            // A link standing where the file goes is never followed.
            let outside = dir.with_extension("outside");
            std::fs::write(&outside, b"keep").unwrap();
            std::os::unix::fs::symlink(&outside, dir.join("linked.txt")).unwrap();
            let file = write_new(&dir, "linked.txt", b"x").unwrap();
            assert_eq!(file, dir.join("linked (2).txt"));
            assert_eq!(std::fs::read(&outside).unwrap(), b"keep");
            let _ = std::fs::remove_file(outside);
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_digest_is_given_the_sender_subject_and_snippet_alone() {
        let header = Header {
            from: Addr { name: "Marta".into(), address: "marta@acme.com".into() },
            to: vec![Addr { name: "Me".into(), address: "secret-me@acme.com".into() }],
            subject: "Teklif".into(),
            snippet: "x".repeat(400),
            message_id: Some("hidden.id@acme.com".into()),
            list_id: Some("hidden.list".into()),
            ..Header::default()
        };
        let given = digest_prompt(&[header]);
        assert!(given.contains("From: Marta <marta@acme.com>") && given.contains("Subject: Teklif"));
        assert!(given.contains(&"x".repeat(200)) && !given.contains(&"x".repeat(201)));
        for hidden in ["secret-me@acme.com", "hidden.id", "hidden.list"] {
            assert!(!given.contains(hidden), "{hidden}");
        }
    }

    #[test]
    fn a_digest_names_each_mail_once_by_its_own_number() {
        let ids = vec!["a".to_string(), "b".to_string()];
        let answer = "Here it is:\n{\"asks\":[{\"n\":2,\"line\":\"Wants\\nan answer\"},{\"n\":9,\"line\":\"none\"}],\"info\":[{\"n\":2,\"line\":\"twice\"},{\"n\":1,\"line\":\"News\"},{\"n\":0,\"line\":\"zero\"}]}";
        let digest = digest_of(answer, &ids).unwrap();
        assert_eq!(digest.asks.len(), 1);
        assert_eq!((digest.asks[0].id.as_str(), digest.asks[0].line.as_str()), ("b", "Wants an answer"));
        assert_eq!(digest.info.len(), 1);
        assert_eq!(digest.info[0].id, "a");
        assert!(digest_of("no json", &ids).is_err());
    }
}
