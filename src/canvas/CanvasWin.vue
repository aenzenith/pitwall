<script setup lang="ts">
import { nextTick, onBeforeUnmount, onMounted, reactive, ref, watch } from "vue";

import Icon from "../components/Icon.vue";
import { canvasesHere } from "../lib/canvas";
import { floating, inFront, isInFront, under, type Rect } from "../lib/explorer";
import { EDGES, SIDE, useFloat } from "../lib/floatWin";
import { t } from "../lib/i18n";
import { COLLAPSED_HEIGHT } from "../lib/panel";
import { followKit, IN_EASE, letKitGo, stillMotion } from "../lib/winMotion";
import CanvasBar from "./CanvasBar.vue";
import CanvasDesk from "./CanvasDesk.vue";
import { asking, current, failed, first, link, listing, shell, show, shut } from "./desk";

/**
 * The canvases inside Pitwall's window: they float over its pages as a Files window does, among
 * those windows (files/FilesWindows). Put away it keeps its canvases, and what is picked and not
 * sent, as they stand. Windows shows them in a window of their own (CanvasApp; canvas.rs says why).
 */

const win = reactive({ open: false, maximized: false, rect: null as Rect | null, z: 0 });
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

function up(id: string | null): void {
  win.open = true;
  win.z = inFront();
  if (id) void show(id);
  else first();
  void nextTick(takeKeys);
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
  win.open = false;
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
  if (document.activeElement instanceof HTMLIFrameElement && root.value?.contains(document.activeElement)) raise();
}

onMounted(() => {
  floating.push(win);
  shell.hide = away;
  addEventListener("blur", onBlur);
  canvasesHere({
    show: up,
    toggle: () => (win.open ? away() : up(null)),
    place: () => (win.open ? win.z : null),
    close: () => (current.value !== null ? shut(current.value) : away()),
  });
});

onBeforeUnmount(() => {
  canvasesHere(null);
  removeEventListener("blur", onBlur);
  floating.splice(floating.indexOf(win), 1);
});

/* ---------- motion: it opens and closes in place, as a Files window ---------- */

function enter(el: Element, done: () => void): void {
  if (stillMotion()) return done();
  const motion = el.animate(
    [
      { transform: "translateY(6px)", opacity: 0 },
      { transform: "none", opacity: 1 },
    ],
    { duration: 150, easing: IN_EASE },
  );
  followKit(el, motion, false);
  motion.onfinish = motion.oncancel = done;
}

function leave(el: Element, done: () => void): void {
  if (stillMotion()) return done();
  const motion = el.animate(
    [
      { transform: "none", opacity: 1 },
      { transform: "translateY(4px)", opacity: 0 },
    ],
    { duration: 110, easing: "cubic-bezier(0.4, 0, 1, 1)", fill: "forwards" },
  );
  followKit(el, motion, true);
  motion.onfinish = motion.oncancel = done;
}

/** Hidden, not gone: whole again for the next time. */
function left(el: Element): void {
  for (const motion of el.getAnimations()) motion.cancel();
  letKitGo(el);
}
</script>

<template>
  <Transition :css="false" @enter="enter" @leave="leave" @after-leave="left">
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
      @pointerdown.capture="raise"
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
