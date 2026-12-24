use std::process::Command;

use super::*;
use crate::agent::Agent;

fn core_at(root: &Path) -> Arc<Core> {
    let cfg = CoreConfig {
        registry_dir: root.join("registry"),
        claude_dir: root.join("claude").join("projects"),
        codex_home: root.join("codex"),
        antigravity_home: root.join("antigravity"),
        settings_file: root.join("config").join("settings.json"),
        claude_settings: root.join("claude").join("settings.json"),
        legacy_registries: Vec::new(),
        title: "Pitwall".into(),
    };
    Core::new(cfg, Arc::new(|_| {}))
}

fn git(dir: &Path, args: &[&str]) {
    let done = Command::new("git").arg("-C").arg(dir).args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"]).args(args).output().unwrap();
    assert!(done.status.success(), "{args:?}: {}", String::from_utf8_lossy(&done.stderr));
}

/// A repository under `root` with `files` committed.
fn repo(root: &Path, files: &[(&str, &str)]) -> PathBuf {
    let dir = root.join("paddock");
    fs::create_dir_all(&dir).unwrap();
    git(&dir, &["init", "-q"]);
    git(&dir, &["config", "user.email", "t@t"]);
    git(&dir, &["config", "core.autocrlf", "false"]);
    put(&dir, files);
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "-qm", "first"]);
    dir
}

fn put(dir: &Path, files: &[(&str, &str)]) {
    for (name, text) in files {
        let file = dir.join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
}

fn names(change: &change::Change) -> Vec<&str> {
    change.files.iter().map(|file| file.path.as_str()).collect()
}

/// The reader's flags hold nothing that writes, whichever agent reads: only Claude's three reading
/// tools and no MCP server, Codex's read-only sandbox.
#[test]
fn a_reader_never_gets_a_tool_that_writes() {
    let file = PathBuf::from("/tmp/reviews/_schema.json");
    for inline in [true, false] {
        let schema = Schema { text: SCHEMA, file: &file, inline, closed: &["**/.env".into()], servers: &["my docs".into(), "x".into()] };
        for agent in Agent::ALL {
            // Started in the freest mode a project's settings can name.
            let start = crate::start::Start { agent, mode: crate::start::Mode::AcceptEdits, ..Default::default() };
            let session = crate::start::new_uuid();
            let Some(args) = agent.module().judge_args(start, Some(&session), &schema) else {
                assert!(!agent.caps().background, "{agent:?} reads in the background and has no look");
                continue;
            };
            let after = |flag: &str| args.iter().position(|arg| arg == flag).and_then(|at| args.get(at + 1)).map(String::as_str);
            match agent {
                Agent::Claude => {
                    assert_eq!(after("--tools"), Some("Read,Grep,Glob"));
                    assert!(args.iter().any(|arg| arg == "--strict-mcp-config"));
                    // No hook of the project it reads runs, and what is closed to it stays so.
                    assert_eq!(after("--setting-sources"), Some("user"));
                    assert_eq!(after("--disallowedTools"), Some("Read(**/.env)"));
                    assert_eq!(after("--json-schema").is_some(), inline);
                }
                _ => {
                    assert_eq!(after("-s"), Some("read-only"));
                    assert!(args.contains(&"features.apps=false".to_string()) && args.contains(&"features.plugins=false".to_string()));
                    assert!(args.contains(&"mcp_servers={'my docs'={enabled=false},'x'={enabled=false}}".to_string()), "{args:?}");
                }
            }
            for arg in &args {
                assert!(!arg.contains("dangerous") && !arg.contains("bypass") && !arg.contains("acceptEdits") && arg != "--yolo" && arg != "--add-dir", "{arg}");
            }
        }
    }
}

/// What was changed before the give and wasn't touched since is none of the card's, committed
/// meanwhile or not; what was touched since is, marked.
#[test]
fn only_what_changed_since_the_give_is_the_cards() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = repo(tmp.path(), &[("mine.txt", "one\n"), ("both.txt", "one\n"), ("card.txt", "one\n"), ("gone.txt", "one\n"), ("undone.txt", "one\n")]);
    let path = dir.to_string_lossy().into_owned();
    put(&dir, &[("mine.txt", "mine\n"), ("both.txt", "mine\n"), ("undone.txt", "mine\n"), ("my new.txt", "mine\n"), ("lost.txt", "mine\n")]);
    fs::remove_file(dir.join("gone.txt")).unwrap();
    let base = take_base(&path, now_ms()).unwrap();

    // Nothing touched: nothing to read, and it says so.
    assert_eq!(build(&path, Scope::Card, Some(&base)).unwrap_err(), Why::Nothing);

    put(&dir, &[("both.txt", "mine and the card's\n"), ("undone.txt", "one\n"), ("src/new.txt", "the card's\n")]);
    fs::remove_file(dir.join("lost.txt")).unwrap();
    put(&dir, &[("card.txt", "the card's\n")]);
    git(&dir, &["commit", "-qm", "the card's", "card.txt"]);
    let change = build(&path, Scope::Card, Some(&base)).unwrap();
    assert_eq!(names(&change), ["both.txt", "card.txt", "src/new.txt"]);
    assert_eq!(change.files.iter().map(|file| file.mixed).collect::<Vec<_>>(), [true, false, false]);
    assert_eq!(change.undone, ["lost.txt", "undone.txt"]);
    assert!(change.files.iter().all(|file| file.patch.as_ref().is_some_and(|patch| patch.contains("the card's"))));
    assert!(!change.foreign);

    // The same files committed since are still the user's.
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "-qm", "all of it"]);
    let committed = build(&path, Scope::Card, Some(&base)).unwrap();
    assert_eq!(names(&committed), ["both.txt", "card.txt", "src/new.txt"]);

    // Someone else's commit is in it: told.
    put(&dir, &[("theirs.txt", "theirs\n")]);
    git(&dir, &["add", "-A"]);
    git(&dir, &["-c", "user.email=other@t", "commit", "-qm", "theirs"]);
    assert!(build(&path, Scope::Card, Some(&base)).unwrap().foreign);

    // Without a record there is no change of the card's to tell.
    assert_eq!(build(&path, Scope::Card, None).unwrap_err(), Why::NoBase);
}

