//! The made-up home a record is taken in, its stand-ins for `claude`, `codex` and the user's shell,
//! and what they wrote down, made the same on every run and every machine.

use std::collections::{BTreeMap, HashMap};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;

use serde_json::{json, Value};

use super::super::*;
use crate::settings::ClaudeAccount;

/// Set for the process a record is taken in: its folder.
const HOME_OF_RECORD: &str = "PITWALL_RECORD_DIR";
/// How long that process has.
const LIMIT: Duration = Duration::from_secs(300);
/// How long an agent has to be started.
const START_LIMIT: Duration = Duration::from_secs(20);

/// A session with a log of Claude Code's, one with a rollout of Codex's, and more of each.
pub const CLAUDE: &str = "0b7c2f4e-9a51-4c1d-8f3e-2d6a5b9c1e07";
pub const CLAUDE_ENTRY: &str = "3f1e9d2c-7b6a-4958-a7c6-5d4e3f2a1b0c";
pub const CODEX: &str = "01a2464b-4c96-70e1-add1-e0ac7c1228b6";
pub const CODEX_READ_ONLY: &str = "01a2464b-4c96-70e1-add1-e0ac7c122a01";
pub const CODEX_SIDE: &str = "01a2464b-4c96-70e1-add1-e0ac7c122a02";
/// A thread a Codex chat of Pitwall's started.
pub const CODEX_CHAT: &str = "01a2464b-4c96-70e1-add1-e0ac7c122a03";
/// A conversation of Antigravity's, with a transcript, that no `agy` holds.
pub const ANTIGRAVITY: &str = "4c3b2a19-0f8e-4d7c-9b6a-5f4e3d2c1b0a";

/// What an agent or npm left in the environment Pitwall itself was started with: each road says
/// for itself what of it an agent may see.
const CARRIED: [&str; 27] = [
    "CLAUDECODE",
    "CLAUDE_CODE_CHILD_SESSION",
    "CLAUDE_CODE_SESSION_ID",
    "CLAUDE_CODE_SESSION_ATTENDED",
    "CLAUDE_CODE_ENTRYPOINT",
    "CLAUDE_CODE_EXECPATH",
    "CLAUDE_CODE_MESSAGING_SOCKET",
    "CLAUDE_CODE_MESSAGING_TOKEN",
    "CLAUDE_PID",
    "CLAUDE_EFFORT",
    "AI_AGENT",
    "PITWALL_PROMPT",
    "PITWALL_IMAGES",
    "CODEX_THREAD_ID",
    "CODEX_SESSION_ID",
    "ANTIGRAVITY_CONVERSATION_ID",
    "ANTIGRAVITY_CSRF_TOKEN",
    "npm_config_prefix",
    "npm_lifecycle_event",
    "INIT_CWD",
    "NODE",
    "CLAUDE_CODE_RESUME_INTERRUPTED_TURN",
    "OSC7577_TOKEN",
    "TERM_PROGRAM",
    "CLAUDE_CONFIG_DIR",
    "CLAUDE_CODE_REMOTE_MEMORY_DIR",
    "PITWALL_UNRELATED",
];

/// Every stand-in writes down what it was given, in a folder of its own: its name, its folder, its
/// arguments and its environment. `done` is there once it did.
const WRITE_DOWN: &str = r#"#!/bin/sh
n=1
until mkdir "@OUT@/$n" 2>/dev/null; do n=$((n + 1)); done
dir="@OUT@/$n"
{ printf '%s\0' '@NAME@' "$(pwd -P)"; for arg in "$@"; do printf '%s\0' "$arg"; done; } > "$dir/argv"
/usr/bin/env -0 > "$dir/env"
"#;

/// The user's shell: runs the line it is given, and as the shell that stays, each line typed.
const SHELL: &str = r#"
: > "$dir/done"
case "$1 $2 $3" in
  "-l -i -c") exec /bin/sh -c "$4" ;;
  "-l -c "*) exec /bin/sh -c "$3" ;;
esac
while IFS= read -r line; do
  /bin/sh -c "$line"
done
"#;

