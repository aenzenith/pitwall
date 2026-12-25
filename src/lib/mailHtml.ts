// A mail's HTML as Posta's reading pane shows it (window/mail/MailBodyFrame.vue): never trusted. It
// goes through DOMPurify (no script, form, frame, object, `on*` or `javascript:`), every remote
// picture it would fetch (`src`, `srcset`, `background`, `poster`, CSS `url()`, `@import`) is taken
// out while remote images are blocked and its address kept for "Göster", and it is drawn in an
// iframe that runs no script (`MAIL_SANDBOX`) under a policy of its own (`MAIL_CSP`: pictures and
// fonts from data URLs alone). The core fetches what "Göster" asks for and hands data URLs back
// (`mail_images`), which take the addresses' places here. A link opens only on a click, in the
// browser: it targets a new window, which the core turns into `open_url`, on macOS by the mail's
// own links, told to it as the mail is shown (`mailLinks`, `mail_links`).

import DOMPurify from "dompurify";

/** What the frame's own document may load: nothing but data URLs for pictures and fonts, and its
 * own inline styles. No script, no connection, no frame, no form. */
export const MAIL_CSP = "default-src 'none'; img-src data:; style-src 'unsafe-inline'; font-src data:";

/** The frame's sandbox: no `allow-scripts`, no `allow-same-origin` (its document is of no origin
 * and can reach nothing of the page's). A link's click may ask for a new window, which leaves the
 * sandbox's rules behind and which the core opens in the browser instead. */
export const MAIL_SANDBOX = "allow-popups allow-popups-to-escape-sandbox";

/** What a mail never brings in: scripts, forms and their controls, frames and plugins, a base or a
 * meta (a refresh), linked style sheets, and SVG and MathML (each has ways to fetch of its own). */
const FORBID_TAGS = [
  "script",
  "noscript",
  "template",
  "form",
  "input",
  "button",
  "select",
  "option",
  "optgroup",
  "datalist",
  "textarea",
  "iframe",
  "frame",
  "frameset",
  "object",
  "embed",
  "applet",
  "portal",
  "base",
  "meta",
  "link",
  "title",
  "svg",
  "math",
  "video",
  "audio",
  "track",
  "dialog",
];
const FORBID_ATTR = ["action", "formaction", "srcdoc", "ping", "http-equiv", "autofocus"];

/** What the page asked of one cleaning: the remote pictures' data URLs once the core fetched them
 * (`swap`), and whether the ones it hasn't are kept out (always, but for a test that says so). */
type Run = { swap: Record<string, string>; blocked: Set<string> };
let run: Run | null = null;

/** `https://…`, `http://…` or `//…`: an address the frame would fetch from the network. */
function remote(url: string): boolean {
  return /^(?:https?:)?\/\//i.test(url.trim());
}

