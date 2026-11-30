// A terminal tab's dialog, read off its screen (OverviewCall): what Claude Code or Codex asks there
// (a permission, a question), as the user would read it in the tab: its numbered choices, the
// command or the reason it shows, and where its cursor stands. Read from the xterm the page already
// holds (lib/terminals: `screenOf`), when the Overview's call shows it, and held there only: nothing
// of it is kept or sent. Its keys are the TUI's own (`keysFor`), written into the tab as typed.
//
// What the two TUIs draw (Claude Code 2.1.332, Codex 0.171), seen in a terminal:
//
//   Claude Code, a permission            Codex, a permission
//   ─────────────────────────            Would you like to run the following command?
//    Bash command                        Reason: Allow the exact requested command …?
//    Create empty file at /tmp/x         $ touch /tmp/x
//   ╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌            › 1. Yes, proceed (y)
//    touch /tmp/x                          2. Yes, and don't ask again for … (p)
//   ╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌              3. No, and tell Codex what to do differently (esc)
//    Do you want to proceed?               Press enter to confirm or esc to cancel
//    ❯ 1. Yes
//      2. Yes, and always allow …        Claude Code, a question (one; several are tabs: not read)
//      3. No                             ─────────────────────────
//    Esc to cancel · Tab to amend        ←  ☐ Colour  ✔ Submit  →   (the Submit tab: a multiple choice)
//                                        Which colour do you like?
//                                        ❯ 1. Red                   (a multiple choice: 1. [ ] Red)
//                                             Warm and bright.
//                                          2. Type something.
//                                             Submit                (a multiple choice's)
//                                        ─────────────────────────
//                                          3. Chat about this       (under the rule: not offered)
//                                        Enter to select · ↑/↓ to navigate · Esc to cancel
//
// A digit picks a choice at once in both (a multiple choice's box is ticked by it); "Type
// something" takes the words typed after its digit, and Return sends them; Esc is Claude Code's
// stop (the call denied, the turn interrupted) and its question's cancel, and Codex's "No".

export type ScreenRow = {
  /** Its number: the key that picks it. */
  n: number;
  label: string;
  /** What the TUI says under it, or after its ` · `. */
  description: string;
  /** Claude Code's "Type something": the user's own words. */
  free: boolean;
  /** A no. */
  deny: boolean;
  /** A multiple choice's box, ticked or not; null for a single choice. */
  checked: boolean | null;
  /** The answer picked already (a form's question gone back to: `2. Blue ✔`). */
  chosen: boolean;
};

/** A form's question, as its tab names it. */
export type ScreenTab = { label: string; done: boolean };

export type ScreenAsk = {
  rows: ScreenRow[];
  /** The row the cursor stands on; `rows.length` on a multiple choice's Submit line. */
  cursor: number;
  multi: boolean;
  /** The question's tab ("Colour"), or "". */
  header: string;
  /** A form's questions, by their tabs (none for a single question), and the one shown:
   * `tabs.length` is its Submit tab, the review of the answers. */
  tabs: ScreenTab[];
  tab: number;
  /** The review's answers, a line each ("Which colour? → Blue"). */
  answers: string[];
  /** The question, or "" for a permission. */
  question: string;
  /** The command the permission is for, as the dialog shows it, or "". */
  command: string;
  /** What the dialog says of it: Claude's description of the command, Codex's reason. */
  note: string;
  /** Claude Code's "Review your answers": a form's Submit tab, a multiple choice's Submit. */
  review: boolean;
};

const OPTION = /^(\s*)([❯›>]\s*)?(\d{1,2})\.\s+(\S.*)$/;
const RULE = /^\s*[─━═]{8,}\s*$/;
const DASH = /^\s*[╌┄┈]{8,}\s*$/;
const FOOTER = /esc to cancel|enter to (select|confirm)|press enter/i;
const CURSOR = /^\s*[❯›>]/;
const BOX = /^\[([ xX✔✓])\]\s*/;
/** A key Codex names after a choice: `(y)`, `(esc)`. */
const KEY_HINT = /\s+\((?:[a-z]|esc|enter|tab|shift\+tab|ctrl\+[a-z])\)$/i;
const FREE = /^type something\.?$/i;

/** A screen row without the frame some TUIs draw round a dialog (`│ … │`). */
function unframe(line: string): string {
  return line.replace(/^(\s*)[│┃](\s?)/, "$1 $2").replace(/\s*[│┃]\s*$/, "").replace(/\s+$/, "");
}

const indent = (line: string): number => line.length - line.trimStart().length;

