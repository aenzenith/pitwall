//! An IMAP session over TLS (or STARTTLS), logged in with a password or XOAUTH2. Every call is
//! bounded in time; none logs what it reads.
//!
//! The session is async-imap's, driven by a current-thread tokio runtime the `Imap` owns: each
//! call blocks on it. Every read and write on the connection gives up after the connection's
//! timeout without a byte moving (`Limited`), but while IDLE waits; a session a failed or timed
//! out step leaves is dropped, and the calls after it say `Offline` until the core connects again.
//! async-imap traces what it reads at the `log` crate's trace level: Pitwall installs no logger.

use std::cell::Cell;
use std::collections::{BTreeMap, HashSet};
use std::future::Future;
use std::io::{self, ErrorKind};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Poll};
use std::time::{Duration, Instant, SystemTime};

use async_imap::imap_proto::rfc4315::UidSetMember;
use async_imap::imap_proto::{BodyStructure, ContentEncoding, MailboxDatum, RequestId, Response, ResponseCode, SectionPath, Status};
use async_imap::types::{Fetch, Flag as ImapFlag, NameAttribute};
use async_imap::{Authenticator, Client};
use futures_util::StreamExt;
use mail_parser::{Message, MessageParser, MessagePart};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::net::TcpStream;
use tokio_native_tls::TlsStream;

use super::compose::addrs;
use super::{bare_id, classify, unescape, Auth, Body, Folder, Header, Inline, Page, Part, Problem, Role, Security, Server};

/// What a folder is searched for by fixed syntax alone (`Imap::seek`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Seek {
    Unseen,
    Flagged,
}

/// A flag Pitwall sets or clears.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flag {
    Seen,
    Flagged,
    Answered,
}

/// How an `idle` ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// The folder changed (EXISTS, EXPUNGE, FETCH): read it again.
    Changed,
    /// Nothing happened in the time given.
    Timeout,
    /// `stop` was set.
    Stopped,
}

/// The header fields a list reads, nothing more of a message's head.
const HEADER_FIELDS: &str = "FROM TO CC REPLY-TO SUBJECT DATE MESSAGE-ID IN-REPLY-TO REFERENCES LIST-ID LIST-UNSUBSCRIBE LIST-UNSUBSCRIBE-POST PRECEDENCE AUTO-SUBMITTED";
/// The bytes of a message's first text part a snippet is made of.
const SNIPPET_BYTES: usize = 3072;
const SNIPPET_CHARS: usize = 200;
/// The most UIDs a search hands back, and the newest page `since` gives after a validity change.
const SEARCH_MOST: usize = 200;
const PAGE_AFTER_RESET: usize = 200;
/// A search's text: so much of what was typed, in so many words at most.
const QUERY_CHARS: usize = 300;
const QUERY_WORDS: usize = 10;
/// How often a waiting `idle` looks at `stop`.
const TICK: Duration = Duration::from_millis(250);
/// How long one IDLE stands before it is asked for anew: a connection the network dropped without a
/// word (another Wi-Fi, a router's own limit) is found out then, not half an hour later.
const IDLE_ROUND: Duration = Duration::from_secs(5 * 60);
/// A tick that took this long by the wall clock: the computer slept through it, and the connection
/// with it. It is let go for a new one at once.
const SLEPT: Duration = Duration::from_secs(60);
/// Without IDLE, a NOOP this often.
const POLL_EVERY: Duration = Duration::from_secs(60);
/// What a STARTTLS greeting and answer may take before the line is given up.
const PLAIN_LINE_BYTES: usize = 16 * 1024;

/// A stream that fails a read or a write that moves nothing for `limit`, unless it waits (IDLE).
struct Limited<S> {
    inner: S,
    limit: Duration,
    waiting: bool,
    reading: Option<Pin<Box<tokio::time::Sleep>>>,
    writing: Option<Pin<Box<tokio::time::Sleep>>>,
}

impl<S> Limited<S> {
    fn new(inner: S, limit: Duration) -> Self {
        Limited { inner, limit, waiting: false, reading: None, writing: None }
    }

    /// While waiting, a quiet connection is no failure.
    fn wait(&mut self, waiting: bool) {
        self.waiting = waiting;
        self.reading = None;
        self.writing = None;
    }
}

impl<S> std::fmt::Debug for Limited<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Limited")
    }
}

/// Whether the timer of a step that is still pending ran out.
fn ran_out(timer: &mut Option<Pin<Box<tokio::time::Sleep>>>, limit: Duration, waiting: bool, cx: &mut Context<'_>) -> bool {
    if waiting {
        return false;
    }
    let sleep = timer.get_or_insert_with(|| Box::pin(tokio::time::sleep(limit)));
    if sleep.as_mut().poll(cx).is_ready() {
        *timer = None;
        return true;
    }
    false
}

fn quiet() -> io::Error {
    io::Error::new(ErrorKind::TimedOut, "no answer in time")
}

