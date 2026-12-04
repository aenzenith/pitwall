<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, shallowRef, watch } from "vue";

import Icon from "../../components/Icon.vue";
import StatusIcon from "../../components/StatusIcon.vue";
import { agentOn } from "../../lib/agents";
import { attachToChat, useChatLink } from "../../lib/chat/filesLink";
import { absolutePath, changesOf, closeFiles, closeShownTab, COMMIT_TAB, filesWindows, followGit, forgetFiles, minimizeFiles, openFile, peekFiles, raiseFiles, refreshFiles, toggleFolder, type FilesWin, type Rect } from "../../lib/explorer";
import { dirtyFiles, duplicate, followDisk, parentOf, startTreeEdit, type Buffer } from "../../lib/fileEdit";
import { gitLine } from "../../lib/format";
import { KIT } from "../../lib/hud/kit";
import { holding, moving } from "../../lib/holding";
import { t } from "../../lib/i18n";
import { useNativeMenu, type MenuEntry, type MenuPoint } from "../../lib/nativeMenu";
import { closeChord, isMac, isWindows, TITLE_BAR } from "../../lib/platform";
import { api, snapshot, visible } from "../../lib/store";
import FileTree from "./FileTree.vue";
import FileViewer from "./FileViewer.vue";
import SourceControl from "./SourceControl.vue";
import TrashDialog from "./TrashDialog.vue";

/**
 * A Files window: floats over the app's own window, never in the way of what is under it but
 * where it lies; moved by its bar, sized from any edge, filling the app at a double click on its
 * bar, folded into its entry in the sidebar. A click in it brings it in front of the others.
 * A text file is written in it (FileViewer's editor) and saved on the user's word; the tree's menu
 * makes, renames, copies and trashes files (lib/fileEdit).
 */
const props = defineProps<{ win: FilesWin }>();
const win = props.win;

const listed = computed(() => snapshot.value?.projects.find((p) => p.path === win.path) ?? null);
/** The project as it was last listed. */
const kept = shallowRef(listed.value);
watch(listed, (now) => now && (kept.value = now));
const unsaved = computed(() => dirtyFiles(win.path).length);
/** A project taken off the list (an editor's own project whose window closed) keeps its window
 * while its files hold changes not saved: they are never let go unasked. Nothing is read or
 * written for it meanwhile (the core holds a listed project's files alone). */
const project = computed(() => listed.value ?? (unsaved.value ? kept.value : null));
const files = computed(() => peekFiles(win.path));
const shown = computed(() => win.open && !win.minimized && !!project.value && !!files.value);

// A project taken off the list takes its files' window along, once nothing in it is unsaved.
watch(
  () => [snapshot.value?.projects.map((p) => p.path).join("\n"), unsaved.value],
  () => {
    if (snapshot.value && !project.value) forgetFiles(win.path);
  },
);

const revealLabel = computed(() => t(isMac ? "files.reveal.mac" : isWindows ? "files.reveal.windows" : "files.reveal.linux"));

/* ---------- where it floats ---------- */

const MIN_W = 520;
const MIN_H = 320;
/** Where the app's sidebar ends: the window first opens beside it. */
const SIDE = 232;

/** Where it first opens: beside the sidebar, centred, each window a step from the one before. */
function fallback(): Rect {
  const w = Math.min(960, Math.max(MIN_W, innerWidth - SIDE - 80));
  const h = Math.min(640, Math.max(MIN_H, innerHeight - 110));
  const step = 28 * win.cascade;
  const x = Math.max(SIDE + 16, Math.round((innerWidth - SIDE - w) / 2) + SIDE);
  const y = Math.max(40, Math.round((innerHeight - h) / 2));
  return { x: Math.min(x + step, Math.max(x, innerWidth - w - 8)), y: Math.min(y + step, Math.max(y, innerHeight - h - 8)), w, h };
}

/** Kept on screen: its bar always within reach, never under Windows' title bar (TitleBar). */
function clamp(rect: Rect): Rect {
  const w = Math.min(Math.max(rect.w, MIN_W), innerWidth - 16);
  const h = Math.min(Math.max(rect.h, MIN_H), innerHeight - 16);
  return { w, h, x: Math.min(Math.max(rect.x, 120 - w), innerWidth - 120), y: Math.min(Math.max(rect.y, TITLE_BAR), innerHeight - 44) };
}

