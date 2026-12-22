<script setup lang="ts">
import { emitTo, listen, type UnlistenFn } from "@tauri-apps/api/event";
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";

import Icon from "../components/Icon.vue";
import { connectAccounts } from "../lib/accounts";
import { canvasKey } from "../lib/canvas";
import { chatAsks } from "../lib/chat/open";
import { t } from "../lib/i18n";
import { focusPanel, panelPath, revealTab, terminalCollapsed } from "../lib/panel";
import { followStand, keepPanelState, listenPanelAsks, standPanel, takePanelState } from "../lib/panelStand";
import { closeChord, dragRegion, isMac, isWindows, terminalChord } from "../lib/platform";
import { api, connectDeps, connectSessions, panelPlace, snapshot } from "../lib/store";
import StartChatDialog from "../window/chat/StartChatDialog.vue";
import TerminalPanel from "../window/TerminalPanel.vue";
import TitleBar from "../window/TitleBar.vue";

/**
 * The terminals' own window (Settings › General, the panel's buttons, the card let go out of
 * Pitwall's window): the panel of the main window's bottom, standing alone, over the same
 * terminals. Its bar says what it is and holds "Always on top" and the way back into Pitwall's
 * window: on macOS beside the traffic lights, on Windows in Pitwall's own title bar (TitleBar, the
 * system's being off, `windows.rs`) before Windows' buttons. Closing it puts the panel back there
 * too (the core).
 *
 * It is drawn as the main window's panel is: the HUD kit on a canvas of the window's own, over the
 * kit's plain night rather than the road (main.ts, lib/hud/bare), with the main window's dark set
 * (styles/night.css). The whole window is the kit's panel root, one pane flush to it: the bar and
 * the panel on the same glass, a hairline between them, the bar's buttons the panel's quiet ones.
 */

// In its own window the panel never folds.
terminalCollapsed.value = false;
followStand();

const projects = computed(() => snapshot.value?.projects ?? []);
/** The panel's project: the one it shows (a listed one or the projects folder), else the first listed. */
const project = computed(() => panelPlace(panelPath.value) ?? projects.value[0] ?? null);
const panel = ref<InstanceType<typeof TerminalPanel> | null>(null);

/** "Always on top", as the core holds it, and here at once when pressed. */
const onTop = ref(false);
watch(
  () => snapshot.value?.settings.terminalPlace?.onTop,
  (on) => (onTop.value = on ?? false),
  { immediate: true },
);

function toggleOnTop(): void {
  const on = !onTop.value;
  onTop.value = on;
  void api.setTerminalsOnTop(on).catch(() => (onTop.value = !on));
}

/** Back into Pitwall's window, where the panel stood before: along the bottom or as a card. */
function bringBack(): void {
  standPanel(snapshot.value?.settings.terminalPlace?.back === "float" ? "float" : "dock");
}

/** A chat's `/config`: Settings › Terminal, where its settings are, in Pitwall's window, which
 * comes up for it; the projects folder's row, the folder being gone: Settings › Projects. */
function openChatSettings(tab?: "projects"): void {
  void emitTo("main", "reveal-page", { page: "settings", tab: tab ?? "terminal" });
  void api.openWindow();
}

/** ⌘T puts the keyboard in the panel here (lib/panel: `focusPanel`); ⌘W closes the tab shown, and
 * with none left the window. */
function onKey(event: KeyboardEvent): void {
  if (terminalChord(event) && event.code === "KeyT") {
    event.preventDefault();
    // Held down, once; under a dialog, not at all.
    if (!event.repeat && !document.querySelector("dialog[open]")) focusPanel();
    return;
  }
  if (canvasKey(event, isMac)) return;
  if (!closeChord(event) || event.defaultPrevented || document.querySelector("dialog[open]")) return;
  event.preventDefault();
  if (event.repeat) return;
  if (panel.value) panel.value.closeShown();
  else bringBack();
}