/// No file that holds secrets or that the project ignores goes into what the reader is given, new,
/// changed, renamed or tracked by force; each is named as withheld.
#[test]
fn secrets_and_ignored_files_are_never_given() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = repo(tmp.path(), &[(".gitignore", "local/\n*.log\n"), (".env.production", "A=1\n"), ("config.txt", "TOKEN=s3cret-a\nmore\nand more\nof it\n"), ("a.txt", "one\n")]);
    put(&dir, &[("local/kept.txt", "one\n")]);
    git(&dir, &["add", "-f", "local/kept.txt"]);
    git(&dir, &["commit", "-qm", "forced"]);
    let path = dir.to_string_lossy().into_owned();
    let base = take_base(&path, now_ms()).unwrap();
    put(
        &dir,
        &[
            (".env", "KEY=s3cret-b\n"),
            (".env-staging", "KEY=s3cret-g\n"),
            (".dev.vars", "KEY=s3cret-h\n"),
            ("env.production", "KEY=s3cret-i\n"),
            ("paddock-1a2b3c.json", "{\"private_key\":\"s3cret-j\"}\n"),
            (".env.production", "A=s3cret-c\n"),
            ("deploy/server.pem", "s3cret-d\n"),
            ("local/kept.txt", "s3cret-e\n"),
            ("debug.log", "s3cret-f\n"),
            ("a.txt", "two\n"),
            (".env.example", "KEY=\n"),
        ],
    );
    git(&dir, &["mv", "config.txt", "id_rsa"]);

    for (scope, base) in [(Scope::Card, Some(&base)), (Scope::Uncommitted, None)] {
        let change = build(&path, scope, base).unwrap();
        let given = prompt(&change, scope, "Card", "", "", false, &[], "English", "mark");
        assert!(!given.contains("s3cret"), "{given}");
        assert!(given.contains("+two") && given.contains("+KEY="));
        let withheld: Vec<&str> = change.files.iter().filter(|file| file.withheld).map(|file| file.path.as_str()).collect();
        assert_eq!(withheld, [".dev.vars", ".env", ".env-staging", ".env.production", "deploy/server.pem", "env.production", "id_rsa", "local/kept.txt", "paddock-1a2b3c.json"]);
        // Closed to the reader by its own name where no pattern says it.
        let closed = closed(&change);
        assert!(closed.contains(&"local/kept.txt".to_string()) && closed.contains(&"paddock-1a2b3c.json".to_string()) && closed.contains(&"**/.env".to_string()));
        assert!(!given.contains("debug.log"));
    }
}