/// `claude`: a chat answers what it is asked, a run in the background reads its prompt and answers,
/// and in a tab it ends at once, unless `stay` is there (a session that sits idle).
const CLAUDE_CLI: &str = r#"
case "$1 $2 $3" in
  "--version  ") echo "2.1.400 (Claude Code)"; : > "$dir/done"; exit 0 ;;
  "mcp get "*) echo "No MCP server named pitwall" >&2; : > "$dir/done"; exit 1 ;;
  "auth status "*) echo '{"loggedIn":true}'; : > "$dir/done"; exit 0 ;;
esac
case " $* " in
  *" --input-format stream-json "*)
    : > "$dir/done"
    while IFS= read -r line; do
      id=$(printf '%s' "$line" | sed -n 's/.*"request_id":"\([^"]*\)".*/\1/p')
      case "$line" in
        *'"type":"control_request"'*)
          printf '%s\n' '{"type":"control_response","response":{"subtype":"success","request_id":"'"$id"'","response":{"commands":[],"models":[],"account":{"subscriptionType":"max"}}}}'
          ;;
      esac
    done
    exit 0
    ;;
  *" -p "*)
    cat > "$dir/stdin"
    : > "$dir/done"
    echo "An answer."
    exit 0
    ;;
esac
if [ -e "@OUT@/../stay" ]; then
  printf '{"pid":%s,"sessionId":"%s","cwd":"%s","status":"idle","entrypoint":"cli"}' "$$" "$(cat "@OUT@/../stay")" "$(pwd -P)" > "@HOME@/.claude/sessions/$$.json"
  : > "$dir/done"
  trap 'rm -f "@HOME@/.claude/sessions/$$.json"; exit 0' TERM
  while :; do sleep 0.1; done
fi
: > "$dir/done"
"#;

/// `agy`: tells its version and its MCP servers, takes the radio's entry, its ACP server answers
/// what a chat's shim asks, and in a tab it ends at once.
const AGY_CLI: &str = r#"
case "$1 $2" in
  "--version ") echo "1.6.1" ;;
  "mcp list") echo "NAME  TYPE  STATUS  COMMAND/URL" ;;
  "models ") printf 'gemini-3.5-flash\tGemini 3.5 Flash\n' ;;
  "conversations list") printf '%s  12 KB  2026-12-20 10:00  idle  A look\n' '@ANTIGRAVITY@' ;;
  "acp ")
    while IFS= read -r line; do
      printf '%s\n' "$line" >> "$dir/stdin"
      id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
      [ -n "$id" ] || continue
      case "$line" in
        *'"method":"initialize"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":1,"agentCapabilities":{"loadSession":true,"promptCapabilities":{"image":true}},"agentInfo":{"name":"agy","version":"1.6.1"}}}\n' "$id" ;;
        *'"method":"session/new"'*)
          printf '{"jsonrpc":"2.0","id":%s,"result":{"sessionId":"0b1c2d3e-4f50-4617-8293-a4b5c6d7e8f9","modes":{"currentModeId":"auto","availableModes":[{"id":"auto","name":"Auto"},{"id":"default","name":"Default"},{"id":"plan","name":"Plan"}]},"models":{"currentModelId":"gemini-3.5-pro","availableModels":[{"modelId":"gemini-3.5-pro","name":"Gemini 3.5 Pro"},{"modelId":"gemini-3.5-flash","name":"Gemini 3.5 Flash"}]}}}\n' "$id"
          : > "$dir/done"
          ;;
        *'"method":"session/load"'*)
          printf '{"jsonrpc":"2.0","id":%s,"result":{"modes":{"currentModeId":"auto","availableModes":[{"id":"auto","name":"Auto"},{"id":"default","name":"Default"},{"id":"plan","name":"Plan"}]}}}\n' "$id"
          : > "$dir/done"
          ;;
        *'"method":"session/prompt"'*) : > "$dir/turned" ;;
        *) printf '{"jsonrpc":"2.0","id":%s,"result":{}}\n' "$id" ;;
      esac
    done
    exit 0
    ;;
esac
: > "$dir/done"
"#;

