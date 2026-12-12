//! Codex's own word of the chat its TUI shows in a tab (OSC 7577, Codex 0.176.0 on): each tab's
//! shell is given a token of its own (`OSC7577_TOKEN`), and a Codex under it writes, once its chat
//! is saved and again whenever the chat it shows changes, `ESC ] 7577 ; pid=…:time=…:argv=…
//! [:cwd=…]:mac=… ESC \`, `mac` being the SHA-256 of the rest, a colon and the token. The report is
//! cut from the tab's output before the scrollback or the window take it (`Cutter`). Of it only
//! the pid and the thread id are read, the executable's path and the folder skipped undecoded;
//! checked by its mac, its time and its pid (a `codex` process under the tab's shell,
//! `runs_under`), it ties that thread to that process (`CodexWatch::tie_reported`), as the hook's
//! events would: the tab's session then runs, where it stands read from its rollout alone (no
//! dialog of it is seen, so nothing is sent to it, rested or closed unforced; `send.rs`,
//! `rest.rs`, the radio's `tab_close`). A `clear=1` lets go of what that process was tied to on
//! its word alone. Codex reports nothing for a home other than `~/.codex` (an account's), `-s`,
//! `--add-dir`, `-c` or `-a`, in a multiplexer, over SSH or on Windows; there the hook stays the
//! only teller. Nothing of a report is kept but that tie, in memory (the tab's session id then
//! goes where any tab's does), and nothing of it is logged.

use std::collections::HashMap;

use base64::Engine as _;
use sha2::{Digest, Sha256};

use super::sessions::lineage;
use super::Core;
use crate::agent::Agent;
use crate::process::{self, ProcessInfo};

/// The variable each tab's shell is given its token in, as Codex reads it.
pub(super) const TOKEN_ENV: &str = "OSC7577_TOKEN";

/// The report's opening and its end (ST); Codex ends it with ST alone.
const OPEN: &str = "\x1b]7577;";
const END: &str = "\x1b\\";

/// The longest report Codex writes, opening and end included (`MAX_REPORT_BYTES`): an opening
/// with no end within it is no report.
const MAX_REPORT: usize = 2048;

/// A report this far from now, either way, is one shown again (a log printed), not Codex's word
/// of now; Codex's own test allows as much.
const FRESH_SECS: u64 = 60;

/// A new tab's token: 32 characters of `[A-Za-z0-9_-]` (192 bits), within the 22 to 64 Codex takes.
pub(super) fn token() -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut bytes = [0u8; 32];
    super::radio::random(&mut bytes);
    bytes.iter().map(|byte| char::from(ALPHABET[usize::from(byte & 63)])).collect()
}

/// A token as Codex takes one, for one read back from a holder's meta.
pub(super) fn is_token(token: &str) -> bool {
    (22..=64).contains(&token.len()) && token.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

/// What may stand between a report's opening and its end: its fields, base64 and the mac's hex.
fn in_report(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'=' | b':' | b',' | b'+' | b'/' | b'_' | b'-')
}

/// Cuts Codex's reports out of a tab's output as it comes, in pieces: a report split between two
/// reads is held back until its end comes, and so is an end of a piece that may open one. Anything
/// else passes as it came, in its order.
#[derive(Default)]
pub(super) struct Cutter {
    /// The end of the last piece held back: an opening (or a part of it) and what followed it.
    carry: String,
}

impl Cutter {
    /// `data` after what was held back, without the reports in it, and the reports' bodies
    /// (between the opening and the end), in their order.
    pub(super) fn cut(&mut self, data: String) -> (String, Vec<String>) {
        let text = if self.carry.is_empty() { data } else { std::mem::take(&mut self.carry) + &data };
        if !text.contains(OPEN) && opening_at_end(&text) == 0 {
            return (text, Vec::new());
        }
        let mut out = String::with_capacity(text.len());
        let mut reports = Vec::new();
        let mut rest = text.as_str();
        while let Some(at) = rest.find(OPEN) {
            out.push_str(&rest[..at]);
            let after = &rest[at + OPEN.len()..];
            let body = after.bytes().take_while(|byte| in_report(*byte)).count();
            let whole = OPEN.len() + body + END.len();
            if after[body..].starts_with(END) && whole <= MAX_REPORT {
                reports.push(after[..body].to_string());
                rest = &after[body + END.len()..];
            } else if (body == after.len() || &after[body..] == "\x1b") && whole <= MAX_REPORT {
                // Its end may come with the next piece.
                self.carry = rest[at..].to_string();
                return (out, reports);
            } else {
                // No report: what opened it goes as it came.
                out.push_str(OPEN);
                rest = after;
            }
        }
        let keep = opening_at_end(rest);
        out.push_str(&rest[..rest.len() - keep]);
        self.carry = rest[rest.len() - keep..].to_string();
        (out, reports)
    }

