//! What Delta reads of the integrations (`core/radio/pilot_tools.rs`): nothing of a source while
//! its switch in Settings › Asistan or the integration itself is off, no task's description in a
//! list and no task past the lists bound in Pitwall, no link, place or notes of an event and no
//! declined or cancelled one, and a mail's text on a card only when it was asked for. ClickUp is a
//! stand-in on 127.0.0.1; the calendar's events and the mail are held as their readers hold them.

use std::io::{BufRead, BufReader};
use std::net::TcpListener;
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

use super::*;
use crate::calendar::{day_events, RawEvent};
use crate::mail::{Addr, Header};
use crate::settings::{AssistantAllow, AssistantReads, AssistantSettings, MailAccount, MailProvider, ProjectClickUp, ProjectSettings};

const SESSION: &str = "0b5e7c1a-0000-4000-8000-0000000000e1";
const TOKEN: &str = "pk_84120377_SECRETPARTOFTHETOKEN";
/// Long enough for a request that was made to arrive.
const QUIET: Duration = Duration::from_millis(400);
const WAIT: Duration = Duration::from_secs(10);
const ACCOUNT: &str = "work-1";

const TASKS: &str = r#"{"tasks":[{"id":"86c2fr7wd","name":"CSV dışa aktarımını akışa çevir","description":"SECRET-DESCRIPTION","markdown_description":"SECRET-DESCRIPTION","status":{"status":"to do"},"list":{"id":"901","name":"Sprint 51"},"due_date":"1765900800000"}],"last_page":true}"#;
/// The same list once its task was moved out of it, and that task as it answers then: in a list no
/// project is bound to.
const NO_TASKS: &str = r#"{"tasks":[],"last_page":true}"#;
const MOVED: &str = r#"{"id":"86c2fr7wd","name":"CSV dışa aktarımını akışa çevir","markdown_description":"SECRET-DESCRIPTION","status":{"status":"to do"},"list":{"id":"777","name":"Özel"},"locations":[]}"#;
const TASK: &str = r#"{"id":"86c2fr7wd","name":"CSV dışa aktarımını akışa çevir","markdown_description":"SECRET-DESCRIPTION","status":{"status":"to do"},"list":{"id":"901","name":"Sprint 51"}}"#;

/// ClickUp's stand-in: a task's own address gets `task`, any other `list`; each request's first
/// line is handed over before it is answered.
fn clickup(list: &'static str, task: &'static str) -> (String, Receiver<String>) {
    clickup_turning(list, list, task)
}

/// `clickup`, whose list answers `list` the first two times (its tasks, the user's) and `later`
/// from then on.
fn clickup_turning(list: &'static str, later: &'static str, task: &'static str) -> (String, Receiver<String>) {
    let socket = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", socket.local_addr().unwrap());
    let (heard, requests) = channel();
    std::thread::spawn(move || {
        let mut lists = 0;
        for stream in socket.incoming().flatten() {
            let mut reader = BufReader::new(stream);
            let mut first = String::new();
            let _ = reader.read_line(&mut first);
            let mut length = 0;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap_or(0);
                }
            }
            // Read whole: Windows resets a connection closed over a body left unread, and the answer
            // is lost with it.
            let _ = reader.read_exact(&mut vec![0; length]);
            let body = if first.starts_with("GET /task/") {
                task
            } else {
                lists += 1;
                if lists > 2 { later } else { list }
            };
            // Heard before it is answered: a call that came back has its requests in the channel.
            if heard.send(first).is_err() {
                break;
            }
            let _ = write!(reader.get_mut(), "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
        }
    });
    (address, requests)
}

/// Delta on, reading as `reads` says, its cards made by itself; the three integrations on or off
/// (`on`). Written straight into the settings, so that no calendar of this Mac is read.
fn delta(pad: &Paddock, reads: AssistantReads, on: bool) {
    let mut inner = pad.core.lock();
    inner.settings.assistant = AssistantSettings { on: true, reads, allow: AssistantAllow { board: "self".into(), ..AssistantAllow::default() }, ..AssistantSettings::default() };
    let integrations = &mut inner.settings.integrations;
    integrations.clickup.on = on;
    integrations.calendar.on = on;
    integrations.mail.on = on;
}

