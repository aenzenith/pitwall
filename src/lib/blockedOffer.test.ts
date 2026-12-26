// What a click sends into the terminal goes by this reading alone: an offer read where none stands
// would type its keys into Claude Code's input, or write a permission rule for another command. The
// screens are Claude Code 2.1.347's own, as a terminal showed them.

import { describe, expect, it } from "vitest";

import { readBlockedOffer, readOffer, readPathOffer } from "./blockedOffer";

const RULE = "─".repeat(120);
const input = (rule = RULE, typed = ""): string[] => [rule, `❯ ${typed}`, rule, "  ⏵⏵ auto mode on (shift+tab to cycle) · ← 1 agent"];
const said = ["⏺ Bash(./share-notes.sh notes.txt)", "  ⎿  Blocked by auto mode · /permissions to review · see https://code.claude.com/docs/s/claude-code-auto-mode", "     │ Auto mode: [Sensitive Information Leakage]", "", "⏺ Auto mode blocked ./share-notes.sh notes.txt, so the script did not run.", "", "✻ Crunched for 5s · done 9:08 PM", ""];
const HEAD = "! Blocked by auto mode: Sensitive Information Leakage";
const BOTH = "  ctrl+x y to always allow and retry · ctrl+x o to allow once";
const offer = [HEAD, "  ./share-notes.sh notes.txt", BOTH, ""];

describe("readBlockedOffer", () => {
  it("reads the command, the reason and the keys of both answers", () => {
    const read = { kind: "command", reason: "Sensitive Information Leakage", command: "./share-notes.sh notes.txt", once: ["\x18", "o"], always: ["\x18", "y"] };
    expect(readBlockedOffer([...said, ...offer, ...input(), "", ""])).toEqual(read);
    // Something typed in the input already: the offer stands.
    expect(readBlockedOffer([...said, ...offer, ...input(RULE, "hello draft")])).toEqual(read);
  });

  it("reads a command of several rows: its own lines kept, what only wrapped put back", () => {
    const lines = readBlockedOffer([...said, HEAD, '  │ printf "start"', "  │ ./share-notes.sh notes.txt", "  │ echo two", "  ctrl+x o to allow once and retry", "", ...input()])!;
    expect(lines.command).toBe('printf "start"\n./share-notes.sh notes.txt\necho two');
    expect(lines.always).toBeNull();

    const narrow = "─".repeat(44);
    const wrapped = readBlockedOffer([
      "✻ Brewed for 5s · done 9:14 PM",
      "",
      "! Blocked by auto mode: Sensitive",
      "  Information Leakage",
      "  │ ./share-notes.sh notes.txt",
      "  │  --reader=anna@gridwall.test",
      "  │  --reader=ben@gridwall.test --note='a b",
      "  │  c d e f g h i j k l m n o p'",
      "  ctrl+x y to always allow and retry ·",
      "  ctrl+x o to allow once",
      "",
      ...input(narrow),
    ])!;
    expect(wrapped.reason).toBe("Sensitive Information Leakage");
    expect(wrapped.command).toBe("./share-notes.sh notes.txt --reader=anna@gridwall.test --reader=ben@gridwall.test --note='a b c d e f g h i j k l m n o p'");
    expect(wrapped.always).toEqual(["\x18", "y"]);
  });

  it("reads nothing where no offer stands right over the input", () => {
    // A command too long to show: no keys.
    expect(readBlockedOffer([...said, `${HEAD} · /permissions to review`, "", ...input()])).toBeNull();
    // Answered: a new turn under way under what it became.
    expect(readBlockedOffer([...said, "∷ Told Claude it may retry ./share-notes.sh notes.txt. Auto mode checks it again; this adds no rule.", "", "✻ Thinking…", "", ...input()])).toBeNull();
    expect(readBlockedOffer([...said, ...offer, "⏺ Done.", "", ...input()])).toBeNull();
    // A dialog open under the input takes the keys.
    const survey = [RULE, "  Teach auto mode about your environment?", "", "  ❯ 1. Yes", "    2. Not now", "", "  enter to confirm · esc to cancel"];
    expect(readBlockedOffer([...said, ...offer, ...input(), "", ...survey])).toBeNull();
    expect(readBlockedOffer([...said, ...offer, ...survey])).toBeNull();
    // The same words in what an agent says or a tool prints: set in from the edge.
    expect(readBlockedOffer([...said, ...offer.map((line) => `  ${line}`), ...input()])).toBeNull();
    // Nothing but a shell.
    expect(readBlockedOffer(["$ ls", "notes.txt", "$ "])).toBeNull();
  });
});

