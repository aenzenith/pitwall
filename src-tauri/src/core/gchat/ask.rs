//! What an agent asks to write in Google Chat (`core/radio/gchat_tools.rs`): checked here, whoever
//! asks, and gone at once only where the user said so for that chat; else it waits for their yes on
//! a card of Pitwall's, half an hour at most. What the card shows is what goes, once: an agent
//! can't change a message that waits. A file, everyone named and a chat with people from outside
//! are always asked about. Memory only.

use super::*;
use crate::core::signals::Signal;
use crate::gchat::text::{of_agent, AGENT_BYTES};

/// A message waits this long for the user's word.
const WAITS: u64 = 30 * 60 * 1000;
/// Messages a session asks for in a minute, and a project in an hour.
const PER_MINUTE: usize = 4;
const PER_HOUR: usize = 30;
const FILES: usize = 3;
const FILES_BYTES: u64 = 25 * 1024 * 1024;
/// How long the answer to an agent waits for Google.
const SENDS: Duration = Duration::from_secs(25);
const ENDED: usize = 200;

/// What a tool wants of a chat bound to its project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::core) enum Reach {
    Read,
    Write,
}

/// What an agent wants to do.
pub(in crate::core) struct Wanted {
    pub agent: Agent,
    pub session: String,
    pub path: String,
    /// The chat, by Google's name.
    pub space: String,
    pub deed: Deed,
}

pub(in crate::core) enum Deed {
    Say {
        text: String,
        thread: Option<String>,
        /// Paths in the project's folder.
        files: Vec<String>,
    },
    React {
        message: String,
        emoji: String,
    },
}

/// What came of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::core) enum Asked {
    /// It waits for the user's yes, under this number.
    Waits(String),
    /// Sent: the message, by Google's name (none of a reaction).
    Went(Option<String>),
    /// Still on its way, under this number.
    Going(String),
}

/// How a request ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::core) enum Ended {
    Waits,
    Sent(Option<String>),
    Going,
    /// The user said no, with their words when they gave some.
    Refused(String),
    Failed(Problem),
    /// Its time was up, or the chat, the session or the radio went.
    Dropped,
}

#[derive(Clone)]
pub(super) struct Ask {
    id: String,
    at: u64,
    pub agent: Agent,
    pub session: String,
    pub path: String,
    pub space: String,
    what: What,
    everyone: bool,
    outside: bool,
    /// The user said yes and it is being handed over: no second word on it is taken.
    going: bool,
}

#[derive(Clone)]
enum What {
    /// The text as the agent wrote it, `@[Name]` for a person.
    Say { text: String, thread: Option<String>, files: Vec<(String, String, Arc<Vec<u8>>)> },
    React { message: String, emoji: String },
}

#[derive(Default)]
pub(super) struct Asks {
    waiting: Vec<Ask>,
    ended: VecDeque<(String, String, Ended)>,
    /// When each session, and each project, asked.
    asked: HashMap<String, Vec<u64>>,
    looked: Option<Instant>,
}

impl Asks {
    pub fn waiting(&self) -> usize {
        self.waiting.len()
    }

    fn end(&mut self, id: &str, session: &str, ended: Ended) {
        self.ended.retain(|(known, ..)| known != id);
        self.ended.push_back((id.into(), session.into(), ended));
        while self.ended.len() > ENDED {
            self.ended.pop_front();
        }
    }

    /// The user dropped the message on its way that `id` became: it didn't go, or (`unsure`) may have.
    pub(super) fn let_go(&mut self, id: &str, unsure: bool) {
        if let Some((.., ended)) = self.ended.iter_mut().find(|(known, ..)| known == id) {
            *ended = if unsure { Ended::Failed(Problem::Unsure) } else { Ended::Dropped };
        }
    }

    /// Whether the session, or its project, asks too often; counted when it doesn't.
    fn often(&mut self, session: &str, path: &str, now: u64) -> Option<&'static str> {
        let mut count = |key: String, within: u64| {
            let times = self.asked.entry(key).or_default();
            times.retain(|at| now.saturating_sub(*at) < within);
            times.len()
        };
        let (own, all) = (format!("s {session}"), format!("p {path}"));
        if count(own.clone(), 60_000) >= PER_MINUTE {
            return Some("That is more than this session may write in a minute. Put what is left into one message, later.");
        }
        if count(all.clone(), 3_600_000) >= PER_HOUR {
            return Some("This project's agents wrote as much as they may within an hour. Tell the user instead.");
        }
        for key in [own, all] {
            self.asked.entry(key).or_default().push(now);
        }
        None
    }
}

