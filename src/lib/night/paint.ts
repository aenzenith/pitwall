// What the night's road shows, sprite by sprite (lib/night/scene draws them), and the words that
// ride on it (an HTML layer, lib/night/labels). Each lane is a project: its server's lights run
// along its left edge, an agent at work drives just past now with its headlight on and its trail
// behind it, one that waits on you stands as a column of light, a crash pools red, a card in review
// is a white post. Ahead come the laps (gates across a lane), each agent's refill (an arch over the
// whole road, a chequered line under it) and the moment the fuel runs dry (a red line). Behind now,
// today's worked stretches lie as faint trails. Nothing here is made up: the road is drawn from
// lib/night/road, which reads the stores.

import { AGENT_PARTS } from "../agentParts";
import { t } from "../i18n";
import { resultLabel, type RunResult } from "../laps";
import { AGENT_IDS, type Agent } from "../types";
import { arrange, ground, LANE_WIDTH, laneSpan, placed, slotOf, subOf } from "./layout";
import { FAR, FOV, type Scene } from "./scene";
import { paintStack } from "./stack";

/* ---------- colour ---------- */

type RGB = readonly [number, number, number];
/** The three kinds of light that drive: each agent's, and a lap's. */
type Light = Agent | "lap";

const hex = (h: string): RGB => [parseInt(h.slice(1, 3), 16) / 255, parseInt(h.slice(3, 5), 16) / 255, parseInt(h.slice(5, 7), 16) / 255];
/** Towards white: a light's hot core. */
const whiter = (c: RGB, f: number): RGB => [c[0] + (1 - c[0]) * f, c[1] + (1 - c[1]) * f, c[2] + (1 - c[2]) * f];

/** The road's colours: the app's own (tokens.css), as light at night and, a little softer, at the
 * light theme's dusk. */
export type Palette = Record<Agent, RGB> & {
  day: boolean;
  run: RGB;
  crash: RGB;
  warn: RGB;
  lap: RGB;
  /** A card's post, now's pads: white. */
  white: RGB;
  dust: RGB;
  grey: RGB;
  lamp: RGB;
  /** A calendar's meeting across the road: a cool white, no agent's. */
  meet: RGB;
  core: Record<Light, RGB>;
  pulse: Record<Light, RGB>;
  beam: Record<Light, RGB>;
};

const LAP = hex("#9db4d6");

/** Each light's colour in a theme: each agent's (its row in lib/agentParts) and a lap's. */
function bases(theme: "night" | "day"): Record<Light, RGB> {
  return { ...(Object.fromEntries(AGENT_IDS.map((agent) => [agent, hex(AGENT_PARTS[agent].light[theme])])) as Record<Agent, RGB>), lap: LAP };
}

/** Each light turned towards white by `f` of it: a hot core, a pulse, a beam. */
function shades(base: Record<Light, RGB>, f: (light: Light) => number): Record<Light, RGB> {
  return Object.fromEntries((Object.keys(base) as Light[]).map((light) => [light, whiter(base[light], f(light))])) as Record<Light, RGB>;
}

/** How white a light's hot core turns: its agent's own (Codex's, a grey, less, so it doesn't burn
 * white), a lap's. */
const coreOf = (light: Light): number => (light === "lap" ? 0.6 : AGENT_PARTS[light].light.core);

const NIGHT_BASE = bases("night");

export const NIGHT: Palette = {
  day: false,
  ...NIGHT_BASE,
  run: hex("#73c991"),
  crash: hex("#f14c4c"),
  warn: hex("#e0b400"),
  white: [1, 1, 1],
  dust: hex("#8b9bb4"),
  grey: hex("#5c626c"),
  lamp: [0.9, 0.94, 1],
  meet: hex("#d1dbff"),
  core: shades(NIGHT_BASE, coreOf),
  pulse: shades(NIGHT_BASE, () => 0.3),
  beam: shades(NIGHT_BASE, () => 0.75),
};

const DAY_BASE = bases("day");

/** The light theme's road is a dusk (G2 Alacakaranlık): its lights glow as the night's do, on a
 * mid-tone asphalt. Codex's a shade deeper, so it doesn't burn white; the lamps just on, warm; the
 * dust a warm grey, and less of it (`day`). */
export const DAY: Palette = {
  day: true,
  ...DAY_BASE,
  run: hex("#73c991"),
  crash: hex("#f14c4c"),
  warn: hex("#e0b400"),
  white: [1, 1, 1],
  dust: hex("#b9b2ad"),
  grey: hex("#7d838d"),
  lamp: hex("#ffd9a8"),
  meet: hex("#d6ddf7"),
  core: shades(DAY_BASE, coreOf),
  pulse: shades(DAY_BASE, () => 0.3),
  beam: shades(DAY_BASE, () => 0.75),
};

/* ---------- the road's measures ---------- */

/** The past: world units a minute behind now. */
export const KP = 0.115;
/** Where a light that drives stands: just past now. */
export const HEAD = -0.22;
/** Where a working light's word stands over its head (its foot), in the world. */
export const WORD_Y = 0.62;

/** Minutes are counted from the local midnight the window first opened at: small numbers, so the
 * shaders' floats hold them whole. */
const ORIGIN = new Date(new Date().setHours(0, 0, 0, 0)).getTime();

export function minutes(ms: number): number {
  return (ms - ORIGIN) / 60_000;
}

export function moment(min: number): number {
  return ORIGIN + min * 60_000;
}

/* ---------- what is drawn ---------- */

/** An agent in a lane, its times in the road's minutes. */
export type RoadAgent = {
  key: string;
  session: string | null;
  agent: Agent;
  state: "working" | "permission" | "asking" | "finished" | "idle";
  since: number | null;
  tool: string | null;
  helpers: number;
  /** Its turn is over and work it left runs on (lib/types `Background`, since in the road's
   * minutes): drawn as an idle light with its beam dimmed, whatever its state. */
  bg?: RoadBg | null;
  /** Its turn finished with a command auto mode blocked, which its terminal offers to allow
   * (lib/blockedOffer): its light says so in place of "Finished". */
  blocked?: boolean;
  /** A canvas of its session waits for the user's decisions, or its usage limit cut its turn: said
   * in place of "Finished" too. */
  decides?: boolean;
  cut?: boolean;
};

/** Work a session's turn left running: a background command (Claude Code doesn't say how many),
 * subagents, a chat's tasks; since when, in the road's minutes. */
export type RoadBg = { kind: "shell"; since: number } | { kind: "agents" | "tasks"; since: number; count: number };

export type RoadLane = {
  path: string;
  name: string;
  serving: "running" | "starting" | "crashed" | "stopped";
  crashedAt: number | null;
  agents: RoadAgent[];
  /** The keys of its agents that run in its project's tabs, in the tabs' order (lib/night/tabOrder):
   * its sub-lanes stand so, left to right, the others after them. */
  tabs: readonly string[];
  past: Array<{ start: number; end: number; agent: Agent }>;
  /** The cards in review: the first's id (what its post opens) and how many. */
  review: string | null;
  reviews: number;
  /** The projects folder's lane (lib/overview `rootLane`): no server's lights, and a line of studs
   * along its left edge, the road's own edge drawn again, that it stands behind. */
  root?: boolean;
};

/** A lap's gate: its next run ahead, or the run under way (where it began), or (`ended`: how it
 * ended) a run that ended whose result wasn't opened yet (where it was due), until it is. `says`: what
 * the run under way is at; `waits`: whose agent waits on the user in it, its colour the gate's. */
export type RoadGate = { key: string; lap: string; lane: number; at: number; name: string; running: boolean; says?: string; waits?: Agent; ended?: RunResult; ci?: RoadCi };
/** A branch's CI run on its lane (Kontrol noktası, lib/checkpoint), or a review asked of the user: a gate
 * whose bar is the run's jobs. `at`: a running run's expected end (else when it began), an ended
 * run's end, a review's ask. Each job's `from` and `len` (the road's minutes): a running one's
 * start and its length in the last green run, for how far its light has come. `head` and `sub`:
 * its words. */
export type RoadCi = { state: "running" | "waiting" | "failed" | "ok" | "ask" | "nostart"; steps: Array<{ s: string; from?: number; len?: number }>; head: string; sub: string };
/** A lap of no lane: a gantry over the whole road. `next`: its coming run, at its moment; `run`, a
 * run under way, and `wait`, one that waits on a permission (`tool`) or a question (`asks`), stand at now (`at`: when it
 * began); `fail`: its last run failed (`at`: when it was due), a small red gantry just behind now;
 * `done`: a run that ended (`ended`: how) whose result wasn't opened yet, a small one there too.
 * `failed`: its last run that ended failed (a red notch at the left end of its gantry). `where`: its
 * folder as shown, or its project's name. */
export type RoadGantry = {
  key: string;
  lap: string;
  kind: "next" | "run" | "wait" | "fail" | "done";
  at: number;
  name: string;
  where: string;
  agent: Agent;
  tool: string | null;
  asks?: boolean;
  failed: boolean;
  ended?: RunResult;
};
/** An agent's refill: the arch, the cards that wait for it. `schedulable`: a card dropped on it
 * waits for it. */
export type RoadArch = { agent: Agent; at: number; cards: number; schedulable: boolean };
export type RoadDry = { agent: Agent; at: number; refill: number };
/** A card that waits: parked before its moment's gate, or (its refill come) in the line. */
export type RoadCard = { id: string; lane: number; agent: Agent; at: number | null };

/** A calendar's meeting (lib/meetings): a stretch across the whole road from its start to its
 * end; `key` is the Yolda row's and the hot gate's (`meet:<id>`). */
export type RoadMeet = { key: string; id: string; at: number; end: number; title: string; service: string };

export type Road = {
  /** None from a road made before the calendar (a demo's). */
  meetings?: RoadMeet[];
  lanes: RoadLane[];
  gates: RoadGate[];
  gantries: RoadGantry[];
  arches: RoadArch[];
  dries: RoadDry[];
  parked: RoadCard[];
  line: RoadCard[];
};

/** A card from the tray held over the road: its own lane, and where it would go. */
export type Held = { lane: number; agent: Agent; target: "now" | "refill" | null; refill: number | null };

