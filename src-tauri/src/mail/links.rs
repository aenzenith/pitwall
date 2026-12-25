//! The links of the mail being read, for macOS alone. WebKit asks whether a window may go to an
//! address before it asks for the new window a mail's link targets, and takes a no there for the
//! end of it: the click never reached the browser. That first question names no frame, and a
//! canvas's page asks it too, so only an address the mail on screen links to is taken for a click
//! on it (`windows.rs`). In memory alone, gone as the mail is let go.

use std::collections::HashSet;
use std::sync::{Mutex, MutexGuard, PoisonError};

static SHOWN: Mutex<Option<HashSet<Vec<u8>>>> = Mutex::new(None);

fn shown() -> MutexGuard<'static, Option<HashSet<Vec<u8>>>> {
    SHOWN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The links of the mail now on screen, in place of the one's before it; none as it is let go.
pub fn show(links: &[String]) {
    *shown() = Some(links.iter().map(|link| bare(link)).collect());
}

/// Whether the mail on screen links to `url`.
pub fn is_shown(url: &str) -> bool {
    shown().as_ref().is_some_and(|links| links.contains(&bare(url)))
}

/// An address with its `%XX` read back: the page gives `?a=[1]` as it is, and the system's own
/// address of the same click says `?a=%5B1%5D`.
fn bare(url: &str) -> Vec<u8> {
    let bytes = url.as_bytes();
    let hex = |at: usize| bytes.get(at).and_then(|b| (*b as char).to_digit(16)).map(|digit| digit as u8);
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        match (bytes[at], hex(at + 1), hex(at + 2)) {
            (b'%', Some(high), Some(low)) => {
                out.push(high * 16 + low);
                at += 3;
            }
            (byte, _, _) => {
                out.push(byte);
                at += 1;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only what the mail on screen links to is let out to the browser, however it is written.
    #[test]
    fn only_the_mail_on_screen_s_links_are_known() {
        show(&["https://example.test/read?a=[1]|{b}".into(), "mailto:a@example.test?subject=x%20y".into(), "https://example.test/%zz".into()]);
        for link in ["https://example.test/read?a=%5B1%5D%7C%7Bb%7D", "https://example.test/read?a=[1]|{b}", "mailto:a@example.test?subject=x%20y", "https://example.test/%25zz"] {
            assert!(is_shown(link), "{link}");
        }
        for other in ["https://example.test/", "https://example.test/read", "https://evil.test/", "https://example.test/read?a=%5B1%5D%7C%7Bb%7D&more"] {
            assert!(!is_shown(other), "{other}");
        }
        show(&[]);
        assert!(!is_shown("mailto:a@example.test?subject=x%20y"));
    }
}
