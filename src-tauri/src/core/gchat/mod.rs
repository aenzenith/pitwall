//! Google Chat, the core's side (`docs/planlar/GOOGLE-CHAT.md`): the sign-in, what is read and held
//! in memory, the messages on their way, the chats bound to projects and what an agent asks to
//! write there. The engine (`crate::gchat`) speaks to Google; nothing here writes a message, a
//! name, an address or a secret to disk or a log.
//!
//! Nothing runs while `settings.integrations.gchat.on` is false or no one is signed in: no request,
//! no thread. Google's own stream of events needs a server, which Pitwall has none of, so the chats
//! are asked for (`watch.rs`).
//!
//! Locks: the leaf's (`GChat`) are never held while `Inner` is taken, nor across a request.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::mail::listed;
use super::*;
use crate::gchat as engine;
use crate::gchat::api::{Api, RawAvailability, RawMembership, RawSection, RawSpace, RawTold, Someone};
use crate::gchat::{millis, names, rfc3339, Problem};
use crate::mail::oauth;
use crate::settings::{ChatKind, ChatRight, GChatAccount, GChatNotify, GChatSettings, ProjectChat};

mod ask;
mod bonds;
mod draft;
mod files;
mod outbox;
mod reach;
mod read;
mod shape;
mod spaces;
mod watch;

pub(super) use ask::{failed, Asked, Deed, Ended, Reach, Wanted};
pub use ask::{Answered, AskView};
pub(super) use bonds::brought;
pub use bonds::Bound;
#[cfg(test)]
pub use bonds::EVERYWHERE;
pub use files::{HeldView, Taken};
pub use outbox::{Compose, OutView, Unsent};
pub use read::{FoundList, Talk};
pub use shape::{FileView, Msg};
pub use spaces::{Drive, NewSpace, SpaceInfo, StatusChange};

/// A sign-in in the browser waits this long at most.
const SIGN_IN_MOST: Duration = Duration::from_secs(5 * 60);
/// An access token is renewed this long before it lapses.
const TOKEN_EARLY_MS: u64 = 2 * 60 * 1000;
/// The longest the requests rest after Google said there are too many, or failed.
const REST_MOST: u64 = 64;

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// How the sign-in stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum Stand {
    /// No one is signed in.
    #[default]
    Out,
    Connecting,
    Ok,
    Offline,
    /// The sign-in no longer holds.
    Expired,
    /// Google refuses the app itself (an API not on, the project's rules, the company's).
    Refused,
}

/// What the snapshot says of Google Chat (`Snapshot::gchat`, none while it is off): counts and how
/// it stands, never a name, a chat or a word.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GChatSummary {
    pub stand: Stand,
    /// Chats with something unread, the muted ones left out.
    pub unread: usize,
    /// Of those, the ones that want the user: direct messages, and messages that name them.
    pub fresh: usize,
    /// Messages of agents that wait for a yes.
    pub asks: usize,
}

/// Settings › Integrations › Google Chat.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GChatView {
    pub on: bool,
    pub stand: Stand,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<Problem>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<GChatAccount>,
    /// This build carries Pitwall's own Google client.
    pub built: bool,
    pub own_client: bool,
    /// The head of the client's id the user gave, never its secret.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client: Option<String>,
    /// The permissions the user didn't give, each as Google names it.
    pub missing: Vec<String>,
    pub notify: GChatNotify,
    pub notify_text: bool,
    pub overview: bool,
    pub bar: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub synced_at: Option<u64>,
    pub bound: Vec<Bound>,
}

/// Someone as they are drawn.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Person {
    pub user: String,
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub email: String,
    /// There is a picture to ask for (`gchat_photo`).
    pub photo: bool,
    pub app: bool,
}

/// What is known of a user of Google's, by `users/…`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Known {
    name: String,
    email: String,
    photo: String,
    app: bool,
    /// People was asked for the name and had none.
    asked: bool,
}