fn all(on: bool) -> AssistantReads {
    AssistantReads { clickup: on, calendar: on, mail: on, gchat: on }
}

/// The local midnight of today, and of the day after tomorrow.
fn two_days() -> (u64, u64) {
    let now = now_ms();
    let (today, _, _) = crate::clock::local_day(now);
    let (_, after, _) = crate::clock::local_day(super::super::super::calendar::day_after(now));
    (today, after)
}

/// What each integration holds: `alpha` bound to ClickUp's list 901 at `api`, an event of today
/// read as Delta's calendar holds it, a mail in an INBOX. The mail's id for Delta.
fn held(pad: &Paddock, alpha: &str, api: &str) -> String {
    let bound = ProjectClickUp { list: "901".into(), name: "Sprint 51".into(), team: "9001".into(), team_name: "Gridwall".into(), ..ProjectClickUp::default() };
    pad.core.set_project_settings(alpha, ProjectSettings { clickup: Some(bound), ..ProjectSettings::default() });
    pad.core.clickup_at(api, TOKEN, 0);

    let (today, after) = two_days();
    let standup = RawEvent { id: "e1".into(), title: "Günlük toplantı".into(), start: today + 10 * 3_600_000, end: today + 10 * 3_600_000 + 1_800_000, calendar: "İş".into(), ..RawEvent::default() };
    super::super::super::calendar::hold_days(&mut pad.core.lock(), day_events(&[standup], today, after, &[]));

    pad.core.lock().settings.integrations.mail.accounts.push(MailAccount {
        id: ACCOUNT.into(),
        name: "İş".into(),
        address: "alex@example.org".into(),
        provider: MailProvider::Imap,
        on: true,
        ..MailAccount::default()
    });
    let mail = Header {
        uid: 3,
        message_id: Some("<a1@example.org>".into()),
        from: Addr { name: "Ayşe Demir".into(), address: "ayse@example.org".into() },
        subject: "Webhook 500 veriyor".into(),
        date: i64::try_from(now_ms()).unwrap(),
        snippet: "Staging'de webhook çağrıları 500 dönüyor.".into(),
        ..Header::default()
    };
    pad.core.mail_hold_inbox(ACCOUNT, vec![mail]);
    pad.core.lock().settings.integrations.mail.on = true;
    let (mails, _) = pad.core.mail_pilot_list(None, false, 10).unwrap();
    mails[0].id.clone()
}

fn run(pad: &Paddock, tool: &'static str, args: Value) -> Reply {
    pad.core.pilot_run(Agent::Claude, tool, SESSION, &args, true).0
}

