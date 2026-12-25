<script setup lang="ts">
import { closeSearchPanel, findNext, findPrevious, getSearchQuery, openSearchPanel, replaceAll, replaceNext, SearchQuery, searchPanelOpen, setSearchQuery } from "@codemirror/search";
import { EditorSelection, type Transaction } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, shallowRef, watch } from "vue";

import Icon from "../../components/Icon.vue";
import { DISK, editorKeys, plainText, setGit, setTokens, tokensOf } from "../../lib/codeEditor";
import { keepTab, type FileView, type ProjectFiles, type SearchOptions } from "../../lib/explorer";
import { bufferOf, dirtyFiles, openBuffer, saveAll, saveBuffer, setState, type Buffer } from "../../lib/fileEdit";
import { highlight } from "../../lib/highlight";
import { t } from "../../lib/i18n";
import { languageOf } from "../../lib/languages";
import { composing, isMac } from "../../lib/platform";
import { resolvedTheme } from "../../lib/theme";
import type { GutterMark } from "../../lib/unifiedDiff";

/**
 * A text file written in the window, as VS Code writes one: CodeMirror over the file's buffer
 * (lib/fileEdit), its colours Shiki's (lib/codeEditor), Git's marks in its gutter and a map of the
 * whole on its right. ⌘F's bar finds and replaces, ⌃G goes to a line. One view for every file:
 * a tab shown puts its buffer's state in it, so each keeps its own text, caret and undo history.
 */
/** `view`: the file as read, which a new buffer is made from (null for one the disk no longer
 * holds as text, whose buffer holds the user's changes). */
const props = defineProps<{ files: ProjectFiles; file: string; view: Extract<FileView, { kind: "text" }> | null; palette: string[]; tokens: number[][] | null; gutter: Map<number, GutterMark> }>();
/** `line`: where the caret is (from 1), for "Open in editor"; `text`: the text as it is now, a
 * moment after it was written (the Markdown preview beside it); `top`: the first line in view. */
const emit = defineEmits<{ line: [line: number]; text: [text: string]; top: [line: number] }>();

const LH = 19;
/** Files longer than this aren't coloured: the worker would be kept busy too long. */
const COLOUR_CHARS = 1_000_000;

const host = ref<HTMLElement | null>(null);
let view: EditorView | null = null;
let buffer: Buffer | null = null;
/** The buffer shown, for what follows it (its state replaced outside the view). */
const shownBuffer = shallowRef<Buffer | null>(null);

/* ---------- the view, and the buffer it shows ---------- */

function show(file: string): void {
  if (!view) return;
  // Where the last file's view stood, to come back to.
  if (buffer && buffer.file !== file) buffer.scroll = { top: view.scrollDOM.scrollTop, left: view.scrollDOM.scrollLeft };
  const next = bufferOf(props.files.path, file) ?? (props.view ? openBuffer(props.files.path, file, props.view) : null);
  if (!next) return;
  buffer = next;
  shownBuffer.value = next;
  view.setState(buffer.state);
  // Colours of the text as it was read, when that is what the editor holds; else the worker's.
  if (props.tokens && !buffer.dirty && sameText()) view.dispatch({ effects: setTokens.of({ palette: props.palette, lines: props.tokens }) });
  else colourSoon(0);
  if (!buffer.dirty) view.dispatch({ effects: setGit.of(props.gutter) });
  const place = buffer.scroll;
  cancelAnimationFrame(placeFrame);
  placeFrame = requestAnimationFrame(() => {
    placeFrame = 0;
    if (!view) return;
    view.scrollDOM.scrollTop = place?.top ?? 0;
    view.scrollDOM.scrollLeft = place?.left ?? 0;
    drawMap();
  });
  syncBar();
  tellLine();
}

/** The frame that puts a file's view back where it stood; a line asked for (a search's, ⌃G's)
 * takes its place. */
let placeFrame = 0;
function dropPlace(): void {
  if (!placeFrame) return;
  cancelAnimationFrame(placeFrame);
  placeFrame = 0;
  mapSoon();
}

const sameText = () => !!buffer && !!props.view && buffer.state.doc.toString() === plainText(props.view.text);

