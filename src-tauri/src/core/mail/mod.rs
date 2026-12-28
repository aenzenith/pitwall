//! Posta, the core's side (`docs/MAIL.md`): the accounts' watchers, the mail read and held in
//! memory, the outbox, the bonds between a conversation and a project, and what the windows are
//! handed of it. The engine (`crate::mail`) speaks to the servers; nothing here writes a message,
//! an address, a subject or a secret to disk or a log. The one file of Posta's is the bonds'
//! (`mail-bonds.json`), which holds hashes and paths alone (`bonds.rs`).
//!
//! Nothing at all runs while `settings.integrations.mail.on` is false or an account is switched
//! off: no watcher, no connection, no request.
//!
//! Locks: the leaf's (`Mail`) are never held while `Inner` is taken, and `Inner` is never held
//! while one of them is: what is needed of the settings is cloned first.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::*;
use crate::mail as engine;
use crate::mail::classify::to_you;
use crate::mail::rules::{Bind, Rule, RuleKind, Why};
use crate::mail::{Addr, Folder, Header, Problem, Role, Server};
use crate::settings::{MailAccount, MailNotify, MailProvider};

mod accounts;
mod agent;
mod bonds;
mod older;
mod outbox;
mod pilot;
mod read;
mod tools;
mod watch;
#[cfg(test)]
mod tests;

pub use accounts::ImapForm;
pub use outbox::{MailDraft, OutboxView, ParkFailure};
pub(super) use pilot::LIST_MOST as PILOT_MAILS;
pub(super) use read::mime_of;
pub use read::{MailBody, MailItem, MailList, MailScope};
pub(super) use tools::language;
pub use tools::{Contact, Digest, MailPlace, MoveDone, MoveTarget, SavedAll, Unsubscribed};

/// The newest messages of an INBOX (and of a folder shown) kept in memory.
const PAGE: usize = 200;
/// The bodies opened, kept in memory at most.
const BODIES: usize = 20;
/// What the pictures fetched for the bodies held may weigh together, as data URLs; the oldest
/// bodies' are let go first.
const PICTURES_BYTES: usize = 32 * 1024 * 1024;

/// A held body's remote pictures, by address: its data URL, or `None` for one that can't come
/// (gone, refused, too big). One whose time ran out or that found no network isn't kept.
type Pictures = HashMap<String, Option<String>>;
/// The headers read for a list other than an INBOX (a folder, a search), kept for the mail that is
/// opened from it.
const EXTRA: usize = 600;
/// Connecting and each step of a login.
const CONNECT_LIMIT: Duration = Duration::from_secs(20);
/// A work connection is closed after this long unused.
const WORK_IDLE: Duration = Duration::from_secs(5 * 60);
/// An access token is renewed this long before it lapses.
const TOKEN_EARLY_MS: u64 = 2 * 60 * 1000;
/// Each new mail is told of by a banner; more than this at once, the newest.
const TOLD_AT_ONCE: usize = 5;

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// An account's id as Pitwall makes and takes one: letters, digits and `-`, 1 to 40 of them. It
/// names the keyring's item and is a part of each message's id, so nothing else ever is.
pub(crate) fn is_account_id(id: &str) -> bool {
    (1..=40).contains(&id.len()) && id.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

/// A Message-ID as a card keeps one: printable ASCII with no space, at most 998 bytes (a header
/// line's limit).
pub(crate) fn is_message_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 998 && id.bytes().all(|byte| byte.is_ascii_graphic())
}

/// A Message-ID as compared: trimmed of spaces and `<>`.
fn bare(id: &str) -> &str {
    id.trim().trim_start_matches('<').trim_end_matches('>').trim()
}

/// The rules that hold to `mail::rules::valid`, each once: what a backup brings, and what is used.
pub(super) fn valid_rules(rules: Vec<Rule>) -> Vec<Rule> {
    let mut kept: Vec<Rule> = Vec::new();
    for rule in rules {
        if let Ok(rule) = engine::rules::valid(&rule) {
            if !kept.contains(&rule) {
                kept.push(rule);
            }
        }
    }
    kept
}

/* ---------- what the windows are handed ---------- */

