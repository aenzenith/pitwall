//! What the page reads: the list of chats, a talk with what lies above it, a thread, a search, the
//! feeds of the user's mentions and of what is unread, and what was read. The last talks opened are
//! held in memory, a thousand messages each at most.

use super::*;
use crate::gchat::api::RawMessage;

/// Talks held, and the messages of one.
const TALKS: usize = 6;
const MOST: usize = 1000;
const PAGE: u32 = 50;
const THREAD_PAGE: u32 = 100;
const FOUND: u32 = 30;
/// A user's own reactions asked for in one go.
const MINE_AT_ONCE: usize = 10;

/// A talk as it is held.
pub(super) struct Held {
    pub space: String,
    /// The oldest last. From `floor` on nothing is missing between two of them; older ones are of
    /// the threads read apart.
    pub msgs: Vec<Msg>,
    floor: u64,
    /// Nothing lies above it.
    end: bool,
    pub asked_at: Instant,
    pub moved_at: Instant,
    /// The user's own reactions of a message, as asked when its reactions stood so.
    mine: HashMap<String, (String, HashSet<String>)>,
    /// Messages kept: `MOST`, more while the user reads back in it.
    most: usize,
}

impl Held {
    fn new(space: &str) -> Self {
        Self { space: space.into(), msgs: Vec::new(), floor: u64::MAX, end: false, asked_at: Instant::now(), moved_at: Instant::now(), mine: HashMap::new(), most: MOST }
    }

    /// The newest page put in: what it covers is as it says, one gone from it is gone. True when
    /// anything moved.
    fn newest(&mut self, mut page: Vec<Msg>, whole: bool) -> bool {
        page.sort_by(|a, b| (a.at, &a.name).cmp(&(b.at, &b.name)));
        let from = if whole { 0 } else { page.first().map_or(u64::MAX, |first| first.at) };
        // A gap between what is held and the page: what lies above starts anew.
        let gap = !whole && self.floor != u64::MAX && self.msgs.last().is_some_and(|last| last.at < from);
        let before: Vec<Msg> = if gap { std::mem::take(&mut self.msgs) } else { self.msgs.clone() };
        for msg in &mut page {
            self.own(msg);
        }
        if gap || self.floor == u64::MAX {
            self.floor = from;
            self.end = whole;
        }
        let mut msgs: Vec<Msg> = if gap { Vec::new() } else { before.iter().filter(|msg| msg.at < from).cloned().collect() };
        msgs.extend(page);
        self.msgs = msgs;
        self.cut();
        let moved = self.msgs != before;
        if moved {
            self.moved_at = Instant::now();
        }
        moved
    }

    /// The oldest beyond what is kept go.
    fn cut(&mut self) {
        if self.msgs.len() > self.most {
            let cut = self.msgs.len() - self.most;
            self.msgs.drain(..cut);
            self.floor = self.floor.max(self.msgs[0].at);
            self.end = false;
        }
    }

    /// The talk left the screen.
    pub(super) fn left(&mut self) {
        self.most = MOST;
        self.cut();
    }

    /// Messages put among those held, each in its place, a newer reading over the older one.
    fn add(&mut self, page: Vec<Msg>) {
        for mut msg in page {
            self.own(&mut msg);
            match self.msgs.iter().position(|held| held.name == msg.name) {
                Some(at) => self.msgs[at] = msg,
                None => {
                    let at = self.msgs.partition_point(|held| (held.at, &held.name) < (msg.at, &msg.name));
                    self.msgs.insert(at, msg);
                }
            }
        }
    }

    /// The user's own reactions on `msg`, as far as they were asked for.
    fn own(&self, msg: &mut Msg) {
        if let Some((_, mine)) = self.mine.get(&msg.name) {
            for reaction in &mut msg.reactions {
                reaction.mine = mine.contains(&reaction.emoji);
            }
        }
    }
}

