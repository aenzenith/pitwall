// The HUD kit (./kit) in a window without the road: the menu bar popover and the quick switcher. The
// window draws on a canvas of its own, its own WebGL 2 context, see-through, under the page's words
// (`#hud-gl`); what lies under the glass is the window's plain ground (UNDER), never a road, and the
// kit is driven as NightGround drives it (KIT.before, the scene's pass, KIT.after), only while the
// window shows. Without WebGL 2 (or with a lost context) the kit keeps its CSS glass.
//
// The window is made once and then hidden and shown: each show, its popup comes in again as a menu
// opens in the main window (useHudWindow: KIT.reopen), and each hide leaves it unseen for the next
// (KIT.shut) unless the system fades the window in itself (the popover on macOS, tray.rs).

import { onMounted, watch, type Ref } from "vue";

import { followRest, lights, SLOW_FPS } from "../night/rest";
import { visible } from "../store";
import { KIT } from "./kit";
import type { HudHost, HudScene } from "./types";

/** The ground under the glass, as the kit's small copy of "the road" holds it: the night's and the
 * dusk's (an opaque pane lets 3.5 % through, a dusk one 2.5 %: this is what shows there). */
const UNDER = { night: [0.02, 0.026, 0.036], dusk: [0.9, 0.905, 0.915] } as const;

class BareScene implements HudScene {
  readonly gl: WebGL2RenderingContext;
  readonly canvas: HTMLCanvasElement;
  w = 1;
  h = 1;
  scale = 1;
  /** Set by the kit while its opaque sheets are in the depth buffer: nothing here reads it. */
  depthTest = false;

  /** Throws when the machine gives no WebGL 2: the CSS glass then. */
  constructor(canvas: HTMLCanvasElement) {
    // See-through and premultiplied, as the kit's light is: the window's own corners and what lies
    // past the glass stay clear. A depth buffer, for the kit's opaque sheets (holo.occlude).
    const gl = canvas.getContext("webgl2", { alpha: true, premultipliedAlpha: true, antialias: false, depth: true, stencil: false });
    if (!gl) throw new Error("hud: no WebGL 2");
    this.gl = gl;
    this.canvas = canvas;
  }

  get day(): boolean {
    return document.documentElement.dataset.theme === "light";
  }

  resize(w: number, h: number, scale: number): void {
    this.w = Math.max(1, w);
    this.h = Math.max(1, h);
    this.scale = scale;
    const width = Math.max(1, Math.round(this.w * scale));
    const height = Math.max(1, Math.round(this.h * scale));
    if (this.canvas.width !== width) this.canvas.width = width;
    if (this.canvas.height !== height) this.canvas.height = height;
  }

  /** The kit's small copy (`into`, its own target bound): the plain ground. The canvas: clear, so only
   * the glass the kit draws next shows. The depth the kit wrote before (occlude) is kept. */
  draw(_frame: unknown, into?: { width: number; height: number; scale: number }): void {
    const gl = this.gl;
    gl.colorMask(true, true, true, true);
    if (into) {
      gl.viewport(0, 0, into.width, into.height);
      const [r, g, b] = this.day ? UNDER.dusk : UNDER.night;
      gl.clearColor(r, g, b, 1);
    } else {
      gl.bindFramebuffer(gl.FRAMEBUFFER, null);
      gl.viewport(0, 0, this.canvas.width, this.canvas.height);
      gl.clearColor(0, 0, 0, 0);
    }
    gl.clear(gl.COLOR_BUFFER_BIT);
  }

  dispose(): void {
    this.gl.getExtension("WEBGL_lose_context")?.loseContext();
  }
}

let canvas: HTMLCanvasElement | null = null;
let ground: HTMLElement | null = null;
let scene: BareScene | null = null;
let raf = 0;
let breath = 0;

const scale = (): number => Math.min(2, window.devicePixelRatio || 1);

/** What the kit asks of its host: the whole window is the room, no road to dim (page 0), and its lights
 * rest as the main window's do (only a window that stays is followed: mountBare). */
const host: HudHost = {
  lens: () => ({ x: 0, y: 0, w: Math.max(1, window.innerWidth), h: Math.max(1, window.innerHeight) }),
  wake: () => schedule(),
  page: () => 0,
  rests: () => lights.value === "stop",
};

