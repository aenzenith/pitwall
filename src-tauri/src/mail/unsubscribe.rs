//! Leaving a mailing list (`docs/MAIL.md` §4): what a message's `List-Unsubscribe` and
//! `List-Unsubscribe-Post` say, and the one request RFC 8058 asks for. Nothing goes unless the
//! user pressed Abonelikten çık and said yes; the address is never handed to the window.

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use ureq::unversioned::transport::DefaultConnector;

use super::images::{checked, follow, Checked, Pinned};
use super::{http_problem, Problem};

/// The request, its redirects included, takes this long at most.
const TIME_MOST: Duration = Duration::from_secs(10);
/// Redirects followed, each one checked as the first address is.
const HOPS_MOST: usize = 3;
/// An address longer than this is no list's.
const URL_MOST: usize = 2048;
/// A mailto's subject or body is cut to this: a list's token may be long, and one cut leaves nothing.
const FIELD_MOST: usize = 2000;
/// What its answer is read of at most, then dropped.
const ANSWER_MOST: u64 = 64 * 1024;
/// What the request says it is.
const USER_AGENT: &str = "Mozilla/5.0";
/// RFC 8058's body.
const ONE_CLICK: &str = "List-Unsubscribe=One-Click";

/// How a list is left.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "by", rename_all = "camelCase")]
pub enum Way {
    /// One click (RFC 8058): a POST to an https address.
    Post { url: String },
    /// A mail to the list's address, with the subject and body its link names.
    Mail { to: String, subject: String, body: String },
    /// A page of the list's, opened in the browser.
    Web { url: String },
}

impl Way {
    /// The way alone, as the window learns it.
    pub fn name(&self) -> &'static str {
        match self {
            Way::Post { .. } => "post",
            Way::Mail { .. } => "mail",
            Way::Web { .. } => "web",
        }
    }
}

/// An https address written plainly: no space, control character, user or backslash.
fn https(url: &str) -> Option<String> {
    let url = url.trim();
    let lower = url.get(..8)?.to_ascii_lowercase();
    if lower != "https://" || url.len() > URL_MOST || url.chars().any(|c| c.is_control() || c.is_whitespace() || c == '\\') {
        return None;
    }
    let authority = url[8..].split(['/', '?', '#']).next().unwrap_or("");
    (!authority.is_empty() && !authority.contains('@')).then(|| url.to_string())
}

/// `%XX` escapes undone; one that doesn't decode is kept as written.
fn percent_decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%' && at + 2 < bytes.len() {
            let digit = |byte: u8| (byte as char).to_digit(16);
            if let (Some(high), Some(low)) = (digit(bytes[at + 1]), digit(bytes[at + 2])) {
                out.push((high * 16 + low) as u8);
                at += 3;
                continue;
            }
        }
        out.push(bytes[at]);
        at += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A field of a mailto as one line: control characters out, `FIELD_MOST` at most.
fn one_line(text: &str) -> String {
    let clean: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    clean.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(FIELD_MOST).collect()
}

/// A mailto link: one address alone (no list of them, no header but the subject and body).
fn mailto(link: &str) -> Option<Way> {
    let link = link.trim();
    if !link.get(..7)?.eq_ignore_ascii_case("mailto:") {
        return None;
    }
    let rest = &link[7..];
    let (address, query) = rest.split_once('?').unwrap_or((rest, ""));
    let to = percent_decoded(address).trim().to_string();
    let parts: Vec<&str> = to.split('@').collect();
    if parts.len() != 2 || parts.iter().any(|part| part.is_empty()) || to.len() > 254 || to.chars().any(|c| c.is_control() || c.is_whitespace() || ",;<>\"()".contains(c)) {
        return None;
    }
    let mut subject = String::new();
    let mut body = String::new();
    for pair in query.split('&') {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        // A `+` is a plus here (RFC 6068), a part of a token more often than not.
        let value = one_line(&percent_decoded(value));
        match key.to_ascii_lowercase().as_str() {
            "subject" => subject = value,
            "body" => body = value,
            _ => {}
        }
    }
    if subject.is_empty() {
        subject = "unsubscribe".to_string();
    }
    Some(Way::Mail { to, subject, body })
}

/// How a message's list is left, from its two headers: one click where the list takes it, else a
/// mail, else the list's page; none when it names no such way.
pub fn way(list_unsubscribe: &str, list_unsubscribe_post: Option<&str>) -> Option<Way> {
    let mut web: Option<String> = None;
    let mut mail: Option<Way> = None;
    let mut rest = list_unsubscribe;
    while let Some(open) = rest.find('<') {
        let Some(close) = rest[open..].find('>') else {
            break;
        };
        let link = &rest[open + 1..open + close];
        if web.is_none() {
            web = https(link);
        }
        if mail.is_none() {
            mail = mailto(link);
        }
        rest = &rest[open + close + 1..];
    }
    let one_click = list_unsubscribe_post.is_some_and(|post| post.split_whitespace().collect::<String>().eq_ignore_ascii_case(ONE_CLICK));
    match (web, mail) {
        (Some(url), _) if one_click => Some(Way::Post { url }),
        (_, Some(mail)) => Some(mail),
        (Some(url), None) => Some(Way::Web { url }),
        (None, None) => None,
    }
}

/// Where a redirect leads, held to https.
fn hop(location: &str, current: &str) -> Result<String, Problem> {
    follow(location, current).and_then(|next| https(&next)).ok_or(Problem::Refused)
}

