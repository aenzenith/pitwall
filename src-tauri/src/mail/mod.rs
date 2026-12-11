//! Posta's engine: IMAP, SMTP, OAuth, the keyring and what is worked out of a message. Blocking,
//! with no `Core` and no Tauri: the core (`core/mail*.rs`) runs it on threads of its own. Nothing
//! here writes a file, logs a message's content or a secret, or keeps anything past a call but the
//! connection it was handed. The contract is `docs/MAIL.md` §3.

pub mod bonds;
pub mod classify;
pub mod compose;
pub mod imap;
pub mod images;
pub mod names;
pub mod oauth;
pub mod presets;
pub mod rules;
pub mod secret;
pub mod smtp;
pub mod unsubscribe;

use serde::{Deserialize, Serialize};

/// Why something failed, as a fixed reason: never the server's own text (`docs/MAIL.md` §5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Problem {
    /// The server refused the login (a wrong password, an app password needed).
    Auth,
    /// The server took the sign-in but opened no mailbox: Microsoft's "authenticated but not
    /// connected", when IMAP is off for the account or its mailbox isn't reachable over IMAP.
    NoMailbox,
    /// An OAuth sign-in that no longer holds (refresh refused): signing in again is the way.
    Expired,
    /// No connection to the server (DNS, network, a refused port).
    Offline,
    /// The TLS handshake or the certificate failed.
    Tls,
    /// The server answered with an error that is none of the above.
    Server,
    NotFound,
    TooBig,
    /// This build has no OAuth client for the provider.
    NoOAuth,
    Cancelled,
    Timeout,
    /// Refused by Pitwall itself (a rule on a public mail domain, a name not allowed…).
    Refused,
    Keyring,
    Busy,
    Agent,
    /// The account has no folder of that role (no Archive, no Drafts…).
    NoFolder,
}

/// How a connection is secured: TLS from the start (993, 465) or STARTTLS (143, 587). Never plain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Security {
    #[default]
    Tls,
    Starttls,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Server {
    pub host: String,
    pub port: u16,
    pub security: Security,
}

/// What a connection logs in with. Its `Debug` never shows the secret.
#[derive(Clone, PartialEq, Eq)]
pub enum Auth {
    Password { user: String, password: String },
    /// SASL XOAUTH2 with an access token.
    OAuth { user: String, token: String },
}

impl std::fmt::Debug for Auth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Auth::Password { user, .. } => write!(f, "Password({user}, •••)"),
            Auth::OAuth { user, .. } => write!(f, "OAuth({user}, •••)"),
        }
    }
}

/// A mailbox: a display name (may be empty) and an address.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Addr {
    pub name: String,
    pub address: String,
}

/// A folder's special use (RFC 6154, Gmail's `[Gmail]/…`, and INBOX).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Role {
    Inbox,
    Sent,
    Drafts,
    Trash,
    Archive,
    All,
    Junk,
    Flagged,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Folder {
    /// The folder's IMAP name, as the server has it (modified UTF-7 decoded for `name` only).
    pub path: String,
    /// Its last segment, decoded, for showing.
    pub name: String,
    pub role: Option<Role>,
    /// How deep under the account it sits (0 at the top).
    pub depth: usize,
    pub selectable: bool,
}

/// A message's flags and headers, as a list shows it. No body but a short snippet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Header {
    pub uid: u32,
    pub message_id: Option<String>,
    pub in_reply_to: Option<String>,
    pub references: Vec<String>,
    pub from: Addr,
    pub reply_to: Vec<Addr>,
    pub to: Vec<Addr>,
    pub cc: Vec<Addr>,
    pub subject: String,
    /// The Date header (else INTERNALDATE), Unix ms.
    pub date: i64,
    pub seen: bool,
    pub flagged: bool,
    pub answered: bool,
    pub draft: bool,
    pub size: u32,
    /// Its structure holds a part that is an attachment.
    pub attachments: bool,
    pub list_id: Option<String>,
    /// From no person: `classify::bulk` (`docs/MAIL.md` §4).
    pub bulk: bool,
    /// At most 200 characters of its first text part, whitespace folded.
    pub snippet: String,
    /// A person's, a list's or newsletter's, or a machine's notice (`classify::kind`).
    #[serde(default)]
    pub kind: Kind,
    /// How its list is left (`List-Unsubscribe`, `List-Unsubscribe-Post`): kept in memory only and
    /// never handed to the window, which learns only the way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unsubscribe: Option<unsubscribe::Way>,
}

