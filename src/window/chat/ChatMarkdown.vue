<script lang="ts">
/** An answer as last drawn whole, its code coloured, by its entry (the chat's own, kept as long as
 * the chat is): a chat's tab drawn again (shown again, a page of older turns) puts it back at once,
 * as it was, rather than drawing it and colouring its code anew, the code first plain and coloured a
 * moment later (measured 29 Nov). Only for the same words, theme and language; one with a diagram
 * is drawn again each time. */
const finished = new WeakMap<object, { text: string; dark: boolean; language: string; nodes: DocumentFragment }>();

/** The renderer, loaded once for all the answers. Each answer kept its own, so each answer of a view
 * shown again waited for the load anew and was drawn after the view had been put back where it was
 * left: put back on a page without its answers' height, the view stood a frame in the wrong place
 * (the user's word, 15 Dec: "proje sekmeleri arası geçişte titreme"). */
let lib: typeof import("../../lib/markdownPreview") | null = null;
</script>

<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, ref, toRaw, watch } from "vue";

import { atStreamBeat, leaveStreamBeat } from "../../lib/chat/streamClock";
import { BOLD, highlight, ITALIC } from "../../lib/highlight";
import { language, t } from "../../lib/i18n";
import { languageOf } from "../../lib/languages";
import type { AlertTitles } from "../../lib/markdownPreview";
import { api } from "../../lib/store";
import { resolvedTheme } from "../../lib/theme";

/**
 * Claude's words, drawn as Markdown by the Files window's renderer (lib/markdownPreview: DOMPurify,
 * links and pictures held back), its code coloured as the code view colours it, at the terminal
 * panel's size. A link opens only when clicked: a web address in the browser, a file of the
 * project in the editor (at its line, `file.ts:12` or `#L12`). While the words stream in, the
 * block being written is drawn again a few times a second, not at every word, and the blocks
 * before it stay as drawn.
 */
/* A streaming answer is given as its entry, not as its text: the text is read here alone, so each
   word that comes draws nothing of the turn around it again. */
const props = defineProps<{ text?: string; streaming?: boolean; entry?: { text: string; streaming: boolean }; project: string }>();
const text = (): string => (props.entry ? props.entry.text : (props.text ?? ""));
const streaming = computed(() => (props.entry ? props.entry.streaming : !!props.streaming));

const root = ref<HTMLElement | null>(null);
let run = 0;

/** While the words stream in, only the block being written is drawn again: the text before it is
 * settled (`lib.streamCut`), its nodes stay as they are. `settled` is that text, `kept` how many
 * of the box's first nodes draw it, `tail` the rest's markup as last drawn (null: none stands),
 * `lined` where the text's last whole line ended when the cut was last looked for. `whole`: this
 * text can't be cut (a later line may change an earlier one), so all of it is drawn each time. */
let settled = "";
let kept = 0;
let tail: string | null = null;
let lined = -1;
let whole = false;

function forget(): void {
  settled = "";
  kept = 0;
  tail = null;
  lined = -1;
}

/** `source` drawn, as nodes not yet in the page. */
function drawn(source: string, titles: AlertTitles): { html: string; nodes: DocumentFragment } {
  const html = lib!.renderMarkdown(source, titles);
  const template = document.createElement("template");
  template.innerHTML = html;
  for (const img of template.content.querySelectorAll<HTMLImageElement>("img[data-src]")) {
    // Claude's pictures are never loaded: named, as a web picture is in the Files window.
    const note = document.createElement("span");
    note.className = "md-picture-off";
    note.textContent = img.getAttribute("alt") || img.dataset.src || "";
    img.replaceWith(note);
  }
  addCopy(template.content);
  return { html, nodes: template.content };
}

function trim(box: HTMLElement, count: number): void {
  while (box.childNodes.length > count) box.lastChild!.remove();
}

/** The streaming text: what settled since the last time is added after the settled nodes, and the
 * block being written drawn again after them. A slice past the text's start begins with an empty
 * line, so that a rule (`---`) at its head is never read as front matter. */
function stream(box: HTMLElement, text: string, titles: AlertTitles): void {
  if (!text.startsWith(settled)) {
    forget();
    whole = false;
  }
  const end = text.lastIndexOf("\n");
  if (!whole && end !== lined) {
    lined = end;
    const pad = settled ? 1 : 0;
    const rest = (pad ? "\n" : "") + text.slice(settled.length);
    const cut = lib!.streamCut(rest, titles);
    if (cut < 0) {
      whole = true;
      forget();
    } else if (cut > pad) {
      trim(box, kept);
      box.append(drawn(rest.slice(0, cut), titles).nodes);
      kept = box.childNodes.length;
      settled = text.slice(0, settled.length + cut - pad);
      tail = null;
    }
  }
  const next = drawn((settled ? "\n" : "") + text.slice(settled.length), titles);
  if (next.html === tail && box.childNodes.length >= kept) return;
  tail = next.html;
  trim(box, kept);
  box.append(next.nodes);
}

