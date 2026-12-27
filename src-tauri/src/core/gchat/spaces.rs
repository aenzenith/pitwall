//! A chat's own page and what is done to it: its members, how it tells of itself, its pins, its
//! name; the sections, the user's own status, company emojis, people, a meeting link and Google's
//! file picker. Everything here is a click of the user's; no agent reaches any of it.

use base64::Engine;

use super::*;

/// Pins shown of a chat.
const PINS: usize = 30;
/// A picker in the browser waits this long at most.
const PICK_MOST: Duration = Duration::from_secs(10 * 60);
/// A company emoji's picture.
const EMOJI_MOST: usize = 256 * 1024;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemberView {
    /// `spaces/…/members/…`.
    pub member: String,
    pub person: Person,
    /// `owner`, `manager` or `member`.
    pub role: &'static str,
    pub invited: bool,
    /// A Google group, not one person.
    pub group: bool,
    pub outside: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpaceInfo {
    pub space: String,
    pub title: String,
    pub kind: ChatKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub emoji: Option<String>,
    pub description: String,
    pub guidelines: String,
    pub threaded: bool,
    pub off_record: bool,
    pub outside: bool,
    /// Its page in Google Chat.
    pub url: String,
    pub members: Vec<MemberView>,
    /// The user may change who is in it and how it is.
    pub manages: bool,
    /// `ALL`, `MAIN_CONVERSATIONS`, `FOR_YOU` or `OFF`; none while it isn't known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub setting: Option<String>,
    pub muted: bool,
    pub bound: Vec<Bound>,
}

/// What a new space is made with.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NewSpace {
    pub id: String,
    pub name: String,
    pub description: String,
    pub emoji: Option<String>,
    pub outside: bool,
    pub announcements: bool,
    pub people: Vec<String>,
}

/// The user's own status changed: whether they are there, or the words beside their name.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum StatusChange {
    /// `active`, `away` or `dnd`, for `seconds`.
    State {
        to: String,
        seconds: Option<u64>,
    },
    Words {
        emoji: String,
        text: String,
        seconds: Option<u64>,
    },
    Clear,
}

/// A file picked in Google's picker: a link for the message.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Drive {
    pub name: String,
    pub url: String,
    pub kind: String,
}

/// A user's own availability as the page draws it.
pub(super) fn status_view(own: &RawAvailability) -> Value {
    let words = own.custom_status.as_ref().filter(|status| !status.text.is_empty() || status.emoji.is_some());
    json!({
        "state": match own.state.as_str() { "DO_NOT_DISTURB" => "dnd", "AWAY" => "away", "IDLE" => "idle", _ => "active" },
        "until": own.do_not_disturb_metadata.as_ref().and_then(|dnd| dnd.expiration_time.as_deref()).and_then(millis),
        "emoji": words.and_then(|status| status.emoji.as_ref()).map(|emoji| emoji.unicode.clone()).filter(|emoji| !emoji.is_empty()),
        "text": words.map(|status| status.text.clone()).unwrap_or_default(),
        "wordsUntil": words.and_then(|status| status.expire_time.as_deref()).and_then(millis),
    })
}

/// An emoji and nothing else: short, no plain letter in it.
fn emoji_alone(emoji: &str) -> bool {
    !emoji.is_empty() && emoji.len() <= 64 && !emoji.chars().any(|letter| letter.is_ascii_alphabetic() || letter.is_whitespace() || letter.is_control())
}

/// A chat's page in Google Chat, by its id: `space_uri` when Google gave one.
fn page_of(raw: &RawSpace) -> String {
    if raw.space_uri.starts_with("https://chat.google.com/") || raw.space_uri.starts_with("https://mail.google.com/") {
        return raw.space_uri.clone();
    }
    let id = raw.name.trim_start_matches("spaces/");
    format!("https://chat.google.com/{}/{id}", if raw.space_type == "DIRECT_MESSAGE" { "dm" } else { "room" })
}

impl Core {
    /* ---------- one chat ---------- */

