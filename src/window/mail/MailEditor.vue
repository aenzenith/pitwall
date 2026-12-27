<script setup lang="ts">
// The composer's text, written as in a mail app (the user's pick, 10 Dec: "Gerçek WYSIWYG"): bold
// is bold and a list a list as it is typed, no mark of Markdown in sight, while the composer keeps
// Markdown underneath (lib/mailMarkdown), which goes out as it went before: its plain part as
// written, its HTML part made by the core. The marks are those Markdown carries (bold, italic,
// strikethrough, a link, the two lists, a quote, code), from the bar above the text or their keys;
// a paste brings its words and those marks alone. What is typed lives in the page's memory, as the
// composer's other fields do.
import { nextTick, onBeforeUnmount, onMounted, reactive, ref, watch } from "vue";

import Icon from "../../components/Icon.vue";
import { t } from "../../lib/i18n";
import { editorHtml, pastedHtml, plainHtml, toMarkdown } from "../../lib/mailMarkdown";
import { composing, isMac } from "../../lib/platform";

const props = withDefaults(
  defineProps<{
    modelValue: string;
    placeholder: string;
    label: string;
    /** Its bar of marks shows (Google Chat's box shows it on its "Aa" button). */
    bar?: boolean;
    /** A line of its own ground's (Google Chat's box): no field around it, one line tall when empty. */
    slim?: boolean;
    /** Draws the text it is given, where it holds more than Markdown (Google Chat's own tags). */
    drawn?: (markdown: string) => string;
    /** Hears a key first; true: it was its own. */
    heard?: (event: KeyboardEvent) => boolean;
  }>(),
  { bar: true, slim: false, drawn: undefined, heard: undefined },
);
const emit = defineEmits<{ "update:modelValue": [markdown: string]; files: [files: File[]]; caret: [] }>();

type Tool = "bold" | "italic" | "strike" | "link" | "bullets" | "numbers" | "quote" | "code";

const TOOLS: { id: Tool; icon: "bold" | "italic" | "strike" | "link" | "list" | "list-ordered" | "quote" | "code"; label: `mail.editor.${Tool}`; key: string; shift: boolean; code: string }[] = [
  { id: "bold", icon: "bold", label: "mail.editor.bold", key: "B", shift: false, code: "KeyB" },
  { id: "italic", icon: "italic", label: "mail.editor.italic", key: "I", shift: false, code: "KeyI" },
  { id: "strike", icon: "strike", label: "mail.editor.strike", key: "X", shift: true, code: "KeyX" },
  { id: "link", icon: "link", label: "mail.editor.link", key: "K", shift: false, code: "KeyK" },
  { id: "bullets", icon: "list", label: "mail.editor.bullets", key: "8", shift: true, code: "Digit8" },
  { id: "numbers", icon: "list-ordered", label: "mail.editor.numbers", key: "7", shift: true, code: "Digit7" },
  { id: "quote", icon: "quote", label: "mail.editor.quote", key: "9", shift: true, code: "Digit9" },
  { id: "code", icon: "code", label: "mail.editor.code", key: "E", shift: false, code: "KeyE" },
];

function keysOf(tool: (typeof TOOLS)[number]): string {
  if (isMac) return `${tool.shift ? "⇧" : ""}⌘${tool.key}`;
  return `Ctrl+${tool.shift ? "Shift+" : ""}${tool.key}`;
}

const box = ref<HTMLElement | null>(null);
/** The Markdown the page shows: one the composer is given otherwise (an agent's draft, Clear) is
 * drawn anew, the page's own words are not. */
let shown = props.modelValue;
const empty = ref(!props.modelValue.trim());
const on = reactive<Record<Tool, boolean>>({ bold: false, italic: false, strike: false, link: false, bullets: false, numbers: false, quote: false, code: false });

function draw(markdown: string): void {
  if (!box.value) return;
  box.value.innerHTML = (props.drawn ?? editorHtml)(markdown);
  shown = markdown;
  empty.value = !markdown.trim();
}

/** What WebKit writes into the page's elements to keep a look (a font, a colour, a size from an
 * insert or a paste) goes: only what Markdown carries stays, and the next words typed take no look
 * of their own. Nothing is moved, so the caret stays where it is. */