/** How the road is looked at, this frame. */
export type Look = {
  /** Now, in the road's minutes. */
  now: number;
  /** World units a minute ahead (one over the horizon's hours, by the minute). */
  k: number;
  /** The horizon in hours. */
  hours: number;
  /** Seconds the scene has run: what pulses and twinkles. */
  time: number;
  /** The page's clock (ms): what a light turning from one look into another eases by, whether the
   * road moves or stands still. */
  clock: number;
  /** Nothing pulses (Reduce Motion, a still ground, a road at rest). */
  still: boolean;
  /** How far the road has come to a stand (0 in motion, 1 still): what pulses settles by it into how
   * it stands still, and comes out of it again. */
  calm: number;
  /** Reduce Motion: a light takes its new look at once. */
  snap: boolean;
  focus: number;
  hot: number;
  hotGate: string | null;
  held: Held | null;
};

/** How soon (minutes) a meeting is near: its words on the road take "Katıl" (lib/meetings'
 * `NEAR_MS`). */
const MEET_NEAR = 10;

/** How far behind now (minutes) a gate of a run that ended waits at most: one whose result wasn't
 * opened stays in sight, at its moment while that is this near, then here. */
const ENDED_BACK = 30;

/** How far behind now (minutes) a CI gate waits at most: a red run's and one that couldn't start
 * stay there until a new run; a green one, until `CI_GREEN` after its end. */
const CI_BACK: Record<RoadCi["state"], number> = { running: 0, waiting: 4, failed: 5, nostart: 6, ok: 7, ask: 3 };
/** How long (minutes) a green run's gate stays on the road. */
const CI_GREEN = 20;

/** Where a lap's gate stands (the road's minutes): at its moment; a run that ended, no further
 * behind now than `ENDED_BACK`. A CI run's: a running one at its expected end, at now once it is
 * late; one that ended, and a review asked, just behind now. */
function gateAt(gate: RoadGate, look: Look): number {
  if (gate.ci) return Math.max(gate.at, look.now - CI_BACK[gate.ci.state]);
  return gate.ended ? Math.max(gate.at, look.now - ENDED_BACK) : gate.at;
}

/** A green run's gate, gone from the road `CI_GREEN` after it ended. */
function gateGone(gate: RoadGate, look: Look): boolean {
  return gate.ci?.state === "ok" && look.now - gate.at > CI_GREEN;
}

export function zOf(look: Look, at: number): number {
  return at >= look.now ? -(at - look.now) * look.k : (look.now - at) * KP;
}

/** A lane's middle across, this frame (lib/night/layout: its width eases as its sessions and the
 * lanes beside it come and go). */
export function laneX(road: Road, index: number): number {
  const [x0, x1] = laneSpan(road, index);
  return (x0 + x1) / 2;
}

/** The room across that a lane of one session gives its light: a light in a thinner sub-lane is
 * drawn smaller (its glows, beam, orbit and rings), as much as it has less, down to a quarter. */
const ROOM = 1.25;

/** A light's own phase, from its agent's key: lights side by side don't bob together. */
function phaseOf(key: string): number {
  let h = 7;
  for (let i = 0; i < key.length; i++) h = (h * 31 + key.charCodeAt(i)) >>> 0;
  return ((h % 100) / 100) * 6.283;
}

const CHEVRON = [
  [-0.2, 0.14],
  [-0.1, 0.07],
  [0, 0],
  [0.1, 0.07],
  [0.2, 0.14],
];

/** A trail along a lane from `z0` to `z1`, fading as it goes. */
function trail(scene: Scene, x: number, z0: number, z1: number, c: RGB, a0: number, spacing: number): void {
  const len = z1 - z0;
  if (len <= 0) return;
  const count = Math.min(420, Math.ceil(len / spacing));
  for (let s = 0; s <= count; s++) {
    const u = s / count;
    const z = z0 + len * u;
    const a = a0 * (1 - 0.55 * u);
    scene.put(x, 0.06, z, 0.075, c, a);
    if (s % 4 === 0) scene.put(x, 0.06, z, 0.38, c, a * 0.09);
  }
}

/** A light that goes round and round comes in and goes out gently: 0 at either end of its way
 * (`v`, 0 to 1), 1 between, eased over `edge` of the way at each end. */
function inOut(v: number, edge: number): number {
  const ease = (k: number): number => k * k * (3 - 2 * k);
  return ease(Math.min(1, Math.max(0, v / edge))) * ease(Math.min(1, Math.max(0, (1 - v) / edge)));
}

function colourOf(pal: Palette, agent: Agent): RGB {
  return pal[agent] ?? pal.claude;
}

/** The arch's height, its agent's own: Claude's the taller, so two refills at one moment both show. */
function archHeight(agent: Agent): number {
  return (AGENT_PARTS[agent] ?? AGENT_PARTS.claude).light.arch.height;
}

/* ---------- an agent's light, from one look into the next ---------- */

/** How long a light takes to turn from one look into the next (ms). */
const MORPH = 420;

/** A CSS `cubic-bezier()`: `t` (0 to 1) eased along the curve through (x1, y1) and (x2, y2). */
function bezier(x1: number, y1: number, x2: number, y2: number): (t: number) => number {
  const at = (a: number, b: number, s: number): number => 3 * a * s * (1 - s) * (1 - s) + 3 * b * s * s * (1 - s) + s * s * s;
  return (t) => {
    if (t <= 0) return 0;
    if (t >= 1) return 1;
    // The curve's own parameter where it reaches `t` across, halved towards: a fixed cost.
    let lo = 0;
    let hi = 1;
    for (let n = 0; n < 18; n++) {
      const s = (lo + hi) / 2;
      if (at(x1, x2, s) < t) lo = s;
      else hi = s;
    }
    return at(y1, y2, (lo + hi) / 2);
  };
}

/** A light turns quickly and settles gently; one going lingers a moment and then is gone. The
 * road's words come and go on the same curves (lib/night/labels). */
const TURN = bezier(0.2, 0.8, 0.2, 1);
const GO = bezier(0.4, 0, 1, 1);

/** A light's looks, weighed: at work, standing (waiting on you, or finished), idle; how loud its
 * standing look is (a wait 1, a finished turn 0); how much of the dimmed beam of work its turn left
 * running it shows (over the idle look); how much of it is there (it comes and goes). */
type Mix = { work: number; stand: number; idle: number; loud: number; bg: number; show: number };

/** An agent's light as the road shows it: the mix it turns from, the one it turns into and since
 * when (the page's clock), this frame's, where it stands (`x`, its sub-lane's middle), how much room
 * it has there (`room`: 1 a whole lane's, down to a quarter; `across`, what its orbit and rings
 * reach), its own phase, and what its looks last drew with, so a look fading out keeps its trail and
 * its word (the wait it stood for and its tool). `seen`: the last frame its agent was on the road. */
type Shown = {
  from: Mix;
  to: Mix;
  now: Mix;
  t0: number;
  key: string;
  agent: Agent;
  path: string;
  x: number;
  room: number;
  across: number;
  phase: number;
  workSince: number | null;
  standSince: number | null;
  stood: WaitState;
  tool: string | null;
  helpers: number;
  /** The work its turn left running, as last told: what a dimmed beam fading out still draws with. */
  bg: RoadBg | null;
  seen: number;
  drawn: number;
};

/** Every light on the road by its agent's key, those still fading out too. Kept across frames and
 * scenes: a light turns into its new look however its frames are drawn. */
const shown = new Map<string, Shown>();
type WaitState = "permission" | "asking" | "finished";

/** The lights whose agent left the road, this frame: drawn fading where they last stood. */
const leaving: Shown[] = [];
/** The frames painted: what tells a light whose agent is no longer on the road. */
let frames = 0;

/** Where a light stands this frame: the middle of its session's sub-lane (lib/night/layout: each
 * session keeps its own, as its project's tabs stand, whatever its state), with the room it has there;
 * one whose sub-lane is gone stays where it last stood. */
function stand(s: Shown, path: string, key: string): void {
  const sub = subOf(path, key);
  if (!sub) return;
  const slot = slotOf(path);
  const w = sub.x1 - sub.x0;
  s.x = (sub.x0 + sub.x1) / 2;
  s.room = Math.min(1, Math.max(0.25, w / ROOM));
  s.across = Math.min(1, (slot ? slot.x1 - slot.x0 : w) / LANE_WIDTH) * (0.45 + 0.55 * s.room);
}

const mix = (): Mix => ({ work: 0, stand: 0, idle: 0, loud: 0, bg: 0, show: 0 });

function copy(into: Mix, from: Mix): void {
  into.work = from.work;
  into.stand = from.stand;
  into.idle = from.idle;
  into.loud = from.loud;
  into.bg = from.bg;
  into.show = from.show;
}

/** Points a light at the look of `state` (null: its agent left, it fades out as it stands), from
 * wherever it stands this moment, so a change in the middle of another turns on without a jump.
 * `back`: its turn is over and work it left runs on: the idle look, its beam dimmed. */
function aim(s: Shown, state: RoadAgent["state"] | null, clock: number, snap: boolean, back = false): void {
  const to = s.to;
  const look = back && state !== null ? "idle" : state;
  const work = look === null ? to.work : look === "working" ? 1 : 0;
  const idle = look === null ? to.idle : look === "idle" ? 1 : 0;
  const stand = look === null ? to.stand : 1 - work - idle;
  // Only a standing look is loud or not: the others keep where it was heading.
  const loud = look === "permission" || look === "asking" ? 1 : look === "finished" ? 0 : to.loud;
  const bg = look === null ? to.bg : back ? 1 : 0;
  const show = look === null ? 0 : 1;
  if (to.work === work && to.stand === stand && to.idle === idle && to.loud === loud && to.bg === bg && to.show === show) return;
  copy(s.from, s.now);
  to.work = work;
  to.stand = stand;
  to.idle = idle;
  to.loud = loud;
  to.bg = bg;
  to.show = show;
  s.t0 = clock;
  if (snap) {
    copy(s.from, to);
    copy(s.now, to);
    s.t0 = clock - MORPH;
  }
}

/** Where a light's mix stands at `clock`, eased; whether it is still on its way. */
function blend(s: Shown, clock: number): boolean {
  const k = Math.min(1, Math.max(0, (clock - s.t0) / MORPH));
  const e = s.to.show === 0 ? GO(k) : TURN(k);
  const { from, to, now } = s;
  now.work = from.work + (to.work - from.work) * e;
  now.stand = from.stand + (to.stand - from.stand) * e;
  now.idle = from.idle + (to.idle - from.idle) * e;
  now.loud = from.loud + (to.loud - from.loud) * e;
  now.bg = from.bg + (to.bg - from.bg) * e;
  now.show = from.show + (to.show - from.show) * e;
  return k < 1;
}

