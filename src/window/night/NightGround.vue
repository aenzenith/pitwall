<script setup lang="ts">
// What the main window stands on: the night's road (lib/night), behind the sidebar and every page,
// and the HUD kit's glass (lib/hud/kit) drawn in the same pass. The Overview looks at it: there it is
// the page's own content, drawn sharp and in full, and always drawn, whatever Settings › Appearance's
// Zemin says: moving on Sahne, and on Donmuş and Sade a still frame drawn again at each change of what
// it shows (Reduce Motion stills it on Sahne too). On every other page the camera eases up towards
// the horizon and the kit draws its sheets, rows and lights over the road, sharp, in both themes (the
// light one is the dusk); Zemin says whether it keeps moving (at fewer frames), stands still once the
// camera has settled, or isn't drawn at all (Sade: a plain ground, and the kit's CSS glass). With no
// WebGL 2 there is no road, silently: the plain ground and the CSS glass show, and the Overview's
// panels work without it. A road in motion still rests where nobody looks at it (lib/night/rest,
// Settings › Appearance › Road motion): it slows to a stand, and flows again once looked at.
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";

import { fit as fittedLive, flyBack, look, horizon, landed, lean, liveScene, framed, overlayNow, setWaker } from "../../lib/night/live";
import { ground as lanesAcross, laneSpan } from "../../lib/night/layout";
import { DAY, dryStretch, KP, labelItems, laneX, minutes, NIGHT, paint, zOf, type Look, type Road, type Words } from "../../lib/night/paint";
import { DEMO_HOURS, demoRoad } from "../../lib/night/demo";
import { followRest, motion, paceOf, unwatched } from "../../lib/night/rest";
import { momentOf, road } from "../../lib/night/road";
import { FAR, Scene, type Frame } from "../../lib/night/scene";
import { busy as pace, NORMAL, share as particleShare, tunnel, working } from "../../lib/night/tunnel";
import { KIT } from "../../lib/hud/kit";
import { clock } from "../../lib/day";
import { Labels, type Rect } from "../../lib/night/labels";
import { loadToday } from "../../lib/overview";
import { isWindows } from "../../lib/platform";
import { now, visible } from "../../lib/store";
import { length } from "../overview/words";

const props = defineProps<{
  /** The page shown: the Overview, or any other. */
  page: string;
  /** How high the docked terminal panel's folded bar stands along the bottom, in CSS pixels (0
   * when it isn't docked). The panel open only covers the road: on no page does the camera or the
   * page's room follow its height (the user's word, 2026-12-11). */
  panel: number;
  /** The first run is up, over the whole window, sidebar and all: the road is centred on the
   * window and its lens unfitted (the Overview's fit is for the room its panels leave, and none are
   * up), and the road drawn is the first run's own (lib/night/demo), not the Overview's. */
  full?: boolean;
}>();
const FULL_FIT = { zoom: 1, x: 0, y: 0 };

/** The sidebar's width, and Windows' own title bar over everything: the page's room is what is
 * left, and the road is centred on it (the lens is shifted, the canvas still covers the window). */
const SIDEBAR = 232;
const side = (): number => (props.full ? 0 : SIDEBAR);
const TOP = isWindows ? 36 : 0;

/** The camera of the other pages, added to the Overview's: up and further back, looking at the
 * horizon, so the glass lies over the road's lights far away. */
const PAGE_CAMERA = { ey: -2.2, ez: 4, ay: 3.2, az: -20 };

/** The first run's camera at its welcome, added to the Overview's: nearer the road and lower, looking
 * further ahead, so its lanes at work and what stands ahead of them fill the window, and little of the
 * road behind now lies empty under them (the user's word, 2026-12-06). Its steps look up to the
 * horizon as another page does. */
const SETUP_CAMERA = { ey: -0.8, ez: -3.4, ay: 0.6, az: -4 };

/** Frames a second while another page keeps the road moving under its glass (as near as the
 * screen's own frames come to it). */
const PAGE_FPS = 60;
/** Frames a second while only the HUD kit's breathing (a pulse on a still or held road) asks for
 * them: what the kit asks of the road (lib/hud/kit). */
const BREATH_FPS = 30;
/** Frames a second on the Overview while it is calm and Settings has it adapt (lib/night/rest): no
 * camera on its way, no pointer moving over it. It stays at the screen's own rate for QUICK ms after. */
