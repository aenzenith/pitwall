// The HUD kit's edge (src/lib/hud/kit.ts): what NightGround hands it and what the pages may ask of it.
// The `data-h` contract itself (kinds and attributes) is the canvas's KIT.md; see KIT-READY.

import type { Frame } from "../night/scene";

/** A session's live phase as the kit's state words (`data-state`; with `data-agent` claude or codex
 * for the colour of work and waits): the canvas's WORLD.TICK. */
export const HUD_TICK = {
  permission: "wait",
  asking: "wait",
  crashed: "crash",
  review: "review",
  working: "work",
  lap: "lap",
  running: "run",
  idle: "idle",
  off: "off",
} as const;

/** A box in CSS pixels. */
export type HudRect = { x: number; y: number; w: number; h: number };

/** What the road (NightGround) gives the kit while it draws: the page's room, a way to ask for a
 * frame, how far off the Overview the camera is (0 there, 1 on a page), whether the kit's own lights
 * rest (its pulses settle and ask for no frame: nobody is at the window, lib/night/rest; a road that
 * stands under a page stops none of them), whether nobody is at the window at all (a meter then takes
 * its new value at once) and, on the Overview, where a lane is on the screen. */
export type HudHost = {
  lens(): HudRect;
  wake(): void;
  page(): number;
  rests?(): boolean;
  unwatched?(): boolean;
  laneAt?(lane: number | string): [number, number] | null;
};

/** What the kit draws with: the road's Scene (lib/night/scene) in the main window, or a window's own
 * canvas without a road (lib/hud/bare: the popover, the quick switcher). `draw` paints what lies under
 * the glass: on the canvas, or with `into` on the kit's small copy (bound by the kit). */
export interface HudScene {
  readonly gl: WebGL2RenderingContext;
  readonly day: boolean;
  w: number;
  h: number;
  scale: number;
  depthTest: boolean;
  draw(frame: Frame | null, into?: { width: number; height: number; scale: number }): void;
}

/** A painter's frame (KIT.paint): `put` places one mark in CSS pixels; see KIT.md's mark table. */
// eslint-disable-next-line @typescript-eslint/no-explicit-any
export type HudPaint = (ctx: any) => void;

export interface HudKit {
  /** Once, in the window that has the road: the kit listens to the page from now on. */
  start(): void;
  attach(scene: HudScene, host: HudHost): void;
  detach(): void;
  /** Before and after each of the road's passes, on every page. `after` says how many more frames a
   * second the kit wants, 0 for none. `same`: the road is the one of the frame before, and so is the
   * copy of it under the glass. */
  before(scene: HudScene, frame: Frame | null, same?: boolean): void;
  after(): number;
  /** A modal root is up: the road under it may hold still. */
  held(): boolean;
  /** A root's light and words fade together (sets its `_hA`, `_hLeave` and opacity). */
  fade(root: HTMLElement, to: number, secs: number, done?: () => void): void;
  setTheme(name: "night" | "dusk"): void;
  setStill(still: boolean): void;
  /** Turns a sheet or pane over; `swap` runs edge on. */
  fold(el: Element, swap?: () => void, opts?: { dur?: number; done?: () => void }): void;
  /** A comet of light from an element or a point to an element, a point or `{ lane }`. */
  comet(
    from: Element | [number, number] | { lane: number | string },
    to: Element | [number, number] | { lane: number | string } | null,
    tone: string,
    land?: () => void,
    opts?: { dur?: number; light?: boolean | string; fromEdge?: "left" },
  ): void;
  rescan(el: Element): void;
  enter(root: Element, delay?: number): void;
  /** A window of the kit's own (lib/hud/bare) shown again: its popup comes in as a menu opens, the
   * glass whole, the rim drawn round and the frontier sweeping, each element after its data-delay;
   * with `fadeIn` (the default) its glass and words fade in over the menus' 0.12 s as well, for a
   * window the system doesn't fade in itself. Motion off: whole at once. */
  reopen(root: Element, fadeIn?: boolean): void;
  /** Such a window hidden: its popup stands unseen until `reopen`, so a show never starts from the
   * last frame it had. */
  shut(root: Element): void;
  tone(name: string): readonly [number, number, number];
  paint(el: Element, fn: HudPaint | null): void;
  readonly day: boolean;
  readonly still: boolean;
  /** The kit draws with WebGL now (the root has `h-gl`). */
  readonly gl: boolean;
  readonly time: number;
  onTheme(fn: (name: "night" | "dusk") => void): () => void;
  onStill(fn: (still: boolean) => void): () => void;
  /** Something moved that no event tells: measure again. */
  dirty(): void;
  /** Measure every frame for `ms` (a transform the kit can't hear, a Web Animation). */
  touch(ms?: number): void;
  light(el: Element, tone?: string | readonly number[], secs?: number): boolean;
  /** Told in each frame in which the kit reads its boxes again, just before it reads them, after the
   * page's layout (lib/hud/follow): what it moves is read where it went. Returns its stop. */
  onPlaced(fn: () => void): () => void;
  /** start() was called: the kit follows the page in this window. */
  readonly started: boolean;
  morph(el: Element, html: string): boolean;
  readonly NS: number;
}
