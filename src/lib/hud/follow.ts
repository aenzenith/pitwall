// A popup lifted into the top layer (lib/hud/lift) leaves the box it stood in: its `position: absolute`
// is the window's then. `follow` hands it that box (its frame: the screen, a pane, the panel's stage)
// as CSS variables, at once and then whenever it may have moved, so its CSS places it where it
// stood: --fx and --fy the frame's left and top, --fw and --fh its size, --fr and --fb its right and
// bottom edges' distance from the window's. A frame out of sight (no size) hides it.
// Where the HUD kit runs (KIT.started), it is told in each frame in which the kit reads its boxes
// again (a change in the DOM, a scroll, an animation, the window's size: whatever can move a frame),
// after that frame's layout and before the kit reads them, so the kit's marks on the popup go with it
// in the same frame: nothing is read while nothing moves. Elsewhere it looks each frame.
// Without the top layer (an engine before WebKit 17) nothing is lifted, and nothing is done.

import { canLift } from "./lift";
import { KIT } from "./kit";

/** Follows `frame()`'s box until the returned stop is called or the element leaves the DOM. */
export function follow(el: HTMLElement | null | undefined, frame: () => Element | null | undefined): () => void {
  if (!canLift || !el) return () => {};
  let raf = 0;
  let last = "";
  let off: (() => void) | null = null;
  const place = (): boolean => {
    if (!el.isConnected) return false;
    const box = frame()?.getBoundingClientRect();
    const seen = !!box && box.width > 0 && box.height > 0;
    const key = seen ? `${box.left} ${box.top} ${box.width} ${box.height} ${innerWidth} ${innerHeight}` : "";
    if (key !== last) {
      last = key;
      if (seen) {
        el.style.setProperty("--fx", `${box.left}px`);
        el.style.setProperty("--fy", `${box.top}px`);
        el.style.setProperty("--fw", `${box.width}px`);
        el.style.setProperty("--fh", `${box.height}px`);
        el.style.setProperty("--fr", `${innerWidth - box.right}px`);
        el.style.setProperty("--fb", `${innerHeight - box.bottom}px`);
      }
      el.style.visibility = seen ? "" : "hidden";
    }
    return true;
  };
  const stop = (): void => {
    cancelAnimationFrame(raf);
    off?.();
    off = null;
    removeEventListener("resize", onResize);
  };
  const onResize = (): void => {
    if (!place()) stop();
  };
  if (KIT.started) {
    place();
    off = KIT.onPlaced(() => {
      if (!place()) stop();
    });
    addEventListener("resize", onResize);
    return stop;
  }
  const step = (): void => {
    if (!place()) return;
    raf = requestAnimationFrame(step);
  };
  step();
  return stop;
}
