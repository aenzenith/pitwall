//! The calendar's meetings in the core (`calendar/`; Settings › Integrations › Takvim): read off
//! the loop's thread a few seconds after a start and every minute after while the switch is on,
//! held in memory (`Inner::meetings`), handed to the windows without their links while the
//! Overview shows them, and quiet while one is under way when Settings says so (`quiet_now` in
//! `signals.rs`). A meeting's link is opened by the core alone, on the user's click
//! (`calendar_join`). Nothing of it is written down, logged or sent.
//!
//! While Delta reads the calendar (Settings › Asistan's switch, `AssistantReads::calendar`, with
//! Delta and the calendar on), the same read reaches from today's midnight to tomorrow's end and
//! keeps every event of those two days as well (`Inner::day_events`: title, times, calendar, all
//! day, and the service of a meeting the Overview's read found in it; nothing of a link, a location
//! or notes, which are read only of the meetings' span, as before), for Delta's
//! `calendar_events`. Off, none are held.

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::thread;

use serde::Serialize;

use super::{now_ms, Core, Inner};
use crate::calendar::{self, CalendarInfo, DayEvent, Meeting, MeetingView};

/// The loop's second of the first read after a start, and how often it is read after (seconds).
const READ_FIRST: u64 = 3;
const READ_EVERY: u64 = 60;
/// The calendars picked at most, and the length of a calendar's id.
const PICKED_MOST: usize = 200;
const ID_LONGEST: usize = 200;

/// Settings › Integrations › Takvim: whether this system has calendars to read (macOS), where it
/// stands on Pitwall reading them (`calendar::apple::access`) and the calendars there are.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CalendarView {
    pub supported: bool,
    pub access: &'static str,
    pub calendars: Vec<CalendarInfo>,
}

impl Core {
    pub(super) fn calendar_tick(self: &Arc<Self>, tick: u64) {
        if tick == READ_FIRST || (tick > READ_FIRST && tick.is_multiple_of(READ_EVERY)) {
            self.calendar_read();
        }
    }

    /// The meetings read again now, off the caller's thread, one read at a time, and the two days'
    /// events with them while Delta reads the calendar. Off (or not on macOS), none are held.
    pub(super) fn calendar_read(self: &Arc<Self>) {
        let (picked, days) = {
            let inner = self.lock();
            let own = &inner.settings.integrations.calendar;
            ((own.on && cfg!(target_os = "macos")).then(|| own.calendars.clone()), delta_reads(&inner))
        };
        let Some(picked) = picked else {
            self.calendar_take(Vec::new(), None);
            return;
        };
        if !days {
            self.lock().day_events = None;
        }
        if self.calendar_busy.swap(true, Ordering::SeqCst) {
            return;
        }
        let core = Arc::clone(self);
        thread::spawn(move || {
            let now = now_ms();
            let (from, to) = read_span(now, days);
            let events = read_events(from, to, (now.saturating_sub(BEHIND_MS), now + AHEAD_MS), &picked);
            // The meetings as they were read before Delta's days widened the read.
            let near: Vec<calendar::RawEvent> = events.iter().filter(|event| event.start < now + AHEAD_MS && event.end > now.saturating_sub(BEHIND_MS)).cloned().collect();
            let found = calendar::meetings(near, now);
            let day = days.then(|| {
                let (today, _, _) = crate::clock::local_day(now);
                let (_, after, _) = crate::clock::local_day(day_after(now));
                (now, calendar::day_events(&events, today, after, &found))
            });
            drop(events);
            core.calendar_busy.store(false, Ordering::SeqCst);
            // Turned off, other calendars picked or Delta's switch turned, while it was read: that
            // read is no one's, and what stands now is read in its place.
            let same = |inner: &Inner| {
                let own = &inner.settings.integrations.calendar;
                own.on && own.calendars == picked && delta_reads(inner) == days
            };
            if !core.calendar_take_if(found, day, same) {
                core.calendar_read();
            }
        });
    }

