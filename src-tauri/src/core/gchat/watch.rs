//! The chats asked for again and again, since Google's stream of events needs a server Pitwall has
//! none of. One round at a time, off the loop's thread: the list of chats every 10 seconds while
//! Pitwall is in front (30 behind), the talk on screen every 3 seconds while it moves (10 while it
//! is quiet), and of the other chats only those Google says moved. The first look at a chat tells
//! of nothing.

use super::*;
use crate::core::signals::Signal;

const LIST_FRONT: Duration = Duration::from_secs(10);
const LIST_BEHIND: Duration = Duration::from_secs(30);
const TALK_LIVE: Duration = Duration::from_secs(3);
const TALK_QUIET: Duration = Duration::from_secs(10);
/// A talk nothing moved in for this long is quiet.
const QUIET_AFTER: Duration = Duration::from_secs(2 * 60);
/// The sections, the user's own status, the members and how a chat tells of itself.
const EXTRAS: Duration = Duration::from_secs(10 * 60);
/// Those that couldn't be had are asked for again this much later.
const EXTRAS_AGAIN: Duration = Duration::from_secs(60);
/// A chat whose messages Google won't give, and names it won't.
const SHUT: Duration = Duration::from_secs(5 * 60);
/// A read mark set here holds this long against what Google still says.
const MARK_HOLDS: Duration = Duration::from_secs(10);
/// A chat opened from here waits this long for its first message to be in Google's list.
const MADE_HOLDS: Duration = Duration::from_secs(24 * 60 * 60);
/// What was read elsewhere is seen this much later at most.
const READ_AGAIN: Duration = Duration::from_secs(60);
/// The newest messages of a chat that moved.
const PEEK: u32 = 25;
/// Chats looked at in one round, this many side by side.
const PEEKS: usize = 8;
const SIDE_BY_SIDE: usize = 4;
/// A chat nothing was said in for longer is read when it is opened, not before.
const LATELY_MS: u64 = 60 * 24 * 60 * 60 * 1000;
/// Banners of one round of one chat.
const TOLD_AT_ONCE: usize = 3;
/// People named in one go, and how often.
const NAME_EVERY: Duration = Duration::from_secs(20);

impl State {
    /// Whether the list of chats is due.
    fn list_due(&self) -> bool {
        self.listed_at.is_none_or(|at| at.elapsed() >= if self.front { LIST_FRONT } else { LIST_BEHIND })
    }

    /// The talk on screen, when it is due.
    fn talk_due(&self) -> Option<String> {
        let space = self.watched.as_ref().filter(|_| self.front)?;
        let talk = self.talks.iter().find(|talk| &talk.space == space)?;
        let pace = if talk.moved_at.elapsed() < QUIET_AFTER { TALK_LIVE } else { TALK_QUIET };
        (talk.asked_at.elapsed() >= pace).then(|| space.clone())
    }

    /// The chats to look at: those that moved since they were looked at, those never looked at,
    /// and those with something unread whose read mark may have moved elsewhere; the latest first.
    fn to_peek(&self) -> Vec<String> {
        let now = now_ms();
        let due = |room: &Room| {
            if room.shut_until.is_some_and(|until| Instant::now() < until) {
                return false;
            }
            let active = room.active_at();
            let Some(peeked) = &room.peeked else {
                return now.saturating_sub(active) < LATELY_MS || (room.members.is_none() && room.kind() != ChatKind::Space);
            };
            peeked != room.raw.last_active_time.as_deref().unwrap_or_default() || (room.recent.iter().any(|msg| room.unread(msg)) && room.peeked_at.is_none_or(|at| at.elapsed() >= READ_AGAIN))
        };
        let mut rooms: Vec<(&String, u64)> = self.rooms.iter().filter(|(_, room)| due(room)).map(|(name, room)| (name, room.active_at())).collect();
        rooms.sort_by_key(|room| std::cmp::Reverse(room.1));
        rooms.into_iter().take(PEEKS).map(|(name, _)| name.clone()).collect()
    }