    /// What was held back, as it came: the output ended.
    pub(super) fn rest(&mut self) -> String {
        std::mem::take(&mut self.carry)
    }
}

/// How much of the end of `text` may begin an opening, to be held back for the next piece.
fn opening_at_end(text: &str) -> usize {
    (1..OPEN.len()).rev().find(|n| text.ends_with(&OPEN[..*n])).unwrap_or(0)
}

/// A report checked: the Codex process that wrote it and the thread it shows; none when it
/// cleared its word (`clear=1`: it left the chat, or the chat can't be told now).
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Report {
    pub pid: u32,
    /// When Codex wrote it (seconds).
    pub time: u64,
    pub thread: Option<String>,
}

/// Report `body` (between the opening and the end) when its mac is that of the rest with
/// `token`, its time within `FRESH_SECS` of `now` (seconds) and its fields Codex's: `pid` and
/// `time` first, then `argv` (the executable, `resume`, the thread's id, `--no-daemon` when so)
/// or `clear=1`. Of `argv` only the second and third are decoded; `cwd` is skipped.
pub(super) fn read(body: &str, token: &str, now: u64) -> Option<Report> {
    let (signed, mac) = body.rsplit_once(":mac=")?;
    if mac.len() != 64 || !mac.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')) {
        return None;
    }
    let digest = Sha256::new_with_prefix(signed.as_bytes()).chain_update(b":").chain_update(token.as_bytes()).finalize();
    let expected: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    // Every byte compared, whatever the first that differs.
    if expected.bytes().zip(mac.bytes()).fold(0u8, |differ, (a, b)| differ | (a ^ b)) != 0 {
        return None;
    }

    let mut fields = signed.split(':');
    let pid: u32 = fields.next()?.strip_prefix("pid=")?.parse().ok().filter(|pid| *pid > 1)?;
    let time: u64 = fields.next()?.strip_prefix("time=")?.parse().ok()?;
    if time.abs_diff(now) > FRESH_SECS {
        return None;
    }
    let what = fields.next()?;
    if what == "clear=1" {
        return fields.next().is_none().then_some(Report { pid, time, thread: None });
    }
    let argv = what.strip_prefix("argv=")?;
    if !fields.all(|field| field.starts_with("cwd=")) {
        return None;
    }
    let mut args = argv.split(',').skip(1);
    let decode = |arg: &str| base64::engine::general_purpose::STANDARD.decode(arg).ok().and_then(|bytes| String::from_utf8(bytes).ok());
    if decode(args.next()?)? != "resume" {
        return None;
    }
    let thread = decode(args.next()?)?;
    super::reveal::is_session_id(&thread).then_some(Report { pid, time, thread: Some(thread) })
}

/// Whether `pid` is a `codex` process that runs under the tab's shell `shell` (or is it, the
/// shell having become Codex).
fn runs_under(table: &HashMap<u32, ProcessInfo>, pid: u32, shell: u32) -> bool {
    table.get(&pid).is_some_and(process::is_codex) && lineage(table, pid).contains(&shell)
}

fn now_secs() -> u64 {
    crate::registry::now_ms() / 1000
}

