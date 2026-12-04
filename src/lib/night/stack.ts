// The Overview's lane stack (C2·1 "Yalnız yol"): a lane's six jobs as icons drawn on the asphalt
// in small points of light under its name, stretched along the road so each looks square and
// upright from the camera, never mirrored by the wet road (a reflection doubles their strokes). As
// a lane's stack comes, a bead runs down from its name and each icon lights as the bead reaches it,
// leaving a tail that fades behind it down to the road's foot; at rest no trail shows, only, while a
// row is pointed at or the keys are on it, the way from the name down to that icon. The page
// (window/overview/OverviewView) picks the lane, holds the rows' buttons over the icons and their
// upright chip; the painter (lib/night/paint) draws them here with the road, each frame.

import type { Rect } from "./labels";
import { laneSpan } from "./layout";
import type { Look, Palette, Road } from "./paint";
import type { Scene } from "./scene";

type RGB = readonly [number, number, number];

/** A point of an icon's strokes on its 24-unit box; `dot`, a stroke too short to draw (a lamp). */
export type GlyphPoint = { u: number; v: number; dot: boolean };

/** A row as it stands this frame, in the canvas's CSS pixels: its icon's middle, half its size, the
 * lane's width across there, and whether it is the row pointed at. */
export type StackMark = { k: number; x: number; y: number; half: number; lane: number; hot: boolean };

/** Where a lane's rows stand: the lane's middle on the road, its name's point on the canvas, the
 * room's foot under it, and each row's screen y, road z, the lane's middle on screen there and the
 * screen pixels of a world unit across (`ppu`). */
export type StackRows = {
  cx: number;
  nx: number;
  ny: number;
  foot: number;
  rows: Array<{ y: number; z: number; x: number; ppu: number }>;
};

/** Where on the road the lanes' names stand (lib/night/paint: `labelItems`), and half a name's
 * height on the canvas (CSS pixels). */
const NAME_Z = 1.15;
const NAME_HALF = 10.5;
/** The first row's middle under the name, and the last's over the room's foot (CSS pixels). */
const TOP = 22;
const FOOT = 16;
/** How far apart the first row and the last stand at least (less: no stack on that lane) and at
 * most (a tall room keeps its rows near the name), in CSS pixels. */
const LEAST = 140;
const MOST = 250;
/** How far across from the name's middle the rows' room is looked for (an icon and a margin). */
const COLUMN = 14;
/** The rows' gaps grow a little towards the camera, as the lane does. */
const GROW = 0.14;
const ROWS = 6;
/** The projects folder's lane has four rows, standing where a project's first four do. */
const ROOT_ROWS = 4;
/** The bead's run down from the name, and a row's lighting as it is reached (ms). */
const RUN = 520;
const IGNITE = 140;
/** How bright the row pointed at is drawn (its icon's points' share). */
const HOT = 1.35;
/** How far over the road's foot the trail fades out (CSS pixels). */
const EDGE = 56;
/** A stack leaving fades out this fast, and a press's ring goes out this long (ms). */
const OUT = 180;
const RIPPLE = 560;

/** The stacks' own marks on the road: a cool white at night, the lamps' warm white at dusk, lifted
 * a little there, whose mid-tone road takes a faint line less well than the night's. */
const INK_NIGHT: RGB = [0.86, 0.91, 1];
const INK_DUSK: RGB = [1, 0.92, 0.8];

/** What the page tells the painter, and what the painter tells it back (`marks`, `shown`). Kept out of
 * Vue: it is read and written every frame. */
export const stack = {
  /** The lane whose stack shows (by path), or null. */
  path: null as string | null,
  /** Its rows' icons, top to bottom. */
  icons: [] as string[],
  /** The row pointed at or the keys are on (its menu open), or -1. */
  hot: -1,
  /** The pointer is on the lane, the keys are in its stack or its menu is open: its icons brighter. */
  pointed: false,
  /** Where on the canvas the rows never go: the page's panels, its edges and its hint. */
  hard: [] as Rect[],
  /** Where the road seen ends on the canvas: the page's foot, or the terminal panel's top over it. */
  foot: Infinity,
  /** The rows drawn this frame, and the lane they are drawn for while it shows (null as it fades
   * out). */
  marks: [] as StackMark[],
  shown: null as string | null,
};

/** Each icon's points, by its name (sampled by the page from the app's own icons). */
const glyphs = new Map<string, GlyphPoint[]>();

export function setGlyph(name: string, points: GlyphPoint[]): void {
  glyphs.set(name, points);
}

export function hasGlyph(name: string): boolean {
  return glyphs.has(name);
}

/** The painter's own: the lane last drawn and when it came or went, what it drew (for its fade
 * out) and the rings a press sent out. */
const own = {
  last: null as string | null,
  t0: 0,
  tOff: 0,
  drawn: null as { path: string; icons: string[] } | null,
  ripples: [] as Array<{ z: number; t: number }>,
};

const clamp = (x: number, a: number, b: number): number => Math.max(a, Math.min(b, x));