/// What the two agents say for a run that ended well (Claude Code 2.1.358, Codex 0.178.0, seen on
/// 24 Dec 2026), cut to the fields that are read.
const CLAUDE_SAID: &str = r#"{"type":"result","subtype":"success","is_error":false,"api_error_status":null,"num_turns":2,"result":"{\"read\":true}","stop_reason":"tool_use","session_id":"0b0c9d6a-7f55-4b4e-9d3f-0d8f6b1c2a11","structured_output":{"read":true,"findings":[{"kind":"error","title":"An empty list divides by zero","detail":"mean([]) gives NaN.","file":"mean.js","line":2}],"earlier":[]}}"#;
const CODEX_SAID: [&str; 6] = [
    r#"{"type":"thread.started","thread_id":"0199a213-81c0-7800-8aa1-bbab2a035a53"}"#,
    r#"{"type":"item.completed","item":{"id":"item_0","type":"error","message":"deprecated","severity":"warning"}}"#,
    r#"{"type":"turn.started"}"#,
    r#"{"type":"item.completed","item":{"id":"item_1","type":"agent_message","text":"I'll read the file.","phase":"commentary"}}"#,
    r#"{"type":"item.completed","item":{"id":"item_9","type":"agent_message","text":"{\"read\":true,\"findings\":[],\"earlier\":[{\"n\":1,\"fixed\":true,\"detail\":\"It checks the length.\"}]}","phase":"final_answer"}}"#,
    r#"{"type":"turn.completed","usage":{"input_tokens":1}}"#,
];

fn said(agent: Agent, lines: &[&str]) -> Judged {
    let mut so_far = Judged::default();
    for line in lines {
        agent.module().judged(line, &mut so_far);
    }
    so_far
}

fn finding(id: u32, title: &str) -> Finding {
    Finding { id, kind: Kind::Error, title: title.into(), detail: "Why.".into(), file: Some("a.txt".into()), line: Some(3) }
}