impl Core {
    /// Report `body`, cut from tab `id`'s output: once checked with the tab's token, its thread is
    /// tied to the Codex process that wrote it, when that runs under the tab's shell; a report that
    /// clears lets go of what that process was tied to on its word alone. Nothing while Codex is
    /// off, for a tab with no token, or for a report older than the last the tab gave (`last`, its
    /// time: an old report written out again never takes the place of a newer one).
    pub(super) fn codex_reported(&self, id: u64, body: &str, last: &mut u64) {
        if !self.agent_on(Agent::Codex) {
            return;
        }
        let Some((token, shell)) = self.terminal_sessions().get(&id).and_then(|session| Some((session.report_token()?.to_string(), session.shell()?))) else {
            return;
        };
        let Some(report) = read(body, &token, now_secs()).filter(|report| report.time >= *last) else {
            return;
        };
        *last = report.time;
        let Report { pid, thread, .. } = report;
        let Some(table) = process::process_table() else {
            return;
        };
        if !runs_under(&table, pid, shell) {
            return;
        }
        let tied = self
            .codex
            .lock()
            .map(|mut codex| match &thread {
                Some(thread) => codex.tie_reported(thread, pid),
                None => codex.untie_reported(pid),
            })
            .unwrap_or(false);
        if tied {
            self.sessions_cache().codex_stale = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What Codex 0.176.0 (the release's own binary, in a pty, a mock model behind it) wrote with
    /// this token after its first turn, and at `/quit`.
    const TOKEN: &str = "pitwall-test-token-0123456789abcdef";
    const SHOWN: &str = "pid=35592:time=1797025154:argv=L3ByaXZhdGUvdG1wL3B3LW9zYzc1NzcvYmluL2NvZGV4,cmVzdW1l,MDFhMjY3MGItYTUyMS03MGYwLTkzYmEtMWU5MjFmZjY2NjVi,LS1uby1kYWVtb24=:cwd=L3ByaXZhdGUvdG1wL3B3LW9zYzc1NzcvdnByb2o=:mac=f6649da622b2b71f8ce3ad361067e4f4536a73021554d822ba1d3ae131ff2983";
    const CLEARED: &str = "pid=35592:time=1797025164:clear=1:mac=fc894b6623dc7c01c25d13770cd592e9cd7be2d29546891bcf7b3bbee1a65559";
    const THREAD: &str = "01a2670b-a521-70f0-93ba-1e921ff6665b";

    /// A report ties a thread to a process: one that isn't Codex's word of now, or not this tab's
    /// token's, must never pass.
    #[test]
    fn only_codex_s_own_word_of_now_passes() {
        assert_eq!(read(SHOWN, TOKEN, 1797025154), Some(Report { pid: 35592, time: 1797025154, thread: Some(THREAD.into()) }));
        assert_eq!(read(SHOWN, TOKEN, 1797025154 + FRESH_SECS), Some(Report { pid: 35592, time: 1797025154, thread: Some(THREAD.into()) }));
        assert_eq!(read(CLEARED, TOKEN, 1797025164), Some(Report { pid: 35592, time: 1797025164, thread: None }));

        let other = SHOWN.replace("pid=35592", "pid=35593");
        let upper = SHOWN.replace("mac=f6649da6", "mac=F6649DA6");
        let unsigned = SHOWN.rsplit_once(":mac=").unwrap().0.to_string();
        for (why, body, token, now) in [
            ("another tab's token", SHOWN, "pitwall-test-token-0123456789abcdeg", 1797025154),
            ("shown again later", SHOWN, TOKEN, 1797025154 + FRESH_SECS + 1),
            ("from before the clock", SHOWN, TOKEN, 1797025154 - FRESH_SECS - 1),
            ("a field changed", other.as_str(), TOKEN, 1797025154),
            ("a mac not Codex's hex", upper.as_str(), TOKEN, 1797025154),
            ("no mac", unsigned.as_str(), TOKEN, 1797025154),
            ("empty", "", TOKEN, 1797025154),
        ] {
            assert_eq!(read(body, token, now), None, "{why}");
        }
    }

    /// The window and the scrollback get every byte the tab wrote but the reports, however the
    /// reads cut them: nothing lost, nothing out of order, the reports whole.
    #[test]
    fn reports_leave_the_output_and_nothing_else_does() {
        let frame = format!("{OPEN}{SHOWN}{END}");
        let output = format!("before \x1b[1mbold\x1b[0m{frame}\x1b]0;title\x07after{OPEN}no report here\r\n\x1b]7577;{CLEARED}{END}end\x1b");
        let expected = "before \x1b[1mbold\x1b[0m\x1b]0;title\x07after\x1b]7577;no report here\r\nend\x1b";
        for size in [1, 2, 3, 7, 64, output.len()] {
            let mut cutter = Cutter::default();
            let (mut shown, mut reports) = (String::new(), Vec::new());
            let mut rest = output.as_str();
            while !rest.is_empty() {
                let mut end = size.min(rest.len());
                while !rest.is_char_boundary(end) {
                    end += 1;
                }
                let (piece, after) = rest.split_at(end);
                let (out, found) = cutter.cut(piece.to_string());
                shown.push_str(&out);
                reports.extend(found);
                rest = after;
            }
            shown.push_str(&cutter.rest());
            assert_eq!(shown, expected, "pieces of {size}");
            assert_eq!(reports, [SHOWN, CLEARED], "pieces of {size}");
        }

        // An opening with no end within a report's length is no report: it goes as it came.
        let long = format!("{OPEN}{}{END}x", "a".repeat(MAX_REPORT));
        let mut cutter = Cutter::default();
        let (out, reports) = cutter.cut(long.clone());
        assert_eq!(out + &cutter.rest(), long);
        assert!(reports.is_empty());
    }
}