/// How an account stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum AccountState {
    #[default]
    Connecting,
    Ok,
    Expired,
    Auth,
    /// Signed in, but the server opened no mailbox (`Problem::NoMailbox`): tried again by itself.
    NoMailbox,
    Offline,
    Off,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountSummary {
    pub id: String,
    pub name: String,
    pub state: AccountState,
    pub unread: u32,
}

/// What the snapshot says of Posta (`Snapshot::mail`, none while it is off): each account's state
/// and unread count, the "for you" unread, the outbox. Counts and
/// the accounts' own names alone: no address, sender or subject.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct MailSummary {
    pub accounts: Vec<AccountSummary>,
    pub fresh: usize,
    pub sending: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Roles {
    pub archive: bool,
    pub sent: bool,
    pub drafts: bool,
    pub trash: bool,
}

/// An account as Settings shows it: never a password or a token, which are the keyring's alone.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MailAccountView {
    pub id: String,
    pub name: String,
    pub sender: String,
    pub address: String,
    pub provider: MailProvider,
    pub on: bool,
    pub state: AccountState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<Problem>,
    pub unread: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub synced_at: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub imap: Option<Server>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub smtp: Option<Server>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    pub signature: String,
    pub roles: Roles,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OAuthBuilt {
    pub google: bool,
    pub microsoft: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectRules {
    pub path: String,
    pub name: String,
    pub rules: Vec<Rule>,
}

/// Settings › Integrations › Posta.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MailView {
    pub on: bool,
    pub overview: bool,
    pub bar: bool,
    pub remote_images: bool,
    pub notify: MailNotify,
    pub oauth: OAuthBuilt,
    pub accounts: Vec<MailAccountView>,
    pub rules: Vec<ProjectRules>,
    pub bonds: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MailFolderView {
    pub account: String,
    pub path: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<Role>,
    pub depth: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unread: Option<u32>,
    pub selectable: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MailPresetView {
    pub provider: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub imap: Option<Server>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub smtp: Option<Server>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<&'static str>,
}

/// What `mail_account_edit` may change; a field left out stays.
#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct AccountPatch {
    pub name: Option<String>,
    pub sender: Option<String>,
    pub signature: Option<String>,
    pub on: Option<bool>,
    pub imap: Option<Server>,
    pub smtp: Option<Server>,
    pub user: Option<String>,
}

/* ---------- what is held in memory ---------- */

/// A message's id as the windows have it: `account:uidvalidity:uid:folder` (the folder last, as it
/// may hold a `:`). Every read and change by an id first checks that the folder's UIDVALIDITY is
/// still the id's (`Imap::select_as`): a mailbox made anew has other messages under the same UIDs.
/// A validity of 0 is one not known (a server that names none) and is taken as it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ItemId {
    account: String,
    validity: u32,
    uid: u32,
    folder: String,
}

impl ItemId {
    fn new(account: &str, folder: &str, validity: u32, uid: u32) -> Self {
        Self { account: account.to_string(), validity, uid, folder: folder.to_string() }
    }

    fn parse(id: &str) -> Option<Self> {
        let mut parts = id.splitn(4, ':');
        let account = parts.next()?;
        let validity = parts.next()?.parse().ok()?;
        let uid = parts.next()?.parse().ok()?;
        let folder = parts.next()?;
        (is_account_id(account) && !folder.is_empty() && !folder.chars().any(char::is_control)).then(|| Self::new(account, folder, validity, uid))
    }

    fn text(&self) -> String {
        format!("{}:{}:{}:{}", self.account, self.validity, self.uid, self.folder)
    }
}

/// A folder's newest messages as read.
#[derive(Debug, Clone, Default)]
struct Page {
    path: String,
    validity: u32,
    /// The UIDNEXT its read saw: a folder past it when it is waited on has new mail (`Imap::idle`).
    next: Option<u32>,
    /// How many messages the folder held as it was read (STATUS's MESSAGES, `\Deleted` ones
    /// too), when known: its list goes on below the page while it holds more than the page.
    exists: Option<u32>,
    headers: Vec<Header>,
}

impl Page {
    fn newest_uid(&self) -> u32 {
        self.headers.iter().map(|header| header.uid).max().unwrap_or(0)
    }