function onTransactions(trs: readonly Transaction[], target: EditorView): void {
  target.update(trs);
  if (!buffer) return;
  setState(buffer, target.state);
  const changed = trs.some((tr) => tr.docChanged);
  const typed = trs.some((tr) => tr.docChanged && !tr.isUserEvent(DISK));
  // The first key in the preview tab keeps it, as VS Code's.
  if (typed) buffer.touched = true;
  if (typed && props.files.preview === buffer.file) keepTab(props.files, buffer.file);
  if (changed) {
    colourSoon();
    mapSoon();
    textSoon();
  }
  if (trs.some((tr) => tr.selection || tr.docChanged)) tellLine();
  syncBar();
}

let lastLine = 0;
function tellLine(): void {
  if (!view) return;
  const line = view.state.doc.lineAt(view.state.selection.main.head).number;
  if (line !== lastLine) emit("line", (lastLine = line));
}

let textTimer: number | undefined;
function textSoon(): void {
  clearTimeout(textTimer);
  textTimer = window.setTimeout(() => view && emit("text", view.state.doc.toString()), 180);
}

/* ---------- colours: the worker asked again a moment after the text changed ---------- */

let colourTimer: number | undefined;
let colourRun = 0;
function colourSoon(wait = 300): void {
  clearTimeout(colourTimer);
  colourTimer = window.setTimeout(() => void colour(), wait);
}

async function colour(): Promise<void> {
  if (!view || !buffer) return;
  const run = ++colourRun;
  const doc = view.state.doc;
  const text = doc.toString();
  const lang = languageOf(buffer.file, text.slice(0, text.indexOf("\n") >>> 0));
  if (!lang || text.length > COLOUR_CHARS) return;
  const result = await highlight(text, lang, resolvedTheme.value === "dark");
  // Only for the text it was asked for: anything typed meanwhile asks again.
  if (run !== colourRun || !view || view.state.doc !== doc || !result.lines) return;
  view.dispatch({ effects: setTokens.of({ palette: result.palette, lines: result.lines }) });
  mapSoon();
}

watch(
  () => resolvedTheme.value,
  () => colourSoon(0),
);

/* ---------- the file read again: Git's marks, the colours of a quiet reload ---------- */

watch(
  () => props.gutter,
  (gutter) => {
    if (view && buffer && !buffer.dirty) view.dispatch({ effects: setGit.of(gutter) });
  },
);

/** The buffer's state replaced outside the view (an indentation picked in the status bar, the file
 * read again): the view takes it, where it stands. No transaction tells of a text that came so, so
 * the preview beside it and the colours are asked for here. */
watch(
  () => shownBuffer.value?.state,
  (state) => {
    if (view && state && view.state !== state) {
      const top = view.scrollDOM.scrollTop;
      const moved = !view.state.doc.eq(state.doc);
      view.setState(state);
      view.scrollDOM.scrollTop = top;
      if (moved) {
        colourSoon(0);
        mapSoon();
        textSoon();
      }
    }
  },
);

/* ---------- ⌘F: find and replace; ⌃G: a line ---------- */

const bar = ref<"find" | "goto" | null>(null);
const replacing = ref(false);
const needle = ref("");
const replacement = ref("");
const options = reactive<SearchOptions>({ case: false, word: false, regex: false });
const lineText = ref("");
const findInput = ref<HTMLInputElement | null>(null);
const replaceInput = ref<HTMLInputElement | null>(null);
const lineInput = ref<HTMLInputElement | null>(null);
const count = reactive({ total: 0, at: 0, capped: false, bad: false });
const LIMIT = 10_000;

function query(): SearchQuery {
  return new SearchQuery({ search: needle.value, caseSensitive: options.case, wholeWord: options.word, regexp: options.regex, replace: replacement.value });
}

function applyQuery(jump: boolean): void {
  if (!view) return;
  const next = query();
  view.dispatch({ effects: setSearchQuery.of(next) });
  if (!searchPanelOpen(view.state)) openSearchPanel(view);
  if (jump && next.valid) {
    // The first match from where the caret is, as VS Code's bar finds while it is typed in.
    const from = view.state.selection.main.from;
    const cursor = next.getCursor(view.state, from);
    let hit = cursor.next();
    if (hit.done) hit = next.getCursor(view.state).next();
    if (!hit.done) view.dispatch({ selection: EditorSelection.single(hit.value.from, hit.value.to), effects: EditorView.scrollIntoView(hit.value.from, { y: "center" }) });
  }
  countSoon();
}

