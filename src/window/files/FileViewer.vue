<script setup lang="ts">
import { computed, inject, nextTick, onBeforeUnmount, onMounted, ref, shallowRef, watch, type Ref } from "vue";

import Icon from "../../components/Icon.vue";
import Spinner from "../../components/Spinner.vue";
import { absolutePath, closeTab, closeTabs, COMMIT_TAB, gutterOf, handOver, keepTab, markOf, revealInTree, sizeText, type ProjectFiles } from "../../lib/explorer";
import { bufferOf, compareLines, dirtyFiles, editable, isDirty, keepMine, saveAll, saveBuffer, setEol, setIndent, takeDisk } from "../../lib/fileEdit";
import { highlight, type HighlightResult } from "../../lib/highlight";
import { language, t } from "../../lib/i18n";
import { languageOf } from "../../lib/languages";
import { isMac } from "../../lib/platform";
import { useNativeMenu, type MenuEntry } from "../../lib/nativeMenu";
import { api, snapshot } from "../../lib/store";
import { resolvedTheme } from "../../lib/theme";
import type { DiffLine } from "../../lib/unifiedDiff";
import CodeEditor from "./CodeEditor.vue";
import CodeView from "./CodeView.vue";
import CommitView from "./CommitView.vue";
import DiffView from "./DiffView.vue";
import FileIcon from "./FileIcon.vue";
import ImageView, { type PictureInfo } from "./ImageView.vue";
import MarkdownView from "./MarkdownView.vue";

const props = defineProps<{ files: ProjectFiles; revealLabel: string }>();

/** The window's status bar (FilesWindow), the bar at the foot goes into: the window's whole width. */
const statusTo = inject<Ref<HTMLElement | null> | null>("files-status", null);
const emit = defineEmits<{ menu: [event: MouseEvent, path: string, head: MenuEntry[]] }>();

const active = computed(() => props.files.active);
const opened = computed(() => (active.value ? props.files.opened.get(active.value) : undefined));
const view = computed(() => opened.value?.view);
const text = computed(() => (view.value?.kind === "text" ? view.value.text : ""));
const lineCount = computed(() => (text.value ? text.value.split("\n").length : 0));
const mark = computed(() => (active.value ? markOf(props.files, active.value) : null));
/** A commit's tab (Source control's history) rather than a file's. */
const commitOf = (tab: string) => (tab.startsWith(COMMIT_TAB) ? tab.slice(COMMIT_TAB.length) : null);
const commit = computed(() => (active.value ? commitOf(active.value) : null));
const subjectOf = (id: string) => props.files.history?.commits.find((c) => c.id === id)?.subject ?? id;

/* ---------- the editor: a text file the window can write is written in place ---------- */

/** What the editor holds of the shown file, once it showed it. */
const buffer = computed(() => (active.value ? bufferOf(props.files.path, active.value) : null));
/** The shown file can be written here: text read whole, as UTF-8. */
const writable = computed(() => !commit.value && editable(view.value));
const dirty = (file: string) => isDirty(props.files.path, file);
const editor = ref<InstanceType<typeof CodeEditor> | null>(null);

/** Where the caret is, for the status bar: its line and column (from 1). */
const caret = computed(() => {
  const state = buffer.value?.state;
  if (!state) return null;
  const head = state.selection.main.head;
  const line = state.doc.lineAt(head);
  return { line: line.number, column: head - line.from + 1, picked: state.selection.ranges.length };
});

function save(): void {
  if (active.value) void saveBuffer(props.files.path, active.value);
}

/** A strip's button pressed: once what it does is done, the keyboard is back in the text (the
 * button it had is gone with the strip). */
function stripDone(done?: unknown): void {
  void Promise.resolve(done).then(() => nextTick(() => (editor.value ? editor.value.focus() : focusView())));
}

/** The keyboard in what is shown now: the text, the preview, else the viewer's own box, so the
 * window's keys (⌘S, ⌘F, ⌘W) still reach it. */
function focusView(): void {
  const root = viewerRoot.value;
  // The editor stays, hidden, under the strip's Compare.
  const drawn = [...(root?.querySelectorAll<HTMLElement>(".cm-content, .markdown-view, .scroller[tabindex]") ?? [])].find((el) => el.offsetParent);
  (drawn ?? root)?.focus({ preventScroll: true });
}

/** Another view takes the file's place at the user's word (`change`): when the one that goes had the
 * keyboard (or it fell to the page's body), the new one takes it; a tree row keeps it. */
function handKeyboard(change: () => void): void {
  const root = viewerRoot.value;
  const hadIt = !!root && root.contains(document.activeElement);
  change();
  void nextTick(() => {
    if (!root || root.contains(document.activeElement)) return;
    if (!hadIt && document.activeElement && document.activeElement !== document.body) return;
    focusView();
  });
}

/** A file just made in the tree: the keyboard goes into its text once the editor shows it. */
const focusFor = ref<string | null>(null);
let focusGiveUp: number | undefined;
function focusSoon(): void {
  focusFor.value = active.value;
  clearTimeout(focusGiveUp);
  focusGiveUp = window.setTimeout(() => (focusFor.value = null), 3000);
}
watch([editor, buffer, focusFor], () => {
  if (!focusFor.value || !editor.value || buffer.value?.file !== focusFor.value) return;
  focusFor.value = null;
  clearTimeout(focusGiveUp);
  void nextTick(() => editor.value?.focus());
});

/** The strip's Compare: the disk's text (removed) against the editor's (added). */
const compared = computed(() => {
  const b = buffer.value;
  if (!b?.compare || !b.disk || "gone" in b.disk) return null;
  return compareLines(b.disk.text, b.state.doc.toString());
});

const nativeMenu = useNativeMenu();

/** The status bar's indentation: two or four spaces, or a tab, for the editor's keys. */
function indentMenu(event: MouseEvent): void {
  const b = buffer.value;
  if (!b) return;
  const box = (event.currentTarget as HTMLElement).getBoundingClientRect();
  void nativeMenu.popup({ clientX: box.left, clientY: box.top }, [
    { text: t("files.edit.spaces", { count: 2 }), checked: b.indent === "  ", action: () => setIndent(b, "  ") },
    { text: t("files.edit.spaces", { count: 4 }), checked: b.indent === "    ", action: () => setIndent(b, "    ") },
    { text: t("files.edit.tabs"), checked: b.indent === "\t", action: () => setIndent(b, "\t") },
  ]);
}