/** Each light pointed at its agent's state this frame, in its sub-lane, a new one growing in and
 * one whose agent left fading out where its sub-lane closes; whether any is still turning. */
function settle(road: Road, look: Look): boolean {
  const frame = ++frames;
  // The first frame shows each light as it is: nothing comes in at a start.
  const snap = look.snap || frame === 1;
  const clock = look.clock;
  for (let i = 0; i < road.lanes.length; i++) {
    const lane = road.lanes[i];
    for (const a of lane.agents) {
      let s = shown.get(a.key);
      if (!s) {
        s = {
          from: mix(),
          to: mix(),
          now: mix(),
          t0: clock,
          key: a.key,
          agent: a.agent,
          path: lane.path,
          x: laneX(road, i),
          room: 1,
          across: 1,
          phase: phaseOf(a.key),
          workSince: null,
          standSince: null,
          stood: "finished",
          tool: null,
          helpers: 0,
          bg: null,
          seen: 0,
          drawn: 0,
        };
        // In its own look from the start, only not there yet: it grows into being there.
        aim(s, a.state, clock, true, !!a.bg);
        s.from.show = s.to.show = s.now.show = 0;
        shown.set(a.key, s);
      }
      s.seen = frame;
      s.agent = a.agent;
      s.path = lane.path;
      stand(s, lane.path, a.key);
      // Work its turn left running stands over its state: the light shows it, the rest of the
      // Overview the state (lib/overview).
      if (a.bg) {
        s.bg = a.bg;
      } else if (a.state === "working") {
        s.workSince = a.since;
        s.helpers = a.helpers;
      } else if (a.state !== "idle") {
        s.standSince = a.since;
        s.stood = a.state;
        s.tool = a.tool;
      }
      aim(s, a.state, clock, snap, !!a.bg);
    }
  }
  leaving.length = 0;
  let turning = false;
  for (const [key, s] of shown) {
    if (s.seen !== frame) {
      if (snap) {
        shown.delete(key);
        continue;
      }
      aim(s, null, clock, false);
      stand(s, s.path, key);
    }
    if (blend(s, clock)) turning = true;
    else if (s.now.show === 0) {
      shown.delete(key);
      continue;
    }
    if (s.seen !== frame) leaving.push(s);
  }
  return turning;
}

/** An agent's light: each of its looks drawn as much as its mix weighs it, as large as the room its
 * sub-lane gives it, and the pool of light it casts on its lane (`i`, the lane's place across the
 * road this frame; -1 for a lane no longer drawn). */
function light(scene: Scene, s: Shown, i: number, hot: number, look: Look, pal: Palette, pool: Float32Array): void {
  const m = s.now;
  const W = m.work * m.show;
  const S = m.stand * m.show;
  const I = m.idle * m.show;
  // A light coming in grows as it brightens; one going shrinks as it fades. In a thin sub-lane its
  // head is a little smaller and its glows, its beam and its rings much smaller, so lights side by
  // side stay apart; its column keeps its size.
  const gs = 0.5 + 0.5 * m.show;
  const f = s.room;
  const g = (0.6 + 0.4 * f) * gs;
  const hs = 0.3 + 0.7 * f;
  const bm = 0.5 + 0.5 * f;
  const ax = s.x;
  const rt = look.time;
  const c = colourOf(pal, s.agent);
  const core = pal.core[s.agent];
  const loud = m.loud;
  const going = 1 - look.calm;
  // A wait breathes, a finished turn stands steady.
  const br = 0.85 + (0.62 + 0.38 * Math.sin(rt * 4.6) - 0.85) * loud * going;
  if (W > 0.002) {
    const bob = Math.sin(rt * 6 + s.phase) * 0.015 * going;
    // The headlight's beam on the road ahead.
    for (let q = 1; q <= 16; q++) {
      const zz = HEAD - q * 0.24 * bm;
      const sp = q * 0.028 * bm;
      const fall = 1 - q / 17;
      const size = (0.26 + q * 0.05) * Math.min(1, hs);
      scene.put(ax - sp, 0.05, zz, size, pal.beam[s.agent], 0.05 * fall * W);
      scene.put(ax + sp, 0.05, zz, size, pal.beam[s.agent], 0.05 * fall * W);
    }
    // Its trail back to where its turn began (a short one when the hook didn't say), drawn in
    // towards its head as the look goes and out of it as it comes.
    const len = zOf(look, s.workSince ?? look.now - 3) * W;
    trail(scene, ax, 0, len, c, 0.5 * Math.sqrt(W), 0.045);
    if (!look.still) {
      for (let q = 0; q < 3; q++) {
        const v = (rt * 0.38 + q / 3) % 1;
        // Out of its head, fading in, and gone by its trail's end.
        scene.put(ax, 0.07, len * v, 0.22 * Math.min(1, hs * 1.2), pal.pulse[s.agent], 0.42 * (1 - v) * inOut(v, 0.12) * W * going);
      }
    }
    scene.put(ax, 0.13 + bob, HEAD, 0.34 * g, core, W);
    scene.put(ax, 0.13 + bob, HEAD, 1.9 * g * hs, c, 0.2 * hot * W);
    scene.put(ax, 0.13, HEAD, 4.2 * g * hs, c, 0.045 * W);
    // Its subagents at work: dots orbiting it, drawn in as the look goes.
    const orbit = 0.36 * s.across * (0.4 + 0.6 * W);
    for (let q = 0; q < s.helpers; q++) {
      const an = rt * 2.4 + (q * 6.283) / s.helpers;
      scene.put(ax + Math.cos(an) * orbit, 0.16 + Math.sin(an * 2) * 0.04, HEAD + Math.sin(an) * 0.3 * (0.45 + 0.55 * f) * (0.4 + 0.6 * W), 0.1, core, 0.9 * W);
    }
  }
  if (S > 0.002) {
    // A column of light where it stopped, rising out of its head as the look comes; a finished
    // turn's lower and steady. Its dotted line back to when it stopped ends at the camera: a turn
    // finished hours ago would put hundreds of dots behind it.
    const zs = Math.min(zOf(look, s.standSince ?? look.now), scene.eye[2] + 1);
    for (let zz = 0.1; zz < zs; zz += 0.16) scene.put(ax, 0.05, zz, 0.07, c, 0.24 * S);
    scene.put(ax, 0.13, HEAD, 0.36 * g, core, (0.75 + 0.25 * br) * S);
    scene.put(ax, 0.13, HEAD, 2.2 * g * hs, c, 0.22 * br * S);
    const tall = 12 + 14 * loud;
    const step = 0.09 * S;
    for (let q = 0; q < tall; q++) {
      const y = 0.2 + q * step;
      const fall = 1 - q / tall;
      scene.put(ax, y, HEAD, (0.55 - q * 0.008) * gs * Math.min(1, 0.4 + hs), c, 0.42 * fall * br * hot * S);
      if (q % 3 === 0) scene.put(ax, y, HEAD, 1.3 * gs * hs, c, 0.05 * fall * br * S);
    }
    for (let q = 0; q < tall; q++) scene.put(ax, 0.2 + q * step, HEAD, 0.08, core, 0.7 * (1 - q / tall) * br * S);
    if (loud > 0.002) {
      const w = loud * S;
      scene.put(ax, 0.2 + 11 * step, HEAD, 3.4 * g * hs, c, 0.05 * br * w);
      if (!look.still) {
        for (let q = 0; q < 2; q++) {
          const ph = (rt * 0.55 + q * 0.5) % 1;
          const r = (0.25 + ph * 1.5) * s.across;
          // A ring grows out of the light, fading in as it leaves it and out as it widens.
          const ra = 0.38 * (1 - ph) ** 2 * Math.min(1, ph / 0.12) ** 2 * w * going;
          for (let p = 0; p < 40; p++) {
            const an = (p / 40) * 6.283;
            scene.put(ax + Math.cos(an) * r, 0.03, HEAD + Math.sin(an) * r * 0.9, 0.09, c, ra);
          }
        }
      }
    }
  }
  if (I > 0.002) {
    // Idle: a low light where it stands, its session open, taken up again in the same place.
    scene.put(ax, 0.12, HEAD, 0.2 * g, c, 0.32 * I);
    scene.put(ax, 0.12, HEAD, 0.9 * g * hs, c, 0.05 * I);
  }
  const B = m.bg * m.show;
  if (B > 0.002 && s.bg) {
    // Its turn is over and work it left runs on: over the idle light, the headlight dimmed,
    // narrower and in that work's colour (a background command's the laps' blue, subagents' and a
    // chat's tasks its agent's), a slow wave running out along it. It grows out of the head as the
    // look comes.
    const col = s.bg.kind === "shell" ? pal.lap : pal.beam[s.agent];
    const reach = B * B * (3 - 2 * B);
    for (let q = 1; q <= 16; q++) {
      const zz = HEAD - q * 0.24 * bm * reach;
      const sp = q * 0.013 * bm;
      const fall = 1 - q / 17;
      const wave = look.still ? 0.6 : 0.5 + 0.5 * Math.sin(q * 0.55 - rt * 2.4);
      const size = (0.22 + q * 0.035) * Math.min(1, hs);
      const a = 0.13 * fall * (0.25 + 0.9 * wave) * B;
      scene.put(ax - sp, 0.05, zz, size, col, a);
      scene.put(ax + sp, 0.05, zz, size, col, a);
    }
  }
  if (i < 0 || i >= 8) return;
  // Its pool on the lane: a standing light's over whatever lies there, a working one's only where
  // nothing stronger does; each as much as its look weighs, laid over the pool as it is.
  const o = i * 4;
  const wk = pool[o + 3] < 0.2 ? W : 0;
  const take = Math.min(1, S + wk);
  if (take <= 0.002) return;
  const strength = (S * (0.5 + 0.45 * loud) * br + wk * 0.18) / take;
  const a0 = pool[o + 3];
  const a = a0 + (strength - a0) * take;
  for (let q = 0; q < 3; q++) pool[o + q] = a > 0 ? (pool[o + q] * a0 * (1 - take) + c[q] * strength * take) / a : c[q];
  pool[o + 3] = a;
}

