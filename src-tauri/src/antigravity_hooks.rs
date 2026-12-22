//! Pitwall's hook in Antigravity's CLI (`agy`), as `codex_hooks.rs` is in Codex: a plugin of its
//! own, `pitwall`, whose `hooks.json` runs the script on macOS and the app's own binary as
//! `--antigravity-hook <Event>` elsewhere. It is put in and taken out through `agy`'s own CLI alone
//! (`agy plugin install <folder>`, `agy plugin uninstall pitwall`, `core/agents/antigravity.rs`),
//! from a folder of Pitwall's (`~/.pitwall/hooks/antigravity-plugin/`): nothing of Antigravity's is
//! written by Pitwall itself, never the user's own `~/.gemini/config/hooks.json`, and of what `agy`
//! keeps only the plugin's own `hooks.json` is read back, to tell whether it is ours.
//!
//! What it writes of an event is `event`, `conversationId`, `rootConversationId`, `cwd`,
//! `terminationReason`, `fullyIdle` and `ppid`, nothing else: never the prompt (`lastUserInput`),
//! the model's words or a tool's input, which come on its stdin and are skipped unread. An event
//! whose `transcriptPath` isn't under the CLI's own folder (the Antigravity App's or the IDE's, which
//! share the plugins' folder) is dropped. It prints nothing and always ends well: `agy` takes a
//! hook that fails or prints nothing for one that decides nothing.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use serde::Deserialize;
use serde_json::{json, Map, Value};

use crate::agent::HookState;
use crate::hooks::{installed_app, make_executable, scalar, shell_quote, sweep_now_and_then, write_event};

/// The plugin's name, in `agy plugin list` and its folder under `~/.gemini/config/plugins/`.
pub const PLUGIN: &str = "pitwall";
const SCRIPT_NAME: &str = "antigravity-hook.sh";
/// The flag that runs the app as the hook: `<app> --antigravity-hook <Event>`.
const HOOK_FLAG: &str = "--antigravity-hook";
/// What `agy` gives each run of the hook (seconds).
const TIMEOUT_S: u64 = 10;
/// How much of the input hook mode reads, and for how long.
const INPUT_LIMIT: u64 = 16 << 20;
const READ_WITHIN: Duration = Duration::from_millis(4_000);
/// The events Pitwall listens to (FACTS §9): a conversation's first prompt, each call of the model
/// (a turn under way, a resumed conversation's first word), a turn's end.
pub const EVENTS: [&str; 3] = ["SessionStart", "PreInvocation", "Stop"];
/// The keys an event's file gets, each when `agy` gives it a one-line value; then `ppid`.
const KEYS: [&str; 5] = ["conversationId", "rootConversationId", "cwd", "terminationReason", "fullyIdle"];