function plain(page: HTMLElement): void {
  for (const element of page.querySelectorAll<HTMLElement>("[style]")) {
    for (const name of [...element.style]) {
      if (!/^(font-weight|font-style|text-decoration|text-decoration-line)$/.test(name)) element.style.removeProperty(name);
    }
    if (!element.style.length) element.removeAttribute("style");
  }
}

/** The page changed under the user's hand: its Markdown goes to the composer. */
function changed(): void {
  if (!box.value) return;
  plain(box.value);
  const markdown = toMarkdown(box.value);
  empty.value = !markdown && !box.value.querySelector("ul, ol, blockquote, pre, hr, .md-raw");
  if (markdown !== shown) {
    shown = markdown;
    emit("update:modelValue", markdown);
  }
  stateNow();
}

watch(
  () => props.modelValue,
  (value) => {
    if (value !== shown) draw(value);
  },
);

/* ---------- where the caret is ---------- */

function inBox(node: Node | null): boolean {
  return !!node && !!box.value && box.value.contains(node);
}

function closest(node: Node | null, selector: string): HTMLElement | null {
  const element = node instanceof HTMLElement ? node : (node?.parentElement ?? null);
  const found = element?.closest<HTMLElement>(selector) ?? null;
  return found && inBox(found) && found !== box.value ? found : null;
}

function stateNow(): void {
  const selection = document.getSelection();
  if (!selection || !inBox(selection.anchorNode)) return;
  const anchor = selection.anchorNode;
  emit("caret");
  on.bold = document.queryCommandState("bold");
  on.italic = document.queryCommandState("italic");
  on.strike = document.queryCommandState("strikeThrough");
  on.bullets = !!closest(anchor, "ul");
  on.numbers = !!closest(anchor, "ol") && !on.bullets;
  on.quote = !!closest(anchor, "blockquote");
  on.code = !!closest(anchor, "code, pre");
  on.link = !!closest(anchor, "a");
}

/* ---------- the marks ---------- */

function exec(command: string, value?: string): void {
  document.execCommand(command, false, value);
}

function escapeHtml(text: string): string {
  return text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
}


/** An element of the page taken whole into the selection, so that what replaces it goes into the
 * editor's own undo. */
function selectNode(node: Node): void {
  const range = document.createRange();
  range.selectNode(node);
  const selection = document.getSelection();
  selection?.removeAllRanges();
  selection?.addRange(range);
}

function linesHtml(element: HTMLElement): string {
  const text = element.innerText.replace(/\n$/, "");
  return plainHtml(text);
}

function toggleQuote(): void {
  const quote = closest(document.getSelection()?.anchorNode ?? null, "blockquote");
  if (!quote) {
    exec("formatBlock", "blockquote");
    return;
  }
  // A line WebKit quoted is a quote of its own: it becomes a line again.
  if (!quote.querySelector("div, p, ul, ol, pre, blockquote")) {
    exec("formatBlock", "div");
    return;
  }
  const inner = quote.innerHTML;
  selectNode(quote);
  exec("insertHTML", inner);
}

/** The caret right after an element, on a new empty line. */
function lineAfter(element: HTMLElement): void {
  const line = document.createElement("div");
  line.append(document.createElement("br"));
  element.after(line);
  const range = document.createRange();
  range.setStart(line, 0);
  range.collapse(true);
  const selection = document.getSelection();
  selection?.removeAllRanges();
  selection?.addRange(range);
}

/** Return on an empty line of a quote leaves the quote, as in a mail app; on an empty last line of
 * a code block, the block. */
function leaveBlock(event: KeyboardEvent): boolean {
  const selection = document.getSelection();
  if (!selection?.isCollapsed) return false;
  const anchor = selection.anchorNode;
  const pre = closest(anchor, "pre");
  if (pre) {
    const text = pre.textContent ?? "";
    if (!text.endsWith("\n") || !text.slice(0, -1).length) return false;
    const end = document.createRange();
    end.selectNodeContents(pre);
    end.setStart(selection.anchorNode as Node, selection.anchorOffset);
    if (end.toString().replace(/\n$/, "") !== "") return false;
    event.preventDefault();
    pre.normalize();
    const last = pre.lastChild;
    if (last?.nodeType === Node.TEXT_NODE) last.textContent = (last.textContent ?? "").replace(/\n$/, "");
    else last?.remove();
    lineAfter(pre);
    return true;
  }
  const quote = closest(anchor, "blockquote");
  if (!quote) return false;
  const line = closest(anchor, "div, p") ?? quote;
  if (line.textContent?.trim() || line.querySelector(".md-raw")) return false;
  event.preventDefault();
  if (line === quote) {
    exec("formatBlock", "div");
  } else {
    line.remove();
    lineAfter(quote);
  }
  return true;
}

