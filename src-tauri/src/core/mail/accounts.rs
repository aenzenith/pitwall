//! Posta's accounts: added with a password (tested first: an IMAP login and an SMTP login) or
//! signed in with Google or Microsoft in the browser; edited, given a new password or a new
//! sign-in, removed. The secret goes into the keyring under the account's id and nowhere else;
//! nothing is kept of an account that couldn't be added.

use super::*;
use crate::mail::Auth;

/// A sign-in in the browser waits this long at most.
const SIGN_IN_MOST: Duration = Duration::from_secs(5 * 60);

/// What the add dialog gives for an `imap` account.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImapForm {
    pub name: String,
    pub sender: String,
    pub address: String,
    pub user: String,
    pub password: String,
    pub imap: Server,
    pub smtp: Server,
}

/// An address as an account takes one: trimmed, with one `@` between two parts, no space.
fn plain_address(address: &str) -> Option<String> {
    let address = address.trim();
    let (local, domain) = address.split_once('@')?;
    let fits = !local.is_empty() && domain.contains('.') && !domain.contains('@') && !address.chars().any(|c| c.is_whitespace() || c.is_control());
    (fits && address.len() <= 254).then(|| address.to_string())
}

/// A host as a server takes one.
fn plain_server(server: &Server) -> bool {
    let host = server.host.trim();
    !host.is_empty() && host.len() <= 253 && host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '[' | ']')) && server.port != 0
}

/// A name or a signature as kept: one line for a name.
fn one_line(text: &str, most: usize) -> String {
    text.chars().filter(|c| !c.is_control()).take(most).collect::<String>().trim().to_string()
}

