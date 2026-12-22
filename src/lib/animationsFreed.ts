/**
 * Animations let go once they are over, for WebKit (macOS, Linux; Windows' WebView2 is Chromium).
 *
 * WebKit never frees an animation the page has been handed (`getAnimations()`, `Element.animate`)
 * once it ended by itself or its element went: the animation, its effect and the element it ran on
 * stay for as long as the page does. The kit asks for the running ones in each frame something
 * moves, so every tool call of a chat left four behind, with what they held (measured 22 Dec 2026: 10,000
 * in a window open three hours). Taking its effect and its timeline off an animation that is over
 * frees them all, so each one handed out is noted here and let go that way.
 *
 * Only one that no longer does anything is touched: cancelled, a transition that ended, or one of
 * the page's own that ended and holds no last frame (or whose element is gone). It is let go a sweep
 * after it was first seen over. A sweep looks in a frame of the page's own, never in a bare timer:
 * the ends are told as a frame is made, so whoever waits for one has heard it by the next sweep, and
 * a window that isn't shown (no frame, no ends) lets go of nothing. Nothing is looked at while
 * nothing starts or ends.
 */
import { isWindows } from "./platform";

const SWEEP_MS = 1000;

const handed = new Set<Animation>();
/** Seen over at the last sweep: let go at the next. */
let over = new Set<Animation>();
let timer = 0;

function isOver(each: Animation): boolean {
  if (each.playState === "idle") return true;
  if (each.playState !== "finished") return false;
  const effect = each.effect as KeyframeEffect | null;
  if (!effect?.target?.isConnected) return true;
  // A CSS animation that ended stays its element's until the style names another.
  if ("animationName" in each) return false;
  const { fill } = effect.getTiming();
  return "transitionProperty" in each || fill === "none" || fill === "auto" || fill === "backwards";
}

function sweep(): void {
  timer = 0;
  const seen = new Set<Animation>();
  for (const each of handed) {
    if (!isOver(each)) continue;
    if (!over.has(each)) {
      seen.add(each);
      continue;
    }
    // Cancelled first, unheard: whoever still holds it reads "idle", never "running" again.
    each.oncancel = null;
    each.cancel();
    each.effect = null;
    each.timeline = null;
    handed.delete(each);
  }
  over = seen;
  if (over.size) sweepSoon();
}

function sweepSoon(): void {
  if (!timer && handed.size) timer = window.setTimeout(() => requestAnimationFrame(sweep), SWEEP_MS);
}

function note(list: Animation[]): Animation[] {
  for (const each of list) handed.add(each);
  sweepSoon();
  return list;
}

/** Heard from the window's start on, before anything of the page asks for an animation. */
export function freeAnimations(): void {
  if (isWindows) return;
  const ofDocument = Document.prototype.getAnimations;
  const ofElement = Element.prototype.getAnimations;
  const animate = Element.prototype.animate;
  if (!ofDocument || !ofElement || !animate) return;
  Document.prototype.getAnimations = function () {
    return note(ofDocument.call(this));
  };
  Element.prototype.getAnimations = function (options) {
    return note(ofElement.call(this, options));
  };
  Element.prototype.animate = function (...args) {
    const made = animate.apply(this, args);
    note([made]);
    return made;
  };
  for (const end of ["transitionend", "transitioncancel", "animationend", "animationcancel"]) window.addEventListener(end, sweepSoon, { capture: true, passive: true });
}
