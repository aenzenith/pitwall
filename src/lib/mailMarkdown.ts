// The reply editor's two ways (window/mail/MailEditor): the Markdown the composer keeps, which the
// core sends as it is (its plain part as written, its HTML part through pulldown-cmark;
// src-tauri/src/mail/compose.rs), drawn as the editor's own page; and that page, as the user changed
// it, written back as Markdown. Only what Markdown carries goes through: bold, italic,
// strikethrough, links to the web or a mail address, lists, quotes, code, and what an agent's draft
// may hold besides (headings, rules, tables, remote pictures). Whatever else a paste or WebKit's
// editing brings (colours, fonts, sizes, underline) is left behind.
//
// The page is drawn as lines: each line of a paragraph is a `<div>` of its own and a paragraph ends
// at an empty one (`<div><br></div>`), as a mail app's editor draws them, so Return starts a new
// line and an empty line starts a paragraph; a line becomes a line break in the HTML that goes
// (pulldown-cmark is told so), an empty one a new paragraph.
import DOMPurify from "dompurify";
import MarkdownIt from "markdown-it";

const md = new MarkdownIt({ html: false, linkify: false, breaks: true, typographer: false });
// A link to the web or to a mail address only, as the core keeps them (`safe_link`).
md.validateLink = (url: string) => /^(https?:|mailto:)/i.test(url.trim());
// A picture stands as its Markdown in a mark the editor doesn't let the user type into: the app's
// page loads nothing from the web, and it goes as it came.
md.renderer.rules.image = (tokens, at) => {
  const token = tokens[at];
  const src = token.attrGet("src") ?? "";
  const alt = token.content;
  const source = `![${escapeText(alt)}](${destination(src)})`;
  return `<span class="md-raw" contenteditable="false" data-md="${md.utils.escapeHtml(source)}">${md.utils.escapeHtml(alt || src)}</span>`;
};

const TAGS = ["p", "div", "br", "strong", "b", "em", "i", "s", "del", "strike", "a", "ul", "ol", "li", "blockquote", "code", "pre", "h1", "h2", "h3", "h4", "h5", "h6", "hr", "table", "thead", "tbody", "tr", "th", "td", "span"];

/** The editor's page for a Markdown text. */
export function editorHtml(markdown: string): string {
  const page = document.createElement("div");
  const drawn = DOMPurify.sanitize(md.render(markdown), { ALLOWED_TAGS: TAGS, ALLOWED_ATTR: ["href", "start", "data-md", "contenteditable", "class"], RETURN_DOM_FRAGMENT: true });
  if (drawn) page.append(drawn);
  asLines(page);
  return page.innerHTML;
}

/** What a paste (or a drop) holds, as the editor's page draws it: HTML through Markdown, so nothing
 * comes in that wouldn't go out; one line of it as words to go into the line the caret is on. */
export function pastedHtml(html: string): { html: string; inline: boolean } {
  const fragment = DOMPurify.sanitize(html, { ALLOWED_TAGS: [...TAGS, "img", "u", "font", "section", "article"], ALLOWED_ATTR: ["href", "start", "style", "src", "alt"], RETURN_DOM_FRAGMENT: true });
  const page = document.createElement("div");
  if (fragment) page.append(fragment);
  const markdown = toMarkdown(page);
  if (!markdown) return { html: "", inline: true };
  const blocks = md.parse(markdown, {});
  if (blocks.length === 3 && blocks[0].type === "paragraph_open" && !markdown.includes("\n")) {
    return { html: DOMPurify.sanitize(md.renderInline(markdown), { ALLOWED_TAGS: TAGS, ALLOWED_ATTR: ["href", "data-md", "contenteditable", "class"] }), inline: true };
  }
  return { html: editorHtml(markdown), inline: false };
}

/** Plain text, as a page of lines: what a paste of text holds, nothing read into it as Markdown. */
export function plainHtml(text: string): string {
  return text
    .replace(/\r\n?/g, "\n")
    .split("\n")
    .map((line) => (line ? `<div>${md.utils.escapeHtml(line)}</div>` : "<div><br></div>"))
    .join("");
}