/** The editor's text as it is now, a moment after it was written: what the Markdown preview
 * beside it draws. */
const liveText = ref<string | null>(null);
watch(active, () => (liveText.value = null));
/** What the preview beside the text draws: the editor's text, also when a tab with changes not
 * saved comes back (its text is the buffer's, not the disk's). */
const previewText = computed(() => liveText.value ?? (buffer.value?.dirty ? buffer.value.state.doc.toString() : text.value));
/** The first line the editor shows, which the preview beside it follows. */
const editorTop = ref<number | null>(null);

/* ---------- colours: asked of the worker once per file, text and theme ---------- */

/** Files larger than this are shown plain: colouring them would keep the worker busy too long. */
const COLOUR_CHARS = 1_000_000;
type Coloured = { file: string; text: string; dark: boolean; result: HighlightResult };
const cache = new Map<string, Coloured>();
const coloured = shallowRef<Coloured | null>(null);

// Whether the text has come is watched too: an empty file's text is "" before it comes and
// after, so that alone wouldn't ask for its colours (nor its language's name) at all.
watch(
  [active, text, () => resolvedTheme.value, () => view.value?.kind === "text"],
  async ([file, body, theme]) => {
    const dark = theme === "dark";
    if (!file || view.value?.kind !== "text") return;
    const hit = cache.get(file);
    if (hit && hit.text === body && hit.dark === dark) {
      coloured.value = hit;
      return;
    }
    if (coloured.value?.file !== file) coloured.value = null;
    const lang = languageOf(file, body.slice(0, body.indexOf("\n") >>> 0));
    const result: HighlightResult = lang && body.length <= COLOUR_CHARS ? await highlight(body, lang, dark) : { id: 0, name: null, palette: [], lines: null };
    if (active.value !== file || text.value !== body) return;
    const entry = { file, text: body, dark, result };
    cache.set(file, entry);
    coloured.value = entry;
  },
  { immediate: true },
);

watch(
  () => [...props.files.tabs],
  (tabs) => {
    for (const file of cache.keys()) if (!tabs.includes(file)) cache.delete(file);
  },
);

const palette = computed(() => (coloured.value?.file === active.value ? coloured.value.result.palette : []));
const tokens = computed(() => (coloured.value?.file === active.value ? coloured.value.result.lines : null));
const languageName = computed(() => {
  if (coloured.value?.file === active.value && coloured.value.result.name) return coloured.value.result.name;
  return active.value && languageOf(active.value) ? languageOf(active.value)! : t("files.plain");
});

/* ---------- File | Diff, and the picked line, per file ---------- */

const lines = ref(new Map<string, number>());
/** Kept with the project (lib/explorer: `diffOn`), so Source control can open a file as its changes. */
const mode = computed(() => (active.value && props.files.diffOn.has(active.value) ? "diff" : "file"));
const current = computed(() => (active.value ? (lines.value.get(active.value) ?? null) : null));
const code = ref<InstanceType<typeof CodeView> | null>(null);
/** The Markdown preview in place of the text, while it is shown. */
const drawnMarkdown = ref<InstanceType<typeof MarkdownView> | null>(null);
/** The viewer's own box: where the keyboard goes back to when the view that had it goes. */
const viewerRoot = ref<HTMLElement | null>(null);

/** Another file comes in: its face settles and a band of light passes down the room once. */
const scanning = ref(false);
let scanTimer: number | undefined;
watch(active, (now, was) => {
  if (!now || !was || now === was) return;
  scanning.value = false;
  clearTimeout(scanTimer);
  void nextTick(() => {
    scanning.value = true;
    scanTimer = window.setTimeout(() => (scanning.value = false), 560);
  });
});
onBeforeUnmount(() => clearTimeout(scanTimer));

const diffLines = computed<DiffLine[] | null>(() => {
  if (mark.value === "U") return text.value.split("\n").map((line, i) => ({ kind: "add", text: line, old: null, new: i + 1 }));
  const diff = opened.value?.diff;
  return diff && diff.lines.length ? diff.lines : null;
});
const counts = computed(() => {
  if (mark.value === "U") return { added: lineCount.value, removed: 0 };
  return { added: opened.value?.diff?.added ?? 0, removed: opened.value?.diff?.removed ?? 0 };
});
/** Of the five blocks, how many are the added lines' (none only when nothing was added). */
const addedBlocks = computed(() => {
  const { added, removed } = counts.value;
  const all = added + removed;
  return all ? Math.max(added ? 1 : 0, Math.min(added === all ? 5 : 4, Math.round((5 * added) / all))) : 0;
});
const gutter = computed(() => (active.value ? gutterOf(props.files, active.value, lineCount.value) : new Map()));

function setMode(next: "file" | "diff"): void {
  if (!active.value) return;
  if (next === "diff") props.files.diffOn.add(active.value);
  else props.files.diffOn.delete(active.value);
}

function pickLine(line: number): void {
  if (active.value) lines.value.set(active.value, line);
}

/** From the diff: the file at that line. */
function showLine(line: number): void {
  pickLine(line);
  setMode("file");
  setTimeout(() => (editor.value ? editor.value.goTo(line) : code.value?.goTo(line)));
}

/** A line the search opened its file at: shown as the file once its text is read, the line
 * picked, ⌘F's bar filled with what was searched for (a Markdown preview stays as it is). A line
 * sent with no words (a chat's diff, lib/explorer: `openLine`): that line alone, in sight, the
 * preview's block that holds it too. */
watch(
  () => [props.files.goto, active.value, view.value?.kind] as const,
  async ([goto, file, kind]) => {
    if (!goto || goto.file !== file || !kind) return;
    props.files.goto = null;
    if (kind !== "text") return;
    pickLine(goto.line);
    setMode("file");
    // The code view is there (and done with the file it showed before) a tick after.
    await nextTick();
    await nextTick();
    if (active.value !== goto.file) return;
    if (!goto.text) {
      if (editor.value) editor.value.goTo(goto.line);
      else if (code.value) code.value.goTo(goto.line);
      else drawnMarkdown.value?.goTo(goto.line);
      return;
    }
    if (editor.value) editor.value.findAt(goto.text, { ...props.files.searchOptions }, goto.line);
    else void code.value?.findAt(goto.text, goto.pattern, goto.line);
  },
  { immediate: true },
);