/// A chat as it is held.
#[derive(Debug, Clone, Default)]
struct Room {
    raw: RawSpace,
    members: Option<(Instant, Vec<RawMembership>)>,
    /// When the user last read it, once known.
    read_at: Option<u64>,
    /// The mark was set here at this moment: an answer asked for before it is older than it.
    marked: Option<Instant>,
    told: Option<RawTold>,
    told_at: Option<Instant>,
    /// Its newest messages, the newest last.
    recent: Vec<Msg>,
    /// `last_active_time` as it stood when the newest messages were read.
    peeked: Option<String>,
    peeked_at: Option<Instant>,
    /// Google wouldn't let its messages be read: not looked at again before this moment.
    shut_until: Option<Instant>,
    /// Opened from here, and not in Google's list yet: one nothing was said in isn't.
    made: Option<Instant>,
    /// The newest message heard of: a later one is new. None before the first look, which tells of
    /// nothing.
    heard: Option<u64>,
}

impl Room {
    fn kind(&self) -> ChatKind {
        match self.raw.space_type.as_str() {
            "DIRECT_MESSAGE" if self.raw.single_user_bot_dm => ChatKind::App,
            "DIRECT_MESSAGE" => ChatKind::Direct,
            "GROUP_CHAT" => ChatKind::Group,
            _ => ChatKind::Space,
        }
    }

    fn threaded(&self) -> bool {
        self.raw.space_threading_state == "THREADED_MESSAGES"
    }

    fn muted(&self) -> bool {
        self.told.as_ref().is_some_and(|told| told.mute_setting == "MUTED")
    }

    fn active_at(&self) -> u64 {
        self.raw.last_active_time.as_deref().and_then(millis).unwrap_or(0).max(self.recent.last().map_or(0, |last| last.at))
    }

    /// Whether `msg` counts as unread here: someone else's, later than what was read; of a thread's
    /// replies only those that name the user or answer where they wrote, as Google Chat counts.
    fn unread(&self, msg: &Msg) -> bool {
        let Some(read) = self.read_at else { return false };
        !msg.mine && !msg.deleted && msg.at > read && (!msg.reply || !self.threaded() || msg.names_me || self.recent.iter().any(|other| other.mine && other.thread == msg.thread))
    }
}

/// Everything read of the account, in memory alone.
#[derive(Default)]
struct State {
    stand: Stand,
    problem: Option<Problem>,
    rooms: HashMap<String, Room>,
    listed_at: Option<Instant>,
    synced_at: Option<u64>,
    /// The sections, their items and the user's own availability, and when they were read.
    sections: Vec<RawSection>,
    /// Space, its item's name.
    items: HashMap<String, String>,
    availability: Option<RawAvailability>,
    /// They are asked for from this moment on; the names of those known by their id alone too.
    extras_from: Option<Instant>,
    people: HashMap<String, Known>,
    names_from: Option<Instant>,
    /// The talks opened, the latest last.
    talks: VecDeque<read::Held>,
    /// The chat on screen, and whether Pitwall's window is in front with it.
    watched: Option<String>,
    front: bool,
    /// No request before this moment, and how many failed in a row.
    rest_until: Option<Instant>,
    failed: u32,
    /// The user's own `users/…`.
    me: Option<String>,
}

/// An access token in memory, and when it lapses (ms).
#[derive(Clone)]
struct Access {
    token: String,
    expires_at: u64,
}

/// Google Chat's leaf on `Core`: never held together with `inner` (see the module's head).
#[derive(Default)]
pub(super) struct GChat {
    state: Mutex<State>,
    outbox: Mutex<outbox::Outbox>,
    asks: Mutex<ask::Asks>,
    access: Mutex<Option<Access>>,
    /// Held while a refresh token is traded.
    trading: Mutex<()>,
    /// Moves when the account or the switch does: what an older thread brings is dropped.
    turn: AtomicU64,
    busy: AtomicBool,
    signing: AtomicBool,
    cancel: AtomicBool,
    files: Mutex<files::Files>,
    /// The short names agents call chats and messages by, a project's own each.
    short: Mutex<reach::Short>,
    /// A test's own server in place of Google's.
    base: Mutex<Option<String>>,
}

