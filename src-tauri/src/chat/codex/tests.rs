use super::*;

fn setup(mode: CodexChatMode) -> Setup {
    Setup { opening: Opening::New, cwd: "/tmp/project".into(), model: None, mode, effort: None, history: false, version: "1.0.0".into(), pilot: None }
}

/// The lines to Codex among `out`.
fn to_codex(out: &[Out]) -> Vec<Value> {
    out.iter().filter_map(|line| if let Out::Codex(line) = line { Some(line.clone()) } else { None }).collect()
}

fn to_core(out: &[Out]) -> Vec<Value> {
    out.iter().filter_map(|line| if let Out::Core(line) = line { Some(line.clone()) } else { None }).collect()
}

/// Accept a text message, either as a new turn or as steering of the turn under way, and let
/// Codex write it into the thread.
fn accepted_message(shim: &mut Shim, text: &str) -> Vec<Out> {
    let out = shim.heard_core(json!({ "type": "user", "uuid": new_uuid(), "message": { "role": "user", "content": [{ "type": "text", "text": text }] } }));
    let call = to_codex(&out).into_iter().find(|line| matches!(line["method"].as_str(), Some("turn/start" | "turn/steer"))).expect("the message is sent");
    assert!(!to_codex(&out).iter().any(|line| line["method"] == "thread/name/set"), "an unaccepted message names nothing");
    let unwritten = !shim.written;
    let mut out = shim.heard_codex(json!({ "id": call["id"], "result": { "turn": { "id": "turn-1", "status": "inProgress" } } }));
    let given_up = no_title(shim, &out);
    out.extend(given_up);
    // Codex 0.174.0 refuses a name while a new thread's rollout is still empty ("rollout … is
    // empty"), as it is right after `turn/start` in a Git repository.
    assert!(!unwritten || !to_codex(&out).iter().any(|line| line["method"] == "thread/name/set"), "nothing is named before Codex wrote the message");
    out.extend(written(shim));
    out
}

/// Codex gives no title (its configuration can't be read): the message's first words name the
/// thread.
fn no_title(shim: &mut Shim, out: &[Out]) -> Vec<Out> {
    to_codex(out).into_iter().filter(|line| line["method"] == "config/read").flat_map(|ask| shim.heard_codex(json!({ "id": ask["id"], "error": { "message": "no configuration" } }))).collect()
}

/// The title's ask through to its turn under way, from the reply that accepted the message: the
/// title's thread `title`, its turn `title-turn`; what went to Codex for it.
fn title_asked(shim: &mut Shim, out: &[Out], servers: Value) -> Vec<Value> {
    let read = to_codex(out).into_iter().find(|line| line["method"] == "config/read").expect("the title is asked for");
    let out = shim.heard_codex(json!({ "id": read["id"], "result": { "config": { "model": "gpt-6.1-sol", "mcp_servers": servers } } }));
    let thread = to_codex(&out).into_iter().find(|line| line["method"] == "thread/start").expect("its thread starts");
    let out = shim.heard_codex(json!({ "id": thread["id"], "result": { "thread": { "id": "title", "ephemeral": true }, "sandbox": { "type": "readOnly", "networkAccess": false } } }));
    let turn = to_codex(&out).into_iter().find(|line| line["method"] == "turn/start").expect("its turn starts");
    shim.heard_codex(json!({ "id": turn["id"], "result": { "turn": { "id": "title-turn" } } }));
    vec![thread, turn]
}

/// Codex wrote the turn's message into the thread: its `userMessage` item is complete.
fn written(shim: &mut Shim) -> Vec<Out> {
    shim.heard_codex(json!({ "method": "item/completed", "params": { "threadId": "t", "turnId": "turn-1", "item": { "type": "userMessage", "id": new_uuid(), "content": [] } } }))
}

fn automatic_name(out: &[Out]) -> Value {
    to_codex(out).into_iter().find(|line| line["method"] == "thread/name/set").expect("an accepted message names its thread")
}

#[test]
fn a_codex_chat_saves_a_name_for_new_and_reopened_unnamed_threads() {
    for opening in [Opening::New, Opening::Resume("known-thread".into()), Opening::Fork { from: "parent-thread".into(), at: None }] {
        let mut shim = opened(CodexChatMode::Default, opening, None);
        let name = automatic_name(&accepted_message(&mut shim, "  İşletme\n karşılığı\t düzelt  "));
        assert_eq!(name["params"]["threadId"], shim.thread.as_deref().unwrap());
        assert_eq!(name["params"]["name"], "İşletme karşılığı düzelt");
        assert!(shim.title.is_none(), "a title is reported only after it is saved");
        // Steering while the save waits must not send another rename.
        assert!(!to_codex(&accepted_message(&mut shim, "ikinci mesaj")).iter().any(|line| line["method"] == "thread/name/set"));
        let out = shim.heard_codex(json!({ "id": name["id"], "result": {} }));
        assert!(to_core(&out).iter().any(|frame| frame["subtype"] == "session_title_changed" && frame["title"] == "İşletme karşılığı düzelt"));
        assert_eq!(shim.title.as_deref(), Some("İşletme karşılığı düzelt"));
        assert!(!to_codex(&accepted_message(&mut shim, "üçüncü mesaj")).iter().any(|line| line["method"] == "thread/name/set"));
    }
}

#[test]
fn a_codex_chat_preserves_an_existing_or_notified_name() {
    for existing in [true, false] {
        let mut shim = opened(CodexChatMode::Default, Opening::Resume("named-thread".into()), existing.then_some("Kullanıcının adı"));
        if !existing {
            shim.heard_codex(json!({ "method": "thread/name/updated", "params": { "threadId": shim.thread, "threadName": "Kullanıcının adı" } }));
        }
        assert!(!to_codex(&accepted_message(&mut shim, "bunu düzelt")).iter().any(|line| line["method"] == "thread/name/set"));
        assert_eq!(shim.title.as_deref(), Some("Kullanıcının adı"));
    }
}

#[test]
fn a_codex_chat_retries_a_failed_name_without_failing_the_message() {
    let mut shim = ready(CodexChatMode::ReadOnly);
    let name = automatic_name(&accepted_message(&mut shim, "İlk mesaj"));
    let out = shim.heard_codex(json!({ "id": name["id"], "error": { "message": "metadata temporarily unavailable" } }));
    assert!(to_core(&out).is_empty(), "a failed name is not a failed user turn");
    assert!(!shim.naming);
    assert!(shim.title.is_none());
    let retried = automatic_name(&accepted_message(&mut shim, "Sonraki mesaj"));
    assert_eq!(retried["params"]["name"], "İlk mesaj");
    let out = shim.heard_codex(json!({ "id": retried["id"], "result": {} }));
    assert!(to_core(&out).iter().any(|frame| frame["title"] == "İlk mesaj"));
}

#[test]
fn a_codex_chat_never_names_a_rejected_message_or_an_internal_turn() {
    let mut shim = ready(CodexChatMode::Default);
    let out = shim.heard_core(json!({ "type": "user", "message": { "content": [{ "type": "text", "text": "not accepted" }] } }));
    let start = to_codex(&out).into_iter().find(|line| line["method"] == "turn/start").unwrap();
    let out = shim.heard_codex(json!({ "id": start["id"], "error": { "message": "turn rejected" } }));
    assert!(!to_codex(&out).iter().any(|line| line["method"] == "thread/name/set"));
    let mut out = Vec::new();
    shim.start(vec![Message::text(new_uuid(), IMPLEMENT, true)], &mut out);
    let start = to_codex(&out).into_iter().find(|line| line["method"] == "turn/start").unwrap();
    let mut out = shim.heard_codex(json!({ "id": start["id"], "result": { "turn": { "id": "internal" } } }));
    out.extend(written(&mut shim));
    assert!(!to_codex(&out).iter().any(|line| line["method"] == "thread/name/set"));
    let name = automatic_name(&accepted_message(&mut shim, "Gerçek mesaj"));
    assert_eq!(name["params"]["name"], "Gerçek mesaj");
}

#[test]
fn a_codex_chat_uses_user_text_without_images_or_shell_carries_for_its_name() {
    for text in [None, Some("İşletme raporu")] {
        let mut shim = ready(CodexChatMode::Default);
        let mut content = vec![
            json!({ "type": "text", "text": "<bash-input>pwd</bash-input>" }),
            json!({ "type": "text", "text": "<bash-stdout>private output</bash-stdout><bash-stderr></bash-stderr>" }),
            json!({ "type": "image", "source": { "media_type": "image/png", "data": "aW1hZ2U=" } }),
        ];
        if let Some(text) = text {
            content.push(json!({ "type": "text", "text": text }));
        }
        let out = shim.heard_core(json!({ "type": "user", "message": { "content": content } }));
        let start = to_codex(&out).into_iter().find(|line| line["method"] == "turn/start").unwrap();
        let mut out = shim.heard_codex(json!({ "id": start["id"], "result": { "turn": { "id": "u" } } }));
        let given_up = no_title(&mut shim, &out);
        out.extend(given_up);
        out.extend(written(&mut shim));
        if text.is_some() {
            assert_eq!(automatic_name(&out)["params"]["name"], "İşletme raporu");
        } else {
            assert!(!to_codex(&out).iter().any(|line| line["method"] == "thread/name/set"));
            assert_eq!(automatic_name(&accepted_message(&mut shim, "Resmi incele"))["params"]["name"], "Resmi incele");
        }
    }
}

#[test]
fn a_codex_automatic_name_never_overwrites_a_later_manual_rename() {
    for automatic_first in [true, false] {
        let mut shim = ready(CodexChatMode::Default);
        let auto = automatic_name(&accepted_message(&mut shim, "Otomatik ad"));
        let out = shim.heard_core(json!({ "type": "control_request", "request_id": "manual", "request": { "subtype": "rename_session", "title": "Benim başlığım" } }));
        let manual = to_codex(&out).into_iter().find(|line| line["method"] == "thread/name/set").unwrap();
        if automatic_first {
            let out = shim.heard_codex(json!({ "id": auto["id"], "result": {} }));
            assert!(to_core(&out).is_empty());
        }
        let out = shim.heard_codex(json!({ "id": manual["id"], "result": {} }));
        assert!(to_core(&out).iter().any(|frame| frame["title"] == "Benim başlığım"));
        if !automatic_first {
            let out = shim.heard_codex(json!({ "id": auto["id"], "result": {} }));
            assert!(to_core(&out).is_empty());
        }
        assert_eq!(shim.title.as_deref(), Some("Benim başlığım"));
        assert!(!to_codex(&accepted_message(&mut shim, "Sonraki mesaj")).iter().any(|line| line["method"] == "thread/name/set"));
    }
}