    /// A chat's details: its members read again.
    pub fn gchat_info(&self, space: &str) -> Result<SpaceInfo, Problem> {
        let raw = self.gchat_ask(|api| api.space(space))?;
        // Who is in it isn't known without the permission: that is no empty chat.
        let known = if self.gchat_may("chat.memberships") { Some(self.gchat_ask(|api| api.members(space))?) } else { None };
        let members = known.clone().unwrap_or_default();
        let told = if self.gchat_may("chat.users.spacesettings") { self.gchat_ask(|api| api.told(space)).ok() } else { None };
        let me = self.gchat_me();
        {
            let mut state = locked(&self.gchat.state);
            state.learn(&[], Some(&members));
            if let Some(room) = state.rooms.get_mut(space) {
                if let Some(known) = known {
                    room.members = Some((Instant::now(), known));
                }
                if let Some(told) = &told {
                    (room.told, room.told_at) = (Some(told.clone()), Some(Instant::now()));
                }
                room.raw = raw.clone();
            }
        }
        let bound = self.gchat_bound_all().into_iter().filter(|chat| chat.space == space).collect();
        let state = locked(&self.gchat.state);
        let room = Room { raw: raw.clone(), members: Some((Instant::now(), members.clone())), ..Room::default() };
        let role = |member: &RawMembership| match member.role.as_str() {
            "ROLE_MANAGER" => "owner",
            "ROLE_ASSISTANT_MANAGER" => "manager",
            _ => "member",
        };
        let own = members.iter().find(|member| member.member.as_ref().is_some_and(|user| user.name == me)).map(role).unwrap_or("member");
        let mut views: Vec<MemberView> = members
            .iter()
            .map(|member| MemberView {
                member: member.name.clone(),
                person: match (&member.member, &member.group_member) {
                    (Some(user), _) => state.person(&user.name),
                    (None, Some(group)) => Person { user: group.name.clone(), ..Person::default() },
                    _ => Person::default(),
                },
                role: role(member),
                invited: member.state == "INVITED",
                group: member.group_member.is_some(),
                outside: member.outside(),
            })
            .collect();
        views.sort_by_key(|member| (["owner", "manager", "member"].iter().position(|role| *role == member.role), member.person.name.to_lowercase()));
        let details = raw.space_details.clone().unwrap_or_default();
        Ok(SpaceInfo {
            space: space.into(),
            title: state.title_of(&room),
            kind: room.kind(),
            emoji: details.avatar.and_then(|avatar| avatar.emoji).map(|emoji| emoji.unicode).filter(|emoji| !emoji.is_empty()),
            description: details.description,
            guidelines: details.guidelines,
            threaded: room.threaded(),
            off_record: raw.space_history_state == "HISTORY_OFF",
            outside: raw.external_user_allowed,
            url: page_of(&raw),
            members: views,
            manages: own != "member",
            setting: told.as_ref().map(|told| told.notification_setting.clone()).filter(|setting| !setting.is_empty()),
            muted: told.is_some_and(|told| told.mute_setting == "MUTED"),
            bound,
        })
    }

    /// The page of a chat, or of one of its messages, in Google Chat.
    pub fn gchat_page(&self, name: &str) -> Result<String, Problem> {
        let space = names::space_of(name).ok_or(Problem::Refused)?;
        let raw = locked(&self.gchat.state).rooms.get(space).map(|room| room.raw.clone()).unwrap_or_else(|| RawSpace { name: space.into(), ..RawSpace::default() });
        let ids = names::is_message(name).then(|| name.rsplit('/').next()).flatten().and_then(|id| id.split_once('.'));
        Ok(match ids {
            Some((thread, message)) => format!("https://chat.google.com/{}/{}/{thread}/{message}", if raw.space_type == "DIRECT_MESSAGE" { "dm" } else { "room" }, space.trim_start_matches("spaces/")),
            None => page_of(&raw),
        })
    }

