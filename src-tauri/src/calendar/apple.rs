//! The calendars of macOS's Calendar app, read through EventKit: where the system stands on
//! Pitwall's access, the calendars there are, and the events of the ones picked between two
//! moments. Every read makes a store of its own, so access granted meanwhile counts at once.
//! Of an event only what `RawEvent` names is read, its address, location and notes only of one in
//! the meetings' span (`links`), and only to be looked through for a meeting's link
//! (`calendar::meeting_link`); nothing of it is written anywhere.

use block2::RcBlock;
use objc2::rc::{autoreleasepool, Allocated, Retained};
use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2::{class, msg_send, sel};
use objc2_foundation::{NSArray, NSString};
use std::sync::mpsc;
use std::time::Duration;

use super::{CalendarInfo, RawEvent};

#[link(name = "EventKit", kind = "framework")]
extern "C" {}

/// `EKEntityTypeEvent`.
const EVENT: usize = 0;
/// `EKAuthorizationStatus`: not asked yet; refused (restricted, denied); full access (macOS 14's
/// `fullAccess`, `authorized` before it); write-only (macOS 14), which reads nothing.
const NOT_ASKED: isize = 0;
const FULL: isize = 3;
const WRITE_ONLY: isize = 4;
/// `EKEventStatusCanceled`.
const CANCELLED: isize = 3;
/// `EKParticipantStatusDeclined`.
const DECLINED: isize = 3;

/// Where the system stands on Pitwall reading the calendars: `allowed`, `notAsked`, `writeOnly`
/// (macOS 14's write-only access, which reads no event) or `denied` (refused or restricted).
/// Asking for it doesn't ask the user.
pub fn access() -> &'static str {
    match status() {
        FULL => "allowed",
        NOT_ASKED => "notAsked",
        WRITE_ONLY => "writeOnly",
        _ => "denied",
    }
}

fn status() -> isize {
    let Some(class) = AnyClass::get(c"EKEventStore") else {
        return -1;
    };
    // SAFETY: a class method of EventKit, taking and returning NSInteger-sized enums.
    unsafe { msg_send![class, authorizationStatusForEntityType: EVENT] }
}

/// Asks the user for full access to the events the first time (the app's
/// `NSCalendarsFullAccessUsageDescription`, `NSCalendarsUsageDescription` before macOS 14, is what
/// macOS shows), and whether it is given. Asked again after a refusal it answers no at once.
pub fn ask() -> bool {
    if status() == FULL {
        return true;
    }
    let Some(store) = store() else {
        return false;
    };
    let (tell, told) = mpsc::channel::<bool>();
    let block = RcBlock::new(move |granted: Bool, _error: *mut AnyObject| {
        let _ = tell.send(granted.as_bool());
    });
    // SAFETY: EventKit's two ways to ask, each taking a block of a BOOL and an NSError.
    unsafe {
        let full: Bool = msg_send![&*store, respondsToSelector: sel!(requestFullAccessToEventsWithCompletion:)];
        if full.as_bool() {
            let _: () = msg_send![&*store, requestFullAccessToEventsWithCompletion: &*block];
        } else {
            let _: () = msg_send![&*store, requestAccessToEntityType: EVENT, completion: &*block];
        }
    }
    told.recv_timeout(Duration::from_secs(300)).unwrap_or(false)
}

fn store() -> Option<Retained<AnyObject>> {
    let class = AnyClass::get(c"EKEventStore")?;
    // SAFETY: EventKit's store, made as the SDK makes it.
    unsafe {
        let made: Allocated<AnyObject> = msg_send![class, alloc];
        msg_send![made, init]
    }
}

/// The calendars of events there are, each with the account it is in. None without access.
pub fn calendars() -> Vec<CalendarInfo> {
    if status() != FULL {
        return Vec::new();
    }
    autoreleasepool(|_| {
        let Some(store) = store() else {
            return Vec::new();
        };
        // SAFETY: EventKit's store and calendars, each message with the types the SDK declares.
        unsafe {
            let list: Option<Retained<NSArray<AnyObject>>> = msg_send![&*store, calendarsForEntityType: EVENT];
            let Some(list) = list else {
                return Vec::new();
            };
            list.iter()
                .filter_map(|calendar| {
                    let id = text(msg_send![&*calendar, calendarIdentifier])?;
                    let title = text(msg_send![&*calendar, title]).unwrap_or_default();
                    let source: Option<Retained<AnyObject>> = msg_send![&*calendar, source];
                    let account = source.and_then(|source| text(msg_send![&*source, title])).unwrap_or_default();
                    Some(CalendarInfo { id, title, account })
                })
                .collect()
        }
    })
}