const CALM_FPS = 60;
const QUICK = 600;
/** Frames a second while the window is behind others and Settings has the road slow down there. */
const SLOW_FPS = 15;
/** How long the road takes to come to a stand, and to its full pace again (seconds). */
const SETTLE = 0.9;

const onOverview = computed(() => props.page === "overview");

/* ---------- what the root says: the theme and the ground ---------- */

// Read from the root's own attributes (lib/theme writes them), so the ground follows whatever set
// them last.
const root = document.documentElement;
const theme = ref(root.dataset.theme ?? "dark");
const ground = ref(root.dataset.ground ?? "scene");
const lookAt = ref(root.dataset.look ?? "quality");
const attributes = new MutationObserver(() => {
  theme.value = root.dataset.theme ?? "dark";
  ground.value = root.dataset.ground ?? "scene";
  lookAt.value = root.dataset.look ?? "quality";
});

const motionQuery = typeof window.matchMedia === "function" ? window.matchMedia("(prefers-reduced-motion: reduce)") : null;
const reduce = ref(motionQuery?.matches ?? false);
const onMotion = (event: MediaQueryListEvent): void => {
  reduce.value = event.matches;
};

const dark = computed(() => theme.value !== "light");

/** A canvas at all: the Overview always (the day's road in the light theme); another page in the
 * dark theme unless the ground is plain. */
const drawn = computed(() => onOverview.value || ground.value !== "plain");

/** The road moves by itself: the ground is a scene and the system doesn't ask for less motion.
 * Otherwise it is drawn as still frames, while the camera moves and when what it shows changes. */
const moving = computed(() => ground.value === "scene" && !reduce.value);

/** How the road moves where it stands now: the window in front or behind, touched lately or not, the
 * road looked at (the Overview, the first run) or under a page's glass. */
const pacing = computed(() => paceOf(onOverview.value || !!props.full));

/** Performans (Settings › Appearance's Görsel kip, lib/theme `look`): the same road drawn lighter. Its
 * ground is never in motion (lib/theme `ground`: the scene stands as Donmuş's still frame), so no
 * fly-in plays; no particles come down the road and the wet road mirrors no light. */
const lite = computed(() => lookAt.value === "performance");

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
const cam = { pg: 0, su: 0, tH: 0, hz: 4, cx: 0, fz: 0, foc: 0, mx: 0, my: 0, zoom: 1, fx: 0, fy: 0 };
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
/** How far the road has come to a stand: 0 in motion, 1 still. What moves by itself moves by what is
 * left of it, so it never stops or starts at once, nor stands caught in the middle of a pulse. */
let calm = 0;
/** Until when the Overview is drawn at the screen's own rate (CALM_FPS). */
let quickUntil = 0;
/** Asleep until the next frame of a slow road is nearly due: the screen's frames between aren't
 * asked for. */
let nap = 0;
let napped = false;
/** Something changed that a still frame has to show. */
let dirty = true;
/** The last frame drawn was asked for by the kit's breathing alone: nothing moved or eased. */
let breathing = false;

/** The road under way (M3 · Hız tüneli, lib/night/tunnel): how far it has come (world units), its
 * speed now and how many of its particles come, both eased towards what the sessions at work ask
 * for. Only the particles read it: nothing tied to a time does. */
const run = { flow: 0, v: 0, share: 0, hours: 0, primed: false };
/** The road drawn: while the first run is up its own (lib/night/demo), made up whole and set
 * around the clock's last tick, so that however long it stays up its road stands as full as at its
 * start; else the Overview's. The first run's is a state of its own: it never changes the Overview's,
 * and the Overview's look (a lane looked at or pointed at, a moment flown to, a card held, the
 * pointer's lean, its horizon, its cockpit and its words) never reaches it. */
const shownRoad = computed<Road>(() => (props.full ? demoRoad(now.value) : road.value));

/* ---------- the first run's road's words ---------- */

// Its welcome lays the words of its road over it as the Overview lays its own (lib/night/paint
// `labelItems`, in the Overview's look): now and the hours, the lanes' names, the minutes at work, a
// permission's or a question's beacon, a finished turn, a gate, the refills and where the fuel runs
// dry (the user's word, 2026-12-06). None stands under the welcome's own words (`data-road-clear`,
// window/SetupView), none is pressed, and on a step there are none.

