// What the night's road shares between the ground that draws it (window/night/NightGround) and the
// Overview that is looked at through it (window/overview): the scene drawing right now, how the
// road is looked at, and each frame as it is drawn, so the page can lay its words and its pointer
// over the road without a canvas of its own.

import { reactive, ref, shallowRef } from "vue";

import type { Agent } from "../types";
import type { Look } from "./paint";
import type { Frame, Scene } from "./scene";

/** The scene drawing now: null while there is none (another page on a plain ground, the light
 * theme off the Overview, no WebGL 2). */
export const liveScene = shallowRef<Scene | null>(null);

/** A card from the tray held over the road: its project's lane, the agent its give starts, where it
 * would go, and that agent's refill (ms) when a card can wait for it. */
export type Holding = { path: string; agent: Agent; target: "now" | "refill" | null; refill: number | null };

/** How the Overview looks at the road: the lane looked at and the one pointed at (by path), the
 * moment flown to (`lap:<id>`, `refill:<agent>`, `dry:<agent>`), the gate pointed at, the horizon
 * picked in hours, a card held. */
export const look = reactive({
  focus: null as string | null,
  hot: null as string | null,
  fly: null as string | null,
  hotGate: null as string | null,
  hours: 4,
  held: null as Holding | null,
});

/** Where the pointer is over the page, -1 to 1 across and down: the camera leans after it. Kept out
 * of Vue: it changes with every move. */
export const lean = { x: 0, y: 0 };

/** The Overview's fly-in, once in the window's life, has brought the camera near enough for the
 * road's words (or there was none to wait for): the page lays them over the road from then on. */
export const landed = ref(false);

/** How near the lens draws the road (1, or less) and how far its centre is moved across and down
 * (CSS pixels) from the middle of the page's room: where the room the Overview's panels leave between
 * them is smaller than the road with its words, the Overview fits the road into it (the ground eases
 * to what it asks). */
export const fit = { zoom: 1, x: 0, y: 0 };

/** The horizon the wheel is heading for, in hours (the camera eases to it; `look.hours` is the
 * same to a tenth, what the page says of it). */
export const horizon = { target: 4 };

/** The horizon the camera had before it flew to a moment: put back when it flies back to now. */
let flownFrom: number | null = null;

/** The camera to the moment `key`, the horizon opened to `hours` when it is nearer (so the moment
 * stays on the road); from one moment to another, the horizon before the first is kept. */
export function flyTo(key: string, hours: number): void {
  if (!look.fly) flownFrom = horizon.target;
  if (horizon.target < hours) {
    horizon.target = hours;
    look.hours = tenth(hours);
  }
  look.fly = key;
}

/** The camera back to now from a moment flown to, and to the horizon it had before it flew. */
export function flyBack(): void {
  if (!look.fly) return;
  look.fly = null;
  if (flownFrom !== null) {
    horizon.target = flownFrom;
    look.hours = tenth(flownFrom);
  }
  flownFrom = null;
}

/** A horizon the user picked (the wheel, the control): none while a moment is flown to. */
export function setHorizon(hours: number): void {
  horizon.target = hours;
  look.hours = tenth(hours);
}

function tenth(hours: number): number {
  return Math.round(hours * 10) / 10;
}

/** `settled`: the camera has stopped where it was asked to look (no fly-in, ease or lean under way). */
type Listener = (scene: Scene, look: Look, settled: boolean) => void;

const listeners = new Set<Listener>();

/** Called after each frame drawn, with the look it was drawn with. */
export function onFrame(listener: Listener): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

export function framed(scene: Scene, frame: Look, settled: boolean): void {
  for (const listener of listeners) listener(scene, frame, settled);
}

let waker: () => void = () => undefined;

/** The ground's way to be asked for frames again (on a still ground it draws only when asked). */
export function setWaker(wake: () => void): void {
  waker = wake;
}

/** Something the road shows has moved: frames until the camera settles again. */
export function wake(): void {
  waker();
}

/** What the Overview draws over the road on the road's own context (its cockpit, lib/night/cockpit):
 * `before` the road's pass, with what it is about to be drawn with; `after` it, true while what it
 * draws is still moving and wants frames on a still ground. `idle`: the ground moves by itself;
 * `reduce`: the system asks for less motion. */
export type Overlay = {
  before(scene: Scene, frame: Frame): void;
  after(scene: Scene, idle: boolean, reduce: boolean): boolean;
};

let overlay: Overlay | null = null;

/** The overlay the ground draws on the Overview from now on (null: none). */
export function setOverlay(next: Overlay | null): void {
  overlay = next;
  waker();
}

export function overlayNow(): Overlay | null {
  return overlay;
}
