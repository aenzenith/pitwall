//! An act of Delta's card corrected on the card before it runs: a few text arguments of a few
//! tools (a tab's first prompt, a message, a card's title and note, a tab's name), never the
//! project it acts on, the tool or any id. The core checks every word the window sends (a string,
//! its room, no control character but a line's own) and applies it only to an act the user ticked:
//! an act not ticked runs nothing, corrected or not.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::Proposal;
use crate::i18n::t;

/// A card's title, as the radio's `board_add` takes it, and its note at once (`radio/tools.rs`'s
/// `TITLE_MAX`, `NOTE_MAX`).
const TITLE_MAX: usize = 120;
const NOTE_MAX: usize = 4_000;
/// A prompt or a message given to an agent.
const PROMPT_MAX: usize = 8_000;
/// A tab's name (`terminal::TAB_NAME_MAX`).
const NAME_MAX: usize = crate::core::terminal::TAB_NAME_MAX;
/// A comment on a ClickUp task (`radio/clickup_tools.rs`).
const COMMENT_MAX: usize = 4_000;

/// An argument the user may correct: its name, whether it takes lines, its room.
type Field = (&'static str, bool, usize);

/// What each tool lets the user correct on the card. Any other argument, the project and the tool
/// are Delta's as it put them.
const FIELDS: &[(&str, &[Field])] = &[
    ("tab_open", &[("prompt", true, PROMPT_MAX)]),
    ("tab_send", &[("text", true, PROMPT_MAX)]),
    ("tab_wake", &[("text", true, PROMPT_MAX)]),
    ("tab_rename", &[("name", false, NAME_MAX)]),
    ("board_add", &[("title", false, TITLE_MAX), ("note", true, NOTE_MAX)]),
    ("board_edit", &[("title", false, TITLE_MAX), ("note", true, NOTE_MAX)]),
    ("clickup_comment", &[("text", true, COMMENT_MAX)]),
    ("gchat_send", &[("text", true, COMMENT_MAX)]),
];

/// One argument of an act the user may correct on the card, with its words now.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EditField {
    pub key: &'static str,
    pub value: String,
    /// It takes lines (a prompt, a note), or one line (a title, a name).
    pub long: bool,
    pub max: usize,
}

/// The user's words for one argument of the act at `at` on the card.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CardEdit {
    pub at: usize,
    pub key: String,
    pub value: String,
}

fn fields(tool: &str) -> &'static [Field] {
    FIELDS.iter().find(|(name, _)| *name == tool).map_or(&[], |(_, fields)| fields)
}

/// The arguments of `tool` the card offers to correct, with what `args` holds of them.
pub(in crate::core) fn editable(tool: &str, args: &Value) -> Vec<EditField> {
    fields(tool)
        .iter()
        .map(|&(key, long, max)| EditField { key, value: args.get(key).and_then(Value::as_str).unwrap_or_default().to_string(), long, max })
        .collect()
}

/// `value` as an argument may take it: within its room, and no control character but a line's
/// own and a tab in one that takes lines.
fn clean(value: &str, long: bool, max: usize) -> Option<&str> {
    let allowed = |c: char| !c.is_control() || (long && (c == '\n' || c == '\t'));
    (value.chars().count() <= max && value.chars().all(allowed)).then_some(value)
}

impl Proposal {
    /// The card with the user's corrections: every one checked (an act of the card, an argument
    /// its tool lets the user correct, words it may take), else none at all; each applied only to
    /// an act among `picked`, which is marked as corrected. Words left empty take the argument out.
    pub(in crate::core) fn edited(&self, picked: &[usize], edits: &[CardEdit]) -> Result<Proposal, String> {
        let mut card = self.clone();
        for edit in edits {
            let Some(item) = card.items.get_mut(edit.at) else {
                return Err(t!("assistant.edit.refused"));
            };
            let Some(&(key, long, max)) = fields(&item.tool).iter().find(|(key, ..)| *key == edit.key) else {
                return Err(t!("assistant.edit.refused"));
            };
            let Some(value) = clean(&edit.value, long, max) else {
                return Err(t!("assistant.edit.refused"));
            };
            if !picked.contains(&edit.at) || item.args.get(key).and_then(Value::as_str).unwrap_or_default() == value {
                continue;
            }
            let Some(args) = item.args.as_object_mut() else {
                return Err(t!("assistant.edit.refused"));
            };
            if value.trim().is_empty() {
                args.remove(key);
            } else {
                args.insert(key.to_string(), Value::String(value.to_string()));
            }
            if !item.edited.contains(&key) {
                item.edited.push(key);
            }
        }
        Ok(card)
    }
}
