// The first run's road (window/SetupView, drawn by window/night/NightGround while it is up): the
// Overview's road with a day under way on it, made up whole. Its seven projects, their sessions,
// laps, cards and refills are the ones Pitwall's own pictures and its site's night road show
// (pitwall-website `resources/js/home/world.ts`), set around now at each tick of the clock, so
// the road stands as full however long the steps stay up. It is a state of its own: nothing of the user's is in it or read for it, and the Overview's own road
// (lib/night/road) is neither changed by it nor drawn while it is.

import { minutes, type Road, type RoadAgent, type RoadLane } from "./paint";

/** The horizon the first run's road is drawn to (hours), the Overview's own at its start. What
 * stands ahead on it comes within the hour, so that Claude's dry stretch, both refills and the cards
 * that wait for them stand on the one screen with the lanes at work (the user's word, 2026-12-06). */
export const DEMO_HOURS = 4;

/** Every path and key of it begins so: it never stands for a folder or a session of the user's. */
const P = "pitwall-demo:";

type Seat = Omit<RoadAgent, "since" | "session"> & { ago: number; tab: boolean };

const seat = (key: string, agent: RoadAgent["agent"], state: RoadAgent["state"], ago: number, tab = true, helpers = 0, tool: string | null = null): Seat => ({
  key: P + key,
  agent,
  state,
  ago,
  tab,
  helpers,
  tool,
});

/** The lanes left to right, as the pictures have them: each one's server, its sessions (`ago`:
 * minutes since the turn began, the wait began or the session went idle) and its turns that are
 * over (minutes before now). What waits on the user stands in the lanes along the sides, whose words
 * rise beside the welcome's own words rather than under them. */
const LANES: Array<{ name: string; serving: RoadLane["serving"]; seats: Seat[]; past: Array<[number, number, RoadAgent["agent"]]>; reviews: number }> = [
  {
    name: "telemetry-api",
    serving: "running",
    seats: [seat("tlm-claude", "claude", "finished", 2), seat("tlm-codex", "codex", "working", 9)],
    past: [
      [90, 61, "claude"],
      [42, 20, "codex"],
    ],
    reviews: 0,
  },
  {
    name: "paddock",
    serving: "running",
    seats: [seat("pad-claude", "claude", "permission", 1, false, 0, "Edit")],
    past: [
      [74, 48, "claude"],
      [32, 13, "claude"],
    ],
    reviews: 1,
  },
  {
    name: "race-control",
    serving: "running",
    seats: [seat("rac-codex", "codex", "idle", 27)],
    past: [[62, 27, "codex"]],
    reviews: 0,
  },
  {
    name: "gridwall.dev",
    serving: "running",
    seats: [
      seat("gri-claude-maps", "claude", "working", 8),
      seat("gri-codex", "codex", "working", 32),
      seat("gri-claude-flags", "claude", "working", 4, true, 2),
      seat("gri-claude", "claude", "idle", 31, false),
    ],
    past: [
      [52, 31, "claude"],
      [18, 2, "claude"],
    ],
    reviews: 0,
  },
  {
    name: "pitlane-docs",
    serving: "stopped",
    seats: [seat("pit-claude", "claude", "working", 11)],
    past: [[82, 40, "claude"]],
    reviews: 0,
  },
  {
    name: "garage-admin",
    serving: "running",
    seats: [seat("gar-codex", "codex", "asking", 1)],
    past: [[34, 12, "codex"]],
    reviews: 0,
  },
  {
    name: "apex-cms",
    serving: "running",
    seats: [seat("ape-claude", "claude", "working", 23, true, 4)],
    past: [],
    reviews: 0,
  },
];

/** The road at `at` (ms): everything on it placed from that moment, in the road's minutes. */
export function demoRoad(at: number): Road {
  const now = minutes(at);
  const lane = (name: string): number => LANES.findIndex((each) => each.name === name);

  const lanes: RoadLane[] = LANES.map((each) => ({
    path: P + each.name,
    name: each.name,
    serving: each.serving,
    crashedAt: null,
    agents: each.seats.map(({ ago, tab: _tab, ...agent }) => ({ ...agent, session: agent.key, since: now - ago })),
    tabs: each.seats.filter((one) => one.tab).map((one) => one.key),
    past: each.past.map(([from, to, agent]) => ({ start: now - from, end: now - to, agent })),
    review: each.reviews ? `${P}review:${each.name}` : null,
    reviews: each.reviews,
  }));

  // Claude's fuel runs dry before its refill at this pace; Codex's lasts.
  const claudeRefill = now + 46;
  const codexRefill = now + 58;

  return {
    lanes,
    gates: [
      { key: `${P}next:smoke`, lap: `${P}smoke`, lane: lane("telemetry-api"), at: now + 16, name: "Smoke test the release", running: false },
      { key: `${P}run:i18n`, lap: `${P}i18n`, lane: lane("pitlane-docs"), at: now - 6, name: "Check the translations", running: true },
    ],
    gantries: [
      { key: `${P}next:daily`, lap: `${P}daily`, kind: "next", at: now + 7, name: "Daily summary", where: "~/projects", agent: "claude", tool: null, failed: false },
    ],
    arches: [
      { agent: "claude", at: claudeRefill, cards: 2, schedulable: true },
      { agent: "codex", at: codexRefill, cards: 1, schedulable: true },
    ],
    dries: [{ agent: "claude", at: now + 30, refill: claudeRefill }],
    parked: [
      { id: `${P}card:notes`, lane: lane("race-control"), agent: "claude", at: claudeRefill },
      { id: `${P}card:logos`, lane: lane("gridwall.dev"), agent: "claude", at: claudeRefill },
      { id: `${P}card:paginate`, lane: lane("telemetry-api"), agent: "codex", at: codexRefill },
    ],
    line: [],
  };
}