/* ---------- the eye: a Markdown file drawn, an SVG as its picture ---------- */

/** What the eye can show of the shown file: `markdown` or `svg`; nothing for any other file. */
const previewKind = computed<"markdown" | "svg" | null>(() => {
  if (!active.value || commit.value) return null;
  if (/\.svg$/i.test(active.value)) return "svg";
  return languageOf(active.value) === "markdown" ? "markdown" : null;
});
/** Pressed, it stays pressed for every such file until it is pressed again: Pitwall's setting
 * (`filesPreview`), taken at once here until the core's answer comes back. */
const previewPicked = ref<boolean | null>(null);
watch(
  () => snapshot.value?.settings.filesPreview,
  () => (previewPicked.value = null),
);
const previewOn = computed(() => previewPicked.value ?? snapshot.value?.settings.filesPreview === true);
/** A Markdown file longer than this is shown as its text: the preview is drawn on the page's own
 * thread (measured in a browser: 500 KB of Markdown 0.2 s, 1 MB 0.46 s, 5 MB 2.6 s). */
const PREVIEW_CHARS = 512 * 1024;
const previewTooLarge = computed(() => previewKind.value === "markdown" && text.value.length > PREVIEW_CHARS);
/** The preview in place of the text: the eye pressed, the file read as text, not its changes. */
const previewing = computed(() => !!previewKind.value && !previewTooLarge.value && previewOn.value && mode.value === "file" && view.value?.kind === "text");
/** A Markdown file written in this tab: the eye puts its preview beside the text, not in its place. */
const splitting = computed(() => previewing.value && previewKind.value === "markdown" && writable.value && !!buffer.value?.touched);
/** The editor in the room the file takes: a file it can write, as its text (or beside its preview);
 * or one whose changes aren't saved and that the disk no longer holds as text (gone). */
const editorShown = computed(
  () => !commit.value && ((writable.value && mode.value === "file" && (!previewing.value || splitting.value)) || (!!buffer.value?.dirty && !editable(view.value))),
);

/** The strip over the file, when there is something to say: the disk moved on, a save didn't
 * write, the comparison is shown. */
const notice = computed(() => {
  const b = buffer.value;
  // Beside its changes too: a save that wrote nothing must say so there.
  if (!b || (!editorShown.value && !b.dirty)) return null;
  const gone = !!b.disk && "gone" in b.disk;
  const disk = !!b.disk && !gone;
  if (b.compare && disk) return { kind: "compare" as const, gone, disk };
  if (b.conflict === "save") return { kind: "save" as const, gone, disk };
  if (b.conflict === "changed") return { kind: "changed" as const, gone, disk };
  if (b.error) return { kind: "error" as const, gone, disk };
  return null;
});

const REFUSALS = { outside: "files.edit.refused.outside", name: "files.edit.refused.name", exists: "files.edit.refused.exists", notText: "files.edit.refused.notText", tooLarge: "files.edit.refused.tooLarge", readOnly: "files.edit.refused.readOnly", failed: "files.edit.refused.failed" } as const;

function togglePreview(): void {
  if (!previewKind.value || previewTooLarge.value) return;
  const next = !previewing.value;
  handKeyboard(() => {
    if (next) setMode("file");
    previewPicked.value = next;
  });
  void api.setFilesPreview(next);
}

/** The status bar's Diff pressed: the file's changes, or the file again. */
function switchMode(next: "file" | "diff"): void {
  handKeyboard(() => setMode(next));
}

/* ---------- a picture of the project's: drawn at once, no eye ---------- */

/** The pictures drawn as themselves (an SVG is text, drawn under the eye). */
const PICTURE = /\.(png|jpe?g|gif|webp|avif|bmp|ico)$/i;
/** A picture read (not too large to show): drawn in place of the binary file's state. */
const pictureShown = computed(() => !!active.value && !commit.value && PICTURE.test(active.value) && !!view.value && view.value.kind !== "large");
const pictureType = computed(() => {
  const ext = active.value?.slice(active.value.lastIndexOf(".") + 1).toUpperCase() ?? "";
  return ext === "JPG" ? "JPEG" : ext;
});
/** What the shown picture told of itself: its pixels and the scale it is drawn at. */
const picture = ref<PictureInfo | null>(null);
const pictureNow = computed(() => (picture.value?.file === active.value ? picture.value : null));
const percent = (zoom: number) => new Intl.NumberFormat(language.value, { style: "percent", maximumFractionDigits: 0 }).format(zoom);

/* ---------- the bar's actions ---------- */

function openInEditor(): void {
  if (active.value) void api.openReference(props.files.path, active.value, current.value ?? 1, null, true);
}

function copyPath(): void {
  if (active.value) void api.copyText(absolutePath(props.files.path, active.value));
}

/* ---------- tabs ---------- */

const name = (file: string) => {
  const id = commitOf(file);
  return id ? id.slice(0, 7) : file.slice(file.lastIndexOf("/") + 1);
};
const folder = (file: string) => (file.includes("/") ? file.slice(0, file.lastIndexOf("/")) : "");
/** Two tabs of one name: each says its folder. */
const twins = computed(() => {
  const seen = new Map<string, number>();
  for (const file of props.files.tabs) seen.set(name(file), (seen.get(name(file)) ?? 0) + 1);
  return seen;
});
const crumbs = computed(() => (commit.value ? [t("scm.history"), commit.value.slice(0, 7)] : active.value ? active.value.split("/") : []));
const tone = (file: string) => ({ M: "m-mod", R: "m-mod", D: "m-mod", A: "m-new", U: "m-new", "!": "m-bad", I: "m-ign" })[markOf(props.files, file) ?? "I"] ?? "";

function onTabKey(event: KeyboardEvent, file: string): void {
  const at = props.files.tabs.indexOf(file);
  if (event.key === "ArrowRight" || event.key === "ArrowLeft") {
    const next = props.files.tabs[at + (event.key === "ArrowRight" ? 1 : -1)];
    if (next) {
      props.files.active = next;
      (event.currentTarget as HTMLElement).closest('[role="tablist"]')?.querySelector<HTMLElement>(`[data-tab="${CSS.escape(next)}"]`)?.focus();
    }
  } else if (event.key === "Delete" || event.key === "Backspace") closeTab(props.files, file);
  else return;
  event.preventDefault();
}