function fit(): void {
  if (!scene) return;
  scene.resize(window.innerWidth, window.innerHeight, scale());
  schedule();
}

function schedule(): void {
  if (breath) {
    clearTimeout(breath);
    breath = 0;
  }
  if (!raf && scene && visible.value) raf = requestAnimationFrame(frame);
}

function cancel(): void {
  if (raf) cancelAnimationFrame(raf);
  if (breath) clearTimeout(breath);
  raf = 0;
  breath = 0;
}

/** One pass, as NightGround's: the kit reads the page and draws its small copy, the scene clears the
 * canvas, the kit draws its light. What moves has asked for the next frame already (host.wake); what
 * only breathes (a pulse, a tick at work) comes at the rate the kit says, asked for half a frame early
 * so that it falls on the screen's frame nearest it. Always the same function: the kit runs it after
 * the page's own frame callbacks (its late frames). */
function frame(): void {
  raf = 0;
  const sc = scene;
  if (!sc || !visible.value) return;
  if (sc.scale !== scale()) fit();
  KIT.before(sc, null);
  sc.draw(null);
  const wants = Math.min(KIT.after(), lights.value === "slow" ? SLOW_FPS : Infinity);
  if (wants && !raf && !breath) breath = window.setTimeout(() => ((breath = 0), schedule()), 1000 / wants - 8);
}

function make(target: HTMLCanvasElement): void {
  try {
    scene = new BareScene(target);
  } catch {
    scene = null;
    KIT.detach();
    return;
  }
  KIT.attach(scene, host);
  fit();
}

function lost(event: Event): void {
  if (!scene) return;
  // Asked back: the restored context gets a new scene.
  event.preventDefault();
  scene = null;
  KIT.detach();
  cancel();
}

/** A frame now, not at the next one the screen gives: a show's first frame is the entrance's, never
 * the last one the window had when it was hidden (a hidden window draws nothing). */
function drawNow(): void {
  if (!scene || !visible.value) return;
  if (raf) cancelAnimationFrame(raf);
  raf = 0;
  frame();
}

/** Once per window, before its page mounts (main.ts): the window's ground and the canvas under the
 * words, the kit listening, the context made. The ground (`#hud-ground`, cut as the pane is) stands
 * at once and stays: the window is opaque from its first frame, the kit's light comes in over it, and
 * the CSS glass has it under it as well. `html[data-hud]` turns the kit's tokens and places on
 * (styles/hud.css). `stays`: the window stands beside others (the terminals'), so its lights rest
 * behind them as Settings › Appearance says of the main window; the others show only while used. */
export function mountBare(stays = false): void {
  if (canvas) return;
  document.documentElement.dataset.hud = "";
  canvas = document.createElement("canvas");
  canvas.id = "hud-gl";
  canvas.setAttribute("aria-hidden", "true");
  ground = document.createElement("div");
  ground.id = "hud-ground";
  ground.setAttribute("aria-hidden", "true");
  document.body.prepend(canvas);
  document.body.prepend(ground);
  KIT.start();
  canvas.addEventListener("webglcontextlost", lost);
  canvas.addEventListener("webglcontextrestored", () => canvas && make(canvas));
  make(canvas);
  window.addEventListener("resize", fit);
  // A window moved to a screen of another scale keeps its size: the next frame fits the canvas.
  watch(visible, (on) => (on ? schedule() : cancel()));
  if (stays) followRest();
  watch(lights, schedule);
}

/** The window's popup root (`data-hroot="menu"`, its `data-h` pane): it comes in again at every show,
 * as a menu opens in the main window, and is left unseen at every hide. `windowFades`: the system fades
 * the window in itself (the popover on macOS), so the page draws the entrance's light alone. */
export function useHudWindow(root: Ref<HTMLElement | null>, options: { windowFades?: boolean } = {}): void {
  const fades = !options.windowFades;
  const shown = (on: boolean): void => {
    const el = root.value;
    if (!el) return;
    if (on) {
      KIT.reopen(el, fades);
      drawNow();
    } else if (fades) KIT.shut(el);
  };
  onMounted(() => {
    if (visible.value) shown(true);
  });
  watch(visible, shown);
}

export const bareScene = (): HudScene | null => scene;