    /// `name`, `description`, `guidelines`, `emoji` (empty takes it off) or `history` (on or off).
    pub fn gchat_space_edit(&self, space: &str, what: &str, to: &str) -> Result<SpaceInfo, Problem> {
        let to = to.trim();
        let (mask, change) = match what {
            "name" if (1..=128).contains(&to.chars().count()) => ("displayName", json!({ "displayName": to })),
            "description" | "guidelines" if to.chars().count() <= if what == "description" { 4096 } else { 5000 } => {
                let now = self.gchat_ask(|api| api.space(space))?.space_details.unwrap_or_default();
                let (description, guidelines) = if what == "description" { (to, now.guidelines.as_str()) } else { (now.description.as_str(), to) };
                ("spaceDetails", json!({ "spaceDetails": { "description": description, "guidelines": guidelines } }))
            }
            "emoji" if to.is_empty() => ("spaceDetails.avatar", json!({ "spaceDetails": {} })),
            "emoji" if emoji_alone(to) => ("spaceDetails.avatar", json!({ "spaceDetails": { "avatar": { "emoji": { "unicode": to } } } })),
            "history" => ("spaceHistoryState", json!({ "spaceHistoryState": if to == "on" { "HISTORY_ON" } else { "HISTORY_OFF" } })),
            _ => return Err(Problem::Refused),
        };
        self.gchat_ask(|api| api.space_edit(space, mask, &change))?;
        let info = self.gchat_info(space)?;
        self.emit(CoreEvent::GChatChanged);
        self.gchat_named_again();
        Ok(info)
    }

    /// People, or a group, added to a chat. The first that can't be stops it.
    pub fn gchat_member_add(&self, space: &str, people: &[String]) -> Result<SpaceInfo, Problem> {
        self.gchat_need("chat.memberships")?;
        for user in people {
            self.gchat_ask(|api| api.member_add(space, user))?;
        }
        self.gchat_info(space)
    }

    pub fn gchat_member_role(&self, member: &str, role: &str) -> Result<SpaceInfo, Problem> {
        let role = match role {
            "owner" => "ROLE_MANAGER",
            "manager" => "ROLE_ASSISTANT_MANAGER",
            "member" => "ROLE_MEMBER",
            _ => return Err(Problem::Refused),
        };
        self.gchat_ask(|api| api.member_role(member, role))?;
        self.gchat_info(names::space_of(member).ok_or(Problem::Refused)?)
    }

    pub fn gchat_member_remove(&self, member: &str) -> Result<SpaceInfo, Problem> {
        self.gchat_ask(|api| api.member_remove(member))?;
        self.gchat_info(names::space_of(member).ok_or(Problem::Refused)?)
    }

    /// The user leaves a chat: it goes from the list; its bonds stay in the projects' settings.
    pub fn gchat_leave(&self, space: &str) -> Result<(), Problem> {
        let me = self.gchat_me();
        let members = self.gchat_ask(|api| api.members(space))?;
        let own = members.iter().find(|member| member.member.as_ref().is_some_and(|user| user.name == me)).ok_or(Problem::NotFound)?;
        self.gchat_ask(|api| api.member_remove(&own.name))?;
        {
            let mut state = locked(&self.gchat.state);
            state.rooms.remove(space);
            state.talks.retain(|talk| talk.space != space);
        }
        self.gchat_asks_drop(|ask| ask.space == space);
        self.emit(CoreEvent::GChatChanged);
        self.gchat_recount();
        Ok(())
    }

    /// How the chat tells of itself in Google Chat, and so here: Google keeps it for every device.
    pub fn gchat_space_tell(&self, space: &str, setting: Option<&str>, muted: Option<bool>) -> Result<(), Problem> {
        if setting.is_some_and(|setting| !matches!(setting, "ALL" | "MAIN_CONVERSATIONS" | "FOR_YOU" | "OFF")) || (setting.is_none() && muted.is_none()) {
            return Err(Problem::Refused);
        }
        self.gchat_need("chat.users.spacesettings")?;
        let told = self.gchat_ask(|api| api.tell(space, setting, muted))?;
        if let Some(room) = locked(&self.gchat.state).rooms.get_mut(space) {
            (room.told, room.told_at) = (Some(told), Some(Instant::now()));
        }
        self.emit(CoreEvent::GChatChanged);
        self.gchat_recount();
        Ok(())
    }

