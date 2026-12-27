//! Google Chat over the radio, and Delta's (`core/gchat/`): the chats the user bound to the
//! caller's project and no other, each and each message by a short name of Pitwall's own. A chat
//! that isn't bound is answered as one that isn't there. What a session wants to write goes at once
//! only where the user said so for that chat, else it waits on their card (`core/gchat/ask.rs`);
//! Delta's always came to its own card first (`ALWAYS_ASKED`). The laps' sessions, and one that
//! can't be told, write nothing. Nothing is edited or deleted, and nothing read here is marked read.

use serde_json::Value;

use super::super::gchat::{failed, Asked, Deed, Ended, Reach, Wanted};
use super::tools::{refused, text, Outcome};
use super::*;

/// How long `gchat_wait` waits when a call names no time, and at most: under the line's own minute.
const WAIT_DEFAULT: u64 = 30;
const WAIT_MOST: u64 = 45;
const LOOK: Duration = Duration::from_millis(500);

const UNTOLD: &str = "Pitwall can't tell which session this call comes from, or it is one of the laps' own: it writes nothing in Google Chat.";
const WAITS: &str = "It waits for the user's yes in Pitwall, and they were told. Go on with your work, or call gchat_wait with this request to hear what came of it";

fn sent(name: String) -> CallResult {
    CallResult::ChatSent { name }
}

/// The paths under `files`, none when left out.
fn files_in(args: &Value) -> Result<Vec<String>, &'static str> {
    match args.get("files") {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(files)) => files.iter().map(|file| file.as_str().map(str::to_string).ok_or("`files` is a list of paths in the project's folder.")).collect(),
        Some(_) => Err("`files` is a list of paths in the project's folder."),
    }
}

impl Core {
    /// `agreed`: the user said yes on Delta's own card.
    pub(super) fn radio_gchat(self: &Arc<Self>, agent: Agent, project: &ProjectView, name: &str, session: Option<&str>, args: &Value, agreed: bool) -> Outcome {
        let done = match name {
            "gchat_spaces" => self.gchat_tool_chats(&project.path).map(|(count, lines)| (Reply::ok(lines), CallResult::ChatList { count })),
            "gchat_read" => self.radio_gchat_read(project, args),
            "gchat_search" => self.radio_gchat_search(project, args),
            "gchat_send" | "gchat_react" => self.radio_gchat_write(agent, project, name, session, args, agreed),
            _ => self.radio_gchat_wait(project, session, args),
        };
        done.unwrap_or_else(refused)
    }

    fn radio_gchat_read(&self, project: &ProjectView, args: &Value) -> Result<Outcome, String> {
        let number = |key: &str| args.get(key).and_then(Value::as_u64);
        let under = text(args, "under").map(|id| self.gchat_message_of(&project.path, id)).transpose()?;
        let mut chat = match (&under, text(args, "chat")) {
            // A thread says its chat by itself.
            (Some((_, space)), None) => self.gchat_chat_by(&project.path, space, Reach::Read)?,
            (_, id) => self.gchat_chat_of(&project.path, id, Reach::Read)?,
        };
        if let Some((_, space)) = under.as_ref().filter(|(_, space)| *space != chat.space) {
            chat = self.gchat_chat_by(&project.path, space, Reach::Read)?;
        }
        let since = number("minutes").map(|minutes| now_ms().saturating_sub(minutes.saturating_mul(60_000)));
        let (count, lines) = self.gchat_tool_read(&project.path, &chat, under.as_ref().map(|(message, _)| message.as_str()), since, number("limit"))?;
        Ok((Reply::ok(lines), CallResult::ChatRead { count, name: chat.name }))
    }

    fn radio_gchat_search(&self, project: &ProjectView, args: &Value) -> Result<Outcome, String> {
        let query = text(args, "query").ok_or("Give the words to look for as `query`.")?;
        let chat = text(args, "chat").map(|id| self.gchat_chat_of(&project.path, Some(id), Reach::Read)).transpose()?;
        let (count, lines) = self.gchat_tool_search(&project.path, query, chat.as_ref())?;
        Ok((Reply::ok(lines), CallResult::ChatRead { count, name: chat.map(|chat| chat.name).unwrap_or_default() }))
    }

