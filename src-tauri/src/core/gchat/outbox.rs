//! The messages on their way: one bears a number from the moment it is handed in, the same through
//! every try, so that Google makes one message of them however often a broken line has it sent
//! again. It is tried three times within seconds, then never by itself: one that couldn't go stays
//! where it is, for the user to send again or drop, and one Google may have although it never said
//! so is told as that (`Problem::Unsure`). One chat's go in the order they were written, each
//! chat's on a thread of its own. Memory only.

use super::*;
use crate::gchat::api::Sending;

/// Tries of one message, and the waits between them.
const WAITS: [u64; 2] = if cfg!(test) { [0, 0] } else { [2, 5] };

/// What the box hands in.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Compose {
    /// The box's own number for it, a UUID: handed in twice, it is one message.
    pub id: String,
    pub space: String,
    pub thread: Option<String>,
    /// Chat's Markdown.
    pub text: String,
    /// Files held (`gchat_attach_*`), by their tokens.
    pub files: Vec<String>,
    /// The message quoted, or forwarded from another chat.
    pub quote: Option<String>,
    pub forward: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum OutState {
    Waiting,
    Sending,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutView {
    pub id: String,
    pub space: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
    pub text: String,
    pub files: Vec<String>,
    /// The message it quotes or forwards, as the chat draws one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quote: Option<shape::Quoted>,
    pub at: u64,
    pub state: OutState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<Problem>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<Agent>,
}

struct Entry {
    view: OutView,
    held: Vec<(String, String, Arc<Vec<u8>>)>,
    /// What Google called each file once it had it: a new try sends none twice.
    uploaded: Vec<Value>,
    quote: Option<(Msg, bool)>,
    /// A try of it ended without Google's answer: it may have gone.
    unsure: bool,
}

/// A message let go of before it went: what its box takes back.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Unsent {
    pub text: String,
    pub files: Vec<files::HeldView>,
    /// The message it quoted, or forwarded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quote: Option<Msg>,
    pub forward: bool,
}

#[derive(Default)]
pub(super) struct Outbox {
    entries: Vec<Entry>,
    /// The chats whose thread is at work.
    busy: HashSet<String>,
    /// The numbers that went, each with the message Google made of it, the latest last: one handed
    /// in again went already.
    gone: VecDeque<(String, String)>,
}

impl Outbox {
    /// Everything goes; each message of an agent's among it, and whether it may have gone all the same
    /// (it was on its way, or a try of it had no answer).
    pub fn clear(&mut self) -> Vec<(String, bool)> {
        let dropped = std::mem::take(&mut self.entries);
        dropped.into_iter().filter(|entry| entry.view.agent.is_some()).map(|entry| (entry.view.id, entry.unsure || entry.view.state == OutState::Sending)).collect()
    }

    /// A message is on its way.
    pub fn going(&self) -> bool {
        self.entries.iter().any(|entry| entry.view.state != OutState::Failed)
    }

    fn view(&self) -> Vec<OutView> {
        self.entries.iter().map(|entry| entry.view.clone()).collect()
    }

    /// Put at the end of its chat's; false when it is there or went already.
    fn put(&mut self, entry: Entry) -> bool {
        let known = self.gone.iter().any(|(id, _)| *id == entry.view.id) || self.entries.iter().any(|other| other.view.id == entry.view.id);
        if !known {
            self.entries.push(entry);
        }
        !known
    }
}

impl Core {
    pub fn gchat_outbox(&self) -> Vec<OutView> {
        locked(&self.gchat.outbox).view()
    }

    fn gchat_outbox_told(&self) {
        let view = self.gchat_outbox();
        self.emit(CoreEvent::GChatOutbox(view));
    }

    /// A message the user sends: on its way at once.
    pub fn gchat_send(self: &Arc<Self>, compose: Compose) -> Result<(), Problem> {
        let held = {
            let files = locked(&self.gchat.files);
            compose.files.iter().map(|token| files.held(token).ok_or(Problem::NotFound)).collect::<Result<Vec<_>, _>>()?
        };
        self.gchat_post(&compose, held, None)?;
        // The message holds them now.
        let mut files = locked(&self.gchat.files);
        compose.files.iter().for_each(|token| files.let_go(token));
        Ok(())
    }

