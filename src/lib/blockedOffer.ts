// Auto mode's offer, read off a terminal tab's screen: when Claude Code's auto mode turned a call
// down and the turn then ended, it draws over its input what it blocked and two keys to allow it.
// The turn is over all the same (its `status` is `idle`, no hook tells of the offer:
// docs/PROTOCOL.md), so the screen alone says it stands. Read from the xterm the page already holds
// (lib/terminals: `screenOf`) and held there only: nothing of it is kept or sent.
//
// What Claude Code draws (2.1.347, seen in a terminal):
//
//   ! Blocked by auto mode: Sensitive Information Leakage        (wrapped under itself when narrow)
//     ./share-notes.sh notes.txt                                 (a command of one row)
//     ctrl+x y to always allow and retry · ctrl+x o to allow once
//
//   ! Blocked by auto mode: Sensitive Information Leakage
//     │ for who in anna ben cem; do ./share-notes.sh             (of more: a bar before each, what
//     │  notes.txt --reader="$who"; done                          wrapped keeps the space it broke at)
//     ctrl+x o to allow once and retry                           (no rule can hold it: once alone)
//   ────────────────────────────
//   ❯                                                            (its input, open meanwhile)
//   ────────────────────────────
//     ⏵⏵ auto mode on (shift+tab to cycle)
//
// A command too long to show has no keys (`· /permissions to review`): no offer. Allowed once, auto
// mode checks the call again; always, Claude Code writes a rule for that very command into the
// project's `.claude/settings.local.json`. Either starts a new turn.

import { shallowRef } from "vue";

export type BlockedOffer = {
  /** Why, in Claude Code's own words (English). */
  reason: string;
  command: string;
  /** The keys that allow it, one after the other, as they are typed. */
  once: string[];
  /** Those that allow it always; null where Claude Code offers no rule. */
  always: string[] | null;
};

/** At the row's very start: what an agent writes or a tool prints is set in. */
const HEAD = /^!\s+Blocked by auto mode:\s*(.*)$/;
/** The input's frame: a line of its own, a name at its end or not. */
const FRAME = /^\s*[─━]{8,}/;
const INPUT = /^\s*❯/;
const KEYS = /ctrl\+([a-z])(?: ([a-z]))? to ([^·]+)/g;
const PICK = /^\s*❯\s*\d{1,2}\./;
/** The most rows under the input (its own line of hints, a status line of the user's). */
const FOOT = 8;

/** A key as Claude Code names it (`ctrl+x`, then `o`), as it is typed. */
function typed(ctrl: string, then: string | undefined): string[] {
  const first = String.fromCharCode(ctrl.charCodeAt(0) & 0x1f);
  return then ? [first, then] : [first];
}

/** The command's rows as one text: a row that only wrapped (it keeps the space it broke at, and its
 * first word had no room over it) goes on the row before. */
function unwrap(rows: string[], cols: number): string {
  const lines: string[] = [];
  let room = 0;
  for (const row of rows) {
    const text = row.replace(/^\s*│ ?/, "");
    const word = /^ \S+/.exec(text)?.[0].length ?? 0;
    if (lines.length && word && room + word > cols - 3) lines[lines.length - 1] += text;
    else lines.push(text);
    room = row.length;
  }
  return lines.join("\n");
}

/** The offer at the foot of a terminal's screen (`screen`: its rows, top first), right over Claude
 * Code's input; null when there is none, or anything else is open under it (a dialog of its own). */
export function readBlockedOffer(screen: readonly string[]): BlockedOffer | null {
  const lines = screen.filter((line) => line.trim());
  // The input, from the foot: its two frames, nothing of a dialog's under them.
  let under = lines.length - 1;
  while (under >= 0 && !FRAME.test(lines[under])) under--;
  if (under < 0 || lines.length - 1 - under > FOOT) return null;
  let over = under - 1;
  while (over >= 0 && !FRAME.test(lines[over])) over--;
  if (over < 1 || !INPUT.test(lines[over + 1]) || lines.slice(over + 1).some((line) => PICK.test(line))) return null;

  let top = over - 1;
  while (top >= 0 && !HEAD.test(lines[top]) && !/^\S/.test(lines[top])) top--;
  const head = top >= 0 ? HEAD.exec(lines[top]) : null;
  if (!head) return null;
  const own = lines.slice(top + 1, over);
  const hint = own.findIndex((line) => /^\s*ctrl\+[a-z]/.test(line));
  if (hint < 1) return null;

  const bars = own.findIndex((line) => /^\s*│/.test(line));
  const from = bars >= 0 && bars < hint ? bars : hint - 1;
  const rows = own.slice(from, hint);
  const command = bars >= 0 && bars < hint ? unwrap(rows, lines[over].trim().length) : rows[0].trim();
  const reason = [head[1], ...own.slice(0, from)].map((line) => line.trim()).join(" ").trim();

  let once: string[] | null = null;
  let always: string[] | null = null;
  const hints = own.slice(hint).map((line) => line.trim()).join(" ");
  for (const [, ctrl, then, does] of hints.matchAll(KEYS)) {
    if (/^allow once/.test(does)) once = typed(ctrl, then);
    else if (/^always allow/.test(does)) always = typed(ctrl, then);
  }
  return once && command ? { reason, command, once, always } : null;
}

/** The sessions whose turn finished with an offer on their screen, while the Overview looks
 * (window/overview/blocked): the road's word for them. */
export const blockedSessions = shallowRef<ReadonlySet<string>>(new Set());