let countTimer: number | undefined;
function countSoon(): void {
  clearTimeout(countTimer);
  countTimer = window.setTimeout(countMatches, 60);
}

function countMatches(): void {
  if (!view || !bar.value) return;
  const current = getSearchQuery(view.state);
  count.bad = !!needle.value && !current.valid;
  count.total = 0;
  count.at = 0;
  count.capped = false;
  if (!needle.value || !current.valid) return;
  const { from, to } = view.state.selection.main;
  const cursor = current.getCursor(view.state);
  for (let hit = cursor.next(); !hit.done; hit = cursor.next()) {
    count.total++;
    if (hit.value.from === from && hit.value.to === to) count.at = count.total;
    if (count.total >= LIMIT) {
      count.capped = true;
      break;
    }
  }
}

function syncBar(): void {
  if (!view) return;
  // Esc in the text closes CodeMirror's search; the bar goes with it. ⌘G opened it: the bar comes.
  const open = searchPanelOpen(view.state);
  if (bar.value === "find" && !open) bar.value = null;
  else if (open && bar.value !== "find") {
    bar.value = "find";
    needle.value = getSearchQuery(view.state).search;
  }
  if (bar.value === "find") countSoon();
}

function openFind(replace = false): void {
  if (!view) return;
  const { from, to } = view.state.selection.main;
  const picked = view.state.sliceDoc(from, to);
  if (picked && !picked.includes("\n")) needle.value = picked;
  bar.value = "find";
  if (replace) replacing.value = true;
  applyQuery(false);
  void nextTick(() => {
    const input = replace && needle.value ? replaceInput.value : findInput.value;
    input?.focus();
    input?.select();
  });
}

function closeBar(): void {
  if (view && searchPanelOpen(view.state)) closeSearchPanel(view);
  bar.value = null;
  view?.focus();
}

function step(by: 1 | -1): void {
  if (!view) return;
  if (by > 0) findNext(view);
  else findPrevious(view);
  countSoon();
}

function onFindKey(event: KeyboardEvent): void {
  if (composing(event)) return;
  const mod = isMac ? event.metaKey : event.ctrlKey;
  if (event.key === "Enter" && mod && event.altKey) replaceEvery();
  else if (event.key === "Enter") step(event.shiftKey ? -1 : 1);
  else if (event.key === "Escape") closeBar();
  else if (mod && event.altKey && ["KeyC", "KeyW", "KeyR"].includes(event.code)) toggle(event.code === "KeyC" ? "case" : event.code === "KeyW" ? "word" : "regex");
  else return;
  event.preventDefault();
}

function onReplaceKey(event: KeyboardEvent): void {
  if (composing(event)) return;
  const mod = isMac ? event.metaKey : event.ctrlKey;
  if (event.key === "Enter" && mod && event.altKey) replaceEvery();
  else if (event.key === "Enter") replaceOne();
  else if (event.key === "Escape") closeBar();
  else return;
  event.preventDefault();
}

function toggle(option: keyof SearchOptions): void {
  options[option] = !options[option];
  applyQuery(true);
}

function replaceOne(): void {
  if (!view) return;
  applyQuery(false);
  replaceNext(view);
  countSoon();
}

/** Every match replaced in one change: one ⌘Z gives them all back. */
function replaceEvery(): void {
  if (!view) return;
  applyQuery(false);
  replaceAll(view);
  countSoon();
}

/** From the window's search: the bar filled as it searched, on the first match at line `n` or after. */
function findAt(text: string, searched: SearchOptions, n: number): void {
  if (!view) return;
  dropPlace();
  needle.value = text;
  Object.assign(options, searched);
  bar.value = "find";
  const next = query();
  view.dispatch({ effects: setSearchQuery.of(next) });
  if (!searchPanelOpen(view.state)) openSearchPanel(view);
  const line = view.state.doc.line(Math.min(Math.max(n, 1), view.state.doc.lines));
  const hit = next.valid ? next.getCursor(view.state, line.from).next() : null;
  if (hit && !hit.done) view.dispatch({ selection: EditorSelection.single(hit.value.from, hit.value.to), effects: EditorView.scrollIntoView(hit.value.from, { y: "center" }) });
  else goTo(n);
  countSoon();
}

