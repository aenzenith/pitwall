//! The radio's skills: how its tools go together for a piece of work, handed to Claude Code as
//! the MCP skills extension has it (`io.modelcontextprotocol/skills`). Claude Code shows each one
//! as `/pitwall:<name>` and loads its text only when it is used. They are plain Markdown bundled
//! with the app (`skills/<name>/SKILL.md`): Claude Code takes nothing of an MCP skill but its
//! words, so nothing a tool needs may live only here.
//!
//! Claude Code takes skills only over protocol `2026-07-28` (`mcp::MODERN`), which this server
//! speaks to Claude Code alone: Codex never sees them.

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
