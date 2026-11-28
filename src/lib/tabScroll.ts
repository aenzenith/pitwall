import { nextTick, onBeforeUnmount, onMounted, ref, watch, type Ref } from "vue";

/** A tab narrows to its own width or this, whichever is less, before the row scrolls (about
 * eight letters of its name and the ellipsis). */
export const TAB_FLOOR = 100;
/** The fade at a side with tabs out of sight: this share of the room the row shows, FADE_MAX px at
 * most. The panel's CSS has the same (`.tablist`'s `--tab-fade`). */
const FADE_SHARE = 0.18;
const FADE_MAX = 24;
/** A wheel's step that reads as a mouse's notch (whole pixels, this many at least) rather than a
 * trackpad's stream. */
const NOTCH = 50;
/** How much of the way to its target the row goes each frame while it glides. */
const GLIDE = 0.22;
/** A glide gives up after this long and stands where it should (ms). */
const GLIDE_MAX_MS = 1500;

/** How the shown tab is brought into sight: gliding to it, at once, at once from the row's start
 * (another project's tabs), or at once unless the row glides already (the row resized). */
export type Reveal = "glide" | "jump" | "anew" | "keep";

function still(): boolean {
  return window.matchMedia("(prefers-reduced-motion: reduce)").matches;
}

function clamp(value: number, low: number, high: number): number {
  return Math.min(high, Math.max(low, value));
}

/**
 * The terminal panel's tab row as a strip that scrolls sideways (the user's pick, 2026-11-28, S2
 * and P1 on the canvas): the tabs narrow first, each to its own width or TAB_FLOOR, and only then
 * does the row scroll, its scrollbar hidden. A side with tabs out of sight fades out
 * (`listClass`: the CSS draws it), a plain wheel turned over the row moves it sideways (a sideways
 * swipe is the browser's own), and the shown tab is brought whole into sight, clear of the fades.
 *
 * Each tab's floor is a rule of a sheet of its own (`data-tab-id`), since the tab's own style is
 * the drag's (lib/tabReorder). `held` says a tab is being dragged: the wheel moves nothing then.
 */