/** How many lines the file has, as ⌃G's box says. */
const gotoLines = ref(0);

function openGoto(): void {
  if (!view) return;
  gotoLines.value = view.state.doc.lines;
  bar.value = "goto";
  lineText.value = "";
  void nextTick(() => lineInput.value?.focus());
}

/** "12" or "12:5": that line (and column), in the middle of the view. */
function onLineKey(event: KeyboardEvent): void {
  if (event.key === "Escape") {
    event.preventDefault();
    bar.value = null;
    view?.focus();
  } else if (event.key === "Enter") {
    event.preventDefault();
    const [line, column] = lineText.value.split(/[:,\s]+/).map(Number);
    if (Number.isFinite(line) && line > 0) {
      bar.value = null;
      goTo(line, column);
      view?.focus();
    }
  }
}

/** Line `n` (from 1) in view, the caret at its start (or `column`). */
function goTo(n: number, column = 1): void {
  if (!view) return;
  dropPlace();
  const line = view.state.doc.line(Math.min(Math.max(Math.round(n), 1), view.state.doc.lines));
  const at = Math.min(line.from + Math.max(0, Math.round(column) - 1), line.to);
  view.dispatch({ selection: EditorSelection.cursor(at), effects: EditorView.scrollIntoView(at, { y: "center" }) });
}

/* ---------- the map ---------- */

const map = ref<HTMLCanvasElement | null>(null);
const slider = reactive({ top: 0, height: 0, scale: 2 });
let mapFrame = 0;

function mapSoon(): void {
  cancelAnimationFrame(mapFrame);
  mapFrame = requestAnimationFrame(drawMap);
}

function drawMap(): void {
  const canvas = map.value;
  if (!canvas || !view) return;
  const width = canvas.clientWidth;
  const height = canvas.clientHeight;
  const ratio = window.devicePixelRatio || 1;
  canvas.width = Math.round(width * ratio);
  canvas.height = Math.round(height * ratio);
  const g = canvas.getContext("2d");
  if (!g) return;
  g.scale(ratio, ratio);
  g.clearRect(0, 0, width, height);
  const doc = view.state.doc;
  const { palette, lines } = tokensOf(view.state);
  const total = doc.lines;
  const scale = Math.min(2, height / Math.max(total, 1));
  slider.scale = scale;
  const stride = Math.max(1, Math.ceil(total / (height * 2)));
  const plain = getComputedStyle(canvas).color;
  g.globalAlpha = 0.6;
  for (let n = 1; n <= total; n += stride) {
    const line = doc.line(n).text;
    const y = (n - 1) * scale;
    const h = Math.max(scale * 0.75, 0.6);
    const tokens = lines?.[n - 1];
    let col = 0;
    const paint = (text: string, colour: string): void => {
      const lead = text.length - text.trimStart().length;
      const body = text.trim().length;
      if (body) {
        g.fillStyle = colour || plain;
        g.fillRect(4 + (col + lead) * 0.8, y, Math.min(body * 0.8, width - 6), h);
      }
      col += text.length;
    };
    if (tokens) for (let i = 0; i < tokens.length && col < 70; i += 3) paint(line.slice(col, col + tokens[i]), palette[tokens[i + 1]] ?? "");
    else paint(line.slice(0, 70), "");
  }
  onScroll();
}

function onScroll(): void {
  if (!view) return;
  const box = view.scrollDOM;
  slider.top = (box.scrollTop / LH) * slider.scale;
  slider.height = Math.max((box.clientHeight / LH) * slider.scale, 8);
  const top = Math.floor(box.scrollTop / LH) + 1;
  emit("top", top);
}

let dragging = false;
function mapTo(event: PointerEvent): void {
  const canvas = map.value;
  if (!view || !canvas) return;
  const line = (event.clientY - canvas.getBoundingClientRect().top) / slider.scale;
  view.scrollDOM.scrollTop = Math.max(0, line * LH - view.scrollDOM.clientHeight / 2);
}

