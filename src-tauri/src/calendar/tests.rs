use super::*;

/// An event's address, location and notes, and the link found in them.
type Case<'a> = (Option<&'a str>, Option<&'a str>, Option<&'a str>, Option<(Service, String)>);

/// What a link is found as, from where it stands: a meeting's link is opened in the browser on a
/// click, so only `https` and only the services' own hosts count, a lookalike or a wrapper around
/// something else never.
#[test]
fn a_meeting_link_is_only_a_known_services_own() {
    let meet = Some((Service::Meet, "https://meet.google.com/abc-defg-hij".to_string()));
    let cases: Vec<Case> = vec![
        // Google's text for a CalDAV client, in the notes.
        (None, None, Some("Join with Google Meet: https://meet.google.com/abc-defg-hij\nOr dial: +1 555"), meet.clone()),
        // HTML notes, and a link inside an anchor.
        (None, None, Some("<a href=\"https://meet.google.com/abc-defg-hij\">Join</a>"), meet.clone()),
        // The address wins over the notes.
        (Some("https://us02web.zoom.us/j/8123456789?pwd=abc"), None, Some("https://meet.google.com/abc-defg-hij"), Some((Service::Zoom, "https://us02web.zoom.us/j/8123456789?pwd=abc".into()))),
        (None, Some("https://zoom.us/j/123456789."), None, Some((Service::Zoom, "https://zoom.us/j/123456789".into()))),
        (
            None,
            None,
            Some("Join: https://teams.microsoft.com/l/meetup-join/19%3ameeting_x%40thread.v2/0?context=%7b%7d&amp;a=1"),
            Some((Service::Teams, "https://teams.microsoft.com/l/meetup-join/19%3ameeting_x%40thread.v2/0?context=%7b%7d&a=1".into())),
        ),
        // Google's redirect and Outlook's SafeLinks are taken off.
        (None, None, Some("https://www.google.com/url?q=https%3A%2F%2Fmeet.google.com%2Fabc-defg-hij&sa=D"), meet.clone()),
        (
            None,
            None,
            Some("https://eur01.safelinks.protection.outlook.com/?url=https%3A%2F%2Fzoom.us%2Fj%2F42&data=x"),
            Some((Service::Zoom, "https://zoom.us/j/42".into())),
        ),
        // Never: plain http, a lookalike host, a user part, a port, another path of the service,
        // a wrapper around anything else, another scheme.
        (None, None, Some("http://meet.google.com/abc-defg-hij"), None),
        (None, None, Some("https://meet.google.com.evil.example/abc-defg-hij"), None),
        (None, None, Some("https://evilzoom.us/j/123"), None),
        (None, None, Some("https://zoom.us.evil.example/j/123"), None),
        (None, None, Some("https://me@meet.google.com/abc-defg-hij"), None),
        (None, None, Some("https://meet.google.com:8443/abc-defg-hij"), None),
        (None, None, Some("https://zoom.us/pricing"), None),
        (None, None, Some("https://meet.google.com/"), None),
        (None, None, Some("https://www.google.com/url?q=https%3A%2F%2Fevil.example%2Fj%2F1"), None),
        (None, None, Some("https://www.google.com/url?q=javascript%3Aalert(1)"), None),
        (None, None, Some("javascript:alert('https://meet.google.com/abc-defg-hij')"), meet.clone()),
        (None, None, Some("Room 4, second floor"), None),
    ];
    for (url, location, notes, expected) in cases {
        assert_eq!(meeting_link(url, location, notes), expected, "url {url:?} location {location:?} notes {notes:?}");
    }
}

/// Only a meeting the user goes to is one: declined, all-day, cancelled, linkless and finished
/// events are none, and one in two calendars is one.
#[test]
fn only_meetings_the_user_goes_to_are_kept() {
    let now = 1_000_000;
    let event = |id: &str, start: u64, end: u64| RawEvent {
        id: id.into(),
        title: format!("  {id}\nmeeting "),
        start,
        end,
        calendar: "Work".into(),
        notes: Some("https://meet.google.com/abc-defg-hij".into()),
        ..RawEvent::default()
    };
    let events = vec![
        event("later", now + 60_000, now + 120_000),
        event("soon", now + 1_000, now + 2_000),
        RawEvent { declined: true, ..event("declined", now, now + 5_000) },
        RawEvent { all_day: true, ..event("allday", now, now + 86_400_000) },
        RawEvent { cancelled: true, ..event("cancelled", now, now + 5_000) },
        RawEvent { notes: Some("Room 4".into()), ..event("linkless", now, now + 5_000) },
        event("over", now - 5_000, now - 1),
        // The same meeting again from another calendar.
        RawEvent { calendar: "Home".into(), ..event("soon-copy", now + 1_000, now + 2_000) },
    ];
    let kept = meetings(events, now);
    let titles: Vec<&str> = kept.iter().map(|meeting| meeting.title.as_str()).collect();
    assert_eq!(titles, ["soon meeting", "later meeting"]);
    // Each occurrence of a repeating event has an id of its own, never the calendar's.
    assert_ne!(meeting_id("x", 1), meeting_id("x", 2));
    assert!(kept.iter().all(|meeting| !meeting.id.contains("soon") && meeting.id.len() == 16));
    assert_eq!(under_way(&kept, now + 1_500), Some(now + 2_000));
    assert_eq!(under_way(&kept, now + 3_000), None);
}
