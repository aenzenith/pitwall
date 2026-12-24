//! The phone's channel: a signal the user asked to be told about away from the Mac is sent on,
//! through ntfy, a Telegram bot or a webhook of their own.
//!
//! Nothing else in Pitwall sends anything about the user's work anywhere, so what leaves is
//! made in one place (`Message`): the project's name, what happened in the UI's words (which
//! name the agent: Claude's as they always were, Codex's its own) and, for a permission, the
//! tool's name. Never the project's path, a command or its name, a card's title, a session's
//! name, a lap's name or its folder's, or anything an agent or the user wrote.
//!
//! The channel and its address are kept in `phone.json` beside the settings, readable by the
//! user alone and part of no backup; the Telegram token never goes to the UI. Nothing is sent
//! until the user turned the channel on, and then only the events ticked, at the moment chosen
//! (`When`), each project's event once a minute at most. A send is one request on a thread of
//! its own, never tried again; why it failed is kept for Settings and nothing is logged.

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;
use serde::Deserialize;
use serde_json::{json, Value};
use ureq::http::{HeaderValue, Uri};

use super::restore::write_private;
use super::signals::{agent_key, Signal, SignalKind};
use super::*;
use crate::presence::{self, Presence};

const FILE: &str = "phone.json";
/// The public ntfy server.
const NTFY: &str = "https://ntfy.sh";
const TELEGRAM: &str = "https://api.telegram.org";
/// Who asks, for a channel that wants to know: the app's name, and no version with it.
const USER_AGENT: &str = "Pitwall";
/// A request has this long, all of it.
const TIMEOUT: Duration = Duration::from_secs(10);
/// A project's event goes out once in this time at most.
const REST: Duration = Duration::from_secs(60);
/// Without input for this long, the user counts as away (`When::Idle`).
const AWAY: Duration = Duration::from_secs(5 * 60);
/// A name goes out cut to this many characters.
const NAME_LENGTH: usize = 80;
/// As much of a refusal is read as could say why.
const REPLY_BYTES: u64 = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Channel {
    #[default]
    Ntfy,
    Telegram,
    Webhook,
}

/// The moment a signal may go.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum When {
    /// While the screen is locked.
    Locked,
    /// After `AWAY` without input, or while the screen is locked.
    Idle,
    Always,
}

impl When {
    /// The moments this system can tell, in the order Settings offers them.
    fn offered() -> Vec<When> {
        When::of(presence::tells())
    }

    fn of(tells: Option<presence::Tells>) -> Vec<When> {
        let mut moments = Vec::new();
        if tells.is_some_and(|tells| tells.locked) {
            moments.push(When::Locked);
        }
        if tells.is_some_and(|tells| tells.idle) {
            moments.push(When::Idle);
        }
        moments.push(When::Always);
        moments
    }

    /// The moment that holds: the one picked, or the first one offered where the system can't tell
    /// it (another desktop than the one it was picked on). As picked while the desktop wasn't asked
    /// yet, so that nothing goes early.
    fn held(self, tells: Option<presence::Tells>) -> When {
        let offered = When::of(tells);
        if tells.is_none() || offered.contains(&self) {
            self
        } else {
            offered[0]
        }
    }

    /// Whether this is the moment, with the user's presence as `look` tells it. What the system
    /// can't tell isn't the moment: nothing goes on a guess.
    fn is_now(self, look: impl FnOnce() -> Presence) -> bool {
        match self {
            When::Always => true,
            When::Locked => look().locked == Some(true),
            When::Idle => {
                let seen = look();
                seen.locked == Some(true) || seen.idle.is_some_and(|idle| idle >= AWAY)
            }
        }
    }
}

/// The events offered, each with its box. A box a file of an older Pitwall doesn't name is as it
/// starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Events {
    asked: bool,
    permission: bool,
    finished: bool,
    crashed: bool,
    fuel: bool,
    card: bool,
    /// A lap's run ended well (`laps/`).
    lap_done: bool,
    /// A lap's run failed, or its job paused itself after failures.
    lap_failed: bool,
    /// The checkpoint's: a CI run red or back to green, a review asked, a pull request approved or
    /// merged (`hosts.rs`).
    code: bool,
    /// New mail in Posta (`mail/`): the project's name, or "Posta", alone.
    mail: bool,
    /// The night shift is over (`night.rs`): that alone, no project and no card.
    night: bool,
}

impl Default for Events {
    fn default() -> Self {
        Self { asked: true, permission: true, finished: false, crashed: true, fuel: true, card: false, lap_done: false, lap_failed: false, code: false, mail: false, night: false }
    }
}

impl Events {
    /// Whether the box of `word` (its field's name as the file writes it, `lapDone`) is ticked.
    fn ticked(&self, word: &str) -> bool {
        match word {
            "asked" => self.asked,
            "permission" => self.permission,
            "finished" => self.finished,
            "crashed" => self.crashed,
            "fuel" => self.fuel,
            "card" => self.card,
            "lapDone" => self.lap_done,
            "lapFailed" => self.lap_failed,
            "code" => self.code,
            "mail" => self.mail,
            "night" => self.night,
            _ => false,
        }
    }
}

/// The box of a canvas an agent put up: a paired phone's alone, which can open it. The channel has
/// none for it and is never told.
const CANVAS: &str = "canvas";

/// Whether `word` names a box a paired phone's `push.set` may tick.
pub(super) fn is_box(word: &str) -> bool {
    word == CANVAS || BOXES.contains(&word)
}

/// The boxes' words, as `Events` writes them and a phone's `push.set` names them.
const BOXES: &[&str] = &["asked", "permission", "finished", "crashed", "fuel", "card", "lapDone", "lapFailed", "code", "mail", "night"];

/// One of the events offered: what a webhook is told it is, the key of its text, its box and
/// whether that is ticked.
struct Offer {
    event: String,
    text: String,
    word: &'static str,
    ticked: bool,
}

