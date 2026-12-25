// The canvases as the main window and the terminals' window know them (core/canvas.rs): which wait
// on the user, and the way to where they are shown (src/canvas): a window that floats in Pitwall's
// own, or on Windows one of theirs. What is picked in them is desk.ts's.

import { computed, ref, watch } from "vue";

import { t } from "./i18n";
import { canvasHost } from "./invoke";
import { api, sessions, snapshot } from "./store";
import type { CanvasView } from "./types";

/** It waits for nothing any more: answered, or put away. */
export function pastCanvas(canvas: CanvasView): boolean {
  return canvas.stand === "sent" || canvas.stand === "closed" || canvas.stand === "past";
}

/** Every canvas not answered yet, the newest first. */
export const openCanvases = computed<CanvasView[]>(() => (snapshot.value?.canvases ?? []).filter((canvas) => !pastCanvas(canvas)).reverse());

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

/** How many canvases wait on the user: the count on the sidebar's row. */
export const canvasesWaiting = computed(() => openCanvases.value.filter(waitsOnUser).length);

/** The canvases' floating window is up in this page. */
export const canvasesOpen = ref(false);

/** The canvases' floating window in this page, once it is there (CanvasWin). */
type Here = {
  /** Up, on this canvas when there is one. `unasked`: an agent put it up, so the keyboard stays
   * where it is, and so does the canvas being looked at. */
  show(id: string | null, unasked?: boolean): void;
  toggle(): void;
  /** Its place among the floating windows, while it is up. */
  place(): number | null;
  /** ⌘W: the canvas shown closes, the window with the last one. */
  close(): void;
  /** ⌘R: the page of the canvas shown is read again. */
  reload(): void;
};
let here: Here | null = null;
/** Asked for before it was there. */
let asked: { id: string | null; unasked: boolean } | null = null;

export function canvasesHere(win: Here | null): void {
  here = win;
  if (here && asked) here.show(asked.id, asked.unasked);
  if (here) asked = null;
}

export const canvasesUp = (): Here | null => (here?.place() != null ? here : null);

export function showCanvas(id: string | null = null, unasked = false): void {
  if (here) here.show(id, unasked);
  else if (canvasHost() === "main" && document.documentElement.dataset.surface === "main") asked = { id, unasked };
  else void api.canvasWindow(id);
}

/** The sidebar's row: the window up, or put away. Windows' own window is only brought up. */
export function toggleCanvases(): void {
  if (here) here.toggle();
  else showCanvas();
}

/** Put up by an agent and not in the snapshot yet, which comes a moment apart. */
const coming = new Set<string>();

/** An agent put canvas `id` up: it opens by itself (canvas.rs, `come_up`). */
export function canvasCame(id: string): void {
  if (openCanvases.value.some((canvas) => canvas.id === id)) showCanvas(id, true);
  else coming.add(id);
}
watch(openCanvases, (now) => {
  for (const canvas of now) if (coming.delete(canvas.id)) showCanvas(canvas.id, true);
});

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
