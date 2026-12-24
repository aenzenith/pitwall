<script setup lang="ts">
import { getCurrentWindow } from "@tauri-apps/api/window";
import type { UnlistenFn } from "@tauri-apps/api/event";
import { onBeforeUnmount, onMounted, ref, watch } from "vue";

import { t } from "../lib/i18n";
import { dragRegion, isWindows } from "../lib/platform";
import { api, visible } from "../lib/store";
import TitleBar from "../window/TitleBar.vue";
import CanvasBar from "./CanvasBar.vue";
import CanvasDesk from "./CanvasDesk.vue";
import { first, show } from "./desk";

/**
 * The canvases' own window, on Windows alone (canvas.rs: `HOST`; elsewhere they float in Pitwall's,
 * CanvasWin): its page may ask the core for the canvases' few commands and no other. It is drawn as
 * the terminals' window is: one pane of the kit's glass, flush to the window (main.ts, lib/hud/bare).
 */

const desk = ref<InstanceType<typeof CanvasDesk> | null>(null);
const onKey = (event: KeyboardEvent): void => desk.value?.onKey(event);
watch(visible, (on) => on && first());

/** It is up: its page fades in with the kit's light (the terminals' window does the same). */
const up = ref(false);
watch(up, (on) => document.documentElement.classList.toggle("canvas-shown", on), { immediate: true });

let unlisten: Promise<UnlistenFn[]> | null = null;

onMounted(async () => {
  window.addEventListener("keydown", onKey);
  const own = getCurrentWindow();
  unlisten = Promise.all([
    own.listen<{ id: string }>("reveal-canvas", (event) => void show(event.payload.id)),
    // One an agent put up while the window is up already: beside the one shown.
    own.listen<{ id: string }>("canvas-up", (event) => void show(event.payload.id, true)),
  ]);
  await unlisten.catch(() => undefined);
  void api.windowReady().finally(() => {
    window.setTimeout(first, 60);
    requestAnimationFrame(() => requestAnimationFrame(() => (up.value = true)));
  });
});

onBeforeUnmount(() => {
  window.removeEventListener("keydown", onKey);
  void unlisten?.then((stops) => stops.forEach((stop) => stop()), () => undefined);
});
</script>

<template>
  <div :class="['canvases', { up }]" data-hroot="panel" data-hwhole data-h="pane" data-edge="" data-cut="0 0 0 0">
    <component :is="isWindows ? TitleBar : 'header'" :class="isWindows ? 'win-bar' : 'bar'" v-bind="isWindows ? { label: t('canvas.title') } : { 'data-tauri-drag-region': dragRegion }">
      <CanvasBar />
    </component>

    <CanvasDesk ref="desk" />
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