/// Each source is read only while Delta's switch for it and the integration itself are on: with
/// either off, every one of its tools (its cards too) asks nothing, hands over nothing and makes
/// nothing, and no card of Delta's offers it. On, the same calls read.
#[test]
fn an_integration_is_read_only_while_its_switch_and_itself_are_on() {
    let pad = paddock(true);
    let alpha = pad.project("alpha");
    let (api, requests) = clickup(TASKS, TASK);
    let mail = held(&pad, &alpha, &api);
    let calls = || {
        [
            ("clickup_tasks", json!({})),
            ("clickup_task", json!({ "task": "86c2fr7wd" })),
            ("clickup_card", json!({ "project": "alpha", "task": "86c2fr7wd" })),
            ("calendar_events", json!({})),
            ("mail_list", json!({})),
            ("mail_read", json!({ "mail": mail })),
            ("mail_card", json!({ "project": "alpha", "mail": mail })),
        ]
    };
    let secrets = ["CSV dışa", "SECRET-DESCRIPTION", "Sprint 51", "Günlük toplantı", "Webhook 500", "ayse@example.org", "Staging"];

    for (reads, on) in [(all(false), true), (all(true), false)] {
        delta(&pad, reads.clone(), on);
        for (tool, args) in calls() {
            let reply = run(&pad, tool, args);
            assert!(reply.error, "{tool} answered with reads {reads:?}, integrations on {on}: {}", reply.text);
            assert!(secrets.iter().all(|secret| !reply.text.contains(secret)), "{tool}: {}", reply.text);
        }
        let card = json!({ "title": "Kart", "actions": [{ "tool": "mail_card", "project": "alpha", "args": { "mail": mail }, "label": "Postadan kart" }] });
        assert!(run(&pad, "propose", card).error, "a card offered what it couldn't read");
    }
    assert!(requests.recv_timeout(QUIET).is_err(), "ClickUp was asked while Delta couldn't read it");
    assert!(pad.cards().is_empty(), "a card was made of what Delta couldn't read");
    assert!(pad.core.snapshot().assistant.proposal.is_none());

    // One source's switch reads that source alone.
    delta(&pad, AssistantReads { clickup: true, ..all(false) }, true);
    assert!(run(&pad, "mail_list", json!({})).error);
    assert!(!run(&pad, "clickup_tasks", json!({})).error);
    requests.recv_timeout(WAIT).expect("ClickUp is asked once it may be");

    delta(&pad, all(true), true);
    assert!(run(&pad, "calendar_events", json!({ "day": "today" })).text.contains("Günlük toplantı"));
    let listed = run(&pad, "mail_list", json!({ "unread": true }));
    assert!(listed.text.contains("Webhook 500 veriyor") && listed.text.contains(&mail), "{}", listed.text);
}

/// A list of tasks carries no description; one task is read whole only when it is one a bound
/// list was read to hold, and taken onto the board only of a project bound to that list. Nothing
/// is asked of ClickUp for any other task.
#[test]
fn clickup_reads_no_description_and_nothing_past_the_bound_lists() {
    let pad = paddock(true);
    let alpha = pad.project("alpha");
    pad.project("beta");
    let (api, requests) = clickup(TASKS, TASK);
    held(&pad, &alpha, &api);
    delta(&pad, all(true), true);

    // Never read in a bound list: not asked for.
    for tool in ["clickup_task", "clickup_card"] {
        let reply = run(&pad, tool, json!({ "task": "86c2fr7wd", "project": "alpha" }));
        assert!(reply.error && !reply.text.contains("SECRET"), "{tool}: {}", reply.text);
    }
    assert!(requests.recv_timeout(QUIET).is_err(), "a task no bound list holds was asked for");

    let listed = run(&pad, "clickup_tasks", json!({}));
    assert!(!listed.error && listed.text.contains("86c2fr7wd · CSV dışa aktarımını akışa çevir · status: to do"), "{}", listed.text);
    assert!(!listed.text.contains("SECRET-DESCRIPTION"), "a list carried a description: {}", listed.text);
    let asked: Vec<String> = requests.try_iter().collect();
    assert!(asked.iter().all(|request| request.starts_with("GET /list/901/task?")), "{asked:?}");

    // Another task's id, and the task onto a project bound to no list: nothing is asked.
    assert!(run(&pad, "clickup_task", json!({ "task": "86c2zzzzz" })).error);
    assert!(run(&pad, "clickup_card", json!({ "task": "86c2fr7wd", "project": "beta" })).error);
    assert!(requests.recv_timeout(QUIET).is_err());
    assert!(pad.cards().is_empty());

    let one = run(&pad, "clickup_task", json!({ "task": "86c2fr7wd" }));
    assert!(!one.error && one.text.contains("SECRET-DESCRIPTION"), "{}", one.text);
    assert!(requests.recv_timeout(WAIT).unwrap().starts_with("GET /task/86c2fr7wd"));
}