/** How low on the canvas the rows of the name at `nx`, `ny` may go: the top of the first of `rects`
 * under the name across its column; -Infinity when one lies over the name itself. */
function footOf(rects: readonly Rect[], nx: number, ny: number, h: number): number {
  let foot = h;
  for (const r of rects) {
    if (r.right < nx - COLUMN || r.left > nx + COLUMN || r.bottom <= ny - NAME_HALF) continue;
    if (r.top <= ny + NAME_HALF) return -Infinity;
    foot = Math.min(foot, r.top);
  }
  return foot;
}

/**
 * Where lane `i`'s six rows stand this frame: from `TOP` under its name down to `FOOT` over the
 * room's foot (the first obstacle under the name), a little wider apart towards the camera. Null
 * where the name is under a panel or the room under it is too short. With the camera neither turned nor rolled, a screen row is a road row: one z per y.
 */
export function rowsFor(scene: Scene, road: Road, i: number, hard: readonly Rect[]): StackRows | null {
  if (i < 0 || i >= road.lanes.length) return null;
  const [x0, x1] = laneSpan(road, i);
  const cx = (x0 + x1) / 2;
  const name = scene.project(cx, 0, NAME_Z);
  if (!name) return null;
  const [nx, ny] = name;
  const foot = footOf(hard, nx, ny, scene.h);
  const y0 = ny + NAME_HALF + TOP;
  if (foot === -Infinity || foot - FOOT - y0 < LEAST) return null;
  const y1 = Math.min(foot - FOOT, y0 + MOST);
  const gaps = Array.from({ length: ROWS - 1 }, (_, k) => 1 + GROW * k);
  const total = gaps.reduce((a, g) => a + g, 0);
  const rows: StackRows["rows"] = [];
  const count = road.lanes[i].root ? ROOT_ROWS : ROWS;
  let y = y0;
  for (let k = 0; k < count; k++) {
    const at = scene.pick(nx, y);
    if (!at) return null;
    const p = scene.project(cx, 0, at.z);
    const a = scene.project(cx - 0.5, 0, at.z);
    const c = scene.project(cx + 0.5, 0, at.z);
    if (!p || !a || !c) return null;
    rows.push({ y, z: at.z, x: p[0], ppu: Math.abs(c[0] - a[0]) });
    if (k < count - 1) y += ((y1 - y0) * gaps[k]) / total;
  }
  return { cx, nx, ny, foot, rows };
}

/** A press on row `k`: a small ring goes out across the asphalt from its icon. */
export function ripple(k: number, at: number): void {
  const z = zOf.get(k);
  if (z !== undefined) own.ripples.push({ z, t: at });
}

/** The rows' road z this frame, by row: where a press's ring starts. */
const zOf = new Map<number, number>();

/**
 * The shown lane's stack, drawn with the road after the wet road's mirror is cut (its icons, trail
 * and bead are never mirrored: a reflection doubled each icon's strokes), with the lamp's faint glow
 * under the row pointed at and the rings a press sent out.
 */