/** Where the clicks of a double click began: the tab, and whether on its ×. A × clicked twice
 * closes its tab at the first click, and the second lands on the tab that slid under the
 * pointer: neither shows that one nor, at the double click, keeps it. */
let pressed: { file: string; x: boolean } | null = null;

function onTabDown(event: MouseEvent, file: string): void {
  if (event.detail <= 1) pressed = { file, x: !!(event.target as HTMLElement).closest(".x") };
}

const ownPress = (event: MouseEvent, file: string) => event.detail <= 1 || (pressed?.file === file && !pressed.x);

/** A tab's own lines at the top of its menu, as VS Code's: close it, the others, those to its
 * left or right, or all. */
function tabMenu(file: string): MenuEntry[] {
  const tabs = props.files.tabs;
  const at = tabs.indexOf(file);
  return [
    { text: t("common.close"), action: () => closeTab(props.files, file) },
    { text: t("files.closeOthers"), enabled: tabs.length > 1, action: () => closeTabs(props.files, file, "others") },
    { text: t("files.closeLeft"), enabled: at > 0, action: () => closeTabs(props.files, file, "left") },
    { text: t("files.closeRight"), enabled: at < tabs.length - 1, action: () => closeTabs(props.files, file, "right") },
    "separator",
    { text: t("files.closeAll"), action: () => closeTabs(props.files, file, "all") },
  ];
}

/* ---------- the tab strip: the wheel and two arrows move it along; the shown tab stays in view ---------- */

const strip = ref<HTMLElement | null>(null);
const canLeft = ref(false);
const canRight = ref(false);

function measureTabs(): void {
  const el = strip.value;
  if (!el) return;
  canLeft.value = el.scrollLeft > 1;
  canRight.value = el.scrollLeft + el.clientWidth < el.scrollWidth - 1;
}

/** A mouse wheel turned up or down moves the strip sideways. */
function onTabsWheel(event: WheelEvent): void {
  const el = strip.value;
  if (!el || Math.abs(event.deltaY) <= Math.abs(event.deltaX)) return;
  el.scrollLeft += event.deltaY;
  event.preventDefault();
}

function scrollTabs(direction: -1 | 1): void {
  const el = strip.value;
  const smooth = !matchMedia("(prefers-reduced-motion: reduce)").matches;
  el?.scrollBy({ left: direction * Math.max(120, el.clientWidth * 0.6), behavior: smooth ? "smooth" : "auto" });
}

watch(
  () => [props.files.tabs.length, props.files.active],
  () =>
    nextTick(() => {
      strip.value?.querySelector<HTMLElement>(".tab.on")?.scrollIntoView({ block: "nearest", inline: "nearest" });
      measureTabs();
    }),
);

let stripSize: ResizeObserver | null = null;
onMounted(() => {
  stripSize = new ResizeObserver(measureTabs);
  if (strip.value) stripSize.observe(strip.value);
  measureTabs();
});
onBeforeUnmount(() => stripSize?.disconnect());

/** A link in the Markdown preview double clicked: by its second click the file it opened is shown
 * under the pointer, and the double click keeps that file in a tab of its own. */
const linkClicks = handOver(() => props.files);

defineExpose({
  openFind: () => (editor.value ? editor.value.openFind() : code.value?.openFind()),
  togglePreview,
  save,
  saveAll: () => void saveAll(dirtyFiles(props.files.path)),
  focusSoon,
  focusView,
});
</script>