/// What an agent writes to a card's task is there for everyone at once: nothing is, whatever the
/// board's row says, that the user didn't tick on Delta's card; and over the radio, its switch on,
/// only the task of a card of the caller's own project is reached, a subtask or a comment only
/// where it was found under that very task. A refused call writes nothing.
#[test]
fn a_cards_task_is_written_to_only_where_it_is_let() {
    let pad = paddock(true);
    let (alpha, beta) = (pad.project("alpha"), pad.project("beta"));
    let (api, requests) = clickup(TASKS, TASK);
    held(&pad, &alpha, &api);
    delta(&pad, all(true), true);
    assert!(!run(&pad, "clickup_tasks", json!({})).error);
    assert!(!run(&pad, "clickup_card", json!({ "project": "alpha", "task": "86c2fr7wd" })).error);
    let card = pad.core.board_state()[0].id.clone();
    let wrote = |requests: &Receiver<String>| requests.try_iter().filter(|request| !request.starts_with("GET ")).collect::<Vec<_>>();

    let acts = [
        ("clickup_comment", json!({ "project": "alpha", "card": card, "text": "Bitti." })),
        ("clickup_subtask", json!({ "project": "alpha", "card": card, "name": "Yeni" })),
        ("clickup_check", json!({ "project": "alpha", "card": card, "name": "Yeni" })),
        ("clickup_set", json!({ "project": "alpha", "card": card, "status": "to do" })),
    ];
    for (tool, args) in &acts {
        let reply = pad.core.pilot_run(Agent::Claude, tool, SESSION, args, false).0;
        assert!(reply.error && reply.text.contains("propose card"), "{tool}: {}", reply.text);
    }
    let long = json!({ "title": "Yorum?", "actions": [{ "tool": "clickup_comment", "project": "alpha", "args": { "card": card, "text": "a".repeat(700) }, "label": "Yorum" }] });
    assert!(run(&pad, "propose", long).error, "a comment was offered that the card can't show whole");

    let words = json!({ "card": card, "text": "Bitti." });
    assert!(pad.call(&alpha, "clickup_comment", words.clone()).text.contains("switched this tool off"));
    for tool in ["clickup_read", "clickup_comment", "clickup_subtask"] {
        pad.core.radio_tool(tool, true).unwrap();
        assert!(pad.call(&beta, tool, json!({ "card": card, "text": "Bitti.", "name": "Yeni" })).text.contains("no such card"), "{tool}");
    }
    assert!(pad.call(&alpha, "clickup_comment", json!({ "card": card, "subtask": "86c2zzzzz", "text": "Bitti." })).text.contains("isn't a subtask"));
    assert!(pad.call(&alpha, "clickup_comment", json!({ "card": card, "reply_to": "458", "text": "Bitti." })).text.contains("latest comments"));
    // Delta's card showed another task than the card holds by now.
    let shown = json!({ "project": "alpha", "card": card, "text": "Bitti.", "bound": "86c2other" });
    assert!(pad.core.pilot_run(Agent::Claude, "clickup_comment", SESSION, &shown, true).0.text.contains("another ClickUp task"));
    assert_eq!(wrote(&requests), Vec::<String>::new());

    assert!(!pad.call(&alpha, "clickup_comment", words).error);
    let went = wrote(&requests);
    assert!(went.len() == 1 && went[0].starts_with("POST /task/86c2fr7wd/comment "), "{went:?}");
}

/// A task moved out of the bound list since Delta listed it isn't Delta's any more: its
/// description is handed to no one and no card is made of it.
#[test]
fn a_task_moved_out_of_the_bound_list_is_not_read() {
    let pad = paddock(true);
    let alpha = pad.project("alpha");
    let (api, _requests) = clickup_turning(TASKS, NO_TASKS, MOVED);
    held(&pad, &alpha, &api);
    delta(&pad, all(true), true);
    pad.core.lock().settings.integrations.mail.on = false;

    // The account's own tasks are asked for apart, so the list answers twice.
    assert!(run(&pad, "clickup_tasks", json!({})).text.contains("86c2fr7wd"));
    let mut tools = vec![("clickup_card", json!({ "task": "86c2fr7wd", "project": "alpha" })), ("clickup_task", json!({ "task": "86c2fr7wd" }))];
    for (tool, args) in tools.drain(..) {
        let reply = run(&pad, tool, args);
        assert!(reply.error && !reply.text.contains("SECRET"), "{tool}: {}", reply.text);
    }
    assert!(pad.cards().is_empty());
}