/** `<p>` as lines: a `<div>` for each line it holds, and an empty one between two paragraphs. */
function asLines(parent: Element): void {
  for (const node of [...parent.childNodes]) {
    if (!(node instanceof HTMLElement)) {
      // What markdown-it puts between its tags (a space between two words stays).
      if (node.nodeType === Node.TEXT_NODE && /^\s*\n\s*$/.test(node.textContent ?? "")) node.remove();
      continue;
    }
    if (node.tagName === "P") {
      const lines: HTMLElement[] = [document.createElement("div")];
      for (const child of [...node.childNodes]) {
        if (child instanceof HTMLElement && child.tagName === "BR") lines.push(document.createElement("div"));
        else if (!(child.nodeType === Node.TEXT_NODE && child.textContent === "\n")) lines[lines.length - 1].append(child);
      }
      for (const line of lines) {
        if (line.firstChild?.nodeType === Node.TEXT_NODE) line.firstChild.textContent = line.firstChild.textContent?.replace(/^\n/, "") ?? "";
        if (!line.textContent && !line.querySelector(".md-raw")) line.replaceChildren(document.createElement("br"));
      }
      const before = previousElement(node);
      if (before?.dataset.line === "1") lines.unshift(gap());
      lines[lines.length - 1].dataset.line = "1";
      node.replaceWith(...lines);
    } else if (["BLOCKQUOTE", "LI", "UL", "OL"].includes(node.tagName)) {
      asLines(node);
    }
  }
  for (const line of parent.querySelectorAll(":scope > [data-line]")) delete (line as HTMLElement).dataset.line;
}

function previousElement(node: Element): HTMLElement | null {
  const before = node.previousElementSibling;
  return before instanceof HTMLElement ? before : null;
}

function gap(): HTMLElement {
  const line = document.createElement("div");
  line.append(document.createElement("br"));
  return line;
}

/* ---------- the page as Markdown ---------- */

type Block =
  | { k: "line"; md: string }
  | { k: "gap" }
  | { k: "list"; ordered: boolean; start: number; items: Block[][] }
  | { k: "quote"; body: Block[] }
  | { k: "code"; text: string }
  | { k: "head"; level: number; md: string }
  | { k: "rule" }
  | { k: "table"; rows: string[][] };

const BLOCK_TAGS = new Set(["DIV", "P", "H1", "H2", "H3", "H4", "H5", "H6", "UL", "OL", "LI", "BLOCKQUOTE", "PRE", "HR", "TABLE", "SECTION", "ARTICLE", "HEADER", "FOOTER", "MAIN", "ASIDE", "NAV", "FIGURE", "DL", "DT", "DD", "ADDRESS"]);

/** The editor's page (or a paste's), as the Markdown that the composer keeps. */
export function toMarkdown(page: Node): string {
  return render(blocks(page)).replace(/\s+$/, "");
}

function isBlock(node: Node): boolean {
  return node instanceof HTMLElement && BLOCK_TAGS.has(node.tagName);
}

/** An element of the words (a span, a `<b>`) that holds blocks: a wrapper, as a copy from Google
 * Docs is, read through. */
function holdsBlocks(node: Node): boolean {
  return node instanceof HTMLElement && !BLOCK_TAGS.has(node.tagName) && [...node.querySelectorAll("*")].some((each) => BLOCK_TAGS.has(each.tagName));
}

function blocks(parent: Node): Block[] {
  const out: Block[] = [];
  let run: Node[] = [];
  let previousQuote: Node | null = null;
  const flush = () => {
    if (run.length) lines(out, run);
    run = [];
  };
  for (const node of [...parent.childNodes]) {
    if (holdsBlocks(node)) {
      flush();
      out.push(...blocks(node));
      continue;
    }
    if (!isBlock(node)) {
      run.push(node);
      continue;
    }
    flush();
    const element = node as HTMLElement;
    switch (element.tagName) {
      case "UL":
      case "OL":
        out.push(list(element));
        break;
      case "BLOCKQUOTE": {
        // WebKit quotes line by line: quotes that follow one another are one.
        // Its empty lines stay: one between two quoted lines parts their paragraphs.
        const body = blocks(element);
        const before = out[out.length - 1];
        if (before?.k === "quote" && element.previousSibling === previousQuote) before.body.push(...body);
        else out.push({ k: "quote", body });
        previousQuote = element;
        break;
      }
      case "PRE":
        out.push({ k: "code", text: (node.textContent ?? "").replace(/\u00a0/g, " ").replace(/\n$/, "") });
        break;
      case "HR":
        out.push({ k: "rule" });
        break;
      case "TABLE":
        out.push(table(element));
        break;
      case "H1":
      case "H2":
      case "H3":
      case "H4":
      case "H5":
      case "H6": {
        const words = inline([...node.childNodes], {}).replace(/\s*\n\s*/g, " ").trim();
        if (words) out.push({ k: "head", level: Number(element.tagName[1]), md: words });
        break;
      }
      case "P":
        out.push(...blocks(node), { k: "gap" });
        break;
      default:
        out.push(...blocks(node));
    }
  }
  flush();
  return out;
}