/// `codex`: its app server answers what a chat's shim asks, `exec` reads its prompt and answers,
/// and in a tab it ends at once.
const CODEX_CLI: &str = r#"
case "$1 $2" in
  "--version ") echo "codex-cli 0.178.0" ;;
  "mcp get") echo "No MCP server named pitwall" >&2; : > "$dir/done"; exit 1 ;;
  "mcp list") [ "$CODEX_HOME" = "@HOME@/.codex" ] && echo '[{"name":"docs","enabled":true,"transport":{"type":"stdio","command":"docs-server","args":["--stdio"],"env":null,"env_vars":[],"cwd":null}}]' || echo '[]' ;;
  "app-server "*)
    while IFS= read -r line; do
      printf '%s\n' "$line" >> "$dir/stdin"
      id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
      thread=$(printf '%s' "$line" | sed -n 's/.*"threadId":"\([^"]*\)".*/\1/p')
      [ -n "$id" ] || continue
      case "$line" in
        *'"ephemeral":true'*) printf '{"id":%s,"error":{"code":-32600,"message":"no"}}\n' "$id" ;;
        *'"method":"config/read"'*) printf '{"id":%s,"result":{"config":{"mcp_servers":{"docs":{"command":"docs-server"}}}}}\n' "$id" ;;
        *'"method":"initialize"'*) printf '{"id":%s,"result":{"userAgent":"pitwall/0.178.0","platformFamily":"unix","platformOs":"macos"}}\n' "$id" ;;
        *'"method":"hooks/list"'*)
          printf '{"id":%s,"result":{"data":[]}}\n' "$id"
          : > "$dir/done"
          ;;
        *'"method":"model/list"'* | *'"method":"thread/turns/list"'*) printf '{"id":%s,"result":{"data":[]}}\n' "$id" ;;
        *'"method":"thread/start"'* | *'"method":"thread/resume"'* | *'"method":"thread/fork"'*)
          printf '{"id":%s,"result":{"thread":{"id":"%s","name":null},"model":"gpt-6.1-sol","reasoningEffort":"medium","approvalPolicy":"untrusted","sandbox":{"type":"readOnly","networkAccess":false}}}\n' "$id" "${thread:-01a2464b-4c96-70e1-add1-e0ac7c1200ff}"
          : > "$dir/done"
          ;;
        *'"method":"turn/start"'*)
          printf '{"id":%s,"result":{"turn":{"id":"turn-1","status":"inProgress"}}}\n' "$id"
          : > "$dir/turned"
          ;;
        *) printf '{"id":%s,"result":{}}\n' "$id" ;;
      esac
    done
    exit 0
    ;;
  "--no-daemon exec")
    cat > "$dir/stdin"
    printf '%s\n' '{"type":"thread.started","thread_id":"01a2464b-4c96-70e1-add1-e0ac7c1200ee"}' '{"type":"item.completed","item":{"type":"agent_message","text":"An answer."}}'
    ;;
esac
: > "$dir/done"
"#;

/// Takes the record `name` in a process of its own (this test binary, running `test` alone) and
/// compares it with `expected`. In that process: `take`, whose text is the record.
pub fn record(name: &str, test: &str, expected: &str, take: impl FnOnce(&mut World)) {
    if let Some(root) = std::env::var_os(HOME_OF_RECORD) {
        let mut world = World::enter(Path::new(&root));
        take(&mut world);
        world.leave();
        return;
    }

    let tmp = tempfile::tempdir().unwrap();
    // As the file system names it: what is written down is compared with it.
    let root = fs::canonicalize(tmp.path()).unwrap();
    let mut command = std::process::Command::new(std::env::current_exe().unwrap());
    let test = test.split_once("::").map_or(test, |(_, inside)| inside);
    command.args([test, "--exact", "--nocapture", "--test-threads=1"]);
    furnish(&root);
    command.env_clear().envs(environment(&root)).process_group(0);
    command.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    let child = command.spawn().unwrap();
    let pid = child.id();
    let (done, over) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let _ = done.send(child.wait_with_output());
    });
    let output = match over.recv_timeout(LIMIT) {
        Ok(output) => output.unwrap(),
        Err(_) => {
            process::stop_groups(&[pid], Duration::from_millis(200), Duration::from_secs(2));
            panic!("the record {name} took over {LIMIT:?}");
        }
    };
    let said = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
    assert!(output.status.success(), "the record {name} was not taken:\n{said}");
    let taken = fs::read_to_string(root.join("record")).unwrap_or_else(|_| panic!("no record {name}:\n{said}"));
    same(name, &taken, expected);
}

