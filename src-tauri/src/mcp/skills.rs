//! The radio's skills: how its tools go together for a piece of work, handed to Claude Code as
//! the MCP skills extension has it (`io.modelcontextprotocol/skills`). Claude Code shows each one
//! as `/pitwall:<name>` and loads its text only when it is used. They are plain Markdown bundled
//! with the app (`skills/<name>/SKILL.md`): Claude Code takes nothing of an MCP skill but its
//! words, so nothing a tool needs may live only here.
//!
//! Claude Code takes skills only over protocol `2026-07-28` (`mcp::MODERN`), which this server
//! speaks to Claude Code alone: Codex never sees them.
//!
//! Claude Code's print mode, which a chat runs in, asks an MCP server for no skill. A chat is
//! given the same files as a plugin of Pitwall's own instead (`write_plugin`), which Claude Code
//! names `pitwall:<name>` as it names the server's.

use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use std::sync::Mutex;

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

/// One skill: its name (its folder's, as the extension wants it), its file, and the tools it
/// works with, all of which are switched on while it is listed.
pub(super) struct Skill {
    pub name: &'static str,
    text: &'static str,
    needs: &'static [&'static str],
}

pub(super) const SKILLS: &[Skill] = &[
    Skill { name: "board", text: include_str!("skills/board/SKILL.md"), needs: &["board_list", "board_note"] },
    Skill { name: "server", text: include_str!("skills/server/SKILL.md"), needs: &["server_status", "server_output", "server_restart"] },
    Skill { name: "lap", text: include_str!("skills/lap/SKILL.md"), needs: &["lap_list", "lap_add"] },
    Skill { name: "team", text: include_str!("skills/team/SKILL.md"), needs: &["tab_open", "tab_wait", "tab_result"] },
    Skill { name: "canvas", text: include_str!("skills/canvas/SKILL.md"), needs: &["canvas_show", "canvas_answers"] },
];

/// A skill's file never changes but with the app.
pub(super) const FILE_TTL_MS: u64 = 3_600_000;
/// The list follows the switches. Claude Code 2.1.337 asks for it once a session whatever this
/// says, and nothing tells it of a change (the extension has no such note).
pub(super) const LIST_TTL_MS: u64 = 60_000;

impl Skill {
    pub(super) fn uri(&self) -> String {
        format!("skill://{}/SKILL.md", self.name)
    }

    /// Its frontmatter's `name` and `description`, as the file has them on a line each.
    fn frontmatter(&self) -> Value {
        let field = |key: &str| {
            self.text
                .lines()
                .skip(1)
                .take_while(|line| *line != "---")
                .find_map(|line| line.strip_prefix(key)?.strip_prefix(':').map(str::trim))
                .unwrap_or_default()
        };
        json!({ "name": field("name"), "description": field("description") })
    }

    /// Its entry in `skills/list` and `skills/get`: one file, named with its digest and size.
    pub(super) fn entry(&self) -> Value {
        let digest = format!("sha256:{:x}", Sha256::digest(self.text.as_bytes()));
        json!({
            "uri": self.uri(),
            "frontmatter": self.frontmatter(),
            "resources": [{ "uri": self.uri(), "digest": digest, "size": self.text.len() }],
        })
    }

    /// Its file, as `resources/read` gives it.
    pub(super) fn contents(&self) -> Value {
        json!([{ "uri": self.uri(), "mimeType": "text/markdown", "text": self.text }])
    }
}

/// The skills whose tools are all switched on (`on`, the endpoint's list).
pub(super) fn listed(on: &[String]) -> impl Iterator<Item = &'static Skill> + '_ {
    SKILLS.iter().filter(move |skill| skill.needs.iter().all(|tool| on.iter().any(|name| name == tool)))
}

/// The skill whose file `uri` is, listed or not: Claude Code keeps the list it was given for the
/// session, so a skill whose tool was switched off since is still read, and its words tell Claude
/// to say which tool is off.
pub(super) fn by_uri(uri: &str) -> Option<&'static Skill> {
    SKILLS.iter().find(|skill| skill.uri() == uri)
}

/// The plugin's manifest: its name is the server's, so a chat's skills are named as a terminal's.
fn manifest() -> String {
    format!("{}\n", json!({ "name": super::SERVER_NAME, "description": "Pitwall's team radio: how its tools go together for a piece of work." }))
}

