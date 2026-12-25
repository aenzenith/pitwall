<script setup lang="ts">
import { nextTick, onBeforeUnmount, onMounted, reactive, ref, watch } from "vue";

import Icon from "../components/Icon.vue";
import { canvasesHere, canvasesOpen } from "../lib/canvas";
import { floating, frontFiles, inFront, isInFront, under, type Rect } from "../lib/explorer";
import { EDGES, outsidePress, SIDE, useFloat } from "../lib/floatWin";
import { t } from "../lib/i18n";
import { COLLAPSED_HEIGHT } from "../lib/panel";
import { snapshot } from "../lib/store";
import { foldInto, growFrom, letKitGo, stillMotion } from "../lib/winMotion";
import CanvasBar from "./CanvasBar.vue";
import CanvasDesk from "./CanvasDesk.vue";
import { asking, current, failed, first, link, listing, pressed, reload, shell, show, shut } from "./desk";

/**
 * The canvases inside Pitwall's window: they float over its pages as a Files window does, among
 * those windows (files/FilesWindows), and folds into its row in the sidebar as they do. Put away it
 * keeps its canvases, and what is picked and not sent, as they stand. Windows shows them in a window
 * of their own (CanvasApp; canvas.rs says why).
 */

const win = reactive({ open: false, maximized: false, rect: null as Rect | null, z: 0 });
watch(
  () => win.open,
  (on) => (canvasesOpen.value = on),
);
const root = ref<HTMLElement | null>(null);
const desk = ref<InstanceType<typeof CanvasDesk> | null>(null);

const MIN_W = 640;
const MIN_H = 360;
/** Under the traffic lights' row, and over the terminal panel's (fallback). */
const TOP = 36;

/** Where it first opens: beside the sidebar, with as much room as a page needs. */
function fallback(room: { w: number; h: number }): Rect {
  const w = Math.min(1320, Math.max(MIN_W, room.w - SIDE - 32));
  const h = Math.max(MIN_H, room.h - TOP - COLLAPSED_HEIGHT - 8);
  return { x: Math.max(8, Math.round((room.w - SIDE - w) / 2) + SIDE), y: TOP, w, h };
}

const { style, toggleMax, begin, move, end } = useFloat(win, root, { w: MIN_W, h: MIN_H }, fallback);

function raise(): void {
  if (win.open && !isInFront(win.z)) win.z = inFront();
}

function up(id: string | null, unasked = false): void {
  const behind = unasked && win.open && current.value !== null;
  if (unasked && !win.open) holdKeys();
  if (!unasked) letKeysGo();
  // The one being looked at stays where it is among the windows; it only gets a tab more.
  if (!behind) win.z = inFront();
  win.open = true;
  if (id) void show(id, behind);
  else first();
  if (!unasked) void nextTick(takeKeys);
}

/* A canvas that opened by itself takes no keyboard: should its page reach for it (a field that
   focuses itself), what the user was typing in has it back, until they come to the window. */
let typing: Element | null = null;
let held = false;
/** A press in the page is told a moment after the keyboard went into it. */
const TOLD_MS = 60;

function holdKeys(): void {
  typing = document.activeElement;
  held = true;
}

function letKeysGo(): void {
  held = false;
  typing = null;
}

function press(): void {
  letKeysGo();
  raise();
}
watch(pressed, press);

/** The page took the keyboard and nobody pressed anything in it. */
function giveBack(frame: HTMLElement): void {
  if (!held || document.activeElement !== frame) return;
  frame.blur();
  window.focus();
  if (typing instanceof HTMLElement && typing.isConnected) typing.focus({ preventScroll: true });
}

/** Its keys (⌘↵, ⌘W, Esc) work from the start, and still do once what held the keyboard in it went. */
function takeKeys(): void {
  root.value?.focus({ preventScroll: true });
}
watch([asking, listing, current, link, failed], () => {
  if (!win.open || !root.value?.contains(document.activeElement)) return;
  void nextTick(() => win.open && document.activeElement === document.body && takeKeys());
});

function away(): void {
  // The keyboard goes back to the page under it.
  if (root.value?.contains(document.activeElement)) (document.activeElement as HTMLElement).blur();
  letKeysGo();
  // Hidden with its question up, that modal would hold the page under it.
  asking.value = null;
  win.open = false;
}

/** A click anywhere else in Pitwall puts it away, unless Settings › Files and canvases turns that off. */
function outside(event: PointerEvent): void {
  if (win.open && snapshot.value?.settings.canvasFoldOutside !== false && outsidePress(event)) away();
}

function onKey(event: KeyboardEvent): void {
  if (event.defaultPrevented) return;
  desk.value?.onKey(event);
  if (event.key !== "Escape") return;
  // An Escape here is this window's, not the page's under it.
  event.stopPropagation();
  if (document.activeElement === document.body) takeKeys();
}

