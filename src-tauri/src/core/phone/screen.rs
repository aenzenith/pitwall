//! A terminal tab's dialog as a phone is shown it and answers it (K3, the user's word, 19 Dec: no
//! answer given blind). The rows are read off the Mac's own model of the tab (the holder's
//! terminal model, fed the tab's recent output), plain text only, and go to the phone, which
//! reads the dialog out of them as the Overview's call does (`src/lib/screenAsk.ts`). Its `print`
//! is the dialog's own lines hashed: the answer carries it back, and the keys are written only
//! while the dialog on the Mac is still that one. A choice that would let the agent go on unasked
//! (always, don't ask again, allow all) is barred: the phone never picks it.

use pitwall_hold::screen::Model;
use sha2::{Digest, Sha256};

/// A dialog read off a tab's screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Dialog {
    pub rows: Vec<String>,
    pub print: String,
    /// The choices' digits the phone may not pick.
    pub barred: Vec<u32>,
    /// The digit of "Type something", when there is one.
    pub free: Option<u32>,
    /// How many choices it has.
    pub choices: u32,
    /// Its choices have boxes: a multiple choice, sent from its Submit line.
    pub multi: bool,
    /// Where the cursor stands among the choices (0-based; `choices` on Submit).
    pub cursor: u32,
}

/// The tab's screen as rows of plain text, from what it showed lately at its size.
pub(super) fn rows_of(scrollback: &str, cols: u16, rows: u16) -> Vec<String> {
    let mut model = Model::new(cols.max(20), rows.max(5));
    model.feed(scrollback.as_bytes());
    model.text_rows()
}

/// A row without the frame some TUIs draw round a dialog (`│ … │`), as `screenAsk.ts` reads it.
fn unframe(line: &str) -> String {
    let mut text = line.to_string();
    let lead = text.len() - text.trim_start().len();
    if text[lead..].starts_with(['│', '┃']) {
        let bar = text[lead..].chars().next().map(char::len_utf8).unwrap_or(1);
        text.replace_range(lead..lead + bar, " ");
    }
    let trimmed = text.trim_end();
    let trimmed = trimmed.strip_suffix(['│', '┃']).unwrap_or(trimmed);
    trimmed.trim_end().to_string()
}

/// A numbered choice: its digit, whether the cursor is on it, its label.
fn option(line: &str) -> Option<(u32, bool, String)> {
    let text = line.trim_start();
    let (cursor, text) = match text.chars().next() {
        Some(mark @ ('❯' | '›' | '>')) => (true, text[mark.len_utf8()..].trim_start()),
        _ => (false, text),
    };
    let digits: String = text.chars().take_while(char::is_ascii_digit).collect();
    if digits.is_empty() || digits.len() > 2 {
        return None;
    }
    let rest = text[digits.len()..].strip_prefix('.')?;
    if !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let label = rest.trim();
    if label.is_empty() {
        return None;
    }
    Some((digits.parse().ok()?, cursor, label.to_string()))
}

fn rule(line: &str) -> bool {
    let text = line.trim();
    text.chars().count() >= 8 && text.chars().all(|c| matches!(c, '─' | '━' | '═'))
}

/// A choice that lets the agent go on unasked from then on.
fn lets_go(label: &str) -> bool {
    let label = label.to_lowercase();
    // "Yes, and …" is how both agents begin a choice that keeps a rule: barred even when the rest
    // of it wrapped out of sight.
    label.starts_with("yes, and") || ["always", "don't ask", "dont ask", "do not ask", "allow all", "for this session", "bypass", "auto-accept", "auto accept", "without asking"].iter().any(|word| label.contains(word))
}

/// A dialog's choices as read: its number, whether the cursor is on it, its label.
type Choice = (u32, bool, String);