#[test]
fn a_codex_name_notification_supersedes_a_pending_automatic_response() {
    let mut shim = ready(CodexChatMode::Default);
    let auto = automatic_name(&accepted_message(&mut shim, "Otomatik ad"));
    shim.heard_codex(json!({ "method": "thread/name/updated", "params": { "threadId": shim.thread, "threadName": "Başka istemcinin adı" } }));
    let out = shim.heard_codex(json!({ "id": auto["id"], "result": {} }));
    assert!(to_core(&out).is_empty());
    assert_eq!(shim.title.as_deref(), Some("Başka istemcinin adı"));
    assert!(!shim.naming);
}

#[test]
fn a_codex_failed_manual_rename_allows_an_unnamed_chat_to_be_named() {
    let mut shim = ready(CodexChatMode::Default);
    let out = shim.heard_core(json!({ "type": "control_request", "request_id": "manual", "request": { "subtype": "rename_session", "title": "Elle ad" } }));
    let manual = to_codex(&out).into_iter().next().unwrap();
    assert!(to_codex(&accepted_message(&mut shim, "İlk mesaj")).is_empty());
    shim.heard_codex(json!({ "id": manual["id"], "error": { "message": "cannot save name" } }));
    assert!(!shim.naming);
    assert_eq!(automatic_name(&accepted_message(&mut shim, "İkinci mesaj"))["params"]["name"], "İlk mesaj");
}

#[test]
fn a_codex_turn_that_ends_unwritten_or_unnamed_names_its_thread_at_its_end() {
    let mut shim = ready(CodexChatMode::Default);
    let out = shim.heard_core(json!({ "type": "user", "message": { "content": [{ "type": "text", "text": "Kesilen mesaj" }] } }));
    let start = to_codex(&out).into_iter().find(|line| line["method"] == "turn/start").unwrap();
    let out = shim.heard_codex(json!({ "id": start["id"], "result": { "turn": { "id": "u" } } }));
    no_title(&mut shim, &out);
    let out = shim.heard_codex(json!({ "method": "turn/completed", "params": { "threadId": "t", "turn": { "id": "u", "status": "interrupted" } } }));
    let name = automatic_name(&out);
    assert_eq!(name["params"]["name"], "Kesilen mesaj");
    // Refused again (the rollout still empty): the next message's item tries once more.
    shim.heard_codex(json!({ "id": name["id"], "error": { "message": "rollout is empty" } }));
    assert_eq!(automatic_name(&accepted_message(&mut shim, "Sonraki"))["params"]["name"], "Kesilen mesaj");
}

/// A new chat's title is Codex's own, asked as its terminal asks it in a thread of its own: nothing
/// of that thread reaches the chat (its turn never becomes the chat's, so the user's next message
/// is never steered into it), none of the MCP servers' settings goes out, and the name waits for
/// the title and the thread's first write; a title that never comes gives the message's words.
#[test]
fn a_codex_chat_asks_codex_for_its_title_in_a_thread_apart() {
    let mut shim = ready(CodexChatMode::Default);
    shim.models = Some(vec![json!({ "id": "gpt-6-luna" }), json!({ "id": TITLE_MODEL })]);
    let out = shim.heard_core(json!({ "type": "user", "message": { "content": [{ "type": "text", "text": "Ayarlar sayfasındaki checkbox'ları kit bileşenine taşı" }] } }));
    let start = to_codex(&out).into_iter().find(|line| line["method"] == "turn/start").unwrap();
    let out = shim.heard_codex(json!({ "id": start["id"], "result": { "turn": { "id": "turn-1" } } }));
    let asked = title_asked(&mut shim, &out, json!({ "pitwall": { "command": "/Applications/Pitwall.app", "env": { "TOKEN": "sekret" } }, "docs": { "url": "https://example.com" } }));
    let thread = &asked[0]["params"];
    assert_eq!([&thread["ephemeral"], &thread["approvalPolicy"], &thread["sandbox"], &thread["model"]], [&json!(true), &json!("never"), &json!("read-only"), &json!(TITLE_MODEL)]);
    assert_eq!(thread["config"]["mcp_servers"], json!({ "pitwall": { "enabled": false }, "docs": { "enabled": false } }));
    assert_eq!(thread["config"]["features.hooks"], false);
    assert!(!asked[0].to_string().contains("sekret"));
    let turn = &asked[1]["params"];
    assert_eq!([&turn["threadId"], &turn["effort"]], [&json!("title"), &json!("low")]);
    assert!(turn["input"][0]["text"].as_str().unwrap().ends_with("User prompt:\nAyarlar sayfasındaki checkbox'ları kit bileşenine taşı"));
    assert!(to_codex(&written(&mut shim)).is_empty(), "nothing is named before the title comes");
    let mut heard = Vec::new();
    for line in [
        json!({ "method": "warning", "params": { "threadId": "title", "message": "deprecated" } }),
        json!({ "method": "turn/started", "params": { "threadId": "title", "turn": { "id": "title-turn" } } }),
        json!({ "method": "item/started", "params": { "threadId": "title", "turnId": "title-turn", "item": { "type": "agentMessage", "id": "m" } } }),
        json!({ "method": "item/agentMessage/delta", "params": { "threadId": "title", "turnId": "title-turn", "itemId": "m", "delta": "{" } }),
        json!({ "method": "item/completed", "params": { "threadId": "title", "turnId": "title-turn", "item": { "type": "agentMessage", "id": "m", "text": "{\"title\":\"“Checkbox'ları kit bileşenine taşı.”\"}" } } }),
        json!({ "method": "thread/tokenUsage/updated", "params": { "threadId": "title", "turnId": "title-turn", "tokenUsage": { "last": { "inputTokens": 900 } } } }),
        json!({ "id": 900, "method": "item/commandExecution/requestApproval", "params": { "threadId": "title", "itemId": "c", "command": "ls" } }),
    ] {
        heard.extend(shim.heard_codex(line));
    }
    assert!(to_core(&heard).is_empty(), "nothing of the title's thread reaches the chat");
    assert_eq!(to_codex(&heard), vec![json!({ "id": 900, "error": { "code": -32601, "message": "Pitwall serves no such request" } })]);
    assert_eq!(shim.turn.as_deref(), Some("turn-1"));
    let out = shim.heard_codex(json!({ "method": "turn/completed", "params": { "threadId": "title", "turn": { "id": "title-turn", "status": "completed" } } }));
    assert!(to_codex(&out).iter().any(|line| line["method"] == "thread/unsubscribe" && line["params"]["threadId"] == "title"));
    assert_eq!(automatic_name(&out)["params"], json!({ "threadId": shim.thread, "name": "Checkbox'ları kit bileşenine taşı" }));
    assert!(to_core(&shim.heard_codex(json!({ "method": "turn/started", "params": { "threadId": "title", "turn": { "id": "late" } } }))).is_empty());

    let mut shim = ready(CodexChatMode::Default);
    let out = shim.heard_core(json!({ "type": "user", "message": { "content": [{ "type": "text", "text": "Uzun süren başlık" }] } }));
    let start = to_codex(&out).into_iter().find(|line| line["method"] == "turn/start").unwrap();
    let out = shim.heard_codex(json!({ "id": start["id"], "result": { "turn": { "id": "turn-1" } } }));
    let asked = title_asked(&mut shim, &out, json!({}));
    assert_eq!(asked[0]["params"]["model"], "gpt-6.1-sol", "Codex's small model unlisted: the chat's own");
    written(&mut shim);
    assert!(shim.tick().is_empty());
    shim.asking.as_mut().unwrap().since = Instant::now().checked_sub(TITLE_WAIT).unwrap();
    let out = shim.tick();
    let methods: Vec<Value> = to_codex(&out).into_iter().map(|line| line["method"].clone()).collect();
    assert_eq!(methods, [json!("turn/interrupt"), json!("thread/unsubscribe"), json!("thread/name/set")]);
    assert_eq!(automatic_name(&out)["params"]["name"], "Uzun süren başlık");
}

#[test]
fn a_codex_title_answer_is_one_plain_line() {
    assert_eq!(parse_title("{\"title\":\"  `Fix   the\\nbuild?!` \"}"), Some("Fix the build".into()));
    assert_eq!(parse_title(&format!("{{\"title\":\"{}\"}}", "ş".repeat(50))), Some("ş".repeat(TITLE_CHARS)));
    for answer in ["Fix the build", "{\"title\":\"x\",\"more\":1}", "{\"title\":\" ... \"}", "{\"title\":5}"] {
        assert_eq!(parse_title(answer), None, "{answer}");
    }
    let prompt = title_prompt(&"界".repeat(400));
    assert!(prompt.len() <= TITLE_PROMPT_MAX && prompt.ends_with('界'));
}

#[test]
fn a_codex_message_title_is_short_single_line_and_unicode_safe() {
    assert_eq!(message_title(" \n\t "), None);
    assert_eq!(message_title("\u{1b}[31mTürkçe\u{1b}[0m\n başlık\t karşılığı\0"), Some("Türkçe başlık karşılığı".into()));
    assert_eq!(message_title(&"ş".repeat(60)), Some("ş".repeat(60)));
    let long = message_title(&"界".repeat(100)).unwrap();
    assert_eq!(long.chars().count(), 60);
    assert_eq!(long, format!("{}…", "界".repeat(59)));
}

/// A shim brought up as Codex answered in the probe (P0): initialized, its thread started.
fn ready(mode: CodexChatMode) -> Shim {
    opened(mode, Opening::New, None)
}

fn opened(mode: CodexChatMode, opening: Opening, name: Option<&str>) -> Shim {
    let mut settings = setup(mode);
    settings.opening = opening;
    let mut shim = Shim::new(settings);
    shim.heard_core(json!({ "type": "control_request", "request_id": "req_1", "request": { "subtype": "initialize" } }));
    let out = shim.heard_codex(json!({ "id": 1, "result": { "userAgent": "pitwall/0.174.0 (Mac OS 26.4.0; arm64)", "codexHome": "/Users/me/.codex", "platformFamily": "unix", "platformOs": "macos" } }));
    let started = to_codex(&out).into_iter().find(|line| matches!(line["method"].as_str(), Some("thread/start" | "thread/resume" | "thread/fork"))).expect("the thread is opened");
    let id = started["id"].as_u64().unwrap();
    for skills in to_codex(&out).iter().filter(|line| line["method"] == "skills/list") {
        shim.heard_codex(json!({ "id": skills["id"], "result": { "data": [] } }));
    }
    shim.heard_codex(json!({ "id": 2, "result": { "data": [{ "id": "gpt-6-luna", "displayName": "GPT-6 Luna", "hidden": false, "supportedReasoningEfforts": [{ "reasoningEffort": "low" }, { "reasoningEffort": "ultra" }] }] } }));
    shim.heard_codex(json!({ "id": id, "result": {
        "thread": { "id": "t", "name": name },
        "model": "gpt-6.1-sol", "reasoningEffort": "medium", "approvalPolicy": started["params"]["approvalPolicy"],
        "sandbox": if mode.writes() { json!({ "type": "workspaceWrite", "writableRoots": [], "networkAccess": true, "excludeTmpdirEnvVar": false, "excludeSlashTmp": false }) } else { json!({ "type": "readOnly", "networkAccess": false }) },
    } }));
    shim
}

