<script setup lang="ts">
// What the main window stands on: the night's road (lib/night), behind the sidebar and every page.
// The Overview looks at it: there it is the page's own content, drawn sharp and in full, and always
// drawn, whatever Settings › General's Zemin says: moving on Sahne, and on Donmuş and Sade a still
// frame drawn again at each change of what it shows (Reduce Motion stills it on Sahne too). Every
// other page in the dark theme lays glass over it: the camera eases up towards the horizon, the
// canvas is blurred and a scrim darkens it, and Zemin says whether it keeps moving (at half the
// frames and half the pixels), stands still once the camera has settled, or isn't drawn at all (a
// plain night). The light theme draws the day's road on the Overview only;
// its other pages stand on their own plain ground, as they always did. With no WebGL 2 there is no
// road, silently: the plain night shows, and the Overview's panels work without it.
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";

import { fit as fitted, flyBack, look, horizon, landed, lean, liveScene, framed, setWaker } from "../../lib/night/live";
import { ground as lanesAcross, laneSpan } from "../../lib/night/layout";
import { DAY, dryStretch, KP, laneX, minutes, NIGHT, paint, zOf, type Look } from "../../lib/night/paint";
import { momentOf, road } from "../../lib/night/road";
import { FAR, Scene } from "../../lib/night/scene";
import { busy as pace, NORMAL, share as particleShare, tunnel, working } from "../../lib/night/tunnel";
import { panelOver } from "../../lib/panel";
import { loadToday } from "../../lib/overview";
import { isWindows } from "../../lib/platform";
import { now, visible } from "../../lib/store";

const props = defineProps<{
  /** The page shown: the Overview, or any other. */
  page: string;
  /** How high the terminal panel stands along the bottom, in CSS pixels (0 when it doesn't). */
  panel: number;
}>();

/** The sidebar's width, and Windows' own title bar over everything: the page's room is what is
 * left, and the road is centred on it (the lens is shifted, the canvas still covers the window). */
const SIDEBAR = 232;
const TOP = isWindows ? 36 : 0;

/** The camera of the other pages, added to the Overview's: up and further back, looking at the
 * horizon, so the glass lies over the road's lights far away. */
const PAGE_CAMERA = { ey: -2.2, ez: 4, ay: 3.2, az: -20 };

/** Frames a second while another page keeps the road moving under its glass. */
const PAGE_FPS = 30;

const onOverview = computed(() => props.page === "overview");

/* ---------- what the root says: the theme and the ground ---------- */

// Read from the root's own attributes (lib/theme writes them), so the ground follows whatever set
// them last.
const root = document.documentElement;
const theme = ref(root.dataset.theme ?? "dark");
const ground = ref(root.dataset.ground ?? "scene");
const attributes = new MutationObserver(() => {
  theme.value = root.dataset.theme ?? "dark";
  ground.value = root.dataset.ground ?? "scene";
});

const motionQuery = typeof window.matchMedia === "function" ? window.matchMedia("(prefers-reduced-motion: reduce)") : null;
const reduce = ref(motionQuery?.matches ?? false);
const onMotion = (event: MediaQueryListEvent): void => {
  reduce.value = event.matches;
};

const dark = computed(() => theme.value !== "light");

/** A canvas at all: the Overview always (the day's road in the light theme); another page in the
 * dark theme unless the ground is plain. */
const drawn = computed(() => onOverview.value || (dark.value && ground.value !== "plain"));

/** The road moves by itself: the ground is a scene and the system doesn't ask for less motion.
 * Otherwise it is drawn as still frames, while the camera moves and when what it shows changes. */
const moving = computed(() => ground.value === "scene" && !reduce.value);

/* ---------- the scene ---------- */

const canvas = ref<HTMLCanvasElement | null>(null);
const box = ref<HTMLElement | null>(null);
let scene: Scene | null = null;
/** When the scene was made: it fades in over its first moments. */
let born = 0;
const pool = new Float32Array(32);

/** The Overview's fly-in plays once in the window's life, the first time it is shown moving. */
const intro = { t: 0, done: false };