/// A request as its card shows it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AskView {
    pub id: String,
    pub agent: Agent,
    pub path: String,
    pub project: String,
    /// The card its session works on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card: Option<String>,
    pub space: String,
    pub title: String,
    pub kind: ChatKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
    /// The thread's first words, or those of the message reacted to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub under: Option<String>,
    /// The message as the agent wrote it, `@[Name]` for a person.
    pub text: String,
    /// The people its `@[…]` do name.
    pub named: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub emoji: Option<String>,
    pub files: Vec<AskFile>,
    pub everyone: bool,
    pub outside: bool,
    /// "Always here" would let the next one go unasked.
    pub always: bool,
    pub at: u64,
    pub until: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AskFile {
    pub name: String,
    pub kind: String,
    pub size: usize,
}

/// The user's word on a request.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Answered {
    /// It goes, with the words as the card held them; `always`: this chat asks no more.
    Send {
        text: Option<String>,
        #[serde(default)]
        always: bool,
    },
    Refuse {
        #[serde(default)]
        words: String,
    },
}

/// The names an agent's text sets between `@[` and `]`.
fn names_in(text: &str) -> Vec<String> {
    text.split("@[").skip(1).filter_map(|rest| rest.split_once(']')).map(|(name, _)| name.trim().to_string()).filter(|name| !name.contains('\n')).collect()
}

/// A file as it goes: its name, its type and its bytes.
type Whole = (String, String, Arc<Vec<u8>>);

/// The files an agent wants to send, read whole: in its project's folder with links followed, no
/// secret by its name or its words, none Git leaves out.
fn files_of(path: &str, wanted: &[String]) -> Result<Vec<Whole>, String> {
    if wanted.len() > FILES {
        return Err(format!("{FILES} files at most go with a message."));
    }
    let root = std::fs::canonicalize(path).map_err(|_| "The project's folder isn't there.".to_string())?;
    let mut room = FILES_BYTES;
    let mut found = Vec::new();
    for file in wanted {
        let outside = || format!("`{file}` isn't a file of this project: only those can be sent.");
        let real = std::fs::canonicalize(root.join(file)).map_err(|_| outside())?;
        let relative = real.strip_prefix(&root).map_err(|_| outside())?.to_path_buf();
        let said = relative.to_string_lossy().replace('\\', "/");
        let hidden = relative.components().any(|part| part.as_os_str().eq_ignore_ascii_case(".git"));
        if hidden || crate::core::second_eye::secret(&said) {
            return Err(format!("`{file}` may hold a secret: it isn't sent."));
        }
        match crate::git::ignores(path, &relative) {
            Some(false) => {}
            Some(true) => return Err(format!("Git leaves `{file}` out of the project: it isn't sent.")),
            None => return Err(format!("Git couldn't say whether `{file}` belongs to the project: it isn't sent.")),
        }
        let bytes = crate::files::read_regular(&real, room).ok_or_else(|| format!("`{file}` isn't a regular file, or the files are over {} MB together.", FILES_BYTES >> 20))?;
        if bytes.is_empty() {
            return Err(format!("`{file}` is empty."));
        }
        if crate::core::second_eye::account_key(&said, &String::from_utf8_lossy(&bytes)) {
            return Err(format!("`{file}` holds a key: it isn't sent."));
        }
        room -= bytes.len() as u64;
        let name = crate::mail::names::safe_file_name(&relative.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default());
        let kind = files::kind_of(&name).to_string();
        found.push((name, kind, Arc::new(bytes)));
    }
    Ok(found)
}

