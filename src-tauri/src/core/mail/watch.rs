//! Each account's watcher: a thread that connects, reads the folders, the INBOX's newest messages
//! and what Sent answers, then waits on the INBOX (IDLE, 25 minutes at most) and reads what came.
//! The first read after a connect is the baseline and tells nothing; mail that comes after it,
//! unseen and passing the notify filter, is told of through the door (`Core::signal_mail`).
//! Offline or a server's error: again after 30 s, doubling to 5 minutes. A login refused, or a
//! sign-in that no longer holds: the account waits until it is edited or signed in again.
//!
//! Also here: the logins (a password from the keyring, an OAuth access token kept in memory and
//! renewed before it lapses) and the work connections the page's reads go through.

use super::*;
use crate::mail::imap::{Change, Imap};
use crate::mail::Auth;

const BACKOFF_FIRST: Duration = Duration::from_secs(30);
const BACKOFF_MOST: Duration = Duration::from_secs(5 * 60);
/// The longest IDLE: servers drop one at 29 minutes.
const IDLE_MOST: Duration = Duration::from_secs(25 * 60);
/// The folders whose unseen counts are asked for, at most.
const COUNTED: usize = 60;

/// What a watcher was started for: another one starts once this changes.
fn watch_key(account: &MailAccount) -> String {
    serde_json::to_string(&(&account.address, account.provider, &account.imap, &account.user)).unwrap_or_default()
}

