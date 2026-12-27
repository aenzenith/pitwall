//! Chat's REST API as the signed-in user (`chat.googleapis.com/v1`), with Meet's, People's and
//! Drive's for a meeting link, a name and a picked file. Each call is one request with the access
//! token the core holds, sent to one of Google's own hosts and nowhere else; nothing here keeps
//! anything, and a refusal comes back as a fixed reason.

use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::{json, Value};

use super::names::{self, encode};
use super::Problem;

const CHAT: &str = "https://chat.googleapis.com";
const MEET: &str = "https://meet.googleapis.com";
const PEOPLE: &str = "https://people.googleapis.com";
const DRIVE: &str = "https://www.googleapis.com";

const USER_AGENT: &str = "Pitwall";
const LIMIT: Duration = Duration::from_secs(20);
const FILE_LIMIT: Duration = Duration::from_secs(300);
/// A file sent or saved: Chat's own bound.
pub const FILE_BYTES: u64 = 200 * 1024 * 1024;
const REPLY_BYTES: u64 = 8 * 1024 * 1024;
/// A list's pages followed at most.
const PAGES: usize = 10;

pub type Answer<T> = Result<T, Problem>;

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RawUser {
    pub name: String,
    pub display_name: String,
    pub email: String,
    pub avatar_url: String,
    #[serde(rename = "type")]
    pub kind: String,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RawEmoji {
    pub unicode: String,
    pub custom_emoji: Option<RawCustomEmoji>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RawCustomEmoji {
    pub name: String,
    pub uid: String,
    pub emoji_name: String,
    pub temporary_image_uri: String,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RawAvatar {
    pub emoji: Option<RawEmoji>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RawSpaceDetails {
    pub description: String,
    pub guidelines: String,
    pub avatar: Option<RawAvatar>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RawCount {
    pub joined_direct_human_user_count: u32,
    pub joined_group_count: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RawAccess {
    pub audience: String,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RawSpace {
    pub name: String,
    pub display_name: String,
    /// `SPACE`, `GROUP_CHAT` or `DIRECT_MESSAGE`.
    pub space_type: String,
    pub last_active_time: Option<String>,
    /// A direct message with a Chat app, not a person.
    pub single_user_bot_dm: bool,
    /// `THREADED_MESSAGES`, `GROUPED_MESSAGES` or `UNTHREADED_MESSAGES`.
    pub space_threading_state: String,
    /// `HISTORY_ON` or `HISTORY_OFF`.
    pub space_history_state: String,
    pub external_user_allowed: bool,
    pub space_details: Option<RawSpaceDetails>,
    pub membership_count: Option<RawCount>,
    pub access_settings: Option<RawAccess>,
    pub space_uri: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RawGroup {
    pub name: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RawMembership {
    pub name: String,
    pub state: String,
    pub role: String,
    pub member: Option<RawUser>,
    pub group_member: Option<RawGroup>,
    pub affiliation: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RawThread {
    pub name: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RawDataRef {
    pub resource_name: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RawDriveRef {
    pub drive_file_id: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RawAttachment {
    pub name: String,
    pub content_name: String,
    pub content_type: String,
    /// `UPLOADED_CONTENT` or `DRIVE_FILE`.
    pub source: String,
    pub attachment_data_ref: Option<RawDataRef>,
    pub drive_data_ref: Option<RawDriveRef>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RawReactionSummary {
    pub emoji: RawEmoji,
    pub reaction_count: u32,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RawMention {
    pub user: RawUser,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RawRichLink {
    pub uri: String,
    /// `DRIVE_FILE`, `CHAT_SPACE`, `MEET_SPACE`, `CALENDAR_EVENT`, `GMAIL_MESSAGE`.
    pub rich_link_type: String,
    pub drive_link_data: Option<Value>,
    pub meet_space_link_data: Option<Value>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RawEmojiMeta {
    pub custom_emoji: RawCustomEmoji,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RawAnnotation {
    pub user_mention: Option<RawMention>,
    pub rich_link_metadata: Option<RawRichLink>,
    pub custom_emoji_metadata: Option<RawEmojiMeta>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RawSnapshot {
    pub sender: String,
    pub text: String,
    pub formatted_text: String,
    pub attachments: Vec<RawAttachment>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RawForwarded {
    pub space_display_name: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RawQuote {
    pub name: String,
    pub quote_type: String,
    pub quoted_message_snapshot: Option<RawSnapshot>,
    pub forwarded_metadata: Option<RawForwarded>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RawGif {
    pub uri: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RawMessage {
    pub name: String,
    pub sender: Option<RawUser>,
    pub create_time: String,
    pub last_update_time: Option<String>,
    pub delete_time: Option<String>,
    pub text: String,
    pub formatted_text: String,
    pub thread: Option<RawThread>,
    pub thread_reply: bool,
    pub attachment: Vec<RawAttachment>,
    pub emoji_reaction_summaries: Vec<RawReactionSummary>,
    pub annotations: Vec<RawAnnotation>,
    pub quoted_message_metadata: Option<RawQuote>,
    pub cards_v2: Vec<Value>,
    pub attached_gifs: Vec<RawGif>,
    pub client_assigned_message_id: String,
    /// A message only that user sees (a Chat app's).
    pub private_message_viewer: Option<RawUser>,
}

/// How a space tells of its messages, as the user set it in Chat.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RawTold {
    /// `ALL`, `MAIN_CONVERSATIONS`, `FOR_YOU` or `OFF`.
    pub notification_setting: String,
    /// `MUTED` or `UNMUTED`.
    pub mute_setting: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RawSection {
    pub name: String,
    pub display_name: String,
    /// `CUSTOM_SECTION`, `DEFAULT_DIRECT_MESSAGES`, `DEFAULT_SPACES` or `DEFAULT_APPS`.
    #[serde(rename = "type")]
    pub kind: String,
    pub sort_order: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RawSectionItem {
    pub name: String,
    pub space: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RawStatus {
    pub emoji: Option<RawEmoji>,
    pub text: String,
    pub expire_time: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RawDoNotDisturb {
    pub expiration_time: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RawAvailability {
    /// `ACTIVE`, `IDLE`, `AWAY` or `DO_NOT_DISTURB`.
    pub state: String,
    pub custom_status: Option<RawStatus>,
    pub do_not_disturb_metadata: Option<RawDoNotDisturb>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RawReaction {
    pub name: String,
    pub emoji: RawEmoji,
    pub user: Option<RawUser>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RawPin {
    pub name: String,
    pub message: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RawFound {
    pub message: Option<RawMessage>,
    pub read: bool,
}

/// Someone People knows: Google's id for them, a name, an address, a picture.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Someone {
    pub user: String,
    pub name: String,
    pub email: String,
    pub photo: String,
    /// In the user's own company's directory.
    pub inside: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RawDriveFile {
    pub id: String,
    pub name: String,
    pub mime_type: String,
    pub web_view_link: String,
}

/// What a message is sent with.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sending<'a> {
    pub text: &'a str,
    pub thread: Option<&'a str>,
    /// What `upload` gave, a file each.
    pub files: Vec<Value>,
    /// The message quoted: its name, its latest time as Google gave it, and whether it is
    /// forwarded from another chat.
    pub quote: Option<(&'a str, &'a str, bool)>,
    /// One and the same through every try: Google makes one message of them.
    pub request: &'a str,
    /// The id an agent's message bears (`text::marked`).
    pub mark: Option<&'a str>,
}

/// One of the user's calls, with the access token of the moment. `base`: a test's own server in
/// place of Google's hosts.
pub struct Api<'a> {
    pub token: &'a str,
    pub base: Option<&'a str>,
}

/// A refusal, by its status and Google's own code words alone; its text is never kept.
fn problem_of(status: u16, body: &str) -> Problem {
    let answer = serde_json::from_str::<Value>(body).unwrap_or(Value::Null);
    let message = answer.pointer("/error/message").and_then(Value::as_str).unwrap_or_default().to_ascii_lowercase();
    let reasons: Vec<&str> = answer.pointer("/error/details").and_then(Value::as_array).into_iter().flatten().filter_map(|detail| detail.get("reason").and_then(Value::as_str)).collect();
    let is = |word: &str| reasons.iter().any(|reason| reason.eq_ignore_ascii_case(word));
    match status {
        401 => Problem::Token,
        429 => Problem::Limited,
        403 if is("ACCESS_TOKEN_SCOPE_INSUFFICIENT") || message.contains("insufficient authentication scopes") => Problem::Scope,
        403 if is("SERVICE_DISABLED") || message.contains("has not been used in project") => Problem::NotEnabled,
        403 if is("RATE_LIMIT_EXCEEDED") || is("rateLimitExceeded") => Problem::Limited,
        403 => Problem::Denied,
        // Chat answers so when its Configuration page was never filled in.
        404 if message.contains("chat app not found") => Problem::Setup,
        404 | 410 => Problem::NotFound,
        413 => Problem::TooBig,
        408 | 504 => Problem::Timeout,
        400 | 409 | 412 => Problem::Refused,
        500.. => Problem::Server,
        _ => Problem::Refused,
    }
}

fn unreached(error: &ureq::Error) -> Problem {
    match crate::mail::http_problem(error).into() {
        Problem::Timeout => Problem::Timeout,
        Problem::TooBig => Problem::TooBig,
        _ => Problem::Offline,
    }
}

/// Whether a request may have reached Google although no answer came: one that never got a
/// connection didn't.
fn may_have_gone(error: &ureq::Error) -> bool {
    use std::io::ErrorKind::{ConnectionRefused, HostUnreachable, NetworkDown, NetworkUnreachable};
    match error {
        ureq::Error::HostNotFound | ureq::Error::ConnectionFailed | ureq::Error::Tls(_) | ureq::Error::NativeTls(_) => false,
        ureq::Error::Timeout(limit) => !matches!(limit, ureq::Timeout::Resolve | ureq::Timeout::Connect),
        ureq::Error::Io(error) => !matches!(error.kind(), ConnectionRefused | HostUnreachable | NetworkUnreachable | NetworkDown),
        _ => true,
    }
}

/// A name of `shape`, else a refusal before anything is asked.
fn named<'n>(name: &'n str, shape: &str) -> Answer<&'n str> {
    if names::is(name, shape) { Ok(name) } else { Err(Problem::Refused) }
}

fn space(name: &str) -> Answer<&str> {
    named(name, "spaces/*")
}

fn message(name: &str) -> Answer<&str> {
    named(name, "spaces/*/messages/*")
}

impl RawMembership {
    /// Someone who isn't of the company the space belongs to, a guest of its own too.
    pub fn outside(&self) -> bool {
        matches!(self.affiliation.as_str(), "EXTERNAL" | "MANAGED_EXTERNAL")
    }
}

impl Api<'_> {
    fn at(&self, host: &str, path: &str) -> String {
        format!("{}{path}", self.base.unwrap_or(host))
    }

    fn chat(&self, path: &str) -> String {
        self.at(CHAT, &format!("/v1/{path}"))
    }

    /// A request and its answer: the status and the text, which may not have come whole.
    fn asked(&self, method: &str, url: &str, body: Option<&Value>, limit: Duration) -> Result<(u16, Result<String, ureq::Error>), ureq::Error> {
        let agent = crate::net::agent(limit, USER_AGENT);
        let bearer = format!("Bearer {}", self.token);
        let written = || body.map(Value::to_string).unwrap_or_else(|| "{}".into());
        let answer = match method {
            "GET" => agent.get(url).header("authorization", &bearer).call(),
            "DELETE" => agent.delete(url).header("authorization", &bearer).call(),
            "POST" => agent.post(url).header("authorization", &bearer).header("content-type", "application/json").send(written()),
            _ => agent.patch(url).header("authorization", &bearer).header("content-type", "application/json").send(written()),
        };
        let mut answer = answer?;
        let status = answer.status().as_u16();
        Ok((status, answer.body_mut().with_config().limit(REPLY_BYTES).read_to_string()))
    }

    fn send(&self, method: &str, url: &str, body: Option<&Value>, limit: Duration) -> Answer<String> {
        let (status, text) = self.asked(method, url, body, limit).map_err(|error| unreached(&error))?;
        if (200..300).contains(&status) { text.map_err(|error| unreached(&error)) } else { Err(problem_of(status, &text.unwrap_or_default())) }
    }

    fn json<T: DeserializeOwned + Default>(&self, method: &str, url: &str, body: Option<&Value>) -> Answer<T> {
        let text = self.send(method, url, body, LIMIT)?;
        if text.trim().is_empty() {
            return Ok(T::default());
        }
        serde_json::from_str(&text).map_err(|_| Problem::Server)
    }

    fn done(&self, method: &str, url: &str, body: Option<&Value>) -> Answer<()> {
        self.send(method, url, body, LIMIT).map(|_| ())
    }

    /// Every entry of `key` over a list's pages, `PAGES` at most.
    fn all<T: DeserializeOwned>(&self, url: &str, key: &str) -> Answer<Vec<T>> {
        let mut found = Vec::new();
        let mut token = String::new();
        for _ in 0..PAGES {
            let next = if token.is_empty() { url.to_string() } else { format!("{url}{}pageToken={}", if url.contains('?') { "&" } else { "?" }, encode(&token)) };
            let mut page: Value = self.json("GET", &next, None)?;
            for entry in page.get_mut(key).and_then(Value::as_array_mut).map(std::mem::take).unwrap_or_default() {
                found.push(serde_json::from_value(entry).map_err(|_| Problem::Server)?);
            }
            token = page.get("nextPageToken").and_then(Value::as_str).unwrap_or_default().to_string();
            if token.is_empty() {
                break;
            }
        }
        Ok(found)
    }

    /* ---------- the chats ---------- */

    pub fn spaces(&self) -> Answer<Vec<RawSpace>> {
        self.all(&self.chat("spaces?pageSize=1000"), "spaces")
    }

    pub fn space(&self, name: &str) -> Answer<RawSpace> {
        self.json("GET", &self.chat(space(name)?), None)
    }

    /// A new space, `people` (`users/…`) in it from the start.
    #[allow(clippy::too_many_arguments)]
    pub fn space_new(&self, name: &str, description: &str, emoji: Option<&str>, outside: bool, announcements: bool, people: &[String], request: &str) -> Answer<RawSpace> {
        let mut made = json!({ "spaceType": "SPACE", "displayName": name, "externalUserAllowed": outside });
        if !description.is_empty() {
            made["spaceDetails"] = json!({ "description": description });
        }
        if let Some(emoji) = emoji {
            made["spaceDetails"]["avatar"] = json!({ "emoji": { "unicode": emoji } });
        }
        if announcements {
            made["predefinedPermissionSettings"] = json!("ANNOUNCEMENT_SPACE");
        }
        self.json("POST", &self.chat("spaces:setup"), Some(&json!({ "space": made, "requestId": request, "memberships": self.memberships(people)? })))
    }

    fn memberships(&self, people: &[String]) -> Answer<Vec<Value>> {
        people.iter().map(|user| if names::is_user(user) { Ok(json!({ "member": { "name": user, "type": "HUMAN" } })) } else { Err(Problem::Refused) }).collect()
    }

    /// The direct message or the group chat with `people`: the one there is, else a new one.
    pub fn talk_with(&self, people: &[String], request: &str) -> Answer<RawSpace> {
        let memberships = self.memberships(people)?;
        let kind = match people {
            [] => return Err(Problem::Refused),
            [one] => {
                match self.json::<RawSpace>("GET", &self.chat(&format!("spaces:findDirectMessage?name={}", encode(one))), None) {
                    Err(Problem::NotFound) => {}
                    found => return found,
                }
                "DIRECT_MESSAGE"
            }
            several => {
                let users: Vec<String> = several.iter().map(|user| format!("users={}", encode(user))).collect();
                let found: Answer<Vec<RawSpace>> = self.all(&self.chat(&format!("spaces:findGroupChats?spaceView=SPACE_VIEW_EXPANDED&{}", users.join("&"))), "spaces");
                match found {
                    Ok(mut spaces) if !spaces.is_empty() => return Ok(spaces.remove(0)),
                    Ok(_) | Err(Problem::NotFound | Problem::Refused) => {}
                    Err(problem) => return Err(problem),
                }
                "GROUP_CHAT"
            }
        };
        self.json("POST", &self.chat("spaces:setup"), Some(&json!({ "space": { "spaceType": kind }, "requestId": request, "memberships": memberships })))
    }

    /// One thing of a space changed: `mask` names it, as Google wants each on its own.
    pub fn space_edit(&self, name: &str, mask: &str, change: &Value) -> Answer<RawSpace> {
        self.json("PATCH", &self.chat(&format!("{}?updateMask={}", space(name)?, encode(mask))), Some(change))
    }

    pub fn members(&self, name: &str) -> Answer<Vec<RawMembership>> {
        self.all(&self.chat(&format!("{}/members?pageSize=1000&showGroups=true&showInvited=true", space(name)?)), "memberships")
    }

    pub fn member_add(&self, name: &str, user: &str) -> Answer<RawMembership> {
        let body = self.memberships(&[user.to_string()])?.remove(0);
        self.json("POST", &self.chat(&format!("{}/members", space(name)?)), Some(&body))
    }

    pub fn member_role(&self, member: &str, role: &str) -> Answer<RawMembership> {
        self.json("PATCH", &self.chat(&format!("{}?updateMask=role", named(member, "spaces/*/members/*")?)), Some(&json!({ "role": role })))
    }

    pub fn member_remove(&self, member: &str) -> Answer<()> {
        self.done("DELETE", &self.chat(named(member, "spaces/*/members/*")?), None)
    }

    /* ---------- how the user has them ---------- */

    /// When the user last read the space.
    pub fn read_state(&self, name: &str) -> Answer<Option<String>> {
        let state: Value = self.json("GET", &self.chat(&format!("users/me/{}/spaceReadState", space(name)?)), None)?;
        Ok(state.get("lastReadTime").and_then(Value::as_str).map(String::from))
    }

    /// The space read up to `at`, which may lie before what was read: the later ones are unread.
    pub fn mark_read(&self, name: &str, at: &str) -> Answer<()> {
        self.done("PATCH", &self.chat(&format!("users/me/{}/spaceReadState?updateMask=lastReadTime", space(name)?)), Some(&json!({ "lastReadTime": at })))
    }

    pub fn mark_thread_read(&self, thread: &str, at: &str) -> Answer<()> {
        self.done("PATCH", &self.chat(&format!("users/me/{}/threadReadState?updateMask=lastReadTime", named(thread, "spaces/*/threads/*")?)), Some(&json!({ "lastReadTime": at })))
    }

    pub fn told(&self, name: &str) -> Answer<RawTold> {
        self.json("GET", &self.chat(&format!("users/me/{}/spaceNotificationSetting", space(name)?)), None)
    }

    pub fn tell(&self, name: &str, setting: Option<&str>, muted: Option<bool>) -> Answer<RawTold> {
        let mut change = json!({});
        let mut mask = Vec::new();
        if let Some(setting) = setting {
            change["notificationSetting"] = json!(setting);
            mask.push("notificationSetting");
        }
        if let Some(muted) = muted {
            change["muteSetting"] = json!(if muted { "MUTED" } else { "UNMUTED" });
            mask.push("muteSetting");
        }
        self.json("PATCH", &self.chat(&format!("users/me/{}/spaceNotificationSetting?updateMask={}", space(name)?, encode(&mask.join(",")))), Some(&change))
    }

    pub fn sections(&self) -> Answer<Vec<RawSection>> {
        self.all(&self.chat("users/me/sections?pageSize=100"), "sections")
    }

    /// Every space's place in the sections: its item's name says which one holds it.
    pub fn section_items(&self) -> Answer<Vec<RawSectionItem>> {
        self.all(&self.chat("users/me/sections/-/items?pageSize=100"), "sectionItems")
    }

    pub fn section_new(&self, name: &str) -> Answer<RawSection> {
        self.json("POST", &self.chat("users/me/sections"), Some(&json!({ "displayName": name, "type": "CUSTOM_SECTION" })))
    }

    pub fn section_rename(&self, section: &str, name: &str) -> Answer<RawSection> {
        self.json("PATCH", &self.chat(&format!("{}?updateMask=displayName", named(section, "users/*/sections/*")?)), Some(&json!({ "displayName": name, "type": "CUSTOM_SECTION" })))
    }

    pub fn section_remove(&self, section: &str) -> Answer<()> {
        self.done("DELETE", &self.chat(named(section, "users/*/sections/*")?), None)
    }

    pub fn section_place(&self, section: &str, order: i64) -> Answer<()> {
        self.done("POST", &self.chat(&format!("{}:position", named(section, "users/*/sections/*")?)), Some(&json!({ "sortOrder": order })))
    }

    pub fn section_move(&self, item: &str, to: &str) -> Answer<()> {
        named(to, "users/*/sections/*")?;
        self.done("POST", &self.chat(&format!("{}:move", named(item, "users/*/sections/*/items/*")?)), Some(&json!({ "targetSection": to })))
    }

    pub fn availability(&self) -> Answer<RawAvailability> {
        self.json("GET", &self.chat("users/me/availability"), None)
    }

    /// `active`, `away` or `dnd`, for `seconds` when given.
    pub fn availability_set(&self, state: &str, seconds: Option<u64>) -> Answer<RawAvailability> {
        let verb = match state {
            "active" => "markAsActive",
            "away" => "markAsAway",
            "dnd" => "markAsDoNotDisturb",
            _ => return Err(Problem::Refused),
        };
        let body = match seconds {
            Some(seconds) if state != "away" => json!({ "ttl": format!("{seconds}s") }),
            _ => json!({}),
        };
        self.json("POST", &self.chat(&format!("users/me/availability:{verb}")), Some(&body))
    }

    /// The user's own words beside their name, an emoji with them; none takes them off.
    pub fn status_set(&self, status: Option<(&str, &str, Option<u64>)>) -> Answer<RawAvailability> {
        let body = match status {
            Some((emoji, text, seconds)) => {
                let mut own = json!({ "emoji": { "unicode": emoji }, "text": text });
                if let Some(seconds) = seconds {
                    own["ttl"] = json!(format!("{seconds}s"));
                }
                json!({ "customStatus": own })
            }
            None => json!({}),
        };
        self.json("PATCH", &self.chat("users/me/availability?updateMask=customStatus"), Some(&body))
    }

    /* ---------- the messages ---------- */

    /// A page of a space's messages: `filter` in Chat's own syntax, the newest first when `newest`.
    pub fn messages(&self, name: &str, filter: Option<&str>, newest: bool, size: u32, token: Option<&str>) -> Answer<(Vec<RawMessage>, Option<String>)> {
        let mut url = self.chat(&format!("{}/messages?pageSize={size}&showDeleted=true&markupSyntax=MARKUP_SYNTAX_MARKDOWN", space(name)?));
        if newest {
            url.push_str("&orderBy=createTime%20desc");
        }
        if let Some(filter) = filter {
            url.push_str(&format!("&filter={}", encode(filter)));
        }
        if let Some(token) = token.filter(|token| !token.is_empty()) {
            url.push_str(&format!("&pageToken={}", encode(token)));
        }
        #[derive(Deserialize, Default)]
        #[serde(rename_all = "camelCase", default)]
        struct Page {
            messages: Vec<RawMessage>,
            next_page_token: String,
        }
        let page: Page = self.json("GET", &url, None)?;
        Ok((page.messages, Some(page.next_page_token).filter(|token| !token.is_empty())))
    }

    pub fn message(&self, name: &str) -> Answer<RawMessage> {
        self.json("GET", &self.chat(&format!("{}?markupSyntax=MARKUP_SYNTAX_MARKDOWN", message(name)?)), None)
    }

    /// A new message. `Problem::Unsure`: Google may have it although it never said so; asked again
    /// with the same `request`, it makes no second one.
    pub fn send_message(&self, name: &str, sending: &Sending) -> Answer<RawMessage> {
        let mut body = json!({ "text": sending.text, "markupSyntax": "MARKUP_SYNTAX_MARKDOWN" });
        let mut url = self.chat(&format!("{}/messages?requestId={}", space(name)?, encode(sending.request)));
        if let Some(mark) = sending.mark {
            url.push_str(&format!("&messageId={}", encode(mark)));
        }
        if let Some(thread) = sending.thread {
            named(thread, "spaces/*/threads/*")?;
            body["thread"] = json!({ "name": thread });
            url.push_str("&messageReplyOption=REPLY_MESSAGE_OR_FAIL");
        }
        if !sending.files.is_empty() {
            body["attachment"] = Value::Array(sending.files.clone());
        }
        if let Some((quoted, at, forward)) = sending.quote {
            body["quotedMessageMetadata"] = json!({ "name": message(quoted)?, "lastUpdateTime": at, "quoteType": if forward { "FORWARD" } else { "REPLY" } });
        }
        let (status, text) = self.asked("POST", &url, Some(&body), LIMIT).map_err(|error| if may_have_gone(&error) { Problem::Unsure } else { unreached(&error) })?;
        if (200..300).contains(&status) {
            return text.ok().and_then(|text| serde_json::from_str(&text).ok()).ok_or(Problem::Unsure);
        }
        Err(match problem_of(status, &text.unwrap_or_default()) {
            Problem::Server | Problem::Timeout => Problem::Unsure,
            problem => problem,
        })
    }

    pub fn edit_message(&self, name: &str, text: &str) -> Answer<RawMessage> {
        self.json("PATCH", &self.chat(&format!("{}?updateMask=text", message(name)?)), Some(&json!({ "text": text, "markupSyntax": "MARKUP_SYNTAX_MARKDOWN" })))
    }

    pub fn delete_message(&self, name: &str) -> Answer<()> {
        // Google refuses one that has replies: none of them goes with it.
        self.done("DELETE", &self.chat(message(name)?), None)
    }

    pub fn react(&self, name: &str, emoji: &Value) -> Answer<()> {
        self.done("POST", &self.chat(&format!("{}/reactions", message(name)?)), Some(&json!({ "emoji": emoji })))
    }

    /// Who put what on a message, or one user's own (`users/…`).
    pub fn reactions(&self, name: &str, user: Option<&str>) -> Answer<Vec<RawReaction>> {
        let mut url = self.chat(&format!("{}/reactions?pageSize=200", message(name)?));
        if let Some(user) = user.filter(|user| names::is_user(user)) {
            url.push_str(&format!("&filter={}", encode(&format!("user.name = \"{user}\""))));
        }
        self.all(&url, "reactions")
    }

    pub fn unreact(&self, reaction: &str) -> Answer<()> {
        self.done("DELETE", &self.chat(named(reaction, "spaces/*/messages/*/reactions/*")?), None)
    }

    pub fn pins(&self, name: &str) -> Answer<Vec<RawPin>> {
        self.all(&self.chat(&format!("{}/messagePins?pageSize=100", space(name)?)), "messagePins")
    }

    pub fn pin(&self, name: &str) -> Answer<()> {
        let parent = names::space_of(message(name)?).ok_or(Problem::Refused)?;
        self.done("POST", &self.chat(&format!("{parent}/messagePins")), Some(&json!({ "message": name })))
    }

    pub fn unpin(&self, name: &str) -> Answer<()> {
        let (parent, id) = message(name)?.split_once("/messages/").ok_or(Problem::Refused)?;
        self.done("DELETE", &self.chat(&format!("{parent}/messagePins/{id}")), None)
    }

    /// Messages across every space the user is in, the newest first; `filter` in Chat's syntax.
    pub fn search(&self, filter: &str, size: u32, token: Option<&str>) -> Answer<(Vec<RawFound>, Option<String>)> {
        #[derive(Deserialize, Default)]
        #[serde(rename_all = "camelCase", default)]
        struct Page {
            results: Vec<RawFound>,
            next_page_token: String,
        }
        let mut body = json!({ "filter": filter, "pageSize": size, "view": "SEARCH_MESSAGES_VIEW_FULL", "markupSyntax": "MARKUP_SYNTAX_MARKDOWN" });
        if let Some(token) = token {
            body["pageToken"] = json!(token);
        }
        let page: Page = self.json("POST", &self.chat("spaces/-/messages:search"), Some(&body))?;
        Ok((page.results, Some(page.next_page_token).filter(|token| !token.is_empty())))
    }

    /* ---------- files and emojis ---------- */

    /// An uploaded file's bytes, and what they are said to be.
    pub fn download(&self, resource: &str, most: u64) -> Answer<(Vec<u8>, String)> {
        // The resource is Google's own word for the file, given with the message: any characters.
        let path: Vec<String> = resource.split('/').map(encode).collect();
        if resource.is_empty() || resource.split('/').any(|part| part.is_empty() || part == "." || part == "..") {
            return Err(Problem::Refused);
        }
        let url = self.chat(&format!("media/{}?alt=media", path.join("/")));
        let mut answer = crate::net::agent(FILE_LIMIT, USER_AGENT).get(&url).header("authorization", &format!("Bearer {}", self.token)).call().map_err(|error| unreached(&error))?;
        let status = answer.status().as_u16();
        if !(200..300).contains(&status) {
            let text = answer.body_mut().with_config().limit(REPLY_BYTES).read_to_string().unwrap_or_default();
            return Err(problem_of(status, &text));
        }
        let kind = answer.headers().get("content-type").and_then(|kind| kind.to_str().ok()).unwrap_or_default().split(';').next().unwrap_or_default().trim().to_ascii_lowercase();
        let bytes = answer.body_mut().with_config().limit(most).read_to_vec().map_err(|error| unreached(&error))?;
        Ok((bytes, kind))
    }

    /// Puts a file into the space for the next message; what comes back goes into its `attachment`.
    pub fn upload(&self, name: &str, file: &str, kind: &str, bytes: &[u8]) -> Answer<Value> {
        let boundary = format!("pitwall-{}", crate::start::new_uuid());
        let kind = if kind.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"/.+-".contains(&byte)) && kind.contains('/') { kind } else { "application/octet-stream" };
        let mut body = Vec::with_capacity(bytes.len() + 512);
        body.extend_from_slice(format!("--{boundary}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{}\r\n--{boundary}\r\nContent-Type: {kind}\r\n\r\n", json!({ "filename": file })).as_bytes());
        body.extend_from_slice(bytes);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());

        let url = self.at(CHAT, &format!("/upload/v1/{}/attachments:upload?uploadType=multipart", space(name)?));
        let sent = crate::net::agent(FILE_LIMIT, USER_AGENT)
            .post(&url)
            .header("authorization", &format!("Bearer {}", self.token))
            .header("content-type", &format!("multipart/related; boundary={boundary}"))
            .send(&body[..]);
        let mut answer = sent.map_err(|error| unreached(&error))?;
        let status = answer.status().as_u16();
        let text = answer.body_mut().with_config().limit(REPLY_BYTES).read_to_string().unwrap_or_default();
        if !(200..300).contains(&status) {
            return Err(problem_of(status, &text));
        }
        serde_json::from_str(&text).map_err(|_| Problem::Server)
    }

    pub fn emojis(&self) -> Answer<Vec<RawCustomEmoji>> {
        self.all(&self.chat("customEmojis?pageSize=200"), "customEmojis")
    }

    pub fn emoji_new(&self, name: &str, file: &str, picture: &str) -> Answer<RawCustomEmoji> {
        self.json("POST", &self.chat("customEmojis"), Some(&json!({ "emojiName": name, "payload": { "fileContent": picture, "filename": file } })))
    }

    pub fn emoji_remove(&self, name: &str) -> Answer<()> {
        self.done("DELETE", &self.chat(named(name, "customEmojis/*")?), None)
    }

    /* ---------- Meet, People, Drive ---------- */

    /// A new meeting's address: `OPEN`, `TRUSTED` or `RESTRICTED` says who comes in unasked.
    pub fn meeting(&self, access: &str) -> Answer<String> {
        if !matches!(access, "OPEN" | "TRUSTED" | "RESTRICTED") {
            return Err(Problem::Refused);
        }
        let made: Value = self.json("POST", &self.at(MEET, "/v2/spaces"), Some(&json!({ "config": { "accessType": access } })))?;
        made.get("meetingUri").and_then(Value::as_str).filter(|uri| uri.starts_with("https://meet.google.com/")).map(String::from).ok_or(Problem::Server)
    }

    /// People whose name or address begins with `query`: the company's directory, then the user's
    /// own contacts, then those they wrote to. A place the user gave no permission for is skipped.
    pub fn people(&self, query: &str) -> Answer<Vec<Someone>> {
        let query = encode(query);
        let mask = "readMask=names,emailAddresses,photos";
        let places = [
            (format!("/v1/people:searchDirectoryPeople?{mask},metadata&pageSize=20&sources=DIRECTORY_SOURCE_TYPE_DOMAIN_PROFILE&sources=DIRECTORY_SOURCE_TYPE_DOMAIN_CONTACT&query={query}"), true),
            (format!("/v1/people:searchContacts?{mask},metadata&pageSize=10&query={query}"), false),
            (format!("/v1/otherContacts:search?readMask=names,emailAddresses,metadata&pageSize=10&query={query}"), false),
        ];
        let mut found: Vec<Someone> = Vec::new();
        let mut last = None;
        let mut answered = false;
        for (path, inside) in places {
            match self.json::<Value>("GET", &self.at(PEOPLE, &path), None) {
                Ok(page) => {
                    answered = true;
                    let people = page.get("people").and_then(Value::as_array).into_iter().flatten().chain(page.get("results").and_then(Value::as_array).into_iter().flatten().filter_map(|result| result.get("person")));
                    for person in people {
                        let someone = someone(person, inside);
                        let known = found.iter().any(|other| (!someone.user.is_empty() && other.user == someone.user) || (!someone.email.is_empty() && other.email.eq_ignore_ascii_case(&someone.email)));
                        if !known && (!someone.user.is_empty() || !someone.email.is_empty()) {
                            found.push(someone);
                        }
                    }
                }
                Err(problem @ (Problem::Token | Problem::Limited | Problem::Offline)) => return Err(problem),
                Err(problem) => last = last.or(Some(problem)),
            }
        }
        if answered { Ok(found) } else { Err(last.unwrap_or(Problem::Server)) }
    }

    /// The names behind Google's ids, for those Chat named by their id alone.
    pub fn people_named(&self, users: &[String]) -> Answer<Vec<Someone>> {
        let asked: Vec<String> = users.iter().filter_map(|user| user.strip_prefix("users/")).filter(|id| !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit())).take(200).map(|id| format!("resourceNames=people/{id}")).collect();
        if asked.is_empty() {
            return Ok(Vec::new());
        }
        let url = self.at(PEOPLE, &format!("/v1/people:batchGet?personFields=names,emailAddresses,photos,metadata&sources=READ_SOURCE_TYPE_PROFILE&sources=READ_SOURCE_TYPE_CONTACT&sources=READ_SOURCE_TYPE_DOMAIN_CONTACT&{}", asked.join("&")));
        let page: Value = self.json("GET", &url, None)?;
        let people = page.get("responses").and_then(Value::as_array).into_iter().flatten();
        Ok(people
            .filter_map(|answer| {
                let mut someone = someone(answer.get("person")?, false);
                if let Some(id) = answer.get("requestedResourceName").and_then(Value::as_str).and_then(|name| name.strip_prefix("people/")) {
                    someone.user = format!("users/{id}");
                }
                Some(someone)
            })
            .filter(|someone| !someone.name.is_empty())
            .collect())
    }

    /// A file picked in Google's picker, by its id: its name and where it opens.
    pub fn drive_file(&self, id: &str) -> Answer<RawDriveFile> {
        if !names::is(id, "*") {
            return Err(Problem::Refused);
        }
        let file: RawDriveFile = self.json("GET", &self.at(DRIVE, &format!("/drive/v3/files/{id}?supportsAllDrives=true&fields=id,name,mimeType,webViewLink")), None)?;
        if file.web_view_link.starts_with("https://") && file.web_view_link.split('/').nth(2).is_some_and(|host| host.ends_with(".google.com")) { Ok(file) } else { Err(Problem::Server) }
    }
}

/// A person of the People API's, as Chat names them.
fn someone(person: &Value, inside: bool) -> Someone {
    let first = |list: &str, field: &str| person.get(list).and_then(Value::as_array).and_then(|entries| entries.iter().find_map(|entry| entry.get(field).and_then(Value::as_str).map(str::trim).filter(|value| !value.is_empty()))).unwrap_or_default().to_string();
    // The profile behind a contact, when it is a Google account.
    let id = person
        .pointer("/metadata/sources")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .find(|source| matches!(source.get("type").and_then(Value::as_str), Some("PROFILE" | "DOMAIN_PROFILE")))
        .and_then(|source| source.get("id").and_then(Value::as_str))
        .filter(|id| !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit()));
    Someone { user: id.map(|id| format!("users/{id}")).unwrap_or_default(), name: first("names", "displayName"), email: first("emailAddresses", "value"), photo: first("photos", "url"), inside }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What closes a feature, what waits and what ends the sign-in are told apart, and Google's own
    /// words go no further.
    #[test]
    fn a_refusal_is_told_by_what_it_means() {
        let body = |message: &str, reason: &str| json!({ "error": { "message": message, "details": [{ "reason": reason }] } }).to_string();
        assert_eq!(problem_of(403, &body("Request had insufficient authentication scopes.", "ACCESS_TOKEN_SCOPE_INSUFFICIENT")), Problem::Scope);
        assert_eq!(problem_of(403, &body("Google Chat API has not been used in project 1 before", "SERVICE_DISABLED")), Problem::NotEnabled);
        assert_eq!(problem_of(403, &body("no", "")), Problem::Denied);
        assert_eq!(problem_of(404, &body("Google Chat app not found. To create a Chat app, …", "")), Problem::Setup);
        assert_eq!(problem_of(404, ""), Problem::NotFound);
        assert_eq!(problem_of(401, ""), Problem::Token);
        assert_eq!(problem_of(429, ""), Problem::Limited);
        assert_eq!(problem_of(503, "<html>"), Problem::Server);
    }
}