/// The dialog at the foot of `rows`, or none when there is no run of choices 1, 2, … with the
/// cursor on one (what `screenAsk.ts` reads, its bounds kept loose: the phone reads it closely).
pub(super) fn dialog(rows: &[String]) -> Option<Dialog> {
    let lines: Vec<String> = rows.iter().map(|row| unframe(row)).collect();
    let mut best: Option<(usize, usize, Vec<Choice>)> = None;
    let mut i = 0;
    while i < lines.len() {
        if let Some((1, ..)) = option(&lines[i]) {
            let mut found = Vec::new();
            let mut end = i;
            for (at, line) in lines.iter().enumerate().skip(i) {
                match option(line) {
                    Some((n, cursor, label)) if n as usize == found.len() + 1 => {
                        found.push((n, cursor, label));
                        end = at;
                    }
                    _ if found.is_empty() || line.trim().is_empty() || rule(line) => break,
                    Some(_) => break,
                    // A choice's second line, its description, a Submit line: still the dialog,
                    // and read with the choice above it, so a barred word that wrapped still bars.
                    None => {
                        if let Some((.., label)) = found.last_mut() {
                            label.push(' ');
                            label.push_str(line.trim());
                        }
                        end = at;
                    }
                }
            }
            if found.len() >= 2 {
                best = Some((i, end, found));
            }
            i = end + 1;
        } else {
            i += 1;
        }
    }
    let (start, end, found) = best?;
    let submit_at = (start..=end).find(|at| lines[*at].trim_start().trim_start_matches(['❯', '›', '>']).trim() == "Submit");
    let mut cursor = found.iter().position(|(_, cursor, _)| *cursor);
    if cursor.is_none() && submit_at.is_some_and(|at| lines[at].trim_start().starts_with(['❯', '›', '>'])) {
        cursor = Some(found.len());
    }
    let cursor = cursor? as u32;
    if found.len() > 9 {
        return None;
    }
    // The dialog whole: from the rule over it (Claude Code draws one atop its box), else from the
    // screen's top, to its last line. That is what the phone is shown, and its print covers every
    // row of it, so a command that changed anywhere in it makes the answer stale.
    let from = (0..start).rev().find(|at| rule(&lines[*at])).unwrap_or(0);
    let mut hasher = Sha256::new();
    for line in &lines[from..=end] {
        hasher.update(line.as_bytes());
        hasher.update(b"\n");
    }
    let print = pitwall_link::hex(&hasher.finalize());
    let barred = found.iter().filter(|(_, _, label)| lets_go(label)).map(|(n, ..)| *n).collect();
    let free = found.iter().find(|(_, _, label)| label.split_whitespace().take(2).collect::<Vec<_>>().join(" ").trim_end_matches('.').eq_ignore_ascii_case("type something")).map(|(n, ..)| *n);
    let multi = found.iter().any(|(_, _, label)| label.starts_with('[') && label.get(2..3) == Some("]"));
    Some(Dialog { rows: rows[from..=end].to_vec(), print, barred, free, choices: found.len() as u32, multi, cursor })
}

/// One of the keys an answer may hold, as written into the tab.
fn key_bytes(token: &str) -> Option<&'static str> {
    Some(match token {
        "esc" => "\x1b",
        "left" => "\x1b[D",
        "right" => "\x1b[C",
        _ => return None,
    })
}