/* ---------- the gantries ---------- */

/** How far a gantry's posts stand out of the road's edges (a failed run's, the small one, stands
 * nearly at them), its light bar's height (lower at now, where its words end it), and the least room
 * between two along the road: at now and ahead. */
const GANTRY_OUT = 0.5;
const GANTRY_TOP = 1.35;
const GANTRY_NOW_TOP = 1.0;
const GANTRY_LOW = 0.7;
const GANTRY_STACK = 1.8;
const GANTRY_GAP = 1.2;
/** Where the gantries under way begin: just past now's line, ahead of the agents; and where a
 * failed run's small one stands, just behind it. */
const GANTRY_NOW = -0.8;
const GANTRY_FAIL = 0.3;

/** A gantry this frame: where along the road, its bar's height, its posts' half width and where its
 * bar ends on the left (`arm`: past the post for those at now, so that their words, at its end, stand
 * one over another off the road's edge, whatever their distance). `more`: of the failed ones, the
 * newest's sign speaks for the others too (how many more), theirs show none (-1); 0 elsewhere. */
type PlacedGantry = { g: RoadGantry; z: number; top: number; X: number; arm: number; more: number };

/** Where each gantry stands this frame: a failed last run's just behind now's line, those under
 * way one behind another from just past it (the first begun first), the coming ones at their
 * moments, never nearer the one before than the gap (nor in among those at now). `H`: half the
 * road's width. */
function gantries(road: Road, look: Look, H: number): PlacedGantry[] {
  const out: PlacedGantry[] = [];
  // Failed last runs, and runs that ended whose result wasn't opened yet.
  const fails = road.gantries.filter((g) => g.kind === "fail" || g.kind === "done").sort((a, b) => b.at - a.at);
  // Each run keeps its place for its whole life, waiting or not: they stand by when they began.
  const now = road.gantries.filter((g) => g.kind === "wait" || g.kind === "run").sort((a, b) => a.at - b.at || a.lap.localeCompare(b.lap));
  // Failed ones stand close behind now, too close for a sign each: the newest's names them all.
  fails.forEach((g, n) => out.push({ g, z: GANTRY_FAIL + n * 0.45, top: GANTRY_LOW, X: H + 0.12, arm: H + 0.12, more: n === 0 ? fails.length - 1 : -1 }));
  now.forEach((g, n) => {
    const z = GANTRY_NOW - n * GANTRY_STACK;
    out.push({ g, z, top: GANTRY_NOW_TOP, X: H + GANTRY_OUT, arm: H + GANTRY_OUT + 0.2 * -z, more: 0 });
  });
  const ahead = road.gantries.filter((g) => g.kind === "next" && g.at >= look.now).sort((a, b) => a.at - b.at);
  let last = now.length ? GANTRY_NOW - (now.length - 1) * GANTRY_STACK - (GANTRY_STACK - GANTRY_GAP) : GANTRY_NOW + GANTRY_GAP;
  for (const g of ahead) {
    const at = Math.min(zOf(look, g.at), last - GANTRY_GAP);
    out.push({ g, z: at, top: GANTRY_TOP, X: H + GANTRY_OUT, arm: H + GANTRY_OUT, more: 0 });
    last = at;
  }
  return out;
}

/** Each gantry on the road by its kind and lap, those still fading out too: how much of it is there,
 * eased in as it comes and out as it goes (an agent's light's curves), and where it last stood. A
 * permission's gantry turning into its run's, or a coming one into one under way, is two gantries,
 * one fading into the other. `seen`: the last frame it was placed. `z`: where it stands, gliding to
 * its new place (from `zFrom` since `zT0`) when the ones before it come or go, never jumping. */
type ShownGantry = { p: PlacedGantry; from: number; to: number; now: number; t0: number; seen: number; z: number; zFrom: number; zTo: number; zT0: number };

const gantriesShown = new Map<string, ShownGantry>();
let gantryFrames = 0;

/** Each gantry pointed at being there or not this frame; whether any is still coming or going. */
function settleGantries(placed: PlacedGantry[], look: Look): boolean {
  const frame = ++gantryFrames;
  // The first frame shows them as they are: nothing comes in at a start.
  const snap = look.snap || frame === 1;
  const clock = look.clock;
  for (const p of placed) {
    const key = `${p.g.kind}:${p.g.lap}`;
    const s = gantriesShown.get(key);
    if (!s) {
      gantriesShown.set(key, { p, from: snap ? 1 : 0, to: 1, now: snap ? 1 : 0, t0: clock, seen: frame, z: p.z, zFrom: p.z, zTo: p.z, zT0: clock - MORPH });
      continue;
    }
    if (s.to !== 1) Object.assign(s, { from: s.now, to: 1, t0: snap ? clock - MORPH : clock });
    // A new place (not the road's slow drift towards now): it glides there from where it stands.
    // A coming one stands at its moment, as the road's times do: it follows them exactly.
    if (p.g.kind === "next") Object.assign(s, { z: p.z, zFrom: p.z, zT0: clock - MORPH });
    else if (Math.abs(p.z - s.zTo) > 0.05) Object.assign(s, { zFrom: s.z, zT0: snap ? clock - MORPH : clock });
    s.zTo = p.z;
    s.p = p;
    s.seen = frame;
  }
  let turning = false;
  for (const [key, s] of gantriesShown) {
    if (s.seen !== frame && s.to !== 0) {
      if (snap) {
        gantriesShown.delete(key);
        continue;
      }
      Object.assign(s, { from: s.now, to: 0, t0: clock });
    }
    const k = Math.min(1, Math.max(0, (clock - s.t0) / MORPH));
    s.now = s.from + (s.to - s.from) * (s.to === 0 ? GO(k) : TURN(k));
    const kz = Math.min(1, Math.max(0, (clock - s.zT0) / MORPH));
    s.z = kz < 1 ? s.zFrom + (s.zTo - s.zFrom) * TURN(kz) : s.zTo;
    if (k < 1 || kz < 1) turning = true;
    else if (s.to === 0) gantriesShown.delete(key);
  }
  return turning;
}

/** A gantry as it stands this frame: its place as it glides, and where its bar ends on the left (at
 * now that follows its place). */
function standing(p: PlacedGantry): PlacedGantry {
  const s = gantriesShown.get(`${p.g.kind}:${p.g.lap}`);
  if (!s || s.z === p.z) return p;
  const arm = p.g.kind === "run" || p.g.kind === "wait" ? p.arm + 0.2 * (p.z - s.z) : p.arm;
  return { ...p, z: s.z, arm };
}

/**
 * The sprites of a frame, and each lane's pool of light on the road (`pool`, 8 lanes of rgb and
 * strength, in the lanes' order across: lib/night/layout's `ground` has where each is). Whether an
 * agent's light is still turning into its new look, a gantry coming or going or the lanes moving
 * into new places: frames are wanted until it is done, the road moving or not.
 */