/// "Nothing found" is only ever what an agent said whole: an answer that is empty, was cut, came
/// from a run that failed, has another shape or says that nothing was read is something else.
#[test]
fn an_answer_that_isnt_one_never_reads_as_nothing_found() {
    let found = outcome(true, &said(Agent::Claude, &[CLAUDE_SAID]), &[], 7).unwrap().0;
    let Outcome::Findings { findings } = found else { panic!("{found:?}") };
    assert_eq!((findings[0].id, findings[0].file.as_deref(), findings[0].line), (7, Some("mean.js"), Some(2)));

    let two = [finding(1, "One"), finding(2, "Two")];
    let (clean, earlier) = outcome(true, &said(Agent::Codex, &CODEX_SAID), &two, 3).unwrap();
    assert_eq!(clean, Outcome::Findings { findings: Vec::new() });
    // The one it said nothing of isn't fixed.
    assert_eq!(earlier.iter().map(|earlier| earlier.fixed).collect::<Vec<_>>(), [Some(true), None]);

    // Cut before the turn's end, a process that failed, no word at all.
    assert_eq!(outcome(true, &said(Agent::Codex, &CODEX_SAID[..5]), &[], 1), Err(Why::Agent));
    assert_eq!(outcome(false, &said(Agent::Codex, &CODEX_SAID), &[], 1), Err(Why::Agent));
    assert_eq!(outcome(true, &Judged::default(), &[], 1), Err(Why::Agent));
    let failed = r#"{"type":"turn.failed","error":{"message":"You've hit your usage limit. Try again later."}}"#;
    assert_eq!(outcome(false, &said(Agent::Codex, &[failed]), &[], 1), Err(Why::Limit));
    let refused = r#"{"type":"result","subtype":"success","is_error":true,"api_error_status":429,"result":"You've hit your limit"}"#;
    assert_eq!(outcome(false, &said(Agent::Claude, &[refused]), &[], 1), Err(Why::Limit));

    let whole = |answer: &str| Judged { answer: Some(answer.into()), whole: true, ..Judged::default() };
    assert_eq!(outcome(true, &whole("  "), &[], 1), Err(Why::Unread));
    assert_eq!(outcome(true, &whole(r#"{"read":false,"findings":[],"earlier":[]}"#), &[], 1), Err(Why::Unread));
    // Another shape, or half of one: its words, never an empty list.
    for text in [r#"{"read":true,"findings":[{"kind":"err"#, r#"{"read":true}"#, "{}", "It looks good to me."] {
        assert_eq!(outcome(true, &whole(text), &[], 1).unwrap().0, Outcome::Text { text: text.into() });
    }
    // A file outside the project is none.
    let out = r#"```json
{"read":true,"findings":[{"kind":"risk","title":"T","detail":"","file":"../../etc/passwd","line":1}],"earlier":[]}
```"#;
    let Outcome::Findings { findings } = outcome(true, &whole(out), &[], 1).unwrap().0 else { panic!() };
    assert_eq!((findings[0].file.clone(), findings[0].line), (None, None));
}

const SESSION: &str = "0b0c9d6a-7f55-4b4e-9d3f-0d8f6b1c2a11";

/// A card in review with a review of its own; its project isn't on the disk.
fn reviewed(core: &Arc<Core>, root: &Path) -> String {
    let dir = root.join("listed");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("package.json"), r#"{"name":"listed","scripts":{"dev":"vite"}}"#).unwrap();
    let path = dir.to_string_lossy().into_owned();
    core.add_project(&path).unwrap();
    let id = core.board_add(&path, "Card", "", &[]).unwrap().id;
    core.board_move(&id, "review", 0).unwrap();
    core.board().cards.iter_mut().find(|card| card.id == id).unwrap().session = Some(SESSION.into());
    let findings = vec![finding(1, "First"), finding(2, "Second")];
    let record = Record { round: 1, outcome: Some(Outcome::Findings { findings }), next: 3, ..Record::new(Agent::Claude, Agent::Codex, Scope::Card, String::new()) };
    locked(&core.eyes.state).records.insert(id.clone(), record);
    id
}

/// The findings are written into the tab of the card's own session alone: nothing under a dialog,
/// nothing into a shell its agent left, nothing where the session can't be told.
#[test]
fn findings_go_to_the_cards_own_session_alone() {
    let tmp = tempfile::tempdir().unwrap();
    let core = core_at(tmp.path());
    let id = reviewed(&core, tmp.path());
    let text = message(&locked(&core.eyes.state).records[&id], &[2], "Mind the tests.").unwrap();
    assert!(text.contains("Second") && text.contains("Mind the tests.") && !text.contains("First"));

    let wrote = std::cell::RefCell::new(Vec::new());
    let give = |place: Place, skip: Option<SendSkip>| {
        core.eye_give_with(
            &id,
            &text,
            |agent, session| if (agent, session) == (Agent::Claude, SESSION) { place } else { Place::Unsure },
            |tab, text| {
                if skip.is_none() {
                    wrote.borrow_mut().push((tab, text.to_string()));
                }
                (skip, false)
            },
            |_| true,
        )
    };
    assert_eq!(give(Place::Tab(7), Some(SendSkip::Dialog)), Came::Dialog);
    assert_eq!(give(Place::Tab(7), Some(SendSkip::Ended)), Came::Ended);
    assert_eq!(give(Place::Tab(7), Some(SendSkip::Unhooked)), Came::Unheard);
    assert_eq!(give(Place::Ended(Some(7)), None), Came::Ended);
    assert_eq!(give(Place::Away, None), Came::Away);
    assert_eq!(give(Place::Unsure, None), Came::Unheard);
    assert_eq!(give(Place::Resting(7), None), Came::Starting);
    assert!(wrote.borrow().is_empty());
    assert_eq!(give(Place::Tab(7), None), Came::Sent);
    assert_eq!(*wrote.borrow(), [(7, text.clone())]);

    // What wasn't sent is still there to send.
    assert_eq!(locked(&core.eyes.state).records[&id].open().len(), 2);
    assert!(locked(&core.eyes.state).records[&id].sent.is_none());
}

/// Nothing is read by itself with less than the least left of the reader's week, and the card says
/// why; nor without a word of the card's own change.
#[test]
fn nothing_is_read_by_itself_under_the_limit() {
    let tmp = tempfile::tempdir().unwrap();
    let core = core_at(tmp.path());
    // No reader starts in this test.
    locked(&core.eyes.state).over = true;
    let id = reviewed(&core, tmp.path());
    let order = || Order { card: id.clone(), reader: Agent::Codex, scope: Scope::Card, focus: String::new(), auto: true };
    let used = |share: f64| core.laps_fuel(Agent::Codex, "main", vec![("main".into(), Some((Some((share, Some(now_ms() + 3_600_000))), Vec::new())))]);

    used(10.0);
    core.eye_by_itself(order());
    assert!(locked(&core.eyes.state).queue.is_empty(), "read without the card's own change");
    locked(&core.eyes.state).bases.insert(id.clone());
    used(86.0);
    core.eye_by_itself(order());
    assert!(locked(&core.eyes.state).queue.is_empty());
    assert_eq!(locked(&core.eyes.state).skipped.get(&id), Some(&Skip::Fuel));
    used(84.0);
    core.eye_by_itself(order());
    assert_eq!(locked(&core.eyes.state).queue.len(), 1);

    // Its turn come: read only while the switch is still on and the week still holds enough.
    core.lock().found.insert(Agent::Codex);
    assert!(!core.eye_due(&order()), "read with the switch off");
    assert!(core.eye_due(&Order { auto: false, ..order() }));
    let path = core.board_state()[0].path.clone();
    core.set_project_settings(&path, crate::settings::ProjectSettings { second_eye: true, ..core.settings().project(&path) });
    assert!(core.eye_due(&order()));
    used(86.0);
    assert!(!core.eye_due(&order()));
    assert_eq!(locked(&core.eyes.state).skipped.get(&id), Some(&Skip::Fuel));
}

/// The reviews are the user's alone to read, live with their card, and go as it is done.
#[test]
fn a_review_goes_with_its_card() {
    let tmp = tempfile::tempdir().unwrap();
    let core = core_at(tmp.path());
    let id = reviewed(&core, tmp.path());
    core.eyes.keep(&id);
    assert!(core.eyes.write(&core.eyes.base_file(&id), &Base { at: 1, head: None, dirty: Default::default() }));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for file in [core.eyes.record_file(&id), core.eyes.base_file(&id)] {
            assert_eq!(fs::metadata(file).unwrap().permissions().mode() & 0o777, 0o600);
        }
    }
    drop(core);
    let core = core_at(tmp.path());
    let view = core.second_eyes();
    assert!(view.cards.iter().any(|eye| eye.card == id && eye.base && eye.record.as_ref().is_some_and(|record| record.open().len() == 2)));

    core.board_move(&id, "done", 0).unwrap();
    assert!(core.second_eyes().cards.is_empty());
    assert!(!core.eyes.record_file(&id).exists() && !core.eyes.base_file(&id).exists());
}

/// A look that began by itself, or waits in line, goes no further once its card left review, and the
/// one due as it comes back isn't lost to the one still ending; what was open before a send is asked
/// about again whatever was sent.
#[test]
fn a_look_follows_its_card_and_forgets_no_finding() {
    let tmp = tempfile::tempdir().unwrap();
    let core = core_at(tmp.path());
    let id = reviewed(&core, tmp.path());
    // No reader starts in this test.
    locked(&core.eyes.state).over = true;
    locked(&core.eyes.state).bases.insert(id.clone());
    let order = || Order { card: id.clone(), reader: Agent::Codex, scope: Scope::Card, focus: String::new(), auto: true };
    let cancel = Arc::new(AtomicBool::new(false));
    locked(&core.eyes.state).running.insert(id.clone(), Run { order: order(), since: 1, cancel: Arc::clone(&cancel), pid: None });

    core.board_move(&id, "queued", 0).unwrap();
    assert!(cancel.load(Ordering::SeqCst));
    core.board_move(&id, "review", 0).unwrap();
    core.eye_by_itself(order());
    assert!(locked(&core.eyes.state).wanted.contains_key(&id) && locked(&core.eyes.state).queue.is_empty());
    locked(&core.eyes.state).running.clear();
    core.eye_by_itself(order());
    assert_eq!(locked(&core.eyes.state).queue.len(), 1);
    core.board_move(&id, "queued", 0).unwrap();
    assert!(locked(&core.eyes.state).queue.is_empty());

    core.eye_sent(&id, vec![2]);
    core.eye_sent(&id, vec![1]);
    let record = locked(&core.eyes.state).records[&id].clone();
    assert_eq!(record.sent.as_ref().unwrap().ids, [1, 2]);
    core.eye_sent(&id, Vec::new());
    assert_eq!(locked(&core.eyes.state).records[&id].asked_again().len(), 2);
}

/// A name that isn't UTF-8 takes its whole record with it: the names after it stay with their own
/// letters.
#[test]
fn an_unreadable_name_shifts_no_other() {
    let told = b"M\0a\xff.txt\0D\0gone.txt\0R100\0old\xff\0new.txt\0A\0.env\0";
    assert_eq!(change::statuses(told), (vec![('D', None, "gone.txt".into()), ('A', None, ".env".into())], 2));
}