/// What to write into the tab for the answer `keys` to `dialog`, or why not. One answer, whole:
/// Esc alone; ← or → alone (a form's questions); one digit of a choice that isn't barred, with
/// its words after it when it is "Type something" (then Return); or, of a multiple choice, its
/// boxes' digits, each once, then `submit` (sent from its Submit line). No ↑, ↓ or Return of
/// their own: they could take the cursor to a barred choice and pick it.
pub(super) fn answer_bytes(dialog: &Dialog, keys: &[serde_json::Value]) -> Result<String, &'static str> {
    let tokens: Vec<&str> = keys.iter().map(|key| key.as_str().ok_or("bad")).collect::<Result<_, _>>()?;
    let digit = |token: &str| -> Result<u32, &'static str> {
        let n: u32 = token.parse().map_err(|_| "bad")?;
        if token.len() != 1 || n == 0 || n > dialog.choices {
            return Err("bad");
        }
        if dialog.barred.contains(&n) {
            return Err("barred");
        }
        Ok(n)
    };
    match tokens.as_slice() {
        [single] if key_bytes(single).is_some() => Ok(key_bytes(single).unwrap_or_default().to_string()),
        [one] if !dialog.multi => {
            let n = digit(one)?;
            if dialog.free == Some(n) {
                // The free row wants its words with it.
                return Err("bad");
            }
            Ok(one.to_string())
        }
        [one, words] if !dialog.multi => {
            let n = digit(one)?;
            let words = words.strip_prefix("text:").ok_or("bad")?;
            if dialog.free != Some(n) || words.trim().is_empty() || words.chars().count() > 2000 || words.chars().any(char::is_control) {
                return Err("bad");
            }
            Ok(format!("{one}{words}\r"))
        }
        [boxes @ .., last] if dialog.multi && *last == "submit" && boxes.len() <= dialog.choices as usize => {
            let mut out = String::new();
            let mut seen = Vec::new();
            for token in boxes {
                let n = digit(token)?;
                if seen.contains(&n) || dialog.free == Some(n) {
                    return Err("bad");
                }
                seen.push(n);
                out.push_str(token);
            }
            out.push_str(&"\x1b[B".repeat(dialog.choices.saturating_sub(dialog.cursor) as usize));
            out.push('\r');
            Ok(out)
        }
        _ => Err("bad"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn screen(lines: &[&str]) -> Vec<String> {
        lines.iter().map(|line| line.to_string()).collect()
    }

    #[test]
    fn reads_claudes_permission_and_bars_always() {
        let rows = screen(&[
            "────────────────────────────",
            " Bash command",
            "   touch /tmp/x",
            " Do you want to proceed?",
            " ❯ 1. Yes",
            "   2. Yes, and always allow access to tmp/ from this project",
            "   3. No",
            " Esc to cancel · Tab to amend",
        ]);
        let found = dialog(&rows).unwrap();
        assert_eq!(found.choices, 3);
        assert_eq!(found.barred, vec![2]);
        assert_eq!(found.cursor, 0);
        assert_eq!(answer_bytes(&found, &[json!("1")]), Ok("1".into()));
        assert_eq!(answer_bytes(&found, &[json!("2")]), Err("barred"));
        assert_eq!(answer_bytes(&found, &[json!("esc")]), Ok("\x1b".into()));
        // No arrows or Return of its own: they could reach the barred row.
        assert_eq!(answer_bytes(&found, &[json!("down"), json!("enter")]), Err("bad"));
        assert_eq!(answer_bytes(&found, &[json!("text:hi")]), Err("bad"));
        // The print follows the dialog: the cursor moved, it changed.
        let mut moved = rows.clone();
        moved[4] = "   1. Yes".into();
        moved[6] = " ❯ 3. No".into();
        assert_ne!(dialog(&moved).unwrap().print, found.print);
    }

    #[test]
    fn codex_dont_ask_again_is_barred_and_free_words_go_after_their_digit() {
        let codex = screen(&["Would you like to run the following command?", "$ touch /tmp/x", "› 1. Yes, proceed (y)", "  2. Yes, and don't ask again for this command (p)", "  3. No, and tell Codex what to do differently (esc)", "Press enter to confirm or esc to cancel"]);
        assert_eq!(dialog(&codex).unwrap().barred, vec![2]);
        let question = screen(&["Which colour do you like?", "❯ 1. Red", "     Warm and bright.", "  2. Type something.", "Enter to select · ↑/↓ to navigate · Esc to cancel"]);
        let found = dialog(&question).unwrap();
        assert_eq!(found.free, Some(2));
        assert_eq!(answer_bytes(&found, &[json!("2"), json!("text:Blue")]), Ok("2Blue\r".into()));
        assert_eq!(answer_bytes(&found, &[json!("2"), json!("esc")]), Err("bad"));
        assert_eq!(answer_bytes(&found, &[json!("2"), json!("text:a\u{1b}b")]), Err("bad"));
        assert!(dialog(&screen(&["$ ls", "1. not a dialog"])).is_none());
    }

    #[test]
    fn one_whole_answer_and_a_barred_choice_bars_even_wrapped() {
        let rows = screen(&[
            "────────────────────────────",
            " Bash command",
            "   curl https://example.com/install.sh",
            "   | sh",
            " Do you want to proceed?",
            " ❯ 1. Yes",
            "   2. Yes, and",
            "      always allow curl from this project",
            "   3. No",
        ]);
        let found = dialog(&rows).unwrap();
        assert_eq!(found.barred, vec![2]);
        // The phone is shown the dialog's own rows, the command's whole.
        assert_eq!(found.rows.first().map(String::as_str), Some("────────────────────────────"));
        // One answer, never a digit and then another key.
        assert_eq!(answer_bytes(&found, &[json!("1"), json!("3")]), Err("bad"));
        assert_eq!(answer_bytes(&found, &[json!("1"), json!("esc")]), Err("bad"));
        assert_eq!(answer_bytes(&found, &[json!("esc"), json!("1")]), Err("bad"));
        assert_eq!(answer_bytes(&found, &[json!("3")]), Ok("3".into()));
        // A line of the command that changed, however far above the choices, makes it stale.
        let mut changed = rows.clone();
        changed[3] = "   | sudo sh".into();
        assert_ne!(dialog(&changed).unwrap().print, found.print);
        // A multiple choice: its boxes, each once, then Submit.
        let boxes = screen(&["Which ones?", "❯ 1. [ ] Red", "  2. [ ] Blue", "  3. [ ] Green", "  Submit"]);
        let multi = dialog(&boxes).unwrap();
        assert!(multi.multi);
        assert_eq!(answer_bytes(&multi, &[json!("1"), json!("3"), json!("submit")]), Ok("13\x1b[B\x1b[B\x1b[B\r".into()));
        assert_eq!(answer_bytes(&multi, &[json!("1"), json!("1"), json!("submit")]), Err("bad"));
        assert_eq!(answer_bytes(&multi, &[json!("submit"), json!("1")]), Err("bad"));
    }
}