impl<S: AsyncRead + Unpin> AsyncRead for Limited<S> {
    fn poll_read(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        match Pin::new(&mut this.inner).poll_read(cx, buf) {
            Poll::Ready(result) => {
                this.reading = None;
                Poll::Ready(result)
            }
            Poll::Pending if ran_out(&mut this.reading, this.limit, this.waiting, cx) => Poll::Ready(Err(quiet())),
            Poll::Pending => Poll::Pending,
        }
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Limited<S> {
    fn poll_write(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        match Pin::new(&mut this.inner).poll_write(cx, buf) {
            Poll::Ready(result) => {
                this.writing = None;
                Poll::Ready(result)
            }
            Poll::Pending if ran_out(&mut this.writing, this.limit, false, cx) => Poll::Ready(Err(quiet())),
            Poll::Pending => Poll::Pending,
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        match Pin::new(&mut this.inner).poll_flush(cx) {
            Poll::Ready(result) => {
                this.writing = None;
                Poll::Ready(result)
            }
            Poll::Pending if ran_out(&mut this.writing, this.limit, false, cx) => Poll::Ready(Err(quiet())),
            Poll::Pending => Poll::Pending,
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_shutdown(cx)
    }
}

type Stream = Limited<TlsStream<TcpStream>>;
type Session = async_imap::Session<Stream>;

/// What the server said it can do, of what Pitwall uses.
#[derive(Debug, Clone, Copy, Default)]
struct Caps {
    idle: bool,
    gmail: bool,
    moves: bool,
    uidplus: bool,
    /// Literals that need no go-ahead (LITERAL+, or LITERAL- up to 4096 bytes).
    nonsync: bool,
    append_limit: Option<u64>,
}

/// A logged-in session.
pub struct Imap {
    // Dropped before the runtime it was made on.
    session: Option<Session>,
    caps: Caps,
    runtime: tokio::runtime::Runtime,
    /// A folder whose UIDVALIDITY a call found changed (`select_as`), until `take_reset`.
    reset: Option<String>,
}

// The core holds an `Imap` in its watcher threads and behind `Arc<Mutex<…>>`.
const _: fn() = || {
    fn send<T: Send>() {}
    send::<Imap>();
    send::<Problem>();
    send::<Change>();
};

fn io_problem(error: &io::Error) -> Problem {
    match error.kind() {
        ErrorKind::TimedOut | ErrorKind::WouldBlock => Problem::Timeout,
        _ => Problem::Offline,
    }
}

fn problem(error: async_imap::error::Error) -> Problem {
    use async_imap::error::Error;
    match error {
        Error::No(text) | Error::Bad(text) if not_connected(&text) => Problem::NoMailbox,
        Error::Io(error) => io_problem(&error),
        Error::ConnectionLost => Problem::Offline,
        Error::Validate(_) => Problem::Refused,
        _ => Problem::Server,
    }
}

/// Microsoft's answer when the sign-in held but no mailbox was opened ("User is authenticated but
/// not connected."): read only to pick the reason, never kept or shown.
fn not_connected(text: &str) -> bool {
    text.to_ascii_lowercase().contains("authenticated but not connected")
}

/// A login turned down for now, not for its password: RFC 5530's codes for a server out of reach,
/// a mailbox in use, a limit passed or a fault of the server's, and Gmail's and others' "too many
/// connections" said in words alone. An account answered so is tried again; one whose password was
/// refused (`[AUTHENTICATIONFAILED]`, or no reason given) isn't. Read only to pick the reason,
/// never kept or shown.
fn refused_for_now(text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    if ["[authenticationfailed]", "[authorizationfailed]", "[expired]"].iter().any(|code| text.contains(code)) {
        return false;
    }
    ["[unavailable]", "[inuse]", "[limit]", "[serverbug]", "[throttled]"].iter().any(|code| text.contains(code)) || (text.contains("too many") && text.contains("connection"))
}

/// An IMAP quoted string, or none when the text needs a literal (non-ASCII, a control character).
fn quoted(text: &str) -> Option<String> {
    text.bytes().all(|byte| (0x20..0x7f).contains(&byte)).then(|| format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\"")))
}

/// A mailbox name as an argument: quoted, else a literal it would need is refused (names come
/// from the server's own LIST, in modified UTF-7, so this never happens to them).
fn mailbox(path: &str) -> Result<String, Problem> {
    quoted(path).ok_or(Problem::Refused)
}

/// A mailbox name for async-imap's own commands, which quote it themselves: refused where
/// `mailbox` refuses it.
fn plain(path: &str) -> Result<&str, Problem> {
    mailbox(path).map(|_| path)
}

/// UIDs as a set: `1:4,7,9:12`.
fn uid_set(uids: &[u32]) -> String {
    let mut sorted: Vec<u32> = uids.iter().copied().filter(|uid| *uid > 0).collect();
    sorted.sort_unstable();
    sorted.dedup();
    let mut parts: Vec<String> = Vec::new();
    let mut at = 0;
    while at < sorted.len() {
        let start = sorted[at];
        let mut end = start;
        while at + 1 < sorted.len() && sorted[at + 1] == end + 1 {
            at += 1;
            end = sorted[at];
        }
        parts.push(if start == end { start.to_string() } else { format!("{start}:{end}") });
        at += 1;
    }
    parts.join(",")
}

/// A folder's name in modified UTF-7 (RFC 3501 §5.1.3) as text.
fn decode_utf7(name: &str) -> String {
    use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
    use base64::Engine;
    const LENIENT: GeneralPurpose = GeneralPurpose::new(
        &base64::alphabet::STANDARD,
        GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent).with_decode_allow_trailing_bits(true),
    );
    let mut out = String::with_capacity(name.len());
    let mut rest = name;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let Some(end) = after.find('-') else {
            out.push_str(&rest[at..]);
            return out;
        };
        let encoded = &after[..end];
        if encoded.is_empty() {
            out.push('&');
        } else {
            let units: Option<Vec<u16>> = LENIENT
                .decode(encoded.replace(',', "/"))
                .ok()
                .filter(|bytes| bytes.len() % 2 == 0)
                .map(|bytes| bytes.chunks(2).map(|pair| u16::from_be_bytes([pair[0], pair[1]])).collect());
            match units.and_then(|units| String::from_utf16(&units).ok()) {
                Some(text) => out.push_str(&text),
                None => out.push_str(&rest[at..at + 2 + end]),
            }
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

/// A role told from a folder's name, for a server that names no special use.
fn role_by_name(name: &str) -> Option<Role> {
    const SENT: &[&str] = &["sent", "sent items", "sent messages", "sent mail", "gönderilmiş öğeler", "gönderilenler", "gönderilmiş", "gesendet", "gesendete objekte", "gesendete elemente", "enviados", "elementos enviados", "отправленные", "送信済み", "送信済みアイテム", "已发送", "已发送邮件"];
    const DRAFTS: &[&str] = &["drafts", "draft", "taslaklar", "taslak", "entwürfe", "borradores", "черновики", "下書き", "草稿", "草稿箱"];
    const TRASH: &[&str] = &["trash", "deleted items", "deleted messages", "deleted", "bin", "çöp kutusu", "çöp", "silinmiş öğeler", "silinenler", "papierkorb", "gelöschte elemente", "papelera", "elementos eliminados", "корзина", "удаленные", "удалённые", "ゴミ箱", "削除済みアイテム", "已删除", "垃圾箱"];
    const ARCHIVE: &[&str] = &["archive", "archives", "arşiv", "archiv", "archivo", "архив", "アーカイブ", "归档", "存档"];
    const JUNK: &[&str] = &["junk", "spam", "junk e-mail", "junk email", "bulk mail", "önemsiz", "önemsiz e-posta", "gereksiz", "correo no deseado", "спам", "迷惑メール", "垃圾邮件"];
    let name = name.trim().to_lowercase();
    [(SENT, Role::Sent), (DRAFTS, Role::Drafts), (TRASH, Role::Trash), (ARCHIVE, Role::Archive), (JUNK, Role::Junk)]
        .into_iter()
        .find(|(names, _)| names.contains(&name.as_str()))
        .map(|(_, role)| role)
}

fn role_by_attribute(attribute: &NameAttribute) -> Option<Role> {
    match attribute {
        NameAttribute::All => Some(Role::All),
        NameAttribute::Archive => Some(Role::Archive),
        NameAttribute::Drafts => Some(Role::Drafts),
        NameAttribute::Flagged => Some(Role::Flagged),
        NameAttribute::Junk => Some(Role::Junk),
        NameAttribute::Sent => Some(Role::Sent),
        NameAttribute::Trash => Some(Role::Trash),
        NameAttribute::Extension(name) => match name.to_ascii_lowercase().as_str() {
            "\\allmail" => Some(Role::All),
            "\\spam" => Some(Role::Junk),
            "\\starred" => Some(Role::Flagged),
            "\\inbox" => Some(Role::Inbox),
            _ => None,
        },
        _ => None,
    }
}

/// A role no folder was given by the server goes to the first one named for it. Never on Gmail,
/// which names its own: a folder there with such a name is the user's label.
fn roles_by_name(folders: &mut [Folder], gmail: bool) {
    if gmail {
        return;
    }
    for at in 0..folders.len() {
        if folders[at].role.is_some() || !folders[at].selectable {
            continue;
        }
        if let Some(role) = role_by_name(&folders[at].name) {
            if !folders.iter().any(|folder| folder.role == Some(role)) {
                folders[at].role = Some(role);
            }
        }
    }
}

/// The part a snippet is read from: its section, how it is encoded, its charset, whether HTML.
#[derive(Debug, Clone)]
struct TextPart {
    path: Vec<u32>,
    encoding: &'static str,
    charset: Option<String>,
    html: bool,
}

/// What a BODYSTRUCTURE says, of what a list shows.
#[derive(Debug, Default)]
struct Shape {
    attachments: bool,
    plain: Option<TextPart>,
    html: Option<TextPart>,
}

fn param<'a>(params: &'a Option<Vec<(std::borrow::Cow<'_, str>, std::borrow::Cow<'a, str>)>>, name: &str) -> Option<&'a str> {
    params.as_ref()?.iter().find(|(key, _)| key.eq_ignore_ascii_case(name) || key.to_ascii_lowercase().starts_with(&format!("{name}*"))).map(|(_, value)| value.as_ref())
}

fn walk(structure: &BodyStructure, path: &mut Vec<u32>, related: bool, shape: &mut Shape) {
    match structure {
        BodyStructure::Multipart { common, bodies, .. } => {
            let related = common.ty.subtype.eq_ignore_ascii_case("related");
            for (at, body) in bodies.iter().enumerate() {
                path.push(at as u32 + 1);
                walk(body, path, related, shape);
                path.pop();
            }
        }
        BodyStructure::Text { common, other, .. } => {
            let attached = common.disposition.as_ref().is_some_and(|disposition| disposition.ty.eq_ignore_ascii_case("attachment"));
            if attached {
                shape.attachments = true;
                return;
            }
            let html = common.ty.subtype.eq_ignore_ascii_case("html");
            let plain = common.ty.subtype.eq_ignore_ascii_case("plain");
            let slot = if html { &mut shape.html } else if plain { &mut shape.plain } else { return };
            if slot.is_none() {
                *slot = Some(TextPart {
                    path: if path.is_empty() { vec![1] } else { path.clone() },
                    encoding: match other.transfer_encoding {
                        ContentEncoding::Base64 => "base64",
                        ContentEncoding::QuotedPrintable => "quoted-printable",
                        _ => "8bit",
                    },
                    charset: param(&common.ty.params, "charset").map(String::from),
                    html,
                });
            }
        }
        BodyStructure::Basic { common, other, .. } => {
            let disposition = common.disposition.as_ref();
            let attached = disposition.is_some_and(|disposition| disposition.ty.eq_ignore_ascii_case("attachment"));
            let named = disposition.is_some_and(|disposition| param(&disposition.params, "filename").is_some()) || param(&common.ty.params, "name").is_some();
            // A picture a related HTML body names by its Content-ID is part of the text.
            let embedded = related && other.id.is_some();
            if attached || (named && !embedded) {
                shape.attachments = true;
            }
        }
        BodyStructure::Message { .. } => shape.attachments = true,
    }
}

/// Folds whitespace and cuts to `SNIPPET_CHARS`.
fn fold(text: &str) -> String {
    let folded = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match folded.char_indices().nth(SNIPPET_CHARS) {
        Some((at, _)) => folded[..at].trim_end().to_string(),
        None => folded,
    }
}

/// HTML's words: no head, style, script or comment, no tag, its entities read.
fn html_text(html: &str) -> String {
    let mut text = String::with_capacity(html.len());
    let lower = html.to_ascii_lowercase();
    let mut at = 0;
    while at < html.len() {
        let Some(open) = lower[at..].find('<').map(|open| at + open) else {
            text.push_str(&html[at..]);
            break;
        };
        text.push_str(&html[at..open]);
        let rest = &lower[open..];
        let skip_to = |closing: &str| rest.find(closing).map(|end| open + end + closing.len());
        let next = if rest.starts_with("<!--") {
            skip_to("-->")
        } else if rest.starts_with("<style") {
            skip_to("</style>")
        } else if rest.starts_with("<script") {
            skip_to("</script>")
        } else if rest.starts_with("<head>") || rest.starts_with("<head ") {
            skip_to("</head>")
        } else {
            rest.find('>').map(|end| open + end + 1)
        };
        // A tag the cut part leaves open ends the text.
        let Some(next) = next else { break };
        text.push(' ');
        at = next;
    }
    unescape(&text)
}

/// A snippet from the first bytes of a text part, decoded as its headers say.
fn snippet_of(bytes: &[u8], part: &TextPart) -> String {
    let mut data = bytes.to_vec();
    match part.encoding {
        // A cut base64 ends on a whole group of four.
        "base64" => {
            data.retain(|byte| !byte.is_ascii_whitespace());
            data.truncate(data.len() - data.len() % 4);
        }
        // A cut escape at the end is dropped.
        "quoted-printable" => {
            if let Some(at) = data.iter().rev().take(2).position(|byte| *byte == b'=') {
                data.truncate(data.len() - at - 1);
            }
        }
        _ => {}
    }
    let charset: String = part.charset.as_deref().unwrap_or("utf-8").chars().filter(|c| c.is_ascii_alphanumeric() || "-_.:".contains(*c)).collect();
    let mut mime = format!("Content-Type: text/plain; charset=\"{charset}\"\r\nContent-Transfer-Encoding: {}\r\n\r\n", part.encoding).into_bytes();
    mime.extend_from_slice(&data);
    let text = MessageParser::new().parse(&mime).and_then(|message| message.body_text(0).map(|text| text.into_owned())).unwrap_or_default();
    let text = text.trim_end_matches('\u{FFFD}');
    fold(&if part.html { html_text(text) } else { text.to_string() })
}

/// What a FETCH gave of one message, read out of the response before it goes.
struct Fetched {
    uid: u32,
    seen: bool,
    flagged: bool,
    answered: bool,
    draft: bool,
    /// Flagged `\Deleted` (moved away or replaced where the server has no UIDPLUS): no list shows it.
    deleted: bool,
    size: u32,
    internal: Option<i64>,
    head: Vec<u8>,
    shape: Shape,
}

fn fetched(fetch: &Fetch) -> Option<Fetched> {
    let uid = fetch.uid?;
    let mut item = Fetched {
        uid,
        seen: false,
        flagged: false,
        answered: false,
        draft: false,
        deleted: false,
        size: fetch.size.unwrap_or(0),
        internal: fetch.internal_date().map(|date| date.timestamp_millis()),
        head: fetch.header().map(<[u8]>::to_vec).unwrap_or_default(),
        shape: Shape::default(),
    };
    for flag in fetch.flags() {
        match flag {
            ImapFlag::Seen => item.seen = true,
            ImapFlag::Flagged => item.flagged = true,
            ImapFlag::Answered => item.answered = true,
            ImapFlag::Draft => item.draft = true,
            ImapFlag::Deleted => item.deleted = true,
            _ => {}
        }
    }
    if let Some(structure) = fetch.bodystructure() {
        walk(structure, &mut Vec::new(), false, &mut item.shape);
    }
    Some(item)
}

/// A raw header's value on one line, as written.
fn raw_header(message: &Message, name: &str) -> Option<String> {
    let header = message.headers().get(name)?;
    let value = String::from_utf8_lossy(header.raw_value());
    let value = value.split_whitespace().collect::<Vec<_>>().join(" ");
    (!value.is_empty()).then_some(value)
}

/// A List-Id's id: `<dev.lists.example.org>` out of `Dev list <dev.lists.example.org>`.
fn list_id(value: &str) -> String {
    match (value.rfind('<'), value.rfind('>')) {
        (Some(open), Some(close)) if open < close => value[open + 1..close].trim().to_string(),
        _ => value.trim().to_string(),
    }
}

/// A message's list entry, from its parsed head and what the FETCH said beside it.
fn header_of(message: &Message, item: &Fetched, attachments: bool, snippet: String) -> Header {
    let from = addrs(message.from()).into_iter().next().unwrap_or_default();
    let list = raw_header(message, "List-Id").map(|value| list_id(&value)).filter(|id| !id.is_empty());
    let unsubscribe = message.headers().contains("List-Unsubscribe");
    let leave = raw_header(message, "List-Unsubscribe").and_then(|value| super::unsubscribe::way(&value, raw_header(message, "List-Unsubscribe-Post").as_deref()));
    let precedence = raw_header(message, "Precedence");
    let automatic = raw_header(message, "Auto-Submitted");
    let bulk = classify::bulk(&from.address, list.is_some(), unsubscribe, precedence.as_deref(), automatic.as_deref());
    let kind = classify::kind(&from.address, list.is_some(), unsubscribe, precedence.as_deref(), automatic.as_deref());
    let date = message.date().filter(|date| date.is_valid()).map(|date| date.to_timestamp().saturating_mul(1000)).or(item.internal).unwrap_or(0);
    Header {
        uid: item.uid,
        message_id: message.message_id().map(bare_id).filter(|id| !id.is_empty()).map(String::from),
        in_reply_to: message.in_reply_to().and_then(|ids| ids.first().map(bare_id).filter(|id| !id.is_empty()).map(String::from)),
        references: message.references().map(|ids| ids.iter().map(bare_id).filter(|id| !id.is_empty()).map(String::from).collect()).unwrap_or_default(),
        from,
        reply_to: addrs(message.reply_to()),
        to: addrs(message.to()),
        cc: addrs(message.cc()),
        subject: message.subject().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" "),
        date,
        seen: item.seen,
        flagged: item.flagged,
        answered: item.answered,
        draft: item.draft,
        size: item.size,
        attachments,
        list_id: list,
        bulk,
        snippet,
        kind,
        unsubscribe: leave,
    }
}