/** Code in a line is set by hand: WebKit's `insertHTML` turns a `<code>` into a styled span. */
function toggleCode(): void {
  const selection = document.getSelection();
  if (!selection || !selection.rangeCount) return;
  const anchor = selection.anchorNode;
  const span = closest(anchor, "code");
  const block = closest(anchor, "pre");
  if (block) {
    selectNode(block);
    exec("insertHTML", linesHtml(block));
  } else if (span) {
    const words = document.createTextNode(span.textContent ?? "");
    span.replaceWith(words);
    const range = document.createRange();
    range.selectNodeContents(words);
    selection.removeAllRanges();
    selection.addRange(range);
  } else if (selection.isCollapsed || selection.toString().includes("\n")) {
    exec("formatBlock", "pre");
  } else {
    const range = selection.getRangeAt(0);
    const code = document.createElement("code");
    code.textContent = range.toString();
    range.deleteContents();
    range.insertNode(code);
    const after = document.createRange();
    after.setStartAfter(code);
    after.collapse(true);
    selection.removeAllRanges();
    selection.addRange(after);
  }
}

function run(tool: Tool): void {
  box.value?.focus();
  switch (tool) {
    case "bold":
      exec("bold");
      break;
    case "italic":
      exec("italic");
      break;
    case "strike":
      exec("strikeThrough");
      break;
    case "bullets":
      exec("insertUnorderedList");
      break;
    case "numbers":
      exec("insertOrderedList");
      break;
    case "quote":
      toggleQuote();
      break;
    case "code":
      toggleCode();
      break;
    case "link":
      openLink();
      return;
  }
  changed();
}

/* ---------- a link: its address asked for under the bar ---------- */

const linking = ref<{ href: string; bad: boolean; had: boolean } | null>(null);
const linkInput = ref<HTMLInputElement | null>(null);
let kept: Range | null = null;

function keepSelection(): void {
  const selection = document.getSelection();
  kept = selection && selection.rangeCount && inBox(selection.anchorNode) ? selection.getRangeAt(0).cloneRange() : null;
}

function giveSelection(): void {
  box.value?.focus();
  if (!kept) return;
  const selection = document.getSelection();
  selection?.removeAllRanges();
  selection?.addRange(kept);
}

function openLink(): void {
  keepSelection();
  const anchor = closest(kept?.startContainer ?? null, "a");
  const words = kept?.toString().trim() ?? "";
  const href = anchor?.getAttribute("href") ?? (/^(https?:\/\/|mailto:)\S+$/i.test(words) ? words : "");
  linking.value = { href: href.replace(/^mailto:/i, ""), bad: false, had: !!anchor };
  void nextTick(() => {
    linkInput.value?.focus();
    linkInput.value?.select();
  });
}

/** What was typed as a link's address, as it goes: a web address, or a mail address as `mailto:`. */
function address(typed: string): string | null {
  const value = typed.trim();
  if (/^(https?:\/\/|mailto:)\S+$/i.test(value)) return value;
  if (/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(value)) return `mailto:${value}`;
  if (/^[^\s@/]+\.[a-z]{2,}(\/\S*)?$/i.test(value)) return `https://${value}`;
  return null;
}

function applyLink(): void {
  if (!linking.value) return;
  const href = address(linking.value.href);
  if (!href) {
    linking.value.bad = true;
    return;
  }
  linking.value = null;
  giveSelection();
  const anchor = closest(kept?.startContainer ?? null, "a");
  if (anchor) {
    selectNode(anchor);
    exec("createLink", href);
  } else if (!kept || kept.collapsed) {
    const words = href.replace(/^mailto:/i, "");
    exec("insertHTML", `<a href="${escapeHtml(href)}">${escapeHtml(words)}</a>`);
  } else {
    exec("createLink", href);
  }
  changed();
}

