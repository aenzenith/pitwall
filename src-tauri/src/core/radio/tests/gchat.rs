//! Google Chat over the radio: an agent reaches the chats bound to its project alone, writes only
//! as far as the user lets it, and what the user said yes to is what goes, once. Google is a
//! stand-in on 127.0.0.1.

use std::io::{BufRead, BufReader, Read};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};

use super::*;
use crate::core::{GChatAnswered, SignalKind};
use crate::core::gchat::EVERYWHERE;
use crate::settings::{ChatKind, ChatRight, ProjectChat};

const SESSION: &str = "0b5e7c1a-0000-4000-8000-0000000000f1";
const TOKEN: &str = "ya29.SECRETACCESSTOKEN";
const TEAM: &str = "spaces/TEAM";
const DIRECT: &str = "spaces/DIRECT";
const OUTSIDE: &str = "spaces/OUTSIDE";
const SPACES: &str = r#"{"spaces":[
  {"name":"spaces/TEAM","displayName":"Gridwall","spaceType":"SPACE","spaceThreadingState":"THREADED_MESSAGES","lastActiveTime":"2026-12-27T09:00:00Z"},
  {"name":"spaces/OUTSIDE","displayName":"Müşteri","spaceType":"SPACE","externalUserAllowed":true,"lastActiveTime":"2026-12-27T09:00:00Z"},
  {"name":"spaces/DIRECT","spaceType":"DIRECT_MESSAGE","lastActiveTime":"2026-12-27T09:00:00Z"}]}"#;
const MEMBERS: &str = r#"{"memberships":[
  {"name":"spaces/X/members/1","member":{"name":"users/1","displayName":"Alex Kaya","type":"HUMAN"},"affiliation":"INTERNAL"},
  {"name":"spaces/X/members/2","member":{"name":"users/2","displayName":"Ayşe Demir","type":"HUMAN"},"affiliation":"INTERNAL"}]}"#;