/// Writes the few fields Pitwall needs, one `key=value` per line, and prints nothing; `plutil` reads
/// the JSON on stdin, which stays in memory. `@EVENTS@` is the events folder, `@HOME@` the CLI's own
/// folder: an event of the App or the IDE (their transcripts lie elsewhere) is dropped.
const SCRIPT: &str = r#"#!/bin/sh
# Pitwall: Antigravity CLI hook, run as `antigravity-hook.sh <event>`. Notes for the Pitwall app
# which conversation changed state and where; never the prompt, a message or a tool's input.
# Prints nothing and always exits 0, so it can't affect agy.
dir=@EVENTS@
home=@HOME@
case "$1" in ''|*[!A-Za-z]*) exit 0 ;; esac
input=$(cat)
transcript=$(printf '%s' "$input" | /usr/bin/plutil -extract transcriptPath raw -o - - 2>/dev/null) || exit 0
case "$transcript" in *"/../"* | *"/..") exit 0 ;; "$home"/*) ;; *) exit 0 ;; esac
out="event=$1"
for key in conversationId rootConversationId cwd terminationReason fullyIdle; do
  value=$(printf '%s' "$input" | /usr/bin/plutil -extract "$key" raw -o - - 2>/dev/null) || continue
  case "$value" in ''|*'
'*) continue ;; esac
  out="$out
$key=$value"
done
out="$out
ppid=$PPID"
[ -d "$dir" ] || mkdir -p "$dir" 2>/dev/null || exit 0
file="$dir/$$-${RANDOM:-0}"
{ printf '%s\n' "$out" > "$file.tmp" && mv -f "$file.tmp" "$file.event"; } 2>/dev/null
[ $(( ${RANDOM:-$$} % 100 )) -eq 0 ] && /usr/bin/find "$dir" -maxdepth 1 -type f \( -name '*.event' -o -name '*.tmp' \) -mmin +1440 -delete 2>/dev/null
exit 0
"#;

/// Where Pitwall's hook stands in `agy`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AntigravityHookStatus {
    /// `Missing`, or `Working` once the plugin is there: `agy` asks no trust of a plugin's hooks.
    pub state: HookState,
    /// The plugin is there, but its `hooks.json` isn't this version's (or names an app that moved).
    pub outdated: bool,
}

pub struct AntigravityHook {
    /// The CLI's own folder (`~/.gemini/antigravity-cli`), which a CLI event's transcript lies in.
    home: PathBuf,
    /// Where `agy` keeps the plugin once installed (`~/.gemini/config/plugins/pitwall`), read only.
    installed: PathBuf,
    /// The plugin as Pitwall writes it, for `agy plugin install` (`~/.pitwall/hooks/antigravity-plugin`).
    staged: PathBuf,
    script_file: PathBuf,
    events_dir: PathBuf,
}

impl AntigravityHook {
    /// `home` is the CLI's folder (`CoreConfig::antigravity_home`).
    pub fn new(home: &Path, registry_dir: &Path) -> Self {
        let gemini = home.parent().map_or_else(|| home.to_path_buf(), Path::to_path_buf);
        let hooks = registry_dir.join("hooks");
        Self {
            home: home.to_path_buf(),
            installed: gemini.join("config").join("plugins").join(PLUGIN),
            staged: hooks.join("antigravity-plugin"),
            script_file: hooks.join(SCRIPT_NAME),
            events_dir: registry_dir.join("antigravity-events"),
        }
    }

    /// The folder `agy plugin install` is given.
    pub fn staged(&self) -> &Path {
        &self.staged
    }

    /// The command line that runs `event`; none from a dev build off macOS.
    fn command(&self, event: &str) -> Option<String> {
        if cfg!(target_os = "macos") {
            return Some(format!("{} {event}", shell_quote(&self.script_file.to_string_lossy())));
        }
        installed_app().map(|app| format!("{} {HOOK_FLAG} {event}", shell_quote(&app.to_string_lossy())))
    }

    /// The plugin's `hooks.json` as this version writes it.
    fn hooks(&self) -> Option<Value> {
        let mut events = Map::new();
        for event in EVENTS {
            events.insert(event.to_string(), json!([{ "type": "command", "command": self.command(event)?, "timeout": TIMEOUT_S }]));
        }
        Some(json!({ PLUGIN: events }))
    }

    fn manifest() -> Value {
        json!({
            "$schema": "https://antigravity.google/schemas/v1/plugin.json",
            "name": PLUGIN,
            "displayName": "Pitwall",
            "version": "1.0.0",
            "description": "Tells the Pitwall app when a conversation works, waits or ends. Writes no text of it.",
        })
    }

    /// Writes the script (macOS) and the plugin's two files into Pitwall's own folder, for `agy
    /// plugin install`. Refused in a dev build off macOS: its binary moves with the build folder.
    pub fn stage(&self) -> Result<(), String> {
        let hooks = self.hooks().ok_or_else(|| "A development build can't be Antigravity's hook here.".to_string())?;
        if cfg!(target_os = "macos") {
            let script = SCRIPT.replace("@EVENTS@", &shell_quote(&self.events_dir.to_string_lossy())).replace("@HOME@", &shell_quote(&self.home.to_string_lossy()));
            if let Some(dir) = self.script_file.parent() {
                fs::create_dir_all(dir).map_err(|error| error.to_string())?;
            }
            fs::write(&self.script_file, script).map_err(|error| error.to_string())?;
            make_executable(&self.script_file)?;
        }
        fs::create_dir_all(&self.staged).map_err(|error| error.to_string())?;
        let pretty = |value: &Value| serde_json::to_string_pretty(value).unwrap_or_default();
        fs::write(self.staged.join("plugin.json"), pretty(&Self::manifest())).map_err(|error| error.to_string())?;
        fs::write(self.staged.join("hooks.json"), pretty(&hooks)).map_err(|error| error.to_string())
    }

    /// Whether the plugin is there and this version's, by its `hooks.json` alone.
    pub fn status(&self) -> AntigravityHookStatus {
        let Some(have) = fs::read_to_string(self.installed.join("hooks.json")).ok().and_then(|text| serde_json::from_str::<Value>(&text).ok()) else {
            return AntigravityHookStatus::default();
        };
        AntigravityHookStatus { state: HookState::Working, outdated: Some(have) != self.hooks() }
    }

    /// Pitwall's own files of it gone (after `agy plugin uninstall`): the staged plugin and the script.
    pub fn forget(&self) {
        let _ = fs::remove_dir_all(&self.staged);
        let _ = fs::remove_file(&self.script_file);
    }
}

/// The only keys hook mode keeps of `agy`'s input; every other value is skipped as it is read.
#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct HookInput {
    #[serde(deserialize_with = "scalar")]
    conversation_id: Option<String>,
    #[serde(deserialize_with = "scalar")]
    root_conversation_id: Option<String>,
    #[serde(deserialize_with = "scalar")]
    cwd: Option<String>,
    #[serde(deserialize_with = "scalar")]
    termination_reason: Option<String>,
    #[serde(deserialize_with = "scalar")]
    fully_idle: Option<String>,
    #[serde(deserialize_with = "scalar")]
    transcript_path: Option<String>,
}

/// The file for `event` from `agy`'s JSON `input`, as the script writes it; none for an event of
/// another client than the CLI whose folder is `home`.
fn event_text(event: &str, input: impl Read, ppid: Option<u32>, home: &Path) -> Option<String> {
    if event.is_empty() || !event.chars().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let mut stream = serde_json::Deserializer::from_reader(input.take(INPUT_LIMIT));
    let input = HookInput::deserialize(&mut stream).ok()?;
    let under = |path: &str| Path::new(path).starts_with(home) && !Path::new(path).components().any(|part| part == std::path::Component::ParentDir);
    if !input.transcript_path.as_deref().is_some_and(under) {
        return None;
    }
    let mut text = format!("event={event}\n");
    let values = [&input.conversation_id, &input.root_conversation_id, &input.cwd, &input.termination_reason, &input.fully_idle];
    for (key, value) in KEYS.iter().zip(values) {
        if let Some(value) = value.as_deref().filter(|value| !value.is_empty() && !value.contains(['\n', '\r'])) {
            text.push_str(&format!("{key}={value}\n"));
        }
    }
    if let Some(ppid) = ppid {
        text.push_str(&format!("ppid={ppid}\n"));
    }
    Some(text)
}

/// Hook mode, the hook on Linux: when `args` (after the program) are `--antigravity-hook <Event>`,
/// notes the event as the script does and returns true, before anything of the app starts.
pub fn antigravity_hook_mode(mut args: impl Iterator<Item = OsString>) -> bool {
    if args.next().as_deref() != Some(OsStr::new(HOOK_FLAG)) {
        return false;
    }
    let event = args.next().and_then(|event| event.into_string().ok()).unwrap_or_default();
    if let Some(user) = dirs::home_dir() {
        let home = crate::agent::Agent::Antigravity.home_in(&user);
        let dir = user.join(".pitwall").join("antigravity-events");
        #[cfg(unix)]
        let ppid = Some(std::os::unix::process::parent_id()).filter(|pid| *pid > 1);
        #[cfg(not(unix))]
        let ppid = None;
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = sender.send(event_text(&event, std::io::stdin(), ppid, &home));
        });
        if let Some(text) = receiver.recv_timeout(READ_WITHIN).ok().flatten() {
            let _ = write_event(&dir, &text);
        }
        sweep_now_and_then(&dir);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Of `agy`'s input only the fields named are written: never the prompt, and nothing of an
    /// event the App or the IDE sent.
    #[test]
    fn the_hook_writes_no_text_and_no_other_clients_event() {
        let home = Path::new("/u/.gemini/antigravity-cli");
        let input = json!({
            "conversationId": "c1", "rootConversationId": "c1", "cwd": "/p", "fullyIdle": false,
            "terminationReason": "NO_TOOL_CALL", "lastUserInput": "secret words\nmore",
            "transcriptPath": "/u/.gemini/antigravity-cli/brain/c1/.system_generated/logs/transcript_full.jsonl",
        });
        let text = event_text("Stop", input.to_string().as_bytes(), Some(42), home).unwrap();
        assert_eq!(text, "event=Stop\nconversationId=c1\nrootConversationId=c1\ncwd=/p\nterminationReason=NO_TOOL_CALL\nfullyIdle=false\nppid=42\n");
        let mut app = input.clone();
        app["transcriptPath"] = json!("/u/.gemini/antigravity/brain/c1/transcript.jsonl");
        assert_eq!(event_text("Stop", app.to_string().as_bytes(), None, home), None);
        assert_eq!(event_text("Stop;rm", input.to_string().as_bytes(), None, home), None);
    }
}