/// RFC 8058's one request: `List-Unsubscribe=One-Click` posted to the https address, no cookie,
/// no referrer, nothing of the user's. Its host must be public, as a picture's is (`images`), and
/// so must every redirect's, each one https; the answer is read and dropped.
pub fn post(url: &str) -> Result<(), Problem> {
    let until = Instant::now() + TIME_MOST;
    let mut url = https(url).ok_or(Problem::Refused)?;
    let mut posting = true;
    for _ in 0..=HOPS_MOST {
        let Checked { scheme, host, port, addresses } = checked(&url, until)?;
        if scheme != "https" {
            return Err(Problem::Refused);
        }
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(Problem::Timeout);
        }
        let config = crate::net::config(left, USER_AGENT).proxy(None).build();
        let agent = ureq::Agent::with_parts(config, DefaultConnector::new(), Pinned { host, port, addresses });
        let mut answer = if posting {
            agent.post(&url).header("content-type", "application/x-www-form-urlencoded").send(ONE_CLICK).map_err(|error| http_problem(&error))?
        } else {
            agent.get(&url).call().map_err(|error| http_problem(&error))?
        };
        let status = answer.status().as_u16();
        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            let location = answer.headers().get("location").and_then(|value| value.to_str().ok()).unwrap_or("").to_string();
            url = hop(&location, &url)?;
            // 307 and 308 keep the POST; the others are a page to show, read with a GET.
            posting = posting && matches!(status, 307 | 308);
            continue;
        }
        let _ = answer.body_mut().with_config().limit(ANSWER_MOST).read_to_vec();
        return if (200..300).contains(&status) { Ok(()) } else if status == 404 || status == 410 { Err(Problem::NotFound) } else { Err(Problem::Server) };
    }
    Err(Problem::Refused)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_relative_redirect_stays_on_its_https_origin() {
        let from = "https://lists.example.com/u/abc?token=1";
        assert_eq!(hop("next", from).unwrap(), "https://lists.example.com/u/next");
        assert_eq!(hop("?done=1", from).unwrap(), "https://lists.example.com/u/abc?done=1");
        assert_eq!(hop("/x", from).unwrap(), "https://lists.example.com/x");
        assert_eq!(hop("../x", from).unwrap(), "https://lists.example.com/x");
        // A slash in the query is no part of the path.
        assert_eq!(hop("?done=1", "https://lists.example.com?token=/a/b").unwrap(), "https://lists.example.com/?done=1");
        assert_eq!(hop("//other.example.org/y", from).unwrap(), "https://other.example.org/y");
        assert!(hop("http://lists.example.com/x", from).is_err());
        assert!(hop("javascript:alert(1)", from).is_err());
    }

    #[test]
    fn one_click_needs_https_and_the_post_header() {
        let both = "<mailto:leave@list.example.com?subject=bye>, <https://list.example.com/u/1>";
        assert_eq!(way(both, Some("List-Unsubscribe=One-Click")), Some(Way::Post { url: "https://list.example.com/u/1".into() }));
        // Without the header the mail comes first: it needs no browser.
        assert_eq!(way(both, None), Some(Way::Mail { to: "leave@list.example.com".into(), subject: "bye".into(), body: String::new() }));
        // A plain http address is never posted to, nor offered.
        assert_eq!(way("<http://list.example.com/u/1>", Some("List-Unsubscribe=One-Click")), None);
        assert_eq!(way("<https://list.example.com/u/1>", None), Some(Way::Web { url: "https://list.example.com/u/1".into() }));
        // A user in the address is refused.
        assert_eq!(way("<https://me@list.example.com/u>", Some("List-Unsubscribe=One-Click")), None);
    }

    #[test]
    fn a_mailto_names_one_address_and_one_line_fields() {
        assert_eq!(way("<mailto:a@x.com,b@y.com>", None), None);
        assert_eq!(way("<mailto:a@x.com%0D%0ABcc:%20c@z.com>", None), None);
        let Some(Way::Mail { to, subject, body }) = way("<mailto:leave@x.com?subject=Bye%0D%0ABcc:%20c@z.com&body=go&cc=d@z.com>", None) else {
            panic!("a mailto");
        };
        assert_eq!(to, "leave@x.com");
        assert!(!subject.contains('\r') && !subject.contains('\n'));
        assert_eq!(body, "go");
    }

    #[test]
    fn nothing_is_posted_to_this_machine_or_its_network() {
        for url in ["https://127.0.0.1/u", "https://10.0.0.8/u", "https://[::1]/u", "https://192.168.1.2/u", "https://localhost/u", "https://printer.local/u", "http://list.example.com/u"] {
            assert_eq!(post(url), Err(Problem::Refused), "{url}");
        }
    }

    #[test]
    fn a_redirect_stays_on_https() {
        assert_eq!(hop("http://list.example.com/done", "https://list.example.com/u"), Err(Problem::Refused));
        assert_eq!(hop("ftp://list.example.com/done", "https://list.example.com/u"), Err(Problem::Refused));
        assert_eq!(hop("https://user@list.example.com/done", "https://list.example.com/u"), Err(Problem::Refused));
        assert_eq!(hop("/done", "https://list.example.com/u"), Ok("https://list.example.com/done".into()));
        // A private host it leads to is refused by the next hop's check, before any request.
        let next = hop("https://10.1.2.3/done", "https://list.example.com/u").unwrap();
        assert!(matches!(checked(&next, Instant::now() + TIME_MOST), Err(Problem::Refused)));
    }
}