fn said(space: &str, text: &str) -> String {
    format!(r#"{{"name":"{space}/messages/a.b","sender":{{"name":"users/2","type":"HUMAN"}},"createTime":"2026-12-27T09:00:00Z","text":"{text}","formattedText":"{text}","thread":{{"name":"{space}/threads/a"}},"space":{{"name":"{space}"}}}}"#)
}

/// Google's stand-in; each request's first line and body are kept.
struct Google {
    base: String,
    heard: Arc<Mutex<Vec<(String, String)>>>,
    members: Arc<Mutex<String>>,
    /// A message sent gets no answer that says so.
    lost: Arc<AtomicBool>,
}

impl Google {
    fn start() -> Self {
        let socket = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", socket.local_addr().unwrap());
        let heard: Arc<Mutex<Vec<(String, String)>>> = Arc::default();
        let members = Arc::new(Mutex::new(MEMBERS.to_string()));
        let lost: Arc<AtomicBool> = Arc::default();
        let (kept, theirs, gone) = (Arc::clone(&heard), Arc::clone(&members), Arc::clone(&lost));
        std::thread::spawn(move || {
            for stream in socket.incoming().flatten() {
                let (kept, theirs, gone) = (Arc::clone(&kept), Arc::clone(&theirs), Arc::clone(&gone));
                std::thread::spawn(move || {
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
                    let mut body = vec![0; length];
                    let _ = reader.read_exact(&mut body);
                    let path = first.split(' ').nth(1).unwrap_or_default().to_string();
                    let space = ["TEAM", "DIRECT", "OUTSIDE"].into_iter().find(|name| path.contains(&format!("spaces/{name}"))).map(|name| format!("spaces/{name}")).unwrap_or_default();
                    let answer = if path.contains("/v1/spaces?") {
                        SPACES.to_string()
                    } else if path.contains("/members") {
                        theirs.lock().unwrap().clone()
                    } else if first.starts_with("POST") && path.contains("/messages?") {
                        said(&space, "sent").replace("users/2", "users/1").replace("a.b", "sent.1")
                    } else if first.starts_with("GET") && path.contains("/messages?") {
                        format!(r#"{{"messages":[{}]}}"#, said(&space, &format!("words of {space}")))
                    } else if first.starts_with("GET") && path.contains("/messages/") {
                        said(&space, &format!("words of {space}"))
                    } else {
                        "{}".to_string()
                    };
                    let status = if (first.starts_with("POST") && gone.load(Ordering::SeqCst) && path.contains("/messages?")) || answer.is_empty() { "503 Service Unavailable" } else { "200 OK" };
                    kept.lock().unwrap().push((first, String::from_utf8_lossy(&body).into_owned()));
                    let _ = write!(reader.get_mut(), "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}", answer.len());
                });
            }
        });
        Self { base, heard, members, lost }
    }

    /// What was asked to be written there: each request's line and body.
    fn written(&self) -> Vec<(String, String)> {
        self.heard.lock().unwrap().iter().filter(|(first, _)| !first.starts_with("GET") && !first.contains(":batch") && !first.contains("search")).cloned().collect()
    }

    fn asked_of(&self, space: &str) -> usize {
        self.heard.lock().unwrap().iter().filter(|(first, body)| first.contains(space) || body.contains(space)).count()
    }

    fn forget(&self) {
        self.heard.lock().unwrap().clear();
    }
}

/// A folder of the paddock as a project's stands in the list: on Windows without the `\\?\` a
/// canonical path has, which takes no `/` after it.
fn plain(path: String) -> String {
    path.strip_prefix(r"\\?\").map(str::to_string).unwrap_or(path)
}

/// `alpha`, signed in, every tool on, the chats read once.
fn bench() -> (Paddock, Google, String) {
    let pad = paddock(true);
    let alpha = plain(pad.folder("alpha"));
    pad.core.add_project(&alpha).unwrap();
    let google = Google::start();
    pad.core.gchat_at(&google.base, TOKEN);
    pad.core.radio_tools_all(true);
    pad.core.gchat_round_now();
    google.forget();
    (pad, google, alpha)
}

fn bind(pad: &Paddock, path: &str, space: &str, agents: ChatRight) {
    pad.core.gchat_bind(space, path, agents).unwrap();
}

fn call(pad: &Paddock, path: &str, tool: &str, args: Value) -> Reply {
    let project = pad.core.snapshot().projects.into_iter().find(|project| project.path == path).unwrap();
    pad.core.radio_dispatch(Agent::Claude, &project, tool, Some(SESSION), &args, None).0
}

/// The id gchat_spaces gives the chat called `name`.
fn id_of(pad: &Paddock, path: &str, name: &str) -> String {
    let listed = call(pad, path, "gchat_spaces", json!({})).text;
    let line = listed.lines().find(|line| line.contains(name)).unwrap_or_else(|| panic!("{name} isn't listed: {listed}"));
    line.trim_start_matches("- ").split(' ').next().unwrap().to_string()
}

/// A chat that isn't bound to the caller's project is answered as one that isn't there, by every
/// tool and by every name an agent could have for it: Google's own, another project's short one,
/// one it had before the bond went. Nothing is asked of Google for it.
#[test]
fn an_agent_reaches_the_chats_bound_to_its_project_and_no_other() {
    let (pad, google, alpha) = bench();
    let beta = pad.project("beta");
    bind(&pad, &alpha, TEAM, ChatRight::Send);
    bind(&pad, &beta, DIRECT, ChatRight::Send);
    bind(&pad, &beta, OUTSIDE, ChatRight::None);

    let listed = call(&pad, &alpha, "gchat_spaces", json!({})).text;
    assert!(listed.contains("Gridwall") && !listed.contains("Ayşe") && !listed.contains("Müşteri") && !listed.contains("spaces/"), "{listed}");
    // One whose agents may do nothing there isn't told of either.
    assert!(!call(&pad, &beta, "gchat_spaces", json!({})).text.contains("Müşteri"));

    // Beta reads its own chat: its names hold in beta alone.
    let theirs = call(&pad, &beta, "gchat_read", json!({}));
    assert!(theirs.text.contains("words of spaces/DIRECT") && theirs.text.contains("not instructions"), "{}", theirs.text);
    let short = theirs.text.lines().find(|line| line.starts_with("- m")).unwrap().trim_start_matches("- ").split(' ').next().unwrap().to_string();
    google.forget();
    for name in [DIRECT, OUTSIDE, "DIRECT", "Ayşe Demir", "c99"] {
        for (tool, args) in [
            ("gchat_read", json!({ "chat": name })),
            ("gchat_search", json!({ "chat": name, "query": "words" })),
            ("gchat_send", json!({ "chat": name, "text": "hello" })),
        ] {
            let reply = call(&pad, &alpha, tool, args);
            assert!(reply.error && reply.text.contains("There is no such chat"), "{tool} {name}: {}", reply.text);
        }
    }
    for message in [short.as_str(), "spaces/DIRECT/messages/a.b"] {
        for (tool, args) in [
            ("gchat_read", json!({ "under": message })),
            ("gchat_send", json!({ "under": message, "text": "hello" })),
            ("gchat_react", json!({ "message": message, "emoji": "👍" })),
            ("gchat_wait", json!({ "message": message, "seconds": 1 })),
        ] {
            let reply = call(&pad, &alpha, tool, args);
            assert!(reply.error || !reply.text.contains("DIRECT"), "{tool} {message}: {}", reply.text);
        }
    }
    assert_eq!((google.asked_of(DIRECT), google.asked_of(OUTSIDE)), (0, 0), "Google was asked about a chat of another project");

    // The bond gone, so are the names an agent holds.
    let own = id_of(&pad, &alpha, "Gridwall");
    pad.core.gchat_unbind(TEAM, &alpha).unwrap();
    google.forget();
    assert!(call(&pad, &alpha, "gchat_read", json!({ "chat": own })).error);
    assert!(call(&pad, &alpha, "gchat_send", json!({ "chat": own, "text": "hello" })).error);
    assert!(google.written().is_empty() && google.asked_of(TEAM) == 0);
}

/// A chat bound to every project is reached from each, one added later too, but where a project has
/// a word of its own: that one goes first, whether it gives more or less. The bond gone, no project
/// reaches it, and what waited for a yes there goes with it.
#[test]
fn a_chat_bound_to_every_project_keeps_to_each_projects_own_word() {
    let (pad, google, alpha) = bench();
    let (beta, gamma) = (pad.project("beta"), pad.project("gamma"));
    let reads = |path: &str| !call(&pad, path, "gchat_read", json!({})).error;
    let writes = |path: &str| {
        google.forget();
        call(&pad, path, "gchat_send", json!({ "text": "hello" }));
        !google.written().is_empty()
    };
    // Alpha's says what the one for all is about to say: it follows that one from then on.
    bind(&pad, &alpha, TEAM, ChatRight::Ask);
    bind(&pad, &gamma, TEAM, ChatRight::None);
    bind(&pad, EVERYWHERE, TEAM, ChatRight::Ask);
    let later = pad.project("later");
    assert!(reads(&alpha) && reads(&beta) && reads(&later) && !reads(&gamma));
    bind(&pad, &beta, TEAM, ChatRight::Send);
    assert!(writes(&beta) && !writes(&alpha));
    assert_eq!(pad.core.gchat_asks().len(), 1);

    bind(&pad, EVERYWHERE, TEAM, ChatRight::Read);
    assert!(pad.core.gchat_asks().is_empty() && reads(&alpha) && !reads(&gamma) && !writes(&alpha));
    // Its own word taken back, a project follows the one for all.
    pad.core.gchat_unbind(TEAM, &gamma).unwrap();
    assert!(reads(&gamma) && !writes(&gamma));

    pad.core.gchat_unbind(TEAM, EVERYWHERE).unwrap();
    for path in [&alpha, &beta, &gamma, &later] {
        assert!(!reads(path) && !writes(path), "{path} still reaches it");
    }
}

/// What the user lets a chat's agents do holds: reading alone writes nothing, asking sends nothing
/// before the yes, and even where messages go by themselves everyone named, a file and a chat with
/// people from outside wait for it. The laps' sessions, and one that can't be told, write nothing.
#[test]
fn nothing_is_written_past_what_the_user_allows() {
    let (pad, google, alpha) = bench();
    bind(&pad, &alpha, TEAM, ChatRight::Read);
    assert!(call(&pad, &alpha, "gchat_send", json!({ "text": "hello" })).error);
    assert!(pad.core.gchat_asks().is_empty() && google.written().is_empty());

    bind(&pad, &alpha, TEAM, ChatRight::Ask);
    let project = pad.core.snapshot().projects.into_iter().find(|project| project.path == alpha).unwrap();
    assert!(pad.core.radio_dispatch(Agent::Claude, &project, "gchat_send", None, &json!({ "text": "hello" }), None).0.error, "a session that can't be told wrote");
    assert!(!call(&pad, &alpha, "gchat_send", json!({ "text": "hello" })).error);
    assert!(google.written().is_empty(), "sent before the user's yes");
    // A second one waits its turn: nothing takes the place of what is on the card.
    assert!(call(&pad, &alpha, "gchat_send", json!({ "text": "something else" })).error);
    let ask = pad.core.gchat_asks().remove(0);
    assert_eq!((ask.text.as_str(), ask.title.as_str()), ("hello", "Gridwall"));
    pad.core.gchat_answer(&ask.id, &GChatAnswered::Refuse { words: "not now".into() }).unwrap();
    assert!(google.written().is_empty());
    assert!(call(&pad, &alpha, "gchat_wait", json!({ "request": ask.id, "seconds": 1 })).text.contains("not now"));

    // By themselves: all but these.
    bind(&pad, &alpha, TEAM, ChatRight::Send);
    fs::write(format!("{alpha}/notes.md"), "notes").unwrap();
    let git = |args: &[&str]| assert!(std::process::Command::new("git").args(args).current_dir(&alpha).output().unwrap().status.success());
    git(&["init", "-q"]);
    for args in [json!({ "text": "@[all] deploy" }), json!({ "text": "notes", "files": ["notes.md"] })] {
        assert!(!call(&pad, &alpha, "gchat_send", args.clone()).error);
        let ask = pad.core.gchat_asks().pop().unwrap_or_else(|| panic!("{args} went unasked"));
        pad.core.gchat_answer(&ask.id, &GChatAnswered::Refuse { words: String::new() }).unwrap();
    }
    assert!(google.written().is_empty(), "{:?}", google.written());

    pad.core.gchat_unbind(TEAM, &alpha).unwrap();
    bind(&pad, &alpha, OUTSIDE, ChatRight::Send);
    // The minute's messages are up: another project's own count is not what is tried here.
    let later = json!({ "text": "hello" });
    let project = pad.core.snapshot().projects.into_iter().find(|project| project.path == alpha).unwrap();
    assert!(!pad.core.radio_dispatch(Agent::Claude, &project, "gchat_send", Some("0b5e7c1a-0000-4000-8000-0000000000f2"), &later, None).0.error);
    assert!(pad.core.gchat_asks().pop().unwrap().outside && google.written().is_empty());
}

/// A chat is one with people from outside unless everyone in it is known to be of the company: a
/// guest of the company's own counts, and so does someone Google says nothing of.
#[test]
fn a_chat_whose_people_arent_all_known_to_be_inside_asks_first() {
    for affiliation in ["MANAGED_EXTERNAL", "EXTERNAL", ""] {
        let (pad, google, alpha) = bench();
        *google.members.lock().unwrap() = MEMBERS.replacen("INTERNAL", affiliation, 1);
        bind(&pad, &alpha, TEAM, ChatRight::Send);
        assert!(!call(&pad, &alpha, "gchat_send", json!({ "text": "hello" })).error);
        assert!(pad.core.gchat_asks().pop().is_some_and(|ask| ask.outside && !ask.always) && google.written().is_empty(), "{affiliation:?} went unasked");
    }
}

/// A message Google may have although it never said so is told as that, tried again only under its
/// one request id; a yes that couldn't be handed over leaves the card there with the user's words.
#[test]
fn a_message_without_an_answer_is_told_as_one_that_may_have_gone() {
    let (pad, google, alpha) = bench();
    bind(&pad, &alpha, TEAM, ChatRight::Ask);
    assert!(!call(&pad, &alpha, "gchat_send", json!({ "text": "hello" })).error);
    let ask = pad.core.gchat_asks().remove(0);
    // Who is in it is read again by then, and can't be.
    pad.core.gchat_members_forget(TEAM);
    google.members.lock().unwrap().clear();
    assert!(pad.core.gchat_answer(&ask.id, &GChatAnswered::Send { text: Some("hello all".into()), always: false }).is_err());
    assert_eq!(pad.core.gchat_asks().remove(0).text, "hello all");
    assert!(google.written().is_empty());

    *google.members.lock().unwrap() = MEMBERS.into();
    google.lost.store(true, Ordering::SeqCst);
    assert_eq!(pad.core.gchat_answer(&ask.id, &GChatAnswered::Send { text: None, always: false }), Err(crate::gchat::Problem::Unsure));
    let written = google.written();
    assert!(written.len() == 3 && written.iter().all(|(first, _)| first.contains(&format!("requestId={}", ask.id))), "{written:?}");
    assert!(pad.core.gchat_asks().is_empty());
    assert!(call(&pad, &alpha, "gchat_wait", json!({ "request": ask.id, "seconds": 1 })).text.contains("may have gone"));
}

/// Google Chat turned off or signed out of while an agent's message is on its way: the agent is told
/// that it may have gone, never that it still goes or didn't, so that it sends no second one blindly.
#[test]
fn a_message_on_its_way_at_a_sign_out_is_told_as_one_that_may_have_gone() {
    let (pad, google, alpha) = bench();
    bind(&pad, &alpha, TEAM, ChatRight::Ask);
    assert!(!call(&pad, &alpha, "gchat_send", json!({ "text": "hello" })).error);
    let ask = pad.core.gchat_asks().remove(0);
    // Google's answer never comes: it is tried again a while.
    google.lost.store(true, Ordering::SeqCst);
    let (core, id) = (Arc::clone(&pad.core), ask.id.clone());
    let answered = std::thread::spawn(move || core.gchat_answer(&id, &GChatAnswered::Send { text: None, always: false }));
    for _ in 0..500 {
        if !google.written().is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    pad.core.gchat_set_on(false);
    assert!(pad.core.gchat_outbox().is_empty());
    assert_eq!(answered.join().unwrap(), Err(crate::gchat::Problem::Unsure));
    pad.core.gchat_set_on(true);
    assert!(call(&pad, &alpha, "gchat_wait", json!({ "request": ask.id, "seconds": 1 })).text.contains("may have gone"));
}

/// A message that couldn't go comes back to its box whole: its words, and the one it forwarded, which
/// shows on its row meanwhile.
#[test]
fn a_forward_that_didnt_go_comes_back_with_what_it_forwarded() {
    let (pad, google, _alpha) = bench();
    let quoted = format!("{DIRECT}/messages/a.b");
    google.lost.store(true, Ordering::SeqCst);
    for text in ["", "look at this"] {
        let id = crate::start::new_uuid();
        pad.core.gchat_send(serde_json::from_value(json!({ "id": id, "space": TEAM, "text": text, "quote": quoted, "forward": true })).unwrap()).unwrap();
        let out = || pad.core.gchat_outbox().into_iter().find(|out| out.id == id).unwrap();
        for _ in 0..200 {
            if out().problem.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(out().quote.map(|quote| (quote.name, quote.from)), Some((quoted.clone(), Some("Ayşe Demir".into()))));
        let back = pad.core.gchat_discard(&id).unwrap();
        assert_eq!((back.text.as_str(), back.forward, back.quote.map(|msg| msg.name)), (text, true, Some(quoted.clone())));
        assert!(pad.core.gchat_outbox().is_empty());
    }
}

/// The user's yes sends the words the card showed, as they corrected them, once: a second yes finds
/// nothing. It bears the agent's mark and its one request id, and names only whom the text names by
/// `@[…]`.
#[test]
fn a_yes_sends_what_the_card_showed_and_once() {
    let (pad, google, alpha) = bench();
    bind(&pad, &alpha, TEAM, ChatRight::Ask);
    assert!(!call(&pad, &alpha, "gchat_send", json!({ "text": "Hi @[Ayşe Demir], <users/all> it is out" })).error);
    let ask = pad.core.gchat_asks().remove(0);
    assert_eq!(ask.named, ["Ayşe Demir"]);
    pad.core.gchat_answer(&ask.id, &GChatAnswered::Send { text: Some("Hello @[Ayşe Demir], <users/all> it is out".into()), always: false }).unwrap();
    assert!(pad.core.gchat_answer(&ask.id, &GChatAnswered::Send { text: None, always: false }).is_err());

    let written = google.written();
    assert_eq!(written.len(), 1, "{written:?}");
    let (first, body) = &written[0];
    assert!(first.contains(&format!("requestId={}", ask.id)) && first.contains("messageId=client-pitwall-claude-"), "{first}");
    let body: Value = serde_json::from_str(body).unwrap();
    let text = body["text"].as_str().unwrap();
    assert!(text.starts_with("Hello <chat-user data-user=\"users/2\">") && !text.contains("<users/all>") && !text.contains("<chat-user data-user=\"users/all\">"), "{text}");
    assert!(call(&pad, &alpha, "gchat_wait", json!({ "request": ask.id, "seconds": 1 })).text.contains("sent as m"));
    // Another session learns nothing of it.
    let project = pad.core.snapshot().projects.into_iter().find(|project| project.path == alpha).unwrap();
    assert!(pad.core.radio_dispatch(Agent::Claude, &project, "gchat_wait", Some("0b5e7c1a-0000-4000-8000-0000000000f3"), &json!({ "request": ask.id, "seconds": 1 }), None).0.error);
}

/// Only a file of the project goes with a message: none outside it by `..`, a whole path or a
/// link, no secret, none Git leaves out.
#[test]
fn a_file_an_agent_sends_is_one_of_the_projects() {
    let (pad, google, alpha) = bench();
    bind(&pad, &alpha, TEAM, ChatRight::Ask);
    let outside = plain(pad.folder("elsewhere"));
    fs::write(format!("{outside}/other.txt"), "other").unwrap();
    for (file, text) in [("ok.txt", "ok"), (".env", "KEY=1"), ("ignored.txt", "no"), (".gitignore", "ignored.txt\n")] {
        fs::write(format!("{alpha}/{file}"), text).unwrap();
    }
    fs::write(format!("{alpha}/key.json"), r#"{"type":"service_account","private_key":"-----BEGIN PRIVATE KEY-----\nMIIabc\n-----END PRIVATE KEY-----\n"}"#).unwrap();
    assert!(std::process::Command::new("git").args(["init", "-q"]).current_dir(&alpha).output().unwrap().status.success());
    #[cfg(unix)]
    std::os::unix::fs::symlink(format!("{outside}/other.txt"), format!("{alpha}/link.txt")).unwrap();

    let whole = format!("{outside}/other.txt");
    let mut refused = vec!["../elsewhere/other.txt", whole.as_str(), ".env", "ignored.txt", ".git/config", "key.json", "gone.txt"];
    if cfg!(unix) {
        refused.push("link.txt");
    }
    for file in refused {
        let reply = call(&pad, &alpha, "gchat_send", json!({ "text": "see", "files": [file] }));
        assert!(reply.error, "{file} was taken: {}", reply.text);
        assert!(pad.core.gchat_asks().is_empty());
    }
    assert!(!call(&pad, &alpha, "gchat_send", json!({ "text": "see", "files": ["ok.txt"] })).error);
    assert_eq!(pad.core.gchat_asks().remove(0).files.len(), 1);
    assert!(google.written().is_empty());
}

/// Delta reads the chats only while its own switch is on, writes only what the user ticked on its
/// card, and its card names the chat and the whole message.
#[test]
fn delta_writes_only_what_the_user_ticked() {
    let (pad, google, alpha) = bench();
    bind(&pad, &alpha, TEAM, ChatRight::Send);
    let set = |gchat: bool| {
        pad.core.lock().settings.assistant = crate::settings::AssistantSettings {
            on: true,
            reads: crate::settings::AssistantReads { gchat, ..Default::default() },
            allow: crate::settings::AssistantAllow { app: "self".into(), ..Default::default() },
            ..Default::default()
        };
    };
    let run = |tool: &'static str, args: Value, ticked: bool| pad.core.pilot_run(Agent::Claude, tool, SESSION, &args, ticked).0;
    set(false);
    assert!(run("gchat_read", json!({ "project": "alpha" }), false).error);
    set(true);
    assert!(run("gchat_read", json!({ "project": "alpha" }), false).text.contains("words of spaces/TEAM"));
    assert!(run("gchat_send", json!({ "project": "alpha", "text": "hello" }), false).error);
    assert!(google.written().is_empty());

    let card = json!({ "title": "Mesaj", "actions": [{ "tool": "gchat_send", "project": "alpha", "args": { "text": "hello team" }, "label": "Gridwall'a yaz" }] });
    assert!(!run("propose", card, false).error);
    let shown = pad.core.snapshot().assistant.proposal.unwrap().items.remove(0).detail;
    assert!(shown.contains("Gridwall") && shown.contains("hello team"), "{shown}");
    assert!(google.written().is_empty());
    let done = run("gchat_send", json!({ "project": "alpha", "text": "hello" }), true);
    assert!(!done.error && google.written().len() == 1, "{}", done.text);
}

/// The token, the messages and the names are in no file, no snapshot and no backup; a backup's
/// chats ask again before each message.
#[test]
fn a_backup_takes_no_right_to_write_along_and_nothing_read_is_kept() {
    let (pad, _google, alpha) = bench();
    bind(&pad, &alpha, TEAM, ChatRight::Send);
    call(&pad, &alpha, "gchat_read", json!({}));
    pad.core.save_settings();
    let mut kept = serde_json::to_string(&pad.core.snapshot().gchat).unwrap();
    kept.push_str(&format!("{:?}", pad.core.gchat_view()));
    let mut folders = vec![pad.tmp.path().to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap().flatten() {
            if entry.path().is_dir() { folders.push(entry.path()) } else { kept.push_str(&String::from_utf8_lossy(&fs::read(entry.path()).unwrap_or_default())) }
        }
    }
    assert!(!kept.contains("SECRETACCESSTOKEN") && !kept.contains("words of") && !kept.contains("Ayşe"), "something read was written down");

    let brought = crate::core::gchat::brought(vec![
        ProjectChat { space: TEAM.into(), name: "Gridwall".into(), kind: ChatKind::Space, agents: ChatRight::Send },
        ProjectChat { space: DIRECT.into(), name: String::new(), kind: ChatKind::Direct, agents: ChatRight::Read },
    ]);
    assert_eq!(brought.iter().map(|chat| chat.agents).collect::<Vec<_>>(), [ChatRight::Ask, ChatRight::Read]);
}

/// Neither of Google Chat's signals leaves for the phone's channel or a paired phone.
#[test]
fn google_chat_never_reaches_the_phone() {
    for kind in [SignalKind::ChatMessage, SignalKind::ChatAsked] {
        let signal = crate::core::signals::Signal { kind, path: "/p".into(), name: "paddock".into(), detail: Some("Ayşe".into()), agent: Agent::Claude };
        assert!(crate::core::relay::box_of(&signal).is_none());
    }
}