/** The camera, eased towards where it is asked to look; on the Overview, the lens as the page fits
 * the road between its panels (`zoom`, and its centre moved by `fx`, `fy`). */
const cam = { pg: 0, tH: 0, hz: 4, cx: 0, fz: 0, foc: 0, mx: 0, my: 0, zoom: 1, fx: 0, fy: 0 };
let primed = false;

/** How long the lens takes to a new fit (ms), on a curve that starts and ends gently: a fit after
 * the lanes moved never zooms at once. */
const REFIT = 800;
const refit = { from: { zoom: 1, x: 0, y: 0 }, to: { zoom: 1, x: 0, y: 0 }, t0: -Infinity };

let raf = 0;
let last = 0;
let lastDrawn = 0;
/** Seconds the road has moved: what pulses and twinkles (still while nothing moves). */
let time = 0;
/** Something changed that a still frame has to show. */
let dirty = true;

/** The road under way (M3 · Hız tüneli, lib/night/tunnel): how far it has come (world units), its
 * speed now and how many of its particles come, both eased towards what the sessions at work ask
 * for. Only the particles read it: nothing tied to a time does. */
const run = { flow: 0, v: 0, share: 0, hours: 0, primed: false };
/** The sessions at work on the road, which the road's speed follows. */
const workingNow = computed(() => working(road.value));

function scale(): number {
  return onOverview.value ? Math.min(2, window.devicePixelRatio || 1) : 0.5;
}

function fit(): void {
  const el = box.value;
  if (!scene || !el) return;
  scene.resize(el.clientWidth, el.clientHeight, scale());
  dirty = true;
  schedule();
}

function lost(event: Event): void {
  // A context let go of because its scene wouldn't build isn't asked back.
  if (!scene) return;
  // Asked back: the restored context gets a new scene.
  event.preventDefault();
  liveScene.value = null;
  scene = null;
  cancel();
}

function restored(): void {
  if (canvas.value) make(canvas.value);
}

function make(target: HTMLCanvasElement): void {
  try {
    scene = new Scene(target, !dark.value);
  } catch {
    // No WebGL 2, or a program that won't build: the plain night shows through. A context that was
    // made all the same is let go, with whatever the scene had built in it.
    scene = null;
    target.getContext("webgl2")?.getExtension("WEBGL_lose_context")?.loseContext();
    return;
  }
  born = performance.now();
  liveScene.value = scene;
  fit();
}

function attach(target: HTMLCanvasElement): void {
  target.addEventListener("webglcontextlost", lost);
  target.addEventListener("webglcontextrestored", restored);
  make(target);
}

function detach(target: HTMLCanvasElement | null): void {
  target?.removeEventListener("webglcontextlost", lost);
  target?.removeEventListener("webglcontextrestored", restored);
  if (liveScene.value === scene) liveScene.value = null;
  scene?.dispose();
  scene = null;
  cancel();
}

// The canvas comes and goes with the page, the theme (each has its own) and the ground.
watch(
  canvas,
  (made, gone) => {
    if (gone) detach(gone);
    if (made) attach(made);
  },
  { flush: "post" },
);

/* ---------- the loop ---------- */

function cancel(): void {
  if (raf) cancelAnimationFrame(raf);
  raf = 0;
  last = 0;
}

function schedule(): void {
  if (!raf && scene && visible.value) raf = requestAnimationFrame(frame);
}

/** Asked for frames: on a still ground, until the camera settles again. */
function wakeUp(): void {
  dirty = true;
  schedule();
}

const ease = (from: number, to: number, a: number): number => from + (to - from) * a;
const settled = (a: number, b: number, eps = 0.002): boolean => Math.abs(a - b) < eps;
const clamp = (x: number, from: number, to: number): number => Math.max(from, Math.min(to, x));

/** The lane of a path on the road, or -1. */
function laneOf(path: string | null): number {
  return path === null ? -1 : road.value.lanes.findIndex((lane) => lane.path === path);
}

/** When the moment flown to comes, in the road's minutes; null once it has passed (or is gone). */
function flownTo(at: number): number | null {
  const fly = look.fly;
  if (!fly) return null;
  const t = momentOf(fly);
  return t !== null && t > at ? t : null;
}

