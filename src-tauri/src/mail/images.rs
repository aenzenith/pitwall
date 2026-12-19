//! Remote pictures a message's HTML names, fetched only when the user asks (`docs/MAIL.md` §1).

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, ToSocketAddrs};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use base64::Engine;
use regex::Regex;
use ureq::unversioned::resolver::{ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};

use super::{agent_config, bare_id, http_problem, unescape, Inline, Problem};

/// The most pictures one message gets fetched.
const MOST: usize = 30;
/// The most one picture may weigh.
const BYTES_MOST: u64 = 5 * 1024 * 1024;
/// The most one picture may take, its redirects included.
const TIME_MOST: Duration = Duration::from_secs(10);
/// Redirects followed, each one checked as the first address is.
const HOPS_MOST: usize = 3;
/// Pictures fetched side by side, so that a message waits for its slowest picture rather than
/// for all of them one after another (twenty took 5 s in turn, half a second side by side).
const AT_ONCE: usize = 8;
/// What the request says it is: nothing that tells Pitwall (or the user) apart from a browser.
const USER_AGENT: &str = "Mozilla/5.0";

/// `src`, `srcset` and `background` attributes, whatever their quotes.
static ATTRIBUTE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)\b(?:src|srcset|background)\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>"']+))"#).unwrap());
/// CSS `url(...)`, in a style sheet or a `style` attribute.
static CSS_URL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)url\(\s*(?:"([^"]*)"|'([^']*)'|([^)]*))\s*\)"#).unwrap());
/// A `cid:` reference (RFC 2392), as far as an attribute's or a `url()`'s end.
static CID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)\bcid:([^"'\s<>)]+)"#).unwrap());

fn remote(url: &str) -> bool {
    let lower = url.get(..8).unwrap_or(url).to_ascii_lowercase();
    lower.starts_with("https://") || lower.starts_with("http://")
}

/// The remote picture addresses (http/https) an HTML body names: `img` `src`/`srcset`,
/// `background`, CSS `url()`. At most 30, each once.
pub fn remote_urls(html: &str) -> Vec<String> {
    let mut found: Vec<(usize, String)> = Vec::new();
    for capture in ATTRIBUTE.captures_iter(html) {
        let Some(value) = capture.get(1).or_else(|| capture.get(2)).or_else(|| capture.get(3)) else { continue };
        let (at, whole) = capture.get(0).map_or((0, String::new()), |whole| (whole.start(), whole.as_str().to_ascii_lowercase()));
        let value = unescape(value.as_str());
        if whole.starts_with("srcset") {
            // Each candidate is an address and a width or density after it.
            for candidate in value.split(',') {
                if let Some(url) = candidate.split_whitespace().next() {
                    found.push((at, url.to_string()));
                }
            }
        } else {
            found.push((at, value.trim().to_string()));
        }
    }
    for capture in CSS_URL.captures_iter(html) {
        let Some(value) = capture.get(1).or_else(|| capture.get(2)).or_else(|| capture.get(3)) else { continue };
        let url = unescape(value.as_str());
        let url = url.trim().trim_matches(['"', '\'']).trim();
        found.push((capture.get(0).map_or(0, |whole| whole.start()), url.to_string()));
    }
    found.sort_by_key(|(at, _)| *at);
    let mut urls: Vec<String> = Vec::new();
    for (_, url) in found {
        if remote(&url) && !urls.contains(&url) {
            urls.push(url);
            if urls.len() == MOST {
                break;
            }
        }
    }
    urls
}

/// An address the machine itself, its network or no one at all answers on (private, loopback,
/// link-local, shared, reserved, documentation, multicast), or one that carries such an IPv4
/// address inside it (mapped, compatible, 6to4, NAT64).
pub(crate) fn private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, c, _] = v4.octets();
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_multicast()
                || v4.is_documentation()
                || a == 0
                || (a == 100 && (64..128).contains(&b))
                || (a == 192 && b == 0 && c == 0)
                || (a == 192 && b == 88 && c == 99)
                || (a == 198 && (18..20).contains(&b))
                || a >= 240
        }
        IpAddr::V6(v6) => {
            let segments = v6.segments();
            let first = segments[0];
            let embedded = |high: u16, low: u16| private(IpAddr::V4(Ipv4Addr::new((high >> 8) as u8, high as u8, (low >> 8) as u8, low as u8)));
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (first & 0xfe00) == 0xfc00
                || (first & 0xffc0) == 0xfe80
                || (first & 0xffc0) == 0xfec0
                || (first == 0x2001 && segments[1] == 0x0db8)
                || (first == 0x0100 && segments[1..4] == [0, 0, 0])
                || (first == 0x2002 && embedded(segments[1], segments[2]))
                || (first == 0x0064 && segments[1] == 0xff9b && segments[2..6] == [0, 0, 0, 0] && embedded(segments[6], segments[7]))
                || v6.to_ipv4().is_some_and(|v4| private(IpAddr::V4(v4)))
        }
    }
}