export function useTabScroll(list: Ref<HTMLElement | null>, held: () => boolean) {
  const overflows = ref(false);
  const fadeStart = ref(false);
  const fadeEnd = ref(false);

  /* ---------- the fades ---------- */

  /** Which sides hide tabs. */
  function edges(): void {
    const row = list.value;
    if (!row) return;
    const max = row.scrollWidth - row.clientWidth;
    overflows.value = max > 0.5;
    fadeStart.value = max > 0.5 && row.scrollLeft > 0.5;
    fadeEnd.value = max > 0.5 && row.scrollLeft < max - 0.5;
  }

  function fadeOf(row: HTMLElement): number {
    return Math.min(FADE_MAX, FADE_SHARE * row.clientWidth);
  }

  /* ---------- the floors ---------- */

  let sheet: HTMLStyleElement | null = null;
  let measuring = 0;
  /** Tabs are growing in or shrinking away: they are measured once they stand. */
  let waiting = false;

  /** Each tab's own width, its name whole (up to its cap), as it would be with all the room it
   * wants: its floor is that or TAB_FLOOR, whichever is less, so a short name never grows. */
  function measure(): void {
    measuring = 0;
    const row = list.value;
    if (!row || !sheet) return;
    const tabs = Array.from(row.querySelectorAll<HTMLElement>(":scope > .tab[data-tab-id]"));
    const moving = tabs.flatMap((tab) => tab.getAnimations()).filter((motion) => motion.playState === "running");
    if (moving.length) {
      edges();
      if (waiting) return;
      waiting = true;
      void Promise.allSettled(moving.map((motion) => motion.finished)).then(() => {
        waiting = false;
        measureSoon();
      });
      return;
    }
    const counted = tabs.filter((tab) => !tab.classList.contains("pinned"));
    row.classList.add("measuring");
    const widths = counted.map((tab) => Math.ceil(tab.getBoundingClientRect().width));
    row.classList.remove("measuring");
    const rules = counted.map((tab, i) => `.tablist > .tab[data-tab-id="${Number(tab.dataset.tabId)}"]:not(.pinned) { min-width: ${Math.min(widths[i], TAB_FLOOR)}px; }`).join("\n");
    if (sheet.textContent !== rules) sheet.textContent = rules;
    edges();
  }

  function measureSoon(): void {
    if (!measuring) measuring = requestAnimationFrame(measure);
  }

  /* ---------- gliding ---------- */

  let frame = 0;
  /** Where the wheel's notches add up to while the row glides there. */
  let wheelTo: number | null = null;

  function stop(): void {
    if (frame) cancelAnimationFrame(frame);
    frame = 0;
    wheelTo = null;
  }

  /** The row glides to where `target` says, frame by frame (a tab still growing in moves it on),
   * easing out as it comes. */
  function glide(target: () => number | null, moving: () => boolean = () => false): void {
    const row = list.value;
    if (!row) return;
    if (frame) cancelAnimationFrame(frame);
    const started = performance.now();
    let at = row.scrollLeft;
    const step = (): void => {
      const to = target();
      if (to === null || !row.isConnected) return stop();
      const left = to - at;
      if ((Math.abs(left) < 0.5 && !moving()) || performance.now() - started > GLIDE_MAX_MS) {
        row.scrollLeft = to;
        frame = 0;
        wheelTo = null;
        return;
      }
      at += Math.sign(left) * Math.min(Math.abs(left), Math.max(1, Math.abs(left) * GLIDE));
      row.scrollLeft = at;
      frame = requestAnimationFrame(step);
    };
    frame = requestAnimationFrame(step);
  }

  /* ---------- the shown tab ---------- */

  /** Where the row stands for a tab to show whole, clear of the fades; a tab wider than the room
   * shows its start. The first tab puts the row at its start, and the last at its end unless that
   * would cut its start: nothing is out of sight on that side to fade. */
  function placeFor(row: HTMLElement, tab: HTMLElement): number {
    const fade = fadeOf(row);
    const max = Math.max(0, row.scrollWidth - row.clientWidth);
    const box = row.getBoundingClientRect();
    const own = tab.getBoundingClientRect();
    const left = own.left - box.left - row.clientLeft + row.scrollLeft;
    const right = left + own.width;
    if (!tab.previousElementSibling) return 0;
    if (!tab.nextElementSibling && left >= max) return max;
    let to = row.scrollLeft;
    if (to < right + fade - row.clientWidth) to = right + fade - row.clientWidth;
    if (to > left - fade) to = left - fade;
    return clamp(to, 0, max);
  }

  /** The tab comes whole into sight: gliding, unless motion is reduced; `keep` (the row resized)
   * at once, unless the row glides already, to where it follows the tab. */
  function reveal(tab: HTMLElement | null, how: Reveal): void {
    const row = list.value;
    if (!row) return;
    if (how === "keep") {
      if (frame) return;
      how = "jump";
    }
    if (how === "anew") {
      stop();
      row.scrollLeft = 0;
    }
    if (!tab) return edges();
    if (how !== "glide" || still()) {
      stop();
      row.scrollLeft = placeFor(row, tab);
      return edges();
    }
    wheelTo = null;
    // A tab that has just opened grows to its width: the row follows it until it has.
    glide(
      () => (tab.isConnected ? placeFor(row, tab) : null),
      () => tab.getAnimations().some((motion) => motion.playState === "running"),
    );
  }

  /* ---------- the row's own events ---------- */

  function onScroll(): void {
    edges();
  }

  /** A click on a tab: once it is the one shown, it comes whole into sight (it may be already, and
   * then nothing else changes for it). The click that ends a drag opens nothing. */
  function onClick(event: MouseEvent): void {
    const tab = (event.target as Element | null)?.closest<HTMLElement>(".tab[data-tab-id]");
    if (!tab || held()) return;
    void nextTick(() => {
      if (tab.classList.contains("on")) reveal(tab, "glide");
    });
  }

  /** A plain wheel moves the row sideways while it has tabs out of sight; with none, the wheel is
   * left alone. A mouse's notch glides (notches in a row add up), a trackpad's stream follows the
   * fingers, a sideways swipe (and Shift with a wheel) is the browser's own. */
  function onWheel(event: WheelEvent): void {
    const row = list.value;
    if (!row) return;
    const max = row.scrollWidth - row.clientWidth;
    if (max < 1) return;
    if (Math.abs(event.deltaX) >= Math.abs(event.deltaY)) {
      stop();
      return;
    }
    event.preventDefault();
    if (held()) return;
    const px = event.deltaMode === 1 ? event.deltaY * 16 : event.deltaMode === 2 ? event.deltaY * row.clientWidth : event.deltaY;
    const notch = event.deltaMode !== 0 || (Math.abs(px) >= NOTCH && Number.isInteger(px));
    if (!notch || still()) {
      stop();
      row.scrollLeft += px;
      return;
    }
    wheelTo = clamp((frame && wheelTo !== null ? wheelTo : row.scrollLeft) + px, 0, max);
    glide(() => wheelTo);
  }

  function listClass(): Record<string, boolean> {
    return { overflows: overflows.value, "fade-start": fadeStart.value, "fade-end": fadeEnd.value };
  }

  /* ---------- watching the row ---------- */

  // A tab added, closed, renamed or given a mark (its agent's dot) changes the floors; so may the
  // row's width (a narrow row's tabs show less).
  const changes = new MutationObserver(measureSoon);
  const sizes = new ResizeObserver(() => {
    edges();
    measureSoon();
  });
  watch(list, (row, old) => {
    if (old) sizes.unobserve(old);
    changes.disconnect();
    if (row) {
      sizes.observe(row);
      changes.observe(row, { childList: true, subtree: true, characterData: true });
      measureSoon();
    }
  });

  onMounted(() => {
    sheet = document.createElement("style");
    sheet.dataset.pitwall = "tab-floors";
    document.head.appendChild(sheet);
    if (list.value) {
      sizes.observe(list.value);
      changes.observe(list.value, { childList: true, subtree: true, characterData: true });
    }
    measureSoon();
    // The row's font may come after the first measure.
    void document.fonts?.ready.then(measureSoon);
  });

  onBeforeUnmount(() => {
    stop();
    if (measuring) cancelAnimationFrame(measuring);
    changes.disconnect();
    sizes.disconnect();
    sheet?.remove();
    sheet = null;
  });

  return { listClass, onClick, onScroll, onWheel, reveal, stop };
}