const rect = computed(() => win.rect ?? fallback());
/** The app's window, for the frame that fills it. */
const viewport = reactive({ w: innerWidth, h: innerHeight });
/** Filled or not, always the same four sides, so a double click can slide them (`zooming`). */
const frame = computed<Rect>(() => (win.maximized ? { x: SIDE + 8, y: 8, w: viewport.w - SIDE - 16, h: viewport.h - 16 } : rect.value));
const style = computed(() => ({ left: `${frame.value.x}px`, top: `${frame.value.y}px`, width: `${frame.value.w}px`, height: `${frame.value.h}px` }));

/** The bar's double click: the window fills the app beside the sidebar, or goes back, its sides
 * sliding there (a real resize: the content is laid out again, never stretched). */
const zooming = ref(false);
let zoomTimer: number | undefined;
function toggleMax(): void {
  clearTimeout(zoomTimer);
  zooming.value = !matchMedia("(prefers-reduced-motion: reduce)").matches;
  KIT.touch(300);
  win.maximized = !win.maximized;
  zoomTimer = window.setTimeout(() => (zooming.value = false), 260);
}

type Edge = "n" | "s" | "e" | "w" | "ne" | "nw" | "se" | "sw";
const EDGES: Edge[] = ["n", "s", "e", "w", "ne", "nw", "se", "sw"];
let drag: { kind: "move" | Edge; x: number; y: number; from: Rect } | null = null;