    fn name_due(&self) -> bool {
        self.names_from.is_none_or(|from| Instant::now() >= from) && self.people.values().any(|known| known.name.is_empty() && !known.app && !known.asked)
    }
}

/// Whether a failure is of the moment: the next round asks again. Any other stands for a while.
fn passing(problem: Problem) -> bool {
    matches!(problem, Problem::Offline | Problem::Timeout | Problem::Server | Problem::Limited | Problem::Token | Problem::Expired | Problem::Auth | Problem::SignedOut | Problem::Off | Problem::Cancelled | Problem::Busy)
}

/// What a look at a chat brought.
struct Peek {
    space: String,
    asked: Instant,
    /// Google doesn't let its messages be read.
    shut: bool,
    active: Option<String>,
    msgs: Vec<Msg>,
    read_at: Option<u64>,
    told: Option<RawTold>,
    members: Option<Vec<RawMembership>>,
}

impl Core {
    pub(super) fn gchat_due(&self) -> bool {
        let state = locked(&self.gchat.state);
        if matches!(state.stand, Stand::Expired) || state.rest_until.is_some_and(|until| Instant::now() < until) {
            return false;
        }
        // An API that isn't on, or a company's refusal, is asked about again only now and then.
        if state.stand == Stand::Refused && state.listed_at.is_some_and(|at| at.elapsed() < Duration::from_secs(5 * 60)) {
            return false;
        }
        state.list_due() || state.talk_due().is_some() || !state.to_peek().is_empty() || state.name_due()
    }

    /// One round: what is due, the talk on screen first.
    pub(super) fn gchat_round(self: &Arc<Self>) {
        let turn = self.gchat_turn();
        let talk = locked(&self.gchat.state).talk_due();
        if let Some(space) = talk {
            let _ = self.gchat_talk_again(&space, turn);
        }
        if locked(&self.gchat.state).list_due() {
            self.gchat_list(turn);
        }
        let peeks = locked(&self.gchat.state).to_peek();
        for some in peeks.chunks(SIDE_BY_SIDE) {
            if self.gchat_resting(turn) {
                return;
            }
            let looked: Vec<Peek> = std::thread::scope(|scope| {
                let looks: Vec<_> = some.iter().map(|space| scope.spawn(|| self.gchat_look(space))).collect();
                looks.into_iter().filter_map(|look| look.join().ok().flatten()).collect()
            });
            self.gchat_looked(looked, turn);
        }
        self.gchat_names(turn);
        let extras = locked(&self.gchat.state).extras_from.is_none_or(|from| Instant::now() >= from);
        if extras && !self.gchat_resting(turn) {
            self.gchat_extras(turn);
        }
    }

    /// Nothing more is asked in this round: the account moved, or Google wants a rest.
    pub(super) fn gchat_resting(&self, turn: u64) -> bool {
        turn != self.gchat_turn() || locked(&self.gchat.state).rest_until.is_some_and(|until| Instant::now() < until)
    }

    fn gchat_list(&self, turn: u64) {
        let came = self.gchat_ask(|api| api.spaces());
        locked(&self.gchat.state).listed_at = Some(Instant::now());
        let spaces = match came {
            Ok(spaces) => spaces,
            Err(problem) => {
                if !passing(problem) && turn == self.gchat_turn() {
                    self.gchat_refused(Some(problem));
                }
                return;
            }
        };
        self.gchat_refused(None);
        let mut state = locked(&self.gchat.state);
        if turn != self.gchat_turn() {
            return;
        }
        state.synced_at = Some(now_ms());
        let mut there: HashSet<String> = spaces.iter().map(|space| space.name.clone()).collect();
        there.extend(state.rooms.iter().filter(|(_, room)| room.made.is_some_and(|at| at.elapsed() < MADE_HOLDS)).map(|(name, _)| name.clone()));
        let mut changed = state.rooms.keys().any(|name| !there.contains(name.as_str()));
        state.rooms.retain(|name, _| there.contains(name.as_str()));
        state.talks.retain(|talk| there.contains(talk.space.as_str()));
        for space in spaces.into_iter().filter(|space| names::is_space(&space.name)) {
            let room = state.rooms.entry(space.name.clone()).or_default();
            room.made = None;
            if room.raw != space {
                room.raw = space;
                changed = true;
            }
        }
        drop(state);
        if changed {
            self.gchat_named_again();
            self.emit(CoreEvent::GChatChanged);
            self.gchat_recount();
        }
    }