    /// Delta's two days as last read (`calendar_events`): `Err(false)` while it doesn't read the
    /// calendar. Two days not read yet since its switch went on are read now and waited for, a few
    /// seconds at most (`Err(true)` when they didn't come).
    pub(super) fn calendar_days(self: &Arc<Self>) -> Result<Vec<DayEvent>, bool> {
        let held = |core: &Core| {
            let inner = core.lock();
            if delta_reads(&inner) {
                // Two days read before midnight are another day's.
                let today = crate::clock::local_day(now_ms()).0;
                Ok(inner.day_events.clone().filter(|(read, _)| crate::clock::local_day(*read).0 == today).map(|(_, events)| events))
            } else {
                Err(false)
            }
        };
        if !cfg!(target_os = "macos") {
            // No calendar is read here: none to tell of.
            return held(self).map(Option::unwrap_or_default);
        }
        for _ in 0..DAYS_WAIT_STEPS {
            if let Some(events) = held(self)? {
                return Ok(events);
            }
            if !self.calendar_busy.load(Ordering::SeqCst) {
                self.calendar_read();
            }
            thread::sleep(std::time::Duration::from_millis(100));
        }
        held(self)?.ok_or(true)
    }

    fn calendar_take(&self, meetings: Vec<Meeting>, days: Option<(u64, Vec<DayEvent>)>) {
        self.calendar_take_if(meetings, days, |_| true);
    }

    /// What was read is held while `same` says it is still wanted, checked under the lock it is
    /// held under; whether it was.
    fn calendar_take_if(&self, meetings: Vec<Meeting>, days: Option<(u64, Vec<DayEvent>)>, same: impl FnOnce(&Inner) -> bool) -> bool {
        let changed = {
            let mut inner = self.lock();
            if !same(&inner) {
                return false;
            }
            inner.day_events = days;
            let changed = inner.meetings != meetings;
            // A meeting no longer read (cancelled, past) holds no meeting loud any more.
            inner.meeting_off.retain(|id| meetings.iter().any(|meeting| &meeting.id == id));
            inner.meetings = meetings;
            changed
        };
        if changed {
            self.notify();
        }
        true
    }

    /// Where the system stands, and the calendars there are, asked of it now.
    pub fn calendar_view(&self) -> CalendarView {
        #[cfg(target_os = "macos")]
        {
            CalendarView { supported: true, access: calendar::apple::access(), calendars: calendar::apple::calendars() }
        }
        #[cfg(not(target_os = "macos"))]
        {
            CalendarView { supported: false, access: "denied", calendars: Vec::new() }
        }
    }

    /// The row's switch. On asks macOS for the calendars first, the first time, and waits for the
    /// user's answer: refused, it stays off. What the system says then comes back.
    pub fn calendar_set_on(self: &Arc<Self>, on: bool) -> CalendarView {
        #[cfg(target_os = "macos")]
        let allowed = !on || calendar::apple::ask();
        #[cfg(not(target_os = "macos"))]
        let allowed = !on;
        let changed = {
            let mut inner = self.lock();
            let own = &mut inner.settings.integrations.calendar;
            let turn = allowed && own.on != on;
            if turn {
                own.on = on;
            }
            if !on {
                inner.meeting_off.clear();
                inner.day_events = None;
            }
            turn
        };
        if changed {
            self.save_settings();
            self.notify();
            self.calendar_read();
        }
        self.calendar_view()
    }

    /// The calendars read, by the system's ids: none, every one.
    pub fn calendar_pick(self: &Arc<Self>, ids: Vec<String>) -> Result<(), String> {
        if ids.len() > PICKED_MOST || ids.iter().any(|id| id.is_empty() || id.len() > ID_LONGEST || id.chars().any(char::is_control)) {
            return Err("not a calendar".into());
        }
        let mut ids = ids;
        ids.sort();
        ids.dedup();
        {
            let mut inner = self.lock();
            let own = &mut inner.settings.integrations.calendar;
            if own.calendars == ids {
                return Ok(());
            }
            own.calendars = ids;
            // Those of a calendar no longer picked are Delta's no more, from now on.
            inner.day_events = None;
        }
        self.save_settings();
        self.notify();
        self.calendar_read();
        Ok(())
    }

    /// One of the part's two switches: `overview` (the meetings on the Overview's road) or `quiet`
    /// (quiet while one is under way).
    pub fn calendar_option(self: &Arc<Self>, option: &str, on: bool) -> Result<(), String> {
        {
            let mut inner = self.lock();
            let own = &mut inner.settings.integrations.calendar;
            match option {
                "overview" => own.overview = on,
                "quiet" => own.quiet = on,
                _ => return Err(format!("unknown option: {option}")),
            }
        }
        self.save_settings();
        self.notify();
        Ok(())
    }

