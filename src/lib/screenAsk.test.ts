import { describe, expect, it } from "vitest";

import { keysFor, readScreenAsk } from "./screenAsk";

// The screens as Claude Code 2.1.332 and Codex 0.171 drew them in a real terminal (110 columns),
// a made-up folder, rules cut short. A wrong reading here writes the wrong key into a waiting
// agent: a "Yes" where the user picked "No".
const RULE = "─".repeat(40);
const DASHES = "╌".repeat(40);

const claudePermission = [
  "❯ Run exactly this shell command with the Bash tool and nothing else: touch /tmp/pw-probe-x",
  "",
  "⏺ Creating empty probe file at /tmp/pw-probe-x",
  "",
  RULE,
  " Bash command",
  ' Tip: auto mode handles these prompts for you — choose "switch to auto mode" below',
  " Create empty probe file at /tmp/pw-probe-x",
  DASHES,
  " touch /tmp/pw-probe-x",
  DASHES,
  " Do you want to proceed?",
  " ❯ 1. Yes",
  "   2. Yes, and always allow access to /tmp from this project",
  "   3. Yes, and switch to auto mode · auto mode handles these prompts for you",
  "   4. No",
  "",
  " Esc to cancel · Tab to amend",
  "",
];

const codexPermission = [
  "• I’ll run that exact command.",
  "",
  "• Running touch /tmp/pw-probe-w",
  "",
  "",
  "  Would you like to run the following command?",
  "",
  "  Environment: local",
  "",
  "  Reason: Allow the exact requested command to create /tmp/pw-probe-w outside the read-only sandbox?",
  "",
  "  $ touch /tmp/pw-probe-w",
  "",
  "",
  "› 1. Yes, proceed (y)",
  "  2. Yes, and don't ask again for commands that start with `touch /tmp/pw-probe-w` (p)",
  "  3. No, and tell Codex what to do differently (esc)",
  "",
  "  Press enter to confirm or esc to cancel",
];

const question = [
  RULE,
  " ☐ Colour",
  "",
  "Which colour do you like?",
  "",
  "❯ 1. Red",
  "     Warm and bright.",
  "  2. Green",
  "     Calm and even.",
  "  3. Type something.",
  RULE,
  "  4. Chat about this",
  "",
  "Enter to select · ↑/↓ to navigate · Esc to cancel",
];

const multi = [
  RULE,
  "←  ☒ Fruits  ✔ Submit  →",
  "",
  "Which fruits do you like?",
  "",
  "❯ 1. [ ] Apple",
  "         Crisp",
  "  2. [✔] Pear",
  "         Soft",
  "  3. [ ] Type something",
  "     Submit",
  RULE,
  "  4. Chat about this",
  "",
  "Enter to select · ↑/↓ to navigate · Esc to cancel",
];

const review = [RULE, "←  ☒ Fruits  ✔ Submit  →", "", "Review your answers", "", " ● Which fruits do you like?", "   → Pear", "", "❯ 1. Submit answers", "  2. Cancel", "", ""];