    /// The newest of one chat, how it is read and how it tells; its members where its name is
    /// theirs.
    fn gchat_look(&self, space: &str) -> Option<Peek> {
        let (me, asked) = (self.gchat_me(), Instant::now());
        let (active, told, members, old) = {
            let state = locked(&self.gchat.state);
            let room = state.rooms.get(space)?;
            let own_name = room.kind() != ChatKind::Space && room.raw.display_name.is_empty();
            let old = room.peeked.is_none() && now_ms().saturating_sub(room.active_at()) >= LATELY_MS;
            (room.raw.last_active_time.clone(), room.told.is_some() && room.told_at.is_some_and(|at| at.elapsed() < EXTRAS), !own_name || room.members.is_some(), old)
        };
        // Those that can't be had stay unknown, never none.
        let members = if members || !self.gchat_may("chat.memberships") {
            None
        } else {
            match self.gchat_ask(|api| api.members(space)) {
                Ok(members) => Some(members),
                Err(problem) if passing(problem) => return None,
                Err(_) => None,
            }
        };
        let empty = Peek { space: space.into(), asked, shut: false, active, msgs: Vec::new(), read_at: None, told: None, members };
        // One long silent is only named.
        if old {
            return Some(empty);
        }
        let raw = match self.gchat_ask(|api| api.messages(space, None, true, PEEK, None)) {
            Ok((raw, _)) => raw,
            Err(problem) if passing(problem) => return None,
            Err(_) => return Some(Peek { shut: true, ..empty }),
        };
        let read_at = if self.gchat_may("chat.users.readstate") { self.gchat_ask(|api| api.read_state(space)).ok().map(|at| at.as_deref().and_then(millis).unwrap_or(0)) } else { None };
        let told = if told || !self.gchat_may("chat.users.spacesettings") { None } else { self.gchat_ask(|api| api.told(space)).ok() };
        let mut msgs: Vec<Msg> = raw.into_iter().map(|raw| shape::message(raw, &me)).collect();
        msgs.sort_by(|a, b| (a.at, &a.name).cmp(&(b.at, &b.name)));
        Some(Peek { msgs, read_at, told, ..empty })
    }

    fn gchat_looked(&self, looked: Vec<Peek>, turn: u64) {
        let gchat = self.gchat_settings();
        let mut fresh: Vec<(String, Msg)> = Vec::new();
        {
            let mut state = locked(&self.gchat.state);
            if turn != self.gchat_turn() {
                return;
            }
            let on_screen = state.watched.clone().filter(|_| state.front);
            for look in looked {
                state.learn(&look.msgs, look.members.as_deref());
                let Some(room) = state.rooms.get_mut(&look.space) else { continue };
                room.members = look.members.map(|members| (Instant::now(), members)).or(room.members.take());
                if look.shut {
                    room.shut_until = Some(Instant::now() + SHUT);
                    continue;
                }
                room.peeked = Some(look.active.unwrap_or_default());
                room.peeked_at = Some(Instant::now());
                if let Some(told) = look.told {
                    (room.told, room.told_at) = (Some(told), Some(Instant::now()));
                }
                room.recent = look.msgs;
                // The user's own word of having read it here isn't undone by an answer older than it.
                if room.marked.is_none_or(|at| at + MARK_HOLDS < look.asked) {
                    room.read_at = look.read_at.or(room.read_at);
                }
                let newest = room.recent.last().map_or(0, |last| last.at);
                let Some(heard) = room.heard.replace(room.heard.unwrap_or(0).max(newest)) else { continue };
                if on_screen.as_deref() == Some(look.space.as_str()) {
                    continue;
                }
                let new: Vec<Msg> = room.recent.iter().filter(|msg| msg.at > heard && tells(room, msg, gchat.notify)).cloned().collect();
                fresh.extend(new.into_iter().rev().take(TOLD_AT_ONCE).rev().map(|msg| (look.space.clone(), msg)));
            }
        }
        self.emit(CoreEvent::GChatChanged);
        self.gchat_recount();
        for (space, msg) in fresh {
            self.gchat_tell(&space, &msg, gchat.notify_text);
        }
    }