<template>
  <div ref="viewerRoot" :class="['viewer', { scan: scanning }]" tabindex="-1" @mousedown.capture="linkClicks.down" @click.capture="linkClicks.click" @dblclick.capture="linkClicks.double">
    <div :class="['tabs-wrap', { 'fade-left': canLeft, 'fade-right': canRight }]">
      <div ref="strip" class="tabs" data-h="list" data-hclip role="tablist" :aria-label="t('files.tabs')" @scroll.passive="measureTabs" @wheel="onTabsWheel">
        <div
          v-for="file in files.tabs"
          :key="file"
          data-h="row"
          data-press
          :class="['tab', { on: file === active }]"
          :title="commitOf(file) ? subjectOf(commitOf(file)!) : file"
          @mousedown.left="onTabDown($event, file)"
          @click="ownPress($event, file) && (files.active = file)"
          @dblclick="ownPress($event, file) && keepTab(files, file)"
          @mousedown.middle.prevent="closeTab(files, file)"
          @contextmenu.prevent="emit('menu', $event, file, tabMenu(file))"
        >
          <div role="tab" class="tab-label" :data-tab="file" :tabindex="file === active ? 0 : -1" :aria-selected="file === active" @keydown="onTabKey($event, file)">
            <Icon v-if="commitOf(file)" name="commit" :size="13" class="ico" />
            <FileIcon v-else :path="file" class="fico" />
            <span :class="['tab-name', commitOf(file) ? '' : tone(file), { preview: file === files.preview }]">{{ name(file) }}</span>
            <span v-if="(twins.get(name(file)) ?? 0) > 1" class="tab-dir">{{ folder(file) }}</span>
          </div>
          <button type="button" :class="['x', { unsaved: dirty(file) }]" data-h="btn" data-quiet tabindex="-1" :aria-label="t('files.closeTab', { name: name(file) })" :title="dirty(file) ? t('files.edit.unsaved') : undefined" @click.stop="closeTab(files, file)">
            <span v-if="dirty(file)" class="dot" aria-hidden="true"></span>
            <Icon name="close" :size="11" class="close-ico" />
          </button>
        </div>
        <span class="tabs-rest"></span>
      </div>
      <!-- Where tabs go on past an edge: an arrow on the strip's own ground fading into the tabs. -->
      <button v-if="canLeft" type="button" class="tab-arrow left" data-h="btn" data-quiet tabindex="-1" :aria-label="t('files.scrollLeft')" :title="t('files.scrollLeft')" @click="scrollTabs(-1)"><Icon name="back" :size="13" /></button>
      <button v-if="canRight" type="button" class="tab-arrow right" data-h="btn" data-quiet tabindex="-1" :aria-label="t('files.scrollRight')" :title="t('files.scrollRight')" @click="scrollTabs(1)"><Icon name="chevron" :size="13" /></button>
    </div>

    <template v-if="active">
      <div class="crumbs">
        <nav :aria-label="t('files.path')" class="trail">
          <template v-for="(part, i) in crumbs" :key="i">
            <Icon v-if="i" name="chevron" :size="10" class="sep" />
            <span v-if="commit && i < crumbs.length - 1" class="crumb">{{ part }}</span>
            <button v-else-if="i < crumbs.length - 1" type="button" class="crumb" @click="revealInTree(files, crumbs.slice(0, i + 1).join('/'))">{{ part }}</button>
            <span v-else :class="['crumb', 'last', commit ? '' : tone(active)]">{{ part }}</span>
          </template>
        </nav>
        <!-- A Markdown or SVG file: its preview in place of its text, kept for the next ones. -->
        <button
          v-if="previewKind"
          type="button"
          data-h="btn"
          :data-primary="previewing ? '' : undefined"
          :data-quiet="previewing ? undefined : ''"
          :class="['icon', 'eye', { on: previewing, off: previewTooLarge }]"
          :aria-pressed="previewing"
          :aria-disabled="previewTooLarge"
          :aria-label="t('files.preview')"
          :title="previewTooLarge ? t('files.previewTooLarge', { size: sizeText(PREVIEW_CHARS) }) : `${t('files.preview')} (${isMac ? '⇧⌘V' : 'Ctrl+Shift+V'})`"
          @click="togglePreview"
        >
          <Icon name="eye" :size="14" />
        </button>
      </div>

      <!-- What the disk did meanwhile, or why a save didn't write: over the text or its changes,
           until answered. (The buffer is made by the editor below as it first shows the file.) -->
      <div v-if="notice && buffer" :class="['strip', notice.kind]" :role="notice.kind === 'save' || notice.kind === 'error' ? 'alert' : 'status'">
        <Icon :name="notice.kind === 'compare' ? 'diff' : notice.kind === 'changed' ? 'restart' : 'info'" :size="12" class="strip-ico" />
        <span v-if="notice.kind === 'compare'" class="strip-text"><span class="minus">−</span> {{ t("files.edit.diskSide") }} <span class="strip-sep">·</span> <span class="plus">+</span> {{ t("files.edit.mineSide") }}</span>
        <span v-else-if="notice.kind === 'changed'" class="strip-text"><b>{{ t(notice.gone ? "files.edit.gone" : "files.edit.changed") }}</b></span>
        <span v-else-if="notice.kind === 'save'" class="strip-text"><b>{{ t("files.edit.notSaved") }}</b> {{ t(notice.gone ? "files.edit.whyGone" : "files.edit.whyChanged") }}</span>
        <span v-else class="strip-text"><b>{{ t("files.edit.notSaved") }}</b> {{ buffer.error ? t(REFUSALS[buffer.error]) : "" }}</span>
        <button v-if="notice.disk && notice.kind !== 'compare'" type="button" class="control strip-btn" data-h="btn" data-ghostbtn @click="handKeyboard(() => (buffer!.compare = true))"><Icon name="diff" :size="12" />{{ t("files.edit.compare") }}</button>
        <button v-if="notice.disk && notice.kind !== 'error'" type="button" class="control strip-btn" data-h="btn" data-ghostbtn @click="stripDone(takeDisk(buffer))">{{ t("files.edit.takeDisk") }}</button>
        <button v-if="notice.kind === 'save' || notice.kind === 'compare' || (notice.kind === 'changed' && notice.gone)" type="button" class="control strip-btn" data-h="btn" :data-primary="notice.kind === 'compare' ? '' : undefined" :data-tone="notice.kind === 'save' ? 'bad' : undefined" @click="stripDone(saveBuffer(files.path, buffer.file, true))">{{ t(notice.kind === "save" ? "files.edit.overwrite" : "files.edit.saveMine") }}</button>
        <button
          v-if="notice.kind !== 'save'"
          type="button"
          class="icon strip-x"
          data-h="btn"
          data-quiet
          :aria-label="t(notice.kind === 'changed' ? 'files.edit.keepMine' : 'common.close')"
          :title="t(notice.kind === 'changed' ? 'files.edit.keepMine' : 'common.close')"
          @click="stripDone(notice.kind === 'compare' ? (buffer.compare = false) : notice.kind === 'error' ? (buffer.error = null) : keepMine(buffer))"
        >
          <Icon name="close" :size="11" />
        </button>
      </div>
      <CommitView v-if="commit" :key="commit" :files="files" :id="commit" />
      <template v-else-if="editorShown || compared">
        <DiffView v-if="compared" :lines="compared" :palette="[]" :tokens="null" />
        <div v-if="editorShown" v-show="!compared" :class="['edit-area', { split: splitting }]">
          <CodeEditor ref="editor" :files="files" :file="active" :view="writable && view?.kind === 'text' ? view : null" :palette="palette" :tokens="tokens" :gutter="gutter" @line="pickLine" @text="liveText = $event" @top="editorTop = $event" />
          <MarkdownView v-if="splitting" :key="active" :files="files" :file="active" :text="previewText" :current="current" :follow="editorTop" class="beside" @line="pickLine" @opened="linkClicks.arm" />
        </div>
      </template>
      <div v-else-if="view === undefined" class="state"><Spinner /></div>
      <!-- A file gone from the folder (deleted, in Source control): its changes, if Git has them. -->
      <DiffView v-else-if="view === null && diffLines" :lines="diffLines" :palette="[]" :tokens="null" />
      <div v-else-if="view === null" class="state">{{ t("files.unreadable") }}</div>
      <!-- A picture: itself, at once; what it is and its buttons in the status bar. -->
      <ImageView v-else-if="pictureShown" :key="active" :files="files" :file="active" @info="picture = $event" />
      <div v-else-if="view.kind !== 'text'" class="state big">
        <Icon name="file" :size="34" />
        <span class="state-name">{{ name(active) }}</span>
        <span class="state-sub">{{ t(view.kind === "binary" ? "files.binary" : "files.large", { size: sizeText(view.size) }) }}</span>
        <span class="state-actions">
          <button type="button" class="control" data-h="btn" @click="openInEditor"><Icon name="editor" :size="13" />{{ t("common.openInEditor") }}</button>
          <button type="button" class="control" data-h="btn" data-ghostbtn @click="api.explorerReveal(files.path, active)">{{ revealLabel }}</button>
        </span>
      </div>
      <MarkdownView v-else-if="previewing && previewKind === 'markdown'" ref="drawnMarkdown" :key="active" :files="files" :file="active" :text="text" :current="current" @line="pickLine" @opened="linkClicks.arm" />
      <ImageView v-else-if="previewing && previewKind === 'svg'" :key="active" :files="files" :file="active" />
      <DiffView v-else-if="mode === 'diff' && diffLines" :lines="diffLines" :palette="palette" :tokens="tokens" @line="showLine" />
      <CodeView v-else ref="code" :text="text" :palette="palette" :tokens="tokens" :gutter="gutter" :current="current" @line="pickLine" />

      <Teleport :to="statusTo || 'body'" :disabled="!statusTo" defer>
      <div class="status">
        <span class="grow"></span>
        <template v-if="editorShown && buffer && caret">
          <button type="button" class="item cell" :title="t('files.edit.goto')" @click="editor?.openGoto()">{{ t("files.edit.caret", { line: caret.line, column: caret.column }) }}<template v-if="caret.picked > 1"> · {{ t("files.edit.carets", { count: caret.picked }) }}</template></button>
          <button type="button" class="item cell" :title="t('files.edit.indent')" @click="indentMenu">{{ buffer.indent === "\t" ? t("files.edit.tabs") : t("files.edit.spaces", { count: buffer.indent.length }) }}</button>
          <button type="button" class="item cell" :title="t('files.edit.eol')" @click="setEol(buffer, buffer.eol === '\n' ? '\r\n' : '\n')">{{ buffer.eol === "\n" ? "LF" : "CRLF" }}</button>
          <span class="item">{{ buffer.bom ? "UTF-8 BOM" : "UTF-8" }}</span>
          <span class="item">{{ languageName }}</span>
          <button v-if="diffLines && view?.kind === 'text'" type="button" data-h="btn" data-ghostbtn class="diff" :aria-label="t('files.view.diffCount', { added: counts.added, removed: counts.removed })" @click="switchMode('diff')">
            <Icon name="diff" :size="12" />{{ t("files.view.diff") }}<span class="count"><span class="plus">+{{ counts.added }}</span> <span class="minus">−{{ counts.removed }}</span></span><span class="blocks" aria-hidden="true"><b v-for="k in 5" :key="k" :class="k <= addedBlocks ? 'a' : 'd'"></b></span>
          </button>
        </template>
        <span v-else-if="!writable" class="item"><Icon name="lock" :size="11" />{{ t("files.readOnly") }}</span>
        <template v-if="pictureShown && view">
          <span class="item">{{ pictureType }}</span>
          <span v-if="pictureNow" class="item">{{ t("files.pixels", { width: pictureNow.width, height: pictureNow.height }) }}</span>
          <span class="item">{{ sizeText(view.size) }}</span>
          <span v-if="pictureNow?.zoomable" class="item">{{ percent(pictureNow.zoom) }}</span>
        </template>
        <template v-else-if="view?.kind === 'text' && !editorShown">
          <span class="item">{{ languageName }}</span>
          <span class="item">{{ view.lossy ? t("files.notUtf8") : "UTF-8" }}</span>
          <span class="item">{{ t("files.lines", { count: lineCount }) }}</span>
          <!-- What Git changed in the file: pressed, its changes in place of the file; again, the file. -->
          <button
            v-if="diffLines"
            type="button"
            data-h="btn"
            :data-primary="mode === 'diff' ? '' : undefined"
            :data-ghostbtn="mode === 'diff' ? undefined : ''"
            :class="['diff', { on: mode === 'diff' }]"
            :aria-pressed="mode === 'diff'"
            :aria-label="t('files.view.diffCount', { added: counts.added, removed: counts.removed })"
            @click="switchMode(mode === 'diff' ? 'file' : 'diff')"
          >
            <Icon name="diff" :size="12" />{{ t("files.view.diff") }}<span class="count"><span class="plus">+{{ counts.added }}</span> <span class="minus">−{{ counts.removed }}</span></span><span class="blocks" aria-hidden="true"><b v-for="k in 5" :key="k" :class="k <= addedBlocks ? 'a' : 'd'"></b></span>
          </button>
        </template>
        <span v-if="commit" class="item mono">{{ commit.slice(0, 12) }}</span>
        <template v-if="!commit">
          <button v-if="buffer?.dirty" type="button" class="open save" data-h="btn" data-primary :disabled="buffer.saving" :title="`${t('common.save')} (${isMac ? '⌘S' : 'Ctrl+S'})`" @click="save">
            {{ t("common.save") }}<span class="key">{{ isMac ? "⌘S" : "Ctrl+S" }}</span>
          </button>
          <button v-if="editorShown" type="button" class="icon" data-h="btn" data-quiet :aria-label="current ? t('files.openAt', { line: current }) : t('common.openInEditor')" :title="current ? t('files.openAt', { line: current }) : t('common.openInEditor')" @click="openInEditor"><Icon name="editor" :size="13" /></button>
          <button v-else type="button" class="open" data-h="btn" data-ghostbtn @click="openInEditor"><Icon name="editor" :size="12" />{{ current ? t("files.openAt", { line: current }) : t("common.openInEditor") }}</button>
          <button type="button" class="icon" data-h="btn" data-quiet :aria-label="revealLabel" :title="revealLabel" @click="api.explorerReveal(files.path, active)"><Icon name="folder" :size="13" /></button>
          <button type="button" class="icon" data-h="btn" data-quiet :aria-label="t('files.copyPath')" :title="t('files.copyPath')" @click="copyPath"><Icon name="copy" :size="13" /></button>
        </template>
      </div>
      </Teleport>
    </template>
    <!-- No tab open: what to do, in the middle of the room the file takes. -->
    <div v-else class="state big placeholder">
      <Icon name="files" :size="34" class="placeholder-ico" />
      <span class="state-sub">{{ t("files.pick") }}</span>
    </div>
  </div>