// Claude Code 2.1.358's own, at 130, 60 and 44 columns.
describe("readPathOffer", () => {
  const SESSION = ["\x18", "o"];
  const ran = ["❯ read my note", "  Read 1 file · 1 failed"];
  const end = ["⏺ Done with that.", "", "✻ Crunched for 1s · done 12:11 AM", ""];
  const box = [
    "  ╭ Allow /Users/anna/vault in the sandbox? Sandboxed commands could then read it and change it. Private",
    "  │ notes",
    "  ╰ ctrl+x y always · ctrl+x o this session · ctrl+x d deny · https://code.claude.com/docs/en/sandboxing",
  ];
  const read = { kind: "path", path: "/Users/anna/vault", reason: "Private notes", writes: true, once: SESSION, always: ["\x18", "y"], deny: ["\x18", "d"] };

  it("reads the path, the reason and the keys, under the tool's row and over the input", () => {
    expect(readOffer([...ran, ...box, ...end, ...input()])).toEqual(read);
    expect(readOffer([...ran, ...end, ...box.map((line) => line.slice(2)), ...input()])).toEqual(read);
    const bare = ["  ╭ Allow /Users/anna/one in the sandbox? Sandboxed commands could then read it and change it", box[2]];
    expect(readPathOffer([...ran, ...bare, ...end, ...input()])).toEqual({ ...read, path: "/Users/anna/one", reason: "" });
  });

  it("puts a path cut into rows back whole", () => {
    const narrow = (...rows: string[]): string[] => [
      "  ╭ Allow this path in the sandbox?",
      "  │ Sandboxed commands could then read it",
      "  │ and change it. Private notes",
      ...rows.map((row) => `  │ │ ${row}`),
      "  ╰ ctrl+x y always · ctrl+x o this session",
    ];
    const of = (...rows: string[]) => readPathOffer([...ran, ...narrow(...rows), ...end, ...input("─".repeat(44))]);
    expect(of("/Users/mustafasari/.cache/pw-mock/g/va", "ult")).toEqual({ ...read, path: "/Users/mustafasari/.cache/pw-mock/g/vault", deny: null });
    // The row broke at a space, which the screen's end takes.
    expect(of("/Users/anna/Documents/season archives", "of 2025")!.path).toBe("/Users/anna/Documents/season archives of 2025");
  });

  it("reads nothing where none stands, or where it can't be told which", () => {
    // Answered; a message since; a second, other one an agent's words drew; a path not shown whole.
    expect(readPathOffer([...ran, "  ⎿  ✔ Allowed for this session", ...end, ...input()])).toBeNull();
    expect(readPathOffer([...ran, ...box, ...end, "❯ hello there", ...end, ...input()])).toBeNull();
    expect(readPathOffer([...ran, ...box, "⏺ Look:", box[0].replace("vault", "notes"), box[1], box[2], ...end, ...input()])).toBeNull();
    expect(readPathOffer([...ran, box[0].replace("/Users/anna", "…"), box[1], box[2], ...end, ...input()])).toBeNull();
    // A dialog open in the input's place, or a turn under way without it.
    expect(readPathOffer([...ran, ...box, ...end, "  ❯ 1. Yes", "    2. No"])).toBeNull();
  });
});