/// `taken` is `expected`, line by line; else where they part, and where `taken` is whole.
pub fn same(name: &str, taken: &str, expected: &str) {
    if taken == expected {
        return;
    }
    let file = std::env::temp_dir().join(format!("pitwall-record-{name}.txt"));
    fs::write(&file, taken).unwrap();
    let at = taken.lines().zip(expected.lines()).position(|(taken, expected)| taken != expected).unwrap_or_else(|| taken.lines().count().min(expected.lines().count()));
    let heading = taken.lines().take(at + 1).filter(|line| line.starts_with("## ")).last().unwrap_or("its beginning");
    let line = |text: &str| text.lines().nth(at).unwrap_or("(nothing)").to_string();
    panic!(
        "the record {name} differs at line {} ({heading}):\n  expected: {}\n  taken:    {}\nThe whole of what was taken is in {}.\nWhat an agent is started with, or a file that names one, changed: is it meant to?",
        at + 1,
        line(expected),
        line(taken),
        file.display()
    );
}

/// The environment of the process a record is taken in: nothing of the user's.
fn environment(root: &Path) -> Vec<(String, String)> {
    let mut environment: Vec<(String, String)> = CARRIED.iter().map(|name| (name.to_string(), format!("carried-{}", name.to_lowercase()))).collect();
    let path = |inside: &str| root.join(inside).to_string_lossy().into_owned();
    environment.extend([
        (HOME_OF_RECORD.to_string(), root.to_string_lossy().into_owned()),
        ("HOME".into(), path("home")),
        // The home Pitwall follows as Codex's main one.
        ("CODEX_HOME".into(), path("home/.codex")),
        ("PATH".into(), format!("{}:/usr/bin:/bin", path("bin"))),
        ("SHELL".into(), path("the user's/shell")),
        ("TMPDIR".into(), path("tmp")),
    ]);
    if let Ok(libraries) = std::env::var("LD_LIBRARY_PATH") {
        environment.push(("LD_LIBRARY_PATH".into(), libraries));
    }
    environment
}

/// The folders, the stand-ins and the sessions already there.
fn furnish(root: &Path) {
    for dir in ["bin", "tmp", "out", "the user's", "home/.claude/projects", "home/.claude/sessions", "home/.codex", "home/.claude-apart/projects", "home/.claude-side", "home/.codex-side", "home/.gemini/antigravity-cli", "pits/paddock"] {
        fs::create_dir_all(root.join(dir)).unwrap();
    }
    std::os::unix::fs::symlink(root.join("home/.claude/projects"), root.join("home/.claude-side/projects")).unwrap();
    for (file, name, rest) in [("the user's/shell", "shell", SHELL), ("bin/claude", "claude", CLAUDE_CLI), ("bin/codex", "codex", CODEX_CLI), ("bin/agy", "agy", AGY_CLI)] {
        let text = format!("{WRITE_DOWN}{rest}").replace("@NAME@", name).replace("@OUT@", &root.join("out").to_string_lossy()).replace("@HOME@", &root.join("home").to_string_lossy()).replace("@ANTIGRAVITY@", ANTIGRAVITY);
        let file = root.join(file);
        fs::write(&file, text).unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
    }

    // Every account is signed in by a file of its own: the machine's Keychain is never asked.
    for file in [".claude/.credentials.json", ".claude-side/.credentials.json", ".claude-apart/.credentials.json", ".codex/auth.json", ".codex-side/auth.json"] {
        fs::write(root.join("home").join(file), "{}").unwrap();
    }

    let project = root.join("pits/paddock").to_string_lossy().into_owned();
    let logs = root.join("home/.claude/projects").join(crate::claude::encode_project_path(&project));
    fs::create_dir_all(&logs).unwrap();
    let said = json!({ "type": "user", "uuid": CLAUDE_ENTRY, "sessionId": CLAUDE, "cwd": project, "timestamp": "2026-12-20T10:00:00.000Z", "message": { "role": "user", "content": "hello" } });
    fs::write(logs.join(format!("{CLAUDE}.jsonl")), format!("{said}\n")).unwrap();
    for (home, id, originator) in [(".codex", CODEX, "codex_cli_rs"), (".codex", CODEX_READ_ONLY, "codex_cli_rs"), (".codex-side", CODEX_SIDE, "codex_cli_rs"), (".codex", CODEX_CHAT, "pitwall")] {
        let day = root.join("home").join(home).join("sessions/2026/12/20");
        fs::create_dir_all(&day).unwrap();
        let source = if originator == "pitwall" { "vscode" } else { "cli" };
        let meta = json!({ "timestamp": "2026-12-20T10:00:00.000Z", "type": "session_meta", "payload": { "id": id, "session_id": id, "timestamp": "2026-12-20T10:00:00.000Z", "cwd": project, "originator": originator, "source": source } });
        fs::write(day.join(format!("rollout-2026-12-20T10-00-00-{id}.jsonl")), format!("{meta}\n")).unwrap();
    }
    let logs = root.join("home/.gemini/antigravity-cli/brain").join(ANTIGRAVITY).join(".system_generated/logs");
    fs::create_dir_all(&logs).unwrap();
    fs::write(logs.join("transcript_full.jsonl"), "{\"source\":\"USER_EXPLICIT\",\"type\":\"USER_INPUT\",\"status\":\"DONE\"}\n").unwrap();
}