const wordsLayer = ref<HTMLElement | null>(null);
let roadWords: Labels | null = null;
watch(wordsLayer, (el) => {
  roadWords?.clear();
  roadWords = el ? new Labels(el) : null;
  wakeUp();
});
const WORDS: Words = { clock: (at) => clock(at), length: (ms) => length(ms) };

/** Where the welcome's own words stand on the ground's box, and the box's edges: no road's word
 * under them, nor one cut at the window's edge. */
function cleared(): Rect[] {
  const el = box.value;
  if (!el) return [];
  const at = el.getBoundingClientRect();
  const out: Rect[] = [
    { left: -Infinity, top: -Infinity, right: Infinity, bottom: TOP },
    { left: -Infinity, top: at.height, right: Infinity, bottom: Infinity },
    { left: -Infinity, top: -Infinity, right: 0, bottom: Infinity },
    { left: at.width, top: -Infinity, right: Infinity, bottom: Infinity },
  ];
  for (const each of document.querySelectorAll<HTMLElement>("[data-road-clear]")) {
    const r = each.getBoundingClientRect();
    if (r.width && r.height) out.push({ left: r.left - at.left - 12, top: r.top - at.top - 8, right: r.right - at.left + 12, bottom: r.bottom - at.top + 8 });
  }
  return out;
}

/** The sessions at work on the road, which the road's speed follows. */
const workingNow = computed(() => working(shownRoad.value));

function scale(): number {
  // Every page at the screen's pixels: the HUD kit's lines lie on the road's own picture.
  return Math.min(2, window.devicePixelRatio || 1);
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
  KIT.detach();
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
    KIT.detach();
    return;
  }
  born = performance.now();
  liveScene.value = scene;
  KIT.attach(scene, hudHost);
  fit();
}

/** What the HUD kit (lib/hud/kit) asks of the road: the page's room, a frame, how far off the
 * Overview the camera is. */
const hudHost = {
  lens: () => ({ x: side(), y: TOP, w: Math.max(1, window.innerWidth - side()), h: Math.max(1, window.innerHeight - TOP - props.panel) }),
  wake: () => wakeUp(),
  page: () => cam.pg,
  rests: () => moving.value && pacing.value === "stop" && !flying(),
  unwatched: () => moving.value && unwatched.value,
};

function attach(target: HTMLCanvasElement): void {
  target.addEventListener("webglcontextlost", lost);
  target.addEventListener("webglcontextrestored", restored);
  make(target);
}