    /// "Katıl": the meeting's link, opened in the browser by the core. One that is no longer held
    /// opens nothing.
    pub fn calendar_join(self: &Arc<Self>, id: &str) -> Result<(), String> {
        let link = {
            let inner = self.lock();
            let own = &inner.settings.integrations.calendar;
            if !own.on {
                return Err("the calendar is off".into());
            }
            inner.meetings.iter().find(|meeting| meeting.id == id).map(|meeting| meeting.link.clone())
        };
        let link = link.ok_or_else(|| "no such meeting".to_string())?;
        self.open_url(&link)
    }
}

/// How far around now the meetings are read (`calendar::BEHIND_MS`, `AHEAD_MS`, macOS's alone).
#[cfg(target_os = "macos")]
const BEHIND_MS: u64 = calendar::BEHIND_MS;
#[cfg(target_os = "macos")]
const AHEAD_MS: u64 = calendar::AHEAD_MS;
#[cfg(not(target_os = "macos"))]
const BEHIND_MS: u64 = 3 * 60 * 60 * 1000;
#[cfg(not(target_os = "macos"))]
const AHEAD_MS: u64 = 24 * 60 * 60 * 1000;
/// Delta's `calendar_events` waits for a first read this many tenths of a second at most.
const DAYS_WAIT_STEPS: u32 = 50;

/// Delta reads the calendar: Delta on, its calendar switch on (the calendar's own is checked
/// beside it).
fn delta_reads(inner: &Inner) -> bool {
    let assistant = &inner.settings.assistant;
    assistant.on && assistant.reads.calendar && inner.settings.integrations.calendar.on
}

/// A moment of the day after `now`'s.
pub(super) fn day_after(now: u64) -> u64 {
    let (_, end, _) = crate::clock::local_day(now);
    end + 60 * 60 * 1000
}

/// What is read around `now`: the meetings' span, and with Delta's `days` today's midnight to
/// tomorrow's end as well.
fn read_span(now: u64, days: bool) -> (u64, u64) {
    let (from, to) = (now.saturating_sub(BEHIND_MS), now + AHEAD_MS);
    if !days {
        return (from, to);
    }
    let (today, _, _) = crate::clock::local_day(now);
    let (_, after, _) = crate::clock::local_day(day_after(now));
    (from.min(today), to.max(after))
}

/// The events of the calendars picked, from `from` to `to`; the links of those in `links` alone.
fn read_events(from: u64, to: u64, links: (u64, u64), picked: &[String]) -> Vec<calendar::RawEvent> {
    #[cfg(target_os = "macos")]
    {
        calendar::apple::events(from, to, links, picked)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (from, to, links, picked);
        Vec::new()
    }
}

/// Delta's events of the day holding `at` (its midnight to the next): those that touch it.
pub(super) fn events_of_day(events: &[DayEvent], at: u64) -> Vec<DayEvent> {
    let (start, end, _) = crate::clock::local_day(at);
    events.iter().filter(|event| event.start < end && event.end.max(event.start + 1) > start).cloned().collect()
}

/// A test's calendar: `events` held for Delta as read now.
#[cfg(test)]
pub(super) fn hold_days(inner: &mut Inner, events: Vec<DayEvent>) {
    inner.day_events = Some((now_ms(), events));
}

/// The meetings the windows get: while the Overview shows them, without their links.
pub(super) fn meeting_views(inner: &Inner) -> Vec<MeetingView> {
    let own = &inner.settings.integrations.calendar;
    if !own.on || !own.overview {
        return Vec::new();
    }
    inner.meetings.iter().map(Meeting::view).collect()
}

/// When the meeting under way ends, while Settings has it quiet and the user didn't end that
/// quiet by hand (`Inner::meeting_off`).
pub(super) fn meeting_quiet(inner: &Inner, now: u64) -> Option<u64> {
    let own = &inner.settings.integrations.calendar;
    if !own.on || !own.quiet {
        return None;
    }
    calendar::under_way(inner.meetings.iter().filter(|meeting| !inner.meeting_off.contains(&meeting.id)), now)
}

/// Quiet ended by hand: the meetings under way stay loud until they end.
pub(super) fn meeting_quiet_off(inner: &mut Inner, now: u64) {
    inner.meeting_off = inner.meetings.iter().filter(|meeting| calendar::running(meeting, now)).map(|meeting| meeting.id.clone()).collect();
}