    /// A new message's banner: who wrote, where, and its words while Settings says so. It is told
    /// under the project its chat is bound to, whose mute counts.
    fn gchat_tell(&self, space: &str, msg: &Msg, with_text: bool) {
        let (who, title, text) = {
            let state = locked(&self.gchat.state);
            let name_of = |user: &str| msg.named.get(user).filter(|name| !name.is_empty()).cloned().or_else(|| state.name_of(user));
            let who = state.name_of(&msg.user).unwrap_or_else(|| t!("core.gchat.someone"));
            let title = state.rooms.get(space).map(|room| state.title_of(room)).unwrap_or_default();
            let words = shape::line(&msg.text, &name_of, 240);
            (who, title, words)
        };
        let project = self.gchat_projects_of(space).into_iter().next();
        let name = project.as_deref().map(|path| self.project_name(path)).unwrap_or_else(|| "Google Chat".into());
        let body = match (with_text, text.is_empty(), msg.files.len()) {
            (true, false, _) => text,
            (true, true, files) if files > 0 => t!("core.gchat.sentFile"),
            _ => t!("core.gchat.newMessage"),
        };
        let banner = if title.is_empty() || title == who { who.clone() } else { format!("{who} · {title}") };
        let signal = Signal { kind: SignalKind::ChatMessage, path: project.unwrap_or_default(), name, detail: Some(who), agent: Agent::default() };
        self.signal_gchat(signal, space, banner, body);
    }

    /// The names of those Google named by their id alone.
    fn gchat_names(&self, turn: u64) {
        let asked: Vec<String> = {
            let mut state = locked(&self.gchat.state);
            if !state.name_due() || turn != self.gchat_turn() {
                return;
            }
            state.names_from = Some(Instant::now() + NAME_EVERY);
            state.people.iter().filter(|(_, known)| known.name.is_empty() && !known.app && !known.asked).map(|(user, _)| user.clone()).take(200).collect()
        };
        let came = self.gchat_ask(|api| api.people_named(&asked));
        let mut state = locked(&self.gchat.state);
        let came = match came {
            Ok(came) if turn == self.gchat_turn() => came,
            Err(problem) if !passing(problem) => {
                state.names_from = Some(Instant::now() + SHUT);
                return;
            }
            _ => return,
        };
        for user in &asked {
            if let Some(known) = state.people.get_mut(user) {
                known.asked = true;
            }
        }
        let any = !came.is_empty();
        for someone in came {
            state.meet(&someone);
        }
        drop(state);
        if any {
            self.emit(CoreEvent::GChatChanged);
            self.emit(CoreEvent::GChatTalk(String::new()));
        }
    }

    /// The sections and the user's own status; how each chat tells of itself is asked again as it
    /// is looked at.
    fn gchat_extras(&self, turn: u64) {
        let sections = self.gchat_may("chat.users.sections").then(|| self.gchat_ask(|api| Ok((api.sections()?, api.section_items()?))));
        let availability = self.gchat_may("chat.users.availability").then(|| self.gchat_ask(|api| api.availability()));
        let failed = matches!(sections, Some(Err(_))) || matches!(availability, Some(Err(_)));
        let (sections, availability) = (sections.and_then(Result::ok), availability.and_then(Result::ok));
        let mut state = locked(&self.gchat.state);
        if turn != self.gchat_turn() {
            return;
        }
        state.extras_from = Some(Instant::now() + if failed { EXTRAS_AGAIN } else { EXTRAS });
        if let Some((sections, items)) = sections {
            state.sections = sections;
            state.items = items.into_iter().map(|item| (item.space, item.name)).collect();
        }
        state.availability = availability.or(state.availability.take());
        drop(state);
        self.emit(CoreEvent::GChatChanged);
    }
}

