<script setup lang="ts">
import { getCurrentWindow } from "@tauri-apps/api/window";
import type { UnlistenFn } from "@tauri-apps/api/event";
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";

import AgentMark from "../components/AgentMark.vue";
import Icon from "../components/Icon.vue";
import { openCanvases, waitsOnUser } from "../lib/canvas";
import { t } from "../lib/i18n";
import { closeChord, dragRegion, isMac, isWindows, keys } from "../lib/platform";
import { api, visible } from "../lib/store";
import TitleBar from "../window/TitleBar.vue";
import CanvasDecisions from "./CanvasDecisions.vue";
import CanvasList from "./CanvasList.vue";
import { atFrame, closeTab, current, drawn, goTo, heard, holdFrame, link, pickTab, showCanvas, showFile, tab, tabs, viewOf, type FrameKey, type Tab } from "./desk";

/**
 * The canvases' own window (canvas.rs): a page an agent wrote on the left, in the kit's cut frame,
 * and the decisions it asks for beside it. The page is a stranger's: it stands in a frame with no
 * origin, and this window may ask the core for the canvases' few commands alone. It is drawn as the
 * terminals' window is: one pane of the kit's glass, flush to the window (main.ts, lib/hud/bare).
 */

/** The side shows the list of canvases in place of the decisions. */
const listing = ref(false);
const shown = computed(() => viewOf(tab.value));
/** A file opened from the list asks nothing: the page has the room. */
const side = computed(() => listing.value || !!shown.value);
const failed = ref("");

const decisions = ref<InstanceType<typeof CanvasDecisions> | null>(null);

/** Canvases on their way up: the one asked for is what the window comes up with. */
let coming = 0;

async function show(id: string): Promise<void> {
  listing.value = false;
  failed.value = "";
  coming++;
  await showCanvas(id)
    .catch((reason) => (failed.value = String(reason)))
    .finally(() => coming--);
}

async function showPage(name: string): Promise<void> {
  listing.value = false;
  failed.value = "";
  await showFile(name).catch((reason) => (failed.value = String(reason)));
}

/** Nothing open as the window comes up: the canvas that waits longest at the top of the list. */
function first(): void {
  if (tabs.length || coming) return;
  const waiting = openCanvases.value.find(waitsOnUser) ?? openCanvases.value[0];
  if (waiting) void show(waiting.id);
}
watch(visible, (on) => on && first());

/** ⌘W and a tab's ×: the last one closed puts the window away. */
function close(key: number): void {
  if (closeTab(key)) void api.canvasHide();
}

/** ← and → along the tabs, Home and End to the ends of the row: the keyboard goes with the tab. */
function onTabKey(event: KeyboardEvent): void {
  const at = tabs.findIndex((each) => each.key === current.value);
  const to = event.key === "ArrowLeft" ? at - 1 : event.key === "ArrowRight" ? at + 1 : event.key === "Home" ? 0 : event.key === "End" ? tabs.length - 1 : null;
  if (to === null || event.metaKey || event.ctrlKey || event.altKey || event.shiftKey) return;
  event.preventDefault();
  const next = tabs[to];
  if (!next) return;
  pickTab(next.key);
  const row = event.currentTarget as HTMLElement;
  void nextTick(() => row.querySelector<HTMLElement>('[role="tab"][aria-selected="true"]')?.focus());
}

function waits(each: Tab): boolean {
  const view = viewOf(each);
  return !!view && waitsOnUser(view);
}

function openLink(): void {
  const url = link.value;
  link.value = null;
  if (url) void api.canvasLink(url).catch((reason) => (failed.value = String(reason)));
}

function openInBrowser(): void {
  const page = tab.value?.page;
  if (page) void api.canvasBrowser(page.id).catch((reason) => (failed.value = String(reason)));
}

/* ---------- the keys, pressed here or in a canvas ---------- */

function escape(inside: boolean): void {
  if (link.value) link.value = null;
  else if (failed.value) failed.value = "";
  else if (listing.value) listing.value = false;
  else if (!inside && document.activeElement instanceof HTMLElement) document.activeElement.blur();
}