/** The lines' common indent taken off, the blank ones at either end dropped. */
function dedent(lines: string[]): string {
  const kept = [...lines];
  while (kept.length && !kept[0].trim()) kept.shift();
  while (kept.length && !kept[kept.length - 1].trim()) kept.pop();
  const least = Math.min(...kept.filter((line) => line.trim()).map(indent));
  return kept.map((line) => line.slice(Number.isFinite(least) ? least : 0)).join("\n");
}

type Run = { start: number; end: number; rows: ScreenRow[]; cursor: number; submitAt: number | null; marked: boolean };

/** The numbered choices that start at `start` (its `1.`), with the lines under each. */
function runAt(lines: string[], start: number, question: boolean): Run {
  const rows: ScreenRow[] = [];
  let cursor = -1;
  let submitAt: number | null = null;
  let column = 0;
  let end = start;
  for (let i = start; i < lines.length; i++) {
    const line = lines[i];
    const option = OPTION.exec(line);
    if (option && Number(option[3]) === rows.length + 1 && submitAt === null) {
      let label = option[4].trim();
      let checked: boolean | null = null;
      const box = BOX.exec(label);
      if (box) {
        checked = box[1] !== " ";
        label = label.slice(box[0].length);
      }
      let description = "";
      const chosen = /\s✔$/.test(label);
      if (chosen) label = label.replace(/\s*✔$/, "");
      const hint = KEY_HINT.exec(label);
      if (hint) label = label.slice(0, hint.index);
      const dot = label.indexOf(" · ");
      if (dot > 0) {
        description = label.slice(dot + 3).trim();
        label = label.slice(0, dot).trim();
      }
      if (option[2]) cursor = rows.length;
      column = line.length - option[4].length;
      rows.push({ n: rows.length + 1, label, description, free: FREE.test(label), deny: /^no\b/i.test(label), checked, chosen });
      end = i;
      continue;
    }
    if (!rows.length || !line.trim() || RULE.test(line) || OPTION.test(line)) break;
    const text = line.replace(CURSOR, "").trim();
    // A multiple choice's Submit line, under its last choice.
    if (text === "Submit" && rows.some((row) => row.checked !== null)) {
      submitAt = i;
      if (CURSOR.test(line)) cursor = rows.length;
      end = i;
      continue;
    }
    if (submitAt !== null || indent(line) < column) break;
    // Under a choice: a question's description, else the rest of a long choice.
    const last = rows[rows.length - 1];
    if (question) last.description = last.description ? `${last.description} ${text}` : text;
    else last.label = `${last.label} ${text}`;
    end = i;
  }
  return { start, end, rows, cursor, submitAt, marked: cursor >= 0 };
}

/**
 * The dialog at the foot of a terminal's screen (`lines`: its rows, top first), or null when the
 * screen shows none this reads: no numbered choices with the cursor on one, nothing under them but
 * the dialog's own foot, a form whose tab shown can't be told, more choices than digits. `lit`
 * gives of a row what is drawn on a ground of its own (the tab shown).
 */
