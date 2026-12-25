<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref } from "vue";

import Icon from "../components/Icon.vue";
import { waitsOnUser } from "../lib/canvas";
import { t } from "../lib/i18n";
import { closeChord, isMac, keys, reloadChord } from "../lib/platform";
import { api, snapshot } from "../lib/store";
import MailAsk from "../window/mail/MailAsk.vue";
import CanvasDecisions from "./CanvasDecisions.vue";
import CanvasList from "./CanvasList.vue";
import { asking, atFrame, current, drawn, drop, failed, goTo, heard, holdFrame, link, listing, pickTab, reload, shell, show, shut, tab, tabs, viewOf, type FrameKey, type Tab } from "./desk";

/**
 * The canvases themselves, in their floating window (CanvasWin) or their own (CanvasApp): a page an
 * agent wrote on the left, in the kit's cut frame, and the decisions it asks for beside it. The page
 * is a stranger's: it stands in a frame with no origin (canvas.rs).
 */

const shown = computed(() => viewOf(tab.value));
const side = computed(() => listing.value || !!shown.value);
const decisions = ref<InstanceType<typeof CanvasDecisions> | null>(null);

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

function answerUnsent(id: string): void {
  if (id === "close" && asking.value !== null) drop(asking.value);
  else asking.value = null;
}

/* ---------- the keys, pressed here or in a canvas ---------- */

function escape(inside: boolean): void {
  if (asking.value !== null) asking.value = null;
  else if (link.value) link.value = null;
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
  else if (key === "toggle") shell.hide();
  else if (key === "reload") reload();
  else if (current.value !== null) shut(current.value);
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
    if (!event.repeat && !listing.value && asking.value === null) decisions.value?.send();
  } else if (command && event.shiftKey && !event.altKey && event.code === "KeyL") {
    event.preventDefault();
    if (event.repeat) return;
    asking.value = null;
    shell.hide();
  } else if (reloadChord(event)) {
    event.preventDefault();
    if (!event.repeat) reload();
  } else if (closeChord(event)) {
    event.preventDefault();
    if (event.repeat) return;
    if (current.value !== null) shut(current.value);
    else shell.hide();
  }
}

defineExpose({ onKey });

onMounted(() => window.addEventListener("message", onMessage));
onBeforeUnmount(() => window.removeEventListener("message", onMessage));
</script>

<template>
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
          @mouseup.middle="shut(each.key)"
        >
          <span v-if="waits(each)" class="ring" aria-hidden="true"></span>
          <span class="tab-name">{{ each.title }}</span>
          <button type="button" class="x" tabindex="-1" :aria-label="t('canvas.closeTab', { title: each.title })" :title="`${t('common.close')} (${keys('mod+W')})`" @click.stop="shut(each.key)">×</button>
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
        <button v-if="!listing && snapshot?.canvases?.length" type="button" data-h="btn" @click="listing = true">{{ t("canvas.title") }}</button>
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
      <CanvasList v-if="listing" class="side" @canvas="(id) => show(id)" />
      <CanvasDecisions v-else-if="tab && shown" ref="decisions" :key="tab.key" class="side" :tab="tab" :view="shown" @go="goTo" />
    </template>

    <!-- Decided and not sent: its agent would wait for nothing. A second ⌘W is the yes. -->
    <MailAsk
      v-if="tab && asking === tab.key"
      :title="t('canvas.unsent')"
      :text="t('canvas.unsentHint')"
      :buttons="[
        { id: 'keep', label: t('common.cancel') },
        { id: 'close', label: `${t('canvas.closeAnyway')} ${keys('mod+W')}`, tone: 'primary' },
      ]"
      safe="keep"
      @answer="answerUnsent"
    />
  </main>
</template>

<style scoped>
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
  width: min(384px, 48%);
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

/* The canvas draws its own scroll bar (inject.js). WebKit gives a frame whose page hides its bar the
   one its element has, and tokens.css gives every element one: the canvas stood 10 px short of the
   right edge, the frame's white beside it. */
iframe::-webkit-scrollbar {
  display: none;
}

/* While something is dragged over it, it takes none of the pointer. Never `:global(body.holding) iframe`:
   Vue drops what follows `:global()`, the whole page went dead to a press on the window's bar and
   its double click no longer filled the screen. */
body.holding iframe {
  pointer-events: none;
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