/// A kind of signal that isn't named here has no box and never leaves. An agent's turn or limit
/// says whose: Claude's events and words are as they always were, another agent's are its own
/// (`codex-permission`, `phone.event.permission.codex`), under the same box.
fn offer(signal: &Signal, events: &Events) -> Option<Offer> {
    let kind = signal.kind;
    let (event, text, word) = match kind {
        SignalKind::ClaudeAsking => ("claude-asking", "phone.event.asked", "asked"),
        SignalKind::ClaudePermission => ("claude-permission", "phone.event.permission", "permission"),
        SignalKind::ClaudeFinished => ("claude-finished", "phone.event.finished", "finished"),
        SignalKind::ServerCrashed => ("server-crashed", "phone.event.crashed", "crashed"),
        SignalKind::FuelHigh => ("fuel-high", "phone.event.fuel", "fuel"),
        SignalKind::CardReview => ("card-review", "phone.event.card", "card"),
        // A lap's is no agent's turn: the same event whoever ran it.
        SignalKind::LapDone => ("lap-done", "phone.event.lapDone", "lapDone"),
        SignalKind::LapFailed => ("lap-failed", "phone.event.lapFailed", "lapFailed"),
        // The project's name and the event alone: never the run, the step, the branch or a title.
        SignalKind::RunFailed => ("ci-failed", "phone.event.ciFailed", "code"),
        SignalKind::RunGreen => ("ci-green", "phone.event.ciGreen", "code"),
        SignalKind::ReviewAsked => ("review-asked", "phone.event.reviewAsked", "code"),
        SignalKind::PrDone => ("pr-done", "phone.event.prDone", "code"),
        // The bound project's name, or "Posta": never a sender, a subject or an address.
        SignalKind::MailNew => ("mail-new", "phone.event.mailNew", "mail"),
        SignalKind::NightDone => ("night-done", "phone.event.nightDone", "night"),
        _ => return None,
    };
    let ticked = events.ticked(word);
    let agents = matches!(kind, SignalKind::ClaudeAsking | SignalKind::ClaudePermission | SignalKind::ClaudeFinished | SignalKind::FuelHigh);
    let (event, text) = match signal.agent.profile().told_by.filter(|_| agents) {
        Some(word) => (format!("{word}-{}", event.strip_prefix("claude-").unwrap_or(event)), agent_key(signal.agent, text)),
        None => (event.to_string(), text.to_string()),
    };
    Some(Offer { event, text, word, ticked })
}

/// What a paired phone's wake is about (`phone/push.rs`): the box it is under, in the words its
/// `push.set` names them, and the event as the channel names it. None for a kind that has no box.
pub(super) fn box_of(signal: &Signal) -> Option<(&'static str, String)> {
    if signal.kind == SignalKind::CanvasReady {
        return Some((CANVAS, "canvas-ready".into()));
    }
    offer(signal, &Events::default()).map(|offer| (offer.word, offer.event))
}

/// The project's name of `signal` as the channel would send it (`Message::of`): one plain line,
/// none for a lap's folder no listed project holds or a signal about no project.
pub(super) fn sent_name(signal: &Signal, named: bool) -> Option<String> {
    Some(plain(&signal.name)).filter(|name| named && !name.is_empty())
}

/// The channel as `phone.json` keeps it, and as Settings' form sends it (there an empty
/// `telegram_token` stands for the one stored).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PhoneConfig {
    on: bool,
    channel: Channel,
    /// Each channel keeps its address while another is picked.
    ntfy_server: String,
    ntfy_topic: String,
    telegram_token: String,
    telegram_chat: String,
    webhook_url: String,
    when: When,
    events: Events,
}

impl Default for PhoneConfig {
    fn default() -> Self {
        Self {
            on: false,
            channel: Channel::default(),
            ntfy_server: NTFY.into(),
            ntfy_topic: String::new(),
            telegram_token: String::new(),
            telegram_chat: String::new(),
            webhook_url: String::new(),
            // The first of the moments, where the system tells it (`When::held`).
            when: When::Locked,
            events: Events::default(),
        }
    }
}

impl PhoneConfig {
    /// As it is kept: trimmed, and the ntfy server with its scheme and no slash at its end (the
    /// public one when none is named).
    fn tidy(mut self) -> Self {
        for field in [&mut self.ntfy_server, &mut self.ntfy_topic, &mut self.telegram_token, &mut self.telegram_chat, &mut self.webhook_url] {
            *field = field.trim().to_string();
        }
        self.ntfy_server = match self.ntfy_server.trim_end_matches('/') {
            "" => NTFY.to_string(),
            server if server.contains("://") => server.to_string(),
            server => format!("https://{server}"),
        };
        self
    }

    /// Where a message goes; `Failure::Address` while the channel's address is missing or is
    /// none. `telegram` is Telegram's own address.
    fn target(&self, telegram: &str) -> Result<Target, Failure> {
        // Letters, digits and these: nothing that would lead the address elsewhere.
        let word = |text: &str, also: &[char]| !text.is_empty() && text.chars().all(|c| c.is_ascii_alphanumeric() || also.contains(&c));

        let target = match self.channel {
            Channel::Ntfy => {
                let named = word(&self.ntfy_topic, &['-', '_']) && self.ntfy_topic.len() <= 64;
                // The topic is the address's last part: a server's address ends where its path does.
                let server = is_web(&self.ntfy_server) && !self.ntfy_server.contains(['?', '#']);
                (named && server).then(|| Target::Ntfy(format!("{}/{}", self.ntfy_server, self.ntfy_topic)))
            }
            Channel::Telegram => (word(&self.telegram_token, &[':', '-', '_']) && !self.telegram_chat.is_empty())
                .then(|| Target::Telegram { url: format!("{telegram}/bot{}/sendMessage", self.telegram_token), chat: self.telegram_chat.clone() }),
            Channel::Webhook => is_web(&self.webhook_url).then(|| Target::Webhook(self.webhook_url.clone())),
        };
        target.ok_or(Failure::Address)
    }
}

/// A web address with a host: `http` or `https`, nothing else.
fn is_web(url: &str) -> bool {
    url.parse::<Uri>().is_ok_and(|uri| matches!(uri.scheme_str(), Some("http" | "https")) && uri.host().is_some_and(|host| !host.is_empty()))
}