function onFrameKey(key: FrameKey): void {
  if (!atFrame()) return;
  if (key === "escape") escape(true);
  // A canvas's script can say it too: it only takes the keyboard beside the canvas, where the same
  // keys send. On the button itself, the Space of a word being typed would press it.
  else if (key === "send") decisions.value?.take();
  else if (key === "toggle") void api.canvasHide();
  else if (current.value !== null) close(current.value);
}

function onMessage(event: MessageEvent): void {
  const said = heard(event);
  if (!said) return;
  if ("key" in said) onFrameKey(said.key);
  else {
    listing.value = false;
    void nextTick(() => decisions.value?.reveal(said.question));
  }
}

function onKey(event: KeyboardEvent): void {
  const command = isMac ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey;
  if (event.key === "Escape") {
    event.preventDefault();
    escape(false);
  } else if (command && event.key === "Enter" && !event.altKey && !event.shiftKey) {
    event.preventDefault();
    if (!event.repeat && !listing.value) decisions.value?.send();
  } else if (command && event.shiftKey && !event.altKey && event.code === "KeyL") {
    event.preventDefault();
    if (!event.repeat) void api.canvasHide();
  } else if (closeChord(event)) {
    event.preventDefault();
    if (event.repeat) return;
    if (current.value !== null) close(current.value);
    else void api.canvasHide();
  }
}

/* ---------- the window ---------- */

/** It is up: its page fades in with the kit's light (the terminals' window does the same). */
const up = ref(false);
watch(up, (on) => document.documentElement.classList.toggle("canvas-shown", on), { immediate: true });

let unlisten: Promise<UnlistenFn> | null = null;

onMounted(async () => {
  window.addEventListener("keydown", onKey);
  window.addEventListener("message", onMessage);
  unlisten = getCurrentWindow().listen<{ id: string }>("reveal-canvas", (event) => void show(event.payload.id));
  await unlisten.catch(() => undefined);
  void api.windowReady().finally(() => {
    window.setTimeout(first, 60);
    requestAnimationFrame(() => requestAnimationFrame(() => (up.value = true)));
  });
});

onBeforeUnmount(() => {
  window.removeEventListener("keydown", onKey);
  window.removeEventListener("message", onMessage);
  void unlisten?.then((stop) => stop(), () => undefined);
});
</script>