async function render(): Promise<void> {
  const mine = ++run;
  lib ??= await import("../../lib/markdownPreview");
  if (!root.value) await nextTick();
  const box = root.value;
  if (mine !== run || !box) return;
  const titles: AlertTitles = {
    note: t("files.md.note"),
    tip: t("files.md.tip"),
    important: t("files.md.important"),
    warning: t("files.md.warning"),
    caution: t("files.md.caution"),
  };
  if (streaming.value) return stream(box, text(), titles);
  forget();
  whole = false;
  const dark = resolvedTheme.value === "dark";
  const words = text();
  const lang = language.value;
  const entry = props.entry ? toRaw(props.entry) : null;
  const was = entry ? finished.get(entry) : undefined;
  if (was && was.text === words && was.dark === dark && was.language === lang) {
    box.replaceChildren(was.nodes.cloneNode(true));
    return;
  }
  box.replaceChildren(drawn(words, titles).nodes);
  void colourCode(box, dark, mine).then((done) => {
    if (!done || !entry || mine !== run || box.querySelector(".md-diagram")) return;
    const nodes = document.createDocumentFragment();
    for (const node of box.childNodes) nodes.append(node.cloneNode(true));
    finished.set(entry, { text: words, dark, language: lang, nodes });
  });
  void lib.drawDiagrams(box, dark, t("files.md.diagramFailed"), t("files.md.diagramsCapped", { count: lib.DIAGRAMS }));
}

/** While the words stream in they are drawn at the beat every streaming answer shares
 * (lib/chat/streamClock), a few times a second. */
const draw = (): void => void render();
function schedule(): void {
  if (streaming.value) return atStreamBeat(draw);
  leaveStreamBeat(draw);
  void render();
}

watch(text, schedule, { immediate: true });
watch([streaming, () => resolvedTheme.value, language], () => {
  leaveStreamBeat(draw);
  // The alerts' titles are the language's: what settled is drawn again.
  forget();
  void render();
});
onBeforeUnmount(() => {
  run++;
  leaveStreamBeat(draw);
});

const COPY_SVG =
  '<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="8.5" y="8.5" width="11" height="11" rx="2"/><path d="M15.5 8.5V6.5a2 2 0 0 0-2-2h-7a2 2 0 0 0-2 2v7a2 2 0 0 0 2 2h2"/></svg>';

/** A copy button on each block of code, shown while the pointer is over it. */
function addCopy(box: ParentNode): void {
  for (const pre of box.querySelectorAll<HTMLElement>("pre.md-code")) {
    if (pre.querySelector(".md-copy") || pre.closest(".md-diagram")) continue;
    const button = document.createElement("button");
    button.type = "button";
    button.className = "md-copy";
    button.title = t("chat.copyCode");
    button.setAttribute("aria-label", t("chat.copyCode"));
    button.dataset.nofind = "";
    button.innerHTML = COPY_SVG;
    pre.append(button);
  }
}

/** True once every block is coloured for this drawing (`mine`), false when a newer one took over. */
async function colourCode(box: HTMLElement, dark: boolean, mine: number): Promise<boolean> {
  for (const pre of box.querySelectorAll<HTMLElement>("pre.md-code[data-lang]")) {
    const code = pre.querySelector("code");
    if (!code || pre.closest(".md-diagram")) continue;
    const text = (code.textContent ?? "").replace(/\n$/, "");
    const asked = pre.dataset.lang!;
    let result = await highlight(text, asked, dark);
    const named = languageOf(`x.${asked}`);
    if (!result.lines && named && named !== asked) result = await highlight(text, named, dark);
    if (mine !== run) return false;
    if (!result.lines) continue;
    const lines = text.split("\n");
    const out = document.createDocumentFragment();
    result.lines.forEach((tokens, i) => {
      const line = lines[i] ?? "";
      let at = 0;
      for (let k = 0; k < tokens.length; k += 3) {
        const span = document.createElement("span");
        span.textContent = line.slice(at, at + tokens[k]);
        at += tokens[k];
        const colour = result.palette[tokens[k + 1]];
        if (colour) span.style.color = colour;
        if (tokens[k + 2] & ITALIC) span.style.fontStyle = "italic";
        if (tokens[k + 2] & BOLD) span.style.fontWeight = "600";
        out.append(span);
      }
      if (at < line.length) out.append(line.slice(at));
      if (i < lines.length - 1) out.append("\n");
    });
    code.replaceChildren(out);
  }
  return mine === run;
}