/// The parts a message lists as its attachments: all but the pictures its HTML names by `cid:`.
fn listed<'m>(message: &'m Message, html: Option<&str>) -> Vec<MessagePart<'m>> {
    message
        .attachments()
        .filter(|part| {
            let named = part.content_id().map(bare_id).filter(|id| !id.is_empty());
            !named.is_some_and(|id| html.is_some_and(|html| html.contains(&format!("cid:{id}"))))
        })
        .collect()
}

fn part_of(index: usize, part: &MessagePart) -> Part {
    let mime = part
        .content_type()
        .map(|kind| match kind.subtype() {
            Some(subtype) => format!("{}/{}", kind.ctype(), subtype),
            None => kind.ctype().to_string(),
        })
        .unwrap_or_else(|| if part.is_message() { "message/rfc822".to_string() } else { "application/octet-stream".to_string() })
        .to_ascii_lowercase();
    let name = part
        .attachment_name()
        .map(String::from)
        .or_else(|| part.nested().map(|nested| format!("{}.eml", nested.subject().unwrap_or("message"))))
        .unwrap_or_else(|| "attachment".to_string());
    Part { index, name, mime, size: part.decoded_len() }
}

/// The HTML of a message: its HTML body's parts, a plain part among them made HTML; none when it
/// has no HTML part at all.
fn html_of(message: &Message) -> Option<String> {
    if !message.html_body().any(|part| part.is_content_type("text", "html")) {
        return None;
    }
    let parts: Vec<String> = message
        .html_body()
        .filter_map(|part| {
            if part.is_content_type("text", "html") {
                part.text().map(|text| text.into_owned())
            } else if part.is_text() {
                part.text().map(|text| mail_parser::text_to_html(&text))
            } else {
                None
            }
        })
        .collect();
    Some(parts.join("\n"))
}

/// Every attachment of a message (as `listed`), its bytes decoded: what a forward carries along and
/// a draft opened again holds.
pub(super) fn files_of(message: &Message) -> Vec<(Part, Vec<u8>)> {
    let html = html_of(message);
    listed(message, html.as_deref()).iter().enumerate().map(|(index, part)| (part_of(index, part), part.decoded().into_owned())).collect()
}

fn text_of(message: &Message) -> Option<String> {
    let parts: Vec<String> = message.text_body().filter(|part| part.is_content_type("text", "plain")).filter_map(|part| part.text().map(|text| text.into_owned())).collect();
    (!parts.is_empty()).then(|| parts.join("\n"))
}

/// A message opened, from its whole bytes and its FETCH.
fn body_of(raw: &[u8], item: &Fetched) -> Result<Body, Problem> {
    let message = MessageParser::new().parse(raw).ok_or(Problem::Server)?;
    let html = html_of(&message);
    let text = text_of(&message);
    let parts = listed(&message, html.as_deref());
    let attachments: Vec<Part> = parts.iter().enumerate().map(|(index, part)| part_of(index, part)).collect();
    let inline: Vec<Inline> = message
        .attachments()
        .filter_map(|part| {
            let id = part.content_id().map(bare_id).filter(|id| !id.is_empty())?;
            html.as_deref().filter(|html| html.contains(&format!("cid:{id}")))?;
            let mime = part_of(0, &part).mime;
            Some(Inline { content_id: id.to_string(), mime, data: part.decoded().into_owned() })
        })
        .collect();
    let snippet = match (&text, &html) {
        (Some(text), _) => fold(text),
        (None, Some(html)) => fold(&html_text(html)),
        _ => String::new(),
    };
    let header = header_of(&message, item, !attachments.is_empty(), snippet);
    Ok(Body { header, text, html, attachments, inline })
}

/// XOAUTH2's one answer (`user=…^Aauth=Bearer …^A^A`); after a failure's challenge, an empty one
/// so that the server ends the exchange with its NO.
struct XOAuth2 {
    payload: String,
    sent: bool,
}

impl Authenticator for XOAuth2 {
    type Response = String;

    fn process(&mut self, _challenge: &[u8]) -> String {
        if std::mem::replace(&mut self.sent, true) {
            String::new()
        } else {
            self.payload.clone()
        }
    }
}

/// Reads one line of the plaintext exchange before STARTTLS, a byte at a time so that nothing of
/// the TLS handshake after it is read here.
async fn plain_line(tcp: &mut TcpStream, limit: Duration) -> Result<String, Problem> {
    let mut line = Vec::new();
    let mut byte = [0u8; 1];
    while !line.ends_with(b"\r\n") {
        if line.len() > PLAIN_LINE_BYTES {
            return Err(Problem::Server);
        }
        match tokio::time::timeout(limit, tcp.read(&mut byte)).await {
            Err(_) => return Err(Problem::Timeout),
            Ok(Ok(0)) => return Err(Problem::Offline),
            Ok(Ok(_)) => line.push(byte[0]),
            Ok(Err(error)) => return Err(io_problem(&error)),
        }
    }
    Ok(String::from_utf8_lossy(&line).into_owned())
}