/// Where a message goes: the channel's address, checked.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Target {
    Ntfy(String),
    /// The address holds the token.
    Telegram {
        url: String,
        chat: String,
    },
    Webhook(String),
}

impl Target {
    /// The part of the address that is a secret, as `target` put it there: Telegram's token,
    /// ntfy's topic.
    fn secret(&self) -> Option<&str> {
        match self {
            Target::Ntfy(url) => url.rsplit('/').next(),
            Target::Telegram { url, .. } => url.rsplit("/bot").next().and_then(|rest| rest.strip_suffix("/sendMessage")),
            Target::Webhook(_) => None,
        }
    }
}

/// Why a message didn't arrive. It names no address: Telegram's holds the token.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Failure {
    /// The channel is off.
    Off,
    Address,
    Network,
    Timeout,
    /// The channel answered with this status and, when its reply says so, why.
    Refused(u16, Option<String>),
}

impl Failure {
    fn text(&self) -> String {
        match self {
            Failure::Off => t!("core.phone.error.off"),
            Failure::Address => t!("core.phone.error.address"),
            Failure::Network => t!("core.phone.error.network"),
            Failure::Timeout => t!("core.phone.error.timeout"),
            Failure::Refused(status, None) => t!("core.phone.error.refused", status = status),
            Failure::Refused(status, Some(reason)) => t!("core.phone.error.refusedWhy", status = status, reason = reason),
        }
    }
}

/// What goes out about one thing that happened, and all that does.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Message {
    /// The project's name; none when it is about no project (the fuel, a test).
    project: Option<String>,
    /// What happened, as a webhook is told.
    event: String,
    /// A permission's tool.
    tool: Option<String>,
    /// What happened in the UI's language, the tool in brackets.
    what: String,
    /// The app's name, which stands where a project's would when there is none.
    app: String,
}

impl Message {
    /// Of a signal only these are taken: its project's name, its kind and, of a permission, the
    /// tool. Its path stays here, and so does any other kind's `detail` (a command's name, a
    /// lap's). `named`: its name is a listed project's; a lap's folder that no listed project
    /// holds is the user's own, and its name stays here too.
    fn of(signal: &Signal, offer: &Offer, app: &str, named: bool) -> Self {
        let tool = signal.detail.as_deref().filter(|_| signal.kind == SignalKind::ClaudePermission).map(plain).filter(|tool| !tool.is_empty());
        let what = match &tool {
            Some(tool) => format!("{} ({tool})", t!(&offer.text)),
            None => t!(&offer.text),
        };
        let project = sent_name(signal, named);
        Self { project, event: offer.event.clone(), tool, what, app: app.to_string() }
    }

    /// "Send a test" in Settings.
    fn test(app: &str) -> Self {
        Self { project: None, event: "test".into(), tool: None, what: t!("core.phone.test"), app: app.to_string() }
    }

    /// Whose it is: the project's name, or the app's.
    fn title(&self) -> &str {
        self.project.as_deref().unwrap_or(&self.app)
    }

    /// The one line: `paddock — Claude needs permission (Bash)`.
    fn text(&self) -> String {
        format!("{} — {}", self.title(), self.what)
    }
}

/// A name as it goes out: one line, cut to what a notification shows. What would end the line
/// where it is shown, or turn it round, goes with the control characters: Unicode's line and
/// paragraph separators, and the marks that set a text's direction.
fn plain(name: &str) -> String {
    let stays = |c: &char| !c.is_control() && !matches!(c, '\u{2028}' | '\u{2029}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    let line: String = name.chars().filter(stays).take(NAME_LENGTH).collect();
    line.trim().to_string()
}

/// A title as a header's value: as it is when it is plain ASCII, else as an encoded word
/// (RFC 2047), which ntfy reads.
fn header(title: &str) -> HeaderValue {
    let encoded = || HeaderValue::from_str(&format!("=?UTF-8?B?{}?=", BASE64.encode(title))).unwrap_or(HeaderValue::from_static(""));
    HeaderValue::from_str(title).ok().filter(|_| title.is_ascii()).unwrap_or_else(encoded)
}

/// One request to the channel, waited for and never made again. ntfy gets the project's name as
/// its title and what happened as its text; Telegram the one line; a webhook each part by name.
fn send(target: &Target, message: &Message) -> Result<(), Failure> {
    // A redirect isn't followed, it is an answer like any other: the message goes to the address
    // the user gave or nowhere.
    let agent = crate::net::agent(TIMEOUT, USER_AGENT);

    let answer = match target {
        Target::Ntfy(url) => {
            let request = agent.post(url).header("title", header(message.title())).header("content-type", "text/plain; charset=utf-8");
            request.send(message.what.as_str())
        }
        Target::Telegram { url, chat } => {
            // No preview: for one, Telegram would open a project named like a site.
            let body = json!({ "chat_id": chat, "text": message.text(), "link_preview_options": { "is_disabled": true } });
            agent.post(url).header("content-type", "application/json").send(body.to_string())
        }
        Target::Webhook(url) => {
            let at = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
            let body = json!({ "project": message.project, "event": message.event, "tool": message.tool, "text": message.text(), "at": at });
            agent.post(url).header("content-type", "application/json").send(body.to_string())
        }
    };

    let mut answer = match answer {
        Ok(answer) => answer,
        Err(ureq::Error::Timeout(_)) => return Err(Failure::Timeout),
        Err(ureq::Error::BadUri(_) | ureq::Error::Http(_)) => return Err(Failure::Address),
        Err(_) => return Err(Failure::Network),
    };
    if answer.status().is_success() {
        return Ok(());
    }
    let secret = target.secret();
    let why = answer.body_mut().with_config().limit(REPLY_BYTES).read_to_string().ok().and_then(|reply| reason(&reply, secret));
    // A reply that says the address back would put its secret into Settings: the status alone then.
    let why = why.filter(|why| secret.is_none_or(|secret| !why.contains(secret)));
    Err(Failure::Refused(answer.status().as_u16(), why))
}

/// Why the channel refused, as its reply says: Telegram's `description`, ntfy's `error`. None
/// when it says the address's `secret` back, looked for before the reason is cut to a line's
/// length: cut, it could still hold the most of the secret.
fn reason(reply: &str, secret: Option<&str>) -> Option<String> {
    let reply: Value = serde_json::from_str(reply).ok()?;
    let why = ["description", "error"].iter().find_map(|field| reply.get(field)?.as_str())?;
    if secret.is_some_and(|secret| why.contains(secret)) {
        return None;
    }
    Some(plain(why)).filter(|why| !why.is_empty())
}

/// A topic nobody can guess: on a public ntfy server its name is all that keeps others from
/// reading what goes to it. `pitwall-` and 80 bits of the system's randomness, in base 32.
fn fresh_topic() -> String {
    const LETTERS: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";

    let mut topic = String::from("pitwall-");
    // Five bytes are eight letters of five bits each.
    for half in random().chunks(5) {
        let bits = half.iter().fold(0u64, |bits, byte| bits << 8 | u64::from(*byte));
        for letter in (0..8).rev() {
            topic.push(char::from(LETTERS[(bits >> (letter * 5) & 31) as usize]));
        }
    }
    topic
}

/// Ten bytes of the system's randomness, drawn as the radio's secrets are.
fn random() -> [u8; 10] {
    let mut bytes = [0u8; 10];
    super::radio::random(&mut bytes);
    bytes
}

/// The channel as Settings shows it. It has no field for the Telegram token: only whether one
/// is stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneView {
    on: bool,
    channel: Channel,
    ntfy_server: String,
    ntfy_topic: String,
    telegram_token: bool,
    telegram_chat: String,
    webhook_url: String,
    when: When,
    events: Events,
    /// The moments this system can tell, in the order they are offered.
    moments: Vec<When>,
    /// What a permission wait in the first listed project would send, word for word.
    sample: String,
    /// Why the last message didn't arrive; none once one did.
    failure: Option<String>,
}