/** The window is up: its page fades in, rather than being there at once (the user's word). A
 * hidden window draws no frames, so the fade starts as it shows. The kit's light lies on its own
 * canvas, outside the page: it fades in with the words (`terminals-shown` on the root). */
const shown = ref(false);
watch(shown, (on) => document.documentElement.classList.toggle("terminals-shown", on), { immediate: true });

const links: Promise<UnlistenFn>[] = [];
let stopKeeping: (() => void) | null = null;

onMounted(async () => {
  window.addEventListener("keydown", onKey);
  // What the main window's panel showed, handed over as this window opened.
  takePanelState(await api.panelState().catch(() => null));
  stopKeeping = keepPanelState();
  // The sessions tell Claude's state in the tabs; the Garage page's reports name its jobs.
  links.push(connectSessions(), connectDeps(), connectAccounts(), listenPanelAsks());
  // A Claude session in one of these terminals brought up (a notification, the popover): its tab.
  links.push(listen<{ path: string; id: number }>("reveal-terminal", (event) => revealTab(event.payload.path, event.payload.id)));
  await Promise.allSettled(links);
  void api.windowReady().finally(() => requestAnimationFrame(() => requestAnimationFrame(() => (shown.value = true))));
});

onBeforeUnmount(() => {
  window.removeEventListener("keydown", onKey);
  stopKeeping?.();
  for (const link of links) void link.then((unlisten) => unlisten(), () => undefined);
});
</script>

<template>
  <!-- The kit's panel root, the whole window one pane of its glass flush to the window (no line of its
       own): the bar and the panel stand on the same ground, as the main window's docked panel does,
       not the bar on the window's bare night (the user's word). Its own surfaces stand whole, with no
       entrance (data-hwhole), as the panel's do there. -->
  <div :class="['terminals', { shown }]" data-hroot="panel" data-hwhole data-h="pane" data-edge="" data-cut="0 0 0 0">
    <!-- Windows: Pitwall's own title bar, as the main window has it, with the window's name and its
         two buttons; the system's is off. -->
    <!-- The bar, a hairline under it; its two buttons are the panel's quiet ones ("History"'s look). -->
    <TitleBar v-if="isWindows" class="win-bar" :label="t('terminals.title')">
      <button type="button" data-h="btn" data-quiet :class="['bar-button', { on: onTop }]" :aria-pressed="onTop" :aria-label="t('terminals.onTop')" :title="t('terminals.onTopHint')" @click="toggleOnTop">
        <Icon name="pin" :size="13" />
        <span class="bar-label">{{ t("terminals.onTop") }}</span>
      </button>
      <button type="button" data-h="btn" data-quiet class="bar-button" :aria-label="t('terminals.back')" :title="t('terminals.backHint')" @click="bringBack">
        <Icon name="panel-dock" :size="13" />
        <span class="bar-label">{{ t("terminals.back") }}</span>
      </button>
    </TitleBar>
    <header v-else class="bar" :data-tauri-drag-region="dragRegion">
      <Icon name="terminal" :size="13" />
      <span class="title">{{ t("terminals.title") }}</span>
      <span class="grow"></span>
      <button type="button" data-h="btn" data-quiet :class="['bar-button', { on: onTop }]" :aria-pressed="onTop" :title="t('terminals.onTopHint')" @click="toggleOnTop">
        <Icon name="pin" :size="13" />
        <span>{{ t("terminals.onTop") }}</span>
      </button>
      <button type="button" data-h="btn" data-quiet class="bar-button" :title="t('terminals.backHint')" @click="bringBack">
        <Icon name="panel-dock" :size="13" />
        <span>{{ t("terminals.back") }}</span>
      </button>
    </header>
    <main class="room">
      <TerminalPanel
        v-if="project"
        ref="panel"
        :project="project"
        stand="window"
        @empty="bringBack"
        @open-settings="openChatSettings"
      />
      <p v-else class="none">{{ t("terminals.none") }}</p>
    </main>
    <!-- A chat's start asked from here (the panel's "+", an empty pane): its question, as the main
         window shows it (lib/chat/open: chatAsks). -->
    <StartChatDialog v-if="chatAsks.length" :key="chatAsks[0].id" :ask="chatAsks[0]" />
  </div>