/// Connects and secures: TLS from the start, or the plain greeting, STARTTLS, then TLS. A server
/// that won't secure the connection is refused; nothing goes over it in the clear but STARTTLS.
async fn open(server: &Server, limit: Duration) -> Result<Client<Stream>, Problem> {
    let host = server.host.trim();
    if host.is_empty() || host.contains(char::is_whitespace) {
        return Err(Problem::Refused);
    }
    let mut tcp = tokio::time::timeout(limit, TcpStream::connect((host, server.port))).await.map_err(|_| Problem::Timeout)?.map_err(|_| Problem::Offline)?;
    let _ = tcp.set_nodelay(true);
    if server.security == Security::Starttls {
        let greeting = plain_line(&mut tcp, limit).await?;
        if !greeting.starts_with("* OK") {
            return Err(Problem::Server);
        }
        tokio::time::timeout(limit, tcp.write_all(b"s0 STARTTLS\r\n")).await.map_err(|_| Problem::Timeout)?.map_err(|error| io_problem(&error))?;
        loop {
            let line = plain_line(&mut tcp, limit).await?;
            if line.starts_with("s0 OK") {
                break;
            }
            if line.starts_with("s0 ") {
                // No STARTTLS here: Pitwall doesn't log in in the clear.
                return Err(Problem::Tls);
            }
        }
    }
    let connector = native_tls::TlsConnector::builder().min_protocol_version(Some(native_tls::Protocol::Tlsv12)).build().map_err(|_| Problem::Tls)?;
    let tls = tokio::time::timeout(limit, tokio_native_tls::TlsConnector::from(connector).connect(host, tcp)).await.map_err(|_| Problem::Timeout)?.map_err(|_| Problem::Tls)?;
    let mut client = Client::new(Limited::new(tls, limit));
    if server.security == Security::Tls {
        let greeting = client.read_response().await.map_err(|error| io_problem(&error))?.ok_or(Problem::Offline)?;
        match greeting.parsed() {
            Response::Data { status: Status::Ok | Status::PreAuth, .. } => {}
            _ => return Err(Problem::Server),
        }
    }
    Ok(client)
}

async fn login(client: Client<Stream>, auth: &Auth) -> Result<Session, Problem> {
    use async_imap::error::Error;
    let refused = |(error, _): (Error, Client<Stream>)| match error {
        Error::No(text) | Error::Bad(text) if refused_for_now(&text) => Problem::Server,
        error => match problem(error) {
            Problem::Server | Problem::Refused => Problem::Auth,
            other => other,
        },
    };
    match auth {
        Auth::Password { user, password } => client.login(user, password).await.map_err(refused),
        Auth::OAuth { user, token } => {
            let payload = format!("user={user}\x01auth=Bearer {token}\x01\x01");
            client.authenticate("XOAUTH2", XOAuth2 { payload, sent: false }).await.map_err(refused)
        }
    }
}

async fn caps_of(session: &mut Session) -> Result<Caps, Problem> {
    let caps = session.capabilities().await.map_err(problem)?;
    let append_limit = caps.iter().find_map(|cap| match cap {
        async_imap::types::Capability::Atom(atom) => atom.strip_prefix("APPENDLIMIT=").and_then(|limit| limit.parse().ok()),
        _ => None,
    });
    Ok(Caps {
        idle: caps.has_str("IDLE"),
        gmail: caps.has_str("X-GM-EXT-1"),
        moves: caps.has_str("MOVE"),
        uidplus: caps.has_str("UIDPLUS"),
        nonsync: caps.has_str("LITERAL+") || caps.has_str("LITERAL-"),
        append_limit,
    })
}

/// What a response says, of what these calls look at: owned, so that nothing of the server's
/// buffer is held past the read.
enum Said {
    /// The go-ahead for a literal, or IDLE's.
    Continue,
    /// A tagged answer, with the UIDVALIDITY and UID an OK APPENDUID names.
    Done { tag: RequestId, ok: bool, appended: Option<(u32, u32)> },
    Bye,
    Exists(u32),
    Expunged,
    /// A FETCH or VANISHED: flags or messages changed.
    Touched,
    Search(Vec<u32>),
    Other,
}

fn said(response: &Response) -> Said {
    match response {
        Response::Continue(_) => Said::Continue,
        Response::Done { tag, status, outcome } => {
            let ok = matches!(status, Status::Ok);
            let appended = match &outcome.code {
                Some(ResponseCode::AppendUid(validity, uids)) if ok => uids.first().map(|member| match member {
                    UidSetMember::Uid(uid) => (*validity, *uid),
                    UidSetMember::UidRange(range) => (*validity, *range.start()),
                }),
                _ => None,
            };
            Said::Done { tag: tag.clone(), ok, appended }
        }
        Response::Data { status: Status::Bye, .. } => Said::Bye,
        Response::MailboxData(MailboxDatum::Exists(count)) => Said::Exists(*count),
        Response::MailboxData(MailboxDatum::Search(ids)) => Said::Search(ids.clone()),
        Response::Expunge(_) => Said::Expunged,
        Response::Fetch(..) | Response::Vanished { .. } => Said::Touched,
        _ => Said::Other,
    }
}

/// The next response, a closed connection as `Offline`.
async fn next(session: &mut Session) -> Result<Said, Problem> {
    let response = session.read_response().await.map_err(|error| io_problem(&error))?.ok_or(Problem::Offline)?;
    Ok(said(response.parsed()))
}

/// Reads until the tagged answer of `id`; each other response is handed to `other`. The
/// UIDVALIDITY and UID an APPENDUID names when it is OK, `Server` when it isn't.
async fn until_done(session: &mut Session, id: &RequestId, mut other: impl FnMut(Said)) -> Result<Option<(u32, u32)>, Problem> {
    loop {
        match next(session).await? {
            Said::Done { tag, ok, appended } if tag == *id => return if ok { Ok(appended) } else { Err(Problem::Server) },
            Said::Bye => return Err(Problem::Offline),
            said => other(said),
        }
    }
}

/// Waits for the server's go-ahead for a literal.
async fn go_ahead(session: &mut Session, id: &RequestId) -> Result<(), Problem> {
    loop {
        match next(session).await? {
            Said::Continue => return Ok(()),
            Said::Done { tag, .. } if tag == *id => return Err(Problem::Server),
            Said::Bye => return Err(Problem::Offline),
            _ => {}
        }
    }
}

/// A piece of a command: its own syntax, or a string of the user's (or the server's) that only
/// ever goes as a quoted string or a literal, never as syntax.
enum Piece {
    Syntax(String),
    Text(String),
}

/// Sends a command made of pieces, its texts quoted or as literals: without the go-ahead wait
/// where the server takes non-synchronizing literals, else each literal after its go-ahead.
async fn send(session: &mut Session, pieces: Vec<Piece>, nonsync: bool) -> Result<RequestId, Problem> {
    let mut line = String::new();
    let mut id: Option<RequestId> = None;
    for piece in pieces {
        match piece {
            Piece::Syntax(syntax) => line.push_str(&syntax),
            Piece::Text(text) => match quoted(&text) {
                Some(quoted) => line.push_str(&quoted),
                None if nonsync => line.push_str(&format!("{{{}+}}\r\n{text}", text.len())),
                None => {
                    line.push_str(&format!("{{{}}}", text.len()));
                    match &id {
                        None => id = Some(session.run_command(&line).await.map_err(problem)?),
                        Some(_) => session.run_command_untagged(&line).await.map_err(problem)?,
                    }
                    go_ahead(session, id.as_ref().ok_or(Problem::Server)?).await?;
                    line = text;
                }
            },
        }
    }
    match id {
        None => Ok(session.run_command(&line).await.map_err(problem)?),
        Some(id) => {
            session.run_command_untagged(&line).await.map_err(problem)?;
            Ok(id)
        }
    }
}