    /// What `Imap::idle` is told was read: the validity, and the UIDNEXT after the newest
    /// message held (a fetch by `n:*` may hold one that came after its SELECT).
    fn known(&self) -> (u32, Option<u32>) {
        let newest = self.newest_uid();
        let next = match self.next {
            Some(next) => Some(next.max(newest.saturating_add(1))),
            None if newest > 0 => Some(newest.saturating_add(1)),
            None => None,
        };
        (self.validity, next)
    }
}

/// An account as its watcher last read it. Memory only.
#[derive(Debug, Clone, Default)]
struct Run {
    state: AccountState,
    problem: Option<Problem>,
    unread: u32,
    synced_at: Option<u64>,
    folders: Vec<Folder>,
    /// Each folder's unseen count, where STATUS gave one.
    counts: HashMap<String, u32>,
    inbox: Option<Page>,
    /// The newest INBOX UID heard of: mail above it is new. None until the first read after a
    /// connect, which tells nothing.
    baseline: Option<u32>,
    gmail: bool,
    /// What lies below a folder's newest page, read as the user came to the end of its list
    /// (`older`): the folders lately scrolled, the latest last.
    older: Vec<older::Older>,
    /// Where each folder's newest page read last ended (its validity, its lowest UID): the floor
    /// its next page starts under.
    floors: HashMap<String, (u32, u32)>,
    /// The messages moved out of their folders lately (folder, validity, UID; `GONE_KEPT` at most):
    /// a page read before a move and merged after it never brings one back.
    gone: VecDeque<(String, u32, u32)>,
}

impl Run {
    fn folder(&self, role: Role) -> Option<&Folder> {
        self.folders.iter().find(|folder| folder.role == Some(role) && folder.selectable)
    }

    fn inbox_path(&self) -> String {
        self.folder(Role::Inbox).map(|folder| folder.path.clone()).unwrap_or_else(|| "INBOX".into())
    }

    /// Where "Arşiv" goes: Gmail's `\All` (the Inbox label dropped), else the `\Archive` folder.
    fn archive(&self) -> Option<&Folder> {
        if self.gmail {
            self.folder(Role::All).or_else(|| self.folder(Role::Archive))
        } else {
            self.folder(Role::Archive)
        }
    }

    fn roles(&self) -> Roles {
        Roles { archive: self.archive().is_some(), sent: self.folder(Role::Sent).is_some(), drafts: self.folder(Role::Drafts).is_some(), trash: self.folder(Role::Trash).is_some() }
    }
}

/// An access token in memory, and when it lapses (ms).
#[derive(Clone)]
struct Access {
    token: String,
    expires_at: u64,
}

/// A file picked to go with a message (`mail_attach_pick`), held until it is sent or discarded,
/// an hour at most.
struct Picked {
    name: String,
    mime: String,
    data: Vec<u8>,
    at: Instant,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PickedView {
    pub token: String,
    pub name: String,
    pub size: usize,
}

/// What came of a pick (`mail_attach_take`): the files held, and the names of those left out.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachTaken {
    pub taken: Vec<PickedView>,
    pub left: Vec<String>,
}

/// A work connection (the page's reads and moves), opened on demand and closed when unused.
#[derive(Default)]
struct Work {
    imap: Option<engine::imap::Imap>,
    used: Option<Instant>,
}

/// A watcher's thread: told to stop by its flag. `key`: what of the account it was started for
/// (its servers, login and provider); another starts once that changes.
struct Watcher {
    stop: Arc<AtomicBool>,
    key: String,
}

