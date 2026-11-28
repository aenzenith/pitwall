// The road's lanes across (K1 · Alt şeritler): how wide each lane is and where its sub-lanes stand,
// one for each of its sessions. A lane holding several sessions widens and splits into thin
// sub-lanes, one each, left to right as its project's tabs stand (lib/night/tabOrder): a session in
// one of Pitwall's tabs takes its tab's place, the others come after, in the order they came, and
// keep it whatever their state. A lane's sub-lanes stand by how many there are alone: a tab dragged
// into another place moves none of them (their lines stay where they are), only the sessions' lights,
// each gliding from the sub-lane it stood in to its new one. The other lanes give it room, never below a least width; with few lanes the
// road widens instead, up to its own width. A lane that comes grows in from nothing, one that goes
// shrinks out where it stood, and so does a sub-lane. A lane the project list moves slides from where
// it stood to its new place, past the others. Everything that changes moves together on one curve
// (`EASE`) from where it stands to where it goes, kept in the render loop: the road's surface and its
// edges, the lights, their words, the lanes' names, the pointer's hits and a card's drop all read
// these places each frame, so nothing jumps. Where each will stand once there (`rx0`, `rx`) is kept
// beside: the road's words are weighed against each other there, so none steps aside for a neighbour
// only on its way. With Reduce Motion the new places come at once.

import type { Road, RoadLane } from "./paint";

/** A lane's width with few lanes; with many the road keeps its width and the lanes narrow. */
export const LANE_WIDTH = 1.55;
export const ROAD_WIDTH = LANE_WIDTH * 7;

export function laneWidth(lanes: number): number {
  return Math.min(LANE_WIDTH, ROAD_WIDTH / Math.max(1, lanes));
}

/** How much wider a lane is for each session past its first, and at most (in its own widths). */
const CROWD_STEP = 0.4;
const CROWD_MOST = 3.4;
/** The share of its own width a lane keeps at least beside a crowded one: its name still shows. */
const LEAST = 0.72;
/** How long the lanes take to move into their new places (ms). */
export const SHIFT = 850;
/** Ease-out on a sine: quick to start, settling gently, and the gentlest such curve (no frame moves
 * the lanes far). */
const EASE = (k: number): number => Math.sin((Math.min(1, Math.max(0, k)) * Math.PI) / 2);
/** How long a session's place in its lane's order stays its own once it left the road (ms): opened
 * again meanwhile, it comes back where it was. */
const KEPT = 30 * 60_000;

/** A value on its way: where it set out from, where it goes, where it stands this frame. */
type Eased = { from: number; to: number; now: number };

const eased = (now: number): Eased => ({ from: now, to: now, now });
const unit = (x: number): number => Math.min(1, Math.max(0, x));

/** A session's sub-lane this frame: its edges across the road, how much of it is there, and its
 * middle once the lanes stand in their places (`rx`). Its edges are its sub-lane's width about the
 * session's light: on a reorder they glide with the light from one sub-lane to the next, which stay. */
export type SubLane = { key: string; x0: number; x1: number; show: number; rx: number };

/** A lane this frame: its project (`lane`, the last the road had of it), its place in the road's
 * lanes (`index`; -1 for one that left and is shrinking out), its edges, its edges once the lanes
 * stand in their places (`rx0`, `rx1`), how much of it is there and its sub-lanes, in their order. */
export type LaneSlot = {
  path: string;
  lane: RoadLane;
  index: number;
  x0: number;
  x1: number;
  rx0: number;
  rx1: number;
  show: number;
  subs: readonly SubLane[];
};

/** A sub-lane of a lane, whoever holds it: its edges this frame and, on their way, its left edge from
 * the lane's sub-lanes' own (`o`), its width and how much of it is there. `key`: the session in it;
 * `live`: that session is on the road (else it closes where it stands); `fresh`: new this frame. A
 * reorder hands the sub-lanes to other sessions and moves none of them. */
type Column = { key: string; x0: number; x1: number; w: Eased; p: Eased; o: Eased; live: boolean; fresh: boolean };
/** A session in its lane: `tab`, its place in its project's tabs (-1: in none); `col`, the sub-lane it
 * holds; `c`, its light's middle from the lane's sub-lanes' left edge, on its way (a reorder glides it
 * to its new sub-lane's middle; else it keeps to its own). */
type SubState = SubLane & { rank: number; tab: number; col: Column; c: Eased };
/** `cols`: its sub-lanes left to right, those closing too; `subs`: their sessions, in that order. `l`:
 * its left edge on its way (a lane moved in the list slides across); `fresh`: new this frame. */
type SlotState = Omit<LaneSlot, "subs"> & { subs: SubState[]; cols: Column[]; w: Eased; p: Eased; l: Eased; fresh: boolean };