/// Waits `span`, or until `stop` is set: whether it was not.
fn pause(stop: &AtomicBool, span: Duration) -> bool {
    let until = Instant::now() + span;
    while Instant::now() < until {
        if stop.load(Ordering::SeqCst) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    !stop.load(Ordering::SeqCst)
}

/// The IMAP server of an account: its own for `imap`, the provider's for OAuth.
pub(super) fn imap_server(account: &MailAccount) -> Result<Server, Problem> {
    match account.provider {
        MailProvider::Imap => account.imap.clone().ok_or(Problem::Refused),
        MailProvider::Google => Ok(engine::oauth::imap_server(engine::oauth::Provider::Google)),
        MailProvider::Microsoft => Ok(engine::oauth::imap_server(engine::oauth::Provider::Microsoft)),
    }
}

pub(super) fn smtp_server(account: &MailAccount) -> Result<Server, Problem> {
    match account.provider {
        MailProvider::Imap => account.smtp.clone().ok_or(Problem::Refused),
        MailProvider::Google => Ok(engine::oauth::smtp_server(engine::oauth::Provider::Google, &account.address)),
        MailProvider::Microsoft => Ok(engine::oauth::smtp_server(engine::oauth::Provider::Microsoft, &account.address)),
    }
}

pub(super) fn provider_of(provider: MailProvider) -> Option<engine::oauth::Provider> {
    match provider {
        MailProvider::Google => Some(engine::oauth::Provider::Google),
        MailProvider::Microsoft => Some(engine::oauth::Provider::Microsoft),
        MailProvider::Imap => None,
    }
}

/// What a login came to: its credentials, the access token to keep in memory, and the newest
/// refresh token while the keyring doesn't hold it (`unsaved`).
pub(super) struct Login {
    pub auth: Auth,
    pub access: Option<Access>,
    pub unsaved: Option<String>,
}

/// An account's login without the core: its password, or an access token (`cached` while it
/// holds, else traded for its refresh token). `pending`: a refresh token the keyring didn't take
/// before, used in the keyring's place (it may hold one the provider no longer takes) and written
/// to it again. A rotated one is put into the keyring; one it doesn't take comes back as
/// `unsaved`, to be held and tried again, never dropped.
pub(super) fn login_of(account: &MailAccount, cached: Option<Access>, pending: Option<&str>) -> Result<Login, Problem> {
    let Some(provider) = provider_of(account.provider) else {
        let password = engine::secret::get(&account.id)?.ok_or(Problem::Auth)?;
        let user = if account.user.trim().is_empty() { account.address.clone() } else { account.user.clone() };
        return Ok(Login { auth: Auth::Password { user, password }, access: None, unsaved: None });
    };
    if let Some(access) = cached.filter(|access| access.expires_at > now_ms() + TOKEN_EARLY_MS) {
        let auth = Auth::OAuth { user: account.address.clone(), token: access.token.clone() };
        return Ok(Login { auth, access: Some(access), unsaved: pending.map(String::from) });
    }
    let refresh = match pending {
        Some(pending) => pending.to_string(),
        None => engine::secret::get(&account.id)?.ok_or(Problem::Expired)?,
    };
    let tokens = engine::oauth::refresh(provider, &refresh)?;
    let rotated = tokens.refresh.as_deref().filter(|rotated| *rotated != refresh);
    let newest = rotated.map(String::from).unwrap_or(refresh);
    let unsaved = if rotated.is_some() || pending.is_some() { engine::secret::put(&account.id, &newest).err().map(|_| newest) } else { None };
    let access = Access { token: tokens.access, expires_at: tokens.expires_at };
    Ok(Login { auth: Auth::OAuth { user: account.address.clone(), token: access.token.clone() }, access: Some(access), unsaved })
}

/// What a login learned of the refresh token kept in `unsaved`: a newest one the keyring didn't
/// take is held; the one it was given (`used`) is let go once the keyring took it. Whether the
/// held set changed.
pub(super) fn note_unsaved(unsaved: &Mutex<HashMap<String, String>>, id: &str, used: Option<&str>, came: Option<String>) -> bool {
    let mut held = locked(unsaved);
    match came {
        Some(token) => held.insert(id.to_string(), token.clone()).as_deref() != Some(token.as_str()),
        None if used.is_some() && held.get(id).map(String::as_str) == used => held.remove(id).is_some(),
        None => false,
    }
}

/// An APPEND, then (without UIDPLUS) the message found by its Message-ID: its folder's validity
/// and UID.
fn append_found(imap: &mut Imap, folder: &str, built: &engine::compose::Built, draft: bool) -> Result<Option<(u32, u32)>, Problem> {
    match imap.append(folder, &built.bytes, draft)? {
        Some(appended) => Ok(Some(appended)),
        None => imap.find(folder, &built.message_id),
    }
}

/// An APPEND that the connection dropped under may have landed: the message is looked for by its
/// Message-ID on a connection of `connect`'s first, appended again only when it isn't there.
pub(super) fn append_once(imap: &mut Imap, connect: impl FnOnce() -> Result<Imap, Problem>, folder: &str, built: &engine::compose::Built, draft: bool) -> Result<Option<(u32, u32)>, Problem> {
    match append_found(imap, folder, built, draft) {
        Err(Problem::Offline | Problem::Timeout) => {
            let mut again = connect()?;
            let came = match again.find(folder, &built.message_id) {
                Ok(Some(found)) => Ok(Some(found)),
                Ok(None) => append_found(&mut again, folder, built, draft),
                Err(problem) => Err(problem),
            };
            again.logout();
            came
        }
        came => came,
    }
}

/// What the user did while `read` was on its way stands over it: a mail moved or deleted meanwhile
/// doesn't come back, and a flag changed meanwhile (`before`: the page as the read began) stays as
/// it was put.
pub(super) fn keep_acts(run: &Run, before: Option<&Page>, read: &mut Page) {
    read.headers.retain(|header| !run.gone.iter().any(|(folder, validity, uid)| *folder == read.path && *validity == read.validity && *uid == header.uid));
    let (Some(before), Some(now)) = (before, run.inbox.as_ref()) else {
        return;
    };
    if before.validity != read.validity || now.validity != read.validity {
        return;
    }
    let flags = |page: &Page| -> HashMap<u32, (bool, bool, bool)> { page.headers.iter().map(|header| (header.uid, (header.seen, header.flagged, header.answered))).collect() };
    let (before, now) = (flags(before), flags(now));
    for header in &mut read.headers {
        if let (Some(was), Some(is)) = (before.get(&header.uid), now.get(&header.uid)) {
            if was != is {
                (header.seen, header.flagged, header.answered) = *is;
            }
        }
    }
}

impl Core {
    /* ---------- logins and connections ---------- */

    /// The account's login, its access token kept in memory and renewed before it lapses. A
    /// sign-in the provider no longer takes is `Expired`.
    pub(super) fn mail_login(&self, account: &MailAccount) -> Result<Auth, Problem> {
        if account.provider == MailProvider::Imap {
            return login_of(account, None, None).map(|login| login.auth);
        }
        let changed = {
            let _trading = locked(&self.mail.refreshing);
            let cached = locked(&self.mail.tokens).get(&account.id).cloned();
            let pending = locked(&self.mail.unsaved).get(&account.id).cloned();
            let login = login_of(account, cached, pending.as_deref())?;
            if let Some(access) = login.access {
                locked(&self.mail.tokens).insert(account.id.clone(), access);
            }
            let changed = note_unsaved(&self.mail.unsaved, &account.id, pending.as_deref(), login.unsaved);
            (login.auth, changed)
        };
        let (auth, changed) = changed;
        if changed {
            // Settings shows the account's `keyring` problem, or no longer.
            self.emit(CoreEvent::MailChanged(account.id.clone()));
        }
        Ok(auth)
    }

    /// The refresh tokens the keyring didn't take, written to it again; each one it takes is let
    /// go and its account's `keyring` problem with it. Skipped while a token is being traded.
    pub(super) fn mail_keyring_retry(&self) {
        let Ok(_trading) = self.mail.refreshing.try_lock() else {
            return;
        };
        let held: Vec<(String, String)> = locked(&self.mail.unsaved).iter().map(|(id, token)| (id.clone(), token.clone())).collect();
        for (id, token) in held {
            if engine::secret::put(&id, &token).is_ok() && note_unsaved(&self.mail.unsaved, &id, Some(&token), None) {
                self.emit(CoreEvent::MailChanged(id));
            }
        }
    }

    /// A new session of the account, logged in.
    pub(super) fn mail_connect(&self, account: &MailAccount) -> Result<Imap, Problem> {
        let server = imap_server(account)?;
        let auth = self.mail_login(account)?;
        Imap::connect(&server, &auth, CONNECT_LIMIT)
    }

    /// `call` on the account's work connection, opened when there is none; a connection that
    /// dropped under it is opened again and `call` run once more. For reads and what may be done
    /// twice alone (a flag set, a message deleted by UID): see `mail_work_once`.
    pub(super) fn mail_work<T>(&self, account: &str, mut call: impl FnMut(&mut Imap) -> Result<T, Problem>) -> Result<T, Problem> {
        self.mail_work_with(account, true, &mut call)
    }

    /// `call` on the account's work connection, never run again on a new one: what isn't safe to
    /// do twice (a COPY, an APPEND, which `mail_append` reconciles by its Message-ID).
    pub(super) fn mail_work_once<T>(&self, account: &str, mut call: impl FnMut(&mut Imap) -> Result<T, Problem>) -> Result<T, Problem> {
        self.mail_work_with(account, false, &mut call)
    }

    fn mail_work_with<T, F: FnMut(&mut Imap) -> Result<T, Problem>>(&self, id: &str, again: bool, call: &mut F) -> Result<T, Problem> {
        self.mail_account_on(id)?;
        // The account's slot, still its own once taken: one switched off, removed or restarted
        // meanwhile was let go, and nothing is asked on it.
        for _ in 0..2 {
            let slot = Arc::clone(locked(&self.mail.work).entry(id.to_string()).or_default());
            let mut work = locked(&slot);
            let account = self.mail_account_on(id)?;
            if !locked(&self.mail.work).get(id).is_some_and(|held| Arc::ptr_eq(held, &slot)) {
                continue;
            }
            let mut reset: Option<String> = None;
            let mut came = Err(Problem::Offline);
            for round in 0..if again { 2 } else { 1 } {
                if round > 0 && !matches!(came, Err(Problem::Offline | Problem::Timeout)) {
                    break;
                }
                if work.imap.is_none() {
                    work.imap = Some(match self.mail_connect(&account) {
                        Ok(imap) => imap,
                        Err(problem) => {
                            came = Err(problem);
                            break;
                        }
                    });
                }
                let Some(imap) = work.imap.as_mut() else {
                    break;
                };
                came = call(imap);
                reset = reset.or(imap.take_reset());
                match came {
                    // What it would read next is unknown: a new connection next time.
                    Err(Problem::Offline | Problem::Timeout) => work.imap = None,
                    _ => work.used = Some(Instant::now()),
                }
            }
            drop(work);
            if let Some(folder) = reset {
                self.mail_drop_folder(id, &folder);
            }
            return came;
        }
        Err(Problem::Offline)
    }

    /// A message appended to an account's folder, never twice (`append_once`): its folder's
    /// validity and UID, when the server tells them or the message is found.
    pub(super) fn mail_append(&self, account: &str, folder: &str, built: &engine::compose::Built, draft: bool) -> Result<Option<(u32, u32)>, Problem> {
        let came = self.mail_work_once(account, |imap| append_found(imap, folder, built, draft));
        match came {
            Err(Problem::Offline | Problem::Timeout) => self.mail_work_once(account, |imap| match imap.find(folder, &built.message_id)? {
                Some(found) => Ok(Some(found)),
                None => append_found(imap, folder, built, draft),
            }),
            came => came,
        }
    }

    /// `mail_append` of a message that may be in the folder already (one whose first APPEND ended
    /// without its answer): appended only once a look for its Message-ID found none.
    pub(super) fn mail_append_missing(&self, account: &str, folder: &str, built: &engine::compose::Built) -> Result<(), Problem> {
        if self.mail_work(account, |imap| imap.find(folder, &built.message_id))?.is_some() {
            return Ok(());
        }
        self.mail_append(account, folder, built, false).map(|_| ())
    }

    /// A folder found made anew (its UIDVALIDITY changed): what is held of it named other
    /// messages, and goes; the watcher reads the INBOX again as it next looks at it.
    pub(super) fn mail_drop_folder(&self, account: &str, folder: &str) {
        if let Some(page) = locked(&self.mail.runs).get_mut(account).and_then(|run| run.inbox.as_mut()).filter(|page| page.path == folder) {
            page.headers.clear();
        }
        let of = |id: &str| ItemId::parse(id).is_some_and(|held| held.account == account && held.folder == folder);
        locked(&self.mail.extra).retain(|(id, _)| !of(id));
        locked(&self.mail.bodies).retain(|(id, ..)| !of(id));
        self.mail_recount();
        self.emit(CoreEvent::MailChanged(account.to_string()));
    }

    /* ---------- the watchers ---------- */

    /// Starts a watcher for each account that is on and has none (or one started for other
    /// servers), and stops those no longer wanted: Posta off, an account off or gone.
    pub(super) fn mail_sync_watchers(self: &Arc<Self>) {
        let mail = self.mail_settings();
        let wanted: HashMap<String, String> = if mail.on { mail.accounts.iter().filter(|account| account.on).map(|account| (account.id.clone(), watch_key(account))).collect() } else { HashMap::new() };

        let (start, stopped): (Vec<(String, Arc<AtomicBool>)>, Vec<String>) = {
            let mut watchers = locked(&self.mail.watchers);
            let mut stopped = Vec::new();
            watchers.retain(|id, watcher| {
                let keep = wanted.get(id) == Some(&watcher.key);
                if !keep {
                    watcher.stop.store(true, Ordering::SeqCst);
                    stopped.push(id.clone());
                }
                keep
            });
            let mut start = Vec::new();
            for (id, key) in &wanted {
                if !watchers.contains_key(id) {
                    let stop = Arc::new(AtomicBool::new(false));
                    watchers.insert(id.clone(), Watcher { stop: Arc::clone(&stop), key: key.clone() });
                    start.push((id.clone(), stop));
                }
            }
            (start, stopped)
        };

        for id in &stopped {
            if !wanted.contains_key(id) {
                self.mail_forget_read(Some(id));
            }
        }
        for (id, stop) in start {
            let core = Arc::clone(self);
            std::thread::spawn(move || core.mail_watch(&id, &stop));
        }
        if !stopped.is_empty() {
            self.mail_recount();
        }
    }

    /// The account's watcher stops and starts again: its password or sign-in was given anew.
    pub(super) fn mail_restart(self: &Arc<Self>, id: &str) {
        if let Some(watcher) = locked(&self.mail.watchers).remove(id) {
            watcher.stop.store(true, Ordering::SeqCst);
        }
        locked(&self.mail.tokens).remove(id);
        if let Some(slot) = locked(&self.mail.work).remove(id) {
            std::thread::spawn(move || {
                if let Some(imap) = locked(&slot).imap.take() {
                    imap.logout();
                }
            });
        }
        self.mail_sync_watchers();
    }

    /// The account's state, unless its watcher was told to stop (switched off, removed, started
    /// anew): what it says then is no longer the account's.
    fn mail_state(&self, id: &str, stop: &AtomicBool, state: AccountState, problem: Option<Problem>) {
        {
            let mut runs = locked(&self.mail.runs);
            if stop.load(Ordering::SeqCst) {
                return;
            }
            let run = runs.entry(id.to_string()).or_default();
            if run.state == state && run.problem == problem {
                return;
            }
            run.state = state;
            run.problem = problem;
        }
        self.mail_recount();
        self.emit(CoreEvent::MailChanged(id.to_string()));
    }

    /// The watcher's thread.
    fn mail_watch(self: &Arc<Self>, id: &str, stop: &AtomicBool) {
        let mut wait = BACKOFF_FIRST;
        let mut first = true;
        while !stop.load(Ordering::SeqCst) {
            let Ok(account) = self.mail_account_on(id) else {
                return;
            };
            // A mailbox that didn't open is tried again quietly: its warning stays up meanwhile.
            let quiet = !first && locked(&self.mail.runs).get(id).is_some_and(|run| run.state == AccountState::NoMailbox);
            first = false;
            if !quiet {
                self.mail_state(id, stop, AccountState::Connecting, None);
            }
            let problem = match self.mail_connect(&account) {
                Ok(mut imap) => {
                    let ended = self.mail_follow(&account, &mut imap, stop);
                    if ended.is_ok() {
                        imap.logout();
                        return;
                    }
                    wait = BACKOFF_FIRST;
                    ended.err()
                }
                Err(problem) => Some(problem),
            };
            match problem {
                // The account waits until it is edited or signed in again (`mail_restart`).
                Some(Problem::Auth) => return self.mail_state(id, stop, AccountState::Auth, Some(Problem::Auth)),
                Some(Problem::Expired) => return self.mail_state(id, stop, AccountState::Expired, Some(Problem::Expired)),
                Some(Problem::Keyring) => return self.mail_state(id, stop, AccountState::Auth, Some(Problem::Keyring)),
                // Waits for the user to turn IMAP on, tried again as an offline one is.
                Some(Problem::NoMailbox) => self.mail_state(id, stop, AccountState::NoMailbox, Some(Problem::NoMailbox)),
                // Switched off meanwhile.
                Some(Problem::Refused) | None => return,
                Some(problem) => self.mail_state(id, stop, AccountState::Offline, Some(problem)),
            }
            if !pause(stop, wait) {
                return;
            }
            wait = (wait * 2).min(BACKOFF_MOST);
        }
    }

    /// One connection's life: the first read, then IDLE and what comes. Ok when told to stop.
    fn mail_follow(self: &Arc<Self>, account: &MailAccount, imap: &mut Imap, stop: &AtomicBool) -> Result<(), Problem> {
        let inbox = self.mail_read_all(account, imap, stop)?;
        loop {
            if stop.load(Ordering::SeqCst) {
                return Ok(());
            }
            // What was read last: the folder past it when IDLE selects it is read at once.
            let (validity, next) = locked(&self.mail.runs).get(&account.id).and_then(|run| run.inbox.as_ref().map(Page::known)).unwrap_or((0, None));
            match imap.idle(&inbox, IDLE_MOST, stop, validity, next)? {
                Change::Stopped => return Ok(()),
                Change::Changed => self.mail_read_new(account, imap, stop)?,
                // A full read now and then: flags changed elsewhere, what Sent answers; and, as a
                // `since` would, the mail above the baseline told of.
                Change::Timeout => {
                    self.mail_read_all(account, imap, stop)?;
                }
            }
        }
    }

    /// The folders, the INBOX's newest messages and the unseen counts. New mail
    /// since the baseline is told of, what came while the connection was down (the computer asleep)
    /// too; an account's first read sets the baseline and tells of nothing.
    /// The INBOX's path comes back. A watcher told to stop asks nothing more and keeps nothing of
    /// what it read (`Refused`).
    fn mail_read_all(&self, account: &MailAccount, imap: &mut Imap, stop: &AtomicBool) -> Result<String, Problem> {
        let go_on = || if stop.load(Ordering::SeqCst) { Err(Problem::Refused) } else { Ok(()) };
        go_on()?;
        let folders = imap.folders()?;
        let gmail = imap.gmail();
        let probe = Run { folders: folders.clone(), gmail, ..Run::default() };
        let inbox = probe.inbox_path();
        go_on()?;
        let before = locked(&self.mail.runs).get(&account.id).and_then(|run| run.inbox.clone());
        let page = imap.page(&inbox, PAGE)?;
        go_on()?;
        let mut counts = HashMap::new();
        for folder in folders.iter().filter(|folder| folder.selectable).take(COUNTED) {
            if folder.path == inbox {
                continue;
            }
            go_on()?;
            if let Ok((unseen, _)) = imap.status(&folder.path) {
                counts.insert(folder.path.clone(), unseen);
            }
        }
        let unread = page.unseen.unwrap_or_else(|| page.headers.iter().filter(|header| !header.seen).count() as u32);
        counts.insert(inbox.clone(), unread);

        let mut read = Page { path: inbox.clone(), validity: page.uid_validity, next: page.uid_next, exists: Some(page.exists), headers: page.headers };
        let fresh = {
            let mut runs = locked(&self.mail.runs);
            // Checked under the lock that `mail_forget_read` takes after the flag is set.
            go_on()?;
            let run = runs.entry(account.id.clone()).or_default();
            keep_acts(run, before.as_ref(), &mut read);
            let same = run.inbox.as_ref().is_some_and(|known| known.validity == read.validity);
            let (fresh, baseline) = match run.baseline {
                Some(baseline) if same => {
                    let fresh: Vec<Header> = read.headers.iter().filter(|header| header.uid > baseline && !header.seen).cloned().collect();
                    (fresh, baseline.max(read.newest_uid()))
                }
                // The account's first read, or a mailbox made anew: the baseline, nothing told.
                _ => (Vec::new(), read.newest_uid()),
            };
            // What was read below a list's page outlives a reconnect: a validity changed meanwhile drops it.
            let (older, floors, gone) = (std::mem::take(&mut run.older), std::mem::take(&mut run.floors), std::mem::take(&mut run.gone));
            *run = Run { state: AccountState::Ok, problem: None, unread, synced_at: Some(now_ms()), folders, counts, inbox: Some(read), baseline: Some(baseline), gmail, older, floors, gone };
            fresh
        };
        self.mail_tell(account, &inbox, fresh);
        self.mail_recount();
        self.emit(CoreEvent::MailChanged(account.id.clone()));
        Ok(inbox)
    }

    /// What came to the INBOX since the newest message known; a change that brought nothing new
    /// (a flag, a message gone) reads the page again.
    fn mail_read_new(&self, account: &MailAccount, imap: &mut Imap, stop: &AtomicBool) -> Result<(), Problem> {
        let go_on = || if stop.load(Ordering::SeqCst) { Err(Problem::Refused) } else { Ok(()) };
        let known = locked(&self.mail.runs).get(&account.id).and_then(|run| run.inbox.clone()).unwrap_or_default();
        let inbox = if known.path.is_empty() { "INBOX".to_string() } else { known.path.clone() };
        go_on()?;
        let came = imap.since(&inbox, known.validity, known.newest_uid())?;
        // A new validity is a new mailbox: its newest page stands for itself, and nothing in it is
        // told of.
        let renewed = came.uid_validity != known.validity;
        let (headers, validity, next, came_new) = if renewed {
            (came.headers, came.uid_validity, came.uid_next, false)
        } else if !came.headers.is_empty() {
            let new: HashSet<u32> = came.headers.iter().map(|header| header.uid).collect();
            let mut merged = came.headers;
            merged.extend(known.headers.iter().filter(|header| !new.contains(&header.uid)).cloned());
            (merged, known.validity, came.uid_next, true)
        } else {
            go_on()?;
            let page = imap.page(&inbox, PAGE)?;
            let renewed = page.uid_validity != known.validity;
            (page.headers, page.uid_validity, page.uid_next, !renewed)
        };
        go_on()?;
        let status = imap.status(&inbox).ok();
        let unread = status.map(|(unseen, _)| unseen);
        let exists = status.map(|(_, exists)| exists);

        let fresh = {
            let mut runs = locked(&self.mail.runs);
            go_on()?;
            let run = runs.entry(account.id.clone()).or_default();
            let mut read = Page { path: inbox.clone(), validity, next, exists, headers };
            keep_acts(run, Some(&known), &mut read);
            read.headers.sort_by_key(|header| std::cmp::Reverse(header.uid));
            read.headers.truncate(PAGE);
            let fresh: Vec<Header> = match run.baseline {
                Some(baseline) if came_new => read.headers.iter().filter(|header| header.uid > baseline && !header.seen).cloned().collect(),
                _ => Vec::new(),
            };
            run.baseline = Some(if came_new { run.baseline.unwrap_or(0).max(read.newest_uid()) } else { read.newest_uid() });
            if let Some(unread) = unread {
                run.unread = unread;
                run.counts.insert(inbox.clone(), unread);
            }
            run.inbox = Some(read);
            run.synced_at = Some(now_ms());
            fresh
        };
        self.mail_tell(account, &inbox, fresh);
        self.mail_recount();
        self.emit(CoreEvent::MailChanged(account.id.clone()));
        Ok(())
    }

    /// New mail through the door, as the notify setting says: `mine` is mail to the user from a
    /// person, or bound to a project that isn't muted; `all`, every one; `off`, none. A banner
    /// names the sender and the subject; its click opens the mail.
    fn mail_tell(&self, account: &MailAccount, inbox: &str, fresh: Vec<Header>) {
        if fresh.is_empty() {
            return;
        }
        let notify = self.mail_settings().notify;
        if notify == MailNotify::Off {
            return;
        }
        let binder = self.mail_binder();
        let validity = locked(&self.mail.runs).get(&account.id).and_then(|run| run.inbox.as_ref().map(|page| page.validity)).unwrap_or(0);
        let mut told: Vec<(Header, Bind)> = fresh
            .into_iter()
            .map(|header| {
                let bind = binder.bind(&header);
                if matches!(bind, Bind::One { why: Why::Thread, .. }) {
                    self.mail_bonds_touch(&header);
                }
                (header, bind)
            })
            .filter(|(header, bind)| {
                let bound = matches!(bind, Bind::One { path, .. } if !binder.muted.iter().any(|muted| same_path(muted, path)));
                notify == MailNotify::All || bound || (to_you(header, &account.address) && !header.bulk)
            })
            .collect();
        told.sort_by_key(|(header, _)| std::cmp::Reverse(header.uid));
        told.truncate(TOLD_AT_ONCE);
        for (header, bind) in told {
            let (path, name) = match bind {
                Bind::One { path, .. } => (path.clone(), self.project_name(&path)),
                _ => (String::new(), t!("core.mail.posta")),
            };
            let who = sender(&header.from);
            let subject = if header.subject.trim().is_empty() { t!("core.mail.noSubject") } else { header.subject.clone() };
            let signal = crate::core::signals::Signal { kind: SignalKind::MailNew, path, name, detail: Some(who.clone()), agent: Agent::default() };
            let item = ItemId::new(&account.id, inbox, validity, header.uid).text();
            self.signal_mail(signal, &item, who, subject);
        }
    }
}