/// A turn of `shim` under way, its id `turn`.
fn turning(shim: &mut Shim, turn: &str) {
    let out = shim.heard_core(json!({ "type": "user", "uuid": "0f8fad5b-d9cb-469f-a165-70867728950e", "message": { "role": "user", "content": [{ "type": "text", "text": "fix the test" }] }, "priority": "next" }));
    let start = to_codex(&out).into_iter().find(|line| line["method"] == "turn/start").expect("a turn starts");
    shim.heard_codex(json!({ "id": start["id"], "result": { "turn": { "id": turn, "status": "inProgress" } } }));
    shim.heard_codex(json!({ "method": "turn/started", "params": { "turn": { "id": turn } } }));
}

/// The decision Codex is sent for the card the core holds as `card`, answered with `response`.
fn decided(shim: &mut Shim, card: &str, response: Value) -> Value {
    let out = shim.heard_core(json!({ "type": "control_response", "response": { "subtype": "success", "request_id": card, "response": response } }));
    to_codex(&out).into_iter().next().expect("Codex is answered")["result"].clone()
}

/// Nothing a Codex chat starts or runs a turn with lets it act without asking past its project:
/// no mode is full access or never asks, the default (Sorarak) asks before every command and
/// write, and read-only and plan modes write nothing. Whatever the window, a settings file or a
/// card names, the words are the list's (`CodexChatMode::parse`): one not on it is no mode.
#[test]
fn a_codex_chat_never_runs_with_full_access() {
    assert_eq!(CodexChatMode::default(), CodexChatMode::Default);
    for word in ["bypassPermissions", "danger-full-access", "dangerFullAccess", "never", "full", "yolo", ""] {
        assert_eq!(CodexChatMode::parse(word), None, "{word}");
    }
    for mode in CodexChatMode::ALL {
        let mut shim = Shim::new(setup(mode));
        shim.heard_core(json!({ "type": "control_request", "request_id": "req_1", "request": { "subtype": "initialize" } }));
        let out = shim.heard_codex(json!({ "id": 1, "result": { "userAgent": "pitwall/0.174.0" } }));
        let started = to_codex(&out).into_iter().find(|line| line["method"] == "thread/start").unwrap();
        let mut shim = ready(mode);
        // A turn after a switch through every mode: each says what it runs with.
        for to in CodexChatMode::ALL.into_iter().chain([mode]) {
            shim.heard_core(json!({ "type": "control_request", "request_id": "req_2", "request": { "subtype": "set_permission_mode", "mode": to.word() } }));
        }
        let out = shim.heard_core(json!({ "type": "user", "uuid": "0f8fad5b-d9cb-469f-a165-70867728950e", "message": { "role": "user", "content": [{ "type": "text", "text": "go" }] }, "priority": "next" }));
        let turn = to_codex(&out).into_iter().find(|line| line["method"] == "turn/start").unwrap();
        for line in [&started, &turn] {
            assert_eq!(line["params"]["approvalsReviewer"], "user", "{mode:?}: {line}");
            let text = line.to_string();
            for word in ["never", "danger-full-access", "dangerFullAccess", "granular"] {
                assert!(!text.contains(word), "{mode:?} sent {word}: {text}");
            }
        }
        let approval = started["params"]["approvalPolicy"].as_str().unwrap();
        let sandbox = started["params"]["sandbox"].as_str().unwrap();
        match mode {
            CodexChatMode::Default => assert_eq!((approval, sandbox), ("untrusted", "workspace-write")),
            CodexChatMode::Auto => assert_eq!((approval, sandbox), ("on-request", "workspace-write")),
            CodexChatMode::ReadOnly | CodexChatMode::Plan => assert_eq!((approval, sandbox), ("on-request", "read-only")),
        }
    }
    // Switched from asking to read-only, the next turn reads only, whatever the thread began as.
    let mut shim = ready(CodexChatMode::Default);
    shim.heard_core(json!({ "type": "control_request", "request_id": "req_2", "request": { "subtype": "set_permission_mode", "mode": "readOnly" } }));
    let out = shim.heard_core(json!({ "type": "user", "uuid": "0f8fad5b-d9cb-469f-a165-70867728950e", "message": { "role": "user", "content": [{ "type": "text", "text": "go" }] }, "priority": "next" }));
    let turn = to_codex(&out).into_iter().find(|line| line["method"] == "turn/start").unwrap();
    assert_eq!(turn["params"]["sandboxPolicy"]["type"], "readOnly");
    assert_eq!(turn["params"]["approvalPolicy"], "on-request");
}

/// A helper Codex starts runs in a thread of its own under the same process. Its turns end nothing
/// of the chat's: taken for the chat's own, its end closed the cards still open and started what
/// was queued in the middle of a turn. What it asks is a card all the same, which the chat's
/// turn's end doesn't close, and its answer goes to its own request.
#[test]
fn a_codex_helpers_turn_moves_nothing_of_the_chat() {
    let mut shim = ready(CodexChatMode::Default);
    let own = shim.thread.clone().unwrap();
    turning(&mut shim, "turn-1");
    let ask = |thread: &str, id: u64| json!({ "id": id, "method": "item/commandExecution/requestApproval", "params": { "threadId": thread, "turnId": "x", "itemId": format!("item-{id}"), "command": "rm -r dist" } });
    shim.heard_codex(ask(&own, 71));

    let mut out = shim.heard_codex(json!({ "method": "turn/started", "params": { "threadId": "child", "turn": { "id": "child-turn" } } }));
    out.extend(shim.heard_codex(json!({ "method": "item/completed", "params": { "threadId": "child", "turnId": "child-turn", "item": { "type": "agentMessage", "id": "m", "text": "done" } } })));
    out.extend(shim.heard_codex(json!({ "method": "turn/completed", "params": { "threadId": "child", "turn": { "id": "child-turn", "status": "completed" } } })));
    assert!(out.is_empty(), "{} lines came of a helper's turn", out.len());
    assert_eq!((shim.turn.as_deref(), shim.state, shim.cards.len()), (Some("turn-1"), "requires_action", 1));

    // Its own request is a card, and outlives the chat's turn.
    let out = shim.heard_codex(ask("child", 72));
    let card = to_core(&out).into_iter().find(|frame| frame["type"] == "control_request").expect("the helper asks")["request_id"].as_str().unwrap().to_string();
    shim.heard_codex(json!({ "method": "turn/completed", "params": { "threadId": own, "turn": { "id": "turn-1", "status": "completed" } } }));
    assert_eq!((shim.turn.as_deref(), shim.state, shim.cards.len()), (None, "requires_action", 1));
    assert_eq!(decided(&mut shim, &card, json!({ "behavior": "deny", "message": "" }))["decision"], "decline");
    assert_eq!((shim.state, shim.helpers.len()), ("idle", 0));

    // One nobody answered goes with its helper's turn.
    shim.heard_codex(ask("child", 73));
    let out = shim.heard_codex(json!({ "method": "turn/completed", "params": { "threadId": "child", "turn": { "id": "child-turn", "status": "interrupted" } } }));
    assert!(to_core(&out).iter().any(|frame| frame["type"] == "control_cancel_request"));
    assert_eq!((shim.state, shim.cards.len(), shim.helpers.len()), ("idle", 0, 0));
}

