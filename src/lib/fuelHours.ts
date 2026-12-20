import { partOf } from "./agentParts";
import type { Agent, DaySummary } from "./types";

/**
 * The Fuel page's day as it added up (`FuelHours.vue`): a day's tokens through the day, from the
 * counts its file holds (`DaySpend.samples`). Times are in ms since the day's start.
 */

/** A moment of the day and the tokens used until then. */
export type Climb = Array<[number, number]>;

/** An hour of the day and the tokens counted in it. */
export type HourCount = { from: number; to: number; tokens: number };

function samplesOf(summary: DaySummary | null, agent: Agent): Array<[number, number]> | undefined {
  return partOf(agent).daySpend(summary)?.samples;
}

/**
 * How the day's tokens added up, from its start: each count's rise over the one before is added
 * at its time, so what was used while Pitwall was closed comes in with the first count after it;
 * a count lower than the one before (logs gone from the day) adds nothing, and the next rise is
 * over it. None when the day counted nothing.
 */
export function climbOf(summary: DaySummary | null, agent: Agent): Climb | null {
  const samples = samplesOf(summary, agent);
  if (!summary || !samples?.length) return null;
  const points: Climb = [[0, 0]];
  let before = 0;
  let sum = 0;
  for (const [at, tokens] of samples) {
    if (at < summary.start || at >= summary.end) continue;
    sum += Math.max(0, tokens - before);
    before = tokens;
    const x = at - summary.start;
    const last = points[points.length - 1];
    if (x <= last[0]) last[1] = sum;
    else points.push([x, sum]);
  }
  return sum > 0 ? points : null;
}

/** The tokens of `climb` at `x`, straight between two counts, its last one after them. */
export function climbAt(climb: Climb, x: number): number {
  if (x <= climb[0][0]) return climb[0][1];
  for (let i = 1; i < climb.length; i++) {
    const [x1, y1] = climb[i];
    if (x <= x1) {
      const [x0, y0] = climb[i - 1];
      return x1 === x0 ? y1 : y0 + ((y1 - y0) * (x - x0)) / (x1 - x0);
    }
  }
  return climb[climb.length - 1][1];
}

/** The start of the hour `at` is in, on this Mac's clock. */
function hourOf(at: number): number {
  const d = new Date(at);
  d.setMinutes(0, 0, 0);
  return d.getTime();
}

/** The hour after the one starting at `at` (a day with a clock change has one of 23 or 25). */
function nextHour(at: number): number {
  const d = new Date(at);
  d.setHours(d.getHours() + 1);
  return d.getTime();
}

/** Each hour of the day up to the one `until` is in, and what was counted in it, as `climbOf`
 * counts it. */
export function hoursOf(summary: DaySummary, agent: Agent, until: number): HourCount[] {
  const used = new Map<number, number>();
  let before = 0;
  for (const [at, tokens] of samplesOf(summary, agent) ?? []) {
    if (at < summary.start || at >= summary.end) continue;
    const rise = Math.max(0, tokens - before);
    before = tokens;
    if (rise > 0) used.set(hourOf(at), (used.get(hourOf(at)) ?? 0) + rise);
  }
  const hours: HourCount[] = [];
  const last = Math.min(until, summary.end - 1);
  for (let at = summary.start; at <= last; at = nextHour(at)) {
    hours.push({ from: at - summary.start, to: Math.min(nextHour(at), summary.end) - summary.start, tokens: used.get(at) ?? 0 });
  }
  return hours;
}

/** The moments of the day starting at `start` its axis names, 00:00, 06:00, 12:00 and 18:00 on
 * this Mac's clock, in ms since its start. */
export function quartersOf(start: number): number[] {
  return [0, 6, 12, 18].map((hours) => {
    const d = new Date(start);
    d.setHours(hours, 0, 0, 0);
    return d.getTime() - start;
  });
}

/**
 * `climb` read every `step` ms from its start, and at its last point: few enough points that the
 * curve through them bends round, where every count of a few minutes apart would turn it in corners.
 * A point of the steps too near the last one is left out, so the curve doesn't kink at its end.
 */
export function resample(climb: Climb, step: number): Climb {
  const [end, tokens] = climb[climb.length - 1];
  const out: Climb = [];
  for (let at = 0; at < end - step * 0.4; at += step) out.push([at, climbAt(climb, at)]);
  out.push([end, tokens]);
  return out;
}

/** A smooth curve through points: its path, and its height at any `x` along it. */
export type Curve = { path: string; at: (x: number) => number };

/** The curve through `points` that never swings past them (a monotone cubic), for a line that only
 * climbs: round at every bend, flat where they are level. */
export function monotone(points: Array<[number, number]>): Curve {
  const n = points.length;
  if (n < 2) return { path: "", at: () => points[0]?.[1] ?? 0 };
  const dx: number[] = [];
  const dy: number[] = [];
  for (let i = 0; i < n - 1; i++) {
    dx[i] = points[i + 1][0] - points[i][0];
    dy[i] = dx[i] > 0 ? (points[i + 1][1] - points[i][1]) / dx[i] : 0;
  }
  const m: number[] = [dy[0]];
  for (let i = 1; i < n - 1; i++) m[i] = dy[i - 1] * dy[i] <= 0 ? 0 : (dy[i - 1] + dy[i]) / 2;
  m[n - 1] = dy[n - 2];
  for (let i = 0; i < n - 1; i++) {
    if (dy[i] === 0) {
      m[i] = 0;
      m[i + 1] = 0;
      continue;
    }
    const a = m[i] / dy[i];
    const b = m[i + 1] / dy[i];
    const s = a * a + b * b;
    if (s > 9) {
      const k = 3 / Math.sqrt(s);
      m[i] = k * a * dy[i];
      m[i + 1] = k * b * dy[i];
    }
  }
  const f = (v: number) => v.toFixed(2);
  let path = `M${f(points[0][0])},${f(points[0][1])}`;
  for (let i = 0; i < n - 1; i++) {
    const [x0, y0] = points[i];
    const [x1, y1] = points[i + 1];
    const h = dx[i] / 3;
    path += ` C${f(x0 + h)},${f(y0 + m[i] * h)} ${f(x1 - h)},${f(y1 - m[i + 1] * h)} ${f(x1)},${f(y1)}`;
  }
  const at = (x: number): number => {
    if (x <= points[0][0]) return points[0][1];
    let i = 0;
    while (i < n - 2 && x > points[i + 1][0]) i++;
    const [x0, y0] = points[i];
    const [x1, y1] = points[i + 1];
    const h = dx[i];
    if (h <= 0 || x >= x1) return y1;
    const t = (x - x0) / h;
    const t2 = t * t;
    const t3 = t2 * t;
    return (2 * t3 - 3 * t2 + 1) * y0 + (t3 - 2 * t2 + t) * h * m[i] + (-2 * t3 + 3 * t2) * y1 + (t3 - t2) * h * m[i + 1];
  };
  return { path, at };
}