/// What one stand-in wrote down.
pub struct Seen {
    name: String,
    cwd: String,
    args: Vec<String>,
    env: BTreeMap<String, String>,
    stdin: Option<String>,
}

/// The process a record is taken in: its core, and the record so far.
pub struct World {
    pub root: PathBuf,
    pub core: Arc<Core>,
    /// The listed project.
    pub project: String,
    /// The environment the stand-ins' is told apart from.
    base: BTreeMap<String, String>,
    /// Each way the environment differed, by the order it was first seen in.
    environments: Vec<String>,
    record: String,
    /// Names for what is another on every run.
    names: Vec<(String, String)>,
}

impl World {
    fn enter(root: &Path) -> Self {
        // Nothing but the stand-ins can be started from here.
        for agent in ["claude", "codex"] {
            assert_eq!(process::terminal_program(agent), Some(root.join("bin").join(agent)), "{agent} isn't the stand-in");
        }
        assert_eq!(std::env::var_os("SHELL"), Some(root.join("the user's/shell").into_os_string()));
        assert_eq!(dirs::home_dir(), Some(root.join("home")));

        let core = core_in(root, Arc::new(|_| {}));
        let project = root.join("pits/paddock").to_string_lossy().into_owned();
        core.add_project(&project).unwrap();
        let mut settings = core.settings();
        let account = |id: &str, dir: &str| ClaudeAccount { id: id.into(), name: id.into(), dir: root.join("home").join(dir).to_string_lossy().into_owned(), shared: false, sync: false };
        settings.accounts.others = vec![account("side", ".claude-side"), account("apart", ".claude-apart")];
        settings.agents.of_mut(crate::agent::Agent::Codex).accounts.others = vec![account("codex-side", ".codex-side")];
        settings.projects_dir = Some(root.join("pits").to_string_lossy().into_owned());
        core.set_settings(settings);
        core.chat_trust(&project).unwrap();
        assert!(Agent::ALL.into_iter().all(|agent| core.agent_on(agent)), "every agent is on");

        let names = vec![
            (std::env::current_exe().unwrap().to_string_lossy().into_owned(), "<pitwall>".to_string()),
            (t!("board.summaryPrompt"), "<the summary asked for>".to_string()),
            (t!("core.laps.prompt.summary"), "<the lap's summary asked for>".to_string()),
            (t!("board.imagesPrompt"), "<the images named>".to_string()),
            (root.join("the user's/shell").to_string_lossy().replace('\'', "'\\''"), "<shell>".to_string()),
            (root.join("the user's/shell").to_string_lossy().into_owned(), "<shell>".to_string()),
            (project.clone(), "<project>".to_string()),
            (root.join("home").to_string_lossy().into_owned(), "~".to_string()),
            (root.to_string_lossy().into_owned(), "<root>".to_string()),
            (CLAUDE.into(), "<claude session>".into()),
            (CLAUDE_ENTRY.into(), "<claude entry>".into()),
            (CODEX.into(), "<codex session>".into()),
            (CODEX_READ_ONLY.into(), "<read-only codex session>".into()),
            (CODEX_SIDE.into(), "<side codex session>".into()),
            (CODEX_CHAT.into(), "<codex chat's session>".into()),
            (ANTIGRAVITY.into(), "<antigravity session>".into()),
        ];
        Self { root: root.to_path_buf(), core, project, base: std::env::vars().filter(|(name, _)| !SHELLS_OWN.contains(&name.as_str())).collect(), environments: Vec::new(), record: String::new(), names }
    }