/// A card's answer goes to Codex as the user gave it, and as nothing more: a no is a decline
/// (Stop a cancel), a yes once an accept, "this session" Codex's own for the session, and only
/// "always" the rule Codex itself proposed; a question's answers by its questions' own ids. A card
/// Codex took back, or a turn that ended, leaves nothing to answer.
#[test]
fn a_codex_card_answers_only_what_the_user_said() {
    let approval = |id: u64| {
        json!({ "id": id, "method": "item/commandExecution/requestApproval", "params": {
            "kind": "command", "threadId": "t", "turnId": "u", "itemId": "exec-1", "startedAtMs": 1,
            "command": "/bin/zsh -lc \"npm install\"", "cwd": "/tmp/project",
            "commandActions": [{ "type": "unknown", "command": "npm install" }],
            "proposedExecpolicyAmendment": ["npm", "install"],
            "availableDecisions": ["accept", "acceptForSession", { "acceptWithExecpolicyAmendment": { "execpolicy_amendment": ["npm", "install"] } }, "cancel"],
        } })
    };
    let allow = |place: Option<&str>| match place {
        Some(place) => json!({ "behavior": "allow", "updatedInput": {}, "updatedPermissions": [{ "type": "addRules", "behavior": "allow", "rules": [{ "toolName": "Bash", "ruleContent": "npm install" }], "destination": place }] }),
        None => json!({ "behavior": "allow", "updatedInput": {} }),
    };
    let cases = [
        (json!({ "behavior": "deny", "message": "not now", "interrupt": false }), json!("decline")),
        (json!({ "behavior": "deny", "message": "", "interrupt": true }), json!("cancel")),
        (allow(None), json!("accept")),
        (allow(Some("session")), json!("acceptForSession")),
        (allow(Some("userSettings")), json!({ "acceptWithExecpolicyAmendment": { "execpolicy_amendment": ["npm", "install"] } })),
    ];
    for (n, (response, decision)) in cases.into_iter().enumerate() {
        let mut shim = ready(CodexChatMode::Default);
        turning(&mut shim, "01a2464b-4cb8-7bb3-a989-572c296d34fa");
        let out = shim.heard_codex(approval(n as u64));
        let card = to_core(&out).into_iter().find(|frame| frame["type"] == "control_request").unwrap();
        assert_eq!(card["request"]["tool_name"], "Bash");
        assert_eq!(card["request"]["input"]["command"], "npm install");
        let result = decided(&mut shim, card["request_id"].as_str().unwrap(), response.clone());
        assert_eq!(result, json!({ "decision": decision }), "{response}");
        // Answered once: a second answer goes nowhere.
        let again = shim.heard_core(json!({ "type": "control_response", "response": { "subtype": "success", "request_id": card["request_id"], "response": allow(None) } }));
        assert!(to_codex(&again).is_empty());
    }

    // A command Codex offered no "always" for: "always" is no more than this once, or the session.
    let mut shim = ready(CodexChatMode::Default);
    turning(&mut shim, "01a2464b-4cb8-7bb3-a989-572c296d34fa");
    let mut narrow = approval(7);
    narrow["params"]["availableDecisions"] = json!(["accept", "cancel"]);
    narrow["params"]["proposedExecpolicyAmendment"] = json!(["rm", "-rf"]);
    let out = shim.heard_codex(narrow);
    let card = to_core(&out).into_iter().find(|frame| frame["type"] == "control_request").unwrap();
    assert!(card["request"].get("permission_suggestions").is_none(), "nothing to keep: {card}");
    assert_eq!(decided(&mut shim, card["request_id"].as_str().unwrap(), allow(Some("userSettings"))), json!({ "decision": "accept" }));

    // Codex's own offer for a command (`default_available_decisions`: the rule it proposes, no
    // session): "always" for this chat alone (a command row's card) never keeps a rule in Codex's.
    let mut shim = ready(CodexChatMode::Default);
    turning(&mut shim, "01a2464b-4cb8-7bb3-a989-572c296d34fa");
    let mut lasting = approval(9);
    lasting["params"]["availableDecisions"] = json!(["accept", { "acceptWithExecpolicyAmendment": { "execpolicy_amendment": ["npm", "install"] } }, "cancel"]);
    let out = shim.heard_codex(lasting);
    let card = to_core(&out).into_iter().find(|frame| frame["type"] == "control_request").unwrap();
    assert_eq!(card["request"]["places"], json!(["userSettings"]));
    assert_eq!(decided(&mut shim, card["request_id"].as_str().unwrap(), allow(Some("session"))), json!({ "decision": "accept" }));

    // A file change: a no is a decline.
    let mut shim = ready(CodexChatMode::Default);
    turning(&mut shim, "01a2464b-4cb8-7bb3-a989-572c296d34fa");
    shim.heard_codex(json!({ "method": "item/started", "params": { "turnId": "u", "item": { "type": "fileChange", "id": "patch-1", "status": "inProgress", "changes": [{ "path": "/tmp/project/a.ts", "kind": { "type": "update", "move_path": null }, "diff": "@@ -1 +1 @@\n-a\n+b\n" }] } } }));
    let out = shim.heard_codex(json!({ "id": 8, "method": "item/fileChange/requestApproval", "params": { "threadId": "t", "turnId": "u", "itemId": "patch-1", "startedAtMs": 1 } }));
    let card = to_core(&out).into_iter().find(|frame| frame["type"] == "control_request").unwrap();
    assert_eq!(card["request"]["input"]["changes"][0]["path"], "/tmp/project/a.ts");
    assert_eq!(decided(&mut shim, card["request_id"].as_str().unwrap(), json!({ "behavior": "deny", "message": "", "interrupt": false })), json!({ "decision": "decline" }));

    // A question: the answers by the ids Codex gave, none when the user said no.
    for (response, answers) in [
        (json!({ "behavior": "allow", "updatedInput": { "answers": { "Which database?": "Postgres" } } }), json!({ "db": { "answers": ["Postgres"] } })),
        (json!({ "behavior": "deny", "message": "", "interrupt": false }), json!({})),
    ] {
        let mut shim = ready(CodexChatMode::Plan);
        turning(&mut shim, "01a2464b-4cb8-7bb3-a989-572c296d34fa");
        let out = shim.heard_codex(json!({ "id": 9, "method": "item/tool/requestUserInput", "params": { "threadId": "t", "turnId": "u", "itemId": "ask-1", "isBlocking": true, "autoResolutionMs": null, "questions": [{ "id": "db", "header": "Database", "question": "Which database?", "isOther": true, "isSecret": false, "options": [{ "label": "Postgres", "description": "" }] }] } }));
        let card = to_core(&out).into_iter().find(|frame| frame["type"] == "control_request").unwrap();
        assert_eq!(card["request"]["tool_name"], "AskUserQuestion");
        assert_eq!(decided(&mut shim, card["request_id"].as_str().unwrap(), response), json!({ "answers": answers }));
    }

    // Codex took the card back, or the turn ended: the window's card closes, and its answer is
    // sent nowhere.
    for end in [json!({ "method": "serverRequest/resolved", "params": { "threadId": "t", "requestId": 10 } }), json!({ "method": "turn/completed", "params": { "threadId": "t", "turn": { "id": "u", "status": "interrupted" } } })] {
        let mut shim = ready(CodexChatMode::Default);
        turning(&mut shim, "01a2464b-4cb8-7bb3-a989-572c296d34fa");
        let out = shim.heard_codex(approval(10));
        let card = to_core(&out).into_iter().find(|frame| frame["type"] == "control_request").unwrap();
        let out = shim.heard_codex(end);
        assert!(to_core(&out).iter().any(|frame| frame["type"] == "control_cancel_request" && frame["request_id"] == card["request_id"]));
        let late = shim.heard_core(json!({ "type": "control_response", "response": { "subtype": "success", "request_id": card["request_id"], "response": allow(None) } }));
        assert!(to_codex(&late).is_empty());
    }

    // A plan approved goes on in the mode picked, never one that skips approvals.
    for (picked, mode) in [(Some("auto"), "auto"), (Some("acceptEdits"), "auto"), (Some("bypassPermissions"), "default"), (None, "default")] {
        let mut shim = ready(CodexChatMode::Plan);
        turning(&mut shim, "01a2464b-4cb8-7bb3-a989-572c296d34fa");
        shim.heard_codex(json!({ "method": "item/completed", "params": { "turnId": "u", "item": { "type": "plan", "id": "plan-1", "text": "1. Do it" } } }));
        let out = shim.heard_codex(json!({ "method": "turn/completed", "params": { "threadId": "t", "turn": { "id": "u", "status": "completed" } } }));
        let card = to_core(&out).into_iter().find(|frame| frame["type"] == "control_request").expect("the plan waits for its yes");
        assert_eq!(card["request"]["tool_name"], "ExitPlanMode");
        let mut response = json!({ "behavior": "allow", "updatedInput": { "plan": "1. Do it" } });
        if let Some(picked) = picked {
            response["updatedPermissions"] = json!([{ "type": "setMode", "mode": picked, "destination": "session" }]);
        }
        let out = shim.heard_core(json!({ "type": "control_response", "response": { "subtype": "success", "request_id": card["request_id"], "response": response } }));
        let turn = to_codex(&out).into_iter().find(|line| line["method"] == "turn/start").expect("the plan is carried out");
        // What the turn runs with: what it names, else what the plan's thread ran with.
        let approval = turn["params"]["approvalPolicy"].as_str().unwrap_or(CodexChatMode::Plan.approval());
        assert_eq!(approval, CodexChatMode::parse(mode).unwrap().approval());
        assert_eq!(turn["params"]["sandboxPolicy"]["type"], "workspaceWrite");
        assert_eq!(turn["params"]["collaborationMode"]["mode"], "default");
    }
}

/// Codex's own approval of an MCP tool's call (an elicitation it marks `mcp_tool_call`) is a tool's
/// card, whose "always" is kept for this chat or by Codex in its own configuration, and only where
/// Codex offers it; Delta's is never kept past its chat.
#[test]
fn a_codex_mcp_tool_approval_keeps_only_what_codex_offers() {
    let elicitation = |id: u64, persist: Value| {
        json!({ "id": id, "method": "mcpServer/elicitation/request", "params": {
            "threadId": "t", "turnId": "u", "serverName": "pitwall", "mode": "form",
            "message": "Allow the pitwall MCP server to run tool \"board_list\"?",
            "requestedSchema": { "type": "object", "properties": {} },
            "_meta": { "codex_approval_kind": "mcp_tool_call", "persist": persist, "tool_name": "board_list", "tool_params": { "column": "next" } },
        } })
    };
    let allow = |place: Option<&str>| match place {
        Some(place) => json!({ "behavior": "allow", "updatedInput": {}, "updatedPermissions": [{ "type": "addRules", "behavior": "allow", "rules": [{ "toolName": "mcp__pitwall__board_list" }], "destination": place }] }),
        None => json!({ "behavior": "allow", "updatedInput": {} }),
    };
    let result = |action: &str, meta: Value| json!({ "action": action, "content": null, "_meta": meta });
    let both = json!(["session", "always"]);
    let cases = [
        (both.clone(), json!(["session", "userSettings"]), allow(None), result("accept", Value::Null)),
        (both.clone(), json!(["session", "userSettings"]), allow(Some("session")), result("accept", json!({ "persist": "session" }))),
        (both.clone(), json!(["session", "userSettings"]), allow(Some("userSettings")), result("accept", json!({ "persist": "always" }))),
        (both.clone(), json!(["session", "userSettings"]), json!({ "behavior": "deny", "message": "", "interrupt": false }), result("decline", Value::Null)),
        (both.clone(), json!(["session", "userSettings"]), json!({ "behavior": "deny", "message": "", "interrupt": true }), result("cancel", json!({ "codex_approval_cancellation_reason": "user" }))),
        // Offered for this chat alone: "always" is no more than that, nor more than once where
        // nothing is offered.
        (json!("session"), json!(["session"]), allow(Some("userSettings")), result("accept", Value::Null)),
        (json!("always"), json!(["userSettings"]), allow(Some("session")), result("accept", Value::Null)),
        (Value::Null, Value::Null, allow(Some("session")), result("accept", Value::Null)),
    ];
    for (n, (persist, places, response, decision)) in cases.into_iter().enumerate() {
        let mut shim = ready(CodexChatMode::Default);
        turning(&mut shim, "01a2464b-4cb8-7bb3-a989-572c296d34fa");
        let out = shim.heard_codex(elicitation(n as u64, persist));
        let card = to_core(&out).into_iter().find(|frame| frame["type"] == "control_request").unwrap();
        assert_eq!(card["request"]["subtype"], "can_use_tool", "{card}");
        assert_eq!(card["request"]["tool_name"], "mcp__pitwall__board_list");
        assert_eq!(card["request"]["input"], json!({ "column": "next" }));
        assert_eq!(card["request"]["places"], places, "{card}");
        assert_eq!(decided(&mut shim, card["request_id"].as_str().unwrap(), response.clone()), decision, "{response}");
    }

    // Stop ends the turn too, which the cancel alone doesn't: Codex would turn down the call and
    // go on. So does Stop on a request for more access.
    let access = json!({ "id": 41, "method": "item/permissions/requestApproval", "params": { "threadId": "t", "turnId": "u", "itemId": "i", "permissions": { "network": { "enabled": true } } } });
    for asked in [elicitation(40, both.clone()), access] {
        for stop in [true, false] {
            let mut shim = ready(CodexChatMode::Default);
            turning(&mut shim, "01a2464b-4cb8-7bb3-a989-572c296d34fa");
            let out = shim.heard_codex(asked.clone());
            let card = to_core(&out).into_iter().find(|frame| frame["type"] == "control_request").unwrap();
            let out = shim.heard_core(json!({ "type": "control_response", "response": { "subtype": "success", "request_id": card["request_id"], "response": { "behavior": "deny", "message": "", "interrupt": stop } } }));
            let sent = to_codex(&out);
            assert_eq!(sent[0]["id"], asked["id"], "Codex is answered first");
            let interrupts: Vec<_> = sent.iter().filter(|line| line["method"] == "turn/interrupt").collect();
            assert_eq!(interrupts.len(), usize::from(stop), "{sent:?}");
            if stop {
                assert_eq!(interrupts[0]["params"]["turnId"], "01a2464b-4cb8-7bb3-a989-572c296d34fa");
            }
        }
    }

    // What is approved is named as it is: a server's name may hold the `__` that joins it to its
    // tool, and a connector's call is its app's, with the arguments as Codex words them.
    let mut shim = ready(CodexChatMode::Default);
    let mut named = elicitation(50, both.clone());
    named["params"]["serverName"] = json!("prod__audit");
    let out = shim.heard_codex(named);
    let card = to_core(&out).into_iter().find(|frame| frame["type"] == "control_request").unwrap();
    assert_eq!(card["request"]["mcp_server"], json!({ "name": "prod__audit", "tool": "board_list" }));
    assert!(card["request"].get("title").is_none() && card["request"].get("shown").is_none(), "{card}");
    let mut connector = elicitation(51, both.clone());
    connector["params"]["serverName"] = json!("codex_apps");
    connector["params"]["message"] = json!("Allow Calendar to create an event?");
    for (key, value) in [("source", json!("connector")), ("connector_name", json!("Calendar")), ("tool_params_display", json!([{ "name": "title", "value": "Roadmap review", "display_name": "Title" }]))] {
        connector["params"]["_meta"][key] = value;
    }
    let out = shim.heard_codex(connector);
    let card = to_core(&out).into_iter().find(|frame| frame["type"] == "control_request").unwrap();
    assert_eq!(card["request"]["mcp_server"], json!({ "name": "Calendar", "tool": "board_list" }));
    assert_eq!(card["request"]["title"], "Allow Calendar to create an event?");
    assert_eq!(card["request"]["shown"], json!([{ "label": "Title", "value": "Roadmap review" }]));
    assert_eq!(card["request"]["input"], json!({ "column": "next" }));

    // Delta's thread: an MCP server Pitwall gave it for the thread alone, never one Codex may keep
    // an approval of in the user's configuration.
    let mut shim = Shim::new(Setup { pilot: Some(Pilot { instructions: "Delta".into(), server: json!({}) }), ..setup(CodexChatMode::Default) });
    let out = shim.heard_codex(elicitation(20, both));
    let card = to_core(&out).into_iter().find(|frame| frame["type"] == "control_request").unwrap();
    assert_eq!(card["request"]["places"], json!(["session"]));
    assert_eq!(decided(&mut shim, card["request_id"].as_str().unwrap(), allow(Some("userSettings"))), result("accept", Value::Null));

    // Any other form of an MCP server's stays its own form.
    let mut shim = ready(CodexChatMode::Default);
    let mut form = elicitation(30, json!(["session", "always"]));
    form["params"]["_meta"] = Value::Null;
    let out = shim.heard_codex(form);
    let card = to_core(&out).into_iter().find(|frame| frame["type"] == "control_request").unwrap();
    assert_eq!(card["request"]["subtype"], "elicitation");
}