/** A link's address: the web's in the browser; else a file of the project, in the editor. */
function follow(href: string): void {
  if (/^(https?|mailto):/i.test(href)) {
    void api.openUrl(href).catch(() => undefined);
    return;
  }
  // Another scheme's address (`ftp://…`, `javascript:`…) opens nothing; `package.json:12`,
  // `main.rs:10` and `C:/…` are files.
  if (/^[a-z][a-z0-9+.-]+:\/\//i.test(href) || /^(javascript|vbscript|data|blob|about|file|tel|sms|urn|news|magnet):/i.test(href) || href.startsWith("#")) return;
  let file = href;
  let line = 1;
  const anchor = /#L(\d+)/.exec(file);
  if (anchor) line = Number(anchor[1]);
  file = file.replace(/[#?].*$/, "");
  const suffix = /:(\d+)(?::\d+)?$/.exec(file);
  if (suffix) {
    line = Number(suffix[1]);
    file = file.slice(0, suffix.index);
  }
  try {
    file = decodeURIComponent(file);
  } catch {
    // As written.
  }
  // Claude runs in the project's own folder: its paths are from there.
  if (file) void api.openReference(props.project, file, line, null, true).catch(() => false);
}

function onClick(event: MouseEvent): void {
  const target = event.target as HTMLElement;
  if (target.closest("a, area, [href]")) event.preventDefault();
  const copy = target.closest<HTMLElement>(".md-copy");
  if (copy) {
    const text = copy.closest("pre")?.querySelector("code")?.textContent ?? "";
    void api.copyText(text.replace(/\n$/, "")).catch(() => undefined);
    copy.classList.add("done");
    setTimeout(() => copy.classList.remove("done"), 1200);
    return;
  }
  const link = target.closest<HTMLElement>("[data-href]");
  if (link && root.value?.contains(link)) {
    event.preventDefault();
    follow(link.dataset.href!);
  }
}

function onKey(event: KeyboardEvent): void {
  const link = (event.target as HTMLElement).closest<HTMLElement>("[data-href]");
  if (event.key === "Enter" && link) {
    event.preventDefault();
    follow(link.dataset.href!);
  }
}
</script>

<template>
  <!-- Its nodes are put in by `render`: cleaned in lib/markdownPreview (DOMPurify), and the app's
       CSP runs no script of them. -->
  <div ref="root" :class="['chat-md', { streaming }]" data-find @click="onClick" @keydown="onKey"></div>
</template>

<!-- Claude's markup: not scoped (nodes of its own), every rule under `.chat-md`. -->
<style>
/* No paint containment: WebKit kept such a box's drawing at its old size while the streamed words
   grew it, so its new lines stayed blank until a scroll repainted them (the user's word, 17 Nov:
   "ekranda son yazılar gözükmüyor, scroll yapınca kendine geliyor"). */
.chat-md {
  position: relative;
  font-size: 13.5px;
  line-height: 1.6;
  color: var(--text);
  overflow-wrap: break-word;
}

.chat-md > :first-child {
  margin-top: 0;
}

.chat-md > :last-child {
  margin-bottom: 0;
}

.chat-md h1,
.chat-md h2,
.chat-md h3,
.chat-md h4,
.chat-md h5,
.chat-md h6 {
  margin: 1.2em 0 0.5em;
  font-weight: 600;
  line-height: 1.3;
  color: var(--text-strong);
}

.chat-md h1 {
  font-size: 1.3em;
}

.chat-md h2 {
  font-size: 1.18em;
}

.chat-md h3 {
  font-size: 1.06em;
}

.chat-md h4,
.chat-md h5,
.chat-md h6 {
  font-size: 1em;
}

.chat-md p,
.chat-md ul,
.chat-md ol,
.chat-md blockquote,
.chat-md table,
.chat-md pre,
.chat-md details,
.chat-md .md-diagram,
.chat-md .markdown-alert {
  margin: 0 0 0.8em;
}

.chat-md ul,
.chat-md ol {
  padding-left: 1.6em;
}

.chat-md li + li {
  margin-top: 0.2em;
}

.chat-md li > ul,
.chat-md li > ol,
.chat-md li > p {
  margin: 0.2em 0 0;
}

.chat-md .task-list-item {
  list-style: none;
}

.chat-md .task-list-item .md-check {
  display: inline-block;
  width: 12px;
  height: 12px;
  margin: 0 0.45em 0 -1.4em;
  border: 1px solid var(--line-strong);
  border-radius: 3px;
  vertical-align: -1px;
}

.chat-md .task-list-item .md-check.done {
  border-color: var(--run);
  background: var(--run);
}

.chat-md [data-href] {
  color: var(--text-link);
  text-decoration: none;
  cursor: pointer;
}

.chat-md [data-href]:hover {
  text-decoration: underline;
  text-underline-offset: 2px;
}

.chat-md strong {
  font-weight: 600;
  color: var(--text-strong);
}

.chat-md hr {
  height: 1px;
  margin: 1.2em 0;
  border: 0;
  background: var(--line-soft);
}

.chat-md blockquote {
  padding: 0 0.9em;
  border-left: 3px solid var(--line-strong);
  color: var(--text-soft);
}

.chat-md code {
  padding: 0.1em 0.38em;
  border-radius: 5px;
  background: var(--bg-tag);
  font-family: var(--font-mono);
  font-size: 12px;
}

.chat-md pre {
  position: relative;
  overflow: auto;
  padding: 10px 12px;
  border-radius: 8px;
  /* The code's own ground (lib/codeThemes), the one its colours read on at 4.5:1 at least. */
  background: #080a0e;
  box-shadow: inset 0 0 0 1px var(--line-soft);
  line-height: 1.5;
}

:root[data-theme="light"] .chat-md pre {
  background: #fbfbfc;
}

/* The terminal panel's size for code (lib/terminals: 12px). */
.chat-md pre code {
  padding: 0;
  background: none;
  font-size: 12px;
  white-space: pre;
}

/* A block of code scrolls inside its frame, not the frame itself: its copy button stays at the
   frame's corner while the lines move under it. */
.chat-md pre.md-code {
  overflow: hidden;
  padding: 0;
}

.chat-md pre.md-code > code {
  display: block;
  overflow: auto;
  padding: 10px 12px;
}

/* Chrome, not words: never taken into a selection of the answer around it. */
.chat-md .md-copy,
.chat-md .md-copy * {
  -webkit-user-select: none;
  user-select: none;
}

.chat-md .md-copy {
  position: absolute;
  top: 6px;
  right: 6px;
  display: flex;
  align-items: center;
  justify-content: center;
  width: 24px;
  height: 24px;
  padding: 0;
  border: 0;
  border-radius: 6px;
  background: var(--bg-control);
  color: var(--text-muted);
  opacity: 0;
  transition: opacity 0.12s;
}

.chat-md pre:hover .md-copy,
.chat-md .md-copy:focus-visible,
.chat-md .md-copy.done {
  opacity: 1;
}

.chat-md .md-copy:hover {
  background: var(--bg-control-hover);
  color: var(--text);
}

/* Over the code on the night's ground: the button's see-through fill laid on the code's own, so the
   lines under it don't show through. */
:root:is([data-surface="main"], [data-surface="terminals"])[data-theme="dark"] .chat-md .md-copy {
  background: linear-gradient(var(--bg-control), var(--bg-control)), var(--bg-log);
}

:root:is([data-surface="main"], [data-surface="terminals"])[data-theme="dark"] .chat-md .md-copy:hover {
  background: linear-gradient(var(--bg-control-hover), var(--bg-control-hover)), var(--bg-log);
}

.chat-md .md-copy.done {
  color: var(--run-text);
}

.chat-md table {
  display: block;
  width: max-content;
  max-width: 100%;
  overflow: auto;
  border-collapse: collapse;
  font-size: 12.5px;
}

.chat-md th,
.chat-md td {
  padding: 5px 10px;
  border: 1px solid var(--line-soft);
}

.chat-md th {
  font-weight: 600;
  background: var(--bg-code-head);
  color: var(--text-strong);
}

.chat-md .md-picture-off {
  display: inline-flex;
  padding: 1px 7px;
  border-radius: 5px;
  background: var(--bg-tag);
  font-size: 12px;
  color: var(--text-subtle);
}

.chat-md .markdown-alert {
  padding: 6px 12px;
  border-left: 3px solid var(--line-strong);
}

.chat-md .markdown-alert-title {
  font-weight: 600;
}

.chat-md .footnotes {
  font-size: 0.88em;
  color: var(--text-soft);
}

/* ---- the HUD kit (lib/hud: `h-gl` on the root) ----
   Square, as the kit's: a block of code on its own ground with a hairline, inline code and the tags
   with a hairline instead of a ground. */
:root.h-gl .chat-md :is(pre, .md-copy, .task-list-item .md-check) {
  border-radius: 0;
}

:root.h-gl .chat-md pre {
  box-shadow: inset 0 0 0 1px var(--line);
}

:root.h-gl .chat-md :is(code, .md-picture-off) {
  border-radius: 0;
  background: transparent;
  box-shadow: inset 0 0 0 1px var(--line);
}

:root.h-gl .chat-md pre code {
  box-shadow: none;
}
</style>