<template>
  <div :class="['canvases', { up }]" data-hroot="panel" data-hwhole data-h="pane" data-edge="" data-cut="0 0 0 0">
    <component :is="isWindows ? TitleBar : 'header'" :class="isWindows ? 'win-bar' : 'bar'" v-bind="isWindows ? { label: t('canvas.title') } : { 'data-tauri-drag-region': dragRegion }">
      <template v-if="tab">
        <AgentMark v-if="shown" :agent="shown.agent" :size="13" />
        <Icon v-else name="layout" :size="13" />
        <span class="title">{{ tab.title }}</span>
        <span v-if="shown" class="from">{{ shown.projectName }}</span>
        <span v-if="tab.fresh" class="fresh" role="status">{{ t("canvas.updated") }}</span>
      </template>
      <span v-else class="title">{{ t("canvas.title") }}</span>
      <span class="grow"></span>
      <button v-if="tab?.page" type="button" data-h="btn" data-quiet class="tool" :aria-label="t('canvas.browser')" :title="t('canvas.browser')" @click="openInBrowser"><Icon name="external" :size="13" /></button>
      <button type="button" data-h="btn" data-quiet :class="['tool', { on: listing }]" :aria-pressed="listing" :aria-label="t('canvas.title')" :title="t('canvas.title')" @click="listing = !listing"><Icon name="list" :size="13" /></button>
    </component>

    <main class="desk">
      <div class="left">
        <div v-if="tabs.length" class="tabs" data-h="list" role="tablist" :aria-label="t('canvas.title')" @keydown="onTabKey">
          <div
            v-for="each in tabs"
            :key="each.key"
            data-h="row"
            :class="['tab', { on: each.key === current }]"
            role="tab"
            :tabindex="each.key === current ? 0 : -1"
            :aria-selected="each.key === current"
            :title="each.title"
            @click="pickTab(each.key)"
            @keydown.enter.prevent="pickTab(each.key)"
            @mousedown.middle.prevent
            @mouseup.middle="close(each.key)"
          >
            <span v-if="waits(each)" class="ring" aria-hidden="true"></span>
            <span class="tab-name">{{ each.title }}</span>
            <button type="button" class="x" tabindex="-1" :aria-label="t('canvas.closeTab', { title: each.title })" :title="`${t('common.close')} (${keys('mod+W')})`" @click.stop="close(each.key)">×</button>
          </div>
        </div>

        <div v-if="tab" class="page" data-h="pane" data-plain data-cut="10 10 10 10">
          <!-- No origin, so nothing of the app's or another canvas's is within its reach; scripts only
               (canvas.rs says the same with every answer). -->
          <template v-for="each in tabs" :key="each.key">
            <iframe
              v-if="each.src"
              v-show="each.key === current"
              :ref="(frame) => holdFrame(each.key, frame as Element | null)"
              :class="{ ready: each.ready }"
              :src="each.src"
              :title="each.title"
              sandbox="allow-scripts"
              referrerpolicy="no-referrer"
              @load="drawn(each)"
            ></iframe>
          </template>
          <p v-if="tab.refusal" class="refusal">{{ t(`canvas.refusal.${tab.refusal}`) }}</p>
        </div>
        <div v-else class="empty">
          <Icon name="layout" :size="22" />
          <strong>{{ t("canvas.empty") }}</strong>
          <p>{{ t("canvas.emptyHint") }}</p>
          <button v-if="!listing" type="button" data-h="btn" @click="listing = true">{{ t("canvas.title") }}</button>
        </div>

        <!-- A web link of the canvas's opens nowhere by itself: its address, and the user's word. -->
        <div v-if="link" class="strip" role="status">
          <Icon name="link" :size="13" />
          <span class="strip-text" :title="link">{{ link }}</span>
          <button type="button" data-h="btn" @click="openLink">{{ t("canvas.browser") }}</button>
          <button type="button" data-h="btn" data-quiet :aria-label="t('common.close')" :title="t('common.close')" @click="link = null"><Icon name="close" :size="12" /></button>
        </div>
        <div v-else-if="failed" class="strip bad" role="alert">
          <span class="strip-text">{{ failed }}</span>
          <button type="button" data-h="btn" data-quiet :aria-label="t('common.close')" :title="t('common.close')" @click="failed = ''"><Icon name="close" :size="12" /></button>
        </div>
      </div>

      <template v-if="side">
        <span class="split" data-h="rule" data-k="1.67" aria-hidden="true"></span>
        <CanvasList v-if="listing" class="side" @canvas="show" @file="showPage" />
        <CanvasDecisions v-else-if="tab && shown" ref="decisions" :key="tab.key" class="side" :tab="tab" :view="shown" @go="goTo" />
      </template>
    </main>
  </div>
</template>

<style scoped>
/* The window's ground is the kit's (lib/hud/bare), this root its one pane of glass over it. */
.canvases {
  position: fixed;
  inset: 0;
  display: flex;
  flex-direction: column;
  color: var(--text);
  font-size: 13px;
  line-height: 1.5;
}

.canvases > * {
  opacity: 0;
  transition: opacity 240ms ease;
}

.canvases.up > * {
  opacity: 1;
}

@media (prefers-reduced-motion: reduce) {
  .canvases > * {
    transition: none;
  }
}

/* The window's own bar, as the terminals' window's: room for the traffic lights on macOS. */
.bar {
  flex-shrink: 0;
  height: 38px;
  border-bottom: 1px solid var(--line);
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 0 8px 0 82px;
  font-size: 12px;
}

:root:not([data-platform="mac"]) .bar {
  padding-left: 14px;
}

.win-bar {
  flex-shrink: 0;
  border-bottom: 1px solid var(--line);
  background: transparent;
  -webkit-backdrop-filter: none;
  backdrop-filter: none;
}

:root:not(.h-gl) .canvases {
  border-radius: 0;
  box-shadow: none;
}