    /// `compose` checked and put on its way; `agent` wrote it when it is an agent's.
    pub(super) fn gchat_post(self: &Arc<Self>, compose: &Compose, held: Vec<(String, String, Arc<Vec<u8>>)>, agent: Option<Agent>) -> Result<(), Problem> {
        if !self.gchat_on() {
            return Err(Problem::Off);
        }
        let text = compose.text.trim();
        let fits = crate::start::is_uuid(&compose.id) && names::is_space(&compose.space) && compose.thread.as_deref().is_none_or(|thread| names::is_thread(thread) && names::space_of(thread) == Some(&compose.space));
        if !fits || (text.is_empty() && held.is_empty() && !compose.forward) {
            return Err(Problem::Refused);
        }
        if text.len() > engine::text::MESSAGE_BYTES {
            return Err(Problem::TooLong);
        }
        let quote = match &compose.quote {
            Some(name) => {
                Some((self.gchat_message(name)?, compose.forward))
            }
            None => None,
        };
        let shown = quote.as_ref().map(|(msg, forward)| shape::Quoted {
            name: msg.name.clone(),
            user: msg.user.clone(),
            text: msg.text.clone(),
            from: forward.then(|| {
                let state = locked(&self.gchat.state);
                names::space_of(&msg.name).and_then(|space| state.rooms.get(space)).map(|room| state.title_of(room)).unwrap_or_default()
            }),
            files: msg.files.len(),
        });
        let view = OutView {
            id: compose.id.clone(),
            space: compose.space.clone(),
            thread: compose.thread.clone(),
            text: text.to_string(),
            files: held.iter().map(|(name, ..)| name.clone()).collect(),
            quote: shown,
            at: now_ms(),
            state: OutState::Waiting,
            problem: None,
            agent,
        };
        if locked(&self.gchat.outbox).put(Entry { view, held, uploaded: Vec::new(), quote, unsure: false }) {
            self.gchat_outbox_told();
            self.gchat_outbox_go(&compose.space);
        }
        Ok(())
    }

    /// A message that couldn't go, sent again: the same one.
    pub fn gchat_retry(self: &Arc<Self>, id: &str) -> Result<(), Problem> {
        let space = {
            let mut outbox = locked(&self.gchat.outbox);
            let entry = outbox.entries.iter_mut().find(|entry| entry.view.id == id && entry.view.state == OutState::Failed).ok_or(Problem::NotFound)?;
            entry.view.state = OutState::Waiting;
            entry.view.problem = None;
            entry.view.space.clone()
        };
        self.gchat_outbox_told();
        self.gchat_outbox_go(&space);
        Ok(())
    }

    /// A message that couldn't go, dropped; the user's own comes back for the box, its files held
    /// again and with what it quoted. The agent that waits on one of its own learns it didn't go.
    pub fn gchat_discard(&self, id: &str) -> Result<Unsent, Problem> {
        let entry = {
            let mut outbox = locked(&self.gchat.outbox);
            let at = outbox.entries.iter().position(|entry| entry.view.id == id && entry.view.state != OutState::Sending).ok_or(Problem::NotFound)?;
            let entry = outbox.entries.remove(at);
            if entry.view.agent.is_some() {
                locked(&self.gchat.asks).let_go(id, entry.unsure);
            }
            entry
        };
        self.gchat_outbox_told();
        if entry.view.agent.is_some() {
            return Ok(Unsent::default());
        }
        let (quote, forward) = entry.quote.map_or((None, false), |(msg, forward)| (Some(msg), forward));
        let mut files = locked(&self.gchat.files);
        Ok(Unsent { text: entry.view.text, files: entry.held.into_iter().map(|(name, kind, bytes)| files.hold(name, kind, bytes)).collect(), quote, forward })
    }

    /// Whether message `id` went (as which message), is on its way (none) or failed, for an agent
    /// that waits on it.
    pub(super) fn gchat_sent(&self, id: &str) -> Option<Result<String, Problem>> {
        let outbox = locked(&self.gchat.outbox);
        if let Some((_, name)) = outbox.gone.iter().find(|(gone, _)| gone == id) {
            return Some(Ok(name.clone()));
        }
        match outbox.entries.iter().find(|entry| entry.view.id == id) {
            Some(entry) if entry.view.state == OutState::Failed => Some(Err(entry.view.problem.unwrap_or(Problem::Server))),
            Some(_) => None,
            None => Some(Err(Problem::Cancelled)),
        }
    }

    /// The chat's messages go, one after another, off this thread.
    fn gchat_outbox_go(self: &Arc<Self>, space: &str) {
        if !locked(&self.gchat.outbox).busy.insert(space.to_string()) {
            return;
        }
        let (core, space) = (Arc::clone(self), space.to_string());
        std::thread::spawn(move || {
            while let Some(id) = core.gchat_outbox_next(&space) {
                core.gchat_deliver(&id);
            }
        });
    }

