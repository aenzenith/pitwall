// Markdown as blocks and spans, for showing what Claude wrote (a board card's last message). The
// subset Claude writes: headings, paragraphs, lists, fenced code, tables, quotes, rules; bold,
// italic, strike and inline code. A link shows its text and an image its alt: nothing is opened or
// fetched. No HTML is made here or by what draws it (components/Markdown builds elements), so
// markup in the text stays text.

export type Span = { kind: "text" | "code"; text: string } | { kind: "strong" | "em" | "strike"; spans: Span[] };

export type Block =
  | { kind: "heading"; level: number; spans: Span[] }
  | { kind: "paragraph"; spans: Span[] }
  /** A list's item: `depth` under the items above it, `marker` its number as written or a bullet;
   * `task` a to-do's box (`- [ ]`, `- [x]`), ticked or not. */
  | { kind: "item"; depth: number; marker: string; spans: Span[]; task?: { done: boolean } }
  | { kind: "quote"; spans: Span[] }
  | { kind: "code"; text: string }
  | { kind: "table"; head: Span[][] | null; rows: Span[][][] }
  | { kind: "rule" };

/** Inline code, a bold's or a strike's opening marks (`closing` finds their end), a link or image,
 * then italic with `*`, and with `_` or bold with `__` (each after the character before it, which
 * stays text: a `*` or `_` inside a word is no italic). What an italic's `*` holds neither begins
 * nor ends with one: that is a bold's. */
const SPAN = /`([^`\n]+)`|(\*\*|~~)(?=\S)|!?\[([^[\]\n]*)\]\([^)\s]*\)|(^|[^\w*])\*([^\s*](?:[^*\n]*[^\s*])?)\*(?![\w*])|(^|[^\w_])(__?)([^\s_](?:[^_\n]*[^\s_])?)\7(?![\w_])/g;

/** Where the bold or strike whose words begin at `from` ends: the next `marks` after a word. None
 * when a newer one opens before it, which takes that end (so no mark is looked past twice), nor
 * inside inline code (`**`**\/*.ts`**`). */
function closing(text: string, marks: string, from: number): number {
  for (let at = from; at < text.length; at++) {
    if (text[at] === "`") {
      const end = text.indexOf("`", at + 1);
      if (end > at + 1 && !text.slice(at, end).includes("\n")) at = end;
    } else if (at > from && text.startsWith(marks, at)) {
      // `***` whose first closes an italic still open inside: the bold's are the last two.
      if (/\S/.test(text[at - 1])) return text.startsWith("***", at) && /(?:^|[^\w*])\*[^\s*][^*]*$/.test(text.slice(from, at)) ? at + 1 : at;
      if (/\S/.test(text[at + 2] ?? " ")) return -1;
      at++;
    }
  }
  return -1;
}

export function spans(text: string): Span[] {
  const out: Span[] = [];
  const plain = (part: string): void => {
    if (!part) return;
    const last = out[out.length - 1];
    if (last?.kind === "text") last.text += part;
    else out.push({ kind: "text", text: part });
  };

  let at = 0;
  const look = new RegExp(SPAN);
  for (let found = look.exec(text); found; found = look.exec(text)) {
    const from = look.lastIndex;
    const end = found[2] ? closing(text, found[2], from) : from;
    plain(text.slice(at, found.index));
    at = end < 0 ? found.index : found[2] ? end + 2 : from;
    if (end < 0) continue;
    look.lastIndex = at;
    if (found[1] !== undefined) out.push({ kind: "code", text: found[1] });
    else if (found[2]) out.push({ kind: found[2] === "**" ? "strong" : "strike", spans: spans(text.slice(from, end)) });
    else if (found[3] !== undefined) plain(found[3]);
    else {
      plain(found[4] ?? found[6] ?? "");
      out.push({ kind: found[7] === "__" ? "strong" : "em", spans: spans(found[5] ?? found[8] ?? "") });
    }
  }
  plain(text.slice(at));
  return out;
}

