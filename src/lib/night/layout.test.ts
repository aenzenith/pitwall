import { describe, expect, it } from "vitest";

import { arrange, ground, SHIFT, slotOf, subOf } from "./layout";
import type { Road, RoadAgent } from "./paint";

const PATH = "/made/up/harbour";
const KEYS = ["a", "b", "c"];

const agent = (key: string): RoadAgent => ({ key, session: key, agent: "claude", state: "working", since: 0, tool: null, helpers: 0 });

/** One lane of three sessions, its tabs in `tabs`' order. */
const road = (tabs: string[]): Road => ({
  lanes: [{ path: PATH, name: "harbour", serving: "stopped", crashedAt: null, agents: KEYS.map(agent), tabs, past: [], review: null, reviews: 0 }],
  gates: [],
  gantries: [],
  arches: [],
  dries: [],
  parked: [],
  line: [],
});

/** What the road draws of the lane's lines: the road's and the lane's edges, the dividers. */
const lines = (): number[] => {
  const slot = slotOf(PATH);
  return [ground.left, ground.right, slot?.x0 ?? NaN, slot?.x1 ?? NaN, ground.divCount, ...ground.divs.slice(0, ground.divCount * 2)];
};
const middles = (): number[] =>
  KEYS.map((key) => {
    const sub = subOf(PATH, key);
    return sub ? (sub.x0 + sub.x1) / 2 : NaN;
  });

describe("a lane's sub-lanes on a reorder", () => {
  it("stay where they stand, and only the sessions' lights glide to their new ones", () => {
    arrange(road(["a", "b", "c"]), 0, false);
    const before = lines();
    const was = middles();
    expect(ground.divCount).toBe(2);

    const seen: number[][] = [];
    for (let clock = 1000; clock <= 1000 + SHIFT + 100; clock += 50) {
      arrange(road(["c", "b", "a"]), clock, false);
      expect(lines()).toEqual(before);
      seen.push(middles());
    }

    // `a` glides right and `c` left, never stepping back, and `b` stays.
    for (let i = 1; i < seen.length; i++) {
      expect(seen[i][0]).toBeGreaterThanOrEqual(seen[i - 1][0]);
      expect(seen[i][2]).toBeLessThanOrEqual(seen[i - 1][2]);
      expect(seen[i][1]).toBe(was[1]);
    }
    const half = seen[Math.floor(seen.length / 2)];
    expect(half[0]).toBeGreaterThan(was[0]);
    expect(half[0]).toBeLessThan(was[2]);
    const end = seen[seen.length - 1];
    expect(end[0]).toBeCloseTo(was[2], 9);
    expect(end[2]).toBeCloseTo(was[0], 9);
  });
});