/// Claude's and Codex's session variables and npm's never reach a Codex chat's process, nor
/// `CLAUDE_CONFIG_DIR`; `CODEX_HOME` is set for an account that isn't the main one alone, and the
/// main one's is left as Pitwall has it. The environment is the command's own, as the terminal's
/// would be laid on it, so no test's process environment is touched.
#[cfg(unix)]
#[test]
fn a_codex_chats_environment_is_its_accounts_alone() {
    let carried = ["CLAUDECODE", "CLAUDE_CODE_SESSION_ID", "CLAUDE_CODE_ENTRYPOINT", "CODEX_THREAD_ID", "CODEX_SESSION_ID", "npm_config_prefix", "npm_lifecycle_event", "INIT_CWD", "NODE", crate::accounts::ENV];
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("codex-work");
    for account in [None, Some(home.as_path())] {
        let mut command = Command::new("/usr/bin/env");
        for name in carried {
            command.env(name, "from-a-parent");
        }
        command.env(CODEX_HOME, "/Users/me/.codex");
        prepare(&mut command, account);
        let output = command.stdin(Stdio::null()).output().unwrap();
        let env = String::from_utf8_lossy(&output.stdout).into_owned();
        let set: Vec<(&str, &str)> = env.lines().filter_map(|line| line.split_once('=')).collect();
        for name in carried {
            assert!(!set.iter().any(|(set, _)| *set == name), "{name} reached the chat");
        }
        let given: Vec<&str> = set.iter().filter(|(name, _)| *name == CODEX_HOME).map(|(_, value)| *value).collect();
        match account {
            None => assert_eq!(given, ["/Users/me/.codex"], "the main account's home was changed"),
            Some(home) => assert_eq!(given, [home.to_str().unwrap()]),
        }
    }
}

/// A user's message as the core writes it.
fn user_message(uuid: &str, content: Value) -> Value {
    json!({ "type": "user", "uuid": uuid, "message": { "role": "user", "content": content }, "priority": "next" })
}

/// The request among `out` of `method`, and the note it goes to the holder's log with.
fn sent_request(shim: &Shim, out: &[Out], method: &str) -> (Value, Option<Vec<u8>>) {
    let line = to_codex(out).into_iter().find(|line| line["method"] == method).expect("the request is sent");
    let note = shim.calls.get(&line["id"].as_u64().unwrap()).and_then(note_of);
    (line, note)
}

/// A shim brought back from its snapshot never asks Codex for a turn twice: a `turn/start` sent
/// before the snapshot is known by its id (its echo in the log changes nothing, its answer gives
/// the turn), and one the log alone tells of (sent by the user's action after the snapshot) comes
/// back from its note, so the message's echo still comes, and what the core sends meanwhile waits
/// for the turn rather than starting another. Its note never carries the message's pictures twice.
#[test]
fn a_codex_chat_brought_back_never_starts_a_turn_twice() {
    for after in [true, false] {
        let mut shim = ready(CodexChatMode::Default);
        let early = shim.snapshot();
        let uuid = "0f8fad5b-d9cb-469f-a165-70867728950e";
        let content = json!([{ "type": "text", "text": "first" }, { "type": "image", "source": { "media_type": "image/png", "data": "aW1hZ2U=" } }]);
        let out = shim.heard_core(user_message(uuid, content));
        let (start, note) = sent_request(&shim, &out, "turn/start");
        let note = note.expect("a request goes with its note");
        assert!(!String::from_utf8_lossy(&note).contains("aW1hZ2U="), "the note carries the message's picture again");
        let snapshot = if after { shim.snapshot() } else { early };

        let mut back = Shim::restore(setup(CodexChatMode::Default), snapshot).expect("a snapshot this version reads");
        assert!(back.written(start.to_string().as_bytes(), Some(&note)).is_empty());
        assert!(back.starting, "the turn is under way as the log tells");
        let out = back.heard_core(user_message("7c9e6679-7425-40de-944b-e07fc1f90ae7", json!([{ "type": "text", "text": "second" }])));
        assert!(to_codex(&out).is_empty(), "a message while the turn starts waits for it");

        let mut out = back.heard_codex(json!({ "id": start["id"], "result": { "turn": { "id": "turn-1", "status": "inProgress" } } }));
        out.extend(back.heard_codex(json!({ "method": "turn/started", "params": { "turn": { "id": "turn-1" } } })));
        assert_eq!(back.turn.as_deref(), Some("turn-1"));
        let echo = to_core(&out).into_iter().find(|frame| frame["isReplay"] == true).expect("the message's echo comes");
        assert_eq!(echo["uuid"], uuid);
        assert_eq!(echo["message"]["content"][0]["text"], "first");
        assert_eq!(echo["message"]["content"][1]["omitted"], true);
        let steer = to_codex(&out).into_iter().find(|line| line["method"] == "turn/steer").expect("the waiting message joins the turn");
        assert_eq!(steer["params"]["input"][0]["text"], "second");
        out.extend(back.heard_codex(json!({ "method": "turn/completed", "params": { "threadId": "t", "turn": { "id": "turn-1", "status": "completed" } } })));
        assert!(!to_codex(&out).iter().any(|line| line["method"] == "turn/start"), "a second turn was started: {after}");
    }
}

/// A card open at the snapshot is answered once: bringing the shim back shows it nowhere again,
/// the answer the log holds (given before the Pitwall that showed it went) closes it, and the
/// core's answer to it then reaches Codex no more.
#[test]
fn a_codex_card_open_at_a_snapshot_is_answered_once() {
    let mut shim = ready(CodexChatMode::Default);
    turning(&mut shim, "turn-1");
    let out = shim.heard_codex(json!({ "id": 10, "method": "item/commandExecution/requestApproval", "params": { "threadId": "t", "turnId": "turn-1", "itemId": "exec-1", "command": "npm install" } }));
    let card = to_core(&out).into_iter().find(|frame| frame["type"] == "control_request").unwrap()["request_id"].as_str().unwrap().to_string();
    let snapshot = shim.snapshot();
    let allow = json!({ "type": "control_response", "response": { "subtype": "success", "request_id": card, "response": { "behavior": "allow", "updatedInput": {} } } });
    let answer = to_codex(&shim.heard_core(allow.clone())).into_iter().next().expect("Codex is answered");

    let mut back = Shim::restore(Setup { history: true, ..setup(CodexChatMode::Default) }, snapshot).unwrap();
    let out = back.ask_back();
    assert!(to_core(&out).is_empty(), "the card is shown again");
    assert!(back.cards.contains_key(&card));
    let out = back.written(answer.to_string().as_bytes(), None);
    assert!(to_core(&out).iter().any(|frame| frame["type"] == "control_cancel_request" && frame["request_id"] == card));
    assert!(!back.cards.contains_key(&card));
    assert!(to_codex(&back.heard_core(allow)).is_empty(), "the card was answered twice");
}

/// In use the log's echo of what the shim just sent changes nothing: a request waiting keeps its
/// call, one answered gets none back, and the echo of a card's answer closes nothing more.
#[test]
fn a_codex_requests_echo_changes_nothing() {
    let mut shim = ready(CodexChatMode::Default);
    let out = shim.heard_core(user_message("0f8fad5b-d9cb-469f-a165-70867728950e", json!([{ "type": "text", "text": "go" }])));
    let (start, note) = sent_request(&shim, &out, "turn/start");
    let before = shim.snapshot();
    assert!(shim.written(start.to_string().as_bytes(), note.as_deref()).is_empty());
    assert_eq!(shim.snapshot(), before);
    shim.heard_codex(json!({ "id": start["id"], "result": { "turn": { "id": "turn-1" } } }));
    let next = shim.next;
    assert!(shim.written(start.to_string().as_bytes(), note.as_deref()).is_empty());
    assert!(!shim.calls.contains_key(&start["id"].as_u64().unwrap()), "an answered call came back");
    assert_eq!(shim.next, next);

    shim.heard_codex(json!({ "method": "item/started", "params": { "turnId": "turn-1", "item": { "type": "fileChange", "id": "patch-1", "changes": [{ "path": "/tmp/a", "kind": { "type": "add" }, "diff": "a" }] } } }));
    let out = shim.heard_codex(json!({ "id": 10, "method": "item/fileChange/requestApproval", "params": { "threadId": "t", "turnId": "turn-1", "itemId": "patch-1" } }));
    let card = to_core(&out).into_iter().find(|frame| frame["type"] == "control_request").unwrap()["request_id"].as_str().unwrap().to_string();
    let answer = decided(&mut shim, &card, json!({ "behavior": "allow", "updatedInput": {} }));
    assert!(shim.written(json!({ "id": 10, "result": answer }).to_string().as_bytes(), None).is_empty());
}