/// Writes the chats' plugin into `root`, a folder of Pitwall's own: its manifest and the file of
/// each skill whose tools are all switched on (`on`), the folder of each other skill taken out.
/// Nothing else in `root` is touched, and a file already as it should be is not written again.
/// Whether any skill is in it.
pub(super) fn write_plugin(root: &Path, on: &[String]) -> std::io::Result<bool> {
    // Chats start together after a quit: one writes at a time.
    static WRITING: Mutex<()> = Mutex::new(());
    let _writing = WRITING.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    keep(&root.join(".claude-plugin").join("plugin.json"), &manifest())?;
    let mut any = false;
    for skill in SKILLS {
        let folder = root.join("skills").join(skill.name);
        if listed(on).any(|listed| listed.name == skill.name) {
            keep(&folder.join("SKILL.md"), skill.text)?;
            any = true;
        } else {
            match fs::remove_dir_all(&folder) {
                Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
    }
    Ok(any)
}

/// `path` holding `text`: written only when it holds something else, through a file beside it
/// that takes its place, so a Claude that starts meanwhile never reads half of it.
/// Delta's own skills (`core/assistant.rs`): its plugin's, by name, and the words of each.
pub(super) const PILOT_SKILLS: &[(&str, &str)] = &[
    ("sweep", include_str!("pilot_skills/sweep/SKILL.md")),
    ("brief", include_str!("pilot_skills/brief/SKILL.md")),
    ("triage", include_str!("pilot_skills/triage/SKILL.md")),
    ("handoff", include_str!("pilot_skills/handoff/SKILL.md")),
];

/// Writes Delta's plugin into `root`: its four skills, every one, and nothing else of the folder
/// touched but a skill of its own that is no longer there.
pub(super) fn write_pilot_plugin(root: &Path) -> std::io::Result<()> {
    static WRITING: Mutex<()> = Mutex::new(());
    let _writing = WRITING.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let manifest = format!("{}\n", json!({ "name": "delta", "description": "Delta's errands: how Pitwall's tools go together for them." }));
    keep(&root.join(".claude-plugin").join("plugin.json"), &manifest)?;
    for (name, text) in PILOT_SKILLS {
        keep(&root.join("skills").join(name).join("SKILL.md"), text)?;
    }
    Ok(())
}

/// Delta's skills as words of its instructions, for Codex, which takes no plugin: each one's
/// text under its name, its front matter left out.
pub(super) fn pilot_text() -> String {
    PILOT_SKILLS
        .iter()
        .map(|(name, text)| {
            let body = text.strip_prefix("---").and_then(|rest| rest.split_once("\n---\n")).map_or(*text, |(_, body)| body);
            format!("## Errand: {name}\n{}", body.trim())
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn keep(path: &Path, text: &str) -> std::io::Result<()> {
    if fs::read(path).is_ok_and(|held| held == text.as_bytes()) {
        return Ok(());
    }
    let Some(folder) = path.parent() else {
        return Err(ErrorKind::InvalidInput.into());
    };
    fs::create_dir_all(folder)?;
    let part = path.with_extension("part");
    fs::write(&part, text)?;
    fs::rename(&part, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The chats' plugin follows the switches as the server's list does, and takes out only a
    /// skill's own folder: whatever else is in its folder stays.
    #[test]
    fn the_plugin_holds_the_skills_switched_on_and_nothing_else_goes() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("chat-skills");
        let all: Vec<String> = SKILLS.iter().flat_map(|skill| skill.needs.iter().map(|tool| tool.to_string())).collect();
        let present = |name: &str| root.join("skills").join(name).join("SKILL.md").is_file();

        assert!(write_plugin(&root, &all).unwrap());
        assert!(SKILLS.iter().all(|skill| present(skill.name)));
        assert_eq!(fs::read_to_string(root.join("skills/board/SKILL.md")).unwrap(), SKILLS[0].text);
        let manifest: Value = serde_json::from_str(&fs::read_to_string(root.join(".claude-plugin/plugin.json")).unwrap()).unwrap();
        assert_eq!(manifest["name"], "pitwall");

        let stranger = root.join("skills").join("mine");
        fs::create_dir_all(&stranger).unwrap();
        fs::write(stranger.join("SKILL.md"), "kept").unwrap();
        let without_board: Vec<String> = all.iter().filter(|tool| *tool != "board_note").cloned().collect();
        assert!(write_plugin(&root, &without_board).unwrap());
        assert!(!present("board"));
        assert!(present("server") && present("lap") && present("team"));
        assert_eq!(fs::read_to_string(stranger.join("SKILL.md")).unwrap(), "kept");

        assert!(!write_plugin(&root, &[]).unwrap());
        assert!(SKILLS.iter().all(|skill| !present(skill.name)));
        assert!(stranger.join("SKILL.md").is_file());
    }
}