/// What was typed, as search text: no control character, so long at most.
fn typed(query: &str) -> String {
    let clean: String = query.chars().map(|c| if c.is_control() { ' ' } else { c }).take(QUERY_CHARS).collect();
    clean.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `UID SEARCH` for what the user typed: Gmail's own search syntax as one string, else every word
/// in the text. Never more than strings of the user's (`Piece::Text`) beside fixed syntax.
fn search_pieces(query: &str, gmail: bool) -> Vec<Piece> {
    let query = typed(query);
    let mut pieces = vec![Piece::Syntax("UID SEARCH ".to_string())];
    if !query.is_ascii() {
        pieces.push(Piece::Syntax("CHARSET UTF-8 ".to_string()));
    }
    if gmail {
        pieces.push(Piece::Syntax("X-GM-RAW ".to_string()));
        pieces.push(Piece::Text(query));
    } else {
        for (at, word) in query.split(' ').take(QUERY_WORDS).enumerate() {
            pieces.push(Piece::Syntax(if at == 0 { "TEXT ".to_string() } else { " TEXT ".to_string() }));
            pieces.push(Piece::Text(word.to_string()));
        }
    }
    pieces
}

async fn search_ids(session: &mut Session, pieces: Vec<Piece>, nonsync: bool) -> Result<Vec<u32>, Problem> {
    let id = send(session, pieces, nonsync).await?;
    let mut found: Vec<u32> = Vec::new();
    until_done(session, &id, |said| {
        if let Said::Search(ids) = said {
            found.extend(ids);
        }
    })
    .await?;
    found.sort_unstable_by(|a, b| b.cmp(a));
    found.dedup();
    Ok(found)
}

async fn select(session: &mut Session, path: &str) -> Result<async_imap::types::Mailbox, Problem> {
    session.select(plain(path)?).await.map_err(problem)
}

/// Whether a folder selected now is still the mailbox ids read under `validity` name (0: a
/// validity not known, taken as it is).
fn same_mailbox(validity: u32, selected: Option<u32>) -> bool {
    validity == 0 || selected == Some(validity)
}

/// Selects a folder to act on messages by UIDs read under `validity`. A folder whose UIDVALIDITY
/// changed since is a mailbox made anew, its old UIDs naming other messages: nothing is done, the
/// message is `NotFound` and `reset` says why.
async fn select_as(session: &mut Session, path: &str, validity: u32, reset: &Cell<bool>) -> Result<async_imap::types::Mailbox, Problem> {
    let selected = select(session, path).await?;
    if !same_mailbox(validity, selected.uid_validity) {
        reset.set(true);
        return Err(Problem::NotFound);
    }
    Ok(selected)
}

/// Reads the list entries of messages (by sequence numbers or UIDs), then their snippets, one
/// FETCH for each section the snippets are in.
async fn read_headers(session: &mut Session, set: &str, by_uid: bool) -> Result<Vec<Header>, Problem> {
    Ok(read_headers_low(session, set, by_uid).await?.0)
}

/// `read_headers`, and the lowest UID the FETCH named, `\Deleted` ones too: where a page below
/// them goes on from.
async fn read_headers_low(session: &mut Session, set: &str, by_uid: bool) -> Result<(Vec<Header>, Option<u32>), Problem> {
    let query = format!("(UID FLAGS INTERNALDATE RFC822.SIZE BODYSTRUCTURE BODY.PEEK[HEADER.FIELDS ({HEADER_FIELDS})])");
    let mut items: Vec<Fetched> = Vec::new();
    {
        let stream = if by_uid { session.uid_fetch(set, &query).await.map_err(problem)?.boxed() } else { session.fetch(set, &query).await.map_err(problem)?.boxed() };
        let mut stream = stream;
        while let Some(fetch) = stream.next().await {
            if let Some(item) = fetched(&fetch.map_err(problem)?) {
                items.push(item);
            }
        }
    }
    // One FETCH per section the snippets are in (`1` for most messages, `1.1` for the rest).
    let mut sections: BTreeMap<Vec<u32>, BTreeMap<u32, &TextPart>> = BTreeMap::new();
    for item in &items {
        if let Some(part) = item.shape.plain.as_ref().or(item.shape.html.as_ref()) {
            sections.entry(part.path.clone()).or_default().insert(item.uid, part);
        }
    }
    let mut snippets: BTreeMap<u32, String> = BTreeMap::new();
    for (path, parts) in sections {
        let section = path.iter().map(u32::to_string).collect::<Vec<_>>().join(".");
        let uids: Vec<u32> = parts.keys().copied().collect();
        let mut stream = session.uid_fetch(uid_set(&uids), format!("(UID BODY.PEEK[{section}]<0.{SNIPPET_BYTES}>)")).await.map_err(problem)?;
        let wanted = SectionPath::Part(path.clone(), None);
        while let Some(fetch) = stream.next().await {
            let fetch = fetch.map_err(problem)?;
            if let (Some(uid), Some(bytes)) = (fetch.uid, fetch.section(&wanted)) {
                if let Some(part) = parts.get(&uid) {
                    snippets.insert(uid, snippet_of(bytes, part));
                }
            }
        }
    }
    let low = items.iter().map(|item| item.uid).min();
    let parser = MessageParser::new();
    let mut headers: Vec<Header> = items
        .iter()
        .filter(|item| !item.deleted)
        .map(|item| {
            let snippet = snippets.remove(&item.uid).unwrap_or_default();
            match parser.parse_headers(&item.head) {
                Some(message) => header_of(&message, item, item.shape.attachments, snippet),
                None => header_of(&mail_parser::Message::default(), item, item.shape.attachments, snippet),
            }
        })
        .collect();
    headers.sort_unstable_by_key(|header| std::cmp::Reverse(header.uid));
    Ok((headers, low))
}

/// The newest `newest` messages of the selected folder that holds `exists`.
async fn newest_headers(session: &mut Session, exists: u32, newest: usize) -> Result<Vec<Header>, Problem> {
    if exists == 0 || newest == 0 {
        return Ok(Vec::new());
    }
    let first = exists.saturating_sub(newest.min(u32::MAX as usize) as u32 - 1).max(1);
    read_headers(session, &format!("{first}:{exists}"), false).await
}

/// How many messages a Message-ID search may name before the rest are left unread.
const FIND_MOST: usize = 20;
/// The batches of `FIND_MOST` read at most: a Message-ID held by more messages than these is
/// taken as not found.
const FIND_BATCHES: usize = 10;

/// Of the messages a Message-ID search found, the newest whose Message-ID is that very id.
fn exact_uid<'a>(id: &str, found: impl Iterator<Item = (u32, Option<&'a str>)>) -> Option<u32> {
    found.filter(|(_, message_id)| message_id.is_some_and(|message_id| bare_id(message_id) == bare_id(id))).map(|(uid, _)| uid).max()
}

/// The `count` messages just below `floor` (a UID) of the selected folder, newest first, the
/// lowest UID they reached (`\Deleted` ones too, which no list shows: the next page goes on below
/// it) and whether they reach its first message. The floor's own sequence number makes them a
/// range; a floor gone meanwhile has the UIDs below it searched instead.
async fn read_older(session: &mut Session, floor: u32, count: usize, nonsync: bool) -> Result<Below, Problem> {
    let count = count.min(u32::MAX as usize) as u32;
    if floor <= 1 || count == 0 {
        return Ok(Below { headers: Vec::new(), floor, done: true });
    }
    let mut seq = None;
    {
        let mut stream = session.uid_fetch(floor.to_string(), "(UID)").await.map_err(problem)?;
        while let Some(fetch) = stream.next().await {
            let fetch = fetch.map_err(problem)?;
            if fetch.uid == Some(floor) {
                seq = Some(fetch.message);
            }
        }
    }
    if let Some(seq) = seq {
        if seq <= 1 {
            return Ok(Below { headers: Vec::new(), floor, done: true });
        }
        let first = seq.saturating_sub(count).max(1);
        let (mut headers, low) = read_headers_low(session, &format!("{first}:{}", seq - 1), false).await?;
        headers.retain(|header| header.uid < floor);
        return Ok(Below { headers, floor: low.unwrap_or(floor).min(floor), done: first == 1 });
    }
    let found = search_ids(session, vec![Piece::Syntax(format!("UID SEARCH UID 1:{}", floor - 1))], nonsync).await?;
    let done = found.len() <= count as usize;
    let take: HashSet<u32> = found.into_iter().filter(|uid| *uid < floor).take(count as usize).collect();
    if take.is_empty() {
        return Ok(Below { headers: Vec::new(), floor, done: true });
    }
    let mut uids: Vec<u32> = take.iter().copied().collect();
    uids.sort_unstable();
    let mut headers = read_headers(session, &uid_set(&uids), true).await?;
    headers.retain(|header| take.contains(&header.uid));
    Ok(Below { headers, floor: uids[0].min(floor), done })
}

/// A page read below a list: its messages, the UID the next one goes on below, and whether none
/// is left.
pub struct Below {
    pub headers: Vec<Header>,
    pub floor: u32,
    pub done: bool,
}

async fn status_of(session: &mut Session, path: &str) -> Result<(u32, u32), Problem> {
    let status = session.status(plain(path)?, "(MESSAGES UNSEEN)").await.map_err(problem)?;
    Ok((status.unseen.unwrap_or(0), status.exists))
}

async fn read_page(session: &mut Session, path: &str, newest: usize) -> Result<Page, Problem> {
    let unseen = status_of(session, path).await.ok().map(|(unseen, _)| unseen);
    let selected = select(session, path).await?;
    let headers = newest_headers(session, selected.exists, newest).await?;
    Ok(Page { uid_validity: selected.uid_validity.unwrap_or(0), uid_next: selected.uid_next, exists: selected.exists, unseen, headers })
}

async fn read_since(session: &mut Session, path: &str, uid_validity: u32, after: u32) -> Result<Page, Problem> {
    let unseen = status_of(session, path).await.ok().map(|(unseen, _)| unseen);
    let selected = select(session, path).await?;
    let validity = selected.uid_validity.unwrap_or(0);
    let headers = if validity != uid_validity {
        newest_headers(session, selected.exists, PAGE_AFTER_RESET).await?
    } else if selected.uid_next.is_some_and(|next| next <= after.saturating_add(1)) || selected.exists == 0 {
        Vec::new()
    } else {
        // `n:*` names the last message even when its UID is below n: those are filtered out.
        let mut headers = read_headers(session, &format!("{}:*", after.saturating_add(1)), true).await?;
        headers.retain(|header| header.uid > after);
        headers
    };
    Ok(Page { uid_validity: validity, uid_next: selected.uid_next, exists: selected.exists, unseen, headers })
}