/// The page the browser shows once the sign-in came back, in the user's language.
fn signed_in_page() -> String {
    let title = t!("core.mail.oauth.title");
    let body = t!("core.mail.oauth.body");
    let escape = |text: &str| text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>{title}</title><style>body{{font:15px -apple-system,system-ui,sans-serif;background:#0b0d12;color:#e8eaf0;display:grid;place-items:center;height:100vh;margin:0}}main{{text-align:center}}h1{{font-size:20px;font-weight:600}}</style></head><body><main><h1>{title}</h1><p>{body}</p></main></body></html>",
        title = escape(&title),
        body = escape(&body)
    )
}

impl Core {
    fn mail_view_of(&self, id: &str) -> Result<MailAccountView, Problem> {
        self.mail_view().accounts.into_iter().find(|account| account.id == id).ok_or(Problem::NotFound)
    }

    /// A new account made with `make`, its secret put into the keyring: refused when the address
    /// is an account already. Nothing is kept when the keyring takes nothing.
    fn mail_account_new(self: &Arc<Self>, account: MailAccount, secret: &str) -> Result<MailAccountView, Problem> {
        let known = self.mail_settings().accounts.iter().any(|other| other.address.eq_ignore_ascii_case(&account.address));
        if known {
            return Err(Problem::Refused);
        }
        engine::secret::put(&account.id, secret)?;
        let id = account.id.clone();
        self.mail_change(|mail| mail.accounts.push(account));
        self.mail_sync_watchers();
        self.mail_recount();
        self.mail_view_of(&id)
    }

    /// An account with a password: its IMAP login and its SMTP login tried first.
    pub fn mail_account_add_imap(self: &Arc<Self>, form: ImapForm) -> Result<MailAccountView, Problem> {
        let address = plain_address(&form.address).ok_or(Problem::Refused)?;
        if form.password.is_empty() || !plain_server(&form.imap) || !plain_server(&form.smtp) {
            return Err(Problem::Refused);
        }
        let user = if form.user.trim().is_empty() { address.clone() } else { one_line(&form.user, 254) };
        let auth = Auth::Password { user: user.clone(), password: form.password.clone() };
        let imap = engine::imap::Imap::connect(&form.imap, &auth, CONNECT_LIMIT)?;
        imap.logout();
        engine::smtp::verify(&form.smtp, &auth, CONNECT_LIMIT)?;
        let name = one_line(&form.name, 80);
        let account = MailAccount {
            id: crate::start::new_uuid(),
            name: if name.is_empty() { address.clone() } else { name },
            sender: one_line(&form.sender, 80),
            address,
            provider: MailProvider::Imap,
            on: true,
            imap: Some(form.imap),
            smtp: Some(form.smtp),
            user,
            signature: String::new(),
        };
        self.mail_account_new(account, &form.password)
    }

    /// A sign-in in the browser (Google, Microsoft): its tokens, `hint` the address expected.
    fn mail_sign_in(self: &Arc<Self>, provider: engine::oauth::Provider, hint: Option<&str>) -> Result<engine::oauth::Tokens, Problem> {
        if !engine::oauth::configured(provider) {
            return Err(Problem::NoOAuth);
        }
        if self.mail.oauth_busy.swap(true, Ordering::SeqCst) {
            return Err(Problem::Busy);
        }
        self.mail.oauth_cancel.store(false, Ordering::SeqCst);
        let came = engine::oauth::Flow::begin(provider, hint).and_then(|flow| {
            self.open_url(flow.url()).map_err(|_| Problem::Refused)?;
            flow.finish(SIGN_IN_MOST, &self.mail.oauth_cancel, &signed_in_page())
        });
        self.mail.oauth_busy.store(false, Ordering::SeqCst);
        came
    }

    /// An account signed in with Google or Microsoft: its refresh token into the keyring, its
    /// access token kept in memory.
    pub fn mail_account_add_oauth(self: &Arc<Self>, provider: MailProvider, name: &str, sender: &str) -> Result<MailAccountView, Problem> {
        let kind = watch::provider_of(provider).ok_or(Problem::Refused)?;
        let tokens = self.mail_sign_in(kind, None)?;
        let address = tokens.email.as_deref().and_then(plain_address).ok_or(Problem::Auth)?;
        let refresh = tokens.refresh.clone().ok_or(Problem::Auth)?;
        let name = one_line(name, 80);
        let account = MailAccount {
            id: crate::start::new_uuid(),
            name: if name.is_empty() { address.clone() } else { name },
            sender: one_line(sender, 80),
            address,
            provider,
            on: true,
            imap: None,
            smtp: None,
            user: String::new(),
            signature: String::new(),
        };
        locked(&self.mail.tokens).insert(account.id.clone(), Access { token: tokens.access.clone(), expires_at: tokens.expires_at });
        let added = self.mail_account_new(account.clone(), &refresh);
        if added.is_err() {
            locked(&self.mail.tokens).remove(&account.id);
        }
        added
    }

    /// The sign-in under way gives up.
    pub fn mail_oauth_cancel(&self) {
        self.mail.oauth_cancel.store(true, Ordering::SeqCst);
    }

    /// An account's name, sender's name (which may be emptied), signature, switch, servers or login name. Servers or a login changed,
    /// its watcher starts again; switched off, what waited to be sent goes into its Drafts.
    pub fn mail_account_edit(self: &Arc<Self>, id: &str, patch: AccountPatch) -> Result<MailAccountView, Problem> {
        let account = self.mail_account(id).ok_or(Problem::NotFound)?;
        if patch.imap.as_ref().is_some_and(|server| !plain_server(server)) || patch.smtp.as_ref().is_some_and(|server| !plain_server(server)) {
            return Err(Problem::Refused);
        }
        if patch.on == Some(false) && account.on {
            self.mail_park_all(Some(id), outbox::QUIT_MOST);
        }
        let imap_kind = account.provider == MailProvider::Imap;
        self.mail_change(|mail| {
            let Some(account) = mail.accounts.iter_mut().find(|account| account.id == id) else {
                return;
            };
            if let Some(name) = &patch.name {
                let name = one_line(name, 80);
                if !name.is_empty() {
                    account.name = name;
                }
            }
            if let Some(sender) = &patch.sender {
                account.sender = one_line(sender, 80);
            }
            if let Some(signature) = &patch.signature {
                account.signature = signature.chars().take(4000).collect();
            }
            if let Some(on) = patch.on {
                account.on = on;
            }
            if imap_kind {
                if let Some(imap) = &patch.imap {
                    account.imap = Some(imap.clone());
                }
                if let Some(smtp) = &patch.smtp {
                    account.smtp = Some(smtp.clone());
                }
                if let Some(user) = &patch.user {
                    account.user = one_line(user, 254);
                }
            }
        });
        let edited = self.mail_account(id).ok_or(Problem::NotFound)?;
        if !edited.on {
            self.mail_forget_read(Some(id));
        }
        // A login refused waits for an edit: the edit is its new try.
        let waiting = locked(&self.mail.runs).get(id).is_some_and(|run| matches!(run.state, AccountState::Auth));
        if waiting || edited.imap != account.imap || edited.user != account.user {
            self.mail_restart(id);
        } else {
            self.mail_sync_watchers();
        }
        self.mail_recount();
        self.mail_view_of(id)
    }

    /// An `imap` account's new password, tried before it is kept.
    pub fn mail_account_password(self: &Arc<Self>, id: &str, password: &str) -> Result<MailAccountView, Problem> {
        let account = self.mail_account(id).ok_or(Problem::NotFound)?;
        if account.provider != MailProvider::Imap || password.is_empty() {
            return Err(Problem::Refused);
        }
        let user = if account.user.trim().is_empty() { account.address.clone() } else { account.user.clone() };
        let auth = Auth::Password { user, password: password.to_string() };
        let imap = engine::imap::Imap::connect(account.imap.as_ref().ok_or(Problem::Refused)?, &auth, CONNECT_LIMIT)?;
        imap.logout();
        engine::smtp::verify(account.smtp.as_ref().ok_or(Problem::Refused)?, &auth, CONNECT_LIMIT)?;
        engine::secret::put(id, password)?;
        self.mail_restart(id);
        self.mail_view_of(id)
    }

    /// An OAuth account signed in again (its sign-in no longer held): the same address only.
    pub fn mail_account_renew(self: &Arc<Self>, id: &str) -> Result<MailAccountView, Problem> {
        let account = self.mail_account(id).ok_or(Problem::NotFound)?;
        let kind = watch::provider_of(account.provider).ok_or(Problem::Refused)?;
        let tokens = self.mail_sign_in(kind, Some(&account.address))?;
        let same = tokens.email.as_deref().is_some_and(|email| email.trim().eq_ignore_ascii_case(&account.address));
        if !same {
            return Err(Problem::Refused);
        }
        let refresh = tokens.refresh.clone().ok_or(Problem::Auth)?;
        {
            // A token the keyring didn't take before is outdone by this one.
            let _trading = locked(&self.mail.refreshing);
            engine::secret::put(id, &refresh)?;
            locked(&self.mail.unsaved).remove(id);
        }
        self.mail_restart(id);
        locked(&self.mail.tokens).insert(id.to_string(), Access { token: tokens.access, expires_at: tokens.expires_at });
        self.mail_view_of(id)
    }

    /// An account whose mailbox didn't open, tried again at once (the user turned IMAP on).
    pub fn mail_account_retry(self: &Arc<Self>, id: &str) -> Result<MailAccountView, Problem> {
        let account = self.mail_account(id).ok_or(Problem::NotFound)?;
        if !account.on {
            return Err(Problem::Refused);
        }
        self.mail_restart(id);
        self.mail_view_of(id)
    }

    /// An account gone: its watcher, what was read of it, its keyring item. What waited to be sent
    /// goes into its Drafts first, as when it is switched off; one that can't be put there keeps
    /// the account, and comes back to its composer.
    pub fn mail_account_remove(self: &Arc<Self>, id: &str) -> Result<MailView, Problem> {
        if self.mail_account(id).is_none() {
            return Err(Problem::NotFound);
        }
        if let Some(failure) = self.mail_park_all(Some(id), outbox::QUIT_MOST).into_iter().next() {
            return Err(failure.problem.unwrap_or(Problem::Server));
        }
        self.mail_change(|mail| mail.accounts.retain(|account| account.id != id));
        self.mail_sync_watchers();
        self.mail_forget_read(Some(id));
        {
            // Under the trading lock: a login under way (a parking thread's too) puts no token of
            // it back after this.
            let _trading = locked(&self.mail.refreshing);
            locked(&self.mail.unsaved).remove(id);
            engine::secret::forget(id)?;
        }
        self.emit(CoreEvent::MailOutbox(locked(&self.mail.outbox).view()));
        self.mail_recount();
        Ok(self.mail_view())
    }
}