function frame(stamp: number): void {
  raf = 0;
  const sc = scene;
  if (!sc || !visible.value) return;
  // Moved to a screen of another scale (the window's size the same): the canvas at its pixels.
  if (sc.scale !== scale()) fit();
  const real = last ? Math.min(0.25, (stamp - last) / 1000) : 0;
  last = stamp;
  const dt = Math.min(0.05, real);
  const ov = onOverview.value;
  const live = moving.value;
  if (live) time += real;
  // The road's speed eases to where it is heading (about two seconds), so more sessions at work
  // never make it jump; under another page's glass it comes at half of it, and on a still ground
  // not at all. Summed before a frame skipped under the glass returns: the flow keeps its pace at
  // any frame rate.
  const n = workingNow.value;
  const vTo = live ? NORMAL * pace(n) * (ov ? 1 : 0.5) : 0;
  const shareTo = particleShare(n, ov);
  const step = Math.min(0.1, real);
  if (!run.primed || !live) {
    run.v = vTo;
    run.share = shareTo;
    run.primed = true;
  } else {
    const k = 1 - Math.exp(-step * 1.1);
    run.v += (vTo - run.v) * k;
    run.share += (shareTo - run.share) * k;
  }
  run.flow += run.v * step;

  // Where the camera is asked to look, and how far it has got.
  const a = 1 - Math.exp(-dt * 4);
  const pgTo = ov ? 0 : 1;
  // The Overview's road stands still under the terminal panel, which only covers it (the user's
  // word, 2026-11-28): its camera and its fit never follow the panel's height, only its folded bar.
  // Another page's room ends at the panel.
  const tHTo = ov ? props.panel - panelOver.value : props.panel;
  const hzTo = horizon.target;
  const focus = ov ? laneOf(look.focus) : -1;
  const cxTo = focus >= 0 ? laneX(road.value, focus) : 0;
  const focTo = focus >= 0 ? 1 : 0;
  const mxTo = ov ? lean.x : 0;
  const myTo = ov ? lean.y : 0;
  const nowMin = minutes(Date.now());
  const fly = ov ? flownTo(nowMin) : null;
  if (look.fly && fly === null) flyBack();
  if (!primed) {
    // The first frame starts where it is asked to look: nothing swings into place at a start.
    Object.assign(cam, { pg: pgTo, tH: tHTo, hz: hzTo, cx: cxTo, foc: focTo, mx: mxTo, my: myTo, zoom: fitted.zoom, fx: fitted.x, fy: fitted.y });
    refit.from = refit.to = { zoom: fitted.zoom, x: fitted.x, y: fitted.y };
    refit.t0 = -Infinity;
    primed = true;
  }
  cam.pg = ease(cam.pg, pgTo, 1 - Math.exp(-real * 3));
  cam.tH = ease(cam.tH, tHTo, 1 - Math.exp(-real * 9));
  cam.hz = ease(cam.hz, hzTo, a);
  cam.mx = ease(cam.mx, mxTo, a * 0.5);
  cam.my = ease(cam.my, myTo, a * 0.5);
  cam.cx = ease(cam.cx, cxTo, a);
  cam.foc = ease(cam.foc, focTo, a);
  // A new fit sets out from where the lens stands; with Reduce Motion it comes at once.
  if (fitted.zoom !== refit.to.zoom || fitted.x !== refit.to.x || fitted.y !== refit.to.y) {
    refit.from = { zoom: cam.zoom, x: cam.fx, y: cam.fy };
    refit.to = { zoom: fitted.zoom, x: fitted.x, y: fitted.y };
    refit.t0 = reduce.value ? -Infinity : stamp;
  }
  const rk = clamp((stamp - refit.t0) / REFIT, 0, 1);
  const re = rk * rk * (3 - 2 * rk);
  cam.zoom = ease(refit.from.zoom, refit.to.zoom, re);
  cam.fx = ease(refit.from.x, refit.to.x, re);
  cam.fy = ease(refit.from.y, refit.to.y, re);
  const k = 1 / cam.hz;
  const fzTo = fly === null ? 0 : Math.max(-FAR + 12, -(fly - nowMin) * k);
  cam.fz = ease(cam.fz, fzTo, a * 0.8);

  // The fly-in, once, the first time the Overview is shown moving. Begun, it plays out behind another
  // page too (or ends there at once on a still ground); a page shown before the Overview ever was
  // leaves it for the Overview's first showing, and stands on the road as it is meanwhile.
  if (!intro.done && (ov || intro.t > 0)) {
    if (live) {
      intro.t += real;
      if (intro.t > 3.6) intro.done = true;
    } else intro.done = true;
  }
  const playing = !intro.done && (ov || intro.t > 0);
  const it = playing ? 1 - Math.pow(1 - clamp((intro.t - 0.1) / 3.4, 0, 1), 3) : 1;
  // The road's words come once the camera is nearly down: far up they would only pile together.
  if (ov && !landed.value && it > 0.9) landed.value = true;
  const fade = Math.min(playing ? clamp(intro.t / 1.3, 0, 1) : 1, clamp((stamp - born) / 600, 0, 1));

  const busy =
    !settled(cam.pg, pgTo) ||
    !settled(cam.tH, tHTo, 0.5) ||
    !settled(cam.hz, hzTo) ||
    !settled(cam.mx, mxTo) ||
    !settled(cam.my, myTo) ||
    !settled(cam.cx, cxTo) ||
    !settled(cam.foc, focTo) ||
    !settled(cam.zoom, fitted.zoom, 0.001) ||
    !settled(cam.fx, fitted.x, 0.3) ||
    !settled(cam.fy, fitted.y, 0.3) ||
    !settled(cam.fz, fzTo, 0.01) ||
    playing ||
    fade < 1;

  // Under another page's glass the road moves at half the frames.
  if (!ov && live && !busy && !dirty && stamp - lastDrawn < 1000 / PAGE_FPS - 2) {
    schedule();
    return;
  }
  lastDrawn = stamp;
  dirty = false;

  // Centred on the page's room (the sidebar's width across, the panel's height up), as the
  // Overview fits the road between its panels.
  sc.shift = [(SIDEBAR + 2 * cam.fx) / sc.w, (cam.tH - TOP - 2 * cam.fy) / sc.h];
  sc.zoom = cam.zoom;
  const pg = cam.pg * cam.pg * (3 - 2 * cam.pg);
  const C = PAGE_CAMERA;
  const lerp = (from: number, to: number, u: number): number => from + (to - from) * u;
  const eyeAt = (mx: number, my: number): [number[], number[]] => [
    [cam.cx * 0.9 + mx * 0.7, lerp(17, 4.7, it) - cam.foc * 1.0 - my * 0.3 + pg * C.ey, lerp(42, 11.6, it) + cam.fz * 0.92 - cam.foc * 2.4 + pg * C.ez],
    [cam.cx * 0.9 + mx * 0.55, pg * C.ay, -3.6 + cam.fz - cam.foc * 1.5 + pg * C.az],
  ];
  const [eye, at] = eyeAt(cam.mx, cam.my);
  // Without the pointer's lean too: what the Overview fits the road to.
  sc.camera(eye, at, cam.mx || cam.my ? eyeAt(0, 0) : [eye, at]);
  // Where the lines between sub-lanes are gone nearer the camera: a third of the way from now's line
  // down to the room's bottom.
  const nowAt = sc.project(0, 0, 0);
  const nearAt = nowAt ? sc.pick(nowAt[0], nowAt[1] + (sc.h - cam.tH - nowAt[1]) / 3) : null;
  const divNear = clamp(nearAt ? nearAt.z : 3, 0.6, 8);
  // Where the road meets the room's bottom: the particles low over the lanes fade out there.
  const footAt = nowAt ? sc.pick(nowAt[0], sc.h - cam.tH) : null;

  const held = ov && look.held ? look.held : null;
  const heldLane = held ? laneOf(held.path) : -1;
  const frameLook: Look = {
    now: nowMin,
    k,
    hours: cam.hz,
    time,
    clock: stamp,
    still: !live,
    snap: reduce.value,
    focus,
    hot: ov ? laneOf(look.hot) : -1,
    hotGate: ov ? look.hotGate : null,
    held: held ? { lane: heldLane, agent: held.agent, target: held.target, refill: held.refill === null ? null : minutes(held.refill) } : null,
  };
  const pal = sc.day ? DAY : NIGHT;
  const r = road.value;
  const turning = paint(sc, r, frameLook, pal, pool);
  const heldRefill = frameLook.held?.refill ?? null;
  // The lanes as the painter placed them this frame (lib/night/layout): their edges ease as they
  // come, go and widen, and the road's surface follows them.
  const across = lanesAcross;
  // The particles that come with the road, beside it, above it and a few low over its lanes, after
  // the painter's sprites (the wet road mirrors none of them); they go with the camera as it flies
  // along the road, and are stretched or squeezed along it with the horizon as the hour lines are.
  // On a still ground they stand where they were. Their scale follows the horizon a little behind
  // it and by its ratio, not its hours: a press from 2 h to 8 h sets them off gently instead of a
  // fifth of the way in one frame, and zooming in and out go alike.
  run.hours = live && run.hours > 0 ? run.hours * (cam.hz / run.hours) ** (1 - Math.exp(-Math.min(0.1, real) * 6)) : cam.hz;
  tunnel(sc, pal, {
    at: run.flow,
    v: run.v,
    share: run.share,
    hours: run.hours,
    shift: cam.fz * 0.92,
    foot: footAt ? footAt.z : 6,
    still: !live,
  });
  const span = (i: number): [number, number] => (i >= 0 && i < r.lanes.length ? laneSpan(r, i) : [1, 0]);
  const dropAt = span(heldLane);
  sc.draw({
    time,
    intro: fade,
    now: nowMin,
    k,
    kp: KP,
    road: [across.left, across.right],
    edges: across.edges,
    edgeCount: across.edgeCount,
    divs: across.divs,
    divCount: across.divCount,
    divNear,
    hot: span(frameLook.hot),
    focus: span(focus),
    drop: held && heldLane >= 0 ? [dropAt[0], dropAt[1], held.target === "refill" ? 1 : 0, 1] : [1, 0, 0, 0],
    dropCol: held ? [...(held.agent === "codex" ? pal.codex : pal.claude)] : [0, 0, 0],
    pads: [-2.4, heldRefill === null ? 0 : zOf(frameLook, heldRefill) + 0.45],
    dry: dryStretch(r, frameLook),
    pool,
    poolAt: across.poolAt,
    pools: across.pools,
  });
  // The Overview fits the road to its words only once the lanes stand in their places.
  framed(sc, frameLook, !busy && !across.shifting);

  // A light turning into its new look wants frames until it is done, on a still ground too.
  if (live || busy || turning) schedule();
  // Stopped: the next frame, woken however long after, starts the clock again instead of easing the
  // camera by the whole pause at once.
  else last = 0;
}