describe("a terminal's dialog, read off its screen", () => {
  it("reads Claude Code's permission: its choices by their digits, the command and what it does", () => {
    const ask = readScreenAsk(claudePermission, false)!;
    expect(ask.rows.map((row) => [row.n, row.label, row.deny])).toEqual([
      [1, "Yes", false],
      [2, "Yes, and always allow access to /tmp from this project", false],
      [3, "Yes, and switch to auto mode", false],
      [4, "No", true],
    ]);
    expect(ask.rows[2].description).toBe("auto mode handles these prompts for you");
    expect(ask.cursor).toBe(0);
    expect(ask.command).toBe("touch /tmp/pw-probe-x");
    expect(ask.note).toBe("Create empty probe file at /tmp/pw-probe-x");
    expect(keysFor.pick(ask.rows[3])).toBe("4");
  });

  it("reads Codex's permission without its key hints, the command and its reason", () => {
    const ask = readScreenAsk(codexPermission, false)!;
    expect(ask.rows.map((row) => [row.n, row.label, row.deny])).toEqual([
      [1, "Yes, proceed", false],
      [2, "Yes, and don't ask again for commands that start with `touch /tmp/pw-probe-w`", false],
      [3, "No, and tell Codex what to do differently", true],
    ]);
    expect(ask.command).toBe("touch /tmp/pw-probe-w");
    expect(ask.note).toBe("Allow the exact requested command to create /tmp/pw-probe-w outside the read-only sandbox?");
  });

  it("reads a question with its descriptions and its own words, not what is under its rule", () => {
    const ask = readScreenAsk(question, true)!;
    expect(ask.header).toBe("Colour");
    expect(ask.question).toBe("Which colour do you like?");
    expect(ask.rows.map((row) => [row.label, row.description, row.free])).toEqual([
      ["Red", "Warm and bright.", false],
      ["Green", "Calm and even.", false],
      ["Type something.", "", true],
    ]);
    expect(ask.multi).toBe(false);
  });

  it("reads a multiple choice's boxes, and sends it from its Submit line", () => {
    const ask = readScreenAsk(multi, true)!;
    expect(ask.multi).toBe(true);
    expect(ask.rows.map((row) => row.checked)).toEqual([false, true, false]);
    expect(ask.header).toBe("Fruits");
    expect(keysFor.submit(ask)).toBe("\x1b[B\x1b[B\x1b[B\r");
    const atSubmit = readScreenAsk(multi.map((line) => (line === "❯ 1. [ ] Apple" ? "  1. [ ] Apple" : line === "     Submit" ? "❯    Submit" : line)), true)!;
    expect(atSubmit.cursor).toBe(3);
    expect(keysFor.submit(atSubmit)).toBe("\r");
  });

  it("knows the review a multiple choice's Submit opens", () => {
    const ask = readScreenAsk(review, true)!;
    expect(ask.review).toBe(true);
    expect(ask.rows.map((row) => row.label)).toEqual(["Submit answers", "Cancel"]);
  });

  it("reads a form of several questions: its tabs, the one shown, and its review", () => {
    // Size shown (its tab on a ground of its own), Colour answered already.
    const form = question.map((line) => (line === " ☐ Colour" ? "←  ☒ Colour  ☐ Size  ✔ Submit  →" : line));
    const lit = (row: number): string => (row === 1 ? "            ☐ Size " : "");
    const ask = readScreenAsk(form, true, lit)!;
    expect(ask.tabs).toEqual([
      { label: "Colour", done: true },
      { label: "Size", done: false },
    ]);
    expect(ask.tab).toBe(1);
    expect(ask.header).toBe("Size");
    expect(keysFor.tab(ask, 0)).toBe("\x1b[D");
    expect(keysFor.tab(ask, 2)).toBe("\x1b[C");

    const reviewed = readScreenAsk(
      [RULE, "←  ☒ Colour  ☒ Size  ✔ Submit  →", "", "Review your answers", " ● Which colour do you like?", "   → Blue", " ● Which size do you like?", "   → Small", "❯ 1. Submit answers", "  2. Cancel"],
      true,
      (row) => (row === 1 ? "                      ✔ Submit " : ""),
    )!;
    expect(reviewed.review).toBe(true);
    expect(reviewed.tab).toBe(2);
    expect(reviewed.answers).toEqual(["Which colour do you like? → Blue", "Which size do you like? → Small"]);
  });

  it("reads nothing where it can't be sure", () => {
    // A form whose tab shown can't be told (no tab drawn on a ground of its own).
    expect(readScreenAsk(question.map((line) => (line === " ☐ Colour" ? "←  ☐ Colour  ☐ Size  ✔ Submit  →" : line)), true)).toBeNull();
    // A numbered list in what the agent said, no cursor on it and no dialog's foot under it.
    expect(readScreenAsk(["⏺ Two ways:", "  1. Retry the run", "  2. Skip the test", "", RULE, "❯ ", RULE, "  ⏸ manual mode on · ? for shortcuts"], false)).toBeNull();
    // The dialog gone, Claude at work again under it.
    expect(readScreenAsk([...claudePermission.slice(0, 17), "⏺ Done.", "✻ Churned for 5s", RULE, "❯", RULE, "  ? for shortcuts", "", ""], false)).toBeNull();
  });
});