function detach(target: HTMLCanvasElement | null): void {
  target?.removeEventListener("webglcontextlost", lost);
  target?.removeEventListener("webglcontextrestored", restored);
  if (liveScene.value === scene) liveScene.value = null;
  if (scene) KIT.detach();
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

/* ---------- the cadence ---------- */

// The road draws on the screen's own frames: each one on the Overview (120 a second on a ProMotion
// screen), under another page's glass as many as come nearest PAGE_FPS. When its frames don't keep up
// it steps down to every second one of them by itself, so it moves evenly instead of stumbling, and
// tries again after a while; a try that fails soon waits twice as long for the next. Not keeping up is
// frames coming unevenly, some on time and some a frame late: frames that come evenly but slower (a
// ProMotion screen follows the frames it is given) are left as they are. The Overview and the other
// pages each keep their own step: what one asks of the screen, the other may not.

/** How long the frames are judged at a time (ms) and how many of them at the least; a span is bad
 * when UNEVEN of its gaps or more stand further than OFF of the middle one from it, and BAD bad spans
 * in a row step down. A stall (a gap STALL times the middle one: a page built, a shader made) is not
 * counted: fewer frames wouldn't cure it. */
const SPAN = 500;
const LEAST = 8;
const UNEVEN = 0.25;
const OFF = 0.4;
const BAD = 2;
const STALL = 4;
/** The longest gap (ms) a step down may leave between drawn frames: never fewer frames than the road
 * drew before it kept a cadence, 60 a second on the Overview (on a 60 Hz screen it never steps down)
 * and 30 under a page's glass. */
const SLOWEST = { overview: 1000 / 55, page: 1000 / 28 };
/** How long a step down lasts before the next try (ms), at first and at the most; a step down within
 * HELD of a try waits twice as long as the one before, a later one as long as the first. */
const WAIT = 4000;
const WAIT_MOST = 60_000;
const HELD = 10_000;

/** A page's step: 1, every one of the frames asked for; 2, every second one. When it tries every
 * one again, how long it waits after the next step down, and when it last tried. */
type Step = { step: number; retry: number; wait: number; tried: number };
const firstStep = (): Step => ({ step: 1, retry: 0, wait: WAIT, tried: -Infinity });

const cadence = {
  /** The screen's frame (ms), from the gaps between frames of each half-second, counted and summed
   * by the millisecond: the mean of the three next to each other that hold the most, once they hold
   * half of the gaps at the least. WebKit stamps a frame when it gets to it, so one gap tells little
   * (a late one is followed by a short one); frames on time share one gap, late ones spread over
   * many, so a half-second with too many of those leaves the screen's frame as it was. */
  frame: 1000 / 60,
  gaps: new Uint16Array(100),
  sums: new Float64Array(100),
  heard: 0,
  spanAt: 0,
  /** The frames that came since the last one drawn: due once there are as many as asked for, or as
   * much time has gone by (a frame a screen's frame late comes in place of two). */
  passed: 0,
  overview: firstStep(),
  page: firstStep(),
  /** The gaps between the frames drawn since `since`, on the Overview or not (`ov`), and the bad
   * spans in a row before it. */
  drawn: [] as number[],
  since: 0,
  ov: true,
  apart: 0,
  bad: 0,
};

/** The gap (ms) since the frame before, 0 after a rest: what tells the screen's own frame. */
function heardFrame(stamp: number, gap: number): void {
  // No screen gives more than 250 frames a second, and a gap of a tenth of a second is a stall.
  const ms = Math.round(gap);
  if (ms >= 4 && ms < cadence.gaps.length - 1) {
    cadence.gaps[ms]++;
    cadence.sums[ms] += gap;
    cadence.heard++;
  }
  if (stamp - cadence.spanAt < SPAN) return;
  const { gaps, sums } = cadence;
  let most = 0;
  let at = 0;
  for (let i = 4; i < gaps.length - 1; i++) {
    const n = gaps[i - 1] + gaps[i] + gaps[i + 1];
    if (n > most) [most, at] = [n, i];
  }
  if (cadence.heard >= LEAST && most * 2 >= cadence.heard)
    cadence.frame = (sums[at - 1] + sums[at] + sums[at + 1]) / most;
  gaps.fill(0);
  sums.fill(0);
  cadence.heard = 0;
  cadence.spanAt = stamp;
}

/** The screen's frames that come nearest `every` ms, one at the least. */
function framesNear(every: number): number {
  return Math.max(1, Math.round(every / cadence.frame));
}

/** How many of the screen's frames go by between two drawn ones: those that come nearest `every` ms
 * (0: each one), twice as many while the step is down. The Overview's calm pace is slower already:
 * its step down comes to no more than that. */
function framesApart(ov: boolean, every: number): number {
  return ov ? Math.max(framesNear(every), cadence.overview.step) : framesNear(every) * cadence.page.step;
}

/** A frame drawn `gap` ms after the one before, which was meant to be `frames` of the screen's (0:
 * at once, after a rest): the step comes down or tries again. A frame of a passage (`passing`: the
 * fly-in, the fade-in, the camera on its way between the Overview and a page) is not judged, nor are
 * the frames before it: a page being built is no measure of what the road asks of the screen. Nor are
 * the Overview's frames judged across a change of pace (calm, or at the screen's own rate). */
function drawnFrame(stamp: number, ov: boolean, frames: number, gap: number, passing: boolean): void {
  if (!frames || passing || ov !== cadence.ov || (ov && frames !== cadence.apart)) {
    Object.assign(cadence, { drawn: [], since: stamp, ov, apart: frames, bad: 0 });
    return;
  }
  cadence.drawn.push(gap);
  if (stamp - cadence.since < SPAN) return;
  const own = ov ? cadence.overview : cadence.page;
  const gaps = cadence.drawn.sort((a, b) => a - b);
  const middle = gaps[gaps.length >> 1];
  const counted = gaps.filter((g) => g < middle * STALL);
  const uneven = counted.filter((g) => Math.abs(g - middle) > middle * OFF).length;
  cadence.bad = counted.length >= LEAST && uneven >= counted.length * UNEVEN ? cadence.bad + 1 : 0;
  if (own.step === 1 && cadence.bad >= BAD && frames * 2 * cadence.frame <= (ov ? SLOWEST.overview : SLOWEST.page)) {
    own.wait = stamp - own.tried < HELD ? Math.min(WAIT_MOST, own.wait * 2) : WAIT;
    own.retry = stamp + own.wait;
    own.step = 2;
    cadence.bad = 0;
  } else if (own.step === 2 && stamp >= own.retry) {
    own.step = 1;
    own.tried = stamp;
    cadence.bad = 0;
  }
  Object.assign(cadence, { drawn: [], since: stamp });
}

/* ---------- the loop ---------- */

function cancel(): void {
  if (raf) cancelAnimationFrame(raf);
  window.clearTimeout(nap);
  raf = 0;
  nap = 0;
  last = 0;
}

function schedule(): void {
  window.clearTimeout(nap);
  nap = 0;
  if (!raf && scene && visible.value) raf = requestAnimationFrame(frame);
}

/** The next frame drawn is `ms` away: asleep until it is nearly due, or on the screen's own frames
 * when that is as near. */
function scheduleIn(ms: number): void {
  if (ms <= cadence.frame * 3) return schedule();
  napped = true;
  window.clearTimeout(nap);
  nap = window.setTimeout(schedule, ms - cadence.frame * 1.5);
}

/** Asked for frames: on a still ground, until the camera settles again. */
function wakeUp(): void {
  dirty = true;
  schedule();
}

const ease = (from: number, to: number, a: number): number => from + (to - from) * a;
const settled = (a: number, b: number, eps = 0.002): boolean => Math.abs(a - b) < eps;
const clamp = (x: number, from: number, to: number): number => Math.max(from, Math.min(to, x));
/** The fly-in is under way, or about to be. */
const flying = (): boolean => !intro.done && (onOverview.value || intro.t > 0);

/** The lane of a path on the road, or -1. */
function laneOf(path: string | null): number {
  return path === null ? -1 : shownRoad.value.lanes.findIndex((lane) => lane.path === path);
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
  const gap = last ? stamp - last : 0;
  last = stamp;
  // A gap slept through tells nothing of the screen's own frame.
  heardFrame(stamp, napped ? 0 : gap);
  napped = false;
  const dt = Math.min(0.05, real);
  const ov = onOverview.value;
  // Whether the road is to move now. It comes to a stand, and back to its pace, over SETTLE: while a
  // dialog holds it, and where it rests (lib/night/rest) once its fly-in is over. On a still ground it
  // never moves at all.
  const moves = moving.value && !KIT.held() && (pacing.value !== "stop" || flying());
  if (!moving.value || !primed) calm = moves ? 0 : 1;
  else calm = clamp(calm + (moves ? -real : real) / SETTLE, 0, 1);
  const going = 1 - calm * calm * (3 - 2 * calm);
  const live = moves || calm < 1;
  time += real * going;
  // The road's speed eases to where it is heading (about two seconds), so more sessions at work
  // never make it jump; under another page's glass it comes at half of it, and on a still ground
  // not at all. Summed before a frame skipped under the glass returns: the flow keeps its pace at
  // any frame rate.
  const n = workingNow.value;
  const vTo = NORMAL * pace(n) * (ov ? 1 : 0.5);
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
  run.flow += run.v * going * step;

  // Where the camera is asked to look, and how far it has got.
  const fitted = props.full ? FULL_FIT : fittedLive;
  const a = 1 - Math.exp(-dt * 4);
  const pgTo = ov ? 0 : 1;
  const suTo = props.full ? 1 : 0;
  // The road stands still under the terminal panel, which only covers it (the user's word,
  // 2026-11-28 for the Overview, 2026-12-11 for every other page): the camera and the fit never
  // follow the panel's height, only its folded bar.
  const tHTo = props.panel;
  // The Overview's own look, on its own road: none on the first run's (lib/night/demo), which keeps
  // a horizon of its own.
  const own = ov && !props.full;
  const hzTo = props.full ? DEMO_HOURS : horizon.target;
  const focus = own ? laneOf(look.focus) : -1;
  const cxTo = focus >= 0 ? laneX(shownRoad.value, focus) : 0;
  const focTo = focus >= 0 ? 1 : 0;
  const mxTo = own ? lean.x : 0;
  const myTo = own ? lean.y : 0;
  const nowMin = minutes(Date.now());
  const fly = own ? flownTo(nowMin) : null;
  if (own && look.fly && fly === null) flyBack();
  if (!primed) {
    // The first frame starts where it is asked to look: nothing swings into place at a start.
    Object.assign(cam, { pg: pgTo, su: suTo, tH: tHTo, hz: hzTo, cx: cxTo, foc: focTo, mx: mxTo, my: myTo, zoom: fitted.zoom, fx: fitted.x, fy: fitted.y });
    refit.from = refit.to = { zoom: fitted.zoom, x: fitted.x, y: fitted.y };
    refit.t0 = -Infinity;
    primed = true;
  }
  cam.pg = ease(cam.pg, pgTo, 1 - Math.exp(-real * 3));
  cam.su = ease(cam.su, suTo, 1 - Math.exp(-real * 3));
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
  if (flying()) {
    if (moves) {
      intro.t += real;
      if (intro.t > 3.6) intro.done = true;
    } else intro.done = true;
  }
  const playing = flying();
  const it = playing ? 1 - Math.pow(1 - clamp((intro.t - 0.1) / 3.4, 0, 1), 3) : 1;
  // The road's words come once the camera is nearly down: far up they would only pile together.
  if (ov && !landed.value && it > 0.9) landed.value = true;
  const fade = Math.min(playing ? clamp(intro.t / 1.3, 0, 1) : 1, clamp((stamp - born) / (lite.value ? 200 : 600), 0, 1));

  const busy =
    !settled(cam.pg, pgTo) ||
    !settled(cam.su, suTo) ||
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

  // Under another page's glass the road moves at PAGE_FPS, on the Overview at CALM_FPS while it is
  // calm and Settings has it adapt, behind other windows at SLOW_FPS when it slows there, on any page
  // at every second frame while its step is down (the cadence); what only breathes, on any page, at
  // BREATH_FPS. A frame after a rest is drawn at once.
  const breath = breathing && !live && !busy && !dirty;
  if (busy) quickUntil = stamp + QUICK;
  const slow = moves && pacing.value === "slow";
  const calmly = ov && motion.value.overview === "adaptive" && stamp >= quickUntil;
  const every = !live || busy || dirty ? 0 : slow ? 1000 / SLOW_FPS : !ov ? 1000 / PAGE_FPS : calmly ? 1000 / CALM_FPS : 0;
  const frames = !gap ? 0 : breath ? framesNear(1000 / BREATH_FPS) : framesApart(ov, every);
  if (frames > 1 && ++cadence.passed < frames && stamp - lastDrawn < (frames - 0.5) * cadence.frame) {
    if (slow) scheduleIn(lastDrawn + frames * cadence.frame - stamp);
    else schedule();
    return;
  }
  cadence.passed = 0;
  drawnFrame(stamp, ov, frames, stamp - lastDrawn, breath || slow || playing || fade < 1 || !settled(cam.pg, pgTo));
  lastDrawn = stamp;
  dirty = false;

  // Centred on the page's room (the sidebar's width across, the panel's height up), as the
  // Overview fits the road between its panels.
  sc.shift = [(side() + 2 * cam.fx) / sc.w, (cam.tH - TOP - 2 * cam.fy) / sc.h];
  sc.zoom = cam.zoom;
  const pg = cam.pg * cam.pg * (3 - 2 * cam.pg);
  const C = PAGE_CAMERA;
  // The first run's own camera, on its welcome only: gone as the camera rises to a step's horizon.
  const su = cam.su * cam.su * (3 - 2 * cam.su) * (1 - pg);
  const S = SETUP_CAMERA;
  const lerp = (from: number, to: number, u: number): number => from + (to - from) * u;
  const eyeAt = (mx: number, my: number): [number[], number[]] => [
    [cam.cx * 0.9 + mx * 0.7, lerp(17, 4.7, it) - cam.foc * 1.0 - my * 0.3 + pg * C.ey + su * S.ey, lerp(42, 11.6, it) + cam.fz * 0.92 - cam.foc * 2.4 + pg * C.ez + su * S.ez],
    [cam.cx * 0.9 + mx * 0.55, pg * C.ay + su * S.ay, -3.6 + cam.fz - cam.foc * 1.5 + pg * C.az + su * S.az],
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

  const held = own && look.held ? look.held : null;
  const heldLane = held ? laneOf(held.path) : -1;
  const frameLook: Look = {
    now: nowMin,
    k,
    hours: cam.hz,
    time,
    clock: stamp,
    still: !live,
    calm: 1 - going,
    snap: reduce.value,
    focus,
    hot: own ? laneOf(look.hot) : -1,
    hotGate: own ? look.hotGate : null,
    held: held ? { lane: heldLane, agent: held.agent, target: held.target, refill: held.refill === null ? null : minutes(held.refill) } : null,
  };
  const pal = sc.day ? DAY : NIGHT;
  const r = shownRoad.value;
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
  if (!lite.value)
    tunnel(sc, pal, {
      at: run.flow,
      v: run.v * going,
      share: run.share,
      hours: run.hours,
      shift: cam.fz * 0.92,
      foot: footAt ? footAt.z : 6,
      still: !moving.value,
    });
  sc.wet = !lite.value;
  const span = (i: number): [number, number] => (i >= 0 && i < r.lanes.length ? laneSpan(r, i) : [1, 0]);
  const dropAt = span(heldLane);
  const args: Frame = {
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
  };
  // What the Overview lays over the road on this context (its cockpit's sheets): it reads the road
  // first, small, and draws after it. Off the Overview, nothing.
  // The HUD kit's light (lib/hud/kit), on every page, after the cockpit's.
  const over = own ? overlayNow() : null;
  over?.before(sc, args);
  KIT.before(sc, args);
  sc.draw(args);
  const cockpit = over ? over.after(sc, live, reduce.value) : false;
  const more = KIT.after() || cockpit;
  // The Overview fits the road to its words only once the lanes stand in their places; the first
  // run's road has its own words, on its welcome once the camera is nearly down.
  if (!props.full) framed(sc, frameLook, !busy && !across.shifting);
  let wording = false;
  if (roadWords) {
    const on = props.full && ov && it > 0.9;
    roadWords.frame(on ? labelItems(r, frameLook, WORDS, true) : [], (x, y, z, still) => sc.project(x, y, z, still), on ? cleared() : []);
    wording = roadWords.moving;
  }

  // A light turning into its new look wants frames until it is done, on a still ground too; so does
  // the cockpit while something on it moves.
  breathing = more && !live && !busy && !turning;
  if (live || busy || turning || more || wording) schedule();
  // Stopped: the next frame, woken however long after, starts the clock again instead of easing the
  // camera by the whole pause at once.
  else last = 0;
}

/* ---------- what wakes it ---------- */

setWaker(wakeUp);

// What the road shows changed, or where it is looked from: a still ground draws it once more.
watch([shownRoad, () => props.panel, onOverview, moving, lite, pacing, now], wakeUp);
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
let letRest: (() => void) | null = null;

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
  KIT.start();
  letRest = followRest();
  attributes.observe(root, { attributes: true, attributeFilter: ["data-theme", "data-ground", "data-look"] });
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
  letRest?.();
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
    <canvas v-if="drawn" :key="theme" ref="canvas" class="road"></canvas>
    <!-- The first run's road's words, in the Overview's own (its styles are the Overview page's). -->
    <div v-if="full && drawn" class="overview setup-words"><div ref="wordsLayer" class="lbls on"></div></div>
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

:root[data-surface="main"][data-theme="light"] .night-ground {
  display: block;
  background: #4a4f5c;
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

/* The first run's road's words lie over the whole road, as the Overview's over its page. */
.night-ground .setup-words {
  position: absolute;
  inset: 0;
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

/* While the road is drawn the HUD kit dims it behind a page and its glass blurs what is under it
   (lib/hud/kit): the CSS vignette and scrim are only the plain ground's, as in the approved canvas. */
.night-ground:not(.plain) .vign,
.night-ground:not(.plain) .scrim {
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