    fn radio_gchat_write(self: &Arc<Self>, agent: Agent, project: &ProjectView, name: &str, session: Option<&str>, args: &Value, agreed: bool) -> Result<Outcome, String> {
        let session = session.filter(|session| !self.radio_lap_layer(agent, Some(session))).ok_or(UNTOLD)?;
        let path = project.path.as_str();
        let (chat, deed) = if name == "gchat_react" {
            let (message, space) = self.gchat_message_of(path, text(args, "message").ok_or("Name the message with `message`: its id, as gchat_read gives it.")?)?;
            let emoji = text(args, "emoji").ok_or("`emoji` is one emoji, such as 👍.")?.to_string();
            (self.gchat_chat_by(path, &space, Reach::Write)?, Deed::React { message, emoji })
        } else {
            let under = text(args, "under").map(|id| self.gchat_message_of(path, id)).transpose()?;
            let chat = match (&under, text(args, "chat")) {
                (Some((_, space)), _) => self.gchat_chat_by(path, space, Reach::Write)?,
                (None, id) => self.gchat_chat_of(path, id, Reach::Write)?,
            };
            let thread = under.map(|(message, _)| self.gchat_thread_of(&message)).transpose()?;
            (chat, Deed::Say { text: text(args, "text").unwrap_or_default().to_string(), thread, files: files_in(args)? })
        };
        let wanted = Wanted { agent, session: session.to_string(), path: path.to_string(), space: chat.space.clone(), deed };
        Ok(match self.gchat_want(wanted, agreed)? {
            Asked::Waits(id) => (Reply::ok(format!("{WAITS}: {id}")), CallResult::ChatAsked { name: chat.name }),
            Asked::Went(Some(message)) => (Reply::ok(format!("Sent to \"{}\" as {}. gchat_wait with that `message` tells of an answer.", chat.name, self.gchat_sent_as(path, &message))), sent(chat.name)),
            Asked::Went(None) => (Reply::ok("Done."), sent(chat.name)),
            Asked::Going(id) => (Reply::ok(format!("It is on its way still. Don't send it again: gchat_wait with this request tells what came of it: {id}")), sent(chat.name)),
        })
    }

    /// What became of a request of the session's, or what was answered to a message.
    fn radio_gchat_wait(&self, project: &ProjectView, session: Option<&str>, args: &Value) -> Result<Outcome, String> {
        let most = Duration::from_secs(args.get("seconds").and_then(Value::as_u64).unwrap_or(WAIT_DEFAULT).min(WAIT_MOST));
        if let Some(message) = text(args, "message") {
            let (message, space) = self.gchat_message_of(&project.path, message)?;
            let chat = self.gchat_chat_by(&project.path, &space, Reach::Read)?;
            // What is said there is read only while the user lets the radio read.
            if !self.gchat_reads(session) {
                return Err("The user hasn't let this project's agents read messages (Settings, gchat_read).".into());
            }
            return Ok(match self.gchat_tool_replies(&project.path, &message, &space, most)? {
                Some((count, lines)) => (Reply::ok(lines), CallResult::ChatRead { count, name: chat.name }),
                None => (Reply::ok("No one answered yet. Go on with something else, or end your turn: don't call this over and over."), CallResult::ChatRead { count: 0, name: chat.name }),
            });
        }
        let session = session.ok_or(UNTOLD)?;
        let id = text(args, "request").ok_or("Give the `request` gchat_send named, or the `message` whose answer you wait for.")?;
        let until = Instant::now() + most;
        let ended = loop {
            let ended = self.gchat_ended(session, id).ok_or("There is no such request of this session's.")?;
            if !matches!(ended, Ended::Waits | Ended::Going) || Instant::now() >= until {
                break ended;
            }
            std::thread::sleep(LOOK);
        };
        let said = match ended {
            Ended::Waits => "The user hasn't answered yet. Go on with something else, or end your turn: don't call this over and over.".to_string(),
            Ended::Going => "It is on its way still.".into(),
            Ended::Sent(Some(message)) => format!("The user said yes, and it was sent as {}.", self.gchat_sent_as(&project.path, &message)),
            Ended::Sent(None) => "The user said yes, and it is done.".into(),
            Ended::Refused(words) if words.is_empty() => "The user said no. Don't ask for the same again.".into(),
            Ended::Refused(words) => format!("The user said no, with these words: {words}"),
            Ended::Failed(problem) => return Err(failed(problem)),
            Ended::Dropped => "No one answered in time, or the chat was let go: it was not sent.".into(),
        };
        Ok((Reply::ok(said), CallResult::ChatRead { count: 0, name: String::new() }))
    }

    /// Whether what is said in a chat may be handed to `session`: `gchat_read`'s own switch, or
    /// Delta's for Google Chat, which was asked about already.
    fn gchat_reads(&self, session: Option<&str>) -> bool {
        (session.is_some() && self.assistant_session().as_deref() == session) || self.lock().settings.radio.allows("gchat_read")
    }
}
