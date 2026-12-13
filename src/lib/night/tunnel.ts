// The night's road under way (M3 · Hız tüneli, the user's pick of 28 Nov): sparse particles and a
// few speed lines come toward the camera beside the road and above it, and a few faint ones low over
// its lanes, past now and on toward the viewer (the user's word, 28 Nov), at the road's speed, which
// follows how many sessions are at work, eased and never a jump; more of them come as more work.
// The rule they keep: whatever stands at a time (now's line, the hour lines, a gate, the refill's
// arch, a session's past trail) stays at that time's distance, and nothing tied to a time reads the
// flow. Only these particles flow, always from the future toward now and under the camera. They take
// the place of the dust that drifted over the road before.

import { ground } from "./layout";
import type { Palette, Road } from "./paint";
import type { Scene } from "./scene";

/** The road's one speed (the canvas's "normal"), in world units a second, with five sessions at work. */
export const NORMAL = 3.2;

/** How much of the normal speed the road comes at while `n` sessions work: a little faster with
 * each one, ever less with each more (0.2 with none, 0.72 with one, 1 with five, 1.15 with ten). */
export function busy(n: number): number {
  return n <= 0 ? 0.2 : 0.55 + (0.45 * Math.log(1 + n)) / Math.log(6);
}

/** The sessions at work on the road: its lanes' agents that are working, but those whose turn is
 * over with only work they left running (drawn idle). A lap's sessions are a layer of their own and
 * stand on no lane, so they never count. */
export function working(road: Road): number {
  let n = 0;
  for (const lane of road.lanes) for (const agent of lane.agents) if (agent.state === "working" && !agent.bg) n++;
  return n;
}

/** How many of the particles come, 0 to 1: more the more sessions work, and about a third of that
 * under another page's glass (where the road is blurred and drawn at half its frames). */
export function share(n: number, overview: boolean): number {
  return Math.min(1, (overview ? 1 : 0.35) * (0.28 + (0.72 * busy(n)) / busy(10)));
}

/** The road under way this frame: how far it has come (world units at the field's own scale, the
 * frame loop's sum of its speed), its speed now (the same units a second; 0 on a still ground), how
 * many of the particles come (`share`), the road's horizon in hours (eased: the wheel's zoom), how
 * far the camera has flown along the road (z: the field goes with it), where the road meets the
 * bottom of the page's room (`foot`, z), and whether the frame stands still. */
export type Flow = { at: number; v: number; share: number; hours: number; shift: number; foot: number; still: boolean };

/** The horizon (hours) the field is laid out at: the Overview's own. Zoomed in or out, it is
 * stretched or squeezed along the road as the hour lines are. */
const FIELD_HOURS = 4;

/** The particles in all; a third of the canvas's 1300, as the user asked. */
const COUNT = 440;
/** How long the field is along the road before it wraps, and where it begins and ends (z, as seen
 * from the camera at rest). */
const WRAP = 80;
const FROM = -66;
const TO = 13;
/** The low ones' field is shorter and begins nearer: they are few, and the road far off is a thin
 * strip where they would only crowd. */
const LOW_WRAP = 52;
const LOW_FROM = -39;
/** Over how many particles the next ones fade in as more come, so a change never pops. */
const SOFT = 24;

/** Where a particle flies: beside the road, high above it, or low over its lanes, a hand's breadth
 * over the asphalt (a few of them, faint, coming past now toward the viewer). */
type Layer = "side" | "top" | "low";

/** A particle: its layer; its place across (`u`, a share of the field's width above the road, of
 * the road's own width low over it), or beside the road (`side` -1 or 1, `off` outside its edge);
 * low over the road, whether it rides along a lane's line (`rail`, `off` its distance from it); its
 * height, where along the field it starts, its own pace (a little quicker or slower than the road),
 * its strength, its length as a speed line (0: a dot), which of the two tones it takes, and the
 * order in which it comes. */
type Particle = {
  layer: Layer;
  side: -1 | 1;
  u: number;
  off: number;
  rail: boolean;
  y: number;
  z0: number;
  m: number;
  a: number;
  len: number;
  tone: 0 | 1;
  ord: number;
};

/** A fixed seed, so every frame and every screenshot shows the same field. */
function rng(seed: number): () => number {
  return () => {
    seed = (seed * 16807) % 2147483647;
    return (seed - 1) / 2147483646;
  };
}

