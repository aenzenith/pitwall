//! The calendar's meetings in the core (`calendar/`; Settings › Integrations › Takvim): read off
//! the loop's thread a few seconds after a start and every minute after while the switch is on,
//! held in memory (`Inner::meetings`), handed to the windows without their links while the
//! Overview shows them, and quiet while one is under way when Settings says so (`quiet_now` in
//! `signals.rs`). A meeting's link is opened by the core alone, on the user's click
//! (`calendar_join`). Nothing of it is written down, logged or sent.

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::thread;

use serde::Serialize;

use super::{now_ms, Core, Inner};
use crate::calendar::{self, CalendarInfo, Meeting, MeetingView};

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

    /// The meetings read again now, off the caller's thread, one read at a time. Off (or not on
    /// macOS), none are held.
    pub(super) fn calendar_read(self: &Arc<Self>) {
        let picked = {
            let inner = self.lock();
            let own = &inner.settings.integrations.calendar;
            (own.on && cfg!(target_os = "macos")).then(|| own.calendars.clone())
        };
        let Some(picked) = picked else {
            self.calendar_take(Vec::new());
            return;
        };
        if self.calendar_busy.swap(true, Ordering::SeqCst) {
            return;
        }
        let core = Arc::clone(self);
        thread::spawn(move || {
            let now = now_ms();
            let found = calendar::meetings(read_events(now, &picked), now);
            core.calendar_busy.store(false, Ordering::SeqCst);
            // Turned off, or other calendars picked, while it was read: that read is no one's.
            let same = {
                let inner = core.lock();
                let own = &inner.settings.integrations.calendar;
                own.on && own.calendars == picked
            };
            if same {
                core.calendar_take(found);
            }
        });
    }

    fn calendar_take(&self, meetings: Vec<Meeting>) {
        let changed = {
            let mut inner = self.lock();
            let changed = inner.meetings != meetings;
            // A meeting no longer read (cancelled, past) holds no meeting loud any more.
            inner.meeting_off.retain(|id| meetings.iter().any(|meeting| &meeting.id == id));
            inner.meetings = meetings;
            changed
        };
        if changed {
            self.notify();
        }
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

/// The events of the calendars picked, around `now`.
fn read_events(now: u64, picked: &[String]) -> Vec<calendar::RawEvent> {
    #[cfg(target_os = "macos")]
    {
        calendar::apple::events(now.saturating_sub(calendar::BEHIND_MS), now + calendar::AHEAD_MS, picked)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (now, picked);
        Vec::new()
    }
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