/// Who a message is from, as the inbox's rows split it (`classify::kind`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    #[default]
    Person,
    News,
    Notice,
}

/// The newest messages of a folder, newest first.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Page {
    pub uid_validity: u32,
    pub uid_next: Option<u32>,
    pub exists: u32,
    pub unseen: Option<u32>,
    pub headers: Vec<Header>,
}

/// An attachment of a message: its place among the message's parts, its name as the message gives
/// it (not yet made safe for a file: `names::safe_file_name`), its type and size.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Part {
    pub index: usize,
    pub name: String,
    pub mime: String,
    pub size: usize,
}

/// An inline part an HTML body names by `cid:`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inline {
    pub content_id: String,
    pub mime: String,
    pub data: Vec<u8>,
}

/// A message opened.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Body {
    pub header: Header,
    pub text: Option<String>,
    pub html: Option<String>,
    pub attachments: Vec<Part>,
    pub inline: Vec<Inline>,
}

/// Random bytes from the system's CSPRNG (PKCE, the OAuth state, a Message-ID).
fn random_bytes<const N: usize>() -> Result<[u8; N], Problem> {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes).map_err(|_| Problem::Server)?;
    Ok(bytes)
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::with_capacity(bytes.len() * 2), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

/// A Message-ID as compared and kept everywhere here: without its `<>` and spaces.
fn bare_id(id: &str) -> &str {
    id.trim().trim_start_matches('<').trim_end_matches('>').trim()
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|since| since.as_millis() as u64).unwrap_or(0)
}

/// An HTTP agent's settings on the system's TLS and trust store (as `core/clickup.rs` makes its
/// own): no cookie store, no referrer, no redirect followed, statuses read rather than turned
/// into errors.
fn agent_config(timeout: std::time::Duration, user_agent: &str) -> ureq::config::ConfigBuilder<ureq::typestate::AgentScope> {
    use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
    let tls = TlsConfig::builder().provider(TlsProvider::NativeTls).root_certs(RootCerts::PlatformVerifier).build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        .timeout_global(Some(timeout))
        .http_status_as_error(false)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .user_agent(user_agent)
}

fn agent(timeout: std::time::Duration, user_agent: &str) -> ureq::Agent {
    agent_config(timeout, user_agent).build().into()
}

/// A failed HTTP request as a reason: its time ran out, or the network failed it.
fn http_problem(error: &ureq::Error) -> Problem {
    match error {
        ureq::Error::Timeout(_) => Problem::Timeout,
        ureq::Error::Tls(_) | ureq::Error::NativeTls(_) => Problem::Tls,
        ureq::Error::BodyExceedsLimit(_) => Problem::TooBig,
        _ => Problem::Offline,
    }
}

/// The few HTML entities an address in an attribute or a snippet's text is written with.
fn unescape(text: &str) -> String {
    if !text.contains('&') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest[1..].find(';').map(|end| end + 1).filter(|end| *end <= 10);
        let decoded = end.and_then(|end| {
            let name = &rest[1..end];
            let c = match name {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some(' '),
                _ => match name.strip_prefix('#') {
                    Some(number) => match number.strip_prefix(['x', 'X']) {
                        Some(hex) => u32::from_str_radix(hex, 16).ok(),
                        None => number.parse().ok(),
                    }
                    .and_then(char::from_u32),
                    None => None,
                },
            };
            c.map(|c| (c, end))
        });
        match decoded {
            Some((c, end)) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}
