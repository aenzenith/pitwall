// A Google Chat message's words, drawn. The core asks for them as Chat's Markdown: the usual marks,
// and Chat's own tags for a person (`<chat-user data-user="users/7">`), an emoji of the company's
// (`<chat-emoji …>`) and a cited passage (`<chat-citation …>…</chat-citation>`). What is drawn is
// cleaned with DOMPurify whatever came in; a link opens only when it is clicked (MsgRow), and
// nothing in it is loaded from the web.
import DOMPurify from "dompurify";
import MarkdownIt from "markdown-it";

import { editorHtml } from "../mailMarkdown";
import { t } from "../i18n";

/** The name everyone in a space goes by. */
export const EVERYONE = "users/all";

export type Naming = {
  /** A person's name by `users/…`; null when it isn't known. */
  nameOf: (user: string) => string | null;
  /** The user's own `users/…`. */
  me?: string;
  /** A company emoji's picture (a `data:` URL) by its `:name:` or `customEmojis/…`. */
  picture?: (emoji: string) => string | null;
};

const esc = (text: string): string => text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
const web = (url: string): boolean => /^(https?:\/\/|mailto:)/i.test(url.trim());

const attr = (tag: string, name: string): string => new RegExp(`${name}\\s*=\\s*"([^"]*)"`, "i").exec(tag)?.[1] ?? "";

function person(user: string, env: Naming): string {
  const name = user === EVERYONE ? "all" : (env.nameOf(user) ?? t("gchat.someone"));
  const mine = user === EVERYONE || (!!env.me && user === env.me);
  return `<span class="men${mine ? " me" : ""}" data-user="${esc(user)}">@${esc(name)}</span>`;
}

function emoji(tag: string, env: Naming): string {
  const id = attr(tag, "data-custom-emoji");
  const word = attr(tag, "data-emoji-name");
  const name = word ? `:${word.replace(/:/g, "")}:` : "";
  const src = env.picture?.(id) ?? env.picture?.(name) ?? null;
  return src ? `<img class="cem" src="${esc(src)}" alt="${esc(name)}" title="${esc(name)}">` : `<span class="cemw">${esc(name || "▫︎")}</span>`;
}

/** One of Chat's own tags at the start of `text`: how long it is and what it draws. */
function tagAt(text: string, env: Naming): { length: number; html: string } | null {
  const end = text.indexOf(">");
  if (end < 0 || end > 2100) return null;
  const inner = text.slice(1, end).trim();
  const length = end + 1;
  if (/^users\/[\w.@-]+$/.test(inner)) return { length, html: person(inner, env) };
  if (/^chat-user\b/i.test(inner)) return { length, html: person(attr(inner, "data-user"), env) };
  if (/^chat-emoji\b/i.test(inner)) return { length, html: emoji(inner, env) };
  if (/^u$/i.test(inner)) return { length, html: "<u>" };
  if (/^\/u$/i.test(inner)) return { length, html: "</u>" };
  if (/^\/?chat-[a-z-]+\b/i.test(inner)) return { length, html: "" };
  const link = /^(https?:\/\/[^|\s]+|mailto:[^|\s]+)\|([\s\S]+)$/i.exec(inner);
  if (link) return { length, html: `<a href="${esc(link[1])}">${esc(link[2])}</a>` };
  return null;
}

const md = new MarkdownIt({ html: false, linkify: true, breaks: true, typographer: false });
md.linkify.set({ fuzzyLink: false, fuzzyEmail: false });
md.validateLink = web;
md.inline.ruler.before("autolink", "chat_tag", (state, silent) => {
  if (state.src.charCodeAt(state.pos) !== 0x3c) return false;
  const found = tagAt(state.src.slice(state.pos), state.env as Naming);
  if (!found) return false;
  if (!silent) state.push("chat_tag", "", 0).content = found.html;
  state.pos += found.length;
  return true;
});
md.renderer.rules.chat_tag = (tokens, at) => tokens[at].content;
// A picture on the web is only named: nothing is loaded for a message.
md.renderer.rules.image = (tokens, at) => {
  const src = tokens[at].attrGet("src") ?? "";
  return `<a href="${esc(src)}">${esc(tokens[at].content || src)}</a>`;
};

const TAGS = ["p", "br", "strong", "em", "s", "u", "a", "ul", "ol", "li", "blockquote", "code", "pre", "h1", "h2", "h3", "h4", "h5", "h6", "hr", "table", "thead", "tbody", "tr", "th", "td", "span", "img", "mark"];

