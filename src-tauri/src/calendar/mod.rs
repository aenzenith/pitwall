//! The calendar (Settings › Integrations › Takvim; macOS only so far): the meetings coming up,
//! read from the calendars macOS's Calendar app holds (EventKit, `apple.rs`), for the Overview's
//! road and for quiet during a meeting. Google Workspace, iCloud and Exchange calendars come in
//! as the user added them to the system's Internet Accounts: no token, no account of Pitwall's,
//! nothing sent anywhere.
//!
//! Of an event only its title, start, end, calendar, whether it is all day or cancelled and the
//! user's own answer to it are kept, with the meeting's link: that is looked for in the event's
//! address, its location and its notes, in that order (`meeting_link`), and the notes themselves
//! are never kept, shown or logged. Only an event with a link of Google Meet, Zoom or Teams is a
//! meeting; one the user declined, an all-day one and a cancelled one are none. What is read is
//! held in memory only, and the link never leaves the core: the window gets the service's name,
//! and "Katıl" asks the core to open it (`Core::calendar_join`).

#[cfg(target_os = "macos")]
pub mod apple;

use serde::Serialize;

/// How far around now the calendars are read (ms): what began a little while ago (it may still
/// be under way) to what begins tomorrow, beyond the road's furthest horizon. Only macOS reads them.
#[cfg(target_os = "macos")]
pub const BEHIND_MS: u64 = 3 * 60 * 60 * 1000;
#[cfg(target_os = "macos")]
pub const AHEAD_MS: u64 = 24 * 60 * 60 * 1000;

/// The meeting services whose links are recognised.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Service {
    Meet,
    Zoom,
    Teams,
}

/// An event as the calendar has it, before it is judged a meeting (`apple::events`).
#[derive(Debug, Clone, Default)]
pub struct RawEvent {
    /// The calendar's own id of the event: the same for every occurrence of a repeating one.
    pub id: String,
    pub title: String,
    pub start: u64,
    pub end: u64,
    pub all_day: bool,
    pub cancelled: bool,
    /// The user's own answer was no.
    pub declined: bool,
    pub calendar: String,
    pub url: Option<String>,
    pub location: Option<String>,
    pub notes: Option<String>,
}

/// A meeting coming up or under way, as the core holds it. `link` stays in the core.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Meeting {
    /// Made from the event's id and its start, so each occurrence of a repeating event has its own;
    /// the calendar's own id is not handed on.
    pub id: String,
    pub title: String,
    pub start: u64,
    pub end: u64,
    pub calendar: String,
    pub service: Service,
    pub link: String,
}

/// A meeting as the window gets it: no link.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingView {
    pub id: String,
    pub title: String,
    pub start: u64,
    pub end: u64,
    pub service: Service,
}

impl Meeting {
    pub fn view(&self) -> MeetingView {
        MeetingView { id: self.id.clone(), title: self.title.clone(), start: self.start, end: self.end, service: self.service }
    }
}

/// An event of today or tomorrow as Delta reads it (`calendar_events`, while Settings › Asistan
/// has the calendar on): its title, times, calendar and whether it is all day, and the service of
/// a meeting the Overview's own read found in it (`meetings`). Nothing of its link, location or
/// notes is read for it. In the core's memory only (`Inner::day_events`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DayEvent {
    pub title: String,
    pub start: u64,
    pub end: u64,
    pub calendar: String,
    pub all_day: bool,
    /// The service of the meeting among `meetings` that is this event, by its id: never its link.
    pub service: Option<Service>,
}