    /// Writes the record: what was seen, then the environments it names.
    fn leave(&mut self) {
        let mut record = std::mem::take(&mut self.record);
        if !self.environments.is_empty() {
            record.push_str("\n# Environments\n");
        }
        for (at, differs) in self.environments.iter().enumerate() {
            record.push_str(&format!("\n{}:\n{differs}", at + 1));
        }
        fs::write(self.root.join("record"), record).unwrap();
    }

    pub fn path(&self, inside: &str) -> String {
        self.root.join(inside).to_string_lossy().into_owned()
    }

    /// `text` with what is another on every run named.
    pub fn named(&self, text: &str) -> String {
        let mut text = text.to_string();
        for (real, name) in &self.names {
            text = text.replace(real.as_str(), name);
        }
        plain(&text)
    }

    /// A part of the record.
    pub fn part(&mut self, title: &str) {
        self.record.push_str(&format!("\n# {title}\n"));
    }

    /// `real` is called `name` from here on.
    pub fn call(&mut self, real: &str, name: &str) {
        self.names.insert(0, (real.to_string(), name.to_string()));
    }

    /// `text` as it is, line by line, under `title`.
    pub fn write(&mut self, title: &str, text: &str) {
        let lines: String = text.lines().map(|line| format!("{}\n", self.named(line))).collect();
        self.record.push_str(&format!("\n## {title}\n{lines}"));
    }

    /// One road: `act`, then what the `count` stand-ins it started wrote down, then every tab
    /// closed.
    pub fn road<T>(&mut self, title: &str, count: usize, act: impl FnOnce(&Arc<Core>) -> T) -> T {
        let core = Arc::clone(&self.core);
        let came = act(&core);
        self.seen(title, count);
        self.close();
        came
    }

    /// `road` whose stand-ins start side by side, in whichever order.
    pub fn road_in_any_order<T>(&mut self, title: &str, count: usize, act: impl FnOnce(&Arc<Core>) -> T) -> T {
        let core = Arc::clone(&self.core);
        let came = act(&core);
        self.look(title, count, "done", true);
        self.close();
        came
    }

    /// `road` of one Codex chat with a message: what its thread and its first turn were asked with.
    pub fn turn<T>(&mut self, title: &str, act: impl FnOnce(&Arc<Core>) -> T) -> T {
        self.turns(title, 1, act)
    }

    /// `turn` with `count` stand-ins started: the chat's process and what was asked before it (an
    /// Antigravity chat's models, its conversations' list).
    pub fn turns<T>(&mut self, title: &str, count: usize, act: impl FnOnce(&Arc<Core>) -> T) -> T {
        let core = Arc::clone(&self.core);
        let came = act(&core);
        self.look_turned(title, count);
        self.close();
        came
    }

    /// `road` without closing anything.
    pub fn seen(&mut self, title: &str, count: usize) {
        self.look(title, count, "done", false);
    }

    /// What `count` stand-ins wrote down by the time each left its `mark`.
    fn look(&mut self, title: &str, count: usize, mark: &str, in_any_order: bool) {
        self.look_for(title, count, (mark, count), in_any_order);
    }

    /// What `count` stand-ins wrote down by the time one chat's turn began (`turned`).
    fn look_turned(&mut self, title: &str, count: usize) {
        self.look_for(title, count, ("turned", 1), false);
    }