/** The words of a line (or of lines broken by `<br>`), as lines and, for an empty one, a gap. */
function lines(out: Block[], run: Node[]): void {
  const broken = run.some((node) => node instanceof HTMLElement && (node.tagName === "BR" || node.querySelector("br")));
  let words = inline(run, {});
  if (!broken && !words.trim()) return;
  // The `<br>` that holds a line open at its end is no line of its own.
  if (words.endsWith("\n")) words = words.slice(0, -1);
  for (const line of words.split("\n")) {
    const text = line.trim();
    out.push(text ? { k: "line", md: lineStart(text) } : { k: "gap" });
  }
}

/** What would begin a block at a line's start, kept as words. */
function lineStart(line: string): string {
  if (/^(#{1,6}(\s|$)|>|[-+](\s|$)|(=+|-+)$)/.test(line)) return `\\${line}`;
  return line.replace(/^(\d{1,9})([.)])(\s|$)/, "$1\\$2$3");
}

function trimGaps(list: Block[]): Block[] {
  let start = 0;
  let end = list.length;
  while (start < end && list[start].k === "gap") start++;
  while (end > start && list[end - 1].k === "gap") end--;
  return list.slice(start, end);
}

function list(element: HTMLElement): Block {
  const items: Block[][] = [];
  for (const child of [...element.childNodes]) {
    if (child instanceof HTMLElement && (child.tagName === "UL" || child.tagName === "OL")) {
      // A list WebKit nests right in its list: it belongs to the item before it.
      if (items.length) items[items.length - 1].push(list(child));
      else items.push([list(child)]);
    } else if (child instanceof HTMLElement && child.tagName === "LI") {
      items.push(trimGaps(blocks(child)));
    } else if (child instanceof HTMLElement || child.textContent?.trim()) {
      items.push(trimGaps(blocks(child instanceof HTMLElement ? child : wrap(child))));
    }
  }
  return { k: "list", ordered: element.tagName === "OL", start: Math.max(0, Number.parseInt(element.getAttribute("start") ?? "1", 10) || 1), items };
}

function wrap(node: Node): HTMLElement {
  const box = document.createElement("div");
  box.append(node.cloneNode(true));
  return box;
}

function table(element: HTMLElement): Block {
  const rows: string[][] = [];
  for (const row of element.querySelectorAll("tr")) {
    rows.push([...row.children].filter((cell) => cell.tagName === "TD" || cell.tagName === "TH").map((cell) => inline([...cell.childNodes], {}).replace(/\s*\n\s*/g, " ").trim().replace(/\|/g, "\\|")));
  }
  return { k: "table", rows: rows.filter((row) => row.length) };
}

/** The marks already around the words: none is opened twice. */
type Marks = { bold?: boolean; italic?: boolean; strike?: boolean; link?: boolean };

function inline(nodes: Node[], marks: Marks): string {
  let out = "";
  for (let at = 0; at < nodes.length; at += 1) {
    const node = nodes[at];
    // Runs of the same marks side by side (`<b>one</b><b>two</b>`) are one run, `**onetwo**`:
    // `**one****two**` would read as other marks.
    let end = at;
    while (end + 1 < nodes.length && sameRun(node, nodes[end + 1])) end += 1;
    if (end > at && node instanceof HTMLElement) {
      out += inlineMarked(node, nodes.slice(at, end + 1).flatMap((each) => [...each.childNodes]), marks);
      at = end;
    } else {
      out += inlineNode(node, marks);
    }
  }
  return out;
}

/** An element that only marks its words (bold, italic, struck), nothing else of its own. */
function marksOnly(node: Node): node is HTMLElement {
  if (!(node instanceof HTMLElement) || node.dataset.md !== undefined || isBlock(node)) return false;
  if (["A", "BR", "IMG", "CODE"].includes(node.tagName)) return false;
  if (node.tagName === "SPAN" && /mono|courier|menlo|consolas/i.test(node.style.fontFamily)) return false;
  return isBold(node) || isItalic(node) || isStrike(node);
}

/** Two elements side by side that mark their words the same. */
function sameRun(a: Node, b: Node): boolean {
  return marksOnly(a) && marksOnly(b) && isBold(a) === isBold(b) && isItalic(a) === isItalic(b) && isStrike(a) === isStrike(b);
}

function inlineNode(node: Node, marks: Marks): string {
  if (node.nodeType === Node.TEXT_NODE) return escapeText((node.textContent ?? "").replace(/[ \t\n\r\f]+/g, " ").replace(/\u00a0/g, " "));
  if (!(node instanceof HTMLElement)) return "";
  const tag = node.tagName;
  if (tag === "BR") return "\n";
  if (node.dataset.md !== undefined) return node.dataset.md;
  if (tag === "IMG") {
    const src = node.getAttribute("src") ?? "";
    const alt = escapeText(node.getAttribute("alt") ?? "");
    return /^https?:/i.test(src.trim()) ? `![${alt}](${destination(src)})` : alt;
  }
  // WebKit may leave code as a span in a mono font.
  if (tag === "CODE" || (tag === "SPAN" && /mono|courier|menlo|consolas/i.test(node.style.fontFamily))) return codeSpan(node.textContent ?? "");
  if (isBlock(node)) return `\n${inline([...node.childNodes], marks)}\n`;
  return inlineMarked(node, [...node.childNodes], marks);
}

/** An inline element's words (`children`, its own or a run's) with its marks and its link. */
function inlineMarked(node: HTMLElement, children: Node[], marks: Marks): string {
  const tag = node.tagName;
  const bold = !marks.bold && isBold(node);
  const italic = !marks.italic && isItalic(node);
  const strike = !marks.strike && isStrike(node);
  const href = tag === "A" && !marks.link ? (node.getAttribute("href") ?? "").trim() : "";
  const link = /^(https?:|mailto:)/i.test(href);
  let words = inline(children, { bold: marks.bold || bold, italic: marks.italic || italic, strike: marks.strike || strike, link: marks.link || link });
  if (strike) words = around(words, "~~");
  if (italic) words = around(words, "*");
  if (bold) words = around(words, "**");
  if (link && words.trim()) words = `[${words.replace(/\s*\n\s*/g, " ")}](${destination(href)})`;
  return words;
}

function isBold(element: HTMLElement): boolean {
  const weight = element.style.fontWeight;
  // Google Docs wraps what is copied in a `<b>` whose weight is normal.
  if (weight) return weight === "bold" || weight === "bolder" || Number(weight) >= 600;
  return element.tagName === "B" || element.tagName === "STRONG";
}

function isItalic(element: HTMLElement): boolean {
  const style = element.style.fontStyle;
  if (style) return style === "italic" || style === "oblique";
  return element.tagName === "I" || element.tagName === "EM";
}

function isStrike(element: HTMLElement): boolean {
  const line = element.style.textDecorationLine || element.style.textDecoration;
  if (line.includes("line-through")) return true;
  return element.tagName === "S" || element.tagName === "DEL" || element.tagName === "STRIKE";
}

/** Marks round words, their spaces left outside (Markdown opens no mark before a space). */
function around(words: string, mark: string): string {
  const [, lead, core, trail] = /^(\s*)([\s\S]*?)(\s*)$/.exec(words) ?? ["", "", words, ""];
  return core ? `${lead}${mark}${core}${mark}${trail}` : words;
}

function codeSpan(text: string): string {
  const flat = text.replace(/\u00a0/g, " ").replace(/\n/g, " ");
  if (!flat) return "";
  const longest = Math.max(0, ...(flat.match(/`+/g) ?? []).map((ticks) => ticks.length));
  const fence = "`".repeat(longest + 1);
  const pad = flat.startsWith("`") || flat.endsWith("`") || (flat.startsWith(" ") && flat.endsWith(" ") && flat.trim()) ? " " : "";
  return `${fence}${pad}${flat}${pad}${fence}`;
}

/** A link's address as Markdown takes it: its spaces and brackets percent-encoded. */
function destination(url: string): string {
  return url.trim().replace(/ /g, "%20").replace(/\(/g, "%28").replace(/\)/g, "%29").replace(/</g, "%3C").replace(/>/g, "%3E");
}

/** Words as Markdown reads them as words: the characters that would open a mark, a link or code
 * escaped, an `_` only where it could (between two letters it never does). */
function escapeText(text: string): string {
  let out = "";
  for (let at = 0; at < text.length; at++) {
    const char = text[at];
    if (char === "\\" || char === "*" || char === "`" || char === "~" || char === "[" || char === "]") out += `\\${char}`;
    else if (char === "_" && !(/[\p{L}\p{N}]/u.test(text[at - 1] ?? "") && /[\p{L}\p{N}]/u.test(text[at + 1] ?? ""))) out += "\\_";
    else if (char === "&" && /^&#?[a-zA-Z0-9]+;/.test(text.slice(at))) out += "\\&";
    else out += char;
  }
  return out;
}

/** Blocks as Markdown, a blank line between two. In a list's item (`tight`) its words and the list
 * under them stand on lines that follow, unless an empty line stood between them. */
function render(list: Block[], tight = false): string {
  let out = "";
  let paragraph: string[] = [];
  // What came last: words, after an empty line, and of which list (two lists of a kind one after
  // the other: the second takes another mark, or they'd be one).
  let last: "" | "words" | "ul" | "ol" | "block" = "";
  let gap = false;
  const put = (chunk: string, joined: boolean) => {
    if (!chunk.trim()) return;
    out += out ? (joined ? "\n" : "\n\n") + chunk : chunk;
  };
  const end = () => {
    if (paragraph.length) put(paragraph.join("\n"), false);
    paragraph = [];
  };
  for (const block of list) {
    if (block.k === "line") {
      paragraph.push(block.md);
      last = "words";
      gap = false;
      continue;
    }
    end();
    if (block.k === "gap") {
      gap = true;
      continue;
    }
    if (block.k === "list") {
      const kind = block.ordered ? "ol" : "ul";
      const second: boolean = last === kind;
      // A list may follow words on the next line only where it can break into them.
      const joined = tight && last === "words" && !gap && (!block.ordered || block.start === 1);
      put(listText(block, second), joined);
      last = second ? "block" : kind;
    } else {
      put(blockText(block), false);
      last = "block";
    }
    gap = false;
  }
  end();
  return out;
}

function listText(block: Extract<Block, { k: "list" }>, second: boolean): string {
  return block.items
    .map((item, at) => {
      const marker = block.ordered ? `${block.start + at}${second ? ")" : "."} ` : second ? "* " : "- ";
      const pad = " ".repeat(marker.length);
      // A task's box stays a box.
      const body = render(item, true).replace(/^\\\[([ xX])\\\] /, "[$1] ");
      const [first = "", ...rest] = body.split("\n");
      return [`${marker}${first}`.trimEnd(), ...rest.map((line) => (line ? `${pad}${line}` : ""))].join("\n");
    })
    .join("\n");
}

function blockText(block: Exclude<Block, { k: "line" | "gap" | "list" }>): string {
  switch (block.k) {
    case "quote":
      return render(block.body)
        .split("\n")
        .map((line) => (line ? `> ${line}` : ">"))
        .join("\n");
    case "code": {
      const longest = Math.max(2, ...(block.text.match(/`{3,}/g) ?? []).map((ticks) => ticks.length));
      const fence = "`".repeat(longest + 1);
      return `${fence}\n${block.text}\n${fence}`;
    }
    case "head":
      return `${"#".repeat(block.level)} ${block.md}`;
    case "rule":
      return "---";
    case "table": {
      if (!block.rows.length) return "";
      const width = Math.max(...block.rows.map((row) => row.length));
      const row = (cells: string[]) => `| ${Array.from({ length: width }, (_, at) => cells[at] ?? "").join(" | ")} |`;
      const [head, ...rows] = block.rows;
      return [row(head), `| ${Array.from({ length: width }, () => "---").join(" | ")} |`, ...rows.map(row)].join("\n");
    }
  }
}
