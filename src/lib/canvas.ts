// The canvases as the main window and the terminals' window know them (core/canvas.rs): which wait
// on the user, and the way to where they are shown (src/canvas): a window that floats in Pitwall's
// own, or on Windows one of theirs. What is picked in them is desk.ts's.

import { computed } from "vue";

import { t } from "./i18n";
import { canvasHost } from "./invoke";
import { api, sessions, snapshot } from "./store";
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

/** The sessions a canvas of theirs waits on the user for, each with its newest one: by the tab the
 * canvas names, as the sessions' list or the tab's chat ties it. */
export const decidingSessions = computed<ReadonlyMap<string, CanvasView>>(() => {
  const found = new Map<string, CanvasView>();
  for (const canvas of openCanvases.value) {
    if (canvas.tab === undefined || !waitsOnUser(canvas)) continue;
    const row = (sessions.value?.sessions ?? []).find((each) => each.origin.kind === "pitwall" && each.origin.terminal === canvas.tab && each.running !== false);
    const chat = (snapshot.value?.projects ?? []).flatMap((project) => project.terminals).find((tab) => tab.id === canvas.tab)?.chat?.session;
    const session = chat ?? row?.id;
    if (session && !found.has(session)) found.set(session, canvas);
  }
  return found;
});

/** A canvas's row in a tooltip: its title and what it waits for. */
export function canvasTip(canvas: CanvasView): string {
  const waiting = canvas.stand === "waiting" || canvas.stand === "failed";
  return t(!waiting ? "canvas.onItsWay" : canvas.questions ? "canvas.waitsFor" : "canvas.waitsNote", { title: canvas.title });
}

/** The canvases' floating window in this page, once it is there (CanvasWin). */
type Here = {
  show(id: string | null): void;
  toggle(): void;
  /** Its place among the floating windows, while it is up. */
  place(): number | null;
  /** ⌘W: the canvas shown closes, the window with the last one. */
  close(): void;
};
let here: Here | null = null;
/** Asked for before it was there. */
let asked: { id: string | null } | null = null;

export function canvasesHere(win: Here | null): void {
  here = win;
  if (here && asked) here.show(asked.id);
  if (here) asked = null;
}

export const canvasesUp = (): Here | null => (here?.place() != null ? here : null);

export function showCanvas(id: string | null = null): void {
  if (here) here.show(id);
  else if (canvasHost() === "main" && document.documentElement.dataset.surface === "main") asked = { id };
  else void api.canvasWindow(id);
}

/** ⇧⌘L (Ctrl+Shift+L): the canvases up, or away (as ⇧⌘E is read, WindowApp). True when the
 * key was this one. */
export function canvasKey(event: KeyboardEvent, mac: boolean): boolean {
  if (!snapshot.value?.canvasWindow || !(mac ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey) || !event.shiftKey || event.altKey || event.code !== "KeyL") return false;
  // The canvases' window took it itself.
  if (event.defaultPrevented) return true;
  event.preventDefault();
  if (event.repeat) return true;
  if (here) here.toggle();
  else void api.canvasToggle();
  return true;
}