export function paint(scene: Scene, road: Road, look: Look, pal: Palette, pool: Float32Array): boolean {
  // The lanes across first (lib/night/layout), then each light in its sub-lane.
  const lay = arrange(road, look.clock, look.snap);
  const turning = settle(road, look);
  scene.begin();
  const rt = look.time;
  /** A pulse's `value` now, settled towards how it `stands` still as the road comes to a stand. */
  const settling = (value: number, stands: number): number => value + (stands - value) * look.calm;
  // Half the road's width, as the lanes stand this frame (one lane wide with none).
  const H = ground.right;
  const tMin = look.now - 75;
  const tMax = look.now + look.hours * 60 + 8;
  const z = (at: number): number => zOf(look, at);

  // The air over the road is the particles that come with it (lib/night/tunnel), put after these.
  // Every five minutes a stud along both edges; every half hour a lamp over the road.
  for (let tt = Math.ceil(tMin / 5) * 5; tt < tMax; tt += 5) {
    scene.put(-H - 0.08, 0.02, z(tt), 0.07, pal.white, 0.18);
    scene.put(H + 0.08, 0.02, z(tt), 0.07, pal.white, 0.18);
  }
  for (let tt = Math.ceil(tMin / 30) * 30; tt < tMax; tt += 30) {
    const zz = z(tt);
    for (const s of [-1, 1]) {
      const x = s * (H + 1.5);
      for (let y = 0; y < 3.1; y += 0.1) scene.put(x, y, zz, 0.045, pal.dust, 0.13);
      for (let q = 0; q <= 6; q++) scene.put(x - s * q * 0.06, 3.1, zz, 0.045, pal.dust, 0.13);
      // Its head, its cone and its pool on the road: at dusk the lamps have just come on.
      scene.put(x - s * 0.38, 3.08, zz, 0.11, pal.lamp, 0.9);
      scene.put(x - s * 0.38, 3.05, zz, 0.8, pal.lamp, pal.day ? 0.08 : 0.07);
      for (let q = 1; q <= 9; q++) scene.put(x - s * (0.38 + q * 0.06), 3.05 - q * 0.32, zz, 0.25 + q * 0.12, pal.lamp, 0.012);
      scene.put(x - s * 1.0, 0.02, zz, 2.4, pal.lamp, 0.04);
    }
  }
  pool.fill(0);

  // Each lane as it stands this frame, one shrinking out too (`index` -1), everything of it fading
  // with it as it goes and coming as it comes.
  lay.forEach((slot, si) => {
    const lane = slot.lane;
    const i = slot.index;
    const width = slot.x1 - slot.x0;
    const u = Math.min(1, width / LANE_WIDTH);
    const cx = (slot.x0 + slot.x1) / 2;
    const show = slot.show;
    const hot = i >= 0 && look.hot === i ? 1.35 : 1;
    const x0 = slot.x0 + 0.13 * u;
    const state = lane.serving;
    // The projects folder has no server: its left edge is a double row of studs, close set, as the
    // terminal column's hairline it stands behind.
    if (lane.root) {
      for (let tt = Math.ceil(tMin / 2.5) * 2.5; tt < tMax; tt += 2.5) {
        const zz = z(tt);
        scene.put(slot.x0 - 0.045, 0.02, zz, 0.07, pal.white, 0.26 * show);
        scene.put(slot.x0 + 0.045, 0.02, zz, 0.07, pal.white, 0.26 * show);
      }
    }
    // The server's lights, every ten minutes along the lane: a green pulse coming in from the
    // future towards now while it runs, amber and quicker while it starts, red and blinking once it
    // crashed, grey studs off.
    for (let tt = Math.ceil(tMin / 10) * 10; tt < tMax && !lane.root; tt += 10) {
      const zz = z(tt);
      const idx = Math.round(tt / 10);
      if (state === "running" || state === "starting") {
        const speed = state === "starting" ? 11 : 2.6;
        const d = (((idx + rt * speed) % 14) + 14) % 14;
        const b = settling(Math.exp(-d * d * 0.4), 0.3);
        const c = state === "starting" ? pal.warn : pal.run;
        scene.put(x0, 0.05, zz, 0.09, c, (0.26 + 0.6 * b) * hot * show);
        scene.put(x0, 0.05, zz, 0.55, c, (0.03 + 0.07 * b) * show);
      } else if (state === "crashed") {
        const on = settling(Math.sin(rt * 5.4) > -0.2 ? 1 : 0.18, 1);
        scene.put(x0, 0.05, zz, 0.09, pal.crash, 0.5 * on * hot * show);
        scene.put(x0, 0.05, zz, 0.6, pal.crash, 0.06 * on * show);
      } else if (idx % 2 === 0) scene.put(x0, 0.04, zz, 0.07, pal.grey, 0.08 * show);
    }
    if (state === "crashed" && si < 8) {
      const on = settling(Math.sin(rt * 5.4) > -0.2 ? 1 : 0.25, 1);
      pool.set([...pal.crash, 0.55 * on * show], si * 4);
    }

    for (const span of lane.past) {
      if (span.end < tMin) continue;
      trail(scene, cx, z(span.end), z(Math.max(span.start, tMin)), colourOf(pal, span.agent), 0.11 * show, 0.07);
    }

    if (i >= 0) {
      for (const a of lane.agents) {
        const s = shown.get(a.key);
        if (s) light(scene, s, si, hot, look, pal, pool);
      }
    }
    for (const s of leaving) {
      if (s.path !== lane.path) continue;
      light(scene, s, si, hot, look, pal, pool);
      s.drawn = frames;
    }

    for (let q = 0; q < Math.min(lane.reviews, 6); q++) {
      const x = slot.x1 - 0.3 * u - q * 0.17 * u;
      for (let j = 0; j < 9; j++) scene.put(x, 0.08 + j * 0.09, -0.1, 0.07, pal.white, 0.16 * (1 - j / 9) * show);
      scene.put(x, 0.86, -0.1, 0.14, pal.white, 0.6 * show);
      scene.put(x, 0.86, -0.1, 0.8, pal.white, 0.05 * show);
    }
  });
  // A light whose lane left the road with it fades where it last stood.
  for (const s of leaving) if (s.drawn !== frames) light(scene, s, -1, 1, look, pal, pool);

  // The laps: a gate across the lane at its moment.
  for (const gate of road.gates) {
    const at = gateAt(gate, look);
    if (at > tMax || at < tMin || gateGone(gate, look)) continue;
    const [gx0, gx1] = laneSpan(road, gate.lane);
    const cx = (gx0 + gx1) / 2;
    const u = Math.min(1, (gx1 - gx0) / LANE_WIDTH);
    const zz = z(at);
    const hg = look.hotGate === `lap:${gate.lap}` ? 2 : 1;
    const ci = gate.ci;
    // A run that ended, its result not opened yet: steady, red when it failed. A CI run's: red when
    // it failed or couldn't start, green when it passed, yellow for a review asked, cool white while
    // it runs.
    const c = ci ? (ci.state === "failed" || ci.state === "nostart" ? pal.crash : ci.state === "ok" ? pal.run : ci.state === "ask" ? pal.warn : pal.meet) : gate.ended === "failed" ? pal.crash : gate.waits ? colourOf(pal, gate.waits) : pal.lap;
    const a0 = (ci ? (ci.state === "ok" || ci.state === "nostart" ? 0.3 : 0.5) : gate.running ? 0.42 : gate.ended ? 0.34 : 0.24) * hg;
    const xl = gx0 + 0.12 * u;
    const xr = gx1 - 0.12 * u;
    for (let y = 0; y <= 1.05; y += 0.07) {
      scene.put(xl, y, zz, 0.08, c, a0);
      scene.put(xr, y, zz, 0.08, c, a0);
    }
    if (ci && ci.steps.length) {
      // Its bar is the run's jobs: a sector light each, a running one lit as far as it has come.
      const n = ci.steps.length;
      // A matrix of many jobs narrows its gaps (a quarter of a sector's room at most), so the
      // sectors keep to the lane's width.
      const gap = Math.min(0.07 * u, (xr - xl) / (n * 4));
      const w = (xr - xl - gap * (n - 1)) / n;
      ci.steps.forEach((step, k) => {
        const sc = step.s === "ok" ? pal.run : step.s === "failed" ? pal.crash : step.s === "running" ? pal.white : pal.grey;
        const x0 = xl + k * (w + gap);
        const part = step.s !== "running" ? 1 : step.from === undefined || !step.len ? 0.5 : Math.min(0.96, Math.max(0.04, (look.now - step.from) / step.len));
        const fillTo = x0 + w * part;
        for (let x = x0; x <= x0 + w + 1e-6; x += 0.035) {
          const lit = x <= fillTo;
          scene.put(x, 1.05, zz, 0.09, lit ? sc : pal.grey, (lit ? (step.s === "running" ? 0.95 : 0.85) : 0.22) * hg);
        }
        if (step.s === "failed") scene.put(x0 + w / 2, 1.05, zz, 0.9, pal.crash, 0.16 * hg);
      });
      scene.put(cx, 1.05, zz, 1.6, c, 0.07 * hg);
      continue;
    }
    if (ci?.state === "nostart") {
      // No job started: the bar dashed, unlit.
      for (let x = xl; x <= xr; x += 0.05) if (Math.floor((x - xl) / 0.15) % 2 === 0) scene.put(x, 1.05, zz, 0.07, c, 0.55 * hg);
      continue;
    }
    for (let x = xl; x <= xr; x += 0.05) scene.put(x, 1.05, zz, 0.07, c, a0 * 0.9);
    scene.put(cx, 1.05, zz, 1.6, c, 0.05 * hg);
    if (ci) continue;
    if (gate.running) {
      const ax = cx - 0.5 * u;
      trail(scene, ax, 0, zz, c, 0.4, 0.05);
      scene.put(ax, 0.12, HEAD, 0.28, gate.waits ? pal.core[gate.waits] : pal.core.lap, 1);
      scene.put(ax, 0.12, HEAD, 1.5, c, 0.18);
    } else if (gate.ended) {
      // Its lamp on the bar, lit until its result is opened.
      scene.put(cx, 1.05, zz, 0.2, gate.ended === "failed" ? pal.crash : pal.core.lap, 0.95);
      scene.put(cx, 1.05, zz, 0.9, c, 0.12 * hg);
    }
  }

  // The laps of no lane: a thin gantry over the whole road, as a circuit's timing gantry. Two
  // hairline posts out past the road's edges, a lamp on each, a light bar between them: blue and
  // quiet ahead; a light running along it while its run goes; the agent's colour, breathing, while it
  // waits on a permission; small and red, nearest now, when its last run failed. The posts and lamps
  // are mirrored by the wet road; the bars are drawn last, unmirrored (`bars`).
  const eye = scene.eye;
  /** Device pixels a world unit makes one unit away: how close a line's sprites must stand. */
  const S = (scene.h * scene.scale) / (2 * Math.tan(FOV / 2));
  const bars: Array<() => void> = [];
  const coming = settleGantries(gantries(road, look, H), look);
  for (const each of gantriesShown.values()) {
    const { g, z: zz, top, X, arm } = standing(each.p);
    if (g.kind === "next" && g.at > tMax) continue;
    // How much of it is there: it comes and goes, never at once.
    const w = each.now;
    const hg = look.hotGate === `lap:${g.lap}` ? 1.9 : 1;
    const wait = g.kind === "wait";
    const fail = g.kind === "fail" || g.ended === "failed";
    const c = wait ? colourOf(pal, g.agent) : fail ? pal.crash : pal.lap;
    const hotRed = whiter(pal.crash, 0.45);
    const core = wait ? pal.core[g.agent] : fail ? hotRed : pal.core.lap;
    const br = wait ? settling(0.72 + 0.28 * Math.sin(rt * 4.6), 1) : 1;
    const a0 = (g.kind === "next" ? 0.3 : g.kind === "run" ? 0.42 : wait ? 0.62 : 0.34) * hg * br * w;
    // Its sprites as close as a solid line needs at this distance (a sprite is 3 pixels at least).
    const d = Math.hypot(eye[0], eye[1] - top * 0.6, eye[2] - zz);
    const size = 0.06;
    const step = 0.32 * Math.max(size, (3 * d) / S);
    for (let y = 0; y <= top; y += step) {
      scene.put(-X, y, zz, size * 0.9, c, a0 * 0.7);
      scene.put(X, y, zz, size * 0.9, c, a0 * 0.7);
    }
    // The lamp on each post.
    for (const side of [-1, 1]) {
      scene.put(side * X, top, zz, 0.13, core, Math.min(1, a0 * 1.8));
      scene.put(side * X, top, zz, wait ? 1.6 : 0.7, c, (wait ? 0.1 : 0.05) * hg * br * w);
    }
    bars.push(() => {
      // Brightest at its ends, quieter over the lanes.
      for (let x = -arm; x <= X; x += step) {
        const e = Math.min(1, Math.abs(x) / X);
        scene.put(x, top, zz, size, c, a0 * (0.68 + 0.32 * e * e * e));
      }
      for (let x = -X + 0.6; x < X; x += 1.2) scene.put(x, top, zz, 1.0, c, (g.kind === "next" ? 0.012 : 0.028) * hg * br * w);
      if (g.kind === "run") {
        // The light that runs along the bar, left to right, while the run goes: it comes out of the
        // left post, fading in, and fades out with its tail as it reaches the right one, never cut
        // there nor lit again at once. On a road at rest it stands in the bar's middle.
        const v = settling((rt * 0.3) % 1, 0.5);
        const k = settling(inOut((rt * 0.3) % 1, 0.16), 1) * w;
        const hx = -X + 2 * X * v;
        for (let x = hx, q = 0; x > -X && q < 60; x -= step, q++) {
          const f = Math.max(0, 1 - (hx - x) / 1.6);
          if (f <= 0) break;
          scene.put(x, top, zz, 0.085, core, 0.85 * f * f * k);
        }
        scene.put(hx, top, zz, 0.2 * (0.55 + 0.45 * k), core, 0.9 * k);
        scene.put(hx, top, zz, 0.9 * (0.55 + 0.45 * k), c, 0.14 * k);
      }
      // A failed last run: a red notch at the bar's left end.
      if (g.failed && !fail) {
        for (let x = -X; x <= -X + 0.8; x += step) scene.put(x, top, zz, size * 1.3, pal.crash, 0.65 * w);
        scene.put(-X, top, zz, 0.16, hotRed, 0.95 * w);
        scene.put(-X, top, zz, 0.8, pal.crash, 0.08 * w);
      }
    });
  }

  // The refills: an arch over the whole road, a chequered line under it.
  for (const arch of road.arches) {
    if (arch.at > tMax || arch.at < look.now) continue;
    const zz = z(arch.at);
    const c = colourOf(pal, arch.agent);
    const hg = look.hotGate === `refill:${arch.agent}` ? 1.8 : 1;
    const top = archHeight(arch.agent);
    const X = H + 0.22;
    for (let y = 0; y <= top; y += 0.07) {
      scene.put(-X, y, zz, 0.12, c, 0.5 * hg);
      scene.put(X, y, zz, 0.12, c, 0.5 * hg);
    }
    for (let x = -X; x <= X; x += 0.05) scene.put(x, top, zz, 0.1, c, 0.4 * hg);
    for (let x = -X; x <= X; x += 0.9) scene.put(x, top, zz, 1.4, c, 0.03 * hg);
    let q = 0;
    for (let x = -H; x <= H; x += 0.12, q++) {
      scene.put(x, 0.02, zz - 0.07, 0.1, c, (q % 2 ? 0.34 : 0.05) * hg);
      scene.put(x, 0.02, zz + 0.07, 0.1, c, (q % 2 ? 0.05 : 0.34) * hg);
    }
  }

  // The calendar's meetings: a stretch across the whole road from the start to the end, a haze over
  // it and a rail along each edge, a line at the start and a broken one at the end. One under way
  // runs from now.
  for (const meet of road.meetings ?? []) {
    if (meet.at > tMax || meet.end < look.now) continue;
    const c = pal.meet;
    const hg = look.hotGate === meet.key ? 1.8 : 1;
    const za = z(Math.max(meet.at, look.now));
    const zb = z(Math.min(meet.end, tMax));
    for (let zz = zb; zz <= za; zz += 0.32) {
      for (let x = -H + 0.3; x <= H - 0.3; x += 0.45) scene.put(x, 0.02, zz, 1.0, c, 0.017 * hg);
    }
    for (let zz = zb; zz <= za; zz += 0.12) {
      scene.put(-H - 0.22, 0.03, zz, 0.08, c, 0.42 * hg);
      scene.put(H + 0.22, 0.03, zz, 0.08, c, 0.42 * hg);
    }
    if (meet.at >= look.now) {
      const zz = z(meet.at);
      for (let x = -H - 0.22; x <= H + 0.22; x += 0.05) scene.put(x, 0.03, zz, 0.08, c, 0.55 * hg);
      for (let x = -H; x <= H; x += 1.1) scene.put(x, 0.03, zz, 1.2, c, 0.035 * hg);
    }
    if (meet.end <= tMax) {
      let q = 0;
      for (let x = -H - 0.22; x <= H + 0.22; x += 0.05, q++) if (q % 6 < 3) scene.put(x, 0.03, z(meet.end), 0.07, c, 0.3 * hg);
    }
  }

  // The cards that wait for their moment, parked before its gate; those whose refill came, in the
  // line just ahead of now, given one by one.
  const per = new Map<string, number>();
  const laneU = (lane: number): number => {
    const [x0, x1] = laneSpan(road, lane);
    return Math.min(1, (x1 - x0) / LANE_WIDTH);
  };
  const chevron = (x: number, zc: number, agent: Agent, n: number, u: number): void => {
    const y = 0.14 + Math.sin(rt * 3 + n) * 0.03 * (1 - look.calm);
    for (const [dx, dz] of CHEVRON) scene.put(x + dx * u, y, zc + dz, 0.09, pal.core[agent], 0.85);
    scene.put(x, y, zc, 0.9, colourOf(pal, agent), 0.07);
  };
  for (const card of road.parked) {
    if (card.at === null || card.at > tMax || card.at < look.now) continue;
    const key = `${card.lane}:${card.agent}`;
    const n = per.get(key) ?? 0;
    per.set(key, n + 1);
    const u = laneU(card.lane);
    chevron(laneX(road, card.lane) + Math.max(0, AGENT_IDS.indexOf(card.agent as Agent)) * 0.3 * u, z(card.at) + 0.55 + n * 0.45, card.agent, n, u);
  }
  road.line.forEach((card, n) => chevron(laneX(road, card.lane), -0.9 - n * 0.45, card.agent, n, laneU(card.lane)));

  // Where the fuel runs dry before its refill.
  for (const dry of road.dries) {
    if (dry.at > tMax || dry.at < look.now) continue;
    const zz = z(dry.at);
    const br = settling(0.65 + 0.35 * Math.sin(rt * 3), 0.85);
    for (let x = -H; x <= H; x += 0.09) scene.put(x, 0.03, zz, 0.09, pal.crash, 0.38 * br);
    for (let x = -H; x <= H; x += 1.2) scene.put(x, 0.03, zz, 1.1, pal.crash, 0.04 * br);
  }

  // A card held over its lane.
  const held = look.held;
  if (held && held.lane >= 0 && held.target) {
    const c = colourOf(pal, held.agent);
    const x = laneX(road, held.lane);
    const zz = held.target === "now" || held.refill === null ? -0.7 : z(held.refill) + 0.45;
    const br = settling(0.6 + 0.4 * Math.sin(rt * 8), 0.85);
    scene.put(x, 0.14, zz, 0.36, pal.core[held.agent], 0.9 * br);
    scene.put(x, 0.14, zz, 2.4, c, 0.2 * br);
    for (let q = 0; q < 18; q++) scene.put(x, 0.2 + q * 0.1, zz, 0.3, c, 0.12 * (1 - q / 18) * br);
  }

  // The gantries' bars, last: the wet road doesn't mirror them.
  scene.unmirrored();
  for (const bar of bars) bar();
  // The Overview's lane stack (lib/night/stack), not mirrored either: its icons stay sharp.
  paintStack(scene, road, look, pal);
  return turning || coming || ground.shifting;
}