/// The page the browser shows once the sign-in came back, in the user's language.
fn signed_in_page() -> String {
    let escape = |text: &str| text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>{title}</title><style>body{{font:15px -apple-system,system-ui,sans-serif;background:#0b0d12;color:#e8eaf0;display:grid;place-items:center;height:100vh;margin:0}}main{{text-align:center}}h1{{font-size:20px;font-weight:600}}</style></head><body><main><h1>{title}</h1><p>{body}</p></main></body></html>",
        title = escape(&t!("core.gchat.oauth.title")),
        body = escape(&t!("core.gchat.oauth.body"))
    )
}

/// The scopes given, each without its address; every one asked for when the answer names none.
fn given(scope: Option<&str>) -> Vec<String> {
    scope.unwrap_or(engine::SCOPES).split_whitespace().filter_map(|scope| scope.strip_prefix("https://www.googleapis.com/auth/")).filter(|scope| !scope.starts_with("userinfo")).map(String::from).collect()
}

impl Core {
    fn gchat_settings(&self) -> GChatSettings {
        self.lock().settings.integrations.gchat.clone()
    }

    fn gchat_change(&self, change: impl FnOnce(&mut GChatSettings)) {
        let stands = |gchat: &GChatSettings| gchat.on && gchat.account.is_some();
        let moved = {
            let gchat = &mut self.lock().settings.integrations.gchat;
            let before = stands(gchat);
            change(gchat);
            stands(gchat) != before
        };
        self.save_settings();
        // The radio offers its Google Chat tools only while it stands.
        if moved {
            let _ = self.radio_publish();
        }
    }

    /// The switch is on and someone is signed in.
    pub(super) fn gchat_on(&self) -> bool {
        let inner = self.lock();
        let gchat = &inner.settings.integrations.gchat;
        gchat.on && gchat.account.is_some()
    }

    /// The user's own name at Google (`users/…`); empty when no one is signed in.
    fn gchat_me(&self) -> String {
        self.lock().settings.integrations.gchat.account.as_ref().map(|account| account.user.clone()).unwrap_or_default()
    }

    /// The permission `scope` was given (`chat.messages`).
    fn gchat_may(&self, scope: &str) -> bool {
        self.lock().settings.integrations.gchat.account.as_ref().is_some_and(|account| account.scopes.iter().any(|given| given == scope))
    }

    fn gchat_need(&self, scope: &str) -> Result<(), Problem> {
        if self.gchat_may(scope) { Ok(()) } else { Err(Problem::Scope) }
    }

    pub fn gchat_view(&self) -> GChatView {
        let gchat = self.gchat_settings();
        let client = if gchat.own_client { engine::secret::client().ok().flatten().map(|client| client.id.chars().take(12).collect::<String>() + "…") } else { None };
        let (stand, problem, synced_at) = {
            let state = locked(&self.gchat.state);
            (state.stand, state.problem, state.synced_at)
        };
        let missing = match &gchat.account {
            Some(account) => given(None).into_iter().filter(|scope| !account.scopes.contains(scope)).collect(),
            None => Vec::new(),
        };
        GChatView {
            on: gchat.on,
            stand: if gchat.account.is_none() { Stand::Out } else { stand },
            problem,
            account: gchat.account,
            built: oauth::configured(oauth::Provider::Google),
            own_client: gchat.own_client,
            client,
            missing,
            notify: gchat.notify,
            notify_text: gchat.notify_text,
            overview: gchat.overview,
            bar: gchat.bar,
            synced_at,
            bound: self.gchat_bound_all(),
        }
    }

    /// Google Chat's switch. Off: nothing is asked any more and everything read goes; the sign-in
    /// and the chats bound to projects stay.
    pub fn gchat_set_on(self: &Arc<Self>, on: bool) -> GChatView {
        self.gchat_change(|gchat| gchat.on = on);
        self.gchat_drop();
        self.gchat_recount();
        self.gchat_view()
    }

    /// `notify` (`mentions`, `all`, `off`), or `notifyText`, `overview`, `bar` (true or false).
    pub fn gchat_option(&self, key: &str, value: &Value) -> Result<GChatView, Problem> {
        match key {
            "notifyText" | "overview" | "bar" => {
                let on = value.as_bool().ok_or(Problem::Refused)?;
                self.gchat_change(|gchat| match key {
                    "notifyText" => gchat.notify_text = on,
                    "overview" => gchat.overview = on,
                    _ => gchat.bar = on,
                });
            }
            "notify" => {
                let notify: GChatNotify = serde_json::from_value(value.clone()).map_err(|_| Problem::Refused)?;
                self.gchat_change(|gchat| gchat.notify = notify);
            }
            _ => return Err(Problem::Refused),
        }
        self.notify();
        Ok(self.gchat_view())
    }

    /// The Google client the user made in a project of their own, in place of Pitwall's.
    pub fn gchat_client_set(&self, id: &str, secret: &str) -> Result<GChatView, Problem> {
        let (id, secret) = (id.trim(), secret.trim());
        let plain = |text: &str| !text.is_empty() && text.len() <= 200 && text.bytes().all(|byte| byte.is_ascii_graphic());
        if !plain(id) || !id.ends_with(".apps.googleusercontent.com") || !(secret.is_empty() || plain(secret)) {
            return Err(Problem::Refused);
        }
        if self.gchat_settings().account.is_some() {
            return Err(Problem::Busy);
        }
        engine::secret::put_client(&oauth::Client { id: id.to_string(), secret: Some(secret.to_string()).filter(|secret| !secret.is_empty()) })?;
        self.gchat_change(|gchat| gchat.own_client = true);
        Ok(self.gchat_view())
    }

    pub fn gchat_client_remove(&self) -> Result<GChatView, Problem> {
        if self.gchat_settings().account.is_some() {
            return Err(Problem::Busy);
        }
        engine::secret::forget_client()?;
        self.gchat_change(|gchat| gchat.own_client = false);
        Ok(self.gchat_view())
    }

    fn gchat_client(&self) -> Result<oauth::Client, Problem> {
        if self.gchat_settings().own_client { engine::secret::client()?.ok_or(Problem::NoClient) } else { oauth::client(oauth::Provider::Google).ok_or(Problem::NoClient) }
    }

    /// Signs in with Google in the browser: the refresh token into the keyring, the access token
    /// kept in memory, who it is and what they allowed into the settings. A sign-in without the
    /// permissions the chats need isn't kept. Again for the same account, it renews it.
    pub fn gchat_sign_in(self: &Arc<Self>) -> Result<GChatView, Problem> {
        let client = self.gchat_client()?;
        let before = self.gchat_settings().account;
        let hint = before.as_ref().map(|account| account.address.clone());
        let tokens = self.gchat_browser(SIGN_IN_MOST, || oauth::Flow::begin_google(client.clone(), engine::SCOPES, hint.as_deref()))?;
        let scopes = given(tokens.scope.as_deref());
        if engine::NEEDED.iter().any(|need| !scopes.iter().any(|scope| scope == need)) {
            return Err(Problem::Scope);
        }
        let subject = tokens.subject.clone().filter(|subject| !subject.is_empty() && subject.bytes().all(|byte| byte.is_ascii_digit())).ok_or(Problem::Auth)?;
        let refresh = tokens.refresh.clone().ok_or(Problem::Auth)?;
        let address = tokens.email.clone().unwrap_or_default();
        let account = GChatAccount { name: tokens.name.clone().filter(|name| !name.trim().is_empty()).unwrap_or_else(|| address.clone()), address, user: format!("users/{subject}"), scopes };
        {
            let _trading = locked(&self.gchat.trading);
            engine::secret::put_refresh(&refresh)?;
        }
        // The same account again: what is read, what waits to go and what agents asked for stay.
        let renewed = before.is_some_and(|before| before.user == account.user) && self.gchat_on();
        self.gchat_change(|gchat| {
            gchat.account = Some(account);
            gchat.on = true;
        });
        if renewed {
            {
                let mut state = locked(&self.gchat.state);
                (state.stand, state.problem, state.rest_until, state.failed) = (Stand::Connecting, None, None, 0);
                (state.listed_at, state.extras_from, state.names_from) = (None, None, None);
            }
            self.emit(CoreEvent::GChatChanged);
        } else {
            self.gchat_drop();
        }
        *locked(&self.gchat.access) = Some(Access { token: tokens.access, expires_at: tokens.expires_at });
        self.gchat_recount();
        Ok(self.gchat_view())
    }

    /// A trip to Google in the browser and back; one at a time.
    fn gchat_browser(self: &Arc<Self>, most: Duration, begin: impl FnOnce() -> Result<oauth::Flow, crate::mail::Problem>) -> Result<oauth::Tokens, Problem> {
        if self.gchat.signing.swap(true, Ordering::SeqCst) {
            return Err(Problem::Busy);
        }
        self.gchat.cancel.store(false, Ordering::SeqCst);
        let came = begin().and_then(|flow| {
            self.open_url(flow.url()).map_err(|_| crate::mail::Problem::Refused)?;
            flow.finish(most, &self.gchat.cancel, &signed_in_page())
        });
        self.gchat.signing.store(false, Ordering::SeqCst);
        Ok(came?)
    }

    pub fn gchat_sign_in_cancel(&self) {
        self.gchat.cancel.store(true, Ordering::SeqCst);
    }

    /// Signs out: the refresh token leaves the keyring and everything read goes; the chats bound to
    /// projects stay. Google is told to end the sign-in too, but where Posta is signed in with
    /// Pitwall's client: Google would end that one with it.
    pub fn gchat_sign_out(self: &Arc<Self>) -> Result<GChatView, Problem> {
        let shared = {
            let inner = self.lock();
            let integrations = &inner.settings.integrations;
            !integrations.gchat.own_client && integrations.mail.accounts.iter().any(|account| account.provider == crate::settings::MailProvider::Google)
        };
        let refresh = {
            let _trading = locked(&self.gchat.trading);
            let refresh = engine::secret::refresh().unwrap_or(None);
            engine::secret::forget_refresh()?;
            refresh
        };
        self.gchat_change(|gchat| {
            gchat.account = None;
            gchat.on = false;
        });
        self.gchat_drop();
        self.gchat_recount();
        if let Some(refresh) = refresh.filter(|_| !shared) {
            std::thread::spawn(move || oauth::revoke_google(&refresh));
        }
        Ok(self.gchat_view())
    }

    /// Everything read goes, with what waited to be sent and what agents asked; what a thread still
    /// brings of before is dropped.
    fn gchat_drop(&self) {
        self.gchat.turn.fetch_add(1, Ordering::SeqCst);
        let stand = if self.gchat_on() { Stand::Connecting } else { Stand::Out };
        let (watched, front) = {
            let mut state = locked(&self.gchat.state);
            (state.watched.take(), state.front)
        };
        let me = Some(self.gchat_me()).filter(|me| !me.is_empty());
        *locked(&self.gchat.state) = State { stand, watched, front, me, ..State::default() };
        *locked(&self.gchat.access) = None;
        {
            // Noted before anyone finds them gone.
            let mut outbox = locked(&self.gchat.outbox);
            let mut asks = locked(&self.gchat.asks);
            for (id, unsure) in outbox.clear() {
                asks.let_go(&id, unsure);
            }
        }
        self.gchat_asks_drop(|_| true);
        *locked(&self.gchat.files) = files::Files::default();
        *locked(&self.gchat.short) = reach::Short::default();
        self.emit(CoreEvent::GChatChanged);
        self.emit(CoreEvent::GChatOutbox(Vec::new()));
    }

    /* ---------- the requests ---------- */

    fn gchat_turn(&self) -> u64 {
        self.gchat.turn.load(Ordering::SeqCst)
    }

    /// The access token of the moment, a new one taken when it lapses (or when Google no longer
    /// takes `stale`).
    fn gchat_token(&self, stale: Option<&str>) -> Result<String, Problem> {
        let good = |access: &Option<Access>| access.as_ref().filter(|access| access.expires_at > now_ms() + TOKEN_EARLY_MS && Some(access.token.as_str()) != stale).map(|access| access.token.clone());
        if let Some(token) = good(&locked(&self.gchat.access)) {
            return Ok(token);
        }
        let _trading = locked(&self.gchat.trading);
        if let Some(token) = good(&locked(&self.gchat.access)) {
            return Ok(token);
        }
        if !self.gchat_on() {
            return Err(if self.gchat_settings().on { Problem::SignedOut } else { Problem::Off });
        }
        let turn = self.gchat_turn();
        let refresh = engine::secret::refresh()?.ok_or(Problem::Expired)?;
        let tokens = oauth::refresh_as(oauth::Provider::Google, &self.gchat_client()?, &refresh)?;
        if turn != self.gchat_turn() {
            return Err(Problem::SignedOut);
        }
        // Google gives a new one seldom, and then the old one no longer holds.
        if let Some(newer) = tokens.refresh.as_deref().filter(|newer| *newer != refresh) {
            engine::secret::put_refresh(newer)?;
        }
        *locked(&self.gchat.access) = Some(Access { token: tokens.access.clone(), expires_at: tokens.expires_at });
        Ok(tokens.access)
    }

    /// One thing asked of Google, with a new token when it no longer takes the one there was. An
    /// answer that comes after the account moved is no answer.
    fn gchat_ask<T>(&self, call: impl Fn(&Api) -> Result<T, Problem>) -> Result<T, Problem> {
        let turn = self.gchat_turn();
        let base = locked(&self.gchat.base).clone();
        let asked = |token: &str| call(&Api { token, base: base.as_deref() });
        let came = self.gchat_token(None).and_then(|token| match asked(&token) {
            Err(Problem::Token) => asked(&self.gchat_token(Some(&token))?).map_err(|problem| if problem == Problem::Token { Problem::Expired } else { problem }),
            came => came,
        });
        if turn != self.gchat_turn() {
            return Err(Problem::Cancelled);
        }
        match &came {
            Ok(_) => self.gchat_reached(),
            Err(problem) => self.gchat_failed(*problem),
        }
        came
    }

    /// Google answered: whatever held the requests back is over.
    fn gchat_reached(&self) {
        let changed = {
            let mut state = locked(&self.gchat.state);
            state.failed = 0;
            state.rest_until = None;
            if matches!(state.stand, Stand::Offline | Stand::Connecting) {
                state.stand = Stand::Ok;
                state.problem = None;
                true
            } else {
                false
            }
        };
        if changed {
            self.emit(CoreEvent::GChatChanged);
            self.gchat_recount();
        }
    }

    /// What a failure says of the whole: the sign-in over, the network away, too many requests. One
    /// of a single chat, message or API changes nothing here (the list of chats: `gchat_refused`).
    fn gchat_failed(&self, problem: Problem) {
        let stand = match problem {
            Problem::Expired | Problem::Auth => Some(Stand::Expired),
            Problem::NoClient => Some(Stand::Refused),
            Problem::Offline => Some(Stand::Offline),
            _ => None,
        };
        let changed = {
            let mut state = locked(&self.gchat.state);
            if matches!(problem, Problem::Offline | Problem::Timeout | Problem::Server | Problem::Limited | Problem::Unsure) {
                state.failed = (state.failed + 1).min(10);
                let wait = (1u64 << state.failed.min(6)).min(REST_MOST);
                // Not every Pitwall at the same moment.
                let spread = now_ms() % (wait * 250 + 1);
                state.rest_until = Some(Instant::now() + Duration::from_millis(wait * 1000 + spread));
            }
            match stand {
                Some(stand) if state.stand != stand || state.problem != Some(problem) => {
                    state.stand = stand;
                    state.problem = Some(problem);
                    true
                }
                _ => false,
            }
        };
        if changed {
            self.emit(CoreEvent::GChatChanged);
            self.gchat_recount();
        }
    }

    /// The list of chats itself was refused: nothing here works before that is put right. It is
    /// asked for again now and then, and one that comes ends it.
    fn gchat_refused(&self, problem: Option<Problem>) {
        let changed = {
            let mut state = locked(&self.gchat.state);
            let before = (state.stand, state.problem);
            match problem {
                Some(problem) => (state.stand, state.problem) = (Stand::Refused, Some(problem)),
                None if state.stand == Stand::Refused => (state.stand, state.problem) = (Stand::Ok, None),
                None => {}
            }
            before != (state.stand, state.problem)
        };
        if changed {
            self.emit(CoreEvent::GChatChanged);
            self.gchat_recount();
        }
    }

    /* ---------- counts and the loop ---------- */

    /// The snapshot's summary worked out again from what is read, and the windows told.
    fn gchat_recount(&self) {
        let summary = if self.gchat_on() {
            let state = locked(&self.gchat.state);
            let mut summary = GChatSummary { stand: state.stand, ..GChatSummary::default() };
            for room in state.rooms.values().filter(|room| !room.muted()) {
                let unread: Vec<&Msg> = room.recent.iter().filter(|msg| room.unread(msg)).collect();
                if unread.is_empty() {
                    continue;
                }
                summary.unread += 1;
                if matches!(room.kind(), ChatKind::Direct | ChatKind::Group) || unread.iter().any(|msg| msg.names_me) {
                    summary.fresh += 1;
                }
            }
            drop(state);
            summary.asks = locked(&self.gchat.asks).waiting();
            summary
        } else {
            GChatSummary::default()
        };
        let changed = {
            let mut inner = self.lock();
            let changed = inner.gchat != summary;
            inner.gchat = summary;
            changed
        };
        if changed {
            self.notify();
        }
    }

    /// What is on screen: the chat the page (or its floating window) shows, and whether Pitwall's
    /// window is in front. The chats are asked for at that pace.
    pub fn gchat_watch(&self, space: Option<&str>, front: bool) {
        let mut state = locked(&self.gchat.state);
        let watched = space.filter(|space| names::is_space(space)).map(String::from);
        let left = std::mem::replace(&mut state.watched, watched);
        if left != state.watched {
            // What was read back in a talk is let go as it leaves the screen.
            if let Some(talk) = left.and_then(|left| state.talk(&left)) {
                talk.left();
            }
        }
        state.front = front;
    }

    /// Google Chat's part of the loop, every second: a round off this thread when one is due.
    pub(super) fn gchat_tick(self: &Arc<Self>, tick: u64) {
        self.gchat_asks_due();
        if tick.is_multiple_of(60) {
            locked(&self.gchat.files).sweep();
        }
        if !self.gchat_on() {
            return;
        }
        self.gchat_known();
        if !self.gchat_due() || self.gchat.busy.swap(true, Ordering::SeqCst) {
            return;
        }
        let core = Arc::clone(self);
        std::thread::spawn(move || {
            core.gchat_round();
            core.gchat.busy.store(false, Ordering::SeqCst);
        });
    }

    /// Who the user is and that Google is being asked, noted as Pitwall starts with a sign-in kept.
    fn gchat_known(&self) {
        let me = self.gchat_me();
        let mut state = locked(&self.gchat.state);
        if state.me.as_deref() != Some(me.as_str()) {
            state.me = Some(me);
            if state.stand == Stand::Out {
                state.stand = Stand::Connecting;
            }
        }
    }

    /// Quit: a message on its way gets a few seconds to go.
    pub(super) fn gchat_quit(&self) {
        let until = Instant::now() + Duration::from_secs(5);
        while locked(&self.gchat.outbox).going() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

#[cfg(test)]
impl Core {
    /// Signed in with every permission, Google's part taken by the server at `base`.
    pub(in crate::core) fn gchat_at(&self, base: &str, token: &str) {
        let account = GChatAccount { name: "Alex Kaya".into(), address: "alex@example.org".into(), user: "users/1".into(), scopes: given(None) };
        self.gchat_change(|gchat| {
            gchat.account = Some(account);
            gchat.on = true;
        });
        *locked(&self.gchat.base) = Some(base.into());
        *locked(&self.gchat.access) = Some(Access { token: token.into(), expires_at: u64::MAX });
        self.gchat_known();
    }

    pub(in crate::core) fn gchat_members_forget(&self, space: &str) {
        if let Some(room) = locked(&self.gchat.state).rooms.get_mut(space) {
            room.members = None;
        }
    }

    /// One round of the loop, on this thread.
    pub(in crate::core) fn gchat_round_now(self: &Arc<Self>) {
        self.gchat_round();
    }
}