const FENCE = /^\s*(```+|~~~+)/;
const HEADING = /^\s{0,3}(#{1,6})\s+(.*?)\s*#*\s*$/;
const RULE = /^\s{0,3}([-*_])(?:\s*\1){2,}\s*$/;
const ITEM = /^(\s*)([-*+]|\d{1,9}[.)])\s+(.*)$/;
const QUOTE = /^\s{0,3}>\s?(.*)$/;
const ROW = /^\s*\|(.+)\|\s*$/;
/** A table's line under its head: `|---|:--:|`. */
const DIVIDER = /^\s*\|(\s*:?-+:?\s*\|)+\s*$/;

/** The line begins a block of its own, so the paragraph or item above it ends. */
function begins(line: string): boolean {
  return FENCE.test(line) || HEADING.test(line) || RULE.test(line) || ITEM.test(line) || QUOTE.test(line) || ROW.test(line);
}

export function blocks(text: string): Block[] {
  const lines = text.replace(/\r\n?/g, "\n").split("\n");
  const out: Block[] = [];
  /** The indents of the items a next item may sit under; empty outside a list. */
  let indents: number[] = [];
  let i = 0;

  /** This line and those under it that go on with it: up to a blank line or another block. */
  const run = (first: string): string => {
    const body = [first];
    i++;
    while (i < lines.length && lines[i].trim() && !begins(lines[i])) body.push(lines[i++].trim());
    return body.join("\n");
  };

  while (i < lines.length) {
    const line = lines[i];
    if (!line.trim()) {
      i++;
      continue;
    }

    const item = RULE.test(line) ? null : ITEM.exec(line);
    if (item) {
      const indent = item[1].replace(/\t/g, "  ").length;
      while (indents.length && indents[indents.length - 1] >= indent) indents.pop();
      const depth = indents.length;
      indents.push(indent);
      const task = /^\[([ xX])\]\s+/.exec(item[3]);
      const text = task ? item[3].slice(task[0].length) : item[3];
      out.push({ kind: "item", depth, marker: /^\d/.test(item[2]) ? item[2].replace(")", ".") : "•", spans: spans(run(text)), ...(task ? { task: { done: task[1] !== " " } } : {}) });
      continue;
    }
    indents = [];

    const fence = FENCE.exec(line);
    const heading = HEADING.exec(line);
    if (fence) {
      // Up to its closing fence; one left open (a message cut off) runs to the end.
      const body: string[] = [];
      i++;
      while (i < lines.length && !lines[i].trimStart().startsWith(fence[1])) body.push(lines[i++]);
      i++;
      out.push({ kind: "code", text: body.join("\n") });
    } else if (heading) {
      out.push({ kind: "heading", level: heading[1].length, spans: spans(heading[2]) });
      i++;
    } else if (RULE.test(line)) {
      out.push({ kind: "rule" });
      i++;
    } else if (ROW.test(line)) {
      const table: string[] = [];
      while (i < lines.length && ROW.test(lines[i])) table.push(lines[i++]);
      const cells = (row: string): Span[][] =>
        row
          .trim()
          .slice(1, -1)
          .split("|")
          .map((cell) => spans(cell.trim()));
      const headed = table.length > 1 && DIVIDER.test(table[1]);
      out.push({ kind: "table", head: headed ? cells(table[0]) : null, rows: table.slice(headed ? 2 : 0).map(cells) });
    } else if (QUOTE.test(line)) {
      const body: string[] = [];
      for (let quote = QUOTE.exec(lines[i]); quote; quote = i < lines.length ? QUOTE.exec(lines[i]) : null) {
        body.push(quote[1]);
        i++;
      }
      out.push({ kind: "quote", spans: spans(body.join("\n")) });
    } else {
      out.push({ kind: "paragraph", spans: spans(run(line.trim())) });
    }
  }

  return out;
}

/** What spans say, without their marks. */
function plainText(parts: Span[]): string {
  return parts.map((part) => ("spans" in part ? plainText(part.spans) : part.text)).join("");
}

/**
 * A note as a card on the board shows it, a few lines: what its Markdown says without the marks
 * (`## `, `**`, a task's `[ ]`), a list's items behind a bullet or their number. Lines only; the
 * card cuts them.
 */
export function notePreview(note: string): string {
  return blocks(note)
    .flatMap((block): string[] => {
      switch (block.kind) {
        case "item": {
          return [`${block.marker} ${plainText(block.spans)}`];
        }
        case "code":
          return block.text.split("\n");
        case "table":
          return [...(block.head ? [block.head] : []), ...block.rows].map((cells) => cells.map(plainText).join(" · "));
        case "rule":
          return [];
        default:
          return [plainText(block.spans)];
      }
    })
    .join("\n");
}
