use super::*;

fn setup(mode: CodexChatMode) -> Setup {
    Setup { opening: Opening::New, cwd: "/tmp/project".into(), model: None, mode, effort: None, history: false, version: "1.0.0".into() }
}

/// The lines to Codex among `out`.
fn to_codex(out: &[Out]) -> Vec<Value> {
    out.iter().filter_map(|line| if let Out::Codex(line) = line { Some(line.clone()) } else { None }).collect()
}

fn to_core(out: &[Out]) -> Vec<Value> {
    out.iter().filter_map(|line| if let Out::Core(line) = line { Some(line.clone()) } else { None }).collect()
}

/// A shim brought up as Codex answered in the probe (P0): initialized, its thread started.
fn ready(mode: CodexChatMode) -> Shim {
    let mut shim = Shim::new(setup(mode));
    shim.heard_core(json!({ "type": "control_request", "request_id": "req_1", "request": { "subtype": "initialize" } }));
    let out = shim.heard_codex(json!({ "id": 1, "result": { "userAgent": "pitwall/0.174.0 (Mac OS 26.4.0; arm64)", "codexHome": "/Users/me/.codex", "platformFamily": "unix", "platformOs": "macos" } }));
    let started = to_codex(&out).into_iter().find(|line| line["method"] == "thread/start").expect("the thread is started");
    let id = started["id"].as_u64().unwrap();
    shim.heard_codex(json!({ "id": 2, "result": { "data": [{ "id": "gpt-6-luna", "displayName": "GPT-6 Luna", "hidden": false, "supportedReasoningEfforts": [{ "reasoningEffort": "low" }, { "reasoningEffort": "ultra" }] }] } }));
    shim.heard_codex(json!({ "id": id, "result": {
        "thread": { "id": "01a2464b-4c96-70e1-add1-e0ac7c1228b6", "name": null },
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