/// Posta's leaf on `Core`: never held together with `inner` (see the module's head).
pub(super) struct Mail {
    runs: Mutex<HashMap<String, Run>>,
    /// The bodies opened, the newest last, each with the pictures fetched for it.
    bodies: Mutex<VecDeque<(String, Arc<engine::Body>, Pictures)>>,
    extra: Mutex<VecDeque<(String, Header)>>,
    /// Shared with the threads that park what waited (`Core::mail_park_all`): one that ends after
    /// the quit stopped waiting for it still settles its entry.
    outbox: Arc<Mutex<outbox::Outbox>>,
    /// What sends and parks a message: the engine, or the tests' stand-in.
    post: Mutex<Arc<dyn outbox::Post>>,
    picked: Arc<Mutex<HashMap<String, Picked>>>,
    /// Sent copies a server didn't take, tried again (`Core::mail_sent_retry`). Memory only.
    sent_copies: Mutex<Vec<outbox::SentCopy>>,
    bonds: Mutex<bonds::Kept>,
    /// Each listed project's Git authors (`%ae`, lower case), and when they were read.
    authors: Mutex<HashMap<String, (Instant, HashSet<String>)>>,
    watchers: Mutex<HashMap<String, Watcher>>,
    work: Mutex<HashMap<String, Arc<Mutex<Work>>>>,
    tokens: Mutex<HashMap<String, Access>>,
    /// Held while a refresh token is traded, so two threads never trade one at once (a parking
    /// thread too).
    refreshing: Arc<Mutex<()>>,
    /// A refresh token the provider rotated that the keyring didn't take: held in memory and used
    /// in its place until a later try writes it (`Core::mail_keyring_retry`); its account shows
    /// the `keyring` problem meanwhile. Never written anywhere else.
    unsaved: Arc<Mutex<HashMap<String, String>>>,
    oauth_cancel: AtomicBool,
    oauth_busy: AtomicBool,
    agent: Mutex<Option<agent::Running>>,
    /// The agent's session while it drafts: kept apart as the laps' are (`Core::lap_sessions`).
    agent_sessions: Arc<Mutex<HashSet<String>>>,
    /// The attachment saved last, for "Show in Finder". Memory only.
    saved: Mutex<Option<PathBuf>>,
    /// The moves that can still be taken back (`Core::mail_undo`), the newest last. Memory only.
    undos: Mutex<VecDeque<tools::Undo>>,
    /// The lists left in this run (`Core::mail_unsubscribe`), by List-Id or sender. Memory only.
    unsubscribed: Mutex<HashSet<String>>,
}

impl Mail {
    pub(super) fn load(settings_file: &std::path::Path) -> Self {
        Self {
            runs: Mutex::default(),
            bodies: Mutex::default(),
            extra: Mutex::default(),
            outbox: Arc::default(),
            post: Mutex::new(Arc::new(outbox::Engine)),
            picked: Arc::default(),
            sent_copies: Mutex::default(),
            bonds: Mutex::new(bonds::Kept::load(&bonds::file_of(settings_file))),
            authors: Mutex::default(),
            watchers: Mutex::default(),
            work: Mutex::default(),
            tokens: Mutex::default(),
            refreshing: Arc::default(),
            unsaved: Arc::default(),
            oauth_cancel: AtomicBool::new(false),
            oauth_busy: AtomicBool::new(false),
            agent: Mutex::default(),
            agent_sessions: Arc::default(),
            saved: Mutex::default(),
            undos: Mutex::default(),
            unsubscribed: Mutex::default(),
        }
    }
}

/// The listed projects: the favourites and those added, each once.
pub(super) fn listed(inner: &Inner) -> Vec<String> {
    let mut paths: Vec<String> = Vec::new();
    for path in inner.favourites.iter().map(|favourite| favourite.path.as_str()).chain(inner.settings.added.iter().flatten().map(String::as_str)) {
        if !paths.iter().any(|known| same_path(known, path)) {
            paths.push(path.to_string());
        }
    }
    paths
}

/// What binding a message needs: the bonds and every listed project's rules (held to
/// `rules::valid`), with the muted projects.
struct Binder {
    bonds: engine::bonds::Bonds,
    rules: Vec<(String, Rule)>,
    muted: Vec<String>,
}

impl Binder {
    fn bind(&self, header: &Header) -> Bind {
        if self.bonds.bonds.is_empty() && self.rules.is_empty() {
            return Bind::None;
        }
        engine::rules::bind(header, &self.bonds, &self.rules)
    }

    /// Bound to one project that isn't muted.
    fn bound_loud(&self, header: &Header) -> Option<String> {
        match self.bind(header) {
            Bind::One { path, .. } if !self.muted.iter().any(|muted| same_path(muted, &path)) => Some(path),
            _ => None,
        }
    }
}