function removeLink(): void {
  linking.value = null;
  giveSelection();
  const anchor = closest(kept?.startContainer ?? null, "a");
  if (anchor) {
    selectNode(anchor);
    exec("unlink");
  }
  changed();
}

function leaveLink(): void {
  linking.value = null;
  giveSelection();
}

function linkKey(event: KeyboardEvent): void {
  if (composing(event)) return;
  if (event.key === "Enter") {
    event.preventDefault();
    applyLink();
  } else if (event.key === "Escape") {
    // The link's row closes, the composer stays.
    event.preventDefault();
    event.stopPropagation();
    leaveLink();
  }
}

/* ---------- keys, a paste, a drop ---------- */

function keydown(event: KeyboardEvent): void {
  if (composing(event)) return;
  if (props.heard?.(event)) return;
  const mod = isMac ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey;
  if (mod && !event.altKey) {
    const tool = TOOLS.find((each) => each.code === event.code && each.shift === event.shiftKey);
    // Underline is no mark a mail of Markdown carries: WebKit's own ⌘U does nothing here.
    if (tool || (event.code === "KeyU" && !event.shiftKey)) {
      event.preventDefault();
      event.stopPropagation();
      if (tool) run(tool.id);
      return;
    }
  }
  // In the slim box Return is the message's: ⇧Return does what Return does here.
  if (event.key === "Enter" && event.shiftKey === props.slim && !mod && !event.altKey) {
    if (leaveBlock(event)) {
      changed();
      return;
    }
    if (props.slim) {
      event.preventDefault();
      exec("insertParagraph");
      changed();
      return;
    }
  }
  // Tab in a list moves its item in or out; elsewhere it leaves the text, as in any field.
  if (event.key === "Tab" && !mod && !event.altKey && !event.metaKey && !event.ctrlKey) {
    const anchor = document.getSelection()?.anchorNode ?? null;
    if (closest(anchor, "li")) {
      event.preventDefault();
      exec(event.shiftKey ? "outdent" : "indent");
      changed();
    }
  }
}

function insertPasted(data: DataTransfer | null): boolean {
  if (!data) return false;
  const html = data.getData("text/html");
  const text = data.getData("text/plain");
  if (html.trim()) {
    const pasted = pastedHtml(html);
    if (pasted.html) exec("insertHTML", pasted.html);
  } else if (text) {
    if (text.includes("\n")) exec("insertHTML", plainHtml(text));
    else exec("insertText", text);
  } else {
    return false;
  }
  changed();
  return true;
}

function paste(event: ClipboardEvent): void {
  event.preventDefault();
  const files = [...(event.clipboardData?.files ?? [])];
  // A copied picture comes with its HTML beside it: the picture is what was copied.
  if (props.slim && files.length && !event.clipboardData?.getData("text/plain").trim()) emit("files", files);
  else insertPasted(event.clipboardData);
}

function drop(event: DragEvent): void {
  // A drag within the text moves its words as WebKit moves them; one from elsewhere comes in as a
  // paste does, at the place it was let go.
  if (event.dataTransfer?.types.includes("Files")) {
    event.preventDefault();
    if (props.slim) emit("files", [...event.dataTransfer.files]);
    return;
  }
  if (draggingInside) return;
  event.preventDefault();
  const at = document.caretRangeFromPoint?.(event.clientX, event.clientY);
  if (at) {
    const selection = document.getSelection();
    selection?.removeAllRanges();
    selection?.addRange(at);
  }
  insertPasted(event.dataTransfer);
}

let draggingInside = false;

function dragStart(): void {
  draggingInside = true;
}

function dragEnd(): void {
  draggingInside = false;
}

/** A click on a link puts the caret in it: no window leaves Pitwall's page for it. */
function click(event: MouseEvent): void {
  if ((event.target as HTMLElement | null)?.closest("a")) event.preventDefault();
}

/** The words before the caret in its own run of text: what `@` and `:` are typed into. */
function before(): string {
  const selection = document.getSelection();
  const node = selection?.isCollapsed ? selection.anchorNode : null;
  if (!node || !inBox(node) || node.nodeType !== Node.TEXT_NODE || closest(node, "code, pre")) return "";
  return (node.textContent ?? "").slice(0, selection?.anchorOffset ?? 0);
}

/** HTML of the app's own making (a chip, an emoji) at the caret, in place of the `cut` letters
 * before it. */