</template>

<style scoped src="../detail/detail.css"></style>
<style scoped>
/* On the window's glass: the tabs as a list of the kit's, the path under them, the file on a
   screen of its own, the bar at the foot (in the window's status bar). */
.viewer {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  outline: none;
}

.tabs {
  height: 34px;
  flex-shrink: 0;
  display: flex;
  align-items: flex-end;
  gap: 2px;
  padding: 0 2px;
  overflow-x: auto;
  overflow-y: hidden;
  scrollbar-width: none;
}

/* Its right end, as the path's, a step in from the window's frame the file's screen runs to. */
.tabs-wrap {
  position: relative;
  flex-shrink: 0;
  margin-right: 8px;
}

/* Where tabs go on past an edge, they fade out under its arrow. */
.tabs-wrap.fade-left .tabs {
  mask-image: linear-gradient(to right, transparent 8px, #000 44px);
}

.tabs-wrap.fade-right .tabs {
  mask-image: linear-gradient(to left, transparent 8px, #000 44px);
}

.tabs-wrap.fade-left.fade-right .tabs {
  mask-image: linear-gradient(to right, transparent 8px, #000 44px, #000 calc(100% - 44px), transparent calc(100% - 8px));
}

.tabs::-webkit-scrollbar {
  display: none;
}

.tab-arrow {
  position: absolute;
  top: 6px;
  z-index: 1;
  width: 24px;
  height: 24px;
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 0;
  border: 0;
  background: transparent;
  color: var(--text-subtle);
}

.tab-arrow:hover {
  color: var(--text-strong);
}

.tab-arrow.left {
  left: 0;
}

.tab-arrow.right {
  right: 0;
}

.tab {
  display: flex;
  align-items: center;
  flex-shrink: 0;
  height: 28px;
  max-width: 220px;
  border-radius: 5px;
  cursor: pointer;
}

.tab-label {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
  height: 100%;
  padding: 0 4px 0 10px;
  font-size: 12px;
  color: var(--text-subtle);
}

.tab:hover .tab-label {
  color: var(--text);
}

.tab.on .tab-label {
  color: var(--text-strong);
}

.tab-label:focus-visible {
  outline-offset: -2px;
}

.ico {
  flex-shrink: 0;
  color: var(--text-faint);
}

/* A file's own icon (FileIcon, 16 px), its ink where the commit glyph's is. */
.fico {
  margin: 0 -1px 0 -2px;
}

.tab-name {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

/* The preview tab, VS Code's: the next file a click opens takes its place. */
.tab-name.preview {
  font-style: italic;
}

.tab-dir {
  flex-shrink: 0;
  font-size: 10.5px;
  color: var(--text-faint);
  white-space: nowrap;
}

.x {
  width: 18px;
  height: 18px;
  margin-right: 4px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  padding: 0;
  border: 0;
  background: transparent;
  color: var(--text-subtle);
  opacity: 0;
}

.tab.on .x,
.tab:hover .x,
.x:focus-visible {
  opacity: 1;
}

.x:hover {
  color: var(--text-strong);
}

/* A file with changes not saved: a dot where its × is, the × under the pointer, as VS Code's. */
.x.unsaved {
  opacity: 1;
}

.x .dot {
  width: 8px;
  height: 8px;
  border-radius: 50%;
  background: var(--text-soft);
}

.x.unsaved .close-ico,
.x.unsaved:hover .dot,
.tab:hover .x.unsaved .dot {
  display: none;
}

.x.unsaved:hover .close-ico,
.tab:hover .x.unsaved .close-ico {
  display: block;
}

.tabs-rest {
  flex: 1;
}

.crumbs {
  height: 26px;
  flex-shrink: 0;
  display: flex;
  align-items: center;
  gap: 2px;
  padding: 0 8px 0 10px;
}

.crumbs .eye {
  width: 26px;
  height: 22px;
  flex-shrink: 0;
  padding: 0;
  background: transparent;
}

.crumbs .eye.on {
  color: var(--text-strong);
}

/* Too large to preview: dimmed, its tooltip says why. */
.crumbs .eye.off,
.crumbs .eye.off:hover {
  color: var(--text-muted);
  opacity: 0.4;
}

.trail {
  flex: 1;
  min-width: 0;
  display: flex;
  align-items: center;
  overflow: hidden;
  white-space: nowrap;
}

.sep {
  flex-shrink: 0;
  margin: 0 2px;
  color: var(--text-faint);
  opacity: 0.6;
}

.crumb {
  height: 22px;
  padding: 1px 2px;
  border: 0;
  border-radius: 3px;
  background: transparent;
  font: inherit;
  font-size: 11.5px;
  color: var(--text-subtle);
  white-space: nowrap;
}

button.crumb:hover {
  color: var(--text);
}

.crumb.last {
  display: inline-flex;
  align-items: center;
  color: var(--text-soft);
  cursor: default;
}

/* Another file in: its face settles, a band of light passes down once (a fade alone, still). */
.viewer.scan > :is(.code-view, .diff-view, .commit-view, .markdown-view, .image-view, .state, .edit-area) {
  animation: files-scan 0.3s both cubic-bezier(0.2, 0.8, 0.2, 1);
}

.viewer.scan > :is(.code-view, .diff-view, .edit-area)::after {
  content: "";
  position: absolute;
  left: 0;
  right: 0;
  top: 0;
  height: 56px;
  z-index: 3;
  pointer-events: none;
  background: linear-gradient(180deg, transparent, rgba(220, 230, 250, 0.06), transparent);
  animation: files-band 0.55s both ease-out;
}

:root[data-theme="light"] .viewer.scan > :is(.code-view, .diff-view, .edit-area)::after {
  background: linear-gradient(180deg, transparent, rgba(20, 24, 32, 0.05), transparent);
}

:root.h-still .viewer.scan > * {
  animation: files-fade 0.15s both;
}

:root.h-still .viewer.scan > :is(.code-view, .diff-view, .edit-area)::after {
  display: none;
}

@keyframes files-scan {
  from {
    opacity: 0;
    transform: translateY(3px);
  }
}

@keyframes files-band {
  from {
    transform: translateY(-56px);
    opacity: 1;
  }
  to {
    transform: translateY(520px);
    opacity: 0;
  }
}

@keyframes files-fade {
  from {
    opacity: 0;
  }
}

/* The file's screen: opaque, square, from the kit's line beside the tree to the window's right edge
   and down to the status bar's line. */
.viewer > :is(.code-view, .diff-view, .edit-area) {
  position: relative;
}

/* The editor's room: the file's text, and a Markdown file's preview beside it once it is written. */
.edit-area {
  flex: 1;
  min-height: 0;
  display: flex;
  overflow: hidden;
}

.edit-area.split > :deep(.code-editor) {
  flex: 1 1 50%;
  min-width: 0;
  border-right: 1px solid var(--files-edge);
}

.edit-area > .beside {
  flex: 1 1 50%;
  min-width: 0;
}

/* What the disk did meanwhile, or why a save didn't write: a strip over the text until answered. */
.strip {
  flex-shrink: 0;
  display: flex;
  align-items: center;
  gap: 8px;
  min-height: 36px;
  margin: 0 2px 6px;
  padding: 0 6px 0 12px;
  border-radius: 6px;
  background: color-mix(in srgb, var(--warn) 9%, transparent);
  box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--warn) 28%, transparent);
  font-size: 12px;
  color: var(--text-soft);
}

.strip.save,
.strip.error {
  background: color-mix(in srgb, var(--crash) 9%, transparent);
  box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--crash) 30%, transparent);
}

