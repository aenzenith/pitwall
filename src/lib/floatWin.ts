// Where a window that floats inside Pitwall's own stands (a Files window, the canvases'): moved by
// its bar, sized from any edge, filling the app beside the sidebar at a double click on its bar.

import { computed, nextTick, onBeforeUnmount, onMounted, reactive, type Ref } from "vue";

import type { Rect } from "./explorer";
import { holding, moving } from "./holding";
import { KIT } from "./hud/kit";
import { TITLE_BAR } from "./platform";
import { swapBox } from "./winMotion";

/** Where the app's sidebar ends: a window first opens beside it. */
export const SIDE = 232;

/** A press in Pitwall outside its floating windows, which puts them away: not one in a window, in
 * a dialog that stands over them (or on its backdrop, which closes it alone), on the sidebar's
 * entries (they bring a window up), on what opens and closes one by itself (`data-files-toggle`,
 * `data-canvases`) or where the app's own window is dragged. */
export function outsidePress(event: PointerEvent): boolean {
  const target = event.button === 0 && event.target instanceof Element ? event.target : null;
  if (!target || target.closest(".files-win, .canvas-win, .gchat-win, dialog, .files-nav, [data-files-toggle], [data-canvases]")) return false;
  // A press that drags the app's window (a region's bare ground, not a control in it).
  return !target.closest("[data-tauri-drag-region]") || !!target.closest("button, input, select, textarea, a, [role='button'], [role='link']");
}

export type Edge = "n" | "s" | "e" | "w" | "ne" | "nw" | "se" | "sw";
export const EDGES: Edge[] = ["n", "s", "e", "w", "ne", "nw", "se", "sw"];

export function useFloat(win: { maximized: boolean; rect: Rect | null }, root: Ref<HTMLElement | null>, least: { w: number; h: number }, fallback: (room: { w: number; h: number }) => Rect) {
  /** Kept on screen: its bar always within reach, never under Windows' title bar (TitleBar). */
  function clamp(rect: Rect): Rect {
    const w = Math.min(Math.max(rect.w, least.w), innerWidth - 16);
    const h = Math.min(Math.max(rect.h, least.h), innerHeight - 16);
    return { w, h, x: Math.min(Math.max(rect.x, 120 - w), innerWidth - 120), y: Math.min(Math.max(rect.y, TITLE_BAR), innerHeight - 44) };
  }

  /** The app's window, for the frame that fills it and the place one not moved yet takes. */
  const viewport = reactive({ w: innerWidth, h: innerHeight });
  const rect = computed(() => win.rect ?? fallback(viewport));
  /** Filled or not, always the same four sides. */
  const frame = computed<Rect>(() => (win.maximized ? { x: SIDE + 8, y: 8, w: viewport.w - SIDE - 16, h: viewport.h - 16 } : rect.value));
  const style = computed(() => ({ left: `${frame.value.x}px`, top: `${frame.value.y}px`, width: `${frame.value.w}px`, height: `${frame.value.h}px` }));

  /** The bar's double click: the window fills the app beside the sidebar, or goes back. It is laid out
   * at its new size at once, hidden, and comes in there as its line arrives from the old box
   * (lib/winMotion: never resized frame by frame). */
  function toggleMax(): void {
    const from = root.value?.getBoundingClientRect();
    win.maximized = !win.maximized;
    KIT.touch(300);
    if (!from) return;
    void nextTick(() => {
      const el = root.value;
      if (el) swapBox(el, from, el.getBoundingClientRect(), { cut: "10 10 10 10" });
    });
  }

  let drag: { kind: "move" | Edge; x: number; y: number; from: Rect } | null = null;

  function begin(event: PointerEvent, kind: "move" | Edge): void {
    if (event.button !== 0 || win.maximized) return;
    if (kind === "move" && (event.target as HTMLElement).closest("button")) return;
    drag = { kind, x: event.clientX, y: event.clientY, from: { ...rect.value } };
    (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
    event.preventDefault();
    holding(true);
    if (kind === "move") moving(true);
  }

  function move(event: PointerEvent): void {
    if (!drag) return;
    const dx = event.clientX - drag.x;
    const dy = event.clientY - drag.y;
    const r = { ...drag.from };
    if (drag.kind === "move") {
      r.x += dx;
      r.y += dy;
    } else {
      if (drag.kind.includes("e")) r.w = Math.max(least.w, drag.from.w + dx);
      if (drag.kind.includes("s")) r.h = Math.max(least.h, drag.from.h + dy);
      if (drag.kind.includes("w")) {
        r.w = Math.max(least.w, drag.from.w - dx);
        r.x = drag.from.x + drag.from.w - r.w;
      }
      if (drag.kind.includes("n")) {
        r.h = Math.max(least.h, drag.from.h - dy);
        r.y = drag.from.y + drag.from.h - r.h;
      }
    }
    win.rect = clamp(r);
  }

  function end(): void {
    drag = null;
    holding(false);
    moving(false);
  }

  const onResize = (): void => {
    viewport.w = innerWidth;
    viewport.h = innerHeight;
    if (win.rect) win.rect = clamp(win.rect);
  };
  onMounted(() => addEventListener("resize", onResize));
  onBeforeUnmount(() => removeEventListener("resize", onResize));

  return { rect, frame, style, toggleMax, begin, move, end };
}