/* ---------- what wakes it ---------- */

setWaker(wakeUp);

// What the road shows changed, or where it is looked from: a still ground draws it once more.
watch([road, () => props.panel, onOverview, moving, now], wakeUp);
watch(() => [look.focus, look.hot, look.fly, look.hotGate, look.held?.target, look.held?.path], wakeUp);
watch(visible, (on) => (on ? wakeUp() : cancel()));
// The Overview draws at the screen's pixels, another page at half its own.
watch(onOverview, fit);

// Today's worked stretches, for the trails behind now: asked while the road is drawn, once a minute.
let todayTimer = 0;
function askToday(): void {
  if (visible.value && drawn.value) void loadToday();
}

let observer: ResizeObserver | null = null;

/** The screen's scale: a window moved to a screen of another keeps its size, so no resize tells it.
 * Its change wakes a still ground, and the next frame fits the canvas to the new one's pixels. */
let scaleQuery: MediaQueryList | null = null;
function followScale(): void {
  scaleQuery?.removeEventListener("change", onScale);
  scaleQuery = typeof window.matchMedia === "function" ? window.matchMedia(`(resolution: ${window.devicePixelRatio || 1}dppx)`) : null;
  scaleQuery?.addEventListener("change", onScale);
}
function onScale(): void {
  followScale();
  wakeUp();
}