const PARTICLES: Particle[] = (() => {
  const r = rng(53);
  const list: Particle[] = [];
  for (let i = 0; i < COUNT; i++) {
    // A few of them low over the lanes, a quarter high above the road, the rest beside it.
    const roll = r();
    const layer: Layer = roll < 0.15 ? "low" : roll < 0.39 ? "top" : "side";
    let side: -1 | 1 = 1;
    let u = 0;
    let off = 0;
    let rail = false;
    let y: number;
    if (layer === "top") {
      u = r() * 2 - 1;
      y = 3.0 + r() * 3.6;
    } else if (layer === "low") {
      // Half of them ride along the lanes' lines, between the lights; the others go over the lanes.
      u = r() * 2 - 1;
      rail = r() < 0.5;
      off = rail ? (r() * 2 - 1) * 0.05 : 0;
      y = 0.05 + r() * 0.2;
    } else {
      side = r() < 0.5 ? -1 : 1;
      // Densest right at the road's edges, thinning out sideways.
      off = 0.45 + -Math.log(1 - r() * 0.98) * 1.6;
      y = 0.12 + r() ** 1.6 * 3.6;
    }
    // About a sixth of those beside and above the road are speed lines (the user's word, 28 Nov: an
    // eighth fewer dots, lines in their place; a quarter was too many); none low over the lanes,
    // which stay faint dots that slip between the lights.
    const line = layer !== "low" && r() < 0.18;
    const a = layer === "low" ? 0.05 + r() * 0.09 : 0.07 + r() * 0.16;
    list.push({
      layer,
      side,
      u,
      off,
      rail,
      y,
      z0: r() * WRAP,
      m: 0.8 + r() * 0.9,
      a,
      len: line ? 1.6 + r() * 3.2 : 0,
      tone: r() < 0.3 ? 0 : 1,
      ord: r(),
    });
  }
  // The order in which they come as the road gets busier.
  list.sort((a, b) => a.ord - b.ord);
  return list;
})();

const clamp = (x: number, a: number, b: number): number => Math.max(a, Math.min(b, x));
const smooth = (e0: number, e1: number, x: number): number => {
  const t = clamp((x - e0) / (e1 - e0), 0, 1);
  return t * t * (3 - 2 * t);
};

/** The dusk's tones: its lamps are warm and its sky is too, so most particles are a pale cool white
 * that still reads over it, and a little stronger, for the dusk takes some of each light (scene's
 * SPR_VS). */
const DUSK_PALE = [0.93, 0.95, 1] as const;
const DUSK_GAIN = 1.3;

/** The road's lines across this frame: its edges, the lines between its lanes and those between a
 * lane's sub-lanes (lib/night/layout), which the lights stand between. */
const lines = new Float32Array(2 + ground.edges.length + ground.divs.length / 2);
let lineCount = 0;

function gatherLines(): void {
  lineCount = 0;
  lines[lineCount++] = ground.left;
  lines[lineCount++] = ground.right;
  for (let i = 0; i < ground.edgeCount && lineCount < lines.length; i++) lines[lineCount++] = ground.edges[i];
  for (let i = 0; i < ground.divCount && lineCount < lines.length; i++) {
    if (ground.divs[i * 2 + 1] > 0.3) lines[lineCount++] = ground.divs[i * 2];
  }
}

/** The road's line nearest `x` across. */
function nearestLine(x: number): number {
  let best = lines[0];
  for (let i = 1; i < lineCount; i++) if (Math.abs(lines[i] - x) < Math.abs(best - x)) best = lines[i];
  return best;
}

/** The particles of a frame, beside, above and a few low over the road (its edges and lines as the
 * lanes stand this frame, lib/night/layout). Put after the painter's sprites: the wet road mirrors
 * none of them (those low over the lanes fly so near the asphalt that their reflection would only
 * lie on them and brighten them). Those above the lanes fade before they reach the words near now.
 * Those low over the lanes come on past now toward the viewer and fade only near the bottom of the
 * page's room; around now and its lights (their beams, their minutes, a waiting one's column, the
 * lanes' names) they pass between the lights along the lanes' lines, and one that comes over a
 * light there all but goes out until it is past. */
