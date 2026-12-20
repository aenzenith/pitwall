/**
 * When the main window's road moves, and the HUD kit's lights with it (Settings › Appearance › Road
 * motion, `settings.motion`): the road asks the most of the machine while it flows, so by default it
 * flows only where it is looked at. Told here: whether the window is the one in front, whether anyone
 * has touched it lately, and what the user picked. NightGround eases the road to a stand and back by
 * it; the kit's pulses (an agent's tick at work, a wait on you) stand only with nobody at the window,
 * never because the road does under a page. It says nothing while the road never moves at all
 * (Performans, a frozen or plain ground, Reduce Motion).
 */
import { computed, ref, watch } from "vue";
import { getCurrentWindow } from "@tauri-apps/api/window";

import { snapshot } from "../store";
import type { RoadMotion } from "../types";

/** The seconds without a touch the road may stop after; 0 is never. */
export const IDLES = [0, 30, 60] as const;

/** `motion` as it is followed: anything unknown, or none from an older core, is the default. */
export function motionIn(motion: RoadMotion | undefined): Required<RoadMotion> {
  return {
    behind: motion?.behind === "slow" || motion?.behind === "flow" ? motion.behind : "stop",
    overview: motion?.overview === "full" ? "full" : "adaptive",
    pages: motion?.pages === "flow" ? "flow" : "stop",
    idle: IDLES.find((seconds) => seconds === motion?.idle) ?? 0,
  };
}

export const motion = computed(() => motionIn(snapshot.value?.settings.motion));

/** This window is the one in front. Until the window says otherwise, it is. */
const front = ref(true);
/** In front, but neither the pointer nor a key was used for as long as the user picked. */
const idle = ref(false);

/** How the road is to move now: as it does, a few frames a second, or not at all. */
export type Pace = "flow" | "slow" | "stop";

/** Nobody is at the window, and it draws less for it: behind another, or left untouched. */
export const unwatched = computed(() => (front.value ? idle.value : motion.value.behind !== "flow"));

/** The road's pace where it is looked at (the Overview, the first run) or under a page's glass. */
export function paceOf(looked: boolean): Pace {
  const { behind, pages } = motion.value;
  if (front.value ? idle.value : behind === "stop") return "stop";
  if (!looked && pages === "stop") return "stop";
  return !front.value && behind === "slow" ? "slow" : "flow";
}

/** Frames a second while the window is behind others and Settings has it slow down there. */
export const SLOW_FPS = 15;

/** How a window's own lights move (the HUD kit's: an agent's tick at work, a wait on you): they go on
 * over a road that stands under a page, and rest or slow down only with nobody at the window. */
export const lights = computed(() => paceOf(true));

const TOUCHES = ["pointermove", "pointerdown", "wheel", "keydown"] as const;

/** Follows the window's focus and the user's hands, until the returned function is called. */
export function followRest(): () => void {
  let touched = performance.now();
  let timer = 0;
  let gone = false;
  let told = false;
  let unlisten: (() => void) | null = null;

  /** Asleep once nothing was touched for as long as picked; looked at again when that could be. */
  function look(): void {
    window.clearTimeout(timer);
    const wait = motion.value.idle * 1000;
    if (!wait) {
      idle.value = false;
      return;
    }
    const left = touched + wait - performance.now();
    idle.value = left <= 0;
    if (left > 0) timer = window.setTimeout(look, left + 20);
  }
  function touch(event: Event): void {
    touched = performance.now();
    // A press or a key reaches only the window in front, whatever its focus was last said to be.
    if (event.type === "pointerdown" || event.type === "keydown") front.value = true;
    if (idle.value) look();
  }
  function focus(on: boolean): void {
    told = true;
    front.value = on;
    if (!on) return;
    touched = performance.now();
    look();
  }

  for (const kind of TOUCHES) window.addEventListener(kind, touch, { capture: true, passive: true });
  const stop = watch(() => motion.value.idle, look, { immediate: true });
  void (async () => {
    try {
      const win = getCurrentWindow();
      const off = await win.onFocusChanged(({ payload }) => focus(payload));
      if (gone) return off();
      unlisten = off;
      const on = await win.isFocused();
      if (!told && on === false) front.value = false;
    } catch {
      // Without the window's word it counts as in front: the road flows rather than stands.
    }
  })();

  return () => {
    gone = true;
    unlisten?.();
    stop();
    window.clearTimeout(timer);
    for (const kind of TOUCHES) window.removeEventListener(kind, touch, { capture: true });
  };
}
