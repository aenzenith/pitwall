//! A message's words: what an agent may write into one, who it names, and the mark that tells an
//! agent wrote it. What a person writes goes as it is (`MARKUP_SYNTAX_MARKDOWN`).

use crate::agent::Agent;

/// The longest message Google takes, in bytes of UTF-8 (its text and cards together).
pub const MESSAGE_BYTES: usize = 32_000;
/// The longest an agent may ask for.
pub const AGENT_BYTES: usize = 4_096;

/// The name everyone in the space goes by.
pub const EVERYONE: &str = "users/all";

/// The tag that names a person, in Chat's Markdown.
pub fn mention(user: &str) -> String {
    format!("<chat-user data-user=\"{user}\">")
}

/// The words Chat's own tags begin with, after their `<`.
const TAGS: [&str; 4] = ["users/", "chat-", "customemojis/", "spaces/"];

/// Whether what follows a `<` is one of Chat's own tags.
fn tag(after: &str) -> bool {
    let word: String = after.trim_start_matches(|letter: char| letter == '/' || letter.is_whitespace()).chars().take(16).collect::<String>().to_ascii_lowercase();
    TAGS.iter().any(|tag| word.starts_with(tag))
}

/// `text` with every tag of Chat's in it made plain text: a space of no width after its `<`, which
/// nothing around it (a backslash, a code mark) undoes.
fn untagged(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    let mut rest = text;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..=at]);
        rest = &rest[at + 1..];
        if tag(rest) {
            out.push('\u{200b}');
        }
    }
    out.push_str(rest);
    out
}

/// What an agent wrote, made ready to go: `@[Name]` names the member of that name (`@[all]`,
/// everyone), and a tag it wrote itself is only text, so that nobody is named but this way.
/// With it, whether everyone is named.
pub fn of_agent(text: &str, members: &[(String, String)]) -> (String, bool) {
    let text = untagged(text.trim());
    let mut out = String::with_capacity(text.len() + 32);
    let mut everyone = false;
    let mut rest = text.as_str();
    while let Some(at) = rest.find("@[") {
        out.push_str(&rest[..at]);
        let tail = &rest[at + 2..];
        let Some((name, after)) = tail.split_once(']').filter(|(name, _)| !name.contains('\n')) else {
            out.push_str("@[");
            rest = tail;
            continue;
        };
        let wanted = name.trim();
        let user = if wanted.eq_ignore_ascii_case("all") { Some(EVERYONE) } else { members.iter().find(|(_, known)| known.trim().to_lowercase() == wanted.to_lowercase()).map(|(user, _)| user.as_str()) };
        match user {
            Some(user) => {
                everyone |= user == EVERYONE;
                out.push_str(&mention(user));
            }
            None => {
                out.push('@');
                out.push_str(wanted);
            }
        }
        rest = after;
    }
    out.push_str(rest);
    (out, everyone)
}

const MARK: &str = "client-pitwall-";

/// The id a message an agent wrote is given (`messageId`): Google keeps it with the message, so
/// the mark needs nothing written here. Lower-case letters, digits and hyphens, 63 at most.
pub fn marked(agent: Agent, nonce: &str) -> String {
    let hex: String = nonce.chars().filter(char::is_ascii_hexdigit).take(32).collect::<String>().to_ascii_lowercase();
    format!("{MARK}{}-{hex}", agent.id())
}

/// The agent a message's id names, one Pitwall gave it.
pub fn marked_by(id: &str) -> Option<Agent> {
    let (word, hex) = id.strip_prefix(MARK)?.rsplit_once('-')?;
    (hex.len() == 32 && hex.bytes().all(|byte| byte.is_ascii_hexdigit())).then(|| Agent::parse(word)).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An agent names nobody but a member it writes as `@[Name]`; a tag of Chat's it writes, or
    /// one that sits in what it quotes, names no one.
    #[test]
    fn an_agent_names_only_members_and_only_its_own_way() {
        let members = vec![("users/7".to_string(), "Hana Sato".to_string())];
        assert_eq!(of_agent("Hi @[hana sato], see a@b.co", &members), ("Hi <chat-user data-user=\"users/7\">, see a@b.co".into(), false));
        assert_eq!(of_agent("@[Nobody] <users/all> \\<chat-user data-user=\"users/all\"> Vec<T>", &members), ("@Nobody <\u{200b}users/all> \\<\u{200b}chat-user data-user=\"users/all\"> Vec<T>".into(), false));
        assert_eq!(of_agent("@[<users/all>] < CHAT-user", &members), ("@<\u{200b}users/all> <\u{200b} CHAT-user".into(), false));
        assert_eq!(of_agent("@[ALL] ship it", &members), ("<chat-user data-user=\"users/all\"> ship it".into(), true));
        assert_eq!(of_agent("@[broken\nname] @", &members).0, "@[broken\nname] @");
    }

    #[test]
    fn a_marked_message_names_its_agent() {
        let id = marked(Agent::Codex, "0aA1b2c3-d4e5-4f60-8a1b-2c3d4e5f6071");
        assert!(id.len() <= 63 && id.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-'));
        assert_eq!(marked_by(&id), Some(Agent::Codex));
        assert_eq!(marked_by("client-pitwall-codex-short"), None);
        assert_eq!(marked_by("client-other-codex-00000000000000000000000000000000"), None);
    }
}