/** A remote address: its data URL when the core fetched it, else kept out (and named for "Göster"). */
function remoteSwap(url: string): string | null {
  const trimmed = url.trim();
  const fetched = run?.swap[trimmed];
  if (fetched && /^data:image\//i.test(fetched)) return fetched;
  run?.blocked.add(trimmed);
  return null;
}

/** What may stand in a CSS `url()`: a picture's data URL, a fetched remote one, or nothing. */
function cssUrl(raw: string): string {
  const url = raw
    .trim()
    .replace(/^(['"])(.*)\1$/s, "$2")
    .trim();
  if (/^data:/i.test(url)) return `url("${url.replace(/"/g, "%22")}")`;
  if (remote(url)) {
    const data = remoteSwap(url);
    if (data) return `url("${data}")`;
  }
  return "none";
}

/** A style sheet or a `style` attribute with nothing in it that fetches: no `@import`, every
 * `url()` and `image-set()` string a data URL or gone, no old engines' script hooks. */
export function cleanCss(css: string): string {
  return css
    .replace(/@import[^;]*;?/gi, "")
    .replace(/url\(\s*((?:"[^"]*"|'[^']*'|[^)]*?))\s*\)/gi, (_, inner: string) => cssUrl(inner))
    .replace(/(["'])((?:https?:)?\/\/[^"']*)\1/gi, (_, __, url: string) => {
      const data = remoteSwap(url);
      return data ? `"${data}"` : '""';
    })
    .replace(/expression\s*\(/gi, "(")
    .replace(/(?:-moz-binding|behavior)\s*:[^;"']*/gi, "");
}

/** A `srcset`'s addresses, without their sizes. */
function srcsetUrls(value: string): string[] {
  return value
    .split(",")
    .map((part) => part.trim().split(/\s+/)[0] ?? "")
    .filter(Boolean);
}

/** An element's addresses as the frame may follow them: a link opens in the browser on a click,
 * a picture is a data URL or nothing. */
function disarm(node: Element): void {
  const tag = node.localName;
  const href = node.getAttribute("href");
  if (href !== null) {
    if ((tag === "a" || tag === "area") && /^(?:https?:|mailto:)/i.test(href.trim())) {
      node.setAttribute("target", "_blank");
      node.setAttribute("rel", "noopener noreferrer");
    } else {
      node.removeAttribute("href");
      node.removeAttribute("target");
    }
  }
  for (const name of ["xlink:href", "lowsrc", "dynsrc", "poster", "data", "longdesc", "codebase", "cite"]) node.removeAttribute(name);
  // An image map is named on its own page, never fetched.
  if (!(node.getAttribute("usemap") ?? "#").startsWith("#")) node.removeAttribute("usemap");

  const src = node.getAttribute("src");
  if (src !== null) {
    if (/^data:image\//i.test(src.trim())) {
      // A picture of its own, kept.
    } else if (remote(src)) {
      const data = remoteSwap(src);
      if (data) node.setAttribute("src", data);
      else node.removeAttribute("src");
    } else node.removeAttribute("src");
  }

  const srcset = node.getAttribute("srcset");
  if (srcset !== null) {
    node.removeAttribute("srcset");
    for (const url of srcsetUrls(srcset)) {
      if (!remote(url)) continue;
      const data = remoteSwap(url);
      // A picture with no address of its own takes the first of its set that came.
      if (data && tag === "img" && !node.getAttribute("src")) node.setAttribute("src", data);
    }
  }

  const background = node.getAttribute("background");
  if (background !== null) {
    node.removeAttribute("background");
    const data = /^data:image\//i.test(background.trim()) ? background.trim() : remote(background) ? remoteSwap(background) : null;
    if (data) node.setAttribute("style", `background-image:url("${data}");${node.getAttribute("style") ?? ""}`);
  }

  const style = node.getAttribute("style");
  if (style !== null) node.setAttribute("style", cleanCss(style));
}

let purify: ReturnType<typeof DOMPurify> | null = null;

function cleaner(): ReturnType<typeof DOMPurify> {
  if (purify) return purify;
  purify = DOMPurify(window);
  purify.addHook("uponSanitizeElement", (node, data) => {
    if (data.tagName === "style" && node instanceof Element) node.textContent = cleanCss(node.textContent ?? "");
  });
  purify.addHook("afterSanitizeAttributes", (node) => {
    if (node instanceof Element) disarm(node);
  });
  return purify;
}

/** A run of letters longer than this (a link written out whole, a token) is given places to break. */
const LONG_WORD = 30;
/** The most letters such a run keeps between two of its places to break. */
const WORD_PIECE = 20;

/** A long run cut into pieces: after each of a link's own marks, else every `WORD_PIECE` letters. */
function pieces(word: string): string[] {
  const out: string[] = [];
  let piece = "";
  for (const char of word) {
    piece += char;
    if (piece.length >= WORD_PIECE || /[/?&=#.@_~-]/.test(char)) {
      out.push(piece);
      piece = "";
    }
  }
  if (piece) out.push(piece);
  return out;
}

/** Every run of more than `LONG_WORD` letters in the mail's words gets a `<wbr>` between its pieces,
 * the paper's `break-word` breaking a word only where it runs off a line: a table's cell sizes
 * itself by its longest piece, so a link written out whole still fits the paper, and the cell's
 * short words keep their width. */
function breakLongWords(root: HTMLElement): void {
  const doc = root.ownerDocument;
  const long = `\\S{${LONG_WORD + 1},}`;
  const walker = doc.createTreeWalker(root.querySelector("body") ?? root, NodeFilter.SHOW_TEXT);
  const found: Text[] = [];
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    const text = node as Text;
    if (!text.parentElement?.closest("style") && new RegExp(long).test(text.data)) found.push(text);
  }
  for (const text of found) {
    const parts = doc.createDocumentFragment();
    let at = 0;
    for (const match of text.data.matchAll(new RegExp(long, "g"))) {
      const start = match.index ?? 0;
      if (start > at) parts.append(text.data.slice(at, start));
      pieces(match[0]).forEach((piece, n) => {
        if (n) parts.append(doc.createElement("wbr"));
        parts.append(piece);
      });
      at = start + match[0].length;
    }
    if (at < text.data.length) parts.append(text.data.slice(at));
    text.replaceWith(parts);
  }
}

/** A mail's HTML, cleaned: a whole document, and the remote pictures kept out of it (their
 * addresses, each once, in the order they came). `swap`: those the core fetched, by address. */
export function cleanMail(html: string, swap: Record<string, string> = {}): { html: HTMLElement; blocked: string[] } {
  const mine: Run = { swap, blocked: new Set() };
  run = mine;
  try {
    const root = cleaner().sanitize(html, {
      WHOLE_DOCUMENT: true,
      RETURN_DOM: true,
      FORBID_TAGS,
      FORBID_ATTR,
      ALLOW_DATA_ATTR: false,
      ADD_TAGS: ["style"],
      ADD_ATTR: ["target"],
    }) as HTMLElement;
    breakLongWords(root);
    return { html: root, blocked: [...mine.blocked] };
  } finally {
    run = null;
  }
}

/** A cleaned mail's links, each once, as the browser reads them: what a click on one asks for. */
export function mailLinks(cleaned: HTMLElement): string[] {
  const links = [...cleaned.querySelectorAll<HTMLAnchorElement | HTMLAreaElement>("a[href], area[href]")];
  return [...new Set(links.map((link) => link.href))];
}

/** The ground the frame's page stands on before the mail's own styles: a sheet of paper, as mail
 * is written for one, its pictures kept within its width.
 *
 * A long word breaks only where it would run off the paper (`break-word`), and a very long one
 * in a table's cell at its `<wbr>`s (`breakLongWords`), never `anywhere`: that one lowers what a
 * table's cell needs to the width of a letter, so a column a mail leaves to fit its words
 * (GitHub's "Status") stood a letter wide, its word down the page. Nor does a
 * picture in a table's cell take `max-width: 100%`: against a cell that is as wide as it needs, a
 * share of it asks for no room at all, so the cell's picture (Facebook's portrait, GitHub's
 * marks) was pressed to a sliver. There it is held to the paper's width instead (its 22 px of
 * padding either side), which never shrinks the cell. */
const PAPER = [
  ":root{color-scheme:light}",
  "html,body{margin:0}",
  'body{padding:18px 22px;background:#fff;color:#1f2328;font:14px/1.55 -apple-system,BlinkMacSystemFont,"Segoe UI",system-ui,sans-serif;overflow-wrap:break-word}',
  "img{max-width:100%}",
  "td img,th img{max-width:calc(100vw - 44px)}",
  "a{color:#0b57d0}",
  "blockquote{margin:0 0 0 .8ex;padding-left:1ex;border-left:1px solid #c8ccd0}",
  "pre{white-space:pre-wrap}",
].join("");

/** The frame's `srcdoc`: the cleaned mail under its own policy (first in its head, so it holds
 * before anything else is read) and the paper's ground. */
export function mailSrcdoc(cleaned: HTMLElement): string {
  const doc = cleaned.ownerDocument;
  let head = cleaned.querySelector("head");
  if (!head) {
    head = doc.createElement("head");
    cleaned.insertBefore(head, cleaned.firstChild);
  }
  const charset = doc.createElement("meta");
  charset.setAttribute("charset", "utf-8");
  const policy = doc.createElement("meta");
  policy.setAttribute("http-equiv", "Content-Security-Policy");
  policy.setAttribute("content", MAIL_CSP);
  const paper = doc.createElement("style");
  paper.textContent = PAPER;
  head.insertBefore(paper, head.firstChild);
  head.insertBefore(policy, head.firstChild);
  head.insertBefore(charset, head.firstChild);
  return `<!doctype html>${cleaned.outerHTML}`;
}

/** A plain mail's text in runs: words, and the web and mail addresses in it, which open on a click. */
export function textRuns(text: string): Array<{ text: string; url?: string }> {
  const out: Array<{ text: string; url?: string }> = [];
  const found = /\bhttps?:\/\/[^\s<>"']*[^\s<>"'.,;:!?)\]}]|\bmailto:[^\s<>"']+[^\s<>"'.,;:!?)\]}]/gi;
  let at = 0;
  for (const match of text.matchAll(found)) {
    const start = match.index ?? 0;
    if (start > at) out.push({ text: text.slice(at, start) });
    out.push({ text: match[0], url: match[0] });
    at = start + match[0].length;
  }
  if (at < text.length) out.push({ text: text.slice(at) });
  return out;
}

/** A cleaned mail's words alone, for a reply's quote shown under its fold. */
export function mailText(html: string): string {
  const { html: root } = cleanMail(html);
  root.querySelectorAll("style").forEach((style) => style.remove());
  const body = root.querySelector("body") ?? root;
  return (body.textContent ?? "").replace(/\n{3,}/g, "\n\n").trim();
}