.strip.compare {
  background: var(--bg-code-line);
  box-shadow: inset 0 0 0 1px var(--files-edge);
}

.strip b {
  font-weight: 600;
  color: var(--text-strong);
}

.strip-ico {
  flex-shrink: 0;
  color: var(--warn-text);
}

.strip.save .strip-ico,
.strip.error .strip-ico {
  color: var(--crash-text);
}

.strip.compare .strip-ico {
  color: var(--text-subtle);
}

.strip-text {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.strip-text .minus {
  color: var(--crash-text);
  font-family: var(--font-mono);
}

.strip-text .plus {
  color: var(--run-text);
  font-family: var(--font-mono);
}

.strip-sep {
  margin: 0 4px;
  color: var(--text-faint);
}

.strip-btn {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 26px;
  padding: 0 10px;
  font-size: 12px;
  flex-shrink: 0;
}

.strip-x {
  width: 24px;
  height: 24px;
  flex-shrink: 0;
}

.state {
  flex: 1;
  min-height: 0;
  display: flex;
  align-items: center;
  justify-content: center;
  font-size: 12.5px;
  color: var(--text-faint);
}

.state.big {
  flex-direction: column;
  gap: 8px;
  color: var(--text-subtle);
}

.state-name {
  font-size: 13px;
  font-weight: 600;
  color: var(--text);
}

.state-sub {
  font-size: 12px;
}

.placeholder {
  padding: 0 24px;
  text-align: center;
}

.placeholder-ico {
  color: var(--text-faint);
}

.placeholder .state-sub {
  font-size: 12.5px;
}

.state-actions {
  display: flex;
  gap: 6px;
  margin-top: 6px;
}

/* The bar at the foot, in the window's status bar after its branch: what it says in cells parted by
   a line, at its right end, its buttons the kit's. */
.status {
  flex: 1 1 auto;
  min-width: 0;
  height: 30px;
  display: flex;
  align-items: center;
  justify-content: flex-end;
  gap: 2px;
  font-size: 11.5px;
  color: var(--text-subtle);
  white-space: nowrap;
  overflow: hidden;
}

.status .item {
  display: inline-flex;
  align-items: center;
  flex-shrink: 0;
  gap: 5px;
  padding: 0 6px;
}

.status .item + .item {
  border-left: 1px solid var(--line);
}

.status .item :deep(svg) {
  color: var(--text-faint);
}

.status .mono {
  font-family: var(--font-mono);
}

/* What the status bar says of the editor that a click changes: the caret's place (⌃G), the
 * indentation, the line ending. */
.status .cell {
  height: 24px;
  border-top: 0;
  border-right: 0;
  border-bottom: 0;
  background: transparent;
  font: inherit;
  font-size: 11.5px;
  color: inherit;
  cursor: pointer;
}

.status .grow + .cell {
  border-left: 0;
}

.status .cell:hover {
  color: var(--text-strong);
}

.status .save {
  margin-right: 2px;
}

.status .save .key {
  margin-left: 6px;
  font-size: 10.5px;
  opacity: 0.65;
}

.status .grow {
  flex: 1;
}

/* The changes' switch, among what the bar says of the file: a ghost until pressed. */
.status .diff {
  display: inline-flex;
  align-items: center;
  flex-shrink: 0;
  gap: 5px;
  height: 24px;
  margin-left: 4px;
  padding: 0 9px;
  border: 0;
  background: transparent;
  font: inherit;
  font-size: 11.5px;
  color: var(--text-soft);
}

.status .diff:hover,
.status .diff.on {
  color: var(--text-strong);
}

.status .count {
  font-family: var(--font-mono);
  font-size: 10.5px;
}

/* GitHub's five blocks: how much of the change is added, how much removed. */
.status .blocks {
  display: inline-flex;
  gap: 1px;
  margin-left: 3px;
}

.status .blocks b {
  width: 5px;
  height: 5px;
  border-radius: 1px;
}

.status .blocks .a {
  background: var(--run);
  opacity: 0.85;
}

.status .blocks .d {
  background: var(--crash);
  opacity: 0.75;
}

.status .plus {
  color: var(--run-text);
}

.status .minus {
  color: var(--crash-text);
}

.status .open {
  display: inline-flex;
  align-items: center;
  flex-shrink: 0;
  gap: 5px;
  height: 24px;
  padding: 0 9px;
  border: 0;
  background: transparent;
  font: inherit;
  font-size: 11.5px;
  color: var(--text-soft);
}

.status .open:hover {
  color: var(--text-strong);
}

.status .icon {
  width: 24px;
  height: 24px;
  flex-shrink: 0;
}

.m-mod {
  color: var(--warn-text);
}

.m-new {
  color: var(--run-text);
}

.m-bad {
  color: var(--crash-text);
}

/* The kit's button over detail.css's: under GL its plate and light are the kit's, so the app's own
   ground and frame step back. */
:root.h-gl .icon[data-h="btn"],
:root.h-gl .icon[data-h="btn"]:hover:not(:disabled),
:root.h-gl .control[data-h="btn"],
:root.h-gl .control[data-h="btn"]:hover:not(:disabled) {
  border-color: transparent;
  background: transparent;
}
</style>