function clean(html: string): string {
  const fragment = DOMPurify.sanitize(html, { ALLOWED_TAGS: TAGS, ALLOWED_ATTR: ["href", "start", "class", "data-user", "src", "alt", "title"], RETURN_DOM_FRAGMENT: true });
  const page = document.createElement("div");
  if (fragment) page.append(fragment);
  for (const picture of page.querySelectorAll("img")) if (!/^data:image\//i.test(picture.getAttribute("src") ?? "")) picture.remove();
  for (const link of page.querySelectorAll("a")) {
    const href = link.getAttribute("href") ?? "";
    // Words that say another address than the one they lead to: the address stands beside them.
    if (web(href)) link.setAttribute("title", href);
    else link.removeAttribute("href");
  }
  return page.innerHTML;
}

/** The message drawn. `find`: the words looked for, marked in it. */
export function messageHtml(text: string, naming: Naming, find = ""): string {
  const html = clean(md.render(text, naming));
  return find.trim() ? marked(html, find) : html;
}

function marked(html: string, find: string): string {
  const words = find.trim().split(/\s+/).filter((word) => word.length > 1).map((word) => word.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"));
  if (!words.length) return html;
  const page = document.createElement("div");
  page.innerHTML = html;
  const wanted = new RegExp(`(${words.join("|")})`, "giu");
  const walker = document.createTreeWalker(page, NodeFilter.SHOW_TEXT);
  const texts: Text[] = [];
  while (walker.nextNode()) texts.push(walker.currentNode as Text);
  for (const node of texts) {
    const pieces = node.data.split(wanted);
    if (pieces.length < 2) continue;
    node.replaceWith(
      ...pieces.map((piece, at) => {
        if (at % 2 === 0) return document.createTextNode(piece);
        const mark = document.createElement("mark");
        mark.textContent = piece;
        return mark;
      }),
    );
  }
  return page.innerHTML;
}

/** The message as plain words: a list's line, a quote, the clipboard, a card. */
export function plainWords(text: string, naming: Naming): string {
  const page = document.createElement("div");
  page.innerHTML = clean(md.render(text, naming)).replace(/<br>/g, "\n").replace(/<\/(p|li|h\d|tr|pre|blockquote)>/g, "\n</$1>");
  for (const picture of page.querySelectorAll("img")) picture.replaceWith(picture.getAttribute("alt") ?? "");
  return (page.textContent ?? "").replace(/\n{3,}/g, "\n\n").trim();
}

/** The message as Markdown with Chat's own tags said in words: what goes onto a board card. */
export function worded(text: string, naming: Naming): string {
  let out = "";
  let rest = text;
  for (let at = rest.indexOf("<"); at >= 0; at = rest.indexOf("<")) {
    out += rest.slice(0, at);
    rest = rest.slice(at);
    const found = tagAt(rest, naming);
    if (!found) {
      out += "<";
      rest = rest.slice(1);
      continue;
    }
    const box = document.createElement("div");
    box.innerHTML = clean(found.html);
    const link = box.querySelector("a");
    out += link ? `[${link.textContent}](${link.getAttribute("href") ?? ""})` : (box.querySelector("img")?.alt ?? box.textContent ?? "");
    rest = rest.slice(found.length);
  }
  return out + rest;
}

/* ---------- the box ---------- */

/** A chip the box doesn't let the caret into, written back as `source`. */
function chip(kind: string, source: string, inner: string): string {
  return `<span class="md-raw ${kind}" contenteditable="false" data-md="${esc(source)}">${inner}</span>`;
}

export function mentionChip(user: string, name: string): string {
  return chip("men", `<chat-user data-user="${user}">`, `@${esc(user === EVERYONE ? "all" : name)}`);
}

export function customChip(name: string, picture: string | null, title: string): string {
  return chip("cem", `<chat-emoji data-custom-emoji="${name}">`, picture ? `<img src="${esc(picture)}" alt="${esc(title)}">` : esc(title));
}

/** What the box is given (a message being changed, a draft): Chat's tags become chips. */
export function boxHtml(text: string, naming: Naming): string {
  const chips: string[] = [];
  let source = "";
  let rest = text;
  for (let at = rest.indexOf("<"); at >= 0; at = rest.indexOf("<")) {
    source += rest.slice(0, at);
    rest = rest.slice(at);
    const found = tagAt(rest, naming);
    if (!found) {
      source += "<";
      rest = rest.slice(1);
      continue;
    }
    const tag = rest.slice(0, found.length);
    rest = rest.slice(found.length);
    if (/^<(users\/|chat-(user|emoji)\b)/i.test(tag)) {
      const user = /^<users\/([^>]+)>$/.exec(tag);
      const same = user ? `<chat-user data-user="users/${user[1]}">` : tag;
      chips.push(chip(/^<chat-emoji/i.test(tag) ? "cem" : "men", same, clean(found.html).replace(/^<span[^>]*>|<\/span>$/g, "")));
      source += `\u{e000}${chips.length - 1}\u{e001}`;
    } else {
      const link = /^<([^|>]+)\|([^>]+)>$/.exec(tag);
      source += link ? `[${link[2]}](${link[1]})` : "";
    }
  }
  source += rest;
  return editorHtml(source).replace(/\u{e000}(\d+)\u{e001}/gu, (_, at: string) => chips[Number(at)] ?? "");
}

/** The last of `list`. */
export function lastOf<T>(list: readonly T[] | null | undefined): T | undefined {
  return list?.[list.length - 1];
}