function begin(event: PointerEvent, kind: "move" | Edge): void {
  if (event.button !== 0 || win.maximized) return;
  if (kind === "move" && (event.target as HTMLElement).closest("button")) return;
  drag = { kind, x: event.clientX, y: event.clientY, from: { ...rect.value } };
  (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
  event.preventDefault();
  holding(true);
  if (kind === "move") moving(true);
}

function move(event: PointerEvent): void {
  if (!drag) return;
  const dx = event.clientX - drag.x;
  const dy = event.clientY - drag.y;
  const r = { ...drag.from };
  if (drag.kind === "move") {
    r.x += dx;
    r.y += dy;
  } else {
    if (drag.kind.includes("e")) r.w = Math.max(MIN_W, drag.from.w + dx);
    if (drag.kind.includes("s")) r.h = Math.max(MIN_H, drag.from.h + dy);
    if (drag.kind.includes("w")) {
      r.w = Math.max(MIN_W, drag.from.w - dx);
      r.x = drag.from.x + drag.from.w - r.w;
    }
    if (drag.kind.includes("n")) {
      r.h = Math.max(MIN_H, drag.from.h - dy);
      r.y = drag.from.y + drag.from.h - r.h;
    }
  }
  win.rect = clamp(r);
}

function end(): void {
  drag = null;
  holding(false);
  moving(false);
}

const onResize = () => {
  viewport.w = innerWidth;
  viewport.h = innerHeight;
  if (win.rect) win.rect = clamp(win.rect);
};

/* ---------- the tree's width ---------- */

let split: { x: number; from: number } | null = null;

function beginSplit(event: PointerEvent): void {
  split = { x: event.clientX, from: win.tree };
  (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
  event.preventDefault();
  holding(true);
}

function endSplit(): void {
  split = null;
  holding(false);
}

function moveSplit(event: PointerEvent): void {
  if (split) win.tree = Math.min(Math.max(split.from + event.clientX - split.x, 160), rect.value.w - 300);
}

function splitKey(event: KeyboardEvent): void {
  const by = event.key === "ArrowLeft" ? -16 : event.key === "ArrowRight" ? 16 : 0;
  if (!by) return;
  event.preventDefault();
  win.tree = Math.min(Math.max(win.tree + by, 160), rect.value.w - 300);
}

/* ---------- what is shown, read again when it may have changed ---------- */

let timer: number | undefined;
function refreshSoon(): void {
  if (!shown.value || !files.value) return;
  clearTimeout(timer);
  const target = files.value;
  timer = window.setTimeout(() => void refreshFiles(target), 250);
}

// Git's state of the project moved (a save, a commit, a checkout): its marks and files again. As
// the window comes up out of the sidebar or anew, `showFiles` reads them again itself.
watch(() => JSON.stringify(project.value?.git ?? null), refreshSoon);
watch(visible, (on) => on && refreshSoon());

/* Git followed while the window is up and Pitwall shows: the marks read again (a file saved in
   the editor touches nothing the core watches), after a wait that grows with how long Git took
   (a few seconds in a small repository, half a minute at most in a large one), and what is shown
   read again only when they changed. Nothing while it is folded or closed, or Pitwall hidden. */
const FOLLOW_MIN = 3000;
const FOLLOW_MAX = 30_000;
let follow: number | undefined;
let alive = true;
const following = computed(() => shown.value && visible.value);

function followLater(wait: number): void {
  clearTimeout(follow);
  follow = window.setTimeout(() => void followNow(), wait);
}

async function followNow(): Promise<void> {
  follow = undefined;
  const target = files.value;
  if (!following.value || !target) return;
  const took = await followGit(target);
  // Off meanwhile, or brought up again and so already waiting for its next read.
  if (alive && following.value && follow === undefined) followLater(Math.min(Math.max(took * 20, FOLLOW_MIN), FOLLOW_MAX));
}

watch(following, (on) => (on ? followLater(FOLLOW_MIN) : clearTimeout(follow)), { immediate: true });

/* The open files followed on the disk while the window is up and Pitwall shows: their stamps asked
   for every two seconds, and one that moved read again (an agent's write shows in its tab, or in
   its strip when the tab holds changes not saved). */
const DISK_EVERY = 2000;
let diskTimer: number | undefined;

function followDiskLater(): void {
  clearTimeout(diskTimer);
  diskTimer = window.setTimeout(async () => {
    const target = files.value;
    if (!alive || !following.value || !target) return;
    if (listed.value) await followDisk(target);
    if (alive && following.value) followDiskLater();
  }, DISK_EVERY);
}

watch(following, (on) => (on ? followDiskLater() : clearTimeout(diskTimer)), { immediate: true });

onMounted(() => {
  addEventListener("resize", onResize);
  addEventListener("focus", refreshSoon);
});
onBeforeUnmount(() => {
  alive = false;
  removeEventListener("resize", onResize);
  removeEventListener("focus", refreshSoon);
  clearTimeout(timer);
  clearTimeout(follow);
  clearTimeout(diskTimer);
  clearTimeout(zoomTimer);
  if (root.value) KIT.paint(root.value, null);
});

/* ---------- menus and keys ---------- */

const menu = useNativeMenu();

/** A file's or a folder's menu; a tab's puts its own lines first (a commit's tab has those alone).
 * The tree's (`tree`) begins with making a file or a folder there, and ends with renaming,
 * duplicating and trashing; its bare ground's (`file` empty) makes one at the project's root. */
function itemMenu(at: MenuPoint, file: string, dir: boolean, head: MenuEntry[] = [], tree = false): void {
  const path = win.path;
  const entries: MenuEntry[] = [...head];
  if (file.startsWith(COMMIT_TAB)) return void menu.popup(at, entries);
  if (tree) {
    const into = dir ? file : parentOf(file);
    entries.push({ text: t("files.tree.newFile"), action: () => newEntry(into, "file") }, { text: t("files.tree.newFolder"), action: () => newEntry(into, "folder") });
    if (!file) return void menu.popup(at, entries);
  }
  if (entries.length) entries.push("separator");
  if (!dir) entries.push({ text: t("common.openInEditor"), action: () => void api.openReference(path, file, 1, null, true) });
  if (!dir && agentOn("claude")) entries.push({ text: t("chatSurface.files.attach"), action: () => attachToChat(path, file) });
  entries.push({ text: revealLabel.value, action: () => void api.explorerReveal(path, file) });
  entries.push("separator", { text: t("files.copyPath"), action: () => void api.copyText(absolutePath(path, file)) }, { text: t("files.copyRelative"), action: () => void api.copyText(file) });
  if (tree) {
    entries.push("separator", { text: t("files.tree.rename"), action: () => treeAct("rename", file, dir) });
    if (!dir) entries.push({ text: t("files.tree.duplicate"), action: () => treeAct("duplicate", file, dir) });
    entries.push({ text: t(isMac ? "files.trash.do.mac" : isWindows ? "files.trash.do.windows" : "files.trash.do.linux"), action: () => treeAct("trash", file, dir) });
  }
  void menu.popup(at, entries);
}

/** A new file or folder in `dir`: its name written in the tree, the folder opened for it. */
function newEntry(dir: string, kind: "file" | "folder"): void {
  const target = files.value;
  if (!target) return;
  win.side = "files";
  if (dir) toggleFolder(target, dir, true);
  startTreeEdit(target, { kind, dir });
}

/** What the tree's keys and menu do to a row: rename it there, copy it, or ask before trashing. */
function treeAct(act: "rename" | "duplicate" | "trash", file: string, dir: boolean): void {
  const target = files.value;
  if (!target || !file) return;
  if (act === "rename") startTreeEdit(target, { kind: "rename", path: file, dir });
  else if (act === "duplicate") void duplicate(target, file).then((copy) => copy && openFile(target, copy, true));
  else trashAsk.value = { path: file, dir, unsaved: dirtyFiles(win.path).filter((buffer) => buffer.file === file || buffer.file.startsWith(`${file}/`)) };
}

/** The tree's "Move to Trash", waiting for its yes. */
const trashAsk = shallowRef<{ path: string; dir: boolean; unsaved: Buffer[] } | null>(null);

/** A new file made in the tree: open, the keyboard in its text. */
function created(path: string): void {
  const target = files.value;
  if (!target) return;
  openFile(target, path, true);
  viewer.value?.focusSoon();
}

const tree = ref<InstanceType<typeof FileTree> | null>(null);
const viewer = ref<InstanceType<typeof FileViewer> | null>(null);

/** The window's link to the chat (lib/chat/filesLink): its file and lines, "Sohbete ekle", ⌥K. */
const root = ref<HTMLElement | null>(null);
const chat = useChatLink(win, root);

/** The kit's order of roots: a window's layer (60, under dialogs and menus), the one raised last
 * on top of the others by its rank among them. */
const kitZ = computed(() => 60 + filesWindows.filter((other) => other.z < win.z).length / 100);

/* ---------- the window's own light (the kit's painter) ---------- */

/** Brackets of light round the room the file takes, a flash as another file comes in, and the
 * status bar's hairline, faint. Drawn by the kit (GL only); nothing under its CSS glass. */
let flashPending = false;
let flashAt = -1;
watch(() => files.value?.active, (now, was) => (flashPending = !!now && now !== was));
// eslint-disable-next-line @typescript-eslint/no-explicit-any
function paintWindow(g: any): void {
  const el = root.value;
  if (!el) return;
  const crumbs = el.querySelector<HTMLElement>(".viewer .crumbs");
  const status = el.querySelector<HTMLElement>(".viewer .status");
  if (!crumbs || !status) return;
  const c = crumbs.getBoundingClientRect();
  const s = status.getBoundingClientRect();
  const w = s.width - 4;
  const h = s.top - c.bottom - 2;
  if (w < 40 || h < 40) return;
  if (flashPending) {
    flashPending = false;
    flashAt = g.time;
  }
  const fl = g.still || flashAt < 0 ? 0 : Math.max(0, 1 - (g.time - flashAt) / 0.6);
  if (fl > 0) g.animate();
  g.put(3, s.left + 2 + w / 2, c.bottom + 2 + h / 2, w / 2, h / 2, g.ink, (0.5 + 0.4 * fl) * g.ent, 2.5 + 3 * fl * fl, fl * 0.8, 15, 0, 0, 10);
  g.put(0, s.left + s.width / 2, s.top, s.width / 2, 0.25, g.ink, 0.12 * g.ent, 0, 1, 0);
}
watch(root, (now, was) => {
  if (was) KIT.paint(was, null);
  if (now) KIT.paint(now, paintWindow);
});

function onKey(event: KeyboardEvent): void {
  if (chat.key(event)) return;
  const mod = isMac ? event.metaKey : event.ctrlKey;
  if (!mod || event.defaultPrevented) return;
  if (event.altKey && !(event.code === "KeyS" && !event.shiftKey)) return;
  // VS Code's keys for its quick open and its search; here one box does both.
  if ((event.code === "KeyP" && !event.shiftKey) || (event.code === "KeyF" && event.shiftKey)) {
    event.preventDefault();
    win.side = "files";
    void nextTick(() => tree.value?.focusSearch());
  } else if (event.code === "KeyS" && !event.shiftKey) {
    // ⌘S the shown file, ⌥⌘S every file of the window (the editor takes them first when it has
    // the keyboard; here from a tab or the tree).
    event.preventDefault();
    if (event.altKey) viewer.value?.saveAll();
    else viewer.value?.save();
  } else if (event.code === "KeyF" && !event.shiftKey) {
    event.preventDefault();
    viewer.value?.openFind();
  } else if (event.code === "KeyV" && event.shiftKey && !(event.target as HTMLElement).closest("input, textarea")) {
    // VS Code's keys for a Markdown file's preview; here an SVG's too.
    event.preventDefault();
    viewer.value?.togglePreview();
  } else if (event.code === "KeyA" && !event.shiftKey && !(event.target as HTMLElement).closest("input, textarea, .selectable")) {
    // On a tab or the tree: nothing to select. The page's own Select All would take the text of
    // the app's window behind (the code and the preview take ⌘A first, for their own text).
    event.preventDefault();
  } else if (closeChord(event)) {
    // The tab shown closes, with none left this window; never the app's window behind it (the
    // Window menu's Close Window, WindowApp: `closeFront`). A held key closes nothing more.
    event.preventDefault();
    if (!event.repeat) closeShownTab(win);
  }
}

/* ---------- the side tabs: Files and Source control, as VS Code's activity bar ---------- */

/** What Git sees changed, on the Source control tab's badge. */
const changeCount = computed(() => (files.value ? changesOf(files.value).length : 0));

/** A tab shows its panel; the one shown, pressed again, hides it (the file takes the room). */
function pickSide(side: "files" | "scm"): void {
  win.side = win.side === side ? null : side;
  // Source control opened: what Git sees now, not at the follow's next read.
  if (win.side === "scm" && files.value) void followGit(files.value);
}

/* ---------- motion: it opens and closes in place, and folds into its sidebar entry and back ---------- */

const still = () => matchMedia("(prefers-reduced-motion: reduce)").matches;
/** The window comes back out of its sidebar entry (a click on it, the button, ⇧⌘E), not opened anew. */
let fromSide = false;

watch(
  () => win.minimized,
  (now, was) => {
    if (was && !now && win.open) fromSide = true;
  },
  { flush: "sync" },
);

/** Its entry in the sidebar, where it folds into and grows out of. */
function entry(): DOMRect {
  const drawn = document.querySelector<HTMLElement>(`.files-nav [data-files="${CSS.escape(win.path)}"]`);
  return drawn?.offsetWidth ? drawn.getBoundingClientRect() : new DOMRect(16, innerHeight / 2, SIDE - 32, 32);
}

/** The window's own box drawn as `to`: moved and scaled from its top left corner. */
function toward(from: DOMRect, to: DOMRect): string {
  return `translate(${to.left - from.left}px, ${to.top - from.top}px) scale(${to.width / from.width}, ${to.height / from.height})`;
}

/** The kit's glass and light follow the window's own motion: its rect, measured each frame while
 * the motion runs, and its opacity as the root's alpha (`_hA`; `_hLeave` while it goes). */
type KitRoot = HTMLElement & { _hA?: number; _hLeave?: boolean };
function followKit(el: Element, motion: Animation, leaving: boolean): void {
  const root = el as KitRoot;
  root._hLeave = leaving;
  KIT.touch(400);
  const tick = () => {
    if (motion.playState !== "running") {
      if (!leaving) delete root._hA;
      KIT.dirty();
      return;
    }
    root._hA = Number(getComputedStyle(root).opacity);
    KIT.touch(120);
    requestAnimationFrame(tick);
  };
  tick();
}

function winEnter(el: Element, done: () => void): void {
  const growing = fromSide;
  fromSide = false;
  if (still()) return done();
  const box = el.getBoundingClientRect();
  const motion = growing
    ? el.animate(
        [
          { transformOrigin: "0 0", transform: toward(box, entry()), opacity: 0 },
          { transformOrigin: "0 0", transform: toward(box, entry()), opacity: 0.6, offset: 0.15 },
          { transformOrigin: "0 0", transform: "none", opacity: 1 },
        ],
        { duration: 280, easing: "cubic-bezier(0.2, 0.8, 0.2, 1)" },
      )
    : el.animate(
        [
          { transform: "scale(0.96)", opacity: 0 },
          { transform: "none", opacity: 1 },
        ],
        { duration: 180, easing: "cubic-bezier(0.2, 0.8, 0.2, 1)" },
      );
  motion.onfinish = done;
  motion.oncancel = done;
  followKit(el, motion, false);
}

function winLeave(el: Element, done: () => void): void {
  if (still()) return done();
  const box = el.getBoundingClientRect();
  const motion =
    win.minimized && win.open
      ? el.animate(
          [
            { transformOrigin: "0 0", transform: "none", opacity: 1 },
            { transformOrigin: "0 0", transform: toward(box, entry()), opacity: 0.5, offset: 0.85 },
            { transformOrigin: "0 0", transform: toward(box, entry()), opacity: 0 },
          ],
          { duration: 260, easing: "cubic-bezier(0.5, 0, 0.75, 0)", fill: "forwards" },
        )
      : el.animate(
          [
            { transform: "none", opacity: 1 },
            { transform: "scale(0.97)", opacity: 0 },
          ],
          { duration: 140, easing: "ease-in", fill: "forwards" },
        );
  motion.onfinish = done;
  motion.oncancel = done;
  followKit(el, motion, true);
}
</script>

<template>
  <!-- `appear`: a new window is mounted already shown, and opens with the same motion. -->
  <Transition :css="false" appear @enter="winEnter" @leave="winLeave">
    <section
      v-if="shown && project && files"
      ref="root"
      :class="['files-win', { max: win.maximized, zooming }]"
      :style="[style, { zIndex: win.z }]"
      data-hroot="window"
      data-h="pane"
      :data-cut="win.maximized ? '0' : '10 10 10 10'"
      :data-z="kitZ"
      :aria-label="t('files.window', { name: project.name })"
      @keydown="onKey"
      @contextmenu="chat.menu"
      @pointerdown.capture="raiseFiles(win)"
      @focusin="raiseFiles(win)"
    >
      <header class="bar" @pointerdown="begin($event, 'move')" @pointermove="move" @pointerup="end" @pointercancel="end" @dblclick="toggleMax">
        <StatusIcon :project="project" ring="transparent" />
        <span class="title">{{ project.name }}</span>
        <span class="sub">{{ t("files.title") }}</span>
        <span v-if="project.git" class="branch">{{ gitLine(project.git) }}</span>
        <span class="grow"></span>
        <button type="button" class="icon small" data-h="btn" data-quiet :aria-label="t('files.minimize')" :title="t('files.minimize')" @click="minimizeFiles(win)"><Icon name="minus" :size="14" /></button>
        <button type="button" class="icon small" data-h="btn" data-quiet :aria-label="t('common.close')" :title="t('common.close')" @click="closeFiles(win.path)"><Icon name="close" :size="13" /></button>
      </header>

      <div class="body">
        <nav class="activity" data-h="list" :aria-label="t('scm.sideTabs')">
          <button type="button" data-h="row" :class="['side-tab', { on: win.side === 'files' }]" :aria-pressed="win.side === 'files'" :aria-label="t('files.title')" :title="t('files.title')" @click="pickSide('files')">
            <Icon name="files" :size="19" />
          </button>
          <button type="button" data-h="row" :class="['side-tab', { on: win.side === 'scm' }]" :aria-pressed="win.side === 'scm'" :aria-label="t('scm.title')" :title="t('scm.title')" @click="pickSide('scm')">
            <Icon name="source-control" :size="19" />
            <span v-if="changeCount" class="badge" aria-hidden="true">{{ changeCount > 99 ? "99+" : changeCount }}</span>
          </button>
        </nav>
        <FileTree
          v-if="win.side === 'files'"
          ref="tree"
          :files="files"
          :style="{ width: `${win.tree}px` }"
          class="tree"
          data-h="pane"
          data-cut="7 7 7 7"
          @menu="(at, file, dir) => itemMenu(at, file, dir, [], true)"
          @act="treeAct"
          @created="created"
        />
        <SourceControl v-else-if="win.side === 'scm'" :files="files" :project="project" :style="{ width: `${win.tree}px` }" v-model:split="win.scmSplit" class="tree" data-h="pane" data-cut="7 7 7 7" @menu="(event, file) => itemMenu(event, file, false)" />
        <div
          v-if="win.side"
          class="split"
          role="separator"
          aria-orientation="vertical"
          tabindex="0"
          :aria-label="t('files.resizeTree')"
          :aria-valuenow="win.tree"
          @pointerdown="beginSplit"
          @pointermove="moveSplit"
          @pointerup="endSplit"
          @pointercancel="endSplit"
          @keydown="splitKey"
        ></div>
        <FileViewer ref="viewer" :files="files" :reveal-label="revealLabel" @menu="(event, file, head) => itemMenu(event, file, false, head)" />
      </div>

      <template v-if="!win.maximized">
        <span v-for="edge in EDGES" :key="edge" :class="['edge', edge]" aria-hidden="true" @pointerdown="begin($event, edge)" @pointermove="move" @pointerup="end" @pointercancel="end"></span>
      </template>
    </section>
  </Transition>
  <TrashDialog v-if="trashAsk && files" :files="files" :path="trashAsk.path" :dir="trashAsk.dir" :unsaved="trashAsk.unsaved" @close="trashAsk = null" />
</template>

<style scoped src="../detail/detail.css"></style>
<style scoped>
/* A pane of the kit's glass (`data-h="pane"`, cut 10): its ground, edge and light are the kit's, in
   GL or in its CSS glass. The code inside stands on a screen of its own (`--bg-log` here), in the
   night's or the dusk's muted tones. */
.files-win {
  --bg-log: #080a0e;
  --bg-diff-add: #0c1712;
  --bg-diff-del: #180d0e;
  --bg-code-line: #0f1115;
  --bg-code-hit: rgba(255, 255, 255, 0.15);
  --bg-code-here: rgba(255, 255, 255, 0.3);
  --bg-code-select: rgba(120, 150, 210, 0.28);
  --files-edge: rgba(190, 205, 235, 0.1);
  --files-guide: rgba(255, 255, 255, 0.05);
  --files-tint: rgba(255, 255, 255, 0.055);
  --files-badge: rgba(226, 179, 64, 0.15);
  position: fixed;
  pointer-events: auto;
  display: flex;
  flex-direction: column;
  color: var(--text);
  /* Not `hidden`: that makes the window a scroll box of the few pixels its edges reach out, which
     a `scrollIntoView` inside would scroll. */
  overflow: clip;
}

:root[data-theme="light"] .files-win {
  --bg-log: #fbfbfc;
  --bg-diff-add: #e8f5ec;
  --bg-diff-del: #fbeceb;
  --bg-code-line: #f2f3f4;
  --bg-code-hit: rgba(20, 24, 32, 0.1);
  --bg-code-here: rgba(20, 24, 32, 0.2);
  --bg-code-select: rgba(60, 110, 200, 0.2);
  --files-edge: rgba(20, 24, 32, 0.1);
  --files-guide: rgba(20, 24, 32, 0.07);
  --files-tint: rgba(20, 24, 32, 0.06);
  --files-badge: rgba(201, 138, 0, 0.13);
}

/* The head is plain: no ground and no line of its own under it. */
.bar {
  height: 38px;
  flex-shrink: 0;
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 0 8px 0 15px;
  cursor: grab;
  white-space: nowrap;
}

.files-win.zooming {
  transition:
    left 240ms cubic-bezier(0.2, 0.8, 0.2, 1),
    top 240ms cubic-bezier(0.2, 0.8, 0.2, 1),
    width 240ms cubic-bezier(0.2, 0.8, 0.2, 1),
    height 240ms cubic-bezier(0.2, 0.8, 0.2, 1);
}

.files-win.max .bar {
  cursor: default;
}

.title {
  flex-shrink: 0;
  max-width: 34%;
  font-size: 13px;
  font-weight: 600;
  color: var(--text-strong);
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
}

.sub {
  font-size: 12px;
  color: var(--text-subtle);
}

.sub {
  white-space: nowrap;
}

.branch {
  min-width: 0;
  flex-shrink: 1;
  overflow: hidden;
  text-overflow: ellipsis;
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--text-faint);
}

.grow {
  flex: 1;
}

.body {
  flex: 1;
  min-height: 0;
  display: flex;
  padding: 0 10px 10px 4px;
}

/* The list of the tree's pane, on the window's glass beside it (cut 7). */
.tree {
  flex-shrink: 0;
  min-width: 0;
}

/* The kit's CSS glass (Sade, no WebGL 2): a pane inside the window is a tint, not glass again. */
:root:not(.h-gl) .tree {
  background: var(--fill);
  -webkit-backdrop-filter: none;
  backdrop-filter: none;
  box-shadow: inset 0 0 0 1px var(--line);
  border-radius: 6px;
}

/* VS Code's activity bar as a list of the kit's: the one shown takes its light. */
.activity {
  width: 46px;
  flex-shrink: 0;
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 4px;
  padding: 4px 0;
}

.side-tab {
  position: relative;
  width: 36px;
  height: 36px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  padding: 0;
  border: 0;
  border-radius: 6px;
  background: transparent;
  color: var(--text-subtle);
}

.side-tab:hover {
  color: var(--text);
}

.side-tab.on {
  color: var(--text-strong);
}

.badge {
  position: absolute;
  top: 3px;
  right: 1px;
  min-width: 15px;
  height: 14px;
  box-sizing: border-box;
  padding: 0 4px;
  border-radius: 7px;
  background: var(--files-badge);
  font-size: 9.5px;
  font-weight: 600;
  line-height: 14px;
  text-align: center;
  color: var(--warn-text);
}

/* The tree's edge to drag: a line only under the pointer or the keyboard. */
.split {
  position: relative;
  width: 7px;
  flex-shrink: 0;
  z-index: 1;
  cursor: col-resize;
}

.split::after {
  content: "";
  position: absolute;
  left: 3px;
  top: 10px;
  bottom: 10px;
  width: 1px;
  background: transparent;
  transition: background 0.15s;
}

.split:hover::after,
.split:focus-visible::after {
  background: var(--line);
}

.split:focus-visible {
  outline: none;
}

.edge {
  position: absolute;
  z-index: 3;
}

.edge.n,
.edge.s {
  left: 10px;
  right: 10px;
  height: 6px;
  cursor: ns-resize;
}

.edge.e,
.edge.w {
  top: 10px;
  bottom: 10px;
  width: 6px;
  cursor: ew-resize;
}

.edge.n {
  top: -3px;
}

.edge.s {
  bottom: -3px;
}

.edge.e {
  right: -3px;
}

.edge.w {
  left: -3px;
}

.edge.ne,
.edge.nw,
.edge.se,
.edge.sw {
  width: 12px;
  height: 12px;
}

.edge.ne {
  top: -4px;
  right: -4px;
  cursor: nesw-resize;
}

.edge.sw {
  bottom: -4px;
  left: -4px;
  cursor: nesw-resize;
}

.edge.nw {
  top: -4px;
  left: -4px;
  cursor: nwse-resize;
}

.edge.se {
  bottom: -4px;
  right: -4px;
  cursor: nwse-resize;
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