/// Why a request to Google came to nothing, in an agent's words: never Google's.
pub(in crate::core) fn failed(problem: Problem) -> String {
    match problem {
        Problem::Off | Problem::SignedOut => "Google Chat is off or signed out in Pitwall (Settings › Integrations). Tell the user so.",
        Problem::Expired | Problem::Auth | Problem::Token => "Pitwall's sign-in to Google Chat is over: the user signs in again in Settings › Integrations › Google Chat.",
        Problem::Scope => "The user didn't give Pitwall that permission at Google.",
        Problem::Setup | Problem::NotEnabled | Problem::NoClient => "Google doesn't take messages from Pitwall's Google project yet: its Chat app isn't set up. Tell the user so.",
        Problem::Denied => "Google said no: a rule of the chat's, or of the company's.",
        Problem::Limited => "Google wants fewer requests: try again in a minute.",
        Problem::NotFound => "It isn't there any more in Google Chat.",
        Problem::TooLong => "The message is too long.",
        Problem::TooBig => "A file is too big.",
        Problem::Offline | Problem::Timeout | Problem::Server => "Google Chat couldn't be reached. Tell the user, or try again later.",
        Problem::Unsure => "Google's answer never came. The message may have gone: look with gchat_read before you send it again.",
        _ => "Google Chat didn't take it.",
    }
    .into()
}

impl Core {
    /// What the project's agents may do in a chat, by the project's own word, else by that for every
    /// project; none when it is bound to neither (or they may do nothing there): all are one to an
    /// agent.
    pub(super) fn gchat_right(&self, path: &str, space: &str) -> Option<ProjectChat> {
        self.lock().settings.chats_of(path).into_iter().find(|chat| chat.space == space && chat.agents != ChatRight::None)
    }

    /// Whether the project's agents may write in a chat as the user has it now; `unasked`, by
    /// themselves.
    fn gchat_lets(&self, path: &str, space: &str, unasked: bool) -> bool {
        self.gchat_right(path, space).is_some_and(|chat| chat.agents == ChatRight::Send || (chat.agents == ChatRight::Ask && !unasked))
    }

    /// Whether people from outside the user's company are, or may come, in.
    fn gchat_outside(&self, space: &str) -> bool {
        let state = locked(&self.gchat.state);
        // One whose people aren't known, or whose place isn't told, is taken for one with some.
        state.rooms.get(space).is_none_or(|room| room.raw.external_user_allowed || room.members.as_ref().is_none_or(|(_, members)| members.is_empty() || members.iter().any(|member| member.affiliation != "INTERNAL")))
    }

    fn gchat_members_named(&self, space: &str) -> Result<Vec<(String, String)>, Problem> {
        Ok(self.gchat_names_in(space)?.into_iter().map(|person| (person.user, person.name)).collect())
    }

    /// An agent's wish: checked, then done at once where the user lets this chat's go unasked, else
    /// put up for their yes. `agreed`: they said yes already, on Delta's own card.
    pub(in crate::core) fn gchat_want(self: &Arc<Self>, wanted: Wanted, agreed: bool) -> Result<Asked, String> {
        if !self.gchat_on() {
            return Err(failed(Problem::Off));
        }
        let let_in = || match self.gchat_right(&wanted.path, &wanted.space) {
            None => Err(reach::NO_CHAT.to_string()),
            Some(chat) if chat.agents == ChatRight::Read => Err("The user lets this project's agents only read that chat.".to_string()),
            Some(chat) => Ok(chat),
        };
        let_in()?;
        if locked(&self.gchat.asks).waiting.iter().any(|ask| ask.session == wanted.session) {
            return Err("A message of this session waits for the user's yes already: gchat_wait tells what came of it.".into());
        }
        // Who is in it says whom a text may name, and whether anyone is from outside.
        let members = self.gchat_members_named(&wanted.space).map_err(failed)?;
        let (what, everyone, files) = match &wanted.deed {
            Deed::Say { text, thread, files } => {
                let text = text.trim().to_string();
                if text.is_empty() && files.is_empty() {
                    return Err("Give the message's `text`.".into());
                }
                let (ready, everyone) = of_agent(&text, &members);
                if text.len() > AGENT_BYTES || ready.len() > AGENT_BYTES * 2 {
                    return Err(format!("A message is {} KB at most: say it shorter.", AGENT_BYTES / 1024));
                }
                let files = files_of(&wanted.path, files)?;
                let any = !files.is_empty();
                (What::Say { text, thread: thread.clone(), files }, everyone, any)
            }
            Deed::React { message, emoji } => {
                if emoji.len() > 32 || emoji.is_empty() || emoji.chars().any(|letter| letter.is_ascii_alphanumeric() && !emoji.contains('\u{20e3}')) {
                    return Err("`emoji` is one emoji, such as 👍.".into());
                }
                (What::React { message: message.clone(), emoji: emoji.clone() }, false, false)
            }
        };
        let outside = self.gchat_outside(&wanted.space);
        // As the user has it now: Google was asked meanwhile.
        let chat = let_in()?;
        if let Some(why) = locked(&self.gchat.asks).often(&wanted.session, &wanted.path, now_ms()) {
            return Err(why.into());
        }
        let ask = Ask { id: crate::start::new_uuid(), at: now_ms(), agent: wanted.agent, session: wanted.session, path: wanted.path, space: wanted.space, what, everyone, outside, going: false };
        if agreed || (chat.agents == ChatRight::Send && !everyone && !outside && !files) {
            self.gchat_hand(&ask, !agreed).map_err(failed)?;
            return self.gchat_came(&ask).map_err(failed);
        }

        let id = ask.id.clone();
        let (path, agent) = (ask.path.clone(), ask.agent);
        {
            let mut asks = locked(&self.gchat.asks);
            if asks.waiting.iter().any(|other| other.session == ask.session) {
                return Err("A message of this session waits for the user's yes already.".into());
            }
            asks.waiting.push(ask);
        }
        self.gchat_asks_told();
        let name = self.project_name(&path);
        self.signal(Signal { kind: SignalKind::ChatAsked, path, name, detail: Some(chat.name), agent });
        Ok(Asked::Waits(id))
    }