/** The fuel's dry stretch the road's surface stripes: the first agent's that runs dry before its
 * refill. */
export function dryStretch(road: Road, look: Look): [number, number, number] {
  const dry = road.dries.find((each) => each.at > look.now);
  return dry ? [zOf(look, dry.at), zOf(look, dry.refill), 1] : [0, 0, 0];
}

/* ---------- the words on the road ---------- */

/** A label: where in the world, its anchor (`ax`, `ay`: percent of its own size), its class, its
 * HTML (escaped), what a click on it does (`act`), whether it keeps showing far away, whether it
 * stands still on the road (`fixed`; times ahead move along it), the
 * world's width that is its own (`span`: a lane's name, its lane) and whether it belongs to the lane
 * pointed at or looked at and is grown for it (`lead`: its name shown whole over its neighbours). */
export type LabelItem = {
  id: string;
  x: number;
  y: number;
  z: number;
  ax?: number;
  ay?: number;
  cls: string;
  html: string;
  act?: string;
  keep?: boolean;
  fixed?: boolean;
  span?: number;
  lead?: boolean;
  /** How much of it shows, 0 to 1: an agent's word as much as its light's look weighs, as it turns
   * from one look into the next; a lane's name as much as its lane has come or gone. */
  fade?: number;
  /** Where else it may stand, in order, when its own place is taken by a word that matters more
   * (CSS pixels from its place): it steps up there rather than hide, tied by a hairline to
   * `leadFrom` (its light, in the world). */
  alts?: ReadonlyArray<readonly [number, number]>;
  leadFrom?: [number, number, number];
  /** The word (by id) it goes to stand under, their right edges together, when its own place meets
   * a panel: a sign at now, off the road's left edge, where a tall tower stands. */
  under?: string;
  /** Where across its point stands once the lanes are in their places, while they move (lib/night/
   * layout): it is weighed against the other words there, so it neither steps aside nor hides for a
   * neighbour only passing or a sub-lane still opening. */
  rest?: number;
};

/** The label of a working light's minutes, by its agent's key. */
export function workWord(key: string): string {
  return `ag${key}:working`;
}