/// Delta is given an event's title, times, calendar and the service of a meeting the Overview's
/// read found, nothing of its link, place or notes; a declined or a cancelled event, and one of
/// another day, isn't there.
#[test]
fn the_calendar_gives_delta_no_link_place_or_notes() {
    let pad = paddock(true);
    delta(&pad, all(true), true);
    let (today, after) = two_days();
    let now = now_ms();
    let event = |title: &str, start: u64| RawEvent { id: title.into(), title: title.into(), start, end: start + 1_800_000, calendar: "İş".into(), ..RawEvent::default() };
    let soon = now.clamp(today, after - 3_600_000);
    let raw = vec![
        RawEvent {
            location: Some("Kat 3, Gizli oda".into()),
            notes: Some("Gündem: SECRET-AGENDA\nJoin: https://meet.google.com/abc-defg-hij".into()),
            ..event("Günlük toplantı", soon)
        },
        RawEvent { declined: true, ..event("Reddedilen", soon) },
        RawEvent { cancelled: true, ..event("İptal edilen", soon) },
        RawEvent { all_day: true, end: today + 24 * 3_600_000, ..event("Şirket gezisi", today) },
        event("Gelecek hafta", after + 5 * 24 * 3_600_000),
    ];
    let meetings = crate::calendar::meetings(raw.clone(), now);
    super::super::super::calendar::hold_days(&mut pad.core.lock(), day_events(&raw, today, after, &meetings));

    let told = run(&pad, "calendar_events", json!({ "day": "both" }));
    assert!(!told.error, "{}", told.text);
    assert!(told.text.contains("Günlük toplantı · calendar: İş · meeting on Meet"), "{}", told.text);
    assert!(told.text.contains("all day · Şirket gezisi"), "{}", told.text);
    for kept in ["meet.google.com", "abc-defg-hij", "Gizli oda", "SECRET-AGENDA", "Reddedilen", "İptal edilen", "Gelecek hafta"] {
        assert!(!told.text.contains(kept), "{kept}: {}", told.text);
    }
}

/// A card made of a mail takes its subject, and its text only when Delta was told to put it in;
/// a mail a card holds already makes no second one.
#[test]
fn a_mail_card_takes_its_text_only_when_asked() {
    let pad = paddock(true);
    let alpha = pad.project("alpha");
    let beta = pad.project("beta");
    let (api, _requests) = clickup(TASKS, TASK);
    let mail = held(&pad, &alpha, &api);
    delta(&pad, all(true), true);
    pad.core.mail_hold_body(&mail, "SECRET-TEXT of the mail");

    assert!(!run(&pad, "mail_card", json!({ "project": "alpha", "mail": mail })).error);
    assert!(run(&pad, "mail_card", json!({ "project": "beta", "mail": mail, "with_text": true })).error, "a second card of one mail");
    let cards = pad.core.board_state();
    assert_eq!(cards.len(), 1);
    assert_eq!((cards[0].path.as_str(), cards[0].title.as_str(), cards[0].note.as_str()), (alpha.as_str(), "Webhook 500 veriyor", ""));

    pad.core.board_delete(&cards[0].id);
    assert!(!run(&pad, "mail_card", json!({ "project": "beta", "mail": mail, "with_text": true })).error);
    let card = pad.core.board_state().into_iter().find(|card| card.path == beta).unwrap();
    assert!(card.note.contains("SECRET-TEXT"), "{}", card.note);
    assert!(card.mail.is_some(), "the card is bound to its mail");
}