/// One message's whole bytes and what its FETCH says of it, while the folder is the one its UID
/// was read in (`select_as`).
async fn whole(session: &mut Session, path: &str, validity: u32, uid: u32, reset: &Cell<bool>) -> Result<(Fetched, Vec<u8>), Problem> {
    select_as(session, path, validity, reset).await?;
    let mut stream = session.uid_fetch(uid.to_string(), "(UID FLAGS INTERNALDATE RFC822.SIZE BODY.PEEK[])").await.map_err(problem)?;
    let mut found = None;
    while let Some(fetch) = stream.next().await {
        let fetch = fetch.map_err(problem)?;
        if fetch.uid == Some(uid) {
            let bytes = fetch.body().map(<[u8]>::to_vec);
            found = fetched(&fetch).zip(bytes);
        }
    }
    found.ok_or(Problem::NotFound)
}

/// The command that expunges the given UIDs and nothing else: `UID EXPUNGE` (UIDPLUS). Without
/// UIDPLUS there is none: a bare EXPUNGE would take every `\Deleted` message of the folder with
/// it, those another client flagged too, so the messages are left flagged (no list shows them).
fn expunge_command(set: &str, uidplus: bool) -> Option<String> {
    (uidplus && !set.is_empty()).then(|| format!("UID EXPUNGE {set}"))
}

async fn expunge(session: &mut Session, set: &str, uidplus: bool) -> Result<(), Problem> {
    match expunge_command(set, uidplus) {
        Some(command) => session.run_command_and_check_ok(command).await.map_err(problem),
        None => Ok(()),
    }
}

async fn append_to(session: &mut Session, path: &str, message: &[u8], draft: bool, caps: Caps) -> Result<Option<(u32, u32)>, Problem> {
    if caps.append_limit.is_some_and(|limit| message.len() as u64 > limit) {
        return Err(Problem::TooBig);
    }
    let flags = if draft { "(\\Seen \\Draft)" } else { "(\\Seen)" };
    let id = session.run_command(format!("APPEND {} {flags} {{{}}}", mailbox(path)?, message.len())).await.map_err(problem)?;
    go_ahead(session, &id).await?;
    let stream = session.get_mut();
    stream.write_all(message).await.map_err(|error| io_problem(&error))?;
    stream.write_all(b"\r\n").await.map_err(|error| io_problem(&error))?;
    stream.flush().await.map_err(|error| io_problem(&error))?;
    until_done(session, &id, |_| {}).await
}

/// Whether a response says the selected folder changed; `exists` follows its count.
fn changed(said: &Said, exists: &mut u32) -> bool {
    match said {
        Said::Exists(count) => std::mem::replace(exists, *count) != *count,
        Said::Expunged => {
            *exists = exists.saturating_sub(1);
            true
        }
        Said::Touched => true,
        _ => false,
    }
}

enum Round {
    Ended(Change),
    Again,
}

/// Whether a folder selected to wait on moved past what the caller last read of it: another
/// UIDVALIDITY (a mailbox made anew), or a UIDNEXT above the one it knew (mail came in between).
fn moved_on(validity: Option<u32>, next: Option<u32>, known_validity: u32, known_next: Option<u32>) -> bool {
    let renewed = known_validity != 0 && validity.is_some_and(|validity| validity != known_validity);
    let came = matches!((next, known_next), (Some(next), Some(known)) if next > known);
    renewed || came
}

async fn idle_on(session: &mut Session, path: &str, most: Duration, stop: &AtomicBool, idle: bool, known_validity: u32, known_next: Option<u32>) -> Result<Change, Problem> {
    let selected = select(session, path).await?;
    // What came between the caller's last read and this SELECT is no wait's: it is read now.
    if moved_on(selected.uid_validity, selected.uid_next, known_validity, known_next) {
        return Ok(Change::Changed);
    }
    let mut exists = selected.exists;
    while session.unsolicited_responses.try_recv().is_ok() {}
    let until = Instant::now() + most;
    if !idle {
        let mut poll_at = Instant::now() + POLL_EVERY;
        loop {
            if stop.load(Ordering::Relaxed) {
                return Ok(Change::Stopped);
            }
            let now = Instant::now();
            if now >= until {
                return Ok(Change::Timeout);
            }
            if now >= poll_at {
                let id = session.run_command("NOOP").await.map_err(problem)?;
                let mut moved = false;
                until_done(session, &id, |said| moved |= changed(&said, &mut exists)).await?;
                if moved {
                    return Ok(Change::Changed);
                }
                poll_at = Instant::now() + POLL_EVERY;
            }
            tokio::time::sleep(TICK).await;
        }
    }
    loop {
        let round_until = until.min(Instant::now() + IDLE_ROUND);
        let id = session.run_command("IDLE").await.map_err(problem)?;
        let mut moved = false;
        loop {
            match next(session).await? {
                Said::Continue => break,
                Said::Done { tag, .. } if tag == id => return Err(Problem::Server),
                Said::Bye => return Err(Problem::Offline),
                said => moved |= changed(&said, &mut exists),
            }
        }
        session.get_mut().wait(true);
        let mut ticked = SystemTime::now();
        let round = loop {
            let now = SystemTime::now();
            if now.duration_since(ticked).is_ok_and(|gap| gap >= SLEPT) {
                return Err(Problem::Offline);
            }
            ticked = now;
            if moved {
                break Round::Ended(Change::Changed);
            }
            if stop.load(Ordering::Relaxed) {
                break Round::Ended(Change::Stopped);
            }
            if Instant::now() >= round_until {
                break if round_until >= until { Round::Ended(Change::Timeout) } else { Round::Again };
            }
            // A wait cut by the tick leaves what was read in the stream's buffer.
            match tokio::time::timeout(TICK, session.read_response()).await {
                Err(_) => {}
                Ok(Ok(Some(response))) => match said(response.parsed()) {
                    Said::Bye => return Err(Problem::Offline),
                    said => moved |= changed(&said, &mut exists),
                },
                Ok(Ok(None)) => return Err(Problem::Offline),
                Ok(Err(error)) => return Err(io_problem(&error)),
            }
        };
        session.get_mut().wait(false);
        session.run_command_untagged("DONE").await.map_err(problem)?;
        until_done(session, &id, |said| moved |= changed(&said, &mut exists)).await?;
        match round {
            Round::Ended(Change::Stopped) => return Ok(Change::Stopped),
            _ if moved => return Ok(Change::Changed),
            Round::Ended(change) => return Ok(change),
            Round::Again => {}
        }
    }
}

impl Imap {
    /// Runs one step on the session. A session the network failed under is let go: what it would
    /// read next is unknown.
    fn call<T, F, Fut>(&mut self, work: F) -> Result<T, Problem>
    where
        F: FnOnce(Session) -> Fut,
        Fut: Future<Output = (Session, Result<T, Problem>)>,
    {
        let session = self.session.take().ok_or(Problem::Offline)?;
        let (session, result) = self.runtime.block_on(work(session));
        if !matches!(result, Err(Problem::Offline | Problem::Timeout | Problem::Tls)) {
            self.session = Some(session);
        }
        result
    }

    /// Connects, secures and logs in, each step within `timeout`.
    pub fn connect(server: &Server, auth: &Auth, timeout: Duration) -> Result<Imap, Problem> {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_io().enable_time().build().map_err(|_| Problem::Server)?;
        let (session, caps) = runtime.block_on(async {
            let client = open(server, timeout).await?;
            let mut session = login(client, auth).await?;
            let caps = caps_of(&mut session).await?;
            Ok::<_, Problem>((session, caps))
        })?;
        Ok(Imap { runtime, session: Some(session), caps, reset: None })
    }

    /// The server is Gmail's (X-GM-EXT-1): search takes X-GM-RAW, archive is a move to `\All`.
    pub fn gmail(&self) -> bool {
        self.caps.gmail
    }