    /// The messages pinned in a chat, the latest pinned first; one deleted since is left out.
    pub fn gchat_pins(&self, space: &str) -> Result<Vec<Msg>, Problem> {
        let pins = self.gchat_ask(|api| api.pins(space))?;
        let mut found = Vec::new();
        for pin in pins.iter().take(PINS) {
            match self.gchat_message(&pin.message) {
                Ok(msg) if !msg.deleted => found.push(msg),
                Ok(_) | Err(Problem::NotFound | Problem::Refused | Problem::Denied) => {}
                Err(problem) => return Err(problem),
            }
        }
        Ok(found)
    }

    pub fn gchat_pin(&self, message: &str, on: bool) -> Result<(), Problem> {
        if on {
            return self.gchat_ask(|api| api.pin(message));
        }
        let space = names::space_of(message).ok_or(Problem::Refused)?;
        let pins = self.gchat_ask(|api| api.pins(space))?;
        match pins.iter().find(|pin| pin.message == message) {
            Some(pin) => self.gchat_ask(|api| api.unpin(&pin.name)),
            None => Ok(()),
        }
    }

    /// The messages of a chat with a file, or with a link, in them.
    pub fn gchat_shared(&self, space: &str, links: bool, token: Option<&str>) -> Result<FoundList, Problem> {
        if !names::is_space(space) {
            return Err(Problem::Refused);
        }
        self.gchat_find(&format!("space.name = \"{space}\" AND {}", if links { "has_link()" } else { "attachment:*" }), token)
    }

    /* ---------- new chats and people ---------- */

    fn gchat_space_in(&self, raw: RawSpace) -> Result<String, Problem> {
        if !names::is_space(&raw.name) {
            return Err(Problem::Server);
        }
        let space = raw.name.clone();
        {
            let mut state = locked(&self.gchat.state);
            let room = state.rooms.entry(space.clone()).or_default();
            (room.raw, room.made) = (raw, Some(Instant::now()));
        }
        self.emit(CoreEvent::GChatChanged);
        Ok(space)
    }

    /// A new space, made once however often it is asked for with the same `id`.
    pub fn gchat_space_new(&self, new: &NewSpace) -> Result<String, Problem> {
        let name = new.name.trim();
        let emoji = new.emoji.as_deref().map(str::trim).filter(|emoji| !emoji.is_empty());
        let fits = crate::start::is_uuid(&new.id) && (1..=128).contains(&name.chars().count()) && new.description.chars().count() <= 4096 && emoji.is_none_or(emoji_alone) && new.people.len() <= 49;
        if !fits {
            return Err(Problem::Refused);
        }
        let raw = self.gchat_ask(|api| api.space_new(name, new.description.trim(), emoji, new.outside, new.announcements, &new.people, &new.id))?;
        self.gchat_space_in(raw)
    }

    /// The direct message or the group chat with these people, the one there is before a new one.
    pub fn gchat_talk_with(&self, people: &[String], id: &str) -> Result<String, Problem> {
        if !crate::start::is_uuid(id) || people.is_empty() || people.len() > 49 {
            return Err(Problem::Refused);
        }
        let raw = self.gchat_ask(|api| api.talk_with(people, id))?;
        self.gchat_space_in(raw)
    }

    /// People by a name or an address, those already met here first.
    pub fn gchat_people(&self, query: &str) -> Result<Vec<Person>, Problem> {
        let query = query.trim();
        let wanted = query.to_lowercase();
        let mut found: Vec<Person> = {
            let state = locked(&self.gchat.state);
            let mut met: Vec<Person> = state
                .people
                .iter()
                .filter(|(user, known)| !known.app && Some(*user) != state.me.as_ref() && !known.name.is_empty())
                .filter(|(_, known)| wanted.is_empty() || known.email.to_lowercase().starts_with(&wanted) || known.name.to_lowercase().split_whitespace().any(|part| part.starts_with(&wanted)) || known.name.to_lowercase().starts_with(&wanted))
                .map(|(user, _)| state.person(user))
                .collect();
            met.sort_by_key(|person| person.name.to_lowercase());
            met.truncate(20);
            met
        };
        if query.chars().count() < 2 {
            return Ok(found);
        }
        let came = match self.gchat_ask(|api| api.people(query)) {
            Ok(came) => came,
            // Without the directory those met here are still found, and an address is one.
            Err(Problem::Scope | Problem::Denied | Problem::NotEnabled | Problem::Refused) => Vec::new(),
            Err(problem) => return if found.is_empty() { Err(problem) } else { Ok(found) },
        };
        let mut state = locked(&self.gchat.state);
        for someone in &came {
            state.meet(someone);
            let user = if someone.user.is_empty() { format!("users/{}", someone.email) } else { someone.user.clone() };
            if !names::is_user(&user) || found.iter().any(|known| known.user == user || (!known.email.is_empty() && known.email.eq_ignore_ascii_case(&someone.email))) {
                continue;
            }
            found.push(Person { user, name: someone.name.clone(), email: someone.email.clone(), photo: !someone.photo.is_empty() && !someone.user.is_empty(), app: false });
        }
        // An address in full is someone, known or not.
        if names::is_address(query) && !found.iter().any(|known| known.email.eq_ignore_ascii_case(query)) {
            found.push(Person { user: format!("users/{query}"), name: String::new(), email: query.into(), photo: false, app: false });
        }
        found.truncate(30);
        Ok(found)
    }