let slots: SlotState[] = [];
const byPath = new Map<string, SlotState>();
const bySub = new Map<string, SubState>();
/** Each session's place in the order, and when it left the road (null while on it). */
const ranks = new Map<string, { rank: number; left: number | null }>();
let ranked = 0;
/** When the lanes set out for their places (the page's clock), and whether they are on their way. */
let t0 = -Infinity;
let shifting = false;
let arranged = false;
/** Half the road's width on its way: its edges ease as lanes come, go and widen. */
const half = eased(LANE_WIDTH / 2);

const subId = (path: string, key: string): string => `${path}\n${key}`;
/** The lanes' edges this frame, sorted (kept to spare a new array a frame), and how near the road's
 * own edge one may lie and still be drawn as a line of its own. */
const seams: number[] = [];
const SEAM_CLEAR = 0.02;

/** What the road's surface draws of the lanes (lib/night/scene): its edges, the lines between the
 * lanes and between a lane's sub-lanes (each with how strongly it shows), each lane's pool's middle
 * and width. `shifting`: the lanes are on their way. */
export const ground = {
  left: -LANE_WIDTH / 2,
  right: LANE_WIDTH / 2,
  edges: new Float32Array(32),
  edgeCount: 0,
  divs: new Float32Array(64),
  divCount: 0,
  poolAt: new Float32Array(16),
  pools: 0,
  shifting: false,
};

/** A lane's width in its own widths: one more session, a little wider, up to `CROWD_MOST`. */
function weight(sessions: number): number {
  return sessions <= 1 ? 1 : Math.min(CROWD_MOST, 1 + CROWD_STEP * (sessions - 1));
}

/** The widths wanted, held to `room` when they don't fit: each scaled alike, none below its least. */
function share(want: readonly number[], least: readonly number[], room: number): number[] {
  if (want.reduce((a, b) => a + b, 0) <= room) return [...want];
  const fixed = want.map(() => false);
  for (let pass = 0; pass <= want.length; pass++) {
    let free = room;
    let rest = 0;
    want.forEach((w, i) => {
      if (fixed[i]) free -= least[i];
      else rest += w;
    });
    const k = rest > 0 ? Math.max(0, free) / rest : 0;
    let more = false;
    want.forEach((w, i) => {
      if (!fixed[i] && w * k < least[i]) {
        fixed[i] = true;
        more = true;
      }
    });
    if (!more) return want.map((w, i) => (fixed[i] ? least[i] : w * k));
  }
  return [...least];
}

/** A lane's sessions in their order across: those in its project's tabs by their tabs' places, then
 * the others as they came. */
function subOrder(a: SubState, b: SubState): number {
  if (a.tab >= 0 && b.tab >= 0) return a.tab - b.tab;
  if (a.tab >= 0 || b.tab >= 0) return a.tab >= 0 ? -1 : 1;
  return a.rank - b.rank;
}

/**
 * The lanes and their sub-lanes for this frame of `road` (`clock`: the page's clock, ms): those that
 * change set out for their new places together, and every place is where it stands on the way.
 * `snap` (Reduce Motion): straight to them. The first road with lanes is shown as it is.
 */