/// The thread a message is in, as its root's bare Message-ID: the first of References, else
/// In-Reply-To, else its own.
fn thread_root(header: &Header) -> Option<String> {
    header.references.first().map(String::as_str).or(header.in_reply_to.as_deref()).or(header.message_id.as_deref()).map(|id| bare(id).to_string()).filter(|id| !id.is_empty())
}

/// The name a sender is told by: its display name, else its address.
fn sender(addr: &Addr) -> String {
    let name = addr.name.trim();
    if name.is_empty() { addr.address.trim().to_string() } else { name.to_string() }
}

impl Core {
    /* ---------- the settings ---------- */

    fn mail_settings(&self) -> crate::settings::MailSettings {
        self.lock().settings.integrations.mail.clone()
    }

    fn mail_account(&self, id: &str) -> Option<MailAccount> {
        self.lock().settings.integrations.mail.accounts.iter().find(|account| account.id == id).cloned()
    }

    /// The account, while Posta and the account are on: nothing is asked of a server otherwise.
    fn mail_account_on(&self, id: &str) -> Result<MailAccount, Problem> {
        let inner = self.lock();
        let mail = &inner.settings.integrations.mail;
        let account = mail.accounts.iter().find(|account| account.id == id).ok_or(Problem::NotFound)?;
        if !mail.on || !account.on {
            return Err(Problem::Refused);
        }
        Ok(account.clone())
    }

    fn mail_change(&self, change: impl FnOnce(&mut crate::settings::MailSettings)) {
        change(&mut self.lock().settings.integrations.mail);
        self.save_settings();
    }

    /// Whether `path` is a listed project, and its name.
    fn mail_project(&self, path: &str) -> Option<(String, String)> {
        let inner = self.lock();
        let path = listed(&inner).into_iter().find(|known| same_path(known, path))?;
        let name = super::signals::name_of(&inner, &path);
        Some((path, name))
    }

    fn mail_binder(&self) -> Binder {
        let (rules, muted) = {
            let inner = self.lock();
            let rules: Vec<(String, Rule)> =
                listed(&inner).into_iter().flat_map(|path| inner.settings.project(&path).mail.into_iter().map(move |rule| (path.clone(), rule))).collect();
            (rules, inner.settings.notifications.muted.clone())
        };
        // Each held to the engine's rule as it is used: a file's that no longer holds is no rule.
        let rules = rules.into_iter().filter_map(|(path, rule)| Some((path, engine::rules::valid(&rule).ok()?))).collect();
        Binder { bonds: locked(&self.mail.bonds).bonds.clone(), rules, muted }
    }

    pub fn mail_view(&self) -> MailView {
        let (mail, rules) = {
            let inner = self.lock();
            let rules: Vec<ProjectRules> = listed(&inner)
                .into_iter()
                .filter_map(|path| {
                    let rules = inner.settings.project(&path).mail;
                    (!rules.is_empty()).then(|| ProjectRules { name: super::signals::name_of(&inner, &path), path, rules })
                })
                .collect();
            (inner.settings.integrations.mail.clone(), rules)
        };
        let unsaved: HashSet<String> = locked(&self.mail.unsaved).keys().cloned().collect();
        // Read under the lock, not copied out: a run holds its lists' headers.
        let accounts = {
            let runs = locked(&self.mail.runs);
            mail.accounts.iter().map(|account| account_view(account, runs.get(&account.id), mail.on, unsaved.contains(&account.id))).collect()
        };
        MailView {
            on: mail.on,
            overview: mail.overview,
            bar: mail.bar,
            remote_images: mail.remote_images,
            notify: mail.notify,
            oauth: OAuthBuilt { google: engine::oauth::configured(engine::oauth::Provider::Google), microsoft: engine::oauth::configured(engine::oauth::Provider::Microsoft) },
            accounts,
            rules,
            bonds: locked(&self.mail.bonds).bonds.bonds.len(),
        }
    }

    /// Posta's switch. Off: every watcher and connection goes, and everything read with them; what
    /// waited in the outbox is put into its account's Drafts first.
    pub fn mail_set_on(self: &Arc<Self>, on: bool) -> MailView {
        if !on {
            // One that couldn't be parked stays in the outbox as failed, never sent by itself.
            self.mail_park_all(None, outbox::QUIT_MOST);
        }
        self.mail_change(|mail| mail.on = on);
        if !on {
            self.mail_forget_read(None);
        }
        self.mail_sync_watchers();
        self.mail_recount();
        self.mail_view()
    }