function insert(html: string, cut = 0): void {
  box.value?.focus();
  const selection = document.getSelection();
  if (!selection || !inBox(selection.anchorNode)) {
    if (kept && inBox(kept.startContainer)) giveSelection();
  }
  for (let at = 0; at < cut; at += 1) selection?.modify("extend", "backward", "character");
  const range = selection?.rangeCount ? selection.getRangeAt(0) : null;
  if (!range || !inBox(range.startContainer)) return;
  range.deleteContents();
  const holder = document.createElement("template");
  holder.innerHTML = html;
  const last = holder.content.lastChild;
  // An empty line's own `<br>` would stand after what comes in.
  const line = range.startContainer instanceof HTMLElement && inBox(range.startContainer) ? range.startContainer : null;
  if (line && line.childNodes.length === 1 && line.firstChild?.nodeName === "BR") line.replaceChildren();
  range.insertNode(holder.content);
  if (last) {
    const after = document.createRange();
    if (last.nodeType === Node.TEXT_NODE) after.setStart(last, last.textContent?.length ?? 0);
    else after.setStartAfter(last);
    after.collapse(true);
    selection?.removeAllRanges();
    selection?.addRange(after);
  }
  changed();
}

defineExpose({
  before,
  insert,
  keep: keepSelection,
  el: box,
  focus(): void {
    if (!box.value) return;
    box.value.focus();
    // The caret at the end of what is there.
    const range = document.createRange();
    range.selectNodeContents(box.value);
    range.collapse(false);
    const selection = document.getSelection();
    selection?.removeAllRanges();
    selection?.addRange(range);
  },
});

onMounted(() => {
  draw(props.modelValue);
  document.addEventListener("selectionchange", stateNow);
});

onBeforeUnmount(() => {
  document.removeEventListener("selectionchange", stateNow);
});
</script>

<template>
  <div class="med">
    <div v-if="bar" class="tools" role="toolbar" :aria-label="t('mail.editor.format')">
      <template v-for="(tool, at) in TOOLS" :key="tool.id">
        <i v-if="at === 3" class="sep" data-h="rule" aria-hidden="true"></i>
        <button
          type="button"
          class="tb"
          :class="{ on: on[tool.id] || (tool.id === 'link' && !!linking) }"
          data-h="btn"
          data-quiet
          data-sel
          :aria-pressed="on[tool.id] || (tool.id === 'link' && !!linking)"
          :aria-label="t(tool.label)"
          :title="`${t(tool.label)} ${keysOf(tool)}`"
          @mousedown.prevent
          @click="run(tool.id)"
        >
          <Icon :name="tool.icon" :size="15" />
        </button>
      </template>
    </div>

    <div v-if="linking" class="lrow">
      <Icon name="link" :size="13" />
      <span class="lfld" data-h="field">
        <input
          ref="linkInput"
          v-model="linking.href"
          type="text"
          spellcheck="false"
          autocomplete="off"
          :placeholder="t('mail.editor.linkPlaceholder')"
          :aria-label="t('mail.editor.linkAddress')"
          :aria-invalid="linking.bad || undefined"
          @input="linking && (linking.bad = false)"
          @keydown="linkKey"
        />
      </span>
      <button v-if="linking.had" type="button" class="sb" data-h="btn" data-cut="3" @click="removeLink">{{ t("mail.editor.linkRemove") }}</button>
      <button type="button" class="sb" data-h="btn" data-cut="3" data-primary @click="applyLink">{{ t("mail.editor.linkApply") }}</button>
    </div>
    <p v-if="linking?.bad" class="lbad" role="alert">{{ t("mail.editor.linkBad") }}</p>

    <div :class="['cbody', { slim }]" :data-h="slim ? undefined : 'field'">
      <div
        ref="box"
        class="page"
        :class="{ empty }"
        contenteditable="true"
        role="textbox"
        aria-multiline="true"
        spellcheck="true"
        :aria-label="label"
        :data-placeholder="placeholder"
        @input="changed"
        @keydown="keydown"
        @keyup="stateNow"
        @paste="paste"
        @drop="drop"
        @dragstart="dragStart"
        @dragend="dragEnd"
        @click="click"
      ></div>
    </div>
  </div>
</template>

