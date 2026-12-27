//! Google's resource names, held to their shape before one goes into an address: a name comes from
//! the window, from Google's own answers and from an agent's call.

/// A part of a name: what Google's ids are made of, never a `/`, a `?`, a `%` or a dot alone.
fn part(text: &str) -> bool {
    (1..=256).contains(&text.len()) && text != "." && text != ".." && text.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'=' | b':' | b'~'))
}

/// `name` when it is of `shape`, whose `*` is any part: `spaces/*/messages/*`.
pub fn is(name: &str, shape: &str) -> bool {
    let (mut given, mut wanted) = (name.split('/'), shape.split('/'));
    loop {
        match (given.next(), wanted.next()) {
            (None, None) => return true,
            (Some(have), Some("*")) if part(have) => {}
            (Some(have), Some(word)) if have == word => {}
            _ => return false,
        }
    }
}

pub fn is_space(name: &str) -> bool {
    is(name, "spaces/*")
}

pub fn is_message(name: &str) -> bool {
    is(name, "spaces/*/messages/*")
}

pub fn is_thread(name: &str) -> bool {
    is(name, "spaces/*/threads/*")
}

/// A person by Google's id, or by an address.
pub fn is_user(name: &str) -> bool {
    is(name, "users/*") || name.strip_prefix("users/").is_some_and(is_address)
}

/// An address with one `@` between two parts, plain ASCII.
pub fn is_address(address: &str) -> bool {
    let Some((local, domain)) = address.split_once('@') else { return false };
    address.len() <= 254 && !local.is_empty() && domain.contains('.') && !domain.contains('@') && address.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'@' | b'.' | b'-' | b'_' | b'+' | b'\''))
}

/// The space a message, a thread or a member is of.
pub fn space_of(name: &str) -> Option<&str> {
    let end = name.match_indices('/').nth(1).map_or(name.len(), |(at, _)| at);
    Some(&name[..end]).filter(|space| is_space(space))
}

/// Percent-encodes all but RFC 3986's unreserved characters.
pub fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 3);
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_that_leaves_its_shape_is_none() {
        assert!(is_message("spaces/AAA/messages/a.b-c_d"));
        assert!(is_user("users/123") && is_user("users/ada@example.org") && is_user("users/all"));
        for name in ["spaces/AAA/messages/../../x", "spaces/AAA/messages/a?x=1", "spaces/AAA", "spaces//messages/a", "spaces/A%2F/messages/a", "/spaces/AAA/messages/a", "spaces/AAA/messages/a/b", "spaces/AAA/messages/a b"] {
            assert!(!is_message(name), "{name}");
        }
        assert!(!is_space("spaces/..") && !is_user("users/a@b") && !is_user("users/a@b.c/x"));
        assert_eq!(space_of("spaces/AAA/messages/a"), Some("spaces/AAA"));
        assert_eq!(space_of("users/AAA/messages/a"), None);
    }
}