    /// What `count` stand-ins wrote down once `marks` of them left `mark`.
    fn look_for(&mut self, title: &str, count: usize, (mark, marks): (&str, usize), in_any_order: bool) {
        let out = self.root.join("out");
        let dirs = || -> Vec<PathBuf> { fs::read_dir(&out).unwrap().flatten().map(|dir| dir.path()).collect() };
        let left = |dirs: &[PathBuf], mark: &str| dirs.iter().filter(|dir| dir.join(mark).exists()).count();
        // Each that began wrote down all it was given.
        process::wait_until(START_LIMIT, || {
            let dirs = dirs();
            left(&dirs, mark) >= marks && dirs.len() >= count && left(&dirs, "done") == dirs.len()
        });
        let mut all: Vec<(u32, Seen)> = dirs().iter().map(|dir| (dir.file_name().unwrap().to_string_lossy().parse().unwrap(), read(dir))).collect();
        all.sort_by_key(|(n, _)| *n);

        let mut lines: Vec<String> = all.iter().map(|(_, seen)| self.line(seen)).collect();
        if in_any_order {
            lines.sort();
        }
        self.record.push_str(&format!("\n## {title}\n{}", lines.concat()));
        if all.len() != count {
            self.record.push_str(&format!("({} were started, not {count})\n", all.len()));
        }
        // One may still write of what it hears later, which is no part of this road.
        for dir in dirs() {
            assert!(process::wait_until(START_LIMIT, || fs::remove_dir_all(&dir).is_ok() || !dir.exists()), "{} stays", dir.display());
        }
    }

    /// Every tab and chat closed and its agent ended, so that its session may be opened again.
    pub fn close(&self) {
        let open = || -> Vec<u64> { self.core.lock().terminal_list.iter().map(|view| view.id).collect() };
        let mut closing: HashSet<u64> = HashSet::new();
        // Looked for anew each time: a lap opens its tab in a thread of its own, whose stand-ins may
        // have written all down before the tab is on the list.
        let ended = || {
            for id in open() {
                self.core.close_terminal(id);
                closing.insert(id);
            }
            let running = self.core.read_running().unwrap_or_default();
            open().is_empty() && closing.iter().all(|id| self.core.chat_alive(*id) != Some(true)) && !running.contains_key(CLAUDE)
        };
        assert!(process::wait_until(START_LIMIT, ended), "a tab stayed open");
    }

    fn line(&mut self, seen: &Seen) -> String {
        let mut differs = String::new();
        for name in self.base.keys().filter(|name| !seen.env.contains_key(*name)) {
            differs.push_str(&format!("  - {name}\n"));
        }
        for (name, value) in seen.env.iter().filter(|(name, value)| self.base.get(*name) != Some(value)) {
            let value = if name == "OSC7577_TOKEN" && value.len() == 32 { "<the tab's own>".to_string() } else { self.named(value) };
            differs.push_str(&format!("  + {name}={value}\n"));
        }
        let environment = match self.environments.iter().position(|known| *known == differs) {
            Some(at) => at + 1,
            None => {
                self.environments.push(differs);
                self.environments.len()
            }
        };
        let args: Vec<String> = seen.args.iter().map(|arg| format!("[{}]", self.named(arg))).collect();
        let mut line = format!("{} {}", seen.name, args.join(" "));
        if seen.cwd != self.project {
            line.push_str(&format!(" in {}", self.named(&seen.cwd)));
        }
        line.push_str(&format!(" (environment {environment})\n"));
        if let Some(stdin) = &seen.stdin {
            for said in self.told(&seen.name, &seen.args, stdin) {
                line.push_str(&format!("  < {said}\n"));
            }
        }
        line
    }

    /// What an agent was told on its stdin: a prompt whole; of a Codex chat's wire and an ACP
    /// chat's (Antigravity's), what opens its thread or session, sets how it runs and starts its
    /// turns.
    fn told(&self, name: &str, args: &[String], stdin: &str) -> Vec<String> {
        const CODEX: [&str; 5] = ["thread/start", "thread/resume", "thread/fork", "thread/settings/update", "turn/start"];
        const ACP: [&str; 5] = ["session/new", "session/load", "session/set_mode", "session/set_model", "session/prompt"];
        let opening: &[&str] = match (name, args.first().map(String::as_str)) {
            ("codex", Some("app-server")) => &CODEX,
            ("agy", Some("acp")) => &ACP,
            _ => return vec![self.named(stdin)],
        };
        let asked = stdin.lines().filter_map(|line| serde_json::from_str::<Value>(line).ok());
        asked
            .filter(|line| line["method"].as_str().is_some_and(|method| opening.contains(&method)) && line["params"]["ephemeral"] != json!(true))
            .map(|mut line| {
                shorten(&mut line["params"]);
                self.named(&format!("{} {}", line["method"].as_str().unwrap(), line["params"]))
            })
            .collect()
    }
}