export function tunnel(scene: Scene, pal: Palette, flow: Flow): void {
  const left = ground.left;
  const right = ground.right;
  const H = (right - left) / 2;
  gatherLines();
  // The wheel's zoom, as the hour lines take it: along the road the field is stretched (nearer
  // hours: fewer particles in sight, larger and quicker) or squeezed toward the horizon (further
  // ones: more of them, smaller and slower), about now (as seen from the camera at rest), so those
  // near it stay where they are. The horizon is eased already, so the field never jumps.
  const S = clamp(FIELD_HOURS / flow.hours, 0.25, 4);
  const grow = S ** 0.3;
  // Where the low ones fade out: near the room's bottom, as seen from the camera at rest.
  const foot = Math.min(TO, flow.foot - flow.shift);
  const live = flow.share * COUNT;
  const spd = flow.v / NORMAL;
  const exposure = flow.still ? 0 : flow.v * 0.05;
  const tones = pal.day ? [pal.lamp, DUSK_PALE] : [pal.lamp, pal.dust];
  const gain = pal.day ? DUSK_GAIN : 1;
  const F = flow.at;
  // Most dots a line or a smear takes: more when the field is stretched, so a long one stays a line.
  const lineDots = Math.ceil(24 * Math.max(1, S));
  const smearDots = Math.ceil(5 * Math.max(1, S));
  for (let i = 0; i < COUNT && i < live + SOFT; i++) {
    const p = PARTICLES[i];
    const enter = clamp((live - i) / SOFT + 1, 0, 1);
    const low = p.layer === "low";
    const from = low ? LOW_FROM : FROM;
    const wrap = low ? LOW_WRAP : WRAP;
    // Where along its field it has come, at the field's own scale; it comes round every `wrap`
    // there, and each of its rounds that the stretched or squeezed road holds in sight is drawn:
    // squeezed, the road far off is never left empty, and nothing is laid out again.
    const base = ((((p.z0 + F * p.m) % wrap) + wrap) % wrap) + from;
    const first = Math.ceil((from / S - base) / wrap);
    const last = Math.floor((TO / S - base) / wrap);
    let x: number;
    if (p.layer === "top") x = p.u * (H + 6);
    else if (low) x = p.rail ? nearestLine(p.u * H) + p.off : p.u * Math.max(0, H - 0.2);
    else x = p.side < 0 ? left - p.off : right + p.off;
    // How far it is from the nearest of the road's lines, low over the lanes.
    const offLine = low ? Math.abs(x - nearestLine(x)) : 0;
    const c = tones[p.tone];
    for (let n = first; n <= last; n++) {
      // Where it stands, as seen from the camera at rest, and in the world.
      const zr = S * (base + n * wrap);
      const far = low ? smooth(LOW_FROM, -28, zr) : smooth(FROM, -40, zr);
      const near = low ? smooth(foot - 2.5, foot, zr) : smooth(6, TO, zr);
      let a = p.a * gain * enter * far * (1 - near);
      const z = zr + flow.shift;
      if (p.layer === "top" && Math.abs(x) < H + 0.5) a *= 1 - smooth(-16, -8, zr);
      else if (low) {
        // Around now (from a waiting light's column ahead to just past the lanes' names), a light
        // stands in the middle of its lane or sub-lane: there a low one all but goes out, most of
        // all over the lights themselves.
        const around = smooth(-17, -13, z) * (1 - smooth(1.7, 2.5, z));
        if (around > 0) a *= 1 - around * (0.6 + 0.25 * smooth(-7, -5, z)) * smooth(0.1, 0.24, offLine);
      }
      if (a <= 0.004) continue;
      if (p.len > 0) {
        // A speed line: thin and long, longer the faster the road comes, and stretched or squeezed
        // with the field; dotted far off rather than costly.
        const len = (flow.still ? p.len * 0.3 : p.len * clamp(0.4 + 0.6 * spd, 0.4, 1.8)) * S;
        const steps = Math.min(lineDots, Math.ceil(len / 0.12));
        for (let q = 0; q <= steps; q++) {
          const u = q / steps;
          scene.put(x, p.y, z + len * u, 0.05 * grow, c, a * 2.1 * Math.sin(Math.PI * u));
        }
      } else {
        // A dot, with a short smear toward the camera at speed (as long as it comes in the world);
        // a little smaller low over the lanes.
        const len = clamp(exposure * p.m * S, 0, 1.1 * S);
        const steps = len < 0.06 ? 0 : Math.min(smearDots, Math.ceil(len / 0.18));
        const size = (low ? 0.07 : 0.085) * grow;
        scene.put(x, p.y, z, size, c, a * 2.5);
        for (let q = 1; q <= steps; q++) scene.put(x, p.y, z + (len * q) / steps, size * 0.7, c, a * 1.2 * (1 - q / (steps + 1)));
      }
    }
  }
}