.title {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-weight: 600;
  color: var(--text-strong);
}

.from {
  flex-shrink: 0;
  color: var(--text-subtle);
  white-space: nowrap;
}

.fresh {
  flex-shrink: 0;
  color: var(--claude-text);
  white-space: nowrap;
}

.grow {
  flex: 1 1 auto;
}

.tool {
  flex-shrink: 0;
  width: 26px;
  height: 24px;
  border: 0;
  background: transparent;
}

.tool.on {
  color: var(--text-lit);
}

.desk {
  flex: 1 1 auto;
  min-height: 0;
  display: flex;
}

.left {
  flex: 1 1 auto;
  min-width: 0;
  display: flex;
  flex-direction: column;
  padding: 8px 12px 12px;
}

.split {
  flex-shrink: 0;
  width: 1px;
  height: auto;
}

.side {
  flex-shrink: 0;
  width: 340px;
}

.tabs {
  flex-shrink: 0;
  display: flex;
  gap: 6px;
  min-width: 0;
  margin-bottom: 8px;
}

.tab {
  min-width: 0;
  max-width: 260px;
  height: 28px;
  gap: 7px;
  padding: 0 4px 0 11px;
  font-size: 12.5px;
  color: var(--text-muted);
  user-select: none;
  -webkit-user-select: none;
}

.tab.on {
  color: var(--text-strong);
}

.tab-name {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.ring {
  flex-shrink: 0;
  width: 7px;
  height: 7px;
  box-sizing: border-box;
  border: 1.5px solid var(--claude);
  border-radius: 50%;
}

.x {
  flex-shrink: 0;
  width: 20px;
  height: 20px;
  padding: 0;
  border: 0;
  background: transparent;
  font-size: 14px;
  line-height: 1;
  color: var(--text-faint);
}

.x:hover {
  color: var(--text-strong);
}

.page {
  flex: 1 1 auto;
  min-height: 0;
}

/* The canvas ends where the kit's cut corners do. */
iframe {
  position: absolute;
  inset: 1px;
  width: calc(100% - 2px);
  height: calc(100% - 2px);
  border: 0;
  background: #fff;
  opacity: 0;
  transition: opacity 150ms ease;
  clip-path: polygon(9px 0, calc(100% - 9px) 0, 100% 9px, 100% calc(100% - 9px), calc(100% - 9px) 100%, 9px 100%, 0 calc(100% - 9px), 0 9px);
}

iframe.ready {
  opacity: 1;
}

/* WebKitGTK draws nothing of a clipped frame whose page scrolls: there it stands inside the cut
   corners instead, square. */
:root[data-platform="linux"] iframe {
  inset: 5px;
  width: calc(100% - 10px);
  height: calc(100% - 10px);
  clip-path: none;
}

.refusal,
.empty {
  position: absolute;
  inset: 0;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 8px;
  margin: 0;
  padding: 24px;
  text-align: center;
  color: var(--text-muted);
}

.empty {
  position: static;
  flex: 1 1 auto;
}

.empty strong {
  font-weight: 600;
  color: var(--text-strong);
}

.empty p {
  max-width: 420px;
  margin: 0 0 6px;
}

.strip {
  flex-shrink: 0;
  display: flex;
  align-items: center;
  gap: 8px;
  padding-top: 9px;
  font-size: 12.5px;
  color: var(--text-muted);
}

.strip-text {
  flex: 1 1 auto;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.strip.bad {
  color: var(--bad-text);
}
</style>

<style>
/* The kit draws every button here: none of the system's own ground or line. */
:where(html[data-surface="canvas"]) button {
  border: 0;
  background: transparent;
}

/* The kit's light comes in with the page's words, as in the terminals' window. */
html[data-surface="canvas"] #hud-gl {
  opacity: 0;
  transition: opacity 240ms ease;
}

html[data-surface="canvas"].canvas-shown #hud-gl {
  opacity: 1;
}

@media (prefers-reduced-motion: reduce) {
  html[data-surface="canvas"] #hud-gl {
    transition: none;
  }
}
</style>