/// The tabs' and chats' holders, processes of their own, end with it, whatever came of the record.
impl Drop for World {
    fn drop(&mut self) {
        self.core.dispose();
    }
}

/// The long texts of `value` (Delta's instructions) told by their beginning: their words are theirs
/// to change.
fn shorten(value: &mut Value) {
    match value {
        Value::String(text) if text.chars().count() > 300 => *text = format!("{}…", text.chars().take(40).collect::<String>()),
        Value::Array(values) => values.iter_mut().for_each(shorten),
        Value::Object(values) => values.values_mut().for_each(shorten),
        _ => {}
    }
}

/// A core in the folders of `root`, as the app makes its own.
pub fn core_in(root: &Path, sink: Sink) -> Arc<Core> {
    let core = Core::new(
        CoreConfig {
            registry_dir: root.join("home/.pitwall"),
            claude_dir: root.join("home/.claude/projects"),
            codex_home: root.join("home/.codex"),
            antigravity_home: root.join("home/.gemini/antigravity-cli"),
            settings_file: root.join("config/settings.json"),
            claude_settings: root.join("home/.claude/settings.json"),
            legacy_registries: Vec::new(),
            title: "Pitwall".into(),
        },
        sink,
    );
    // As the app runs them: each tab's shell and each chat's process under a holder of its own.
    core.holds.detach_in_tests();
    core
}

/// What the shells and the system set for themselves.
const SHELLS_OWN: [&str; 5] = ["PWD", "OLDPWD", "SHLVL", "_", "__CF_USER_TEXT_ENCODING"];

fn read(dir: &Path) -> Seen {
    let words = |file: &str| -> Vec<String> {
        let mut words: Vec<String> = fs::read_to_string(dir.join(file)).unwrap_or_default().split('\0').map(str::to_string).collect();
        words.pop();
        words
    };
    let mut argv = words("argv").into_iter();
    let (name, cwd) = (argv.next().unwrap_or_default(), argv.next().unwrap_or_default());
    let env = words("env").into_iter().filter_map(|pair| pair.split_once('=').map(|(name, value)| (name.to_string(), value.to_string()))).filter(|(name, _)| !SHELLS_OWN.contains(&name.as_str())).collect();
    Seen { name, cwd, args: argv.collect(), env, stdin: fs::read_to_string(dir.join("stdin")).ok() }
}

/// What Pitwall names on this run: a card by the folder of its images, a chat's worktree.
const NAMED_HERE: [(&str, &str); 2] = [("/board-images/", "<card>"), ("chat-", "<worktree>")];

/// One line of `text`, each session id made on this run, each name Pitwall gave (`NAMED_HERE`)
/// and each time in it named.
fn plain(text: &str) -> String {
    let mut ids: HashMap<String, usize> = HashMap::new();
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut at = 0;
    while at < chars.len() {
        let word: String = chars[at..].iter().take(36).collect();
        if crate::start::is_uuid(&word) {
            let next = ids.len() + 1;
            out.push_str(&format!("<new id {}>", ids.entry(word).or_insert(next)));
            at += 36;
            continue;
        }
        if let Some((before, name)) = NAMED_HERE.iter().find(|(before, _)| out.ends_with(before)) {
            let length = chars[at..].iter().take_while(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || **c == '-').count();
            if length >= if *before == "chat-" { 8 } else { 1 } {
                out.push_str(name);
                at += length;
                continue;
            }
        }
        let digits = chars[at..].iter().take_while(|c| c.is_ascii_digit()).count();
        if digits == 13 {
            out.push_str("<time>");
            at += digits;
            continue;
        }
        let taken = digits.max(1);
        for c in &chars[at..at + taken] {
            match c {
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\x1b' => out.push_str("\\e"),
                c => out.push(*c),
            }
        }
        at += taken;
    }
    out
}