/// The events between `from` and `to` (ms) of the calendars named by `picked` (every calendar
/// when it names none, and no event when it names only calendars that are gone), the address,
/// location and notes read only of those that touch `links` (the meetings' span; Delta's wider
/// days are read without them). None without access.
pub fn events(from: u64, to: u64, links: (u64, u64), picked: &[String]) -> Vec<RawEvent> {
    if status() != FULL {
        return Vec::new();
    }
    autoreleasepool(|_| {
        let Some(store) = store() else {
            return Vec::new();
        };
        // SAFETY: EventKit's and Foundation's own classes, each message with the types the SDK
        // declares for it.
        unsafe {
            let calendars: Option<Retained<NSArray<AnyObject>>> = if picked.is_empty() {
                None
            } else {
                let all: Option<Retained<NSArray<AnyObject>>> = msg_send![&*store, calendarsForEntityType: EVENT];
                let chosen: Vec<Retained<AnyObject>> = all
                    .map(|all| all.iter().filter(|calendar| text(msg_send![&**calendar, calendarIdentifier]).is_some_and(|id| picked.contains(&id))).collect())
                    .unwrap_or_default();
                if chosen.is_empty() {
                    return Vec::new();
                }
                Some(NSArray::from_retained_slice(&chosen))
            };
            let start: Retained<AnyObject> = msg_send![class!(NSDate), dateWithTimeIntervalSince1970: from as f64 / 1000.0];
            let end: Retained<AnyObject> = msg_send![class!(NSDate), dateWithTimeIntervalSince1970: to as f64 / 1000.0];
            let none: *const NSArray<AnyObject> = std::ptr::null();
            let predicate: Option<Retained<AnyObject>> = match &calendars {
                Some(calendars) => msg_send![&*store, predicateForEventsWithStartDate: &*start, endDate: &*end, calendars: &**calendars],
                None => msg_send![&*store, predicateForEventsWithStartDate: &*start, endDate: &*end, calendars: none],
            };
            let Some(predicate) = predicate else {
                return Vec::new();
            };
            let found: Option<Retained<NSArray<AnyObject>>> = msg_send![&*store, eventsMatchingPredicate: &*predicate];
            found.map(|found| found.iter().filter_map(|event| raw(&event, links)).collect()).unwrap_or_default()
        }
    })
}

/// What is read of an event: its address, location and notes only when it touches `links`.
///
/// # Safety
/// `event` is an `EKEvent`.
unsafe fn raw(event: &AnyObject, links: (u64, u64)) -> Option<RawEvent> {
    let id = text(msg_send![event, eventIdentifier])?;
    let start = millis(msg_send![event, startDate])?;
    let end = millis(msg_send![event, endDate])?;
    let all_day: Bool = msg_send![event, isAllDay];
    let state: isize = msg_send![event, status];
    let calendar: Option<Retained<AnyObject>> = msg_send![event, calendar];
    let near = start < links.1 && end > links.0;
    let url: Option<Retained<AnyObject>> = if near { msg_send![event, URL] } else { None };
    Some(RawEvent {
        id,
        title: text(msg_send![event, title]).unwrap_or_default(),
        start,
        end,
        all_day: all_day.as_bool(),
        cancelled: state == CANCELLED,
        declined: declined(event),
        calendar: calendar.and_then(|calendar| text(msg_send![&*calendar, title])).unwrap_or_default(),
        url: url.and_then(|url| text(msg_send![&*url, absoluteString])),
        location: if near { text(msg_send![event, location]) } else { None },
        notes: if near { text(msg_send![event, notes]) } else { None },
    })
}

/// Whether the user, among the event's attendees, said no.
///
/// # Safety
/// `event` is an `EKEvent`.
unsafe fn declined(event: &AnyObject) -> bool {
    let attendees: Option<Retained<NSArray<AnyObject>>> = msg_send![event, attendees];
    attendees.is_some_and(|attendees| {
        attendees.iter().any(|person| {
            let mine: Bool = msg_send![&*person, isCurrentUser];
            let answer: isize = msg_send![&*person, participantStatus];
            mine.as_bool() && answer == DECLINED
        })
    })
}

fn text(value: Option<Retained<NSString>>) -> Option<String> {
    value.map(|value| value.to_string())
}

/// An `NSDate` in ms since the epoch; none before it.
fn millis(date: Option<Retained<AnyObject>>) -> Option<u64> {
    let date = date?;
    // SAFETY: an NSDate's own property.
    let seconds: f64 = unsafe { msg_send![&*date, timeIntervalSince1970] };
    (seconds.is_finite() && seconds >= 0.0).then_some((seconds * 1000.0) as u64)
}