export function arrange(road: Road, clock: number, snap: boolean): readonly LaneSlot[] {
  const at = snap || (!arranged && road.lanes.length > 0);
  if (road.lanes.length) arranged = true;

  // Each session's place in the order: the oldest at work or waiting first, then as they come.
  const live = new Set<string>();
  const fresh: Array<{ key: string; since: number }> = [];
  for (const lane of road.lanes) {
    for (const agent of lane.agents) {
      live.add(agent.key);
      const rank = ranks.get(agent.key);
      if (rank) rank.left = null;
      else fresh.push({ key: agent.key, since: agent.since ?? Infinity });
    }
  }
  fresh.sort((a, b) => (a.since === b.since ? (a.key < b.key ? -1 : 1) : a.since - b.since));
  for (const each of fresh) ranks.set(each.key, { rank: ++ranked, left: null });
  for (const [key, rank] of ranks) {
    if (live.has(key)) continue;
    if (rank.left === null) rank.left = clock;
    else if (clock - rank.left > KEPT) ranks.delete(key);
  }

  // The road's lanes in its order, and those that left where they stood, after the one before them.
  const next: SlotState[] = [];
  const kept = new Set<string>();
  road.lanes.forEach((lane, index) => {
    let slot = byPath.get(lane.path);
    if (!slot) {
      slot = { path: lane.path, lane, index, x0: 0, x1: 0, rx0: 0, rx1: 0, show: 0, subs: [], cols: [], w: eased(0), p: eased(0), l: eased(0), fresh: true };
      byPath.set(lane.path, slot);
    }
    slot.lane = lane;
    slot.index = index;
    next.push(slot);
    kept.add(lane.path);
  });
  let before: string | null = null;
  for (const slot of slots) {
    if (!kept.has(slot.path)) {
      slot.index = -1;
      const after = before;
      next.splice(after === null ? 0 : next.findIndex((each) => each.path === after) + 1, 0, slot);
    }
    before = slot.path;
  }
  // A lane new this frame grows in from the seam it opens at, as the lanes stand now: after the one
  // before it in the new order, else before the one after it.
  next.forEach((slot, i) => {
    if (!slot.fresh) return;
    slot.fresh = false;
    const prev = next[i - 1];
    const after = next.slice(i + 1).find((each) => !each.fresh);
    const at = prev ? prev.l.now + Math.max(0, prev.w.now) : after ? after.l.now : 0;
    slot.l = eased(at);
  });

  // Each lane's sessions, in their order: those in its project's tabs as the tabs stand, then the
  // others as they came. The sub-lanes stay where they stand and the sessions that keep one take
  // them in that order, left to right: a reorder moves only the lights. One that left stays a while
  // where it stood, closing; one new opens a sub-lane of its own after the one before it, growing in
  // from the seam it opens at.
  for (const slot of next) {
    const keys = slot.index >= 0 ? slot.lane.agents.map((agent) => agent.key) : [];
    const tabs = new Map((slot.index >= 0 ? slot.lane.tabs : []).map((key, i) => [key, i]));
    const on = new Set(keys);
    for (const col of slot.cols) col.live = on.has(col.key);
    const order: SubState[] = [];
    for (const key of on) {
      let sub = bySub.get(subId(slot.path, key));
      if (!sub) {
        const col: Column = { key, x0: 0, x1: 0, w: eased(0), p: eased(0), o: eased(0), live: true, fresh: true };
        sub = { key, x0: 0, x1: 0, show: 0, rx: 0, rank: ranks.get(key)?.rank ?? 0, tab: -1, col, c: eased(0) };
        bySub.set(subId(slot.path, key), sub);
      }
      sub.tab = tabs.get(key) ?? -1;
      order.push(sub);
    }
    order.sort(subOrder);
    const held = slot.cols.filter((col) => col.live);
    order
      .filter((sub) => !sub.col.fresh)
      .forEach((sub, i) => {
        held[i].key = sub.key;
        sub.col = held[i];
      });
    order.forEach((sub, i) => {
      if (!sub.col.fresh) return;
      const prev = order[i - 1];
      slot.cols.splice(prev ? slot.cols.indexOf(prev.col) + 1 : 0, 0, sub.col);
    });
    slot.cols.forEach((col, i) => {
      if (!col.fresh) return;
      col.fresh = false;
      const prev = slot.cols[i - 1];
      col.o = eased(prev ? prev.o.now + Math.max(0, prev.w.now) : 0);
      const sub = bySub.get(subId(slot.path, col.key));
      if (sub) sub.c = eased(col.o.now);
    });
    slot.subs = slot.cols.map((col) => bySub.get(subId(slot.path, col.key))).filter((sub): sub is SubState => !!sub);
  }

  // Where each goes: the lanes' widths, then their sessions' shares of them.
  const base = laneWidth(road.lanes.length);
  const want = next.map((slot) => (slot.index < 0 ? 0 : base * weight(slot.lane.agents.length)));
  const widths = share(
    want,
    next.map((slot) => (slot.index < 0 ? 0 : base * LEAST)),
    ROAD_WIDTH,
  );
  // Side by side about the road's middle, in the new order.
  const sum = widths.reduce((a, b) => a + b, 0);
  const aims: Array<[Eased, number]> = [[half, Math.max(sum, LANE_WIDTH) / 2]];
  let left = -sum / 2;
  next.forEach((slot, i) => {
    aims.push([slot.l, left], [slot.w, widths[i]], [slot.p, slot.index < 0 ? 0 : 1]);
    left += widths[i];
    // The sub-lanes share it alike, by how many there are; each session's light goes to its own's middle.
    const count = slot.cols.filter((col) => col.live).length;
    let off = 0;
    for (const col of slot.cols) {
      const sw = col.live ? widths[i] / count : 0;
      aims.push([col.w, sw], [col.p, col.live ? 1 : 0], [col.o, off]);
      const sub = bySub.get(subId(slot.path, col.key));
      if (sub) aims.push([sub.c, off + sw / 2]);
      off += sw;
    }
  });
  const moved = aims.some(([value, to]) => Math.abs(value.to - to) > 1e-6);
  if (moved || at) {
    for (const [value, to] of aims) {
      value.from = at ? to : value.now;
      value.to = to;
    }
    if (moved) t0 = clock;
  }
  const k = at ? 1 : (clock - t0) / SHIFT;
  const e = EASE(k);
  for (const [value] of aims) value.now = value.from + (value.to - value.from) * e;
  shifting = k < 1;
  if (!shifting) {
    // On their places: what left is gone.
    for (const slot of next) {
      slot.cols = slot.cols.filter((col) => {
        if (col.live) return true;
        bySub.delete(subId(slot.path, col.key));
        return false;
      });
      slot.subs = slot.subs.filter((sub) => sub.col.live);
    }
    for (let i = next.length - 1; i >= 0; i--) {
      if (next[i].index >= 0) continue;
      byPath.delete(next[i].path);
      next.splice(i, 1);
    }
  }
  slots = next;

  // The places, each lane from its left edge on its way; a lane's sub-lanes in its middle (they fill
  // it but while its first comes or its last goes). And the same once all stand in their places.
  for (const slot of slots) {
    const w = Math.max(0, slot.w.now);
    slot.x0 = slot.l.now;
    slot.x1 = slot.l.now + w;
    slot.show = unit(slot.p.now);
    slot.rx0 = slot.l.to;
    slot.rx1 = slot.l.to + Math.max(0, slot.w.to);
    const inner = slot.cols.reduce((sum, col) => sum + Math.max(0, col.w.now), 0);
    const rest = slot.cols.reduce((sum, col) => sum + Math.max(0, col.w.to), 0);
    const sx = slot.x0 + Math.max(0, (w - inner) / 2);
    let rx = slot.rx0 + Math.max(0, (slot.rx1 - slot.rx0 - rest) / 2);
    for (const col of slot.cols) {
      const sw = Math.max(0, col.w.now);
      col.x0 = sx + col.o.now;
      col.x1 = col.x0 + sw;
      // Its session: its sub-lane's width about its light, wherever the light is on its way.
      const sub = bySub.get(subId(slot.path, col.key));
      if (sub) {
        sub.x0 = sx + sub.c.now - sw / 2;
        sub.x1 = sub.x0 + sw;
        sub.show = unit(col.p.now);
        sub.rx = rx + Math.max(0, col.w.to) / 2;
      }
      rx += Math.max(0, col.w.to);
    }
  }

  // With no lane the road is still drawn one lane wide. The lines between the lanes are every lane's
  // edges but the road's own: a lane sliding past another takes its lines along.
  ground.left = -half.now;
  ground.right = half.now;
  seams.length = 0;
  for (const slot of slots) seams.push(slot.x0, slot.x1);
  seams.sort((a, b) => a - b);
  let edges = 0;
  let last = -Infinity;
  for (const x of seams) {
    if (edges >= 32) break;
    if (x - last < 1e-3 || x - ground.left < SEAM_CLEAR || ground.right - x < SEAM_CLEAR) continue;
    ground.edges[edges++] = x;
    last = x;
  }
  let divs = 0;
  slots.forEach((slot, i) => {
    for (let j = 0; j + 1 < slot.cols.length && divs < 32; j++) {
      const a = slot.cols[j];
      const b = slot.cols[j + 1];
      // A line comes in as the sub-lane beside it opens, and goes as it closes; a reorder moves none.
      ground.divs[divs * 2] = (a.x1 + b.x0) / 2;
      ground.divs[divs * 2 + 1] = unit(Math.min(a.x1 - a.x0, b.x1 - b.x0) / 0.2);
      divs++;
    }
    if (i < 8) {
      ground.poolAt[i * 2] = (slot.x0 + slot.x1) / 2;
      ground.poolAt[i * 2 + 1] = Math.max(1, (slot.x1 - slot.x0) / LANE_WIDTH);
    }
  });
  ground.edgeCount = edges;
  ground.divCount = divs;
  ground.pools = Math.min(8, slots.length);
  ground.shifting = shifting;
  return slots;
}

/** The lanes as the last frame placed them, those shrinking out too. */
export function placed(): readonly LaneSlot[] {
  return slots;
}

/** A lane of the road as the last frame placed it, by its project's path. */
export function slotOf(path: string): LaneSlot | undefined {
  return byPath.get(path);
}

/** A session's sub-lane as the last frame placed it. */
export function subOf(path: string, key: string): SubLane | undefined {
  return bySub.get(subId(path, key));
}

/** A lane's edges across this frame, by its place in `road` (`rest`: once the lanes stand in their
 * places); before it was placed, where an even road would have it. */
export function laneSpan(road: Road, index: number, rest = false): [number, number] {
  const lane = road.lanes[index];
  const slot = lane ? byPath.get(lane.path) : undefined;
  if (slot) return rest ? [slot.rx0, slot.rx1] : [slot.x0, slot.x1];
  const w = laneWidth(road.lanes.length);
  const x0 = index * w - (road.lanes.length * w) / 2;
  return [x0, x0 + w];
}