    /// One of Posta's options: `overview`, `bar`, `remoteImages` (true or false) or `notify`
    /// (`mine`, `all` or `off`).
    pub fn mail_option(&self, key: &str, value: &serde_json::Value) -> Result<MailView, Problem> {
        match key {
            "overview" | "bar" | "remoteImages" => {
                let on = value.as_bool().ok_or(Problem::Refused)?;
                self.mail_change(|mail| match key {
                    "overview" => mail.overview = on,
                    "bar" => mail.bar = on,
                    _ => mail.remote_images = on,
                });
            }
            "notify" => {
                let notify: MailNotify = serde_json::from_value(value.clone()).map_err(|_| Problem::Refused)?;
                self.mail_change(|mail| mail.notify = notify);
            }
            _ => return Err(Problem::Refused),
        }
        self.notify();
        Ok(self.mail_view())
    }

    pub fn mail_preset(&self, address: &str) -> MailPresetView {
        let preset = engine::presets::preset(address.trim());
        MailPresetView { provider: preset.provider, imap: preset.imap, smtp: preset.smtp, note: preset.note }
    }

    /// Everything read of `account` (of every account when none) is dropped: its state, its
    /// folders and pages, its bodies, its connection and its token.
    fn mail_forget_read(&self, account: Option<&str>) {
        let of = |id: &str| account.is_none_or(|account| account == id);
        let prefix = |id: &str| account.is_none_or(|account| id.starts_with(&format!("{account}:")));
        locked(&self.mail.runs).retain(|id, _| !of(id));
        locked(&self.mail.bodies).retain(|(id, ..)| !prefix(id));
        locked(&self.mail.extra).retain(|(id, _)| !prefix(id));
        locked(&self.mail.tokens).retain(|id, _| !of(id));
        locked(&self.mail.sent_copies).retain(|copy| account.is_some_and(|account| !copy.of(account)));
        let gone: Vec<Arc<Mutex<Work>>> = {
            let mut work = locked(&self.mail.work);
            let ids: Vec<String> = work.keys().filter(|id| of(id)).cloned().collect();
            ids.into_iter().filter_map(|id| work.remove(&id)).collect()
        };
        // Logged out off this thread: a server that doesn't answer holds no one up.
        if !gone.is_empty() {
            std::thread::spawn(move || {
                for slot in gone {
                    if let Some(imap) = locked(&slot).imap.take() {
                        imap.logout();
                    }
                }
            });
        }
        if account.is_none() {
            locked(&self.mail.authors).clear();
            // A file a mail of the outbox names stays with it (one that couldn't be parked goes
            // back to its composer whole).
            let named = locked(&self.mail.outbox).tokens();
            locked(&self.mail.picked).retain(|token, _| named.contains(token) || read::forward_of(token).is_some_and(|id| named.contains(id)));
        }
    }

    /* ---------- counts ---------- */

    /// The snapshot's summary worked out again from what is read, and the windows told.
    pub(super) fn mail_recount(&self) {
        let mail = self.mail_settings();
        let summary = if mail.on {
            let binder = self.mail_binder();
            let sending = locked(&self.mail.outbox).sending();
            // Read under the lock, not copied out: a run holds its lists' headers.
            summarize(&mail, &locked(&self.mail.runs), &binder, sending)
        } else {
            MailSummary::default()
        };
        let changed = {
            let mut inner = self.lock();
            let changed = inner.mail != summary;
            inner.mail = summary;
            changed
        };
        if changed {
            self.notify();
        }
    }

    /* ---------- the loop ---------- */