const ESCAPES: Record<string, string> = { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" };

export function esc(text: string): string {
  return text.replace(/[&<>"]/g, (c) => ESCAPES[c]);
}

/** What the labels say of time: a clock (`16:40`) and a length (`14 min`). */
export type Words = { clock: (at: number) => string; length: (ms: number) => string };

const isWait = (state: RoadAgent["state"]): state is WaitState => state === "permission" || state === "asking" || state === "finished";

const WAIT_WORDS = { permission: "overview.road.permission", asking: "overview.road.asking", finished: "overview.road.finished" } as const;

/** Where a working light's minutes step up to, and a waiting light's beacon, when the word beside
 * them is in the way (lights side by side in a lane's sub-lanes). */
const WORK_ALTS: ReadonlyArray<readonly [number, number]> = [
  [0, 0],
  [0, -22],
  [0, -44],
  [0, -66],
];
/** A CI gate's words: where they stand, then up over the gate's neighbours' words, then aside,
 * off a panel the step up would meet. */
const GATE_ALTS: ReadonlyArray<readonly [number, number]> = [
  [0, 0],
  [0, -42],
  [0, -84],
  [64, -84],
  [-64, -84],
];
const WAIT_ALTS: ReadonlyArray<readonly [number, number]> = [
  [0, 0],
  [0, -40],
  [0, -80],
];

/** Delta's card waiting on the user (lib/assistant): how many of its acts touch each lane's project,
 * by the project's path. A lane named there carries the count beside its name. */
let deltaMarks: ReadonlyMap<string, number> = new Map();

export function setDeltaMarks(marks: ReadonlyMap<string, number>): void {
  deltaMarks = marks;
}

/** `aside`: each refill's word stands beside its arch, off the road, Claude's at its left post and
 * Codex's at its right, not over the road's middle (the first run's welcome, whose own words stand
 * there: window/night/NightGround). */
export function labelItems(road: Road, look: Look, words: Words, aside = false): LabelItem[] {
  const out: LabelItem[] = [];
  const H = ground.right;
  const tMax = look.now + look.hours * 60;
  const clock = (min: number): string => esc(words.clock(moment(min)));
  const length = (from: number): string => esc(words.length((look.now - from) * 60_000));
  out.push({ id: "now", x: -H - 0.32, y: 0, z: 0, ax: -100, ay: -50, cls: "nw", keep: true, fixed: true, html: `<b>${esc(t("overview.road.now"))}</b><span>${clock(look.now)}</span>` });
  for (let tt = Math.ceil((look.now + 4) / 30) * 30; tt < tMax; tt += 30) {
    const hour = tt % 60 === 0;
    if (!hour && look.hours > 5) continue;
    out.push({ id: `tk${tt}`, x: -H - 0.3, y: 0, z: zOf(look, tt), ax: -100, ay: -50, cls: `tk${hour ? " hr" : ""}`, html: clock(tt) });
  }
  // The lanes' names, across the road in its order, as wide as their lanes this frame; one coming
  // or going fades with its lane, where it stands.
  for (const slot of placed()) {
    const i = slot.index;
    const on = i >= 0;
    out.push({
      id: `ln${slot.path}`,
      x: (slot.x0 + slot.x1) / 2,
      y: 0,
      z: 1.15,
      ay: -50,
      act: on ? `lane:${i}` : undefined,
      cls: `ln${on && look.hot === i ? " hot" : ""}${on && look.focus === i ? " on" : ""}${deltaMarks.has(slot.path) ? " dk" : ""}`,
      fixed: true,
      span: slot.x1 - slot.x0,
      lead: on && (look.hot === i || look.focus === i),
      html: `<span${slot.lane.root ? ' class="root"' : ""}>${esc(slot.lane.name)}</span>${deltaMarks.has(slot.path) ? `<i class="dk">${deltaMarks.get(slot.path)}</i>` : ""}`,
      rest: (slot.rx0 + slot.rx1) / 2,
      ...(slot.show < 1 ? { fade: slot.show } : {}),
    });
  }
  road.lanes.forEach((lane, i) => {
    const [x0, x1] = laneSpan(road, i);
    const [rx0, rx1] = laneSpan(road, i, true);
    const cx = (x0 + x1) / 2;
    const rcx = (rx0 + rx1) / 2;
    const u = Math.min(1, (x1 - x0) / LANE_WIDTH);
    const ru = Math.min(1, (rx1 - rx0) / LANE_WIDTH);
    lane.agents.forEach((a, j) => {
      // Each look's word rides its light where it stands this frame, as much as the look weighs:
      // as the light turns from one look into the next, one word fades out as the next fades in
      // (each a label of its own: lib/night/labels). A session new to a split lane comes in with
      // its sub-lane: its words as much as the sub-lane has opened.
      const lit = shown.get(a.key);
      const m = lit?.now;
      const ax = lit ? lit.x : laneX(road, i);
      const sub = subOf(lane.path, a.key);
      const opened = sub ? sub.show : 1;
      const rest = sub ? sub.rx : rcx;
      const working = (m ? m.work * m.show : a.state === "working" ? 1 : 0) * opened;
      const standing = (m ? m.stand * m.show : isWait(a.state) ? 1 : 0) * opened;
      if (working > 0.02) {
        // How long it has worked, only: its name shows over its light when it is pointed at (the
        // Overview's chip), never here.
        const since = a.state === "working" ? a.since : (lit?.workSince ?? null);
        if (since !== null) {
          out.push({
            id: workWord(a.key),
            x: ax,
            y: WORD_Y,
            z: HEAD,
            cls: `wrk ${a.agent}`,
            act: `agent:${i}:${j}`,
            fixed: true,
            fade: working,
            alts: WORK_ALTS,
            leadFrom: [ax, 0.2, HEAD],
            rest,
            html: `<span class="tm">${length(since)}</span>`,
          });
        }
      }
      if (standing > 0.02) {
        const state = isWait(a.state) ? a.state : (lit?.stood ?? "finished");
        const since = isWait(a.state) ? a.since : (lit?.standSince ?? null);
        const named = isWait(a.state) ? a.tool : (lit?.tool ?? null);
        const tool = state === "permission" && named ? `<span class="tool">${esc(named)}</span>` : "";
        const time = since === null ? "" : `<span class="tm">${length(since)}</span>`;
        // Over its column's top as it rises, sinks or changes height.
        const loud = m ? m.loud : state === "finished" ? 0 : 1;
        const rise = m ? m.stand : 1;
        const blocked = state === "finished" && !!a.blocked;
        const decides = state === "finished" && !blocked && !!a.decides;
        const cut = state === "finished" && !blocked && !decides && !!a.cut;
        const word = blocked ? "overview.road.blocked" : decides ? "overview.road.decision" : cut ? "overview.road.cut" : WAIT_WORDS[state];
        const top = 0.2 + (11 + 14 * loud) * 0.09 * rise;
        out.push({
          id: `ag${a.key}:${state}`,
          x: ax,
          y: top + 0.26 - 0.06 * loud,
          z: HEAD,
          cls: `bc ${a.agent}${state === "finished" ? " fin" : ""}${blocked ? " blk" : decides || cut ? " say" : ""}`,
          act: `agent:${i}:${j}`,
          keep: true,
          fixed: true,
          fade: standing,
          alts: WAIT_ALTS,
          leadFrom: [ax, top, HEAD],
          rest,
          html: `<b>${esc(t(word))}</b><span class="bl">${tool}${time}</span>`,
        });
      }
      // Work its turn left running: where a working light's word stands, what runs and since when;
      // in a thin sub-lane without its bold word.
      const back = (m ? m.bg * m.show : a.bg ? 1 : 0) * opened;
      const bg = a.bg ?? lit?.bg ?? null;
      if (back > 0.02 && bg) {
        const what = bg.kind === "shell" ? t("overview.road.background.shell") : bg.count > 0 ? t(`overview.road.background.${bg.kind}`, { count: bg.count }) : "";
        const word = lit && lit.room < 0.8 ? "" : `<b>${esc(t("overview.road.background"))}</b>`;
        out.push({
          id: `bg${a.key}`,
          x: ax,
          y: WORD_Y,
          z: HEAD,
          cls: `bgw ${a.agent}`,
          act: `agent:${i}:${j}`,
          fixed: true,
          fade: back,
          alts: WORK_ALTS,
          leadFrom: [ax, 0.2, HEAD],
          rest,
          html: `${word}${what ? `<span class="tag">${esc(what)}</span>` : ""}<span class="tm">${length(bg.since)}</span>`,
        });
      }
    });
    if (lane.serving === "crashed") {
      const at = lane.crashedAt === null ? "" : `<span class="tm">${clock(lane.crashedAt)}</span>`;
      out.push({ id: `cr${lane.path}`, x: cx, y: 1.5, z: -0.8, rest: rcx, cls: `cr`, act: `crash:${i}`, keep: true, fixed: true, html: `<b>${esc(t("overview.road.crashed"))}</b>${at}` });
    } else if (lane.serving === "starting") {
      out.push({ id: `cr${lane.path}`, x: cx, y: 1.5, z: -0.8, rest: rcx, cls: `st`, keep: true, fixed: true, html: `<b>${esc(t("overview.road.starting"))}</b>` });
    }
    if (lane.review) {
      out.push({
        id: `rv${lane.path}`,
        x: x1 - 0.3 * u,
        rest: rx1 - 0.3 * ru,
        y: 1.05,
        z: -0.1,
        cls: `rv`,
        act: `review:${i}`,
        keep: true,
        fixed: true,
        html: `<b>${esc(t("overview.road.review"))}</b>${lane.reviews > 1 ? `<span class="tm">${lane.reviews}</span>` : ""}`,
      });
    }
  });
  for (const gate of road.gates) {
    if (gate.ci) {
      // A CI run's or a review's words over its gate: a click opens the run's call, a review's
      // the lane's panel (OverviewView).
      const at = gateAt(gate, look);
      if (at > tMax || gateGone(gate, look)) continue;
      out.push({
        id: `lp${gate.key}`,
        x: laneX(road, gate.lane),
        rest: (laneSpan(road, gate.lane, true)[0] + laneSpan(road, gate.lane, true)[1]) / 2,
        y: 1.2,
        z: zOf(look, at),
        cls: `ci ${gate.ci.state}`,
        act: `code:${gate.lane}${gate.ci.state === "ask" ? ":ask" : ""}`,
        keep: true,
        // Over another word, it steps up, a hairline down to its bar.
        alts: GATE_ALTS,
        leadFrom: [laneX(road, gate.lane), 1.05, zOf(look, at)],
        html: `<b>${esc(gate.ci.head)}</b><span>${esc(gate.ci.sub)}</span>`,
      });
      continue;
    }
    if (gate.ended) {
      // A run that ended, its result not opened yet: how it ended, over its name; it opens.
      const at = gateAt(gate, look);
      if (at > tMax) continue;
      out.push({
        id: `lp${gate.key}`,
        x: laneX(road, gate.lane),
        rest: (laneSpan(road, gate.lane, true)[0] + laneSpan(road, gate.lane, true)[1]) / 2,
        y: 1.2,
        z: zOf(look, at),
        cls: `gt run done${gate.ended === "failed" ? " failed" : ""}${look.hotGate === `lap:${gate.lap}` ? " hot" : ""}`,
        act: `lap:${gate.lap}`,
        keep: true,
        html: `<b>${esc(resultLabel(gate.ended))}</b>${esc(gate.name)}`,
      });
      continue;
    }
    if (gate.at > tMax || (!gate.running && gate.at < look.now)) continue;
    out.push({
      id: `lp${gate.key}`,
      x: laneX(road, gate.lane),
      rest: (laneSpan(road, gate.lane, true)[0] + laneSpan(road, gate.lane, true)[1]) / 2,
      y: 1.2,
      z: zOf(look, gate.at),
      cls: `gt${gate.running ? " run" : ""}${gate.waits ? ` waits ${gate.waits}` : ""}${look.hotGate === `lap:${gate.lap}` ? " hot" : ""}`,
      act: `fly:lap:${gate.lap}`,
      html: gate.running ? `<b>${esc(gate.says ?? t("overview.road.lapRunning"))}</b>${esc(gate.name)}` : `<span class="tm">${clock(gate.at)}</span>${esc(gate.name)}`,
    });
  }
  // A gantry's words at its left end: a coming one's sit on its bar; those at now end it, off the
  // road's left edge, as a sign: the name over what it is at.
  for (const { g, z: zz, top, X, arm, more } of gantries(road, look, H).map(standing)) {
    if ((g.kind === "next" && g.at > tMax) || more < 0) continue;
    const hot = look.hotGate === `lap:${g.lap}` ? " hot" : "";
    const notch = g.failed && g.kind !== "fail" ? `<i class="nt"></i>` : "";
    const where = `<span class="fd">${esc(g.where)}</span>`;
    if (g.kind === "next") {
      out.push({ id: `gy${g.key}`, x: -X - 0.05, y: top + 0.1, z: zz, ax: 0, ay: -100, cls: `gy${hot}`, act: `fly:lap:${g.lap}`, html: `${notch}<span class="tm">${clock(g.at)}</span><span class="nm">${esc(g.name)}</span>${where}` });
      continue;
    }
    const state =
      g.kind === "wait"
        ? `<b>${esc(t(g.asks ? "overview.road.asking" : "overview.road.permission"))}</b>${g.tool ? `<span class="tool">${esc(g.tool)}</span>` : ""}<span class="tm">${length(g.at)}</span>${where}`
        : g.kind === "fail" || g.kind === "done"
          ? `<b>${esc(g.kind === "done" && g.ended ? resultLabel(g.ended) : t("laps.result.failed"))}</b><span class="tm">${clock(g.at)}</span>${more > 0 ? `<span class="fd">${esc(t("overview.road.more", { count: more }))}</span>` : ""}`
          : `${notch}<span class="tm">${length(g.at)}</span>${where}`;
    out.push({
      id: `gy${g.key}`,
      x: -arm - 0.06,
      y: top,
      z: zz,
      ax: -100,
      ay: -50,
      cls: `gy at ${g.kind}${g.kind === "wait" ? ` ${g.agent}` : ""}${hot}`,
      act: `lap:${g.lap}`,
      // A sign at now stands still on the road, kept clear of the panels and the page's edge.
      // Where the tower covers its place it stands under now's word.
      keep: true,
      fixed: true,
      under: "now",
      html: `<span class="l1">${esc(g.name)}</span><span class="l2">${state}</span>`,
    });
  }
  for (const arch of road.arches) {
    if (arch.at > tMax || arch.at < look.now) continue;
    const cards = arch.cards ? `<span class="ct">${esc(t("board.cardCount", { count: arch.cards }))}</span>` : "";
    const side = (AGENT_PARTS[arch.agent] ?? AGENT_PARTS.claude).light.arch.side;
    out.push({
      id: `rf${arch.agent}`,
      ...(aside ? { x: side * (H + 0.4), y: archHeight(arch.agent), ax: side > 0 ? 0 : -100, ay: -50 } : { x: 0, y: archHeight(arch.agent) + 0.16 }),
      z: zOf(look, arch.at),
      cls: `rf ${arch.agent}${look.hotGate === `refill:${arch.agent}` ? " hot" : ""}`,
      act: `fly:refill:${arch.agent}`,
      html: `<b>${esc(t(AGENT_PARTS[arch.agent].words.refill))}</b><span class="tm">${clock(arch.at)}</span>${cards}`,
    });
  }
  // A meeting's words at its start, right of the road's middle (at its end while it is under way):
  // its clock, or how soon or that it is on, its name and its service; near or under way, a "Katıl"
  // that the core opens (`join:`).
  for (const meet of road.meetings ?? []) {
    if (meet.at > tMax || meet.end < look.now) continue;
    const on = meet.at <= look.now;
    const near = on || meet.at - look.now <= MEET_NEAR;
    const head = on
      ? `<b>${esc(t("overview.meeting.on"))}</b>`
      : near
        ? `<b>${esc(t("overview.ahead.in", { time: words.length((meet.at - look.now) * 60_000) }))}</b>`
        : `<span class="tm">${clock(meet.at)}</span>`;
    const tail = on ? `<span class="sv">${esc(t("overview.meeting.left", { time: words.length((meet.end - look.now) * 60_000) }))}</span>` : `<span class="sv">${esc(meet.service)}</span>`;
    const join = near ? `<span class="jn" data-act="join:${esc(meet.id)}">${esc(t("overview.meeting.join"))}</span>` : "";
    out.push({
      id: `mt${meet.key}`,
      x: H * 0.42,
      y: 0.3,
      z: zOf(look, on ? Math.min(meet.end, look.now + 6) : meet.at),
      cls: `mt${near ? " near" : ""}${look.hotGate === meet.key ? " hot" : ""}`,
      act: `fly:${meet.key}`,
      keep: true,
      html: `${head}<span class="nm">${esc(meet.title || t("overview.meeting.untitled"))}</span>${tail}${join}`,
    });
  }
  for (const dry of road.dries) {
    if (dry.at > tMax || dry.at < look.now) continue;
    out.push({ id: `dry${dry.agent}`, x: H + 0.3, y: 0, z: zOf(look, dry.at), ax: 0, ay: -50, cls: "dry", keep: true, html: `<b>${esc(t(AGENT_PARTS[dry.agent].words.dry))}</b><span class="tm">${clock(dry.at)}</span>` });
  }
  const held = look.held;
  if (held && held.lane >= 0) {
    const x = laneX(road, held.lane);
    out.push({ id: "padnow", x, y: 0, z: -1.25, ay: -50, cls: `pad${held.target === "now" ? " on" : ""}`, keep: true, html: esc(t("overview.road.giveNow")) });
    if (held.refill !== null && held.refill <= tMax) {
      out.push({
        id: "padref",
        x,
        y: 0,
        z: zOf(look, held.refill) + 0.45,
        ay: -50,
        cls: `pad${held.target === "refill" ? " on" : ""}`,
        keep: true,
        html: esc(t("overview.road.giveAtRefill", { time: words.clock(moment(held.refill)) })),
      });
    }
  }
  return out;
}

/* ---------- the pointer ---------- */

/** The lane under a point of the road's plane, as wide as it stands this frame, or -1 (a lane that
 * is shrinking out is none). */
export function laneAt(road: Road, at: { x: number; z: number } | null): number {
  if (!at) return -1;
  for (let i = 0; i < road.lanes.length; i++) {
    const [x0, x1] = laneSpan(road, i);
    if (at.x >= x0 && at.x < x1) return i;
  }
  return -1;
}

/** Where an agent's light has its head, in the world: where it stands across its lane this frame
 * (its sub-lane's middle), else its lane's middle. */
export function headAt(road: Road, lane: number, key: string): [number, number, number] {
  return [shown.get(key)?.x ?? laneX(road, lane), 0.13, HEAD];
}

/** How near a light's head a point must be to be over it, in CSS pixels: at most `HEAD_HIT`, and in
 * a lane split into sub-lanes a little under half the way to the light beside it (a click between
 * two is the lane's), never under `HEAD_LEAST`. And how far across a waiting light's column, the
 * same way. */
const HEAD_HIT = 14;
const HEAD_LEAST = 7;
const COLUMN_HIT = 18;
const COLUMN_LEAST = 6;

/** How wide a session's sub-lane is on the canvas at its light's head, in CSS pixels (none: wide). */
function roomOf(scene: Scene, path: string, key: string): number {
  const sub = subOf(path, key);
  const a = sub && scene.project(sub.x0, 0.13, HEAD);
  const b = sub && scene.project(sub.x1, 0.13, HEAD);
  return a && b ? Math.abs(b[0] - a[0]) : Infinity;
}

/** What a point of the canvas (CSS pixels) is over: an agent's light, at work, idle or waiting, by
 * its head (the nearest), or a waiting one's column (`agent:lane:j`); a lane (`lane:i`), or nothing. */
export function hit(scene: Scene, road: Road, x: number, y: number): string | null {
  let near: string | null = null;
  let best = Infinity;
  for (let i = 0; i < road.lanes.length; i++) {
    const lane = road.lanes[i];
    for (let j = 0; j < lane.agents.length; j++) {
      const key = lane.agents[j].key;
      const at = scene.project(...headAt(road, i, key));
      const d = at ? Math.hypot(x - at[0], y - at[1]) : Infinity;
      const reach = Math.min(HEAD_HIT, Math.max(HEAD_LEAST, roomOf(scene, lane.path, key) * 0.45));
      if (d < reach && d < best) {
        best = d;
        near = `agent:${i}:${j}`;
      }
    }
  }
  if (near) return near;
  let column = Infinity;
  for (let i = 0; i < road.lanes.length; i++) {
    const lane = road.lanes[i];
    for (let j = 0; j < lane.agents.length; j++) {
      const a = lane.agents[j];
      if (!isWait(a.state)) continue;
      const [ax] = headAt(road, i, a.key);
      const base = scene.project(ax, 0.13, HEAD);
      const top = scene.project(ax, a.state === "finished" ? 1.3 : 2.6, HEAD);
      if (!base || !top) continue;
      const reach = Math.min(COLUMN_HIT, Math.max(COLUMN_LEAST, roomOf(scene, lane.path, a.key) * 0.42));
      const d = Math.abs(x - base[0]);
      if (d < reach && d < column && y < base[1] + 16 && y > top[1] - 10) {
        column = d;
        near = `agent:${i}:${j}`;
      }
    }
  }
  if (near) return near;
  const i = laneAt(road, scene.pick(x, y));
  return i >= 0 ? `lane:${i}` : null;
}

/** Where on its lane a card held at `at` (the road's plane) goes: now's pad near now, the refill's
 * nearer its arch. */
export function dropTarget(look: Look, at: { z: number }, refill: number | null): "now" | "refill" {
  if (refill === null) return "now";
  const zr = zOf(look, refill) + 0.45;
  return zr < -FAR || at.z > zr / 2 ? "now" : "refill";
}