/// An http(s) address checked: where it is, and the addresses its host has, every one public.
pub(crate) struct Checked {
    pub(crate) scheme: String,
    pub(crate) host: String,
    pub(crate) port: u16,
    pub(crate) addresses: Vec<IpAddr>,
}

/// Hands ureq the addresses `checked` found for the one host it checked, and nothing else: the
/// connection goes to what was checked, never to a second answer of the name's (DNS rebinding).
/// The certificate is still checked against the host's name.
#[derive(Debug)]
pub(crate) struct Pinned {
    pub(crate) host: String,
    pub(crate) port: u16,
    pub(crate) addresses: Vec<IpAddr>,
}

impl Resolver for Pinned {
    fn resolve(&self, uri: &ureq::http::Uri, _config: &ureq::config::Config, _timeout: NextTimeout) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let host = uri.host().unwrap_or("").trim_start_matches('[').trim_end_matches(']').trim_end_matches('.').to_ascii_lowercase();
        let port = uri.port_u16().or(match uri.scheme_str() {
            Some("https") => Some(443),
            Some("http") => Some(80),
            _ => None,
        });
        if host != self.host || port != Some(self.port) {
            return Err(ureq::Error::HostNotFound);
        }
        let mut found = self.empty();
        for ip in self.addresses.iter().take(16) {
            found.push(SocketAddr::new(*ip, self.port));
        }
        if found.is_empty() {
            return Err(ureq::Error::HostNotFound);
        }
        Ok(found)
    }
}

/// The scheme, host and port of an http(s) address and its host's addresses, refused when it
/// names a user or a host on this machine or its network: a name with any such address among its
/// answers is refused whole. The request connects to these addresses alone (`Pinned`).
pub(crate) fn checked(url: &str, until: Instant) -> Result<Checked, Problem> {
    let (scheme, rest) = url.split_once("://").ok_or(Problem::Refused)?;
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return Err(Problem::Refused);
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') || authority.contains('\\') {
        return Err(Problem::Refused);
    }
    let (host, port) = match authority.strip_prefix('[') {
        Some(v6) => {
            let (host, after) = v6.split_once(']').ok_or(Problem::Refused)?;
            (host.to_string(), after.strip_prefix(':').map(str::to_string))
        }
        None => match authority.rsplit_once(':') {
            Some((host, port)) => (host.to_string(), Some(port.to_string())),
            None => (authority.to_string(), None),
        },
    };
    let port: u16 = match port.filter(|port| !port.is_empty()) {
        Some(port) => port.parse().map_err(|_| Problem::Refused)?,
        None if scheme == "https" => 443,
        None => 80,
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() || host == "localhost" || host.ends_with(".localhost") || host.ends_with(".local") {
        return Err(Problem::Refused);
    }
    let addresses: Vec<IpAddr> = match host.parse::<IpAddr>() {
        Ok(ip) => vec![ip],
        Err(_) => {
            // The system's resolver, given what is left of the time on a thread of its own.
            let (send, receive) = std::sync::mpsc::channel();
            let name = host.clone();
            std::thread::spawn(move || {
                let _ = send.send((name.as_str(), port).to_socket_addrs().map(|found| found.map(|address| address.ip()).collect::<Vec<_>>()));
            });
            let left = until.saturating_duration_since(Instant::now());
            match receive.recv_timeout(left) {
                Ok(Ok(found)) => found,
                Ok(Err(_)) => return Err(Problem::Offline),
                Err(_) => return Err(Problem::Timeout),
            }
        }
    };
    if addresses.is_empty() || addresses.iter().copied().any(private) {
        return Err(Problem::Refused);
    }
    Ok(Checked { scheme, host, port, addresses })
}

/// Where a redirect leads, made whole from the address it came from (RFC 3986 §5.2: a path beside
/// it, `../`, a query or `//host` alike); what it leads to is checked as any other address.
pub(super) fn follow(location: &str, current: &str) -> Option<String> {
    let location = location.trim();
    if remote(location) {
        return Some(location.to_string());
    }
    // Empty, or a scheme of its own (`javascript:`, `data:`…).
    if location.is_empty() || location.split(['/', '?', '#']).next().is_some_and(|first| first.contains(':')) {
        return None;
    }
    tauri::Url::parse(current).ok()?.join(location).ok().map(String::from)
}