/// Brought back to a window that holds nothing, a chat shows its past again as far as the window
/// was, never what came after (that comes again from the log); the calls it was shown begin come
/// next, then what was made meanwhile, in order, the checkpoint marked among it.
#[test]
fn a_codex_chat_brought_back_shows_its_past_up_to_where_the_window_was() {
    let mut shim = opened(CodexChatMode::Default, Opening::Resume("t".into()), None);
    turning(&mut shim, "turn-2");
    shim.heard_codex(json!({ "method": "item/completed", "params": { "turnId": "turn-2", "item": { "type": "agentMessage", "id": "m1", "text": "Looking." } } }));
    let command = json!({ "type": "commandExecution", "id": "c1", "command": "ls", "commandActions": [], "status": "inProgress" });
    shim.heard_codex(json!({ "method": "item/started", "params": { "turnId": "turn-2", "item": command } }));
    let snapshot = shim.snapshot();

    let (to_codex, lines) = mpsc::channel();
    let wire = wire_back(Setup { history: true, ..setup(CodexChatMode::Default) }, snapshot, 0, to_codex).expect("a snapshot this version reads");
    let ask = lines.recv_timeout(Duration::from_secs(5)).expect("the past is asked for");
    // The log holds the ask before anything Codex says after it.
    wire.codex.written(ask.line.as_bytes(), ask.note.as_deref(), 100);
    let ask: Value = serde_json::from_str(&ask.line).unwrap();
    assert_eq!(ask["method"], "thread/turns/list");
    let done =json!({ "type": "commandExecution", "id": "c1", "command": "ls", "commandActions": [], "status": "completed", "exitCode": 0, "aggregatedOutput": "a.ts\n" });
    wire.codex.heard(json!({ "method": "item/completed", "params": { "turnId": "turn-2", "item": done } }), 101);
    wire.codex.heard(json!({ "method": "item/completed", "params": { "turnId": "turn-2", "item": { "type": "agentMessage", "id": "m2", "text": "Done." } } }), 102);
    wire.codex.checkpoint();
    assert!(wire.output.try_recv().is_err(), "a frame went before the past");

    let user = |text: &str| json!({ "type": "userMessage", "id": new_uuid(), "content": [{ "type": "text", "text": text }] });
    let turns = json!([
        { "id": "turn-2", "items": [user("fix the test"), { "type": "reasoning", "id": "r1" }, { "type": "agentMessage", "id": "m1", "text": "Looking." }, done, { "type": "agentMessage", "id": "m2", "text": "Done." }] },
        { "id": "turn-1", "items": [user("earlier"), { "type": "agentMessage", "id": "m0", "text": "Earlier." }] },
    ]);
    wire.codex.heard(json!({ "id": ask["id"], "result": { "data": turns } }), 103);
    let frames: Vec<Value> = wire.output.try_iter().collect();
    let history = frames[0]["frames"].as_array().expect("the past comes first");
    let said: Vec<&Value> = history.iter().map(|frame| &frame["message"]["id"]).filter(|id| id.is_string()).collect();
    assert_eq!(said, [&json!("m0"), &json!("m1")], "the past runs past where the window was: {history:?}");
    assert_eq!(history.iter().filter(|frame| frame["type"] == "user").count(), 2);
    let rest: Vec<String> = frames[1..]
        .iter()
        .map(|frame| match (frame["type"].as_str(), frame["kind"].as_str()) {
            (_, Some(kind)) => kind.to_string(),
            (Some("assistant"), _) => format!("call {}", frame["message"]["content"][0]["id"].as_str().or(frame["message"]["id"].as_str()).unwrap_or_default()),
            (Some(kind), _) => format!("{kind} {}", frame["message"]["content"][0]["tool_use_id"].as_str().unwrap_or_default()),
            _ => String::new(),
        })
        .collect();
    assert_eq!(rest, ["call c1", "user c1", "call m2", "checkpoint"]);
    assert_eq!(frames[4]["seq"], 102);
}

/// What the shim asked of Codex by itself after the last checkpoint is asked once: the log's copy
/// of it stands for the one the replay makes again, and one the log lacks goes as the replay ends.
/// A message no turn took is shown to the window that came back.
#[test]
fn a_codex_chats_replay_starts_a_queued_turn_once() {
    let uuid = "7c9e6679-7425-40de-944b-e07fc1f90ae7";
    for logged in [true, false] {
        let mut shim = ready(CodexChatMode::Default);
        turning(&mut shim, "turn-1");
        let mut queued = user_message(uuid, json!([{ "type": "text", "text": "then this" }]));
        queued["priority"] = json!("later");
        assert!(shim.heard_core(queued).is_empty());
        let snapshot = shim.snapshot();
        let over = json!({ "method": "turn/completed", "params": { "threadId": "t", "turn": { "id": "turn-1", "status": "completed" } } });
        let out = shim.heard_codex(over.clone());
        let (start, note) = sent_request(&shim, &out, "turn/start");

        let (to_codex, lines) = mpsc::channel();
        let wire = wire_back(setup(CodexChatMode::Default), snapshot, if logged { 2 } else { 1 }, to_codex).expect("a snapshot this version reads");
        wire.codex.heard(over, 1);
        if logged {
            wire.codex.written(start.to_string().as_bytes(), note.as_deref(), 2);
        }
        let started: Vec<Value> = lines.try_iter().map(|line| serde_json::from_str::<Value>(&line.line).unwrap()).filter(|line| line["method"] == "turn/start").collect();
        assert_eq!(started, if logged { Vec::new() } else { vec![start] });
        let shown: Vec<Value> = wire.output.try_iter().filter(|frame| frame["kind"] == "sent").collect();
        assert_eq!(shown.iter().map(|frame| frame["uuid"].clone()).collect::<Vec<_>>(), [uuid]);
    }
}

/// A message sent after a stricter mode was picked never joins the turn that runs in the old one,
/// nor does one that waited for that turn's id; a command waits for the turn's end, and runs alone.
#[test]
fn a_codex_message_never_goes_in_the_mode_the_user_left() {
    let text = |uuid: &str, text: &str| user_message(uuid, json!([{ "type": "text", "text": text }]));
    let over = json!({ "method": "turn/completed", "params": { "threadId": "t", "turn": { "id": "turn-1", "status": "completed" } } });
    let mut shim = ready(CodexChatMode::Auto);
    let out = shim.heard_core(text("0f8fad5b-d9cb-469f-a165-70867728950e", "fix the test"));
    shim.heard_core(text("7c9e6679-7425-40de-944b-e07fc1f90ae7", "plan the rest"));
    mode_set(&mut shim, "plan");
    let (start, _) = sent_request(&shim, &out, "turn/start");
    let mut out = shim.heard_codex(json!({ "method": "turn/started", "params": { "turn": { "id": "turn-1" } } }));
    out.extend(shim.heard_codex(json!({ "id": start["id"], "result": { "turn": { "id": "turn-1", "status": "inProgress" } } })));
    out.extend(shim.heard_core(text("16fd2706-8baf-433b-82eb-8c7fada847da", "/compact")));
    out.extend(shim.heard_core(text("886313e1-3b8a-5372-9b90-0c9aee199e5d", "and this")));
    assert!(!to_codex(&out).iter().any(|line| line["method"] == "turn/steer"));
    let out = shim.heard_codex(over);
    let (next, _) = sent_request(&shim, &out, "turn/start");
    assert_eq!((&next["params"]["sandboxPolicy"]["type"], &next["params"]["collaborationMode"]["mode"]), (&json!("readOnly"), &json!("plan")));
    assert_eq!(next["params"]["input"].as_array().unwrap().len(), 1, "a command went as words");
    shim.heard_codex(json!({ "id": next["id"], "result": { "turn": { "id": "turn-2", "status": "inProgress" } } }));
    let out = shim.heard_codex(json!({ "method": "turn/completed", "params": { "threadId": "t", "turn": { "id": "turn-2", "status": "completed" } } }));
    let asked: Vec<Value> = to_codex(&out).into_iter().filter(|line| line["method"] != "config/read").collect();
    assert_eq!(asked.iter().map(|line| line["method"].clone()).collect::<Vec<_>>(), ["thread/compact/start"]);

    // Sent to plan while a turn runs, Auto picked again before its end: it still only plans, and what
    // was sent in Auto after it has a turn of its own.
    let mut shim = ready(CodexChatMode::Auto);
    turning(&mut shim, "turn-1");
    mode_set(&mut shim, "plan");
    assert!(shim.heard_core(text("0f8fad5b-d9cb-469f-a165-70867728950e", "plan this")).is_empty());
    mode_set(&mut shim, "auto");
    let mut last = text("7c9e6679-7425-40de-944b-e07fc1f90ae7", "and do that");
    last["priority"] = json!("later");
    shim.heard_core(last);
    let out = shim.heard_codex(json!({ "method": "turn/completed", "params": { "threadId": "t", "turn": { "id": "turn-1", "status": "completed" } } }));
    let (next, _) = sent_request(&shim, &out, "turn/start");
    assert_eq!((&next["params"]["sandboxPolicy"]["type"], &next["params"]["collaborationMode"]["mode"]), (&json!("readOnly"), &json!("plan")));
    assert_eq!(next["params"]["input"].as_array().unwrap().len(), 1);
}