/// How the reactions of a message stand, without whose they are.
fn signature(msg: &Msg) -> String {
    msg.reactions.iter().map(|reaction| format!("{}{};", reaction.emoji, reaction.count)).collect()
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Talk {
    pub space: String,
    pub msgs: Vec<Msg>,
    /// Nothing lies above the first of them.
    pub end: bool,
    /// What was read up to, as it stood when the talk was opened here.
    pub read_at: u64,
    pub people: BTreeMap<String, Person>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FoundOne {
    pub space: String,
    pub title: String,
    pub msg: Msg,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FoundList {
    pub found: Vec<FoundOne>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
    pub people: BTreeMap<String, Person>,
}

/// A chat in the list.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    space: String,
    title: String,
    kind: ChatKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    emoji: Option<String>,
    /// The one person of a direct message.
    #[serde(skip_serializing_if = "Option::is_none")]
    user: Option<String>,
    /// People in it, once known.
    #[serde(skip_serializing_if = "Option::is_none")]
    people: Option<u32>,
    outside: bool,
    threaded: bool,
    /// Google keeps nothing that is said there.
    off_record: bool,
    unread: usize,
    names_me: bool,
    muted: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    setting: Option<String>,
    at: u64,
    /// The last message, as one line.
    #[serde(skip_serializing_if = "Option::is_none")]
    last: Option<Last>,
    #[serde(skip_serializing_if = "Option::is_none")]
    section: Option<String>,
    /// The projects it is bound to by a bond of their own.
    projects: Vec<String>,
    /// It is bound to every project.
    everywhere: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Last {
    user: String,
    mine: bool,
    text: String,
    files: usize,
}

/// A search filter's text value.
fn said(text: &str) -> String {
    format!("\"{}\"", text.replace(['\\', '"'], " ").split_whitespace().collect::<Vec<_>>().join(" "))
}

impl State {
    pub(super) fn person(&self, user: &str) -> Person {
        let known = self.people.get(user).cloned().unwrap_or_default();
        Person { user: user.into(), name: known.name, email: known.email, photo: !known.photo.is_empty(), app: known.app }
    }

    /// Everyone the messages name or are from.
    fn people_of<'a>(&self, msgs: impl Iterator<Item = &'a Msg>) -> BTreeMap<String, Person> {
        let mut people = BTreeMap::new();
        for msg in msgs {
            let quoted = msg.quote.iter().map(|quote| &quote.user);
            for user in std::iter::once(&msg.user).chain(quoted).chain(msg.named.keys()).filter(|user| !user.is_empty()) {
                if !people.contains_key(user) {
                    people.insert(user.clone(), self.person(user));
                }
            }
        }
        people
    }

    pub(super) fn talk(&mut self, space: &str) -> Option<&mut Held> {
        self.talks.iter_mut().find(|talk| talk.space == space)
    }

    /// The talk held for `space`, a new one when there is none, as the one opened last.
    fn talk_opened(&mut self, space: &str) -> &mut Held {
        let talk = match self.talks.iter().position(|talk| talk.space == space) {
            Some(at) => self.talks.remove(at).unwrap_or_else(|| Held::new(space)),
            None => Held::new(space),
        };
        self.talks.push_back(talk);
        while self.talks.len() > TALKS {
            self.talks.pop_front();
        }
        self.talks.back_mut().expect("one was just put in")
    }

    fn talk_view(&self, space: &str) -> Option<Talk> {
        let talk = self.talks.iter().find(|talk| talk.space == space)?;
        let msgs: Vec<Msg> = talk.msgs.iter().filter(|msg| msg.at >= talk.floor).cloned().collect();
        Some(Talk { space: space.into(), people: self.people_of(msgs.iter()), msgs, end: talk.end, read_at: self.rooms.get(space).and_then(|room| room.read_at).unwrap_or(0) })
    }

    fn thread_view(&self, space: &str, thread: &str) -> Talk {
        let msgs: Vec<Msg> = self.talks.iter().filter(|talk| talk.space == space).flat_map(|talk| &talk.msgs).filter(|msg| msg.thread == thread).cloned().collect();
        Talk { space: space.into(), people: self.people_of(msgs.iter()), msgs, end: true, read_at: self.rooms.get(space).and_then(|room| room.read_at).unwrap_or(0) }
    }
}

impl Core {
    /// Google's messages as they are held, their people learnt.
    pub(super) fn gchat_shaped(&self, raw: Vec<RawMessage>) -> Vec<Msg> {
        let me = self.gchat_me();
        for sender in raw.iter().filter_map(|raw| raw.sender.as_ref()) {
            locked(&self.gchat.state).met(sender);
        }
        let msgs: Vec<Msg> = raw.into_iter().map(|raw| shape::message(raw, &me)).collect();
        locked(&self.gchat.state).learn(&msgs, None);
        msgs
    }

    /// The left column: every chat, the sections, the user's own status. From memory alone.
    pub fn gchat_side(&self) -> Value {
        let bound = self.gchat_bound_all();
        let state = locked(&self.gchat.state);
        let mut rows: Vec<Row> = state
            .rooms
            .iter()
            .map(|(space, room)| {
                let last = room.recent.iter().rev().find(|msg| !msg.deleted && !msg.private);
                let name_of = |user: &str| state.name_of(user);
                let count = room.raw.membership_count.as_ref().map(|count| count.joined_direct_human_user_count).filter(|count| *count > 0);
                Row {
                    space: space.clone(),
                    title: state.title_of(room),
                    kind: room.kind(),
                    emoji: room.raw.space_details.as_ref().and_then(|details| details.avatar.as_ref()).and_then(|avatar| avatar.emoji.as_ref()).map(|emoji| emoji.unicode.clone()).filter(|emoji| !emoji.is_empty()),
                    user: matches!(room.kind(), ChatKind::Direct | ChatKind::App).then(|| state.others(room).into_iter().next().or_else(|| room.recent.iter().find(|msg| !msg.mine).map(|msg| msg.user.clone()))).flatten(),
                    people: count.or_else(|| room.members.as_ref().map(|(_, members)| members.len() as u32)),
                    outside: room.raw.external_user_allowed,
                    threaded: room.threaded(),
                    off_record: room.raw.space_history_state == "HISTORY_OFF",
                    unread: room.recent.iter().filter(|msg| room.unread(msg)).count(),
                    names_me: room.recent.iter().any(|msg| room.unread(msg) && msg.names_me),
                    muted: room.muted(),
                    setting: room.told.as_ref().map(|told| told.notification_setting.clone()).filter(|setting| !setting.is_empty()),
                    at: room.active_at(),
                    last: last.map(|msg| Last { user: msg.user.clone(), mine: msg.mine, text: shape::line(&msg.text, &name_of, 160), files: msg.files.len() }),
                    section: state.items.get(space).and_then(|item| item.rsplit_once("/items/")).map(|(section, _)| section.to_string()),
                    projects: bound.iter().filter(|chat| &chat.space == space && chat.path != bonds::EVERYWHERE).map(|chat| chat.path.clone()).collect(),
                    everywhere: bound.iter().any(|chat| &chat.space == space && chat.path == bonds::EVERYWHERE),
                }
            })
            .collect();
        rows.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.title.cmp(&b.title)));
        let mut sections: Vec<&RawSection> = state.sections.iter().collect();
        sections.sort_by_key(|section| section.sort_order);
        let people: BTreeMap<String, Person> = rows.iter().flat_map(|row| row.user.iter().chain(row.last.iter().map(|last| &last.user))).filter(|user| !user.is_empty()).map(|user| (user.clone(), state.person(user))).collect();
        json!({
            "stand": state.stand,
            "problem": state.problem,
            "me": state.me.as_deref().map(|me| state.person(me)),
            "rows": rows,
            // Whether the first list came: an empty one before that says nothing.
            "listed": state.synced_at.is_some(),
            "sections": sections.iter().map(|section| json!({ "name": section.name, "title": section.display_name, "kind": section.kind })).collect::<Vec<_>>(),
            "status": state.availability.as_ref().map(spaces::status_view),
            "people": people,
        })
    }

    /// The talk of `space`: what is held of it at once, its newest messages asked for when none
    /// is.
    pub fn gchat_open(self: &Arc<Self>, space: &str) -> Result<Talk, Problem> {
        if !names::is_space(space) {
            return Err(Problem::Refused);
        }
        let held = {
            let mut state = locked(&self.gchat.state);
            let talk = state.talk_opened(space);
            // Asked for again by the next round.
            talk.moved_at = Instant::now();
            talk.floor != u64::MAX
        };
        if !held {
            self.gchat_talk_again(space, self.gchat_turn())?;
        }
        locked(&self.gchat.state).talk_view(space).ok_or(Problem::NotFound)
    }

    /// The talk as it is held now (`gchat-talk` said it moved).
    pub fn gchat_talk(&self, space: &str) -> Result<Talk, Problem> {
        locked(&self.gchat.state).talk_view(space).ok_or(Problem::NotFound)
    }

    /// The newest page of a talk, put in; the window is told when anything moved.
    pub(super) fn gchat_talk_again(self: &Arc<Self>, space: &str, turn: u64) -> Result<(), Problem> {
        if let Some(talk) = locked(&self.gchat.state).talk(space) {
            talk.asked_at = Instant::now();
        }
        let (raw, next) = self.gchat_ask(|api| api.messages(space, None, true, PAGE, None))?;
        let page = self.gchat_shaped(raw);
        let (moved, ask_mine) = {
            let mut state = locked(&self.gchat.state);
            if turn != self.gchat_turn() {
                return Err(Problem::Cancelled);
            }
            let newest = page.last().map(|_| page.iter().map(|msg| msg.at).max().unwrap_or(0));
            if let Some(room) = state.rooms.get_mut(space) {
                let mut recent = page.clone();
                recent.sort_by(|a, b| (a.at, &a.name).cmp(&(b.at, &b.name)));
                room.recent = recent.split_off(recent.len().saturating_sub(25));
                room.heard = room.heard.map(|heard| heard.max(newest.unwrap_or(0))).or(newest);
                room.peeked = Some(room.raw.last_active_time.clone().unwrap_or_default());
                room.peeked_at.get_or_insert_with(Instant::now);
            }
            let talk = state.talk_opened(space);
            let moved = talk.newest(page, next.is_none());
            let ask: Vec<(String, String)> = talk
                .msgs
                .iter()
                .rev()
                .filter(|msg| !msg.reactions.is_empty())
                .map(|msg| (msg.name.clone(), signature(msg)))
                .filter(|(name, now)| talk.mine.get(name).is_none_or(|(then, _)| then != now))
                .take(MINE_AT_ONCE)
                .collect();
            (moved, ask)
        };
        if moved {
            self.emit(CoreEvent::GChatTalk(space.into()));
        }
        // Whose the reactions are is asked after the talk shows, off its way.
        if !ask_mine.is_empty() {
            let (core, space) = (Arc::clone(self), space.to_string());
            std::thread::spawn(move || core.gchat_mine(&space, ask_mine, turn));
        }
        Ok(())
    }

    /// Which of the reactions are the user's own: Google's count doesn't say.
    fn gchat_mine(&self, space: &str, asked: Vec<(String, String)>, turn: u64) {
        let me = self.gchat_me();
        let mut any = false;
        for (name, signature) in asked {
            let Ok(own) = self.gchat_ask(|api| api.reactions(&name, Some(&me))) else { break };
            let mut state = locked(&self.gchat.state);
            if turn != self.gchat_turn() {
                return;
            }
            let Some(talk) = state.talk(space) else { return };
            let own: HashSet<String> = own.into_iter().map(|one| one.emoji.custom_emoji.map(|custom| custom.name).filter(|_| one.emoji.unicode.is_empty()).unwrap_or(one.emoji.unicode)).collect();
            any |= !own.is_empty();
            talk.mine.insert(name.clone(), (signature, own));
            if let Some(at) = talk.msgs.iter().position(|msg| msg.name == name) {
                let mut msg = talk.msgs[at].clone();
                talk.own(&mut msg);
                talk.msgs[at] = msg;
            }
        }
        if any {
            self.emit(CoreEvent::GChatTalk(space.into()));
        }
    }

    /// The fifty messages above the first one held.
    pub fn gchat_older(&self, space: &str) -> Result<Talk, Problem> {
        let floor = {
            let mut state = locked(&self.gchat.state);
            let talk = state.talk(space).ok_or(Problem::NotFound)?;
            if talk.end || talk.floor == u64::MAX {
                None
            } else {
                talk.msgs.iter().find(|msg| msg.at >= talk.floor).map(|msg| (msg.created.clone(), talk.floor))
            }
        };
        if let Some((before, floor)) = floor {
            let turn = self.gchat_turn();
            let (raw, next) = self.gchat_ask(|api| api.messages(space, Some(&format!("create_time < \"{before}\"")), true, PAGE, None))?;
            let page = self.gchat_shaped(raw);
            let mut state = locked(&self.gchat.state);
            if turn != self.gchat_turn() {
                return Err(Problem::Cancelled);
            }
            let talk = state.talk(space).ok_or(Problem::NotFound)?;
            if talk.floor == floor {
                talk.floor = page.iter().map(|msg| msg.at).min().unwrap_or(floor);
                talk.end = next.is_none();
                talk.add(page);
                // The next newest page takes none of them away again.
                talk.most = talk.most.max(talk.msgs.len() + PAGE as usize);
            }
        }
        self.gchat_talk(space)
    }

    /// A thread whole (its last 300 messages): its answers put among the talk's.
    pub fn gchat_thread(&self, thread: &str) -> Result<Talk, Problem> {
        let space = names::space_of(thread).filter(|_| names::is_thread(thread)).ok_or(Problem::Refused)?.to_string();
        let turn = self.gchat_turn();
        let filter = format!("thread.name = {thread}");
        let mut token = None;
        for _ in 0..3 {
            let (raw, next) = self.gchat_ask(|api| api.messages(&space, Some(&filter), true, THREAD_PAGE, token.as_deref()))?;
            let page = self.gchat_shaped(raw);
            let mut state = locked(&self.gchat.state);
            if turn != self.gchat_turn() {
                return Err(Problem::Cancelled);
            }
            if state.talk(&space).is_none() {
                state.talk_opened(&space);
            }
            if let Some(talk) = state.talk(&space) {
                talk.add(page);
            }
            token = next;
            if token.is_none() {
                break;
            }
        }
        Ok(locked(&self.gchat.state).thread_view(&space, thread))
    }

    /// A message read again from Google, put where it is held.
    pub(super) fn gchat_one(&self, name: &str) -> Result<Msg, Problem> {
        let raw = self.gchat_ask(|api| api.message(name))?;
        let msg = self.gchat_shaped(vec![raw]).remove(0);
        self.gchat_put(&msg);
        Ok(msg)
    }

    /// A message as Google last gave it, put among those held.
    pub(super) fn gchat_put(&self, msg: &Msg) {
        let Some(space) = names::space_of(&msg.name).map(String::from) else { return };
        {
            let mut state = locked(&self.gchat.state);
            if let Some(room) = state.rooms.get_mut(&space) {
                if let Some(held) = room.recent.iter_mut().find(|held| held.name == msg.name) {
                    *held = msg.clone();
                } else if room.recent.last().is_none_or(|last| last.at <= msg.at) {
                    room.recent.push(msg.clone());
                }
            }
            if let Some(talk) = state.talk(&space) {
                talk.add(vec![msg.clone()]);
                talk.moved_at = Instant::now();
            }
        }
        self.emit(CoreEvent::GChatTalk(space));
        self.emit(CoreEvent::GChatChanged);
    }

    /// What is held of a message, else asked for.
    pub(super) fn gchat_message(&self, name: &str) -> Result<Msg, Problem> {
        if !names::is_message(name) {
            return Err(Problem::Refused);
        }
        let held = {
            let state = locked(&self.gchat.state);
            let held = state.talks.iter().flat_map(|talk| &talk.msgs).chain(state.rooms.values().flat_map(|room| &room.recent)).find(|msg| msg.name == name).cloned();
            held
        };
        match held {
            Some(msg) => Ok(msg),
            None => self.gchat_one(name),
        }
    }

    /// The talk was read up to its last message (`at` none), or is unread from that message on.
    pub fn gchat_read(self: &Arc<Self>, space: &str, from: Option<&str>) -> Result<(), Problem> {
        // Google counts finer than the milliseconds held: one more is after the last message, and
        // one less before the one it is unread from.
        let at = match from {
            Some(name) => self.gchat_message(name)?.at.saturating_sub(1),
            None => {
                let state = locked(&self.gchat.state);
                let room = state.rooms.get(space).ok_or(Problem::NotFound)?;
                let newest = room.recent.last().map_or(0, |last| last.at).max(room.raw.last_active_time.as_deref().and_then(millis).unwrap_or(0));
                if newest == 0 || room.read_at.is_some_and(|read| read >= newest) {
                    return Ok(());
                }
                newest + 1
            }
        };
        let marked = || {
            if let Some(room) = locked(&self.gchat.state).rooms.get_mut(space) {
                (room.read_at, room.marked) = (Some(at), Some(Instant::now()));
            }
        };
        marked();
        self.emit(CoreEvent::GChatChanged);
        self.gchat_recount();
        self.gchat_need("chat.users.readstate")?;
        self.gchat_ask(|api| api.mark_read(space, &rfc3339(at)))?;
        // What was asked for before Google had it says the old mark still.
        marked();
        Ok(())
    }

    /// Every chat with something unread is read, the muted ones left as they are: one after another,
    /// and no further once Google wants a rest. What is left stays unread.
    pub fn gchat_read_all(self: &Arc<Self>) -> Result<(), Problem> {
        let turn = self.gchat_turn();
        let mut spaces: Vec<(String, u64)> = {
            let state = locked(&self.gchat.state);
            state.rooms.iter().filter(|(_, room)| !room.muted() && room.recent.iter().any(|msg| room.unread(msg))).map(|(space, room)| (space.clone(), room.active_at())).collect()
        };
        spaces.sort_by_key(|(_, at)| std::cmp::Reverse(*at));
        for (space, _) in spaces {
            if turn != self.gchat_turn() {
                return Ok(());
            }
            if self.gchat_resting(turn) {
                return Err(if locked(&self.gchat.state).stand == Stand::Offline { Problem::Offline } else { Problem::Limited });
            }
            let before = locked(&self.gchat.state).rooms.get(&space).and_then(|room| room.read_at);
            if let Err(problem) = self.gchat_read(&space, None) {
                // Google has it unread still: so has the list.
                if let Some(room) = locked(&self.gchat.state).rooms.get_mut(&space) {
                    (room.read_at, room.marked) = (before, None);
                }
                self.emit(CoreEvent::GChatChanged);
                self.gchat_recount();
                return Err(problem);
            }
        }
        Ok(())
    }

    /// A thread was read: Google keeps that apart from its space's.
    pub fn gchat_read_thread(&self, thread: &str) -> Result<(), Problem> {
        self.gchat_need("chat.users.readstate")?;
        self.gchat_ask(|api| api.mark_thread_read(thread, &rfc3339(now_ms())))
    }

    /// Messages with `query` in them: of one chat, or of all; `from` a person, `has` `file` or
    /// `link`, and the days between. Google searches; nothing is kept.
    #[allow(clippy::too_many_arguments)]
    pub fn gchat_search(&self, query: &str, space: Option<&str>, from: Option<&str>, has: Option<&str>, since: Option<u64>, until: Option<u64>, token: Option<&str>) -> Result<FoundList, Problem> {
        let mut parts = Vec::new();
        if !query.trim().is_empty() {
            parts.push(said(query));
        }
        if let Some(space) = space {
            parts.push(format!("space.name = \"{}\"", Some(space).filter(|space| names::is_space(space)).ok_or(Problem::Refused)?));
        }
        if let Some(user) = from {
            parts.push(format!("sender.name = \"{}\"", Some(user).filter(|user| names::is_user(user)).ok_or(Problem::Refused)?));
        }
        match has {
            Some("file") => parts.push("attachment:*".into()),
            Some("link") => parts.push("has_link()".into()),
            _ => {}
        }
        if let Some(at) = since {
            parts.push(format!("create_time >= \"{}\"", rfc3339(at)));
        }
        if let Some(at) = until {
            parts.push(format!("create_time < \"{}\"", rfc3339(at)));
        }
        if parts.is_empty() {
            return Err(Problem::Refused);
        }
        self.gchat_find(&parts.join(" AND "), token)
    }

    /// The home page's lists: `mentions` (messages that name the user), `unread`.
    pub fn gchat_feed(&self, which: &str, token: Option<&str>) -> Result<FoundList, Problem> {
        match which {
            "mentions" => self.gchat_find("annotations.user_mentions.user.name:\"users/me\"", token),
            "unread" => self.gchat_find("is_unread()", token),
            _ => Err(Problem::Refused),
        }
    }

    pub(super) fn gchat_find(&self, filter: &str, token: Option<&str>) -> Result<FoundList, Problem> {
        let (results, next) = self.gchat_ask(|api| api.search(filter, FOUND, token))?;
        let msgs = self.gchat_shaped(results.into_iter().filter_map(|result| result.message).collect());
        let state = locked(&self.gchat.state);
        let people = state.people_of(msgs.iter());
        let found = msgs
            .into_iter()
            .filter(|msg| !msg.deleted)
            .filter_map(|msg| {
                let space = names::space_of(&msg.name)?.to_string();
                let title = state.rooms.get(&space).map(|room| state.title_of(room)).unwrap_or_default();
                Some(FoundOne { space, title, msg })
            })
            .collect();
        Ok(FoundList { found, next, people })
    }

    /* ---------- a message's own ---------- */

    /// The words of the user's own message changed.
    pub fn gchat_edit(&self, name: &str, text: &str) -> Result<(), Problem> {
        let text = text.trim();
        if text.is_empty() {
            return Err(Problem::Refused);
        }
        if text.len() > engine::text::MESSAGE_BYTES {
            return Err(Problem::TooLong);
        }
        let raw = self.gchat_ask(|api| api.edit_message(name, text))?;
        let msg = self.gchat_shaped(vec![raw]).remove(0);
        // An edit's answer may leave out what it didn't change.
        let msg = if msg.at == 0 || msg.user.is_empty() { self.gchat_one(name)? } else { msg };
        self.gchat_put(&msg);
        Ok(())
    }

    pub fn gchat_delete(&self, name: &str) -> Result<(), Problem> {
        self.gchat_ask(|api| api.delete_message(name))?;
        let Some(space) = names::space_of(name).map(String::from) else { return Ok(()) };
        {
            let mut state = locked(&self.gchat.state);
            if let Some(room) = state.rooms.get_mut(&space) {
                room.recent.retain(|msg| msg.name != name);
            }
            if let Some(talk) = state.talk(&space) {
                talk.msgs.retain(|msg| msg.name != name);
            }
        }
        self.emit(CoreEvent::GChatTalk(space));
        self.emit(CoreEvent::GChatChanged);
        Ok(())
    }

    /// The user's reaction on a message put there, or taken off when it was (never, `keep`).
    pub fn gchat_react(&self, name: &str, emoji: &str, keep: bool) -> Result<(), Problem> {
        let custom = emoji.starts_with("customEmojis/");
        if emoji.is_empty() || emoji.len() > 200 || (custom && !names::is(emoji, "customEmojis/*")) {
            return Err(Problem::Refused);
        }
        let me = self.gchat_me();
        let own = self.gchat_ask(|api| api.reactions(name, Some(&me)))?;
        let mine = own.iter().find(|one| if custom { one.emoji.custom_emoji.as_ref().is_some_and(|given| given.name == emoji) } else { one.emoji.unicode == emoji });
        match mine {
            Some(_) if keep => return Ok(()),
            Some(mine) => self.gchat_ask(|api| api.unreact(&mine.name))?,
            None => self.gchat_ask(|api| api.react(name, &if custom { json!({ "customEmoji": { "name": emoji } }) } else { json!({ "unicode": emoji }) }))?,
        }
        let raw = self.gchat_ask(|api| api.message(name))?;
        let msg = self.gchat_shaped(vec![raw]).remove(0);
        let mut set: HashSet<String> = own.into_iter().map(|one| one.emoji.custom_emoji.map(|custom| custom.name).filter(|_| one.emoji.unicode.is_empty()).unwrap_or(one.emoji.unicode)).collect();
        if !set.remove(emoji) {
            set.insert(emoji.to_string());
        }
        if let Some(space) = names::space_of(name) {
            if let Some(talk) = locked(&self.gchat.state).talk(space) {
                talk.mine.insert(name.into(), (signature(&msg), set));
            }
        }
        self.gchat_put(&msg);
        Ok(())
    }

    /// Who put what on a message.
    pub fn gchat_reactors(&self, name: &str) -> Result<Vec<(String, Person)>, Problem> {
        let reactions = self.gchat_ask(|api| api.reactions(name, None))?;
        let mut state = locked(&self.gchat.state);
        let mut found = Vec::new();
        for reaction in reactions {
            let Some(user) = reaction.user else { continue };
            state.met(&user);
            let emoji = reaction.emoji.custom_emoji.map(|custom| custom.name).filter(|_| reaction.emoji.unicode.is_empty()).unwrap_or(reaction.emoji.unicode);
            found.push((emoji, state.person(&user.name)));
        }
        Ok(found)
    }
}