onMounted(() => {
  attributes.observe(root, { attributes: true, attributeFilter: ["data-theme", "data-ground"] });
  motionQuery?.addEventListener("change", onMotion);
  followScale();
  observer = new ResizeObserver(fit);
  if (box.value) observer.observe(box.value);
  askToday();
  todayTimer = window.setInterval(askToday, 60_000);
});
watch([drawn, visible], askToday);

onBeforeUnmount(() => {
  attributes.disconnect();
  motionQuery?.removeEventListener("change", onMotion);
  scaleQuery?.removeEventListener("change", onScale);
  observer?.disconnect();
  window.clearInterval(todayTimer);
  detach(canvas.value);
  setWaker(() => undefined);
});
</script>

<template>
  <div ref="box" :class="['night-ground', { day: !dark, overview: onOverview, plain: !drawn }]" aria-hidden="true">
    <canvas v-if="drawn" :key="theme" ref="canvas" :class="['road', { blur: !onOverview }]"></canvas>
    <div class="vign"></div>
    <div class="scrim"></div>
  </div>
</template>

<style scoped>
/* Behind everything in the window (z-index -1 in the root's stacking context: the shell isn't
   one), above the body's own ground. The main window's dark theme stands on it; the light theme
   only on the Overview, where it draws the day's road. */