<style scoped src="./reset.css"></style>
<style scoped>
.med {
  display: flex;
  flex-direction: column;
  gap: 6px;
}
.tools {
  display: flex;
  align-items: center;
  gap: 2px;
  margin-left: -2px;
}
.tb.on {
  color: var(--lit);
}
.sep {
  width: 1px;
  height: 16px;
  margin: 0 6px;
  flex-shrink: 0;
}
.lrow {
  display: flex;
  align-items: center;
  gap: 8px;
  color: var(--text-faint);
}
.lfld {
  flex: 1;
  min-width: 0;
  display: flex;
  align-items: center;
  min-height: 28px;
  padding: 0 8px;
}
.lfld input {
  flex: 1;
  min-width: 0;
  height: 24px;
  border: 0;
  outline: 0;
  background: transparent;
  color: var(--text);
  font: inherit;
  font-size: 12.5px;
  -webkit-user-select: text;
  user-select: text;
}
.lfld input[aria-invalid="true"] {
  color: var(--bad-text);
}
.lfld input::placeholder {
  color: var(--text-faint);
}
.sb {
  flex-shrink: 0;
  height: 24px;
  padding: 0 9px;
  font-size: 12px;
  color: var(--text-soft);
  cursor: pointer;
}
.sb[data-primary] {
  color: var(--text-strong);
}
.lbad {
  margin: 0;
  font-size: 12px;
  color: var(--bad-text);
}
.cbody {
  height: auto;
  align-items: stretch;
  padding: 10px 12px;
}
.cbody.slim {
  padding: 0;
}
.cbody.slim .page {
  min-height: 21px;
  max-height: 240px;
  overflow: auto;
  font-size: 13.5px;
  line-height: 1.5;
}
/* The text as it goes: a mail's paragraphs, marks, lists, quotes and code, in the app's own type. */
.page {
  position: relative;
  width: 100%;
  min-height: 150px;
  outline: 0;
  color: var(--text);
  font-size: 13.5px;
  line-height: 1.6;
  overflow-wrap: anywhere;
  cursor: text;
  -webkit-user-select: text;
  user-select: text;
}
.page.empty::before {
  content: attr(data-placeholder);
  position: absolute;
  color: var(--text-faint);
  pointer-events: none;
}
.page :deep(div),
.page :deep(p) {
  margin: 0;
}
.page :deep(strong),
.page :deep(b) {
  font-weight: 650;
  color: var(--text-strong);
}
.page :deep(a) {
  color: var(--text-link);
  text-decoration: underline;
  text-decoration-color: rgba(190, 205, 235, 0.35);
  text-underline-offset: 3px;
}
.page :deep(ul),
.page :deep(ol) {
  margin: 4px 0;
  padding-left: 24px;
}
.page :deep(li) {
  margin: 1px 0;
}
.page :deep(blockquote) {
  margin: 6px 0;
  padding: 0 0 0 12px;
  border-left: 2px solid var(--line);
  color: var(--text-muted);
}
.page :deep(code) {
  font-family: var(--font-mono);
  font-size: 12.5px;
  padding: 1px 4px;
  border-radius: 4px;
  background: var(--fill);
}
.page :deep(pre) {
  margin: 6px 0;
  padding: 8px 10px;
  border-radius: 5px;
  background: var(--fill);
  font-family: var(--font-mono);
  font-size: 12.5px;
  line-height: 1.5;
  white-space: pre-wrap;
}
.page :deep(h1),
.page :deep(h2),
.page :deep(h3),
.page :deep(h4),
.page :deep(h5),
.page :deep(h6) {
  margin: 8px 0 4px;
  font-size: 15px;
  font-weight: 650;
  color: var(--text-strong);
}
.page :deep(h1) {
  font-size: 18px;
}
.page :deep(h2) {
  font-size: 16px;
}
.page :deep(hr) {
  border: 0;
  border-top: 1px solid var(--line);
  margin: 10px 0;
}
.page :deep(table) {
  border-collapse: collapse;
  margin: 6px 0;
  font-size: 12.5px;
}
.page :deep(th),
.page :deep(td) {
  border: 1px solid var(--line);
  padding: 3px 8px;
  text-align: left;
}
.page :deep(.md-raw) {
  display: inline-block;
  padding: 0 6px;
  border-radius: 4px;
  background: var(--fill);
  color: var(--text-muted);
  font-size: 12px;
}
</style>
