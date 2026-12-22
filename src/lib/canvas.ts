// The canvases as the main window and the terminals' window know them (core/canvas.rs): which wait
// on the user, and the way to their own window (src/canvas). Its page has its own state (desk.ts).

import { computed } from "vue";

import { t } from "./i18n";
import { api, snapshot } from "./store";
import type { CanvasView } from "./types";

/** Every canvas not answered yet, the newest first. */
export const openCanvases = computed<CanvasView[]>(() => (snapshot.value?.canvases ?? []).filter((canvas) => canvas.stand !== "sent").reverse());

/** It waits on the user: for a decision, or for the way its answer may go. */
export function waitsOnUser(canvas: CanvasView): boolean {
  return canvas.stand === "waiting" || canvas.stand === "failed" || canvas.stand === "ended" || canvas.stand === "typed";
}

/** The canvas a terminal tab's session put up last, while it isn't answered. */
export function canvasOfTab(tab: number | null | undefined): CanvasView | null {
  return tab == null ? null : (openCanvases.value.find((canvas) => canvas.tab === tab) ?? null);
}

/** A canvas's row in a tooltip: its title and what it waits for. */
export function canvasTip(canvas: CanvasView): string {
  const waiting = canvas.stand === "waiting" || canvas.stand === "failed";
  return t(!waiting ? "canvas.onItsWay" : canvas.questions ? "canvas.waitsFor" : "canvas.waitsNote", { title: canvas.title });
}

export function showCanvas(id: string | null = null): void {
  void api.canvasWindow(id);
}

/** ⇧⌘L (Ctrl+Shift+L): the canvases' window up, or away (as ⇧⌘E is read, WindowApp). True when the
 * key was this one. */
export function canvasKey(event: KeyboardEvent, mac: boolean): boolean {
  if (!snapshot.value?.canvasWindow || !(mac ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey) || !event.shiftKey || event.altKey || event.code !== "KeyL") return false;
  event.preventDefault();
  if (!event.repeat) void api.canvasToggle();
  return true;
}
