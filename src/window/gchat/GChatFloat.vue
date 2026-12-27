<script setup lang="ts">
// Google Chat beside the work (the user's pick, 27 Dec: Y3 with Y1): a window over any page with a
// tab for each chat brought up in it. It stays while the user works elsewhere in Pitwall; put away,
// it folds into its row in the sidebar and keeps its tabs. A thread takes its whole place, and the
// way back.
import { computed, onBeforeUnmount, onMounted, reactive, ref, watch } from "vue";

import Icon from "../../components/Icon.vue";
import { floating, inFront, isInFront, under, type Rect } from "../../lib/explorer";
import { EDGES, SIDE, useFloat } from "../../lib/floatWin";
import { closeFloatTab, floatAsked, floatAt, floatOpen, floatTabs, openChat, rowOf } from "../../lib/gchat/store";
import { t } from "../../lib/i18n";
import { COLLAPSED_HEIGHT } from "../../lib/panel";
import { composing } from "../../lib/platform";
import { foldInto, growFrom, letKitGo, stillMotion } from "../../lib/winMotion";
import GAva from "./GAva.vue";
import GTalk from "./GTalk.vue";
import GThread from "./GThread.vue";

const win = reactive({ open: false, maximized: false, rect: null as Rect | null, z: 0 });
const root = ref<HTMLElement | null>(null);
const thread = ref("");

function fallback(room: { w: number; h: number }): Rect {
  const w = 430;
  const h = Math.max(380, Math.min(640, room.h - COLLAPSED_HEIGHT - 70));
  return { x: room.w - w - 20, y: Math.max(40, room.h - COLLAPSED_HEIGHT - 16 - h), w, h };
}
const { style, toggleMax, begin, move, end } = useFloat(win, root, { w: 340, h: 340 }, fallback);

function raise(): void {
  if (win.open && !isInFront(win.z)) win.z = inFront();
}
watch(floatAsked, () => {
  thread.value = "";
  win.z = inFront();
});
watch(
  floatOpen,
  (on) => {
    if (on) win.z = inFront();
    win.open = on;
  },
  { immediate: true },
);
watch(floatAt, () => (thread.value = ""));
const row = computed(() => rowOf(floatAt.value));

function away(): void {
  if (root.value?.contains(document.activeElement)) (document.activeElement as HTMLElement).blur();
  floatOpen.value = false;
}
function toPage(): void {
  const space = floatAt.value;
  if (!space) return;
  openChat(space);
  away();
}
function onKey(event: KeyboardEvent): void {
  if (event.defaultPrevented || composing(event)) return;
  if ((event.metaKey || event.ctrlKey) && !event.shiftKey && !event.altKey && event.code === "KeyW" && floatAt.value) {
    event.preventDefault();
    event.stopPropagation();
    closeFloatTab(floatAt.value);
  } else if (event.key === "Escape") {
    event.preventDefault();
    event.stopPropagation();
    if (thread.value) thread.value = "";
    else away();
  }
}
onMounted(() => floating.push(win));
onBeforeUnmount(() => floating.splice(floating.indexOf(win), 1));

function entry(): { el: HTMLElement | null; box: DOMRect } {
  const drawn = document.querySelector<HTMLElement>(".sidebar [data-gchat]");
  return drawn?.offsetWidth ? { el: drawn, box: drawn.getBoundingClientRect() } : { el: null, box: new DOMRect(16, innerHeight / 2, SIDE - 32, 32) };
}
function enter(el: Element, done: () => void): void {
  if (stillMotion()) return done();
  const at = entry();
  const motion = growFrom(el as HTMLElement, at.el, at.box, { cut: "10 10 10 10" });
  motion.onfinish = motion.oncancel = done;
}
function leave(el: Element, done: () => void): void {
  if (stillMotion()) return done();
  const at = entry();
  const motion = foldInto(el as HTMLElement, at.el, at.box, { cut: "10 10 10 10" });
  motion.onfinish = motion.oncancel = done;
}
function left(el: Element): void {
  for (const motion of el.getAnimations()) motion.cancel();
  letKitGo(el);
}
</script>