struct State {
    config: PhoneConfig,
    /// Telegram's address. A test puts its own listener's here.
    telegram: String,
    /// When each project's event of each agent last went to the channel.
    sent: HashMap<(String, SignalKind, Agent), Instant>,
    /// Why the last message didn't arrive; none once one did.
    failure: Option<Failure>,
}

impl State {
    /// A file that isn't there or doesn't parse is a channel that is off.
    fn load(file: &Path) -> Self {
        let config: PhoneConfig = fs::read_to_string(file).ok().and_then(|raw| serde_json::from_str(&raw).ok()).unwrap_or_default();
        Self { config: config.tidy(), telegram: TELEGRAM.into(), sent: HashMap::new(), failure: None }
    }

    /// Whether `signal` goes or not by where the user is.
    #[cfg(target_os = "linux")]
    fn looks(&self, signal: &Signal) -> bool {
        self.config.on && offer(signal, &self.config.events).is_some_and(|offer| offer.ticked) && self.config.when.held(presence::tells()) != When::Always
    }
}

/// The channel as the core holds it: apart from `inner`, so a signal never waits on that lock,
/// and shared with the thread a send runs on. Read from its file the first time it is needed.
#[derive(Default)]
pub(super) struct Phone(Arc<Mutex<Option<State>>>);

fn locked(phone: &Mutex<Option<State>>) -> MutexGuard<'_, Option<State>> {
    phone.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Hands `signal` to the channel when its gate lets it through, `look` telling where the user is.
fn hand(phone: &Arc<Mutex<Option<State>>>, signal: &Signal, named: bool, title: &str, look: impl FnOnce() -> Presence) -> bool {
    let handed = locked(phone).as_mut().and_then(|phone| {
        let config = &phone.config;
        let offer = offer(signal, &config.events).filter(|offer| config.on && offer.ticked)?;

        let now = Instant::now();
        let key = (signal.path.clone(), signal.kind, signal.agent);
        if phone.sent.get(&key).is_some_and(|last| now.duration_since(*last) < REST) || !config.when.held(presence::tells()).is_now(look) {
            return None;
        }
        let target = match config.target(&phone.telegram) {
            Ok(target) => target,
            Err(failure) => {
                phone.failure = Some(failure);
                return None;
            }
        };

        phone.sent.retain(|_, last| now.duration_since(*last) < REST);
        phone.sent.insert(key, now);
        Some((target, Message::of(signal, &offer, title, named)))
    });
    let Some((target, message)) = handed else {
        return false;
    };

    let phone = Arc::clone(phone);
    thread::spawn(move || {
        let failure = send(&target, &message).err();
        if let Some(phone) = locked(&phone).as_mut() {
            phone.failure = failure;
        }
    });
    true
}

impl Core {
    fn phone_file(&self) -> PathBuf {
        self.cfg.settings_file.with_file_name(FILE)
    }

    fn with_phone<T>(&self, run: impl FnOnce(&mut State) -> T) -> T {
        run(locked(&self.phone.0).get_or_insert_with(|| State::load(&self.phone_file())))
    }