    /// Those of a chat, for the box's `@`.
    pub fn gchat_names_in(&self, space: &str) -> Result<Vec<Person>, Problem> {
        let known = locked(&self.gchat.state).rooms.get(space).ok_or(Problem::NotFound)?.members.as_ref().is_some_and(|(at, _)| at.elapsed() < Duration::from_secs(10 * 60));
        if !known {
            let members = self.gchat_ask(|api| api.members(space))?;
            let mut state = locked(&self.gchat.state);
            state.learn(&[], Some(&members));
            if let Some(room) = state.rooms.get_mut(space) {
                room.members = Some((Instant::now(), members));
            }
        }
        let state = locked(&self.gchat.state);
        let Some(room) = state.rooms.get(space) else { return Err(Problem::NotFound) };
        let mut people: Vec<Person> = state.others(room).iter().map(|user| state.person(user)).filter(|person| !person.name.is_empty()).collect();
        people.sort_by_key(|person| person.name.to_lowercase());
        Ok(people)
    }

    /* ---------- sections and the user's own status ---------- */

    /// `new` and `rename` take a name, `place` an order, `move` puts the chat `space` into it.
    pub fn gchat_section(&self, what: &str, section: &str, name: &str, order: Option<i64>, space: Option<&str>) -> Result<(), Problem> {
        self.gchat_need("chat.users.sections")?;
        let name = name.trim();
        let named = (1..=80).contains(&name.chars().count());
        match what {
            "new" if named => {
                let made = self.gchat_ask(|api| api.section_new(name))?;
                if let Some(item) = space.and_then(|space| locked(&self.gchat.state).items.get(space).cloned()) {
                    self.gchat_ask(|api| api.section_move(&item, &made.name))?;
                }
            }
            "rename" if named => drop(self.gchat_ask(|api| api.section_rename(section, name))?),
            "remove" => self.gchat_ask(|api| api.section_remove(section))?,
            "place" => {
                let order = order.filter(|order| *order > 0).ok_or(Problem::Refused)?;
                self.gchat_ask(|api| api.section_place(section, order))?;
            }
            "move" => {
                let item = space.and_then(|space| locked(&self.gchat.state).items.get(space).cloned()).ok_or(Problem::NotFound)?;
                self.gchat_ask(|api| api.section_move(&item, section))?;
            }
            _ => return Err(Problem::Refused),
        }
        let (sections, items) = self.gchat_ask(|api| Ok((api.sections()?, api.section_items()?)))?;
        {
            let mut state = locked(&self.gchat.state);
            state.sections = sections;
            state.items = items.into_iter().map(|item| (item.space, item.name)).collect();
        }
        self.emit(CoreEvent::GChatChanged);
        Ok(())
    }

