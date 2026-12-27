//! A message as the windows and the tools are handed it, made of Google's own, and its words made
//! plain for a list's line, a banner and an agent.

use super::*;
use crate::gchat::api::{RawAttachment, RawEmoji, RawMessage};
use crate::gchat::cards::{self, Part};
use crate::gchat::text;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileView {
    pub name: String,
    pub kind: String,
    /// On Drive: it opens there, and isn't Chat's to hand over.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    /// What Google calls its bytes (`Api::download`): the core's alone.
    #[serde(skip)]
    pub(super) resource: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Reaction {
    /// The emoji itself, or a company's own by its `customEmojis/…` name.
    pub emoji: String,
    pub custom: bool,
    /// A company emoji's `:name:`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
    pub count: u32,
    pub mine: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Quoted {
    pub name: String,
    pub user: String,
    pub text: String,
    /// The chat it was forwarded from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    pub files: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkView {
    /// `drive`, `meet`, `calendar`, `chat`, `mail` or `web`.
    pub kind: String,
    pub url: String,
    pub title: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Msg {
    pub name: String,
    pub thread: String,
    /// A reply in a thread, not its first message.
    pub reply: bool,
    pub user: String,
    pub app: bool,
    pub mine: bool,
    pub at: u64,
    pub edited: bool,
    pub deleted: bool,
    /// Chat's Markdown.
    pub text: String,
    pub files: Vec<FileView>,
    pub reactions: Vec<Reaction>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quote: Option<Quoted>,
    pub links: Vec<LinkView>,
    pub cards: Vec<Part>,
    /// An agent wrote it through Pitwall.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<Agent>,
    pub names_me: bool,
    /// Those its text names: Google's id, their name.
    pub named: BTreeMap<String, String>,
    /// Only the user sees it (an app's).
    pub private: bool,
    /// Its latest time as Google wrote it: what a quote and a read mark name.
    #[serde(skip)]
    pub(super) stamp: String,
    #[serde(skip)]
    pub(super) created: String,
}

fn emoji_of(raw: &RawEmoji) -> (String, bool, String) {
    match &raw.custom_emoji {
        Some(custom) if raw.unicode.is_empty() => (custom.name.clone(), true, custom.emoji_name.clone()),
        _ => (raw.unicode.clone(), false, String::new()),
    }
}

fn file(raw: &RawAttachment) -> FileView {
    let drive = raw.drive_data_ref.as_ref().map(|drive| drive.drive_file_id.clone()).filter(|id| names::is(id, "*"));
    FileView {
        name: raw.content_name.clone(),
        kind: raw.content_type.clone(),
        link: drive.map(|id| format!("https://drive.google.com/open?id={id}")),
        resource: raw.attachment_data_ref.as_ref().map(|data| data.resource_name.clone()).unwrap_or_default(),
    }
}

/// `raw` as it is held; `me` is the user's own `users/…`.
pub(super) fn message(raw: RawMessage, me: &str) -> Msg {
    let sender = raw.sender.clone().unwrap_or_default();
    let mut named = BTreeMap::new();
    let mut names_me = false;
    let mut links = Vec::new();
    for note in &raw.annotations {
        if let Some(mention) = &note.user_mention {
            names_me |= mention.user.name == me || mention.user.name == text::EVERYONE;
            named.insert(mention.user.name.clone(), mention.user.display_name.clone());
        }
        if let Some(link) = note.rich_link_metadata.as_ref().filter(|link| link.uri.starts_with("https://")) {
            let kind = match link.rich_link_type.as_str() {
                "DRIVE_FILE" => "drive",
                "MEET_SPACE" => "meet",
                "CALENDAR_EVENT" => "calendar",
                "CHAT_SPACE" => "chat",
                "GMAIL_MESSAGE" => "mail",
                _ => "web",
            };
            let title = link.drive_link_data.as_ref().and_then(|data| data.pointer("/driveDataRef/title").or_else(|| data.get("title"))).and_then(Value::as_str).unwrap_or_default().to_string();
            if !links.iter().any(|known: &LinkView| known.url == link.uri) {
                links.push(LinkView { kind: kind.into(), url: link.uri.clone(), title });
            }
        }
    }
    links.extend(raw.attached_gifs.iter().filter(|gif| gif.uri.starts_with("https://")).map(|gif| LinkView { kind: "gif".into(), url: gif.uri.clone(), title: String::new() }));
    let quote = raw.quoted_message_metadata.as_ref().map(|quote| {
        let shot = quote.quoted_message_snapshot.clone().unwrap_or_default();
        Quoted {
            name: quote.name.clone(),
            user: shot.sender,
            text: if shot.formatted_text.is_empty() { shot.text } else { shot.formatted_text },
            from: quote.forwarded_metadata.as_ref().map(|from| from.space_display_name.clone()).or_else(|| (quote.quote_type == "FORWARD").then(String::new)),
            files: shot.attachments.len(),
        }
    });
    let updated = raw.last_update_time.clone().filter(|at| !at.is_empty());
    Msg {
        thread: raw.thread.map(|thread| thread.name).unwrap_or_default(),
        reply: raw.thread_reply,
        app: sender.kind == "BOT",
        mine: !me.is_empty() && sender.name == me,
        user: sender.name,
        at: millis(&raw.create_time).unwrap_or(0),
        edited: updated.is_some() && raw.delete_time.is_none(),
        deleted: raw.delete_time.is_some(),
        // `formattedText` comes in the syntax asked for (Markdown); `text` is what stands without it.
        text: if raw.formatted_text.is_empty() { raw.text } else { raw.formatted_text },
        files: raw.attachment.iter().map(file).collect(),
        reactions: raw
            .emoji_reaction_summaries
            .iter()
            .map(|summary| {
                let (emoji, custom, title) = emoji_of(&summary.emoji);
                Reaction { emoji, custom, title, count: summary.reaction_count, mine: false }
            })
            .collect(),
        quote,
        links,
        cards: cards::read(&raw.cards_v2),
        agent: text::marked_by(&raw.client_assigned_message_id),
        names_me,
        named,
        private: raw.private_message_viewer.is_some(),
        stamp: updated.unwrap_or_else(|| raw.create_time.clone()),
        created: raw.create_time,
        name: raw.name,
    }
}

/// What a tag of Chat's says: a person by name, an emoji, else nothing.
fn tag_words(tag: &str, name_of: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    let value = |key: &str| tag.split_once(&format!("{key}=\"")).and_then(|(_, rest)| rest.split_once('"')).map(|(value, _)| value.to_string());
    let user = if tag.starts_with("chat-user") { value("data-user") } else { tag.starts_with("users/").then(|| tag.to_string()) };
    if let Some(user) = user {
        return Some(if user == text::EVERYONE { "@all".into() } else { format!("@{}", name_of(&user).unwrap_or_else(|| "…".into())) });
    }
    if tag.starts_with("chat-emoji") {
        return Some(value("data-emoji-name").map(|name| format!(":{}:", name.trim_matches(':'))).unwrap_or_default());
    }
    if tag.starts_with("chat-") || tag.starts_with("/chat-") || matches!(tag, "u" | "/u") {
        return Some(String::new());
    }
    // `<https://…|words>`, as the older syntax has it.
    tag.split_once('|').filter(|(url, _)| url.starts_with("http")).map(|(_, words)| words.to_string())
}

/// `md` with Chat's own tags said in words; the rest of its Markdown stays as it is.
pub(super) fn worded(md: &str, name_of: &dyn Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(md.len());
    let mut rest = md;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        let tail = &rest[at + 1..];
        match tail.split_once('>').filter(|(tag, _)| tag.len() <= 400 && !tag.contains('\n')).and_then(|(tag, after)| Some((tag_words(tag, name_of)?, after))) {
            Some((words, after)) => {
                out.push_str(&words);
                rest = after;
            }
            None => {
                out.push('<');
                rest = tail;
            }
        }
    }
    out.push_str(rest);
    out
}

/// `md` as one line of plain words, `most` characters at most.
pub(super) fn line(md: &str, name_of: &dyn Fn(&str) -> Option<String>, most: usize) -> String {
    let worded = worded(md, name_of);
    let mut out = String::with_capacity(worded.len());
    let mut chars = worded.chars().peekable();
    while let Some(letter) = chars.next() {
        match letter {
            '\\' if chars.peek().is_some_and(char::is_ascii_punctuation) => out.extend(chars.next()),
            '`' => {}
            '*' | '~' if chars.peek() == Some(&letter) => {
                chars.next();
            }
            letter if letter.is_whitespace() => {
                if !out.ends_with(' ') && !out.is_empty() {
                    out.push(' ');
                }
            }
            letter => out.push(letter),
        }
    }
    // A Markdown link is its words.
    let mut plain = String::with_capacity(out.len());
    let mut rest = out.as_str();
    while let Some(at) = rest.find("](http") {
        let (before, after) = (&rest[..at], &rest[at + 2..]);
        match (before.rfind('['), after.find(')')) {
            (Some(open), Some(close)) => {
                plain.push_str(&before[..open]);
                plain.push_str(&before[open + 1..]);
                rest = &after[close + 1..];
            }
            _ => {
                plain.push_str(&rest[..at + 2]);
                rest = after;
            }
        }
    }
    plain.push_str(rest);
    let plain = plain.trim();
    match plain.char_indices().nth(most) {
        Some((end, _)) => format!("{}…", plain[..end].trim_end()),
        None => plain.to_string(),
    }
}