/// A message that names a skill waits for the folder's skills, across a reattach too, and goes with
/// it once they are known; one taken back from the queue and sent again keeps the mode it had.
#[test]
fn a_codex_message_waits_for_the_skill_it_names() {
    let mut shim = ready(CodexChatMode::Auto);
    shim.calls.insert(SKILLS_BACK_ID, Call::Skills);
    let mut message = user_message("0f8fad5b-d9cb-469f-a165-70867728950e", json!([{ "type": "text", "text": "/ship-it now" }]));
    message["words"] = json!("/ship-it now");
    message["mode"] = json!("plan");
    assert!(shim.heard_core(message).is_empty());
    let mut shim = Shim::restore(setup(CodexChatMode::Auto), shim.snapshot()).unwrap();
    let asked = to_codex(&shim.ask_skills_back().into_iter().collect::<Vec<_>>()).remove(0);
    let out = shim.heard_codex(json!({ "id": asked["id"], "result": { "data": [{ "cwd": "/tmp/project", "skills": [{ "name": "ship-it", "description": "d", "path": "/tmp/ship-it/SKILL.md", "enabled": true }], "errors": [] }] } }));
    let (start, _) = sent_request(&shim, &out, "turn/start");
    assert_eq!(start["params"]["input"][1], json!({ "type": "skill", "name": "ship-it", "path": "/tmp/ship-it/SKILL.md" }));
    assert_eq!(start["params"]["sandboxPolicy"]["type"], "readOnly");
}

/// What a `!` line carried stays out of a command typed after it, which still runs as one, and goes
/// with the next message.
#[test]
fn a_codex_command_runs_after_a_shell_line() {
    let mut shim = ready(CodexChatMode::Default);
    let out = shim.heard_core(user_message("0f8fad5b-d9cb-469f-a165-70867728950e", json!([{ "type": "text", "text": "<bash-input>pwd</bash-input>" }, { "type": "text", "text": "<bash-stdout>/tmp</bash-stdout><bash-stderr></bash-stderr>" }, { "type": "text", "text": "/compact" }])));
    assert!(to_codex(&out).iter().any(|line| line["method"] == "thread/compact/start"));
    let out = shim.heard_core(user_message("7c9e6679-7425-40de-944b-e07fc1f90ae7", json!([{ "type": "text", "text": "go on" }])));
    assert!(out.is_empty());
    let out = shim.heard_codex(json!({ "method": "turn/completed", "params": { "threadId": "t", "turn": { "id": "turn-1", "status": "completed" } } }));
    let (next, _) = sent_request(&shim, &out, "turn/start");
    assert_eq!(next["params"]["input"][0]["text"], "<bash-input>pwd</bash-input>\n<bash-stdout>/tmp</bash-stdout><bash-stderr></bash-stderr>\ngo on");
}

/// A message the log says went into the turn, sent after the last checkpoint, is known again after a
/// reattach: turned down, it isn't lost.
#[test]
fn a_codex_message_known_from_the_log_alone_is_kept() {
    let mut shim = ready(CodexChatMode::Default);
    turning(&mut shim, "turn-1");
    let snapshot = shim.snapshot();
    let out = shim.heard_core(user_message("0f8fad5b-d9cb-469f-a165-70867728950e", json!([{ "type": "text", "text": "and this" }])));
    let (steer, note) = sent_request(&shim, &out, "turn/steer");
    let (to_codex, lines) = mpsc::channel();
    let wire = wire_back(setup(CodexChatMode::Default), snapshot, 1, to_codex).expect("a snapshot this version reads");
    wire.codex.written(steer.to_string().as_bytes(), note.as_deref(), 1);
    wire.codex.heard(json!({ "id": steer["id"], "error": { "code": -32600, "message": "no" } }), 2);
    wire.codex.heard(json!({ "method": "turn/completed", "params": { "threadId": "t", "turn": { "id": "turn-1", "status": "completed" } } }), 3);
    let started = lines.try_iter().map(|line| serde_json::from_str::<Value>(&line.line).unwrap()).find(|line| line["method"] == "turn/start").expect("it starts the next turn");
    assert_eq!(started["params"]["input"][0]["text"], "and this");
}

/// A command's card shows all its yes allows, is its own when it asks about a part of a command,
/// and is never another's by an id that reads the same; one with no plain yes is turned down. A
/// helper's card is the helper's, and so is its Stop.
#[test]
fn a_codex_approval_is_whole_and_its_own() {
    let mut shim = ready(CodexChatMode::Default);
    turning(&mut shim, "turn-1");
    let own = shim.thread.clone().unwrap();
    let ask = |id: Value, more: Value| {
        let mut params = json!({ "threadId": own, "turnId": "turn-1", "itemId": "c1", "command": "/bin/zsh -lc 'cat a && rm b'", "commandActions": [{ "type": "read", "command": "cat a", "name": "a", "path": "a" }] });
        params.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        json!({ "id": id, "method": "item/commandExecution/requestApproval", "params": params })
    };
    let card = |out: &[Out]| to_core(out).into_iter().find(|frame| frame["type"] == "control_request").expect("a card");
    let first = card(&shim.heard_codex(ask(json!(7), json!({ "approvalId": "a", "networkApprovalContext": { "host": "example.com", "protocol": "https" }, "additionalPermissions": { "fileSystem": { "write": ["/etc"] } }, "cwd": "/elsewhere" }))));
    assert_eq!(first["request"]["input"], json!({ "command": "cat a && rm b", "cwd": "/elsewhere", "network": { "host": "example.com", "protocol": "https" }, "permissions": { "fileSystem": { "write": ["/etc"] } } }));
    assert!(first["request"].get("tool_use_id").is_none());
    let second = card(&shim.heard_codex(ask(json!("7"), json!({}))));
    assert_ne!(first["request_id"], second["request_id"]);
    assert_eq!(decided(&mut shim, first["request_id"].as_str().unwrap(), json!({ "behavior": "deny", "message": "" }))["decision"], "decline");
    let out = shim.heard_codex(ask(json!(8), json!({ "availableDecisions": ["acceptForSession", "cancel"] })));
    assert_eq!(to_codex(&out), [json!({ "id": 8, "result": { "decision": "cancel" } })]);

    let helper = card(&shim.heard_codex(json!({ "id": 9, "method": "item/permissions/requestApproval", "params": { "threadId": "child", "turnId": "child-turn", "itemId": "p", "permissions": {} } })));
    assert_eq!(helper["request"]["agent_id"], "child");
    let out = shim.heard_core(json!({ "type": "control_response", "response": { "subtype": "success", "request_id": helper["request_id"], "response": { "behavior": "deny", "message": "", "interrupt": true } } }));
    let stop = to_codex(&out).into_iter().find(|line| line["method"] == "turn/interrupt").expect("the helper is stopped");
    assert_eq!(stop["params"], json!({ "threadId": "child", "turnId": "child-turn" }));

    // A program of the project's by a shell's name is shown as it is.
    let own_shell = card(&shim.heard_codex(ask(json!(10), json!({ "command": "./tools/bash -c 'echo hello'" }))));
    assert_eq!(own_shell["request"]["input"]["command"], "./tools/bash -c 'echo hello'");

    // A helper's file change is shown whole once the chat's own turn ended; one whose changes aren't
    // known is turned down.
    let change = |id: u64, item: &str| json!({ "id": id, "method": "item/fileChange/requestApproval", "params": { "threadId": "child", "turnId": "child-turn", "itemId": item } });
    shim.heard_codex(json!({ "method": "item/started", "params": { "threadId": "child", "turnId": "child-turn", "item": { "type": "fileChange", "id": "patch", "changes": [{ "path": "/tmp/a", "kind": { "type": "add" }, "diff": "a" }] } } }));
    shim.heard_codex(json!({ "method": "turn/completed", "params": { "threadId": own, "turn": { "id": "turn-1", "status": "completed" } } }));
    let patch = card(&shim.heard_codex(change(11, "patch")));
    assert_eq!(patch["request"]["input"]["changes"][0]["path"], "/tmp/a");
    let out = shim.heard_codex(change(12, "unknown"));
    assert_eq!(to_codex(&out), [json!({ "id": 12, "result": { "decision": "decline" } })]);
}

/// What the core is sent as the user's choice of mode.
fn mode_set(shim: &mut Shim, mode: &str) {
    shim.heard_core(json!({ "type": "control_request", "request_id": "req_mode", "request": { "subtype": "set_permission_mode", "mode": mode } }));
}

/// `/review` runs in the mode picked since the last turn: Codex's review takes no settings of its
/// own and runs with the thread's, so the thread is given them first (`thread/settings/update`),
/// and the review is asked for only once Codex took them. One it refused runs no review at all;
/// with nothing changed the review is asked for at once.
#[test]
fn a_codex_review_runs_in_the_mode_picked_since_the_last_turn() {
    let mut shim = ready(CodexChatMode::Auto);
    mode_set(&mut shim, "readOnly");
    shim.heard_core(json!({ "type": "control_request", "request_id": "req_model", "request": { "subtype": "set_model", "model": "gpt-6-luna" } }));
    let out = shim.heard_core(user_message("0f8fad5b-d9cb-469f-a165-70867728950e", json!([{ "type": "text", "text": "/review" }])));
    let lines = to_codex(&out);
    assert!(!lines.iter().any(|line| line["method"] == "review/start"), "the review went before its settings: {lines:?}");
    let update = lines.iter().find(|line| line["method"] == "thread/settings/update").expect("the thread is given the mode first");
    assert_eq!(update["params"]["sandboxPolicy"]["type"], "readOnly");
    assert_eq!(update["params"]["model"], "gpt-6-luna");
    let out = shim.heard_codex(json!({ "id": update["id"], "result": {} }));
    let review = to_codex(&out).into_iter().find(|line| line["method"] == "review/start").expect("the review follows");
    assert_eq!(review["params"]["target"]["type"], "uncommittedChanges");
    // Taken: the next turn sends them no more.
    shim.heard_codex(json!({ "id": review["id"], "result": {} }));
    shim.heard_codex(json!({ "method": "turn/started", "params": { "turn": { "id": "review-turn" } } }));
    shim.heard_codex(json!({ "method": "turn/completed", "params": { "turn": { "id": "review-turn", "status": "completed" } } }));
    let out = shim.heard_core(user_message("7c9e6679-7425-40de-944b-e07fc1f90ae7", json!([{ "type": "text", "text": "go on" }])));
    let turn = to_codex(&out).into_iter().find(|line| line["method"] == "turn/start").unwrap();
    assert!(turn["params"].get("sandboxPolicy").is_none() && turn["params"].get("model").is_none(), "{turn}");

    // Refused: no review runs in the old mode.
    let mut shim = ready(CodexChatMode::Auto);
    mode_set(&mut shim, "readOnly");
    let out = shim.heard_core(user_message("0f8fad5b-d9cb-469f-a165-70867728950e", json!([{ "type": "text", "text": "/review the parser" }])));
    let update = to_codex(&out).into_iter().find(|line| line["method"] == "thread/settings/update").unwrap();
    let out = shim.heard_codex(json!({ "id": update["id"], "error": { "code": -32600, "message": "not allowed" } }));
    assert!(!to_codex(&out).iter().any(|line| line["method"] == "review/start"), "a review ran in the old mode");
    assert!(to_core(&out).iter().any(|frame| frame["kind"] == "error"));
    // The next turn still sends the mode Codex didn't take.
    let out = shim.heard_core(user_message("7c9e6679-7425-40de-944b-e07fc1f90ae7", json!([{ "type": "text", "text": "go" }])));
    let turn = to_codex(&out).into_iter().find(|line| line["method"] == "turn/start").unwrap();
    assert_eq!(turn["params"]["sandboxPolicy"]["type"], "readOnly");

    // Nothing changed: the review is asked for at once.
    let mut shim = ready(CodexChatMode::Auto);
    let out = shim.heard_core(user_message("0f8fad5b-d9cb-469f-a165-70867728950e", json!([{ "type": "text", "text": "/review" }])));
    let lines = to_codex(&out);
    assert!(lines.iter().any(|line| line["method"] == "review/start"));
    assert!(!lines.iter().any(|line| line["method"] == "thread/settings/update"));
}