<template>
  <Transition :css="false" @enter="enter" @leave="leave" @after-leave="left" @leave-cancelled="left">
    <section
      v-if="win.open && floatAt"
      ref="root"
      class="gchat-win"
      :style="[style, { zIndex: win.z }]"
      tabindex="-1"
      data-hroot="window"
      data-h="pane"
      :data-cut="win.maximized ? '0' : '10 10 10 10'"
      :data-z="60 + under(win.z) / 100"
      :aria-label="t('gchat.page')"
      @keydown="onKey"
      @pointerdown.capture="raise"
      @focusin="raise"
    >
      <header class="tabs" @pointerdown="begin($event, 'move')" @pointermove="move" @pointerup="end" @pointercancel="end" @dblclick="toggleMax">
        <div class="tl" role="tablist">
          <button v-for="space in floatTabs" :key="space" type="button" role="tab" class="tb" data-h="btn" data-cut="4" :data-sel="space === floatAt ? '1' : undefined" :aria-selected="space === floatAt" :title="rowOf(space)?.title" @click="floatAt = space" @auxclick.middle="closeFloatTab(space)">
            <GAva :row="rowOf(space)" :size="20" /><span v-if="space === floatAt">{{ rowOf(space)?.title }}</span><b v-else-if="rowOf(space)?.unread">{{ rowOf(space)?.unread }}</b>
          </button>
        </div>
        <button v-if="floatTabs.length > 1" type="button" class="ib" data-h="btn" data-quiet :title="t('gchat.float.closeTab')" :aria-label="t('gchat.float.closeTab')" @click="floatAt && closeFloatTab(floatAt)"><Icon name="minus" :size="13" /></button>
        <button type="button" class="ib" data-h="btn" data-quiet :title="t('gchat.float.toPage')" :aria-label="t('gchat.float.toPage')" @click="toPage"><Icon name="sidebar" :size="14" /></button>
        <button type="button" class="ib" data-h="btn" data-quiet :title="t('common.close')" :aria-label="t('common.close')" @click="away"><Icon name="close" :size="13" /></button>
      </header>
      <i class="hr" data-h="rule" data-k="1.25" aria-hidden="true"></i>
      <GThread v-if="thread && row" :key="thread" class="whole" :thread="thread" :space="row.space" @close="thread = ''" />
      <GTalk v-else :key="floatAt" :space="floatAt" small :z="60.005 + under(win.z) / 100" @thread="thread = $event" />
      <template v-if="!win.maximized"><span v-for="edge in EDGES" :key="edge" :class="['edge', edge]" aria-hidden="true" @pointerdown="begin($event, edge)" @pointermove="move" @pointerup="end" @pointercancel="end"></span></template>
    </section>
  </Transition>
</template>

<style scoped src="../mail/reset.css"></style>
<style scoped>
.gchat-win {
  position: fixed;
  display: flex;
  flex-direction: column;
  color: var(--text);
  font-size: 13px;
  line-height: 1.5;
  pointer-events: auto;
  overflow: clip;
  outline: none;
}
.tabs {
  flex-shrink: 0;
  display: flex;
  align-items: center;
  gap: 2px;
  padding: 10px 9px 6px 12px;
  cursor: grab;
}
.tl {
  flex: 1;
  min-width: 0;
  display: flex;
  gap: 5px;
}
.tb {
  min-width: 32px;
  display: inline-flex;
  align-items: center;
  gap: 7px;
  height: 30px;
  padding: 0 8px 0 5px;
  font-size: 12.5px;
  color: var(--text-strong);
}
.tb > span:last-child:not(.ava) {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.tb b {
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--run-text);
}
.ib {
  width: 26px;
  height: 26px;
  flex-shrink: 0;
  display: grid;
  place-items: center;
  padding: 0;
  color: var(--text-muted);
}
.whole {
  flex: 1;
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
  right: -4px;
  bottom: -4px;
  cursor: nwse-resize;
}
/* Under the head: what scrolls ends at a line, not in the air. */
.hr {
  flex-shrink: 0;
}
</style>