/// The events of `events` between `from` and `to` (ms), as Delta reads them: none declined or
/// cancelled, each once (the same event in two calendars), all-day ones first, then by start; a
/// meeting's service taken from `meetings`, the Overview's, never from the event's own fields.
pub fn day_events(events: &[RawEvent], from: u64, to: u64, meetings: &[Meeting]) -> Vec<DayEvent> {
    let mut out: Vec<DayEvent> = events
        .iter()
        .filter(|event| !event.cancelled && !event.declined && event.start < to && event.end.max(event.start + 1) > from)
        .map(|event| {
            let id = meeting_id(&event.id, event.start);
            let service = meetings.iter().find(|meeting| meeting.id == id).map(|meeting| meeting.service);
            DayEvent { title: title_of(&event.title), start: event.start, end: event.end, calendar: title_of(&event.calendar), all_day: event.all_day, service }
        })
        .collect();
    out.sort_by(|a, b| b.all_day.cmp(&a.all_day).then(a.start.cmp(&b.start)).then_with(|| a.title.cmp(&b.title)));
    out.dedup_by(|b, a| a.title == b.title && a.start == b.start && a.end == b.end && a.all_day == b.all_day);
    out
}

/// A calendar the user may pick, for Settings: its id, name and the account it is in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CalendarInfo {
    pub id: String,
    pub title: String,
    pub account: String,
}

/// The meetings among `events`, the soonest first: those with a link of a known service, not all
/// day, not cancelled, not declined, of some length and not over by `now`.
pub fn meetings(events: Vec<RawEvent>, now: u64) -> Vec<Meeting> {
    let mut out: Vec<Meeting> = events
        .into_iter()
        .filter(|event| !event.all_day && !event.cancelled && !event.declined && event.end > event.start && event.end > now)
        .filter_map(|event| {
            let (service, link) = meeting_link(event.url.as_deref(), event.location.as_deref(), event.notes.as_deref())?;
            Some(Meeting {
                id: meeting_id(&event.id, event.start),
                title: title_of(&event.title),
                start: event.start,
                end: event.end,
                calendar: event.calendar,
                service,
                link,
            })
        })
        .collect();
    out.sort_by(|a, b| a.start.cmp(&b.start).then_with(|| a.title.cmp(&b.title)));
    // The same meeting in two calendars (an invitation in the work one and a copy in another):
    // once, by its link and its moment.
    out.dedup_by(|b, a| a.link == b.link && a.start == b.start);
    out
}

/// Whether `meeting` is under way at `now`.
pub fn running(meeting: &Meeting, now: u64) -> bool {
    meeting.start <= now && now < meeting.end
}

/// The meeting under way at `now` that ends last, among `meetings`: its end.
pub fn under_way<'a>(meetings: impl IntoIterator<Item = &'a Meeting>, now: u64) -> Option<u64> {
    meetings.into_iter().filter(|meeting| running(meeting, now)).map(|meeting| meeting.end).max()
}

fn meeting_id(event: &str, start: u64) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(format!("{event}\n{start}").as_bytes());
    digest.iter().take(8).map(|byte| format!("{byte:02x}")).collect()
}

/// A title on one line and of a sane length; an empty one is left to the window to name.
fn title_of(title: &str) -> String {
    let line: String = title.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    line.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(200).collect()
}

/// The meeting's link: in the event's address, then its location, then its notes, the first link
/// of a known service found. Google's and Outlook's wrappers around a link are taken off first.
pub fn meeting_link(url: Option<&str>, location: Option<&str>, notes: Option<&str>) -> Option<(Service, String)> {
    [url, location, notes].into_iter().flatten().find_map(|text| candidates(text).into_iter().find_map(|found| recognise(&found)))
}

/// The `http(s)` addresses in a text, as written (an HTML note's `&amp;` read as `&`).
fn candidates(text: &str) -> Vec<String> {
    let text = text.replace("&amp;", "&");
    let lower = text.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(at) = lower[from..].find("http").map(|at| at + from) {
        let rest = &text[at..];
        let len = rest.find(|c: char| c.is_whitespace() || c.is_control() || "<>\"'`|\\^{}".contains(c)).unwrap_or(rest.len());
        let found = rest[..len].trim_end_matches(['.', ',', ';', ':', ')', ']', '!', '?']);
        if found.len() > "https://".len() {
            out.push(found.to_string());
        }
        from = at + len.max(4);
    }
    out
}