    pub fn gchat_status(&self, change: &StatusChange) -> Result<(), Problem> {
        self.gchat_need("chat.users.availability")?;
        let own = match change {
            StatusChange::State { to, seconds } => self.gchat_ask(|api| api.availability_set(to, *seconds))?,
            StatusChange::Words { emoji, text, seconds } => {
                let text = text.trim();
                if !emoji_alone(emoji) || text.chars().count() > 64 || text.is_empty() {
                    return Err(Problem::Refused);
                }
                self.gchat_ask(|api| api.status_set(Some((emoji, text, *seconds))))?
            }
            StatusChange::Clear => self.gchat_ask(|api| api.status_set(None))?,
        };
        locked(&self.gchat.state).availability = Some(own);
        self.emit(CoreEvent::GChatChanged);
        Ok(())
    }

    /* ---------- emojis, a meeting, Drive ---------- */

    /// The company's own emojis, each with its picture.
    pub fn gchat_emojis(&self) -> Result<Vec<Value>, Problem> {
        self.gchat_need("chat.customemojis")?;
        let mut emojis = self.gchat_ask(|api| api.emojis())?;
        emojis.truncate(300);
        let urls: Vec<String> = emojis.iter().map(|emoji| emoji.temporary_image_uri.clone()).collect();
        // Eight at a time: a company may have hundreds.
        let next = std::sync::atomic::AtomicUsize::new(0);
        let pictures: Mutex<HashMap<usize, String>> = Mutex::default();
        std::thread::scope(|scope| {
            for _ in 0..8.min(urls.len()) {
                scope.spawn(|| {
                    while let Some((at, url)) = Some(next.fetch_add(1, Ordering::Relaxed)).and_then(|at| Some((at, urls.get(at)?))) {
                        if let Some(data) = self.gchat_picture_at(url) {
                            locked(&pictures).insert(at, data);
                        }
                    }
                });
            }
        });
        let pictures = locked(&pictures);
        Ok(emojis.iter().enumerate().map(|(at, emoji)| json!({ "name": emoji.name, "title": emoji.emoji_name, "picture": pictures.get(&at) })).collect())
    }

    /// A company emoji made of a picture held for a message (`:name:`, a square one of at most
    /// 256 KB: Google's own rules).
    pub fn gchat_emoji_new(&self, name: &str, token: &str) -> Result<(), Problem> {
        let word = name.trim().trim_matches(':').to_lowercase();
        if word.is_empty() || word.len() > 60 || !word.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'-' | b'_')) {
            return Err(Problem::Refused);
        }
        let (file, kind, bytes) = locked(&self.gchat.files).held(token).ok_or(Problem::NotFound)?;
        if !kind.starts_with("image/") {
            return Err(Problem::Refused);
        }
        if bytes.len() > EMOJI_MOST {
            return Err(Problem::TooBig);
        }
        let picture = base64::engine::general_purpose::STANDARD.encode(bytes.as_slice());
        self.gchat_ask(|api| api.emoji_new(&format!(":{word}:"), &file, &picture)).map(drop)
    }

    pub fn gchat_emoji_remove(&self, name: &str) -> Result<(), Problem> {
        self.gchat_ask(|api| api.emoji_remove(name))
    }

    /// A new meeting's link: `open`, `trusted` or `restricted` says who comes in unasked.
    pub fn gchat_meet(&self, access: &str) -> Result<String, Problem> {
        self.gchat_need("meetings.space.created")?;
        self.gchat_ask(|api| api.meeting(&access.to_ascii_uppercase()))
    }

    /// Google's own picker, in the browser: the files picked there as links. Pitwall sees those
    /// files' names and nothing else of the user's Drive, and keeps no token of it.
    pub fn gchat_drive(self: &Arc<Self>) -> Result<Vec<Drive>, Problem> {
        let client = self.gchat_client()?;
        let hint = self.gchat_settings().account.map(|account| account.address);
        let tokens = self.gchat_browser(PICK_MOST, || oauth::Flow::pick(client, hint.as_deref()))?;
        let base = locked(&self.gchat.base).clone();
        let api = Api { token: &tokens.access, base: base.as_deref() };
        let mut picked = Vec::new();
        for id in tokens.picked.iter().take(10) {
            let file = api.drive_file(id)?;
            picked.push(Drive { name: file.name, url: file.web_view_link, kind: file.mime_type });
        }
        if picked.is_empty() { Err(Problem::Cancelled) } else { Ok(picked) }
    }
}
