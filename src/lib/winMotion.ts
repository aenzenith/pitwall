import { KIT } from "./hud/kit";

/*
 * How a Files window and the floating terminal card come, go, fold into their sidebar entry and
 * change their box (the user's pick, 2026-12-11, H1 "İz çizgisi"): the box fades where it stands, and
 * a line of the kit's flies to where it goes. No frame scales the content or lays it out again: what
 * moves is an opacity, a few pixels of transform and the line, so nothing waits on a layout while it
 * runs (the card's glide from the bottom to a card took 20 to 40 ms a frame in WebKit, laying the
 * whole panel out each frame).
 */

type KitRoot = HTMLElement & { _hA?: number; _hLeave?: boolean };

export const stillMotion = (): boolean => matchMedia("(prefers-reduced-motion: reduce)").matches;

/** The line's flight. */
const FLY_MS = 240;
const FLY_EASE = "cubic-bezier(0.4, 0, 0.2, 1)";
/** A box coming in where it stands: the ease that ends softly. */
export const IN_EASE = "cubic-bezier(0.2, 0, 0, 1)";
/** The trace's layer: over the windows (60) and the panel (40), under a dialog (80). */
const TRACE_Z = "79";

/**
 * The kit's glass and light follow a root's own motion: its opacity as the root's alpha (`_hA`,
 * `_hLeave` while it goes), read each frame while the motion runs (its delay too). A root that came
 * in is whole again at the end; one that went keeps its alpha, for whoever hides it.
 */
export function followKit(el: Element, motion: Animation, leaving: boolean): void {
  const root = el as KitRoot;
  root._hLeave = leaving;
  KIT.touch(400);
  const tick = (): void => {
    if (motion.playState !== "running") {
      if (!leaving) {
        delete root._hA;
        root._hLeave = false;
      }
      KIT.dirty();
      return;
    }
    root._hA = Number(getComputedStyle(root).opacity);
    KIT.touch(120);
    requestAnimationFrame(tick);
  };
  tick();
}

/** A root a motion left with an alpha of its own, once it is hidden: whole again for the next time. */
export function letKitGo(el: Element): void {
  const root = el as KitRoot;
  delete root._hA;
  root._hLeave = false;
  KIT.dirty();
}

function toward(from: DOMRect, to: DOMRect): string {
  return `translate(${to.left - from.left}px, ${to.top - from.top}px) scale(${to.width / Math.max(1, from.width)}, ${to.height / Math.max(1, from.height)})`;
}

/**
 * A line flies from one box to another: a pane of the kit's drawn as its frame alone (`data-hframe`),
 * standing whole (`data-hwhole`), in a root of its own over the windows. That root is none of the
 * kit's occluding kinds, so it hides no words under it. Its box only moves by a transform; the kit
 * draws its line where it stands each frame, a pixel wide at any size. `whole`: it is there at once
 * (the box it stands for went at once), else it comes in. `landed` runs as it arrives.
 */
export function fly(from: DOMRect, to: DOMRect, opts: { ms?: number; delay?: number; cut?: string; whole?: boolean; landed?: () => void } = {}): void {
  if (stillMotion() || !KIT.gl || from.width < 2 || to.width < 2) {
    opts.landed?.();
    return;
  }
  const el = document.createElement("div") as KitRoot;
  el.className = "win-trace";
  el.setAttribute("aria-hidden", "true");
  el.dataset.hroot = "trace";
  el.dataset.z = TRACE_Z;
  el.dataset.h = "pane";
  el.dataset.hframe = "";
  el.dataset.hwhole = "";
  el.dataset.cut = opts.cut ?? "8 8 8 8";
  Object.assign(el.style, {
    position: "fixed",
    left: `${from.left}px`,
    top: `${from.top}px`,
    width: `${from.width}px`,
    height: `${from.height}px`,
    margin: "0",
    pointerEvents: "none",
    transformOrigin: "0 0",
    opacity: opts.whole ? "1" : "0",
  });
  el._hA = opts.whole ? 1 : 0;
  document.body.appendChild(el);
  const motion = el.animate(
    [
      { transform: "none", opacity: opts.whole ? 1 : 0 },
      { opacity: 1, offset: 0.12 },
      { opacity: 1, offset: 0.72 },
      { transform: toward(from, to), opacity: 0 },
    ],
    { duration: opts.ms ?? FLY_MS, delay: opts.delay ?? 0, easing: FLY_EASE, fill: "both" },
  );
  let over = false;
  const end = (): void => {
    if (over) return;
    over = true;
    el.remove();
    KIT.dirty();
    opts.landed?.();
  };
  motion.onfinish = end;
  motion.oncancel = end;
  followKit(el, motion, false);
}

/**
 * A box that changed its place or size at once (the panel from the bottom to a card and back, a card
 * or a window filling its room): it is hidden there, its old box's line flies to the new one, and it
 * comes in under the line's end. Laid out once, at its new size, before anything is seen.
 */
export function swapBox(el: HTMLElement, from: DOMRect, to: DOMRect, opts: { cut?: string } = {}): Animation | null {
  if (stillMotion()) return null;
  fly(from, to, { whole: true, cut: opts.cut });
  const motion = el.animate([{ opacity: 0 }, { opacity: 0, offset: 0.54, easing: IN_EASE }, { opacity: 1 }], { duration: 280 });
  followKit(el, motion, false);
  return motion;
}

/** A box folding into its entry in the sidebar: it fades where it stands, its line flies into the
 * entry, and the entry lights as it lands. */
export function foldInto(el: HTMLElement, entry: Element | null, entryBox: DOMRect, opts: { cut?: string } = {}): Animation {
  const box = el.getBoundingClientRect();
  fly(box, entryBox, { delay: 30, cut: opts.cut, landed: () => entry && KIT.light(entry, "white", 0.9) });
  const motion = el.animate(
    [
      { transformOrigin: "50% 50%", transform: "none", opacity: 1 },
      { transformOrigin: "50% 50%", transform: "scale(0.985)", opacity: 0 },
    ],
    { duration: 120, easing: "ease-out", fill: "forwards" },
  );
  followKit(el, motion, true);
  return motion;
}

/** A box coming back out of its entry: the entry lights, a line flies from it to the box, and the box
 * comes in where it stands as the line arrives. */
export function growFrom(el: HTMLElement, entry: Element | null, entryBox: DOMRect, opts: { cut?: string } = {}): Animation {
  const box = el.getBoundingClientRect();
  if (entry) KIT.light(entry, "white", 0.9);
  fly(entryBox, box, { ms: 220, cut: opts.cut });
  const motion = el.animate(
    [
      { transformOrigin: "50% 50%", transform: "scale(0.985)", opacity: 0 },
      { transformOrigin: "50% 50%", transform: "none", opacity: 1 },
    ],
    { duration: 130, delay: 140, easing: IN_EASE, fill: "backwards" },
  );
  followKit(el, motion, false);
  return motion;
}