/// An address split as far as it is looked at: its scheme, host (lower case, no port, no one's
/// name before it), path and query. `None` for anything with a user part or a port.
struct Address<'a> {
    scheme: String,
    host: String,
    path: &'a str,
    query: &'a str,
}

fn split(url: &str) -> Option<Address<'_>> {
    let (scheme, rest) = url.split_once("://")?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(end);
    if authority.is_empty() || authority.contains(['@', ':', '%', '\\']) {
        return None;
    }
    let tail = tail.split('#').next().unwrap_or("");
    let (path, query) = tail.split_once('?').unwrap_or((tail, ""));
    Some(Address { scheme: scheme.to_ascii_lowercase(), host: authority.to_ascii_lowercase(), path, query })
}

/// `host` is `domain` or one of its subdomains.
fn under(host: &str, domain: &str) -> bool {
    host == domain || host.strip_suffix(domain).is_some_and(|head| head.ends_with('.'))
}

/// A query parameter's value, percent-decoded.
fn param(query: &str, name: &str) -> Option<String> {
    query.split('&').find_map(|pair| {
        let (key, value) = pair.split_once('=')?;
        (key == name).then(|| percent_decode(value))
    })
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => match (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                (Some(high), Some(low)) => {
                    out.push((high * 16 + low) as u8);
                    i += 3;
                    continue;
                }
                _ => out.push(b'%'),
            },
            b'+' => out.push(b' '),
            other => out.push(other),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// What a candidate is: a known service's meeting link (after its wrapper, twice at most), or
/// nothing. Only `https` is ever a meeting link.
fn recognise(found: &str) -> Option<(Service, String)> {
    let mut url = found.to_string();
    for _ in 0..3 {
        let address = split(&url)?;
        let inner = unwrapped(&address);
        match inner {
            Some(inner) if inner != url => url = inner,
            _ => return service_of(&address).map(|service| (service, url.clone())),
        }
    }
    None
}

/// The link a wrapper holds: Google's redirect (`google.<tld>/url?q=`) and Outlook's SafeLinks
/// (`*.safelinks.protection.outlook.com/?url=`).
fn unwrapped(address: &Address) -> Option<String> {
    let google = address.host.strip_prefix("www.").unwrap_or(&address.host).strip_prefix("google.").is_some_and(|tld| !tld.is_empty() && tld.chars().all(|c| c.is_ascii_alphabetic() || c == '.'));
    if google && address.path == "/url" {
        return param(address.query, "q").or_else(|| param(address.query, "url"));
    }
    if under(&address.host, "safelinks.protection.outlook.com") {
        return param(address.query, "url");
    }
    None
}

/// The service a plain `https` address is a meeting of, by its host and the shape of its path.
fn service_of(address: &Address) -> Option<Service> {
    if address.scheme != "https" {
        return None;
    }
    let host = address.host.as_str();
    let path = address.path;
    if host == "meet.google.com" {
        let code = path.strip_prefix("/_meet").unwrap_or(path).trim_start_matches('/');
        let code = code.split('/').next().unwrap_or("");
        let parts: Vec<&str> = code.split('-').collect();
        let meet = parts.len() >= 2 && parts.iter().all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_lowercase()));
        // A meeting's code, or a named one (`lookup/…`).
        return (meet || path.starts_with("/lookup/")).then_some(Service::Meet);
    }
    let zoom = ["zoom.us", "zoom.com", "zoom.de", "zoom.com.cn", "zoomgov.com"].iter().any(|domain| under(host, domain));
    if zoom {
        let room = ["/j/", "/my/", "/w/", "/s/", "/wc/join/", "/webinar/register/"].iter().any(|start| path.starts_with(start));
        return room.then_some(Service::Zoom);
    }
    let teams = host == "teams.microsoft.com" || host == "teams.live.com" || under(host, "teams.microsoft.us");
    if teams {
        let room = path.starts_with("/l/meetup-join/") || path.starts_with("/meet/");
        return room.then_some(Service::Teams);
    }
    None
}

#[cfg(test)]
mod tests;