function mapDown(event: PointerEvent): void {
  dragging = true;
  (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
  mapTo(event);
}

/* ---------- lifecycle ---------- */

let resize: ResizeObserver | null = null;

function keys(): void {
  editorKeys.save = () => void (buffer && saveBuffer(buffer.project, buffer.file));
  editorKeys.saveAll = () => void saveAll(dirtyFiles(props.files.path));
  editorKeys.find = () => openFind(false);
  editorKeys.replace = () => openFind(true);
  editorKeys.goto = openGoto;
}

onMounted(() => {
  if (!host.value) return;
  view = new EditorView({ parent: host.value, dispatchTransactions: onTransactions });
  view.scrollDOM.addEventListener("scroll", onScroll, { passive: true });
  view.contentDOM.addEventListener("focus", keys);
  keys();
  show(props.file);
  resize = new ResizeObserver(() => drawMap());
  if (map.value) resize.observe(map.value);
});

watch(
  () => props.file,
  (file) => show(file),
);

onBeforeUnmount(() => {
  clearTimeout(colourTimer);
  clearTimeout(countTimer);
  clearTimeout(textTimer);
  cancelAnimationFrame(mapFrame);
  cancelAnimationFrame(placeFrame);
  resize?.disconnect();
  colourRun++;
  view?.destroy();
  view = null;
});

const countText = computed(() => {
  if (!needle.value) return "";
  if (count.bad) return t("files.found.bad");
  if (!count.total) return t("files.findNone");
  return t("files.findCount", { current: count.at || "?", total: count.capped ? `${count.total}+` : count.total });
});

const optionKey = (letter: string) => (isMac ? `⌥⌘${letter}` : `Alt+${letter}`);

defineExpose({
  openFind: () => openFind(false),
  openReplace: () => openFind(true),
  findAt,
  goTo,
  openGoto,
  focus: () => view?.focus(),
});
</script>

<template>
  <div class="code-editor">
    <div ref="host" class="host"></div>

    <div class="minimap" aria-hidden="true" @pointerdown="mapDown" @pointermove="dragging && mapTo($event)" @pointerup="dragging = false" @pointercancel="dragging = false">
      <canvas ref="map"></canvas>
      <span class="slider" :style="{ top: `${slider.top}px`, height: `${slider.height}px` }"></span>
    </div>

    <div v-if="bar === 'find'" :class="['find', { two: replacing }]" role="search">
      <button type="button" class="icon tog" :aria-expanded="replacing" :aria-label="t(replacing ? 'files.edit.hideReplace' : 'files.edit.showReplace')" :title="t(replacing ? 'files.edit.hideReplace' : 'files.edit.showReplace')" @click="replacing = !replacing">
        <Icon :name="replacing ? 'chevron-down' : 'chevron'" :size="12" />
      </button>
      <div class="rows">
        <div class="row">
          <input ref="findInput" v-model="needle" type="text" spellcheck="false" :placeholder="t('files.find')" :aria-label="t('files.find')" @input="applyQuery(true)" @keydown="onFindKey" />
          <button
            v-for="option in (['case', 'word', 'regex'] as const)"
            :key="option"
            type="button"
            :class="['icon', 'opt', { on: options[option] }]"
            :aria-pressed="options[option]"
            :aria-label="t(`files.option.${option}`)"
            :title="`${t(`files.option.${option}`)} (${optionKey({ case: 'C', word: 'W', regex: 'R' }[option])})`"
            @mousedown.prevent
            @click="toggle(option)"
          >
            <Icon :name="option" :size="14" />
          </button>
          <span :class="['count', { bad: count.bad }]">{{ countText }}</span>
          <button type="button" class="icon" :disabled="!count.total" :aria-label="t('output.searchPrevious')" :title="t('output.searchPrevious')" @click="step(-1)"><Icon name="chevron-down" :size="13" class="up" /></button>
          <button type="button" class="icon" :disabled="!count.total" :aria-label="t('output.searchNext')" :title="t('output.searchNext')" @click="step(1)"><Icon name="chevron-down" :size="13" /></button>
          <button type="button" class="icon" :aria-label="t('output.searchClose')" :title="t('output.searchClose')" @click="closeBar"><Icon name="close" :size="12" /></button>
        </div>
        <div v-if="replacing" class="row">
          <input ref="replaceInput" v-model="replacement" type="text" spellcheck="false" :placeholder="t('files.edit.replace')" :aria-label="t('files.edit.replace')" @input="applyQuery(false)" @keydown="onReplaceKey" />
          <button type="button" class="text" :disabled="!count.total" :title="`${t('files.edit.replaceOne')} (↩)`" @click="replaceOne">{{ t("files.edit.replaceOne") }}</button>
          <button type="button" class="text" :disabled="!count.total" :title="`${t('files.edit.replaceAll')} (${isMac ? '⌥⌘↩' : 'Ctrl+Alt+Enter'})`" @click="replaceEvery">{{ t("files.edit.replaceAll") }}</button>
        </div>
      </div>
    </div>

    <div v-else-if="bar === 'goto'" class="find" role="dialog" :aria-label="t('files.edit.goto')">
      <input ref="lineInput" v-model="lineText" type="text" inputmode="numeric" spellcheck="false" :placeholder="t('files.edit.gotoHint', { count: gotoLines })" :aria-label="t('files.edit.goto')" @keydown="onLineKey" @blur="bar = null" />
    </div>
  </div>
</template>

<style scoped>
.code-editor {
  position: relative;
  flex: 1;
  min-height: 0;
  display: flex;
  overflow: hidden;
  background: var(--bg-log);
  --g-add: var(--run);
  --g-mod: var(--warn);
  --g-del: var(--crash);
}

.host {
  flex: 1;
  min-width: 0;
  min-height: 0;
}

.host :deep(.cm-editor) {
  height: 100%;
}

.minimap {
  position: relative;
  width: 64px;
  flex-shrink: 0;
  color: var(--text-subtle);
  opacity: 0.9;
  cursor: pointer;
}

.minimap canvas {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
}

.slider {
  position: absolute;
  left: 0;
  right: 0;
  border-radius: 2px;
  background: var(--files-tint);
  box-shadow: inset 0 0 0 1px var(--files-edge);
  pointer-events: none;
}

/* Over the screen, where the kit's glass doesn't reach: a plate of the screen's own, a step up. */
.find {
  position: absolute;
  top: 8px;
  right: 76px;
  z-index: 4;
  display: flex;
  align-items: center;
  gap: 2px;
  min-height: 30px;
  padding: 0 4px 0 4px;
  border-radius: 6px;
  background: var(--bg-code-line);
  box-shadow:
    inset 0 0 0 1px var(--files-edge),
    0 6px 18px rgba(0, 0, 0, 0.32);
  font-size: 12px;
}

:root[data-theme="light"] .find {
  box-shadow:
    inset 0 0 0 1px var(--files-edge),
    0 6px 18px rgba(20, 24, 32, 0.12);
}

.find.two {
  align-items: flex-start;
  padding: 4px 4px 4px 2px;
}

.rows {
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.row {
  display: flex;
  align-items: center;
  gap: 2px;
  height: 24px;
}

.find input {
  width: 170px;
  height: 22px;
  box-sizing: border-box;
  padding: 0 6px;
  border: 0;
  border-radius: 4px;
  background: transparent;
  box-shadow: inset 0 0 0 1px var(--files-edge);
  font: inherit;
  font-size: 12px;
  color: var(--text);
  outline: none;
}

.find input:focus {
  box-shadow: inset 0 0 0 1px var(--text-subtle);
}

.find > input {
  width: 220px;
  margin: 4px;
}

.icon {
  width: 24px;
  height: 24px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  padding: 0;
  border: 0;
  border-radius: 4px;
  background: transparent;
  color: var(--text-subtle);
}

.icon:hover:not(:disabled) {
  color: var(--text-strong);
}

.icon:disabled {
  opacity: 0.4;
}

.tog {
  width: 18px;
}

.find.two .tog {
  height: 52px;
}

.opt.on {
  color: var(--text-strong);
  background: var(--files-tint);
  box-shadow: inset 0 0 0 1px var(--files-edge);
}

.count {
  min-width: 52px;
  padding: 0 6px;
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--text-subtle);
  white-space: nowrap;
  text-align: right;
}

.count.bad {
  color: var(--crash-text);
}

.text {
  height: 22px;
  padding: 0 8px;
  border: 0;
  border-radius: 4px;
  background: transparent;
  font: inherit;
  font-size: 11.5px;
  color: var(--text-soft);
}

.text:hover:not(:disabled) {
  color: var(--text-strong);
  background: var(--files-tint);
}

.text:disabled {
  opacity: 0.4;
}

.up {
  transform: rotate(180deg);
}
</style>