.night-ground {
  position: absolute;
  inset: 0;
  z-index: -1;
  pointer-events: none;
  display: none;
  overflow: hidden;
}

:root[data-surface="main"][data-theme="dark"] .night-ground {
  display: block;
  background: radial-gradient(110% 70% at 62% 0%, #0e1420 0, #080b11 55%, #05070b 100%);
}

:root[data-surface="main"][data-theme="light"] .night-ground.overview {
  display: block;
}

.road {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  display: block;
  transition:
    filter 0.6s ease,
    transform 0.6s ease;
}

/* Under another page's glass: blurred on the canvas itself (a backdrop filter over a live canvas
   would blur it again every frame), a little larger so its edges don't fade in. */
.road.blur {
  filter: blur(7px);
  transform: scale(1.03);
}

/* The night's edges darker, and the sky's top, where the Overview's bar lies. */
.vign {
  position: absolute;
  inset: 0;
  background:
    radial-gradient(120% 90% at 50% 58%, transparent 55%, rgba(0, 0, 0, 0.55) 100%),
    linear-gradient(180deg, rgba(3, 5, 8, 0.72) 0, rgba(3, 5, 8, 0) 90px);
}

/* The light theme's dusk, softer: its sky's top a little darker, for the bar's pale words. */
.night-ground.day .vign {
  background:
    radial-gradient(120% 90% at 50% 58%, transparent 60%, rgba(20, 24, 34, 0.26) 100%),
    linear-gradient(180deg, rgba(30, 35, 48, 0.42) 0, rgba(30, 35, 48, 0) 90px);
}

.night-ground.plain .vign {
  display: none;
}

/* Over the page's room, the road darkened under the page's glass; not on the Overview. */
.scrim {
  position: absolute;
  left: 232px;
  top: 0;
  right: 0;
  bottom: 0;
  opacity: 1;
  background: linear-gradient(180deg, rgba(5, 7, 11, 0.22), rgba(5, 7, 11, 0.34) 60%, rgba(5, 7, 11, 0.5));
  transition: opacity 0.7s ease;
}

:root[data-platform="windows"] .scrim {
  top: 36px;
}

.night-ground.plain .scrim {
  background: linear-gradient(180deg, rgba(5, 7, 11, 0.2), rgba(5, 7, 11, 0.35));
}

.night-ground.overview .scrim,
.night-ground.day .scrim {
  opacity: 0;
}

@media (prefers-reduced-motion: reduce) {
  .road,
  .scrim {
    transition: none;
  }
}
</style>