    /// Posta's part of the loop: the watchers as the settings say, the outbox's due mail, the
    /// bonds written once they settle and swept once a day, idle connections closed and picked
    /// files that waited an hour dropped.
    pub(super) fn mail_tick(self: &Arc<Self>, tick: u64) {
        // What is due in the outbox goes whatever else holds.
        self.mail_outbox_due();
        self.mail_bonds_tick(tick);
        // A rotated refresh token the keyring didn't take is written again, off this thread.
        if tick.is_multiple_of(30) && !locked(&self.mail.unsaved).is_empty() {
            let core = Arc::clone(self);
            std::thread::spawn(move || core.mail_keyring_retry());
        }
        let on = self.lock().settings.integrations.mail.on;
        if !on && locked(&self.mail.watchers).is_empty() {
            return;
        }
        if tick.is_multiple_of(5) {
            self.mail_sync_watchers();
        }
        if tick.is_multiple_of(30) && !locked(&self.mail.sent_copies).is_empty() {
            let core = Arc::clone(self);
            std::thread::spawn(move || core.mail_sent_retry());
        }
        if tick.is_multiple_of(60) {
            self.mail_sweep();
        }
    }

    /// Closes the work connections unused for `WORK_IDLE`, drops picked files held an hour and
    /// Git authors read half an hour ago.
    fn mail_sweep(&self) {
        let idle: Vec<Arc<Mutex<Work>>> = locked(&self.mail.work).values().cloned().collect();
        let mut gone = Vec::new();
        for slot in idle {
            // One in use is no idle one.
            let Ok(mut work) = slot.try_lock() else {
                continue;
            };
            if work.used.is_some_and(|used| used.elapsed() >= WORK_IDLE) {
                if let Some(imap) = work.imap.take() {
                    gone.push(imap);
                }
                work.used = None;
            }
        }
        if !gone.is_empty() {
            std::thread::spawn(move || gone.into_iter().for_each(engine::imap::Imap::logout));
        }
        // A file an outbox entry names stays while the entry does: it never goes without it.
        let named = locked(&self.mail.outbox).tokens();
        locked(&self.mail.picked).retain(|token, picked| named.contains(token) || read::forward_of(token).is_some_and(|id| named.contains(id)) || picked.at.elapsed() < Duration::from_secs(60 * 60));
        locked(&self.mail.authors).retain(|_, (at, _)| at.elapsed() < read::AUTHORS_FOR);
    }
}

/// An account as Settings shows it, with what its watcher last read. `unsaved`: a refresh token of
/// its is held in memory alone (the keyring refused it), shown as the `keyring` problem.
fn account_view(account: &MailAccount, run: Option<&Run>, on: bool, unsaved: bool) -> MailAccountView {
    let state = if !on || !account.on { AccountState::Off } else { run.map(|run| run.state).unwrap_or_default() };
    let imap_kind = account.provider == MailProvider::Imap;
    MailAccountView {
        id: account.id.clone(),
        name: account.name.clone(),
        sender: account.sender.clone(),
        address: account.address.clone(),
        provider: account.provider,
        on: account.on,
        state,
        problem: run.and_then(|run| run.problem).or(unsaved.then_some(Problem::Keyring)).filter(|_| state != AccountState::Off),
        unread: run.map(|run| run.unread).unwrap_or(0),
        synced_at: run.and_then(|run| run.synced_at),
        imap: account.imap.clone().filter(|_| imap_kind),
        smtp: account.smtp.clone().filter(|_| imap_kind),
        user: imap_kind.then(|| account.user.clone()),
        signature: account.signature.clone(),
        roles: run.map(Run::roles).unwrap_or(Roles { archive: false, sent: false, drafts: false, trash: false }),
    }
}

/// The summary of what is read: an account switched off counts nothing.
fn summarize(mail: &crate::settings::MailSettings, runs: &HashMap<String, Run>, binder: &Binder, sending: usize) -> MailSummary {
    let mut summary = MailSummary { sending, ..MailSummary::default() };
    for account in &mail.accounts {
        let run = runs.get(&account.id).filter(|_| account.on);
        let state = if account.on { run.map(|run| run.state).unwrap_or_default() } else { AccountState::Off };
        summary.accounts.push(AccountSummary { id: account.id.clone(), name: account.name.clone(), state, unread: run.map(|run| run.unread).unwrap_or(0) });
        let Some(page) = run.and_then(|run| run.inbox.as_ref()) else {
            continue;
        };
        for header in &page.headers {
            let yours = to_you(header, &account.address) && !header.bulk;
            if !header.seen && (yours || binder.bound_loud(header).is_some()) {
                summary.fresh += 1;
            }
        }
    }
    summary
}