/// One picture as a `data:` URL: an image type only, ≤ 5 MB, ≤ 10 s, no cookie, no referrer.
pub fn fetch(url: &str) -> Result<String, Problem> {
    let until = Instant::now() + TIME_MOST;
    let mut url = url.trim().to_string();
    if !remote(&url) {
        return Err(Problem::Refused);
    }
    for _ in 0..=HOPS_MOST {
        let Checked { host, port, addresses, .. } = checked(&url, until)?;
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(Problem::Timeout);
        }
        // Straight to the checked addresses: no proxy (one would resolve the name itself).
        let config = agent_config(left, USER_AGENT).proxy(None).build();
        let agent = ureq::Agent::with_parts(config, DefaultConnector::new(), Pinned { host, port, addresses });
        let mut answer = agent.get(&url).header("accept", "image/*").call().map_err(|error| http_problem(&error))?;
        let status = answer.status().as_u16();
        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            let location = answer.headers().get("location").and_then(|value| value.to_str().ok()).unwrap_or("");
            url = follow(location, &url).ok_or(Problem::Refused)?;
            continue;
        }
        if status == 404 || status == 410 {
            return Err(Problem::NotFound);
        }
        if !(200..300).contains(&status) {
            return Err(Problem::Server);
        }
        let mime = answer
            .headers()
            .get("content-type")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.split(';').next())
            .map(|value| value.trim().to_ascii_lowercase())
            .unwrap_or_default();
        let plain = mime.chars().all(|c| c.is_ascii_alphanumeric() || "/.+-".contains(c));
        if !mime.starts_with("image/") || !plain || mime.len() > 100 {
            return Err(Problem::Refused);
        }
        let declared = answer.headers().get("content-length").and_then(|value| value.to_str().ok()).and_then(|value| value.trim().parse::<u64>().ok());
        if declared.is_some_and(|length| length > BYTES_MOST) {
            return Err(Problem::TooBig);
        }
        let bytes = answer.body_mut().with_config().limit(BYTES_MOST).read_to_vec().map_err(|error| http_problem(&error))?;
        return Ok(format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)));
    }
    Err(Problem::Refused)
}

/// Each picture as `fetch` gives it, by address, `AT_ONCE` fetched at a time.
pub fn fetch_all(urls: &[String]) -> HashMap<String, Result<String, Problem>> {
    let next = AtomicUsize::new(0);
    let fetched = Mutex::new(HashMap::new());
    std::thread::scope(|scope| {
        for _ in 0..AT_ONCE.min(urls.len()) {
            scope.spawn(|| {
                while let Some(url) = urls.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let got = fetch(url);
                    fetched.lock().unwrap_or_else(PoisonError::into_inner).insert(url.clone(), got);
                }
            });
        }
    });
    fetched.into_inner().unwrap_or_else(PoisonError::into_inner)
}

/// A `cid:` URL's id as a Content-ID is written: its `%XX` escapes undone.
fn cid_of(url: &str) -> String {
    let bytes = url.as_bytes();
    let digit = |byte: u8| (byte as char).to_digit(16).map(|digit| digit as u8);
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%' && at + 2 < bytes.len() {
            if let (Some(high), Some(low)) = (digit(bytes[at + 1]), digit(bytes[at + 2])) {
                out.push(high * 16 + low);
                at += 3;
                continue;
            }
        }
        out.push(bytes[at]);
        at += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The HTML with its `cid:` references turned into `data:` URLs of the message's own parts.
pub fn inline_cids(html: &str, inline: &[Inline]) -> String {
    if inline.is_empty() {
        return html.to_string();
    }
    CID.replace_all(html, |capture: &regex::Captures| {
        let whole = capture.get(0).map_or("", |whole| whole.as_str());
        let wanted = cid_of(&unescape(capture.get(1).map_or("", |id| id.as_str())));
        let wanted = bare_id(&wanted);
        let part = inline.iter().find(|part| bare_id(&part.content_id) == wanted).or_else(|| inline.iter().find(|part| bare_id(&part.content_id).eq_ignore_ascii_case(wanted)));
        match part {
            Some(part) => {
                let mime = if part.mime.chars().all(|c| c.is_ascii_alphanumeric() || "/.+-".contains(c)) { part.mime.to_ascii_lowercase() } else { "application/octet-stream".to_string() };
                format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(&part.data))
            }
            None => whole.to_string(),
        }
    })
    .into_owned()
}