    /// Hands `signal` to the phone's channel when the user asked for that; true when it was
    /// handed over. Returns at once: the send is on its own thread.
    ///
    /// On Linux the user's presence is asked of the desktop over D-Bus, which nothing here may wait
    /// for: a signal it decides is looked at on a thread of its own, and one that went is told
    /// later (`relay_told`).
    pub(super) fn relay(&self, signal: &Signal, entry: impl FnOnce() -> Missed) -> bool {
        #[cfg(target_os = "linux")]
        if self.with_phone(|phone| phone.looks(signal)) {
            let (phone, named, title, signal, entry) = (Arc::clone(&self.phone.0), self.relay_named(signal), self.cfg.title.clone(), signal.clone(), entry());
            let told = Arc::clone(&self.phone_told);
            thread::spawn(move || {
                let seen = presence::now();
                if hand(&phone, &signal, named, &title, || seen) {
                    told.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).push(entry);
                }
            });
            return false;
        }
        #[cfg(not(target_os = "linux"))]
        let _ = entry;
        self.relay_seen(signal, presence::now)
    }

    /// The signals that went to the phone once the desktop had told where the user is, since the
    /// last look.
    #[cfg(target_os = "linux")]
    pub(super) fn relay_told(&self) -> Vec<Missed> {
        std::mem::take(&mut *self.phone_told.lock().unwrap_or_else(|poisoned| poisoned.into_inner()))
    }

    /// `relay`, with the user's presence as `look` tells it.
    fn relay_seen(&self, signal: &Signal, look: impl FnOnce() -> Presence) -> bool {
        // A lap's folder may be no listed project's (its end, or what its run waits on there): its
        // name is then no project's name to send. Looked up before the channel's lock, never under
        // it.
        let named = self.relay_named(signal);
        // Read from its file, should this be the first look.
        self.with_phone(|_| ());
        hand(&self.phone.0, signal, named, &self.cfg.title, look)
    }

    /// Whether `signal`'s name is a listed project's: a lap's folder that no listed project holds
    /// is the user's own, and its name stays on the Mac.
    pub(super) fn relay_named(&self, signal: &Signal) -> bool {
        let laps = signal.kind.is_laps() || (signal.kind.is_claudes() && self.lap_going_in(&signal.path).is_some());
        !laps || self.listed_paths().iter().any(|path| same_path(path, &signal.path))
    }

    /// The channel as Settings shows it.
    pub fn phone_view(&self) -> PhoneView {
        let name = self.snapshot().projects.into_iter().next().map(|project| project.name).unwrap_or_default();
        let waits = Signal { kind: SignalKind::ClaudePermission, path: String::new(), name, detail: Some("Bash".into()), agent: Agent::Claude };

        self.with_phone(|phone| {
            let config = &phone.config;
            let sample = offer(&waits, &config.events).map(|offer| Message::of(&waits, &offer, &self.cfg.title, true).text()).unwrap_or_default();
            PhoneView {
                on: config.on,
                channel: config.channel,
                ntfy_server: config.ntfy_server.clone(),
                ntfy_topic: config.ntfy_topic.clone(),
                telegram_token: !config.telegram_token.is_empty(),
                telegram_chat: config.telegram_chat.clone(),
                webhook_url: config.webhook_url.clone(),
                when: config.when.held(presence::tells()),
                events: config.events,
                moments: When::offered(),
                sample,
                failure: phone.failure.as_ref().map(Failure::text),
            }
        })
    }

    /// Settings' form takes hold and is written, readable by the user alone. An empty Telegram
    /// token keeps the one stored; turned on for ntfy without a topic, it gets a fresh one.
    pub fn phone_set(&self, form: PhoneConfig) -> Result<PhoneView, String> {
        let file = self.phone_file();
        let written = self.with_phone(|phone| {
            let mut config = form.tidy();
            if config.telegram_token.is_empty() {
                config.telegram_token = phone.config.telegram_token.clone();
            }
            if config.on && config.channel == Channel::Ntfy && config.ntfy_topic.is_empty() {
                config.ntfy_topic = fresh_topic();
            }
            if config == phone.config {
                return Ok(());
            }

            // Another address, or off: what the last message failed on says nothing of it.
            if !config.on || config.target(&phone.telegram) != phone.config.target(&phone.telegram) {
                phone.failure = None;
            }
            phone.config = config;
            let json = serde_json::to_string_pretty(&phone.config).map_err(std::io::Error::other)?;
            write_private(&file, &json)
        });

        written.map_err(|error| t!("core.phone.error.save", error = error))?;
        Ok(self.phone_view())
    }

    /// "Send a test": one message through the channel as it is set, waited for. The error's
    /// text when it didn't arrive. Nothing goes while the channel is off.
    pub fn phone_test(&self) -> Result<(), String> {
        let Some(target) = self.with_phone(|phone| phone.config.on.then(|| phone.config.target(&phone.telegram))) else {
            return Err(Failure::Off.text());
        };

        let sent = target.and_then(|target| send(&target, &Message::test(&self.cfg.title)));
        self.with_phone(|phone| phone.failure = sent.clone().err());
        sent.map_err(|failure| failure.text())
    }

    /// A fresh ntfy topic, for the field in Settings.
    pub fn phone_topic(&self) -> String {
        fresh_topic()
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::mpsc::{channel, Receiver};

    use super::*;

    const WAIT: Duration = Duration::from_secs(10);
    /// Long enough for a request that was made to arrive.
    const QUIET: Duration = Duration::from_millis(400);
    const TOKEN: &str = "123456789:AAH-pit_wall-TOKEN";

    fn core_in(tmp: &Path) -> Arc<Core> {
        Core::new(
            CoreConfig {
                registry_dir: tmp.join("registry"),
                claude_dir: tmp.join("claude"),
                codex_home: tmp.join("codex"),
                antigravity_home: tmp.join("antigravity"),
                settings_file: tmp.join("config").join("settings.json"),
                claude_settings: tmp.join("claude").join("settings.json"),
                legacy_registries: Vec::new(),
                title: "Pitwall".into(),
            },
            Arc::new(|_| {}),
        )
    }

    /// A listener on 127.0.0.1 that answers every request with `status` and hands over what it
    /// was sent, head and body as they came.
    fn listener(status: u16, reply: &'static str) -> (String, Receiver<String>) {
        let socket = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", socket.local_addr().unwrap());
        let (heard, requests) = channel();

        thread::spawn(move || {
            for stream in socket.incoming().flatten() {
                let mut reader = BufReader::new(stream);
                let mut request = String::new();
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    let read = reader.read_line(&mut line).unwrap_or(0);
                    request.push_str(&line);
                    if read == 0 || line == "\r\n" {
                        break;
                    }
                    if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = value.trim().parse().unwrap_or(0);
                    }
                }
                let mut body = vec![0; length];
                let _ = reader.read_exact(&mut body);
                request.push_str(&String::from_utf8_lossy(&body));

                let _ = write!(reader.get_mut(), "HTTP/1.1 {status} Answer\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}", reply.len());
                if heard.send(request).is_err() {
                    break;
                }
            }
        });
        (address, requests)
    }

    /// A request as the listener heard it: its first line, its head in lower case, its body.
    fn parts(request: &str) -> (String, String, String) {
        let (head, body) = request.split_once("\r\n\r\n").unwrap();
        (head.lines().next().unwrap().to_string(), head.to_ascii_lowercase(), body.to_string())
    }

    /// The promise: of a signal, only its project's name, what happened and a permission's tool
    /// leave the Mac, each as one plain line whatever it holds. Its path and another kind's
    /// `detail` (a command's name) stay, on every channel, and Telegram's token is in the address
    /// it belongs to and nowhere else. Codex's turn goes the same way, in its own words: Claude's
    /// are never put on it.
    #[test]
    fn only_the_name_the_event_and_a_permissions_tool_leave() {
        let tmp = tempfile::tempdir().unwrap();
        let core = core_in(tmp.path());
        let (address, requests) = listener(200, "{\"ok\":true}");
        let path = tmp.path().join("clients").join("paddock").to_string_lossy().into_owned();
        core.with_phone(|phone| phone.telegram = address.clone());

        let permission = Signal { kind: SignalKind::ClaudePermission, path: path.clone(), name: "paddock".into(), detail: Some("Bash".into()), agent: Agent::Claude };
        // A kind whose `detail` is no tool: were it sent, a command's name would be out. Its
        // name isn't ASCII, which a header can't carry as it is.
        let crashed = Signal { kind: SignalKind::ServerCrashed, path: path.clone(), name: "şehir-rehberi".into(), detail: Some("deploy:production".into()), agent: Agent::Claude };
        // A name and a tool's name that try to be more than names: a line's end and a header of
        // their own, a line separator, a direction turned round. Its project is another one.
        let other = tmp.path().join("clients").join("other").to_string_lossy().into_owned();
        let hostile = Signal {
            kind: SignalKind::ClaudePermission,
            path: other,
            name: "pad\r\nX-Injected: yes\u{2028}\u{202e}\0\u{7f}dock".into(),
            detail: Some("Bash\r\nX-Tool: 1\u{2028}\u{202e}".into()),
            agent: Agent::Claude,
        };
        // Codex's permission in the same project, the same minute: its own event, its own words.
        let codex = Signal { agent: Agent::Codex, detail: Some("apply_patch".into()), ..permission.clone() };
        let (asks, fell, codex_asks) = (t!("phone.event.permission"), t!("phone.event.crashed"), t!("phone.event.permission.codex"));
        assert!(![&asks, &fell, &codex_asks].iter().any(|text| text.contains("phone.")), "the texts are in the catalog");
        assert!(codex_asks.contains("Codex") && !codex_asks.contains("Claude"), "{codex_asks}");

        for channel in [Channel::Ntfy, Channel::Telegram, Channel::Webhook] {
            let config = PhoneConfig {
                on: true,
                channel,
                ntfy_server: address.clone(),
                ntfy_topic: "pitwall-topic".into(),
                telegram_token: TOKEN.into(),
                telegram_chat: "42".into(),
                webhook_url: format!("{address}/hook"),
                when: When::Always,
                events: Events::default(),
            };
            core.phone_set(config).unwrap();
            // Each channel in a minute of its own.
            core.with_phone(|phone| phone.sent.clear());

            assert!(core.relay_seen(&permission, Presence::default), "{channel:?}");
            let first = requests.recv_timeout(WAIT).expect("the permission goes out");
            assert!(core.relay_seen(&crashed, Presence::default), "{channel:?}");
            let second = requests.recv_timeout(WAIT).expect("the crash goes out");
            assert!(core.relay_seen(&hostile, Presence::default), "{channel:?}");
            let third = requests.recv_timeout(WAIT).expect("the hostile one goes out");
            assert!(core.relay_seen(&codex, Presence::default), "{channel:?}");
            let fourth = requests.recv_timeout(WAIT).expect("Codex's permission goes out");

            // The hostile names arrive as plain words in the places of the plain ones: no line
            // more in the head, nothing left that ends a line or turns it round.
            assert_eq!(parts(&third).1.lines().count(), parts(&first).1.lines().count(), "{channel:?}: {third:?}");
            assert!(third.contains("padX-Injected: yesdock") && third.contains("(BashX-Tool: 1)"), "{channel:?}: {third:?}");
            assert!(!third.contains(['\u{2028}', '\u{202e}', '\0', '\u{7f}']) && !parts(&third).2.contains(['\r', '\n']), "{channel:?}: {third:?}");

            for request in [&first, &second, &third, &fourth] {
                assert!(!request.contains(&path) && !request.contains("clients"), "{channel:?} sent the path: {request}");
                assert!(!request.contains("deploy"), "{channel:?} sent a command's name: {request}");
                assert_eq!(request.matches(TOKEN).count(), usize::from(channel == Channel::Telegram), "{channel:?}: {request}");
            }
            assert!(!second.contains("Bash"), "{channel:?}: a tool goes with a permission only");
            let codex_line = format!("{codex_asks} (apply_patch)");
            assert!(fourth.contains(&codex_line) && !fourth.contains(&asks), "{channel:?}: {fourth}");

            let (line, head, body) = parts(&first);
            let (line_2, head_2, body_2) = parts(&second);
            match channel {
                Channel::Ntfy => {
                    assert_eq!(line, "POST /pitwall-topic HTTP/1.1");
                    assert!(head.contains("\r\ntitle: paddock\r\n"), "{head}");
                    assert_eq!(body, format!("{asks} (Bash)"));
                    assert!(head_2.contains(&format!("\r\ntitle: =?utf-8?b?{}?=\r\n", BASE64.encode("şehir-rehberi").to_ascii_lowercase())), "{head_2}");
                    assert_eq!(body_2, fell);
                }
                Channel::Telegram => {
                    assert_eq!(line, format!("POST /bot{TOKEN}/sendMessage HTTP/1.1"));
                    let sent: Value = serde_json::from_str(&body).unwrap();
                    assert_eq!((sent["chat_id"].as_str(), sent["text"].as_str()), (Some("42"), Some(format!("paddock — {asks} (Bash)").as_str())));
                    assert_eq!(serde_json::from_str::<Value>(&body_2).unwrap()["text"], format!("şehir-rehberi — {fell}"));
                }
                Channel::Webhook => {
                    assert_eq!(line, "POST /hook HTTP/1.1");
                    let sent: Value = serde_json::from_str(&body).unwrap();
                    let at = sent["at"].as_str().expect("a time");
                    let text = format!("paddock — {asks} (Bash)");
                    assert_eq!(sent, json!({ "project": "paddock", "event": "claude-permission", "tool": "Bash", "text": text, "at": at }));
                    let sent: Value = serde_json::from_str(&body_2).unwrap();
                    assert_eq!((&sent["project"], &sent["event"], &sent["tool"]), (&json!("şehir-rehberi"), &json!("server-crashed"), &Value::Null));
                    let _ = line_2;
                    let sent: Value = serde_json::from_str(&parts(&fourth).2).unwrap();
                    let at = sent["at"].as_str().expect("a time");
                    assert_eq!(sent, json!({ "project": "paddock", "event": "codex-permission", "tool": "apply_patch", "text": format!("paddock — {codex_line}"), "at": at }));
                }
            }
        }
    }

    /// A lap is the user's own work: its job's name, its prompt and its output are theirs, and so
    /// is a folder they picked for it. Of a lap's end only the event leaves, under the project's
    /// name for a listed project's job and under the app's for a folder's, whoever ran it, on
    /// every channel.
    #[test]
    fn a_lap_goes_out_without_its_name_or_its_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let core = core_in(tmp.path());
        let (address, requests) = listener(200, "{\"ok\":true}");
        core.with_phone(|phone| phone.telegram = address.clone());
        let project = tmp.path().join("clients").join("paddock");
        fs::create_dir_all(&project).unwrap();
        let project = project.to_string_lossy().into_owned();
        core.set_favourite(&project, true);
        let folder = tmp.path().join("secret-scratch").to_string_lossy().into_owned();
        let (done, failed) = (t!("phone.event.lapDone"), t!("phone.event.lapFailed"));
        assert!(![&done, &failed].iter().any(|text| text.contains("phone.")), "the texts are in the catalog");

        // (kind, its folder, the name its banner has, whose it is; the project that goes, the event)
        let cases = [
            (SignalKind::LapDone, &project, "paddock", Agent::Claude, Some("paddock"), "lap-done", &done),
            (SignalKind::LapFailed, &project, "paddock", Agent::Codex, Some("paddock"), "lap-failed", &failed),
            (SignalKind::LapFailed, &folder, "secret-scratch", Agent::Claude, None, "lap-failed", &failed),
            (SignalKind::LapDone, &folder, "secret-scratch", Agent::Codex, None, "lap-done", &done),
        ];
        for channel in [Channel::Ntfy, Channel::Telegram, Channel::Webhook] {
            let events = Events { lap_done: true, lap_failed: true, ..Events::default() };
            let config = PhoneConfig {
                on: true,
                channel,
                ntfy_server: address.clone(),
                ntfy_topic: "pitwall-topic".into(),
                telegram_token: TOKEN.into(),
                telegram_chat: "42".into(),
                webhook_url: format!("{address}/hook"),
                when: When::Always,
                events,
            };
            core.phone_set(config).unwrap();

            for (kind, path, name, agent, sent_as, event, text) in &cases {
                core.with_phone(|phone| phone.sent.clear());
                let signal = Signal { kind: *kind, path: path.to_string(), name: name.to_string(), detail: Some("Nightly invoice-run".into()), agent: *agent };
                assert!(core.relay_seen(&signal, Presence::default), "{channel:?} {kind:?}");
                let request = requests.recv_timeout(WAIT).expect("the lap goes out");

                for kept in ["invoice-run", "Nightly", "secret-scratch", "clients", "Codex"] {
                    assert!(!request.contains(kept), "{channel:?} sent {kept:?}: {request}");
                }
                let title = sent_as.unwrap_or("Pitwall");
                let (_, head, body) = parts(&request);
                match channel {
                    Channel::Ntfy => {
                        assert!(head.contains(&format!("\r\ntitle: {}\r\n", title.to_ascii_lowercase())), "{head}");
                        assert_eq!(&body, *text);
                    }
                    Channel::Telegram => assert_eq!(serde_json::from_str::<Value>(&body).unwrap()["text"], format!("{title} — {text}")),
                    Channel::Webhook => {
                        let sent: Value = serde_json::from_str(&body).unwrap();
                        let at = sent["at"].as_str().expect("a time");
                        assert_eq!(sent, json!({ "project": sent_as, "event": event, "tool": null, "text": format!("{title} — {text}"), "at": at }));
                    }
                }
            }
        }
    }

    /// A canvas has a box for a paired phone alone: the channel has no event for one.
    #[test]
    fn a_canvas_never_leaves_through_the_channel() {
        let canvas = Signal { kind: SignalKind::CanvasReady, path: "/p".into(), name: "paddock".into(), detail: Some("Boards".into()), agent: Agent::Claude };
        assert!(offer(&canvas, &Events::default()).is_none());
        assert_eq!(box_of(&canvas), Some(("canvas", "canvas-ready".to_string())));
        assert!(!BOXES.contains(&"canvas"));
    }

    /// The gate: nothing goes while the channel is off, at another moment than the one chosen,
    /// for an event whose box isn't ticked, or for a kind that has no box at all; and what went
    /// doesn't go again within the minute.
    #[test]
    fn nothing_leaves_unless_the_user_asked_for_it() {
        let tmp = tempfile::tempdir().unwrap();
        let core = core_in(tmp.path());
        let (address, requests) = listener(200, "");

        let all = Events { asked: true, permission: true, finished: true, crashed: true, fuel: true, card: true, lap_done: true, lap_failed: true, code: true, mail: true, night: true };
        // Set as it is, whatever moments this system offers: the gate is the same on each.
        let set = |on: bool, when: When, events: Events| {
            let config = PhoneConfig { on, channel: Channel::Webhook, webhook_url: address.clone(), when, events, ..PhoneConfig::default() };
            core.with_phone(|phone| phone.config = config);
        };
        let signal = |kind: SignalKind| Signal { kind, path: "/work/paddock".into(), name: "paddock".into(), detail: Some("Bash".into()), agent: Agent::Claude };
        let here = || Presence { locked: Some(false), idle: Some(Duration::from_secs(20)) };
        let away = || Presence { locked: Some(true), idle: Some(AWAY) };

        // Off, as it is until the user turns it on.
        set(false, When::Always, all);
        assert!(!core.relay_seen(&signal(SignalKind::ClaudeAsking), away));
        assert!(core.phone_test().is_err());

        // For a locked screen, and the user is at the Mac; or the system doesn't say.
        set(true, When::Locked, all);
        assert!(!core.relay_seen(&signal(SignalKind::ClaudeAsking), here));
        assert!(!core.relay_seen(&signal(SignalKind::ClaudeAsking), Presence::default));
        set(true, When::Idle, all);
        assert!(!core.relay_seen(&signal(SignalKind::ClaudeAsking), here));
        assert!(!core.relay_seen(&signal(SignalKind::ClaudeAsking), Presence::default));

        // The boxes that start unticked.
        set(true, When::Always, Events::default());
        for kind in [SignalKind::ClaudeFinished, SignalKind::CardReview, SignalKind::LapDone, SignalKind::LapFailed] {
            assert!(!core.relay_seen(&signal(kind), away), "{kind:?}");
        }

        // The kinds that have no box.
        set(true, When::Always, all);
        for kind in [SignalKind::ClaudeLongTurn, SignalKind::CommandDone, SignalKind::CommandFailed, SignalKind::DepsWaiting, SignalKind::Update] {
            assert!(!core.relay_seen(&signal(kind), away), "{kind:?}");
        }
        assert!(requests.recv_timeout(QUIET).is_err(), "something was sent");

        // The same channel does send once all of it holds: the silence above was the gate's.
        set(true, When::Locked, all);
        assert!(core.relay_seen(&signal(SignalKind::ClaudeAsking), away));
        assert!(requests.recv_timeout(WAIT).is_ok());
        // And not again within the minute.
        assert!(!core.relay_seen(&signal(SignalKind::ClaudeAsking), away));
        assert!(requests.recv_timeout(QUIET).is_err(), "sent twice in a minute");
    }

    /// The moment picked holds until the desktop said it can't tell it: before that, nothing goes
    /// as if "always" had been picked.
    #[test]
    fn a_moment_the_system_has_not_told_of_yet_stays_as_picked() {
        let tells = |locked, idle| Some(presence::Tells { locked, idle });
        assert_eq!(When::Locked.held(None), When::Locked);
        assert_eq!(When::Locked.held(tells(true, true)), When::Locked);
        assert_eq!(When::Locked.held(tells(false, true)), When::Idle);
        assert_eq!(When::Idle.held(tells(false, false)), When::Always);
    }

    /// The address is the user's secret: its file is theirs alone to read, the token never comes
    /// back to the UI (nor in a refusal's words), and a backup has none of it.
    #[test]
    fn the_address_is_kept_private() {
        let tmp = tempfile::tempdir().unwrap();
        let core = core_in(tmp.path());
        let file = tmp.path().join("config").join(FILE);

        let form = PhoneConfig {
            on: true,
            channel: Channel::Telegram,
            telegram_token: TOKEN.into(),
            telegram_chat: "42".into(),
            ntfy_topic: "pitwall-private".into(),
            ..PhoneConfig::default()
        };
        let view = core.phone_set(form.clone()).unwrap();
        assert!(!serde_json::to_string(&view).unwrap().contains(TOKEN));
        assert!(!serde_json::to_string(&core.phone_view()).unwrap().contains(TOKEN));

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        }

        // A refusal that says the request back, as a server does of a path it doesn't know: its
        // reason would be the token's way into Settings.
        let (address, _requests) = listener(404, "{\"ok\":false,\"description\":\"Not Found: /bot123456789:AAH-pit_wall-TOKEN/sendMessage\"}");
        core.with_phone(|phone| phone.telegram = address);
        let refused = core.phone_test().unwrap_err();
        assert!(!refused.contains(TOKEN) && !serde_json::to_string(&core.phone_view()).unwrap().contains(TOKEN), "{refused}");
        // Said back further on, where the reason is cut to a line: no part of it either.
        let (address, _requests) =
            listener(404, "{\"ok\":false,\"description\":\"Not Found: this method is not one the server knows of: /bot123456789:AAH-pit_wall-TOKEN/sendMessage\"}");
        core.with_phone(|phone| phone.telegram = address);
        let refused = core.phone_test().unwrap_err();
        assert!(!refused.contains(&TOKEN[..13]) && !serde_json::to_string(&core.phone_view()).unwrap().contains(&TOKEN[..13]), "{refused}");

        // The form comes back without a token, as the UI has none to send: the stored one stays.
        let view = core.phone_set(PhoneConfig { telegram_token: String::new(), telegram_chat: "43".into(), ..form }).unwrap();
        assert!(view.telegram_token);
        let kept: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!((kept["telegramToken"].as_str(), kept["telegramChat"].as_str()), (Some(TOKEN), Some("43")));

        // A core started on that folder reads it back.
        let again = core_in(tmp.path());
        assert!(matches!(again.with_phone(|phone| phone.config.target(TELEGRAM)), Ok(Target::Telegram { url, .. }) if url.contains(TOKEN)));

        let backup = tmp.path().join("backup.json");
        core.backup_write(&backup, BackupParts { settings: true, projects: true, board: true, activity: true, laps: true }).unwrap();
        let backup = fs::read_to_string(backup).unwrap();
        assert!(!backup.contains(TOKEN) && !backup.contains("pitwall-private") && !backup.contains("telegram"), "{backup}");
    }
}
