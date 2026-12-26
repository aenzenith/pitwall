// The two offers Claude Code leaves on a terminal tab's screen once a turn ended, read off it.
//
// Auto mode's: when Claude Code's auto mode turned a call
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
//
// The sandbox's (2.1.358, seen in a terminal): a command was refused a path the user's settings have
// it ask about. It stands under the tool's row, over what the agent said last; once that row is off
// the screen, right over the input, at the edge:
//
//     ╭ Allow /Users/anna/vault in the sandbox? Sandboxed commands could then read it and change it. Private
//     │ notes                                                    (the user's own reason, when they gave one)
//     ╰ ctrl+x y always · ctrl+x o this session · ctrl+x d deny · https://…
//
//     ╭ Allow this path in the sandbox? Sandboxed commands could
//     │ then read it and change it. Private notes
//     │ │ /Users/anna/Documents/season-t                         (a path too long for a row: cut at its end)
//     │ │ elemetry-archive
//     ╰ ctrl+x y always · ctrl+x o this session                  (deny left out where it has no room)
//
// Allowed, a new turn starts by itself and tries the command again: for the session, or always, a rule
// in the user's own settings that holds in every project. Denied, it only goes. A new message takes it
// away too.

import { shallowRef } from "vue";

export type BlockedOffer = {
  kind: "command";
  /** Why, in Claude Code's own words (English). */
  reason: string;
  command: string;
  /** The keys that allow it, one after the other, as they are typed. */
  once: string[];
  /** Those that allow it always; null where Claude Code offers no rule. */
  always: string[] | null;
};

export type PathOffer = {
  kind: "path";
  path: string;
  /** The user's own reason for asking about it, from their settings; empty when they gave none. */
  reason: string;
  /** Claude Code says that commands could then read the path and change it. */
  writes: boolean;
  /** The keys that allow it for this session. */
  once: string[];
  always: string[] | null;
  deny: string[] | null;
};

export type Offer = BlockedOffer | PathOffer;
export type Answer = "once" | "always" | "deny";

/** The keys of an offer's answer; null where it has none. */
export const keysOf = (offer: Offer, which: Answer): string[] | null => (which === "deny" ? (offer.kind === "path" ? offer.deny : null) : offer[which]);

/** At the row's very start: what an agent writes or a tool prints is set in. */
const HEAD = /^!\s+Blocked by auto mode:\s*(.*)$/;
/** The input's frame: a line of its own, a name at its end or not. */
const FRAME = /^\s*[─━]{8,}/;
const INPUT = /^\s*❯/;
const KEYS = /ctrl\+([a-z])(?: ([a-z]))? to ([^·]+)/g;
/** The sandbox's question: its box's first row. */
const ASK = /^\s*╭ (Allow .+)$/;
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

/** Where Claude Code's input begins on the screen (its upper frame's row), -1 when it isn't open: its two
 * frames from the foot, nothing of a dialog's under them. */
function inputAt(lines: readonly string[]): number {
  let under = lines.length - 1;
  while (under >= 0 && !FRAME.test(lines[under])) under--;
  if (under < 0 || lines.length - 1 - under > FOOT) return -1;
  let over = under - 1;
  while (over >= 0 && !FRAME.test(lines[over])) over--;
  return over < 1 || !INPUT.test(lines[over + 1]) || lines.slice(over + 1).some((line) => PICK.test(line)) ? -1 : over;
}

/** Auto mode's offer at the foot of a terminal's screen (`screen`: its rows, top first), right over
 * Claude Code's input; null when there is none, or anything else is open under it (a dialog of its own). */
export function readBlockedOffer(screen: readonly string[]): BlockedOffer | null {
  const lines = screen.filter((line) => line.trim());
  const over = inputAt(lines);
  if (over < 0) return null;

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
  return once && command ? { kind: "command", reason, command, once, always } : null;
}

/** The sandbox's offer in the rows from `top` (its first) to its last, null when they are none. */
function pathOffer(lines: readonly string[], top: number, over: number): PathOffer | null {
  const said: string[] = [ASK.exec(lines[top])![1]];
  const cut: string[] = [];
  let at = top + 1;
  for (; at < over && /^\s*│/.test(lines[at]); at++) {
    const row = lines[at].replace(/^\s*│ ?/, "");
    if (/^│/.test(row)) cut.push(row.replace(/^│ ?/, ""));
    else said.push(row.trim());
  }
  if (at >= over || !/^\s*╰/.test(lines[at])) return null;
  const words = /^Allow (.+?) in the sandbox\?\s*(.*)$/.exec(said.join(" "));
  if (!words) return null;
  // A path cut into rows: each but the last fills its row to the screen's edge (the input's frame is as
  // wide), a space at its end trimmed off the screen.
  const wide = lines[over].trimEnd().length - lines[top].indexOf("╭") - 4;
  const path = cut.length ? cut.map((row, i) => (i + 1 < cut.length ? row.padEnd(wide) : row)).join("") : words[1];
  // One not shown whole is never allowed from here.
  if (path.includes("…") || (!cut.length && !/^[/~]/.test(path))) return null;
  const then = /^Sandboxed commands could then (.+?)(?:\. (.*)|\.?$)/.exec(words[2]);
  const keys = new Map([...lines[at].matchAll(/ctrl\+([a-z])(?: ([a-z]))? (always|this session|deny)/g)].map(([, ctrl, next, does]) => [does, typed(ctrl, next)]));
  const once = keys.get("this session");
  if (!once) return null;
  return { kind: "path", path, reason: (then ? (then[2] ?? "") : words[2]).trim(), writes: /\bchange it$/.test(then?.[1] ?? ""), once, always: keys.get("always") ?? null, deny: keys.get("deny") ?? null };
}

/** The sandbox's offer anywhere over Claude Code's open input, since its last message; null when there is
 * none, or two that differ: an agent's own words may draw one, and the keys answer the real one alone. */
export function readPathOffer(screen: readonly string[]): PathOffer | null {
  const lines = screen.filter((line) => line.trim());
  const over = inputAt(lines);
  if (over < 0) return null;
  let found: PathOffer | null = null;
  for (let at = over - 1; at >= 0 && !INPUT.test(lines[at]); at--) {
    if (!ASK.test(lines[at])) continue;
    const read = pathOffer(lines, at, over);
    if (!read || (found && found.path !== read.path)) return null;
    found ??= read;
  }
  return found;
}

/** The offer that stands on a terminal's screen, auto mode's first. */
export const readOffer = (screen: readonly string[]): Offer | null => readBlockedOffer(screen) ?? readPathOffer(screen);

/** The sessions whose turn finished with an offer on their screen, while the Overview looks
 * (window/overview/blocked): the road's word for them. */
export const blockedSessions = shallowRef<ReadonlySet<string>>(new Set());