/// Whether a new message in `room` is told of: as Settings says, never against what the user set
/// for the chat in Google Chat itself.
fn tells(room: &Room, msg: &Msg, notify: GChatNotify) -> bool {
    if notify == GChatNotify::Off || room.muted() || msg.mine || msg.deleted || room.read_at.is_some_and(|read| msg.at <= read) {
        return false;
    }
    let direct = matches!(room.kind(), ChatKind::Direct | ChatKind::Group);
    let setting = room.told.as_ref().map(|told| told.notification_setting.as_str()).unwrap_or_default();
    match (setting, notify) {
        ("OFF", _) => false,
        (_, GChatNotify::Mentions) => direct || msg.names_me,
        ("FOR_YOU", _) => direct || msg.names_me,
        ("MAIN_CONVERSATIONS", _) => direct || msg.names_me || !msg.reply,
        _ => true,
    }
}

impl State {
    /// Those a chat's messages and members name, kept by Google's id.
    pub(super) fn learn(&mut self, msgs: &[Msg], members: Option<&[RawMembership]>) {
        for msg in msgs.iter().filter(|msg| !msg.user.is_empty()) {
            let known = self.people.entry(msg.user.clone()).or_default();
            known.app |= msg.app;
            for (user, name) in &msg.named {
                let known = self.people.entry(user.clone()).or_default();
                if known.name.is_empty() {
                    known.name.clone_from(name);
                }
            }
        }
        for member in members.into_iter().flatten().filter_map(|member| member.member.as_ref()) {
            self.met(member);
        }
    }

    /// A user as Chat names them.
    pub(super) fn met(&mut self, user: &crate::gchat::api::RawUser) {
        if user.name.is_empty() {
            return;
        }
        let known = self.people.entry(user.name.clone()).or_default();
        known.app |= user.kind == "BOT";
        for (own, given) in [(&mut known.name, &user.display_name), (&mut known.email, &user.email), (&mut known.photo, &user.avatar_url)] {
            if !given.is_empty() {
                own.clone_from(given);
            }
        }
    }

    pub(super) fn meet(&mut self, someone: &Someone) {
        if someone.user.is_empty() {
            return;
        }
        let known = self.people.entry(someone.user.clone()).or_default();
        for (own, given) in [(&mut known.name, &someone.name), (&mut known.email, &someone.email), (&mut known.photo, &someone.photo)] {
            if own.is_empty() {
                own.clone_from(given);
            }
        }
    }

    pub(super) fn name_of(&self, user: &str) -> Option<String> {
        self.people.get(user).map(|known| known.name.clone()).filter(|name| !name.is_empty())
    }

    /// Those in a chat besides the user.
    pub(super) fn others(&self, room: &Room) -> Vec<String> {
        let all = room.members.iter().flat_map(|(_, members)| members).filter_map(|member| member.member.as_ref());
        all.map(|member| member.name.clone()).filter(|user| Some(user) != self.me.as_ref()).collect()
    }

    /// A chat's name: its own, else those of the people in it.
    pub(super) fn title_of(&self, room: &Room) -> String {
        if !room.raw.display_name.is_empty() {
            return room.raw.display_name.clone();
        }
        let names: Vec<String> = self.others(room).iter().filter_map(|user| self.name_of(user)).collect();
        if names.is_empty() { room.recent.iter().rev().find(|msg| !msg.mine).and_then(|msg| self.name_of(&msg.user)).unwrap_or_default() } else { names.join(", ") }
    }
}