export function readScreenAsk(screen: readonly string[], question: boolean, lit: (row: number) => string = () => ""): ScreenAsk | null {
  const lines = screen.map(unframe);
  let last = lines.length - 1;
  while (last >= 0 && !lines[last].trim()) last--;
  if (last < 0) return null;

  // The last run of choices 1, 2, … on the screen.
  let run: Run | null = null;
  for (let i = 0; i <= last; i++) {
    const option = OPTION.exec(lines[i]);
    if (option && option[3] === "1") {
      const found = runAt(lines, i, question);
      if (found.rows.length >= 2) run = found;
    }
  }
  if (!run || !run.marked || run.rows.length > 9) return null;
  const review = run.rows[0].label === "Submit answers";

  // Under it, the dialog's foot alone: a rule, Claude's "Chat about this", its keys.
  const under = lines.slice(run.end + 1, last + 1).filter((line) => line.trim());
  const footed = under.some((line) => FOOTER.test(line));
  if ((!footed && !review) || under.length > 4) return null;

  // Over it: from the dialog's top rule (Claude Code), else its question line (Codex). A permission's
  // command of many lines makes Claude Code's dialog as tall as it needs, past the tab's foot: its top
  // is looked for as far up as the screen reaches (`screenOf` gives the scrollback over it too).
  let top = run.start - 1;
  const reach = question || review ? 24 : lines.length;
  while (top >= 0 && !RULE.test(lines[top]) && run.start - top < reach) top--;
  const above = lines.slice(Math.max(0, top + 1), run.start);

  let header = "";
  let questionText = "";
  let command = "";
  let note = "";
  let tabs: ScreenTab[] = [];
  let tab = 0;
  const answers: string[] = [];
  if (question || review) {
    const from = Math.max(0, top + 1);
    const body = above.flatMap((line, at) => (line.trim() ? [{ line, row: from + at }] : []));
    const tabRow = body[0] && /[☐☒☑✔←→]/.test(body[0].line) ? body.shift()! : null;
    const split = (text: string): string[] =>
      text
        .replace(/[←→]/g, "")
        .split(/\s{2,}/)
        .map((each) => each.trim())
        .filter(Boolean);
    const named = split(tabRow?.line ?? "").filter((each) => !/^✔\s*Submit$/.test(each));
    if (named.length > 1) {
      // A form: its tabs, the one shown drawn on a ground of its own.
      const shown = split(lit(tabRow!.row)).join(" ");
      tabs = named.map((each) => ({ label: each.replace(/^[☐☒☑✔]\s*/, ""), done: /^[☒☑]/.test(each) }));
      tab = /^✔\s*Submit$/.test(shown) ? named.length : named.indexOf(shown);
      if (tab < 0 || (tab === named.length) !== review) return null;
    }
    header = tabs.length ? (tabs[tab]?.label ?? "") : (named[0] ?? "").replace(/^[☐☒☑✔]\s*/, "");
    if (review) {
      // "● the question" and "→ its answer" under "Review your answers".
      for (const { line } of body) {
        const text = line.trim();
        if (text.startsWith("●")) answers.push(text.slice(1).trim());
        else if (text.startsWith("→") && answers.length) answers[answers.length - 1] += ` ${text}`;
      }
    } else questionText = body.map(({ line }) => line.trim()).join(" ");
  } else {
    const dashes = above.flatMap((line, at) => (DASH.test(line) ? [at] : []));
    if (dashes.length >= 2) {
      // Claude Code: its title, a tip, what the command does; the command between the dashes.
      command = dedent(above.slice(dashes[0] + 1, dashes[1]));
      const head = above.slice(0, dashes[0]).filter((line) => line.trim());
      note = head
        .slice(1)
        .map((line) => line.trim())
        .filter((line) => !/^tip:/i.test(line))
        .join(" ");
    } else if (dashes.length === 1 && top < 0) {
      // Claude Code's dialog whose top went off the screen: over its last dashes, what is left of the
      // command, its first lines (and the title and what it does) gone.
      const left = dedent(above.slice(0, dashes[0]));
      if (left) command = `…\n${left}`;
    } else {
      // Codex: from its question line, its reason and the command after `$ `.
      let asked = above.length - 1;
      while (asked >= 0 && !/^\s*(would you like|do you want|allow\b)/i.test(above[asked])) asked--;
      const own = above.slice(Math.max(0, asked));
      const block = (from: number, first: (line: string) => string): string => {
        const taken: string[] = [];
        for (let i = from; i < own.length && own[i].trim(); i++) taken.push(i === from ? first(own[i]) : own[i]);
        return dedent(taken);
      };
      const dollar = own.findIndex((line) => /^\s*\$ /.test(line));
      if (dollar >= 0) command = block(dollar, (line) => line.replace(/^(\s*)\$ /, "$1"));
      const reason = own.findIndex((line) => /^\s*Reason:\s*\S/.test(line));
      if (reason >= 0) note = block(reason, (line) => line.replace(/^(\s*)Reason:\s*/, "$1")).replace(/\s*\n\s*/g, " ");
    }
  }

  const multi = run.rows.some((row) => row.checked !== null);
  return { rows: run.rows, cursor: run.cursor, multi, header, tabs, tab, answers, question: questionText, command, note, review };
}

/** What to write into the tab, typed: a choice by its digit (Return after a choice's own words);
 * a multiple choice sent from its Submit line, the cursor taken down to it first. */
export const keysFor = {
  pick: (row: ScreenRow): string => String(row.n),
  /** The cursor from where it stands down to the Submit line, then Return. */
  submit: (ask: ScreenAsk): string => "\x1b[B".repeat(Math.max(0, ask.rows.length - ask.cursor)) + "\r",
  /** A form's tab to another (its Submit tab: `tabs.length`), by ← and →. */
  tab: (ask: ScreenAsk, to: number): string => (to > ask.tab ? "\x1b[C" : "\x1b[D").repeat(Math.abs(to - ask.tab)),
  esc: "\x1b",
} as const;