    /// Every folder, roles worked out (special-use, Gmail's names, INBOX), in the server's order.
    pub fn folders(&mut self) -> Result<Vec<Folder>, Problem> {
        let names = self.call(|mut session| async move {
            let result = async {
                let mut names: Vec<(String, Option<String>, Vec<NameAttribute<'static>>)> = Vec::new();
                let mut stream = session.list(Some(""), Some("*")).await.map_err(problem)?;
                while let Some(name) = stream.next().await {
                    let name = name.map_err(problem)?;
                    let attributes = name.attributes().iter().map(|attribute| attribute.clone().into_owned()).collect();
                    names.push((name.name().to_string(), name.delimiter().map(String::from), attributes));
                }
                Ok(names)
            }
            .await;
            (session, result)
        })?;
        let mut folders: Vec<Folder> = names
            .iter()
            .map(|(path, delimiter, attributes)| {
                let segments: Vec<&str> = match delimiter.as_deref().filter(|delimiter| !delimiter.is_empty()) {
                    Some(delimiter) => path.split(delimiter).collect(),
                    None => vec![path.as_str()],
                };
                let selectable = !attributes.iter().any(|attribute| matches!(attribute, NameAttribute::NoSelect) || matches!(attribute, NameAttribute::Extension(name) if name.eq_ignore_ascii_case("\\NonExistent")));
                let role = if path.eq_ignore_ascii_case("INBOX") { Some(Role::Inbox) } else { attributes.iter().find_map(role_by_attribute) };
                Folder { path: path.clone(), name: decode_utf7(segments.last().copied().unwrap_or(path)), role, depth: segments.len().saturating_sub(1), selectable }
            })
            .collect();
        roles_by_name(&mut folders, self.gmail());
        Ok(folders)
    }

    /// A folder's unseen and total counts (STATUS), without selecting it.
    pub fn status(&mut self, path: &str) -> Result<(u32, u32), Problem> {
        self.call(|mut session| async move {
            let result = status_of(&mut session, path).await;
            (session, result)
        })
    }

    /// The `newest` latest messages of a folder (by UID), newest first.
    pub fn page(&mut self, path: &str, newest: usize) -> Result<Page, Problem> {
        self.call(|mut session| async move {
            let result = read_page(&mut session, path, newest).await;
            (session, result)
        })
    }

    /// The messages that came after `after` (a UID) while `uid_validity` holds; a changed validity
    /// gives the newest 200 instead, with the new validity in the page.
    pub fn since(&mut self, path: &str, uid_validity: u32, after: u32) -> Result<Page, Problem> {
        self.call(|mut session| async move {
            let result = read_since(&mut session, path, uid_validity, after).await;
            (session, result)
        })
    }

    /// The `count` messages below `floor` (a UID read under `validity`), newest first, where the
    /// next page goes on and whether nothing is left below them: a list's next page, as the user
    /// came to its end.
    pub fn older(&mut self, path: &str, validity: u32, floor: u32, count: usize) -> Result<Below, Problem> {
        let nonsync = self.caps.nonsync;
        let reset = Cell::new(false);
        let came = self.call(|mut session| {
            let reset = &reset;
            async move {
                let result = async {
                    select_as(&mut session, path, validity, reset).await?;
                    read_older(&mut session, floor, count, nonsync).await
                }
                .await;
                (session, result)
            }
        });
        self.note_reset(path, &reset);
        came
    }

    /// The messages whose UIDs lie from `low` to `high` (read under `validity`), newest first: what
    /// came between a list's older messages and its newest page while it was held. None when more
    /// than `most` lie there: nothing of them is read.
    pub fn between(&mut self, path: &str, validity: u32, low: u32, high: u32, most: usize) -> Result<Option<Vec<Header>>, Problem> {
        if low == 0 || high < low {
            return Ok(Some(Vec::new()));
        }
        let nonsync = self.caps.nonsync;
        let reset = Cell::new(false);
        let came = self.call(|mut session| {
            let reset = &reset;
            async move {
                let result = async {
                    select_as(&mut session, path, validity, reset).await?;
                    let found = search_ids(&mut session, vec![Piece::Syntax(format!("UID SEARCH UID {low}:{high}"))], nonsync).await?;
                    let mut uids: Vec<u32> = found.into_iter().filter(|uid| (low..=high).contains(uid)).collect();
                    if uids.len() > most {
                        return Ok(None);
                    }
                    if uids.is_empty() {
                        return Ok(Some(Vec::new()));
                    }
                    uids.sort_unstable();
                    let mut headers = read_headers(&mut session, &uid_set(&uids), true).await?;
                    headers.retain(|header| (low..=high).contains(&header.uid));
                    Ok(Some(headers))
                }
                .await;
                (session, result)
            }
        });
        self.note_reset(path, &reset);
        came
    }

    /// The folder a call found made anew (its UIDVALIDITY changed under the ids it was given), once:
    /// what is held of it names other messages now.
    pub fn take_reset(&mut self) -> Option<String> {
        self.reset.take()
    }

    fn note_reset(&mut self, path: &str, reset: &Cell<bool>) {
        if reset.get() {
            self.reset = Some(path.to_string());
        }
    }

    /// The headers of the given UIDs (a search's results) read under `validity`, newest first.
    pub fn headers(&mut self, path: &str, validity: u32, uids: &[u32]) -> Result<Vec<Header>, Problem> {
        let set = uid_set(uids);
        if set.is_empty() {
            return Ok(Vec::new());
        }
        let reset = Cell::new(false);
        let came = self.call(|mut session| {
            let reset = &reset;
            async move {
                let result = async {
                    select_as(&mut session, path, validity, reset).await?;
                    let mut headers = read_headers(&mut session, &set, true).await?;
                    headers.retain(|header| uids.contains(&header.uid));
                    Ok(headers)
                }
                .await;
                (session, result)
            }
        });
        self.note_reset(path, &reset);
        came
    }

    /// A message's whole bytes, its UID read under `validity`.
    fn whole_of(&mut self, path: &str, validity: u32, uid: u32) -> Result<(Fetched, Vec<u8>), Problem> {
        let reset = Cell::new(false);
        let came = self.call(|mut session| {
            let reset = &reset;
            async move {
                let result = whole(&mut session, path, validity, uid, reset).await;
                (session, result)
            }
        });
        self.note_reset(path, &reset);
        came
    }

    /// A message opened (BODY.PEEK: opening doesn't set `\Seen` by itself; `mark` does).
    pub fn body(&mut self, path: &str, validity: u32, uid: u32) -> Result<Body, Problem> {
        let (item, raw) = self.whole_of(path, validity, uid)?;
        body_of(&raw, &item)
    }

    /// The whole message as the server has it (RFC 822 bytes), for a draft opened again.
    pub fn raw(&mut self, path: &str, validity: u32, uid: u32) -> Result<Vec<u8>, Problem> {
        Ok(self.whole_of(path, validity, uid)?.1)
    }

    /// One attachment's bytes, decoded.
    pub fn attachment(&mut self, path: &str, validity: u32, uid: u32, index: usize) -> Result<(Part, Vec<u8>), Problem> {
        let raw = self.raw(path, validity, uid)?;
        let message = MessageParser::new().parse(&raw).ok_or(Problem::Server)?;
        files_of(&message).into_iter().nth(index).ok_or(Problem::NotFound)
    }

    /// Every attachment of a message, its bytes decoded, from one read of it (a forward's).
    pub fn attachments(&mut self, path: &str, validity: u32, uid: u32) -> Result<Vec<(Part, Vec<u8>)>, Problem> {
        let raw = self.raw(path, validity, uid)?;
        let message = MessageParser::new().parse(&raw).ok_or(Problem::Server)?;
        Ok(files_of(&message))
    }

    pub fn mark(&mut self, path: &str, validity: u32, uids: &[u32], flag: Flag, on: bool) -> Result<(), Problem> {
        let set = uid_set(uids);
        if set.is_empty() {
            return Ok(());
        }
        let flag = match flag {
            Flag::Seen => "\\Seen",
            Flag::Flagged => "\\Flagged",
            Flag::Answered => "\\Answered",
        };
        let sign = if on { '+' } else { '-' };
        let reset = Cell::new(false);
        let came = self.call(|mut session| {
            let reset = &reset;
            async move {
                let result = async {
                    select_as(&mut session, path, validity, reset).await?;
                    session.run_command_and_check_ok(format!("UID STORE {set} {sign}FLAGS.SILENT ({flag})")).await.map_err(problem)
                }
                .await;
                (session, result)
            }
        });
        self.note_reset(path, &reset);
        came
    }

    /// Moves messages to another folder: MOVE, else COPY and `\Deleted` (expunged by UID where
    /// the server has UIDPLUS, else left flagged). Not safe to run twice without MOVE: a COPY
    /// again is a second copy.
    pub fn move_to(&mut self, path: &str, validity: u32, uids: &[u32], to: &str) -> Result<(), Problem> {
        let set = uid_set(uids);
        if set.is_empty() {
            return Ok(());
        }
        let caps = self.caps;
        let target = mailbox(to)?;
        let reset = Cell::new(false);
        let came = self.call(|mut session| {
            let reset = &reset;
            async move {
                let result = async {
                    select_as(&mut session, path, validity, reset).await?;
                    if caps.moves {
                        return session.run_command_and_check_ok(format!("UID MOVE {set} {target}")).await.map_err(problem);
                    }
                    session.run_command_and_check_ok(format!("UID COPY {set} {target}")).await.map_err(problem)?;
                    session.run_command_and_check_ok(format!("UID STORE {set} +FLAGS.SILENT (\\Deleted)")).await.map_err(problem)?;
                    expunge(&mut session, &set, caps.uidplus).await
                }
                .await;
                (session, result)
            }
        });
        self.note_reset(path, &reset);
        came
    }

    /// Appends a message to a folder with `\Seen` (and `\Draft`); the folder's UIDVALIDITY and the
    /// message's UID when the server says (UIDPLUS). Not safe to run twice: a second APPEND is a
    /// second message (the core looks for it by its Message-ID first, `Core::mail_append`).
    pub fn append(&mut self, path: &str, message: &[u8], draft: bool) -> Result<Option<(u32, u32)>, Problem> {
        let caps = self.caps;
        self.call(|mut session| async move {
            let result = append_to(&mut session, path, message, draft, caps).await;
            (session, result)
        })
    }

    /// Deletes messages (`\Deleted`, then UID EXPUNGE where the server has UIDPLUS, else left
    /// flagged): for a draft replaced or sent only.
    pub fn delete(&mut self, path: &str, validity: u32, uids: &[u32]) -> Result<(), Problem> {
        let set = uid_set(uids);
        if set.is_empty() {
            return Ok(());
        }
        let uidplus = self.caps.uidplus;
        let reset = Cell::new(false);
        let came = self.call(|mut session| {
            let reset = &reset;
            async move {
                let result = async {
                    select_as(&mut session, path, validity, reset).await?;
                    session.run_command_and_check_ok(format!("UID STORE {set} +FLAGS.SILENT (\\Deleted)")).await.map_err(problem)?;
                    expunge(&mut session, &set, uidplus).await
                }
                .await;
                (session, result)
            }
        });
        self.note_reset(path, &reset);
        came
    }

    /// The folder's UIDVALIDITY and the UIDs that match what the user typed, newest first, at most
    /// 200: X-GM-RAW on Gmail, else `TEXT` (each word ANDed).
    pub fn search(&mut self, path: &str, query: &str) -> Result<(u32, Vec<u32>), Problem> {
        if typed(query).is_empty() {
            return Ok((0, Vec::new()));
        }
        let caps = self.caps;
        let pieces = search_pieces(query, caps.gmail);
        let (validity, mut found) = self.call(|mut session| async move {
            let result = async {
                let selected = select(&mut session, path).await?;
                Ok((selected.uid_validity.unwrap_or(0), search_ids(&mut session, pieces, caps.nonsync).await?))
            }
            .await;
            (session, result)
        })?;
        found.truncate(SEARCH_MOST);
        Ok((validity, found))
    }

    /// The folder's UIDVALIDITY and the UID of the message with this Message-ID in it.
    pub fn find(&mut self, path: &str, message_id: &str) -> Result<Option<(u32, u32)>, Problem> {
        let id = bare_id(message_id).to_string();
        if id.is_empty() || id.len() > 998 || id.chars().any(|c| c.is_control() || c.is_whitespace()) {
            return Ok(None);
        }
        let caps = self.caps;
        let wanted = id.clone();
        let mut pieces = vec![Piece::Syntax("UID SEARCH ".to_string())];
        if !id.is_ascii() {
            pieces.push(Piece::Syntax("CHARSET UTF-8 ".to_string()));
        }
        if caps.gmail {
            pieces.push(Piece::Syntax("X-GM-RAW ".to_string()));
            pieces.push(Piece::Text(format!("rfc822msgid:{id}")));
        } else {
            pieces.push(Piece::Syntax("HEADER Message-ID ".to_string()));
            pieces.push(Piece::Text(id));
        }
        let (validity, found) = self.call(|mut session| async move {
            let result = async {
                let selected = select(&mut session, path).await?;
                let found = search_ids(&mut session, pieces, caps.nonsync).await?;
                // A HEADER search matches any Message-ID that holds the id: those found are read,
                // the newest first and a batch at a time, and only the very id is taken.
                let mut uids: Vec<u32> = found.into_iter().collect();
                uids.sort_unstable_by(|a, b| b.cmp(a));
                let mut exact = None;
                for batch in uids.chunks(FIND_MOST).take(FIND_BATCHES) {
                    let mut batch = batch.to_vec();
                    batch.sort_unstable();
                    let headers = read_headers(&mut session, &uid_set(&batch), true).await?;
                    exact = exact_uid(&wanted, headers.iter().map(|header| (header.uid, header.message_id.as_deref())));
                    if exact.is_some() {
                        break;
                    }
                }
                Ok((selected.uid_validity.unwrap_or(0), exact))
            }
            .await;
            (session, result)
        })?;
        Ok(found.map(|uid| (validity, uid)))
    }

    /// The folder's UIDVALIDITY and the UIDs of its unread or its flagged messages, newest first:
    /// fixed syntax alone, nothing typed.
    pub fn seek(&mut self, path: &str, seek: Seek) -> Result<(u32, Vec<u32>), Problem> {
        let caps = self.caps;
        let pieces = vec![Piece::Syntax(match seek {
            Seek::Unseen => "UID SEARCH UNSEEN".to_string(),
            Seek::Flagged => "UID SEARCH FLAGGED".to_string(),
        })];
        self.call(|mut session| async move {
            let result = async {
                let selected = select(&mut session, path).await?;
                Ok((selected.uid_validity.unwrap_or(0), search_ids(&mut session, pieces, caps.nonsync).await?))
            }
            .await;
            (session, result)
        })
    }

    /// Copies messages to another folder and leaves them where they are: Gmail's way to put a
    /// label back (a message of `\All` given the Inbox again), where a MOVE out of `\All` would
    /// trash it.
    pub fn copy_to(&mut self, path: &str, validity: u32, uids: &[u32], to: &str) -> Result<(), Problem> {
        let set = uid_set(uids);
        if set.is_empty() {
            return Ok(());
        }
        let target = mailbox(to)?;
        let reset = Cell::new(false);
        let came = self.call(|mut session| {
            let reset = &reset;
            async move {
                let result = async {
                    select_as(&mut session, path, validity, reset).await?;
                    session.run_command_and_check_ok(format!("UID COPY {set} {target}")).await.map_err(problem)
                }
                .await;
                (session, result)
            }
        });
        self.note_reset(path, &reset);
        came
    }

    /// Waits on a folder (IDLE, else NOOP polls every 60 s) until it changes, `most` passes, or
    /// `stop` is set (seen within 30 s). `known_validity` and `known_next` are the UIDVALIDITY
    /// and UIDNEXT the caller last read (0 and none: not known): a folder already past them when
    /// it is selected has `Changed` at once, so that mail that came in between is never waited on.
    pub fn idle(&mut self, path: &str, most: Duration, stop: &AtomicBool, known_validity: u32, known_next: Option<u32>) -> Result<Change, Problem> {
        let idle = self.caps.idle;
        self.call(|mut session| async move {
            let result = idle_on(&mut session, path, most, stop, idle, known_validity, known_next).await;
            if result.is_err() {
                session.get_mut().wait(false);
            }
            (session, result)
        })
    }

    pub fn logout(mut self) {
        if let Some(mut session) = self.session.take() {
            self.runtime.block_on(async {
                let _ = tokio::time::timeout(Duration::from_secs(2), session.logout()).await;
            });
        }
    }
}

/// Logs in from `POSTA_TEST_HOST`, `POSTA_TEST_USER` and `POSTA_TEST_PASS` (993, TLS) and reads the
/// folders and a page of INBOX, printing counts only. Run by hand:
/// `cargo test --lib mail::imap::tests::live_imap -- --ignored --nocapture`.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_undo_takes_only_the_very_message_id() {
        let found = [(9, Some("otherabc@example.com")), (5, Some("abc@example.com")), (7, None)];
        assert_eq!(exact_uid("<abc@example.com>", found.into_iter()), Some(5));
        assert_eq!(exact_uid("abc@example.com", [(9, Some("<otherabc@example.com>"))].into_iter()), None);
        assert_eq!(exact_uid("abc@example.com", [(3, Some("abc@example.com")), (8, Some("abc@example.com"))].into_iter()), Some(8));
    }

    #[test]
    #[ignore]
    fn live_imap() {
        let var = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"));
        let server = Server { host: var("POSTA_TEST_HOST"), port: 993, security: Security::Tls };
        let auth = Auth::Password { user: var("POSTA_TEST_USER"), password: var("POSTA_TEST_PASS") };
        let mut imap = Imap::connect(&server, &auth, Duration::from_secs(20)).expect("connect and log in");
        let folders = imap.folders().expect("folders");
        let roles: Vec<String> = folders.iter().filter_map(|folder| folder.role.map(|role| format!("{role:?}"))).collect();
        println!("{} folders, roles {roles:?}, idle {}, gmail {}", folders.len(), imap.caps.idle, imap.gmail());
        let page = imap.page("INBOX", 20).expect("page");
        let snippets = page.headers.iter().filter(|header| !header.snippet.is_empty()).count();
        println!("INBOX: {} messages, {:?} unseen, {} read, {snippets} with a snippet", page.exists, page.unseen, page.headers.len());
        if let Some(newest) = page.headers.first() {
            let body = imap.body("INBOX", page.uid_validity, newest.uid).expect("body");
            println!("newest: text {}, html {}, {} attachments", body.text.is_some(), body.html.is_some(), body.attachments.len());
        }
        let since = imap.since("INBOX", page.uid_validity, page.headers.first().map_or(0, |header| header.uid)).expect("since");
        println!("since the newest: {}", since.headers.len());
        imap.logout();
    }

    /// A login the server turns down for now is tried again; a refused password stops the account.
    /// The texts are async-imap's, a code it doesn't know left in the words.
    #[test]
    fn only_a_refusal_for_now_is_tried_again() {
        for text in [
            r#"code: None, info: Some("[UNAVAILABLE] Temporary authentication failure.")"#,
            r#"code: None, info: Some("[INUSE] Mailbox in use")"#,
            r#"code: None, info: Some("[LIMIT] Maximum number of connections")"#,
            r#"code: Some(Alert), info: Some("Too many simultaneous connections. (Failure)")"#,
        ] {
            assert!(refused_for_now(text), "{text}");
        }
        for text in [
            r#"code: None, info: Some("[AUTHENTICATIONFAILED] Invalid credentials (Failure)")"#,
            r#"code: None, info: Some("[AUTHENTICATIONFAILED] Too many failed connections")"#,
            r#"code: Some(Alert), info: Some("Application-specific password required")"#,
            r#"code: None, info: Some("LOGIN failed.")"#,
            "code: None, info: None",
        ] {
            assert!(!refused_for_now(text), "{text}");
        }
    }

    /// Gmail's "Archive" is a label of the user's: a role by its name would send mail there.
    #[test]
    fn a_gmail_label_takes_no_role_by_its_name() {
        let folders = || vec![Folder { path: "Arşiv".into(), name: "Arşiv".into(), role: None, depth: 0, selectable: true }];
        let (mut gmail, mut other) = (folders(), folders());
        roles_by_name(&mut gmail, true);
        roles_by_name(&mut other, false);
        assert_eq!((gmail[0].role, other[0].role), (None, Some(Role::Archive)));
    }

    /// Without UIDPLUS nothing is expunged: a bare EXPUNGE would take every `\Deleted` message of
    /// the folder, those another client flagged too, for good. With it, only the UIDs named.
    #[test]
    fn no_bare_expunge_without_uidplus() {
        assert_eq!(expunge_command("4:7,9", false), None);
        assert_eq!(expunge_command("4:7,9", true).as_deref(), Some("UID EXPUNGE 4:7,9"));
        assert_eq!(expunge_command("", true), None, "no set, no command");
    }
}