    /// A request handed over: a reaction put there, a message on its way. Nothing went when it
    /// fails; what the user lets the agents do there is looked at right before.
    fn gchat_hand(self: &Arc<Self>, ask: &Ask, unasked: bool) -> Result<(), Problem> {
        let lets = || if self.gchat_lets(&ask.path, &ask.space, unasked) { Ok(()) } else { Err(Problem::Refused) };
        match &ask.what {
            What::React { message, emoji } => {
                lets()?;
                self.gchat_react(message, emoji, true)
            }
            What::Say { text, thread, files } => {
                let members = self.gchat_members_named(&ask.space)?;
                let (ready, _) = of_agent(text, &members);
                let compose = Compose { id: ask.id.clone(), space: ask.space.clone(), thread: thread.clone(), text: ready, ..Compose::default() };
                lets()?;
                self.gchat_post(&compose, files.clone(), Some(ask.agent))
            }
        }
    }

    /// What came of a request handed over, waited for a while.
    fn gchat_came(&self, ask: &Ask) -> Result<Asked, Problem> {
        if matches!(ask.what, What::React { .. }) {
            return Ok(Asked::Went(None));
        }
        let until = Instant::now() + SENDS;
        locked(&self.gchat.asks).end(&ask.id, &ask.session, Ended::Going);
        while Instant::now() < until {
            if let Some(came) = self.gchat_sent(&ask.id) {
                // Let go of meanwhile (dropped by the user, or signed out): what is noted of it says
                // whether it may have gone.
                if came == Err(Problem::Cancelled) {
                    let noted = locked(&self.gchat.asks).ended.iter().find(|(known, ..)| *known == ask.id).map(|(.., ended)| ended.clone());
                    if noted == Some(Ended::Failed(Problem::Unsure)) {
                        return Err(Problem::Unsure);
                    }
                }
                return came.map(|name| Asked::Went(Some(name)));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Ok(Asked::Going(ask.id.clone()))
    }

    /// The requests that wait, the oldest first.
    pub fn gchat_asks(&self) -> Vec<AskView> {
        let titles: HashMap<String, String> = self.board().cards.iter().filter_map(|card| Some((card.session.clone()?, card.title.clone()))).collect();
        let projects: HashMap<String, (String, HashMap<String, ProjectChat>)> = {
            let inner = self.lock();
            let paths: HashSet<String> = locked(&self.gchat.asks).waiting.iter().map(|ask| ask.path.clone()).collect();
            paths.into_iter().map(|path| (path.clone(), (super::super::signals::name_of(&inner, &path), inner.settings.chats_of(&path).into_iter().map(|chat| (chat.space.clone(), chat)).collect()))).collect()
        };
        let state = locked(&self.gchat.state);
        let asks = locked(&self.gchat.asks);
        asks.waiting
            .iter()
            .map(|ask| {
                let (project, chats) = projects.get(&ask.path).cloned().unwrap_or_default();
                let chat = chats.get(&ask.space);
                let name_of = |user: &str| state.name_of(user);
                let msgs = || state.talks.iter().flat_map(|talk| &talk.msgs).chain(state.rooms.get(&ask.space).into_iter().flat_map(|room| &room.recent));
                let first = |thread: &str| msgs().filter(|msg| msg.thread == thread).min_by_key(|msg| msg.at);
                let (text, thread, emoji, files, under) = match &ask.what {
                    What::Say { text, thread, files } => (text.clone(), thread.clone(), None, files.iter().map(|(name, kind, bytes)| AskFile { name: name.clone(), kind: kind.clone(), size: bytes.len() }).collect(), thread.as_deref().and_then(first)),
                    What::React { message, emoji } => (String::new(), None, Some(emoji.clone()), Vec::new(), msgs().find(|msg| &msg.name == message)),
                };
                let known: Vec<String> = state.rooms.get(&ask.space).map(|room| state.others(room)).unwrap_or_default().iter().filter_map(|user| state.name_of(user)).collect();
                AskView {
                    id: ask.id.clone(),
                    agent: ask.agent,
                    path: ask.path.clone(),
                    project,
                    card: titles.get(&ask.session).cloned(),
                    space: ask.space.clone(),
                    title: state.rooms.get(&ask.space).map(|room| state.title_of(room)).filter(|title| !title.is_empty()).or_else(|| chat.map(|chat| chat.name.clone())).unwrap_or_default(),
                    kind: chat.map(|chat| chat.kind).unwrap_or_default(),
                    under: under.map(|msg| shape::line(&msg.text, &name_of, 160)),
                    named: names_in(&text).into_iter().filter(|name| name.eq_ignore_ascii_case("all") || known.iter().any(|known| known.to_lowercase() == name.to_lowercase())).collect(),
                    text,
                    thread,
                    emoji,
                    files,
                    everyone: ask.everyone,
                    outside: ask.outside,
                    always: chat.is_some_and(|chat| chat.agents == ChatRight::Ask) && !ask.outside,
                    at: ask.at,
                    until: ask.at + WAITS,
                }
            })
            .collect()
    }

    /// The picture of a file a request would send.
    pub fn gchat_ask_picture(&self, id: &str, index: usize) -> Option<String> {
        let bytes = {
            let asks = locked(&self.gchat.asks);
            match &asks.waiting.iter().find(|ask| ask.id == id)?.what {
                What::Say { files, .. } => Arc::clone(&files.get(index)?.2),
                What::React { .. } => return None,
            }
        };
        files::picture_url(&bytes)
    }

    /// The user's word on a request: it goes once, or not at all. One that couldn't be handed over
    /// stays on its card, with the words as the user left them.
    pub fn gchat_answer(self: &Arc<Self>, id: &str, answer: &Answered) -> Result<(), Problem> {
        // Too long as the user made it: the card stays with it.
        if let Answered::Send { text: Some(text), .. } = answer {
            if text.len() > AGENT_BYTES * 2 {
                return Err(Problem::TooLong);
            }
        }
        let ask = {
            let mut asks = locked(&self.gchat.asks);
            let ask = asks.waiting.iter_mut().find(|ask| ask.id == id && !ask.going).ok_or(Problem::NotFound)?;
            if let (Answered::Send { text: Some(new), .. }, What::Say { text, files, .. }) = (answer, &mut ask.what) {
                if new.trim().is_empty() && files.is_empty() {
                    return Err(Problem::Refused);
                }
                text.clone_from(new);
            }
            ask.going = true;
            ask.clone()
        };
        let handed = match answer {
            Answered::Refuse { .. } => Ok(()),
            Answered::Send { always, .. } => {
                let bound = if *always && !ask.outside && self.gchat_lets(&ask.path, &ask.space, false) { self.gchat_bind(&ask.space, &ask.path, ChatRight::Send).map(|_| ()) } else { Ok(()) };
                bound.and_then(|()| self.gchat_hand(&ask, false))
            }
        };
        // A bond that went takes its request with it.
        let stays = handed.is_err() && self.gchat_lets(&ask.path, &ask.space, false);
        {
            let mut asks = locked(&self.gchat.asks);
            if stays {
                if let Some(ask) = asks.waiting.iter_mut().find(|ask| ask.id == id) {
                    ask.going = false;
                }
            } else {
                asks.waiting.retain(|ask| ask.id != id);
                let ended = match (answer, &handed) {
                    (Answered::Refuse { words }, _) => Ended::Refused(words.trim().chars().take(500).collect()),
                    (_, Err(problem)) => Ended::Failed(*problem),
                    _ => Ended::Going,
                };
                asks.end(&ask.id, &ask.session, ended);
            }
        }
        self.gchat_asks_told();
        handed?;
        if matches!(answer, Answered::Refuse { .. }) {
            return Ok(());
        }
        let came = self.gchat_came(&ask);
        let ended = match &came {
            Ok(Asked::Went(name)) => Ended::Sent(name.clone()),
            // Noted already, before it was waited for: the user may have dropped it since.
            Ok(_) => return Ok(()),
            Err(problem) => Ended::Failed(*problem),
        };
        locked(&self.gchat.asks).end(&ask.id, &ask.session, ended);
        came.map(|_| ())
    }

    /// What came of a request of `session`'s; none for one it never made.
    pub(in crate::core) fn gchat_ended(&self, session: &str, id: &str) -> Option<Ended> {
        let ended = {
            let asks = locked(&self.gchat.asks);
            if asks.waiting.iter().any(|ask| ask.id == id && ask.session == session) {
                return Some(Ended::Waits);
            }
            asks.ended.iter().find(|(known, by, _)| known == id && by == session).map(|(_, _, ended)| ended.clone())?
        };
        if ended != Ended::Going {
            return Some(ended);
        }
        Some(match self.gchat_sent(id) {
            Some(Ok(name)) => Ended::Sent(Some(name)),
            // Gone from the outbox with nothing noted of its end: it may have gone.
            Some(Err(Problem::Cancelled)) => Ended::Failed(Problem::Unsure),
            Some(Err(problem)) => Ended::Failed(problem),
            None => Ended::Going,
        })
    }

    /// The requests `which` holds for go unanswered.
    pub(super) fn gchat_asks_drop(&self, which: impl Fn(&Ask) -> bool) {
        let any = {
            let mut asks = locked(&self.gchat.asks);
            let gone: Vec<(String, String)> = asks.waiting.iter().filter(|ask| which(ask)).map(|ask| (ask.id.clone(), ask.session.clone())).collect();
            asks.waiting.retain(|ask| !gone.iter().any(|(id, _)| *id == ask.id));
            for (id, session) in &gone {
                asks.end(id, session, Ended::Dropped);
            }
            !gone.is_empty()
        };
        if any {
            self.gchat_asks_told();
        }
    }

    /// Those of a chat whose project may no longer write there go.
    pub(super) fn gchat_asks_let_go(&self, space: &str) {
        let paths: HashSet<String> = locked(&self.gchat.asks).waiting.iter().filter(|ask| ask.space == space).map(|ask| ask.path.clone()).collect();
        let shut: HashSet<String> = paths.into_iter().filter(|path| !self.gchat_lets(path, space, false)).collect();
        if !shut.is_empty() {
            self.gchat_asks_drop(|ask| ask.space == space && shut.contains(&ask.path));
        }
    }

    fn gchat_asks_told(&self) {
        let asks = self.gchat_asks();
        self.emit(CoreEvent::GChatAsks(asks));
        self.gchat_recount();
    }

    /// Requests whose time is up go, and those whose agent's radio, session or project went.
    pub(super) fn gchat_asks_due(&self) {
        let held: Vec<(Agent, String, String)> = {
            let mut asks = locked(&self.gchat.asks);
            if asks.waiting.is_empty() || asks.looked.is_some_and(|at| at.elapsed() < Duration::from_secs(5)) {
                return;
            }
            asks.looked = Some(Instant::now());
            asks.waiting.iter().map(|ask| (ask.agent, ask.session.clone(), ask.path.clone())).collect()
        };
        let mut gone: HashSet<String> = HashSet::new();
        for (agent, session, path) in held {
            let project = {
                let inner = self.lock();
                listed(&inner).iter().any(|known| same_path(known, &path))
            };
            let radio = self.radio_lets(agent, "gchat_send") || self.assistant_session().as_deref() == Some(session.as_str());
            let ended = self.running_of(agent).is_some_and(|running| !running.contains_key(&session)) && self.chat_holding(&session).is_none();
            if !project || !radio || ended {
                gone.insert(session);
            }
        }
        let now = now_ms();
        self.gchat_asks_drop(|ask| !ask.going && (now.saturating_sub(ask.at) >= WAITS || gone.contains(&ask.session)));
    }
}