/** A press in a canvas is heard by its frame alone: the keyboard going into it tells of it. */
function onBlur(): void {
  const frame = document.activeElement;
  if (!(frame instanceof HTMLIFrameElement) || !root.value?.contains(frame)) return;
  if (held) window.setTimeout(giveBack, TOLD_MS, frame);
  else raise();
}

onMounted(() => {
  floating.push(win);
  shell.hide = away;
  addEventListener("blur", onBlur);
  document.addEventListener("pointerdown", outside, true);
  canvasesHere({
    show: up,
    // Under a Files window it comes in front first, as their own entries do.
    toggle: () => (!win.open ? up(null) : (frontFiles()?.z ?? 0) > win.z ? raise() : away()),
    place: () => (win.open ? win.z : null),
    close: () => (current.value !== null ? shut(current.value) : away()),
    reload,
  });
});

onBeforeUnmount(() => {
  canvasesHere(null);
  removeEventListener("blur", onBlur);
  document.removeEventListener("pointerdown", outside, true);
  canvasesOpen.value = false;
  floating.splice(floating.indexOf(win), 1);
});

/* ---------- motion: out of its row in the sidebar and back into it, as a Files window ---------- */

/** The row, and its box. */
function entry(): { el: HTMLElement | null; box: DOMRect } {
  const drawn = document.querySelector<HTMLElement>(".sidebar [data-canvases]");
  return drawn?.offsetWidth ? { el: drawn, box: drawn.getBoundingClientRect() } : { el: null, box: new DOMRect(16, innerHeight / 2, SIDE - 32, 32) };
}

const cut = (): string => (win.maximized ? "0" : "10 10 10 10");

function enter(el: Element, done: () => void): void {
  if (stillMotion()) return done();
  const at = entry();
  const motion = growFrom(el as HTMLElement, at.el, at.box, { cut: cut() });
  motion.onfinish = motion.oncancel = done;
}

function leave(el: Element, done: () => void): void {
  if (stillMotion()) return done();
  const at = entry();
  const motion = foldInto(el as HTMLElement, at.el, at.box, { cut: cut() });
  motion.onfinish = motion.oncancel = done;
}

/** Hidden, not gone: whole again for the next time. */
function left(el: Element): void {
  for (const motion of el.getAnimations()) motion.cancel();
  letKitGo(el);
}
</script>

<template>
  <Transition :css="false" @enter="enter" @leave="leave" @after-leave="left" @leave-cancelled="left">
    <!-- Hidden, never taken down: a canvas's frame would start its page over. -->
    <section
      v-show="win.open"
      ref="root"
      :class="['canvas-win', { max: win.maximized }]"
      :style="[style, { zIndex: win.z }]"
      tabindex="-1"
      data-hroot="window"
      data-h="pane"
      :data-cut="win.maximized ? '0' : '10 10 10 10'"
      :data-z="60 + under(win.z) / 100"
      :aria-label="t('canvas.title')"
      @keydown="onKey"
      @pointerdown.capture="press"
      @focusin="raise"
    >
      <header class="bar" @pointerdown="begin($event, 'move')" @pointermove="move" @pointerup="end" @pointercancel="end" @dblclick="toggleMax">
        <CanvasBar />
        <button type="button" class="shut" data-h="btn" data-quiet :aria-label="t('common.close')" :title="t('common.close')" @click="away"><Icon name="close" :size="13" /></button>
        <span class="line" data-h="rule" data-k="1.25" aria-hidden="true"></span>
      </header>
      <CanvasDesk ref="desk" />
      <template v-if="!win.maximized">
        <span v-for="edge in EDGES" :key="edge" :class="['edge', edge]" aria-hidden="true" @pointerdown="begin($event, edge)" @pointermove="move" @pointerup="end" @pointercancel="end"></span>
      </template>
    </section>
  </Transition>
</template>

<style scoped>
.canvas-win {
  position: fixed;
  pointer-events: auto;
  display: flex;
  flex-direction: column;
  color: var(--text);
  font-size: 13px;
  line-height: 1.5;
  overflow: clip;
  outline: none;
}

.canvas-win :deep(button) {
  border: 0;
  background: transparent;
}

.bar {
  position: relative;
  flex-shrink: 0;
  height: 38px;
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 0 8px 0 15px;
  font-size: 12px;
  cursor: grab;
}

.canvas-win.max .bar {
  cursor: default;
}

.line {
  position: absolute;
  left: 0;
  right: 0;
  bottom: 0;
}

.shut {
  flex-shrink: 0;
  width: 26px;
  height: 24px;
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
</style>