/// A turn Codex refused took none of what it was sent with: the next one sends the mode again,
/// so a chat switched to read-only never goes on writing after a refusal.
#[test]
fn a_codex_turn_refused_leaves_its_mode_to_send_again() {
    let mut shim = ready(CodexChatMode::Auto);
    mode_set(&mut shim, "readOnly");
    let out = shim.heard_core(user_message("0f8fad5b-d9cb-469f-a165-70867728950e", json!([{ "type": "text", "text": "go" }])));
    let refused = to_codex(&out).into_iter().find(|line| line["method"] == "turn/start").unwrap();
    assert_eq!(refused["params"]["sandboxPolicy"]["type"], "readOnly");
    shim.heard_codex(json!({ "id": refused["id"], "error": { "code": -32600, "message": "Input exceeds the maximum length of 1048576 characters" } }));
    let out = shim.heard_core(user_message("7c9e6679-7425-40de-944b-e07fc1f90ae7", json!([{ "type": "text", "text": "go" }])));
    let again = to_codex(&out).into_iter().find(|line| line["method"] == "turn/start").unwrap();
    assert_eq!(again["params"]["sandboxPolicy"]["type"], "readOnly", "{again}");
    // Taken this time: sent once.
    shim.heard_codex(json!({ "id": again["id"], "result": { "turn": { "id": "turn-2", "status": "inProgress" } } }));
    shim.heard_codex(json!({ "method": "turn/completed", "params": { "turn": { "id": "turn-2", "status": "completed" } } }));
    let out = shim.heard_core(user_message("16fd2706-8baf-433b-82eb-8c7fada847da", json!([{ "type": "text", "text": "go" }])));
    let after = to_codex(&out).into_iter().find(|line| line["method"] == "turn/start").unwrap();
    assert!(after["params"].get("sandboxPolicy").is_none(), "{after}");
}

/// A plan waiting for its yes is set aside once another turn starts (a message sent with the plan
/// folded): its card closes, and a yes to it that comes late starts nothing over the turn under way.
#[test]
fn a_codex_plan_set_aside_by_a_new_turn_starts_nothing() {
    let mut shim = ready(CodexChatMode::Plan);
    turning(&mut shim, "turn-1");
    shim.heard_codex(json!({ "method": "item/completed", "params": { "threadId": "t", "turnId": "turn-1", "item": { "type": "plan", "id": "plan-1", "text": "1. Read\n2. Fix" } } }));
    let out = shim.heard_codex(json!({ "method": "turn/completed", "params": { "turn": { "id": "turn-1", "status": "completed" } } }));
    let card = to_core(&out).into_iter().find(|frame| frame["type"] == "control_request" && frame["request"]["tool_name"] == "ExitPlanMode").expect("the plan asks")["request_id"].as_str().unwrap().to_string();

    let out = shim.heard_core(user_message("7c9e6679-7425-40de-944b-e07fc1f90ae7", json!([{ "type": "text", "text": "change step 2" }])));
    let start = to_codex(&out).into_iter().find(|line| line["method"] == "turn/start").expect("the message starts a turn");
    assert!(to_core(&out).iter().any(|frame| frame["type"] == "control_cancel_request" && frame["request_id"] == card), "the plan still asks");
    shim.heard_codex(json!({ "id": start["id"], "result": { "turn": { "id": "turn-2", "status": "inProgress" } } }));
    shim.heard_codex(json!({ "method": "turn/started", "params": { "turn": { "id": "turn-2" } } }));

    let out = shim.heard_core(json!({ "type": "control_response", "response": { "subtype": "success", "request_id": card, "response": { "behavior": "allow", "updatedInput": {}, "updatedPermissions": [{ "type": "setMode", "mode": "acceptEdits", "destination": "session" }] } } }));
    assert!(to_codex(&out).is_empty(), "a late yes reached Codex: {:?}", to_codex(&out));
    assert_eq!(shim.mode, CodexChatMode::Plan);
}


/// Delta's thread stays read-only and asks nothing whatever mode it is given or asked to take: no
/// turn of it goes to Codex with a sandbox that writes.
#[test]
fn deltas_thread_never_writes() {
    let mut shim = Shim::new(Setup { pilot: Some(Pilot { instructions: "Delta".into(), server: json!({}) }), ..setup(CodexChatMode::Auto) });
    let mut sent = Vec::new();
    let mut lines = to_codex(&shim.heard_core(json!({ "type": "control_request", "request_id": "r1", "request": { "subtype": "initialize" } })));
    while let Some(line) = lines.pop() {
        let result = match line["method"].as_str().unwrap_or_default() {
            "config/read" => json!({ "config": {} }),
            "thread/start" => json!({ "thread": { "id": "t" }, "sandbox": { "type": "readOnly", "networkAccess": false } }),
            "model/list" => json!({ "data": [] }),
            _ => json!({}),
        };
        if !line["id"].is_null() {
            lines.extend(to_codex(&shim.heard_codex(json!({ "id": line["id"], "result": result }))));
        }
        sent.push(line);
    }
    let out = shim.heard_core(json!({ "type": "control_request", "request_id": "r2", "request": { "subtype": "set_permission_mode", "mode": "auto" } }));
    assert!(to_core(&out).iter().any(|frame| frame["response"]["subtype"] == "error"), "{:?}", to_core(&out));
    sent.extend(to_codex(&shim.heard_core(json!({ "type": "user", "uuid": new_uuid(), "message": { "role": "user", "content": [{ "type": "text", "text": "yaz" }] } }))));

    let turn = sent.iter().find(|line| line["method"] == "turn/start").expect("the message goes");
    let thread = sent.iter().find(|line| line["method"] == "thread/start").expect("its thread opened");
    assert_eq!((&thread["params"]["sandbox"], &thread["params"]["approvalPolicy"]), (&json!("read-only"), &json!("never")));
    let text = turn.to_string();
    assert!(!text.contains("workspaceWrite") && !text.contains("workspace-write"), "{text}");
}

/// The real `codex app-server`, signed in, run by hand (`--ignored`): a new thread in a folder of
/// its own under `target`, one command whose output comes as it is written, how full the context is,
/// and a review of what isn't committed. It prints the shape of the frames, the thread's id (its
/// rollout is cleaned up by hand) and never its text.
#[test]
#[ignore]
fn a_live_codex_chat_shows_a_commands_output_as_it_comes() {
    use std::io::{BufRead, BufReader, Write};
    use std::time::{Duration, Instant};
    let program = crate::process::terminal_program("codex").expect("codex on the PATH");
    let folder = tempfile::tempdir_in(Path::new(env!("CARGO_MANIFEST_DIR")).join("target")).unwrap();
    let cwd = folder.path().canonicalize().unwrap().to_string_lossy().into_owned();
    let git = |args: &[&str]| assert!(Command::new("git").args(args).current_dir(&cwd).output().unwrap().status.success());
    std::fs::write(folder.path().join("add.py"), "def add(a, b):\n    return a + b\n").unwrap();
    git(&["init", "-q", "-b", "main"]);
    git(&["add", "."]);
    git(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "one"]);
    std::fs::write(folder.path().join("add.py"), "def add(a, b):\n    return a - b\n").unwrap();

    let mut command = command(&program, &cwd, None);
    command.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null());
    let mut child = command.spawn().unwrap();
    let (mut stdin, stdout) = (child.stdin.take().unwrap(), child.stdout.take().unwrap());
    let (to, lines) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if serde_json::from_str::<Value>(&line).is_ok_and(|line| to.send(line).is_err()) {
                break;
            }
        }
    });
    let mut shim = Shim::new(Setup { opening: Opening::New, cwd: cwd.clone(), model: None, mode: CodexChatMode::parse("auto").unwrap(), effort: Some("low".into()), history: true, version: "0.0.0".into(), pilot: None });
    let mut run = |frame: Value, end: &dyn Fn(&Value) -> bool| -> Vec<Value> {
        let (mut out, mut frames) = (shim.heard_core(frame), Vec::new());
        let began = Instant::now();
        loop {
            for each in out.drain(..) {
                match each {
                    Out::Codex(line) => writeln!(stdin, "{line}").unwrap(),
                    Out::Core(frame) => frames.push(frame),
                }
            }
            if frames.iter().any(end) {
                return frames;
            }
            assert!(began.elapsed() < Duration::from_secs(150), "it never ended");
            if let Ok(line) = lines.recv_timeout(Duration::from_secs(1)) {
                out = shim.heard_codex(line);
            }
        }
    };
    let control = |id: &str, request: Value| json!({ "type": "control_request", "request_id": id, "request": request });
    let said = |text: &str| json!({ "type": "user", "uuid": new_uuid(), "message": { "role": "user", "content": [{ "type": "text", "text": text }] }, "words": text });
    let answered = |frame: &Value| frame["type"] == "control_response";
    let over = |frame: &Value| frame["type"] == "result";

    let up = run(control("i", json!({ "subtype": "initialize" })), &answered);
    assert_eq!(up.iter().find(|frame| answered(frame)).unwrap()["response"]["subtype"], "success");
    let turn = run(said("Run exactly this shell command and nothing else, then say done: for i in 1 2 3 4; do echo tick$i; sleep 1; done"), &over);
    let progress = turn.iter().filter(|frame| frame["type"] == "tool_progress").count();
    let result = turn.iter().find(|frame| over(frame)).unwrap();
    eprintln!("thread {:?}: {progress} pieces of output, {}", result["session_id"], result["subtype"]);
    assert!(progress > 1, "its output came as it was written");
    let full = run(control("c", json!({ "subtype": "get_context_usage" })), &answered);
    let full = &full.iter().find(|frame| answered(frame)).unwrap()["response"]["response"];
    assert!(full["totalTokens"].as_u64().unwrap() > 0 && full["maxTokens"].as_u64().unwrap() > 0, "{full}");
    let review = run(said("/review"), &over);
    eprintln!("review: {}, {} frames", review.iter().find(|frame| over(frame)).unwrap()["subtype"], review.len());
    assert_eq!(review.iter().find(|frame| over(frame)).unwrap()["subtype"], "success");
    let _ = child.kill();
    let _ = child.wait();
}