</template>

<style scoped>
/* The window's ground is the kit's (lib/hud/bare: #hud-ground, its light on #hud-gl over it), and this
   root is its pane of glass over it: the page lays nothing more. */
.terminals {
  position: fixed;
  inset: 0;
  display: flex;
  flex-direction: column;
  color: var(--text-soft);
}

/* Its page fades in as the window comes up, a little lower at first. */
.terminals > * {
  opacity: 0;
  transform: translateY(6px);
  transition:
    opacity 240ms ease,
    transform 240ms cubic-bezier(0.2, 0.8, 0.2, 1);
}

.terminals.shown > * {
  opacity: 1;
  transform: none;
}

@media (prefers-reduced-motion: reduce) {
  .terminals > * {
    transition: none;
  }
}

/* The window's own bar: room for the traffic lights on macOS (its title bar lies over the page),
   the whole bar dragging the window there. On the panel's glass, a hairline under it. */
.bar {
  flex-shrink: 0;
  height: 38px;
  border-bottom: 1px solid var(--line);
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 0 8px 0 82px;
  font-size: 12px;
  color: var(--text-subtle);
}

:root:not([data-platform="mac"]) .bar {
  padding-left: 14px;
}

/* Windows: Pitwall's title bar on the panel's glass, as the bar above is (TitleBar's own glass steps
   back), a hairline under it. */
.win-bar {
  flex-shrink: 0;
  border-bottom: 1px solid var(--line);
  background: transparent;
  -webkit-backdrop-filter: none;
  backdrop-filter: none;
}

/* The CSS glass, with no WebGL: the window's pane has no ring round it, its edges being the window's. */
:root:not(.h-gl) .terminals {
  border-radius: 0;
  box-shadow: none;
}

/* The panel lies in the window's pane: no glass of its own over it (night.css's night-glass blur,
   which would blur the kit's light drawn under the panel's columns and screens). */
:root .room :deep(.term-panel.night-glass)::before {
  display: none;
}

/* A narrow window keeps the two buttons' marks alone, their names in the tooltip. */
@media (max-width: 639px) {
  .win-bar .bar-button {
    width: 24px;
    justify-content: center;
    padding: 0;
  }

  .win-bar .bar-label {
    display: none;
  }
}

.title {
  font-weight: 600;
  color: var(--text-strong);
  white-space: nowrap;
}

.grow {
  flex: 1 1 auto;
}

/* As the panel's "History" is drawn: no ground of its own (the kit lights a quiet button under the
   pointer), its colour alone says it is hovered or on. */
.bar-button {
  width: auto;
  height: 22px;
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding: 0 6px;
  border: 0;
  border-radius: 6px;
  background: transparent;
  font-size: 12px;
  color: var(--text-faint);
  white-space: nowrap;
}

.bar-button:hover {
  color: var(--text-muted);
}

.bar-button.on,
.bar-button.on:hover {
  color: var(--text-lit);
}

/* The CSS glass, with no WebGL: a faint ground under the pointer. */
:root:not(.h-gl) .bar-button:hover {
  background: var(--bg-icon-hover);
}

/* The panel's room: TerminalPanel lies over all of it. */
.room {
  position: relative;
  flex: 1 1 auto;
  min-height: 0;
}

.none {
  margin: 40px auto;
  font-size: 13px;
  color: var(--text-subtle);
}
</style>

<style>
/* The kit's light (lib/hud/bare's canvas, outside the page) comes in with the page's words; the
   window's ground under it stands from the first frame. */
html[data-surface="terminals"] #hud-gl {
  opacity: 0;
  transition: opacity 240ms ease;
}

html[data-surface="terminals"].terminals-shown #hud-gl {
  opacity: 1;
}

@media (prefers-reduced-motion: reduce) {
  html[data-surface="terminals"] #hud-gl {
    transition: none;
  }
}
</style>