export function paintStack(scene: Scene, road: Road, look: Look, pal: Palette): void {
  const now = look.clock;
  const still = look.still;
  const path = stack.path;
  if (path !== own.last) {
    if (path) own.t0 = now;
    else own.tOff = now;
    own.last = path;
  }
  if (path) own.drawn = { path, icons: stack.icons };
  const out = path ? 1 : still ? 0 : clamp(1 - (now - own.tOff) / OUT, 0, 1);
  if (out <= 0) own.drawn = null;
  const drawn = own.drawn;
  stack.marks = [];
  stack.shown = null;
  zOf.clear();
  const i = drawn ? road.lanes.findIndex((lane) => lane.path === drawn.path) : -1;
  const P = i >= 0 ? rowsFor(scene, road, i, stack.hard) : null;
  if (!P || !drawn) {
    own.ripples = [];
    return;
  }
  stack.shown = path;
  const ink = pal.day ? INK_DUSK : INK_NIGHT;
  const lift = pal.day ? 1.6 : 1;
  const hotRow = path ? stack.hot : -1;
  const pointed = !!path && stack.pointed;
  const rows = P.rows;
  const [lx0, lx1] = laneSpan(road, i);

  // The road under the stack quiet (today's trails behind now), the more the nearer it is shown.
  scene.hush(P.cx - 0.34, P.cx + 0.34, rows[0].z - 0.3, rows[rows.length - 1].z + 0.35, 0.2 + 0.8 * (1 - out));

  // The trail's reach: from just under the name down to where the road seen ends (the page's foot,
  // the terminal panel's top), behind the glass panels too (it shows through them faintly).
  const yTop = P.ny + NAME_HALF + 4;
  const yFoot = Math.min(scene.h, stack.foot) - 2;
  const a0 = scene.pick(P.nx, yTop);
  const a1 = scene.pick(P.nx, yFoot);
  const z0 = a0 ? a0.z : rows[0].z;
  const z1 = a1 ? a1.z : rows[rows.length - 1].z;
  const span = Math.max(1e-6, z1 - z0);
  // The bead's run down the trail (eased out), and when it reaches each icon.
  const grow = still ? 1 : clamp((now - own.t0) / RUN, 0, 1);
  const reach = (z: number): number => (1 - Math.cbrt(1 - clamp((z - z0) / span, 0, 1))) * RUN;

  let hotY: number | null = null;
  rows.forEach((r, k) => {
    const name = drawn.icons[k];
    zOf.set(k, r.z);
    const dk = now - own.t0 - reach(r.z);
    const ign = still ? 1 : clamp(dk / IGNITE, 0, 1);
    const flash = still || dk < 0 ? 0 : 0.55 * Math.exp(-Math.max(0, dk - 90) / 170) * ign;
    const hot = k === hotRow;
    let level = ((hotRow >= 0 ? 0.7 : pointed ? 0.95 : 0.75) * ign + flash * (pointed ? 1 : 0.5)) * out;
    // The row pointed at brighter, short of the white its points would run together in.
    if (hot) level = Math.max(level, HOT * out);
    // A glyph square and upright on screen, its points laid where those screen points meet the
    // road (anamorphic road paint): it grows a little towards the camera, as the lane does.
    const px = clamp(0.2 * r.ppu, 14, 20);
    for (const p of (name && glyphs.get(name)) || []) {
      const g = scene.pick(r.x + ((p.u - 12) / 24) * px, r.y + ((p.v - 12) / 24) * px);
      if (g) scene.put(g.x, 0.012, g.z, p.dot ? 0.03 : 0.021, ink, (p.dot ? 0.6 : 0.3) * level);
    }
    if (hot) hotY = r.y - px / 2;
    stack.marks.push({ k, x: r.x, y: r.y, half: px / 2, lane: (lx1 - lx0) * r.ppu, hot });
  });

  // No trail at rest: the bead's tail as the lane comes, fading behind it, and the way from the name
  // to the row pointed at. A hairline walked down the screen a pixel at a time, so it is one even
  // line: each point about two pixels wide, whatever its depth.
  const zEnd = z0 + span * (1 - (1 - grow) ** 3);
  const since = now - own.t0;
  const smooth = (x: number, a: number, w: number): number => {
    const u = clamp((x - a) / w, 0, 1);
    return u * u * (3 - 2 * u);
  };
  const lit = out * lift;
  // Towards the road's foot the trail and the bead fade out, as the road's lines do, never cut by
  // the edge.
  const edge = (y: number): number => smooth(yFoot - y, 0, EDGE);
  let beadY = yTop;
  for (let y = yTop, q = 0; y <= yFoot; y += 1, q++) {
    const h = scene.pick(P.nx, y);
    if (!h || h.z > zEnd) break;
    beadY = y;
    const z = h.z;
    const l = scene.project(P.cx - 0.5, 0, z);
    const rr = scene.project(P.cx + 0.5, 0, z);
    if (!l || !rr) continue;
    const ppu = Math.abs(rr[0] - l[0]);
    const u = (z - z0) / span;
    const way = hotY !== null ? 1 - smooth(y, hotY - 6, 6) : 0;
    const tail = !still && since >= reach(z) ? Math.exp(-(since - reach(z)) / 200) : 0;
    const a = Math.max(tail * out * lift, way * lit * 0.8) * (1 - 0.35 * u) * edge(y);
    if (a <= 0.003) continue;
    scene.put(P.cx, 0.01, z, 2.2 / ppu, ink, 0.17 * a);
    // A faint glow along it, laid close enough to read as one.
    if (q % 3 === 0) scene.put(P.cx, 0.01, z, 11 / ppu, ink, 0.022 * a);
  }
  // The bead: once down the trail as the lane comes.
  if (!still && grow < 1) {
    const fade = edge(beadY);
    scene.put(P.cx, 0.02, zEnd, 0.05, ink, 0.6 * (1 - grow * 0.5) * fade);
    scene.put(P.cx, 0.02, zEnd, 0.28, ink, 0.1 * (1 - grow * 0.5) * fade);
  }

  // The lamp's glow under the row pointed at: low, so the icon's strokes stand clear over it.
  const hotZ = hotRow >= 0 ? zOf.get(hotRow) : undefined;
  if (hotZ !== undefined) {
    scene.put(P.cx, 0.01, hotZ, 0.62, pal.lamp, 0.035 * out);
    scene.put(P.cx, 0.01, hotZ, 1.7, pal.lamp, 0.02 * out);
  }
  own.ripples = still ? [] : own.ripples.filter((r) => now - r.t < RIPPLE);
  for (const r of own.ripples) {
    const u = (now - r.t) / RIPPLE;
    const rad = 0.16 + u * 0.42;
    const a = 0.3 * (1 - u) ** 2;
    for (let q = 0; q < 40; q++) {
      const an = (q / 40) * 6.283;
      scene.put(P.cx + Math.cos(an) * rad, 0.02, r.z + Math.sin(an) * rad * 0.9, 0.05, ink, a);
    }
  }
}