    /// The next of the chat's messages, taken; none lets its thread go.
    fn gchat_outbox_next(&self, space: &str) -> Option<String> {
        let mut outbox = locked(&self.gchat.outbox);
        match outbox.entries.iter_mut().find(|entry| entry.view.space == space && entry.view.state == OutState::Waiting) {
            Some(entry) => {
                entry.view.state = OutState::Sending;
                Some(entry.view.id.clone())
            }
            None => {
                outbox.busy.remove(space);
                None
            }
        }
    }

    fn gchat_deliver(&self, id: &str) {
        self.gchat_outbox_told();
        let mut waits = WAITS.iter();
        let came = loop {
            match self.gchat_deliver_once(id) {
                Err(problem @ (Problem::Offline | Problem::Timeout | Problem::Server | Problem::Limited | Problem::Unsure)) => match waits.next() {
                    Some(wait) => std::thread::sleep(Duration::from_secs(*wait)),
                    None => break Err(problem),
                },
                came => break came,
            }
        };
        let sent = {
            let mut outbox = locked(&self.gchat.outbox);
            match (&came, outbox.entries.iter().position(|entry| entry.view.id == id)) {
                (Ok(msg), Some(at)) => {
                    outbox.entries.remove(at);
                    outbox.gone.push_back((id.to_string(), msg.name.clone()));
                    while outbox.gone.len() > 200 {
                        outbox.gone.pop_front();
                    }
                }
                (Err(problem), Some(at)) => {
                    let entry = &mut outbox.entries[at];
                    entry.view.state = OutState::Failed;
                    entry.view.problem = Some(if entry.unsure { Problem::Unsure } else { *problem });
                }
                // Signed out meanwhile.
                (_, None) => return,
            }
            came.ok()
        };
        if let Some(msg) = sent {
            // What the user wrote is read by them.
            {
                let mut state = locked(&self.gchat.state);
                if let Some(room) = names::space_of(&msg.name).and_then(|space| state.rooms.get_mut(space)) {
                    room.read_at = room.read_at.map(|read| read.max(msg.at));
                }
            }
            self.gchat_put(&msg);
            self.gchat_recount();
        }
        self.gchat_outbox_told();
    }

    fn gchat_deliver_once(&self, id: &str) -> Result<Msg, Problem> {
        // Each file first, once.
        loop {
            let next = {
                let outbox = locked(&self.gchat.outbox);
                let entry = outbox.entries.iter().find(|entry| entry.view.id == id).ok_or(Problem::Cancelled)?;
                entry.held.get(entry.uploaded.len()).cloned().map(|file| (entry.view.space.clone(), file))
            };
            let Some((space, (name, kind, bytes))) = next else { break };
            let there = self.gchat_ask(|api| api.upload(&space, &name, &kind, &bytes))?;
            if let Some(entry) = locked(&self.gchat.outbox).entries.iter_mut().find(|entry| entry.view.id == id) {
                entry.uploaded.push(there);
            }
        }
        let (view, files, quote) = {
            let outbox = locked(&self.gchat.outbox);
            let entry = outbox.entries.iter().find(|entry| entry.view.id == id).ok_or(Problem::Cancelled)?;
            (entry.view.clone(), entry.uploaded.clone(), entry.quote.clone())
        };
        let mark = view.agent.map(|agent| engine::text::marked(agent, &view.id));
        let came = self.gchat_ask(|api| {
            let sending = Sending {
                text: &view.text,
                thread: view.thread.as_deref(),
                files: files.clone(),
                quote: quote.as_ref().map(|(msg, forward)| (msg.name.as_str(), msg.stamp.as_str(), *forward)),
                request: &view.id,
                mark: mark.as_deref(),
            };
            api.send_message(&view.space, &sending)
        });
        let raw = match (came, &mark) {
            // One tried before may be there under its own name already.
            (Err(Problem::Refused), Some(mark)) => self.gchat_ask(|api| api.message(&format!("{}/messages/{mark}", view.space))).map_err(|_| Problem::Refused)?,
            (came, _) => came.inspect_err(|problem| {
                if *problem == Problem::Unsure {
                    if let Some(entry) = locked(&self.gchat.outbox).entries.iter_mut().find(|entry| entry.view.id == id) {
                        entry.unsure = true;
                    }
                }
            })?,
        };
        let msg = self.gchat_shaped(vec![raw]).remove(0);
        // One that was there already is echoed, not told whole.
        if msg.at == 0 {
            if let Ok(whole) = self.gchat_one(&msg.name) {
                return Ok(whole);
            }
        }
        Ok(msg)
    }
}
