// The Overview (Genel bakış): the window's first page, the night's road and the broadcast over it.
// What it shows comes from what the window holds already (the snapshot, the board, the laps, the
// fuel, the sessions, today's spans), never from a guess: a lane for each project that matters now,
// the tower in the order they need you, the radio's calls, what is ahead on the road and the cards
// to give. The functions are pure (the tests hold the tower's and the radio's order); the
// computeds at the end put them together from the stores, for the page and for the road behind
// every page (lib/night).

import { computed, ref } from "vue";

import { agentName, agentOf, agentOn, agentsOn } from "./agents";
import { partOf } from "./agentParts";
import { keepDay } from "./dayCache";
import { leadOf, left, pace } from "./fuel";
import { hasAgent, lapAgent, type LapPlace, type LapView, type RunMark, type RunResult } from "./laps";
import { atWork } from "./pages";
import { WAIT_RANK } from "./sessions";
import { projectAgentChoice, projectForeign } from "./start";
import { api, board, fuel, laps, now, rootPlace, sessions, snapshot } from "./store";
import { agentTab, tabReports, weigh } from "./tabReports";
import { meetings } from "./meetings";
import { AGENT_IDS } from "./types";
import type { Agent, AgentStartChoice, Background, Card, CommandView, DaySummary, Meeting, Project, SessionRow, Turn, UsageState, UsageWindow } from "./types";

/* ---------- the lanes ---------- */

/** A project's dev server, as the road lights it. */
export type Serving = "running" | "starting" | "crashed" | "stopped";

/** What a waiting session waits with: a permission, a question, or a finished turn not seen yet. */
export type WaitKind = Turn["kind"];

/** An agent's session in a lane: at work, waiting on you, or idle (its session still open).
 * `session`: its id, null for a state the project tells with no session listed for it (no hook);
 * `since`: when its work began, when its wait began, when it went idle (null when not known);
 * `tool`: a permission's tool, by its name only; `helpers`: its subagents at work; `bg`: its turn
 * is over and work it left runs on (the road draws it apart; its state stays what it is). */
export type LaneAgent = {
  key: string;
  session: string | null;
  agent: Agent;
  state: "working" | WaitKind | "idle";
  since: number | null;
  tool: string | null;
  helpers: number;
  bg?: Background | null;
  /** A light no session tells of, drawn from what the program in this tab of the terminal panel
   * said of itself (`tabReports.ts`): its click brings that tab up. */
  tab?: number;
  /** Its state is what the program in its tab said of itself, not its session's own: drawn, never
   * told (no banner). */
  heard?: boolean;
};

/** A lane of the road: a project, its server, its agents (those that wait first) and the board's
 * cards of it that are in review. `root`: the projects folder's (core/root.rs), the last lane, with
 * no server, board or Git line of its own. */
export type Lane = {
  path: string;
  name: string;
  project: Project;
  serving: Serving;
  agents: LaneAgent[];
  reviews: Card[];
  root?: boolean;
};

export function isWait(state: LaneAgent["state"]): state is WaitKind {
  return state === "permission" || state === "asking" || state === "finished";
}

/** On the road: a favourite, a project at work (lib/pages), or one whose server crashed (a crash
 * calls for you as much as a question does). */
export function onRoad(project: Project): boolean {
  return project.favourite || atWork(project) || project.status === "crashed";
}

/** A path without the separators at its end, as two places of one folder are compared. */
function bare(path: string): string {
  return path.replace(/[\\/]+$/, "");
}

/** Whether a lap runs on `lane`: a project's job on its project's lane, a folder's job on the
 * projects folder's when it is that folder; any other folder's job is on no lane. */
export function lapOn(place: LapPlace, lane: Pick<Lane, "path" | "root">): boolean {
  return (place.kind === "folder") === !!lane.root && bare(place.path) === bare(lane.path);
}

/** The projects folder's lane (`Snapshot.root`), while something of it is open there: a session of
 * an agent that is on, idle too, or one of its tabs; null otherwise. */
export function rootLane(root: Project | null, rows: readonly SessionRow[], on: (agent: Agent) => boolean): Lane | null {
  if (!root) return null;
  const agents = laneAgents(root, rows, on);
  if (!agents.length && !root.terminals.length) return null;
  return { path: root.path, name: root.name, project: root, serving: "stopped", agents, reviews: [], root: true };
}

export function serving(project: Project): Serving {
  if (project.status === "crashed") return "crashed";
  if (project.status === "running") return "running";
  // While it stops it still runs; anything else under way is a start.
  if (project.status === "busy") return project.phase === "stopping…" ? "running" : "starting";
  return "stopped";
}

/** The order a lane's agents stand in: those that wait (the most pressing first), those at work,
 * the idle ones. */
function agentRank(agent: LaneAgent): number {
  return isWait(agent.state) ? WAIT_RANK[agent.state] : agent.state === "working" ? 3 : 4;
}

/**
 * A project's agents: its sessions that work or wait (the snapshot's), and those still open and
 * idle (the Sessions page's rows), of the agents that are on. A wait or a turn under way the
 * project tells without a session listed for it (Claude Code without the hook) stands in for one.
 * What the program in a session's tab said of itself is weighed in (`tabReports.ts`), and an
 * agent's tab no session tells of shows its program's wait or turn at work.
 */
export function laneAgents(project: Project, rows: readonly SessionRow[], on: (agent: Agent) => boolean): LaneAgent[] {
  const reports = tabReports(project.terminals, on);
  const tabOf = new Map<string, number>();
  const told = new Set<number>();
  for (const row of rows) {
    if (row.origin.kind !== "pitwall") continue;
    tabOf.set(row.id, row.origin.terminal);
    if (row.phase !== "ended") told.add(row.origin.terminal);
  }
  const weighIn = (agent: LaneAgent): LaneAgent => {
    const tab = agent.session ? tabOf.get(agent.session) : undefined;
    if (tab === undefined) return agent;
    told.add(tab);
    const stand = { state: agent.state, since: agent.since, tool: agent.tool };
    const weighed = weigh(stand, reports.get(tab), agent.agent);
    if (!weighed || weighed === stand) return agent;
    return { ...agent, state: weighed.state, since: weighed.since, tool: weighed.tool, helpers: weighed.state === "working" ? agent.helpers : 0, heard: true };
  };
  const fromSessions: LaneAgent[] = project.claudeSessions
    .filter((session) => on(session.agent))
    .map((session) => ({
      key: session.id,
      session: session.id,
      agent: session.agent,
      state: session.phase === "working" ? "working" : (session.turn?.kind ?? "finished"),
      since: session.phase === "working" ? (session.since ?? null) : (session.turn?.at ?? null),
      tool: session.phase === "waiting" ? (session.tool ?? null) : null,
      helpers: session.phase === "working" ? (session.helpers ?? 0) : 0,
      bg: session.background ?? null,
    }));
  // What the sessions told before any report was weighed in: the project's own wait and turn at
  // work below stand in only where no session told them, so a report that ended one (Esc) never
  // brings it back.
  const sessionWaits = fromSessions.some((agent) => isWait(agent.state));
  const sessionWorks = fromSessions.some((agent) => agent.state === "working");
  const live = fromSessions.map(weighIn);
  const known = new Set(live.map((agent) => agent.session));
  const idle: LaneAgent[] = rows
    .filter((row) => row.path === project.path && row.phase === "idle" && row.running !== false && on(row.agent) && !known.has(row.id))
    .map((row) => weighIn({ key: row.id, session: row.id, agent: row.agent, state: "idle", since: row.since, tool: null, helpers: 0, bg: row.background ?? null }));
  for (const term of project.terminals) {
    const report = reports.get(term.id);
    const stand = report && !told.has(term.id) && agentTab(term) ? weigh(null, report, null) : null;
    if (report && stand) live.push({ key: `tab:${term.id}`, session: null, agent: report.agent, state: stand.state, since: stand.since, tool: null, helpers: 0, tab: term.id, heard: true });
  }
  const tabWaits = live.some((agent) => agent.tab !== undefined && isWait(agent.state));
  const tabWorks = live.some((agent) => agent.tab !== undefined && agent.state === "working");
  const first = agentsOn.value[0] ?? "claude";
  if (project.claude && !sessionWaits && !tabWaits && on(first)) {
    live.push({ key: `turn:${project.path}`, session: null, agent: first, state: project.claude.kind, since: project.claude.at, tool: null, helpers: 0 });
  }
  if (project.claudeWorking && !sessionWorks && !tabWorks && on(first)) {
    live.push({ key: `work:${project.path}`, session: null, agent: first, state: "working", since: null, tool: null, helpers: 0 });
  }
  return [...live, ...idle].sort((a, b) => agentRank(a) - agentRank(b));
}

/** What an agent's light is called on the road: the title of the board card its session holds (with
 * its agent; of several, the one given last, as core/board.rs follows them), else the session's name
 * (`custom-title`, else `ai-title`), else its agent's. */
export function agentTitle(agent: Pick<LaneAgent, "agent" | "session">, cards: readonly Card[], rows: readonly SessionRow[]): string {
  const session = agent.session;
  if (session) {
    const card = cards
      .filter((each) => each.column === "claude" && each.session === session)
      .reduce<Card | null>((last, each) => (!last || (each.givenAt ?? 0) >= (last.givenAt ?? 0) ? each : last), null);
    if (card?.title.trim()) return card.title.trim();
    const title = rows.find((row) => row.id === session)?.title?.trim();
    if (title) return title;
  }
  return agentName(agent.agent);
}

/* ---------- the tower ---------- */

/** Where a lane stands in the tower, 0 first: an agent waits on you, the server crashed, cards wait
 * for your review, an agent works, a lap runs, the server runs, an agent sits idle, nothing. */
export function towerRank(lane: Lane, lapRuns: boolean): number {
  if (lane.agents.some((agent) => isWait(agent.state))) return 0;
  if (lane.serving === "crashed") return 1;
  if (lane.reviews.length) return 2;
  if (lane.agents.some((agent) => agent.state === "working")) return 3;
  if (lapRuns) return 4;
  if (lane.serving === "running" || lane.serving === "starting") return 5;
  if (lane.agents.some((agent) => agent.state === "idle")) return 6;
  return 7;
}

/** The tower's order: by rank; the waits by what they wait with (a permission before a question
 * before a finished turn); within each, the list's own order. `lapping`: the paths a lap runs in. */
export function towerOrder(lanes: readonly Lane[], lapping: ReadonlySet<string>): Lane[] {
  const key = (lane: Lane): number => {
    const rank = towerRank(lane, lapping.has(lane.path));
    if (rank > 0) return rank * 10;
    return Math.min(...lane.agents.filter((agent) => isWait(agent.state)).map((agent) => WAIT_RANK[agent.state as WaitKind]));
  };
  return lanes
    .map((lane, index) => ({ lane, index, key: key(lane) }))
    .sort((a, b) => a.key - b.key || a.index - b.index)
    .map((entry) => entry.lane);
}

/* ---------- the radio ---------- */

/** A call on the radio: an agent waiting on you, a crashed server, a card to review, a command that
 * waits for your go-ahead. `at`: since when (null when not known). */
export type RadioItem =
  | { key: string; kind: WaitKind; lane: Lane; agent: LaneAgent; at: number | null }
  | { key: string; kind: "crash"; lane: Lane; at: number | null }
  | { key: string; kind: "review"; lane: Lane; card: Card; at: number }
  | { key: string; kind: "held"; lane: Lane; command: CommandView; at: number | null };

/**
 * What calls for you, in the order it is answered: the waits (a permission, a question, a finished
 * turn; the oldest first within each), the crashes, the cards in review (the oldest first), the
 * commands held. A finished turn whose card already waits for review is that card's call alone.
 * `crashes`: when each lane's server crashed, when known.
 */
export function radioItems(lanes: readonly Lane[], crashes: ReadonlyMap<string, number> = new Map()): RadioItem[] {
  const reviewed = new Set(lanes.flatMap((lane) => lane.reviews.map((card) => card.session)).filter(Boolean));
  const waits: RadioItem[] = [];
  const crashed: RadioItem[] = [];
  const reviews: RadioItem[] = [];
  const held: RadioItem[] = [];
  for (const lane of lanes) {
    for (const agent of lane.agents) {
      if (!isWait(agent.state)) continue;
      if (agent.state === "finished" && agent.session && reviewed.has(agent.session)) continue;
      waits.push({ key: `wait:${agent.key}`, kind: agent.state, lane, agent, at: agent.since });
    }
    if (lane.serving === "crashed") crashed.push({ key: `crash:${lane.path}`, kind: "crash", lane, at: crashes.get(lane.path) ?? null });
    for (const card of lane.reviews) reviews.push({ key: `review:${card.id}`, kind: "review", lane, card, at: card.movedAt });
    for (const command of lane.project.commands) {
      if (command.held) held.push({ key: `held:${lane.path}:${command.id}`, kind: "held", lane, command, at: command.startedAt });
    }
  }
  const older = (a: RadioItem, b: RadioItem): number => (a.at ?? Infinity) - (b.at ?? Infinity);
  waits.sort((a, b) => WAIT_RANK[a.kind as WaitKind] - WAIT_RANK[b.kind as WaitKind] || older(a, b));
  reviews.sort(older);
  return [...waits, ...crashed, ...reviews, ...held];
}

/* ---------- the fuel and what is ahead ---------- */

/** An agent's fuel as the Overview tells it: what is left of the limit that leads (the 5-hour
 * window, else the week), when it refills, and when it runs dry first at the pace so far.
 * `schedulable`: a card can be told to wait for that refill (lib/start: `refillAt`). */
export type AgentFuel = { agent: Agent; lead: UsageWindow; left: number; refill: number | null; dry: number | null; empty: boolean; schedulable: boolean };

export function agentFuel(agent: Agent, limits: UsageState | null | undefined, schedulable: boolean, at: number): AgentFuel | null {
  const lead = leadOf(limits, at);
  if (!lead) return null;
  const run = pace(lead, limits?.fetchedAt ?? at);
  const dry = run.kind === "out" && run.emptyAt > at ? run.emptyAt : null;
  return { agent, lead, left: left(lead.used), refill: lead.resetsAt, dry, empty: run.kind === "empty", schedulable };
}

/** A moment ahead on the road: a lap's next run, an agent's refill, the moment its fuel runs dry. */
export type AheadItem =
  | { key: string; kind: "lap"; at: number; lap: LapView; agent: Agent | null }
  | { key: string; kind: "refill"; at: number; agent: Agent; cards: number }
  | { key: string; kind: "dry"; at: number; agent: Agent; refill: number }
  /** A calendar's meeting (lib/meetings), at its start: one under way stays until it ends. */
  | { key: string; kind: "meet"; at: number; meeting: Meeting };

/** A lap whose next run is drawn: on, not paused, and of an agent that is on (or a script's). */
export function lapAhead(lap: LapView, on: (agent: Agent) => boolean): boolean {
  return lap.on && !lap.paused && lap.nextAt !== null && (!hasAgent(lap.kind) || on(lapAgent(lap)));
}

/** A lap's newest run that ended and whose result hasn't been opened yet (among its last ten): it
 * stays on the road as finished until its result is opened (lib/night/road), and opening the lap
 * opens it (window/overview/acts). Null while none waits to be read. */
export function unreadRun(lap: LapView): (RunMark & { result: RunResult }) | null {
  for (let i = lap.last.length - 1; i >= 0; i--) {
    const mark = lap.last[i];
    if (mark.unread && mark.result !== null) return mark as RunMark & { result: RunResult };
  }
  return null;
}

/** What is ahead, the soonest first: the laps' next runs, each agent's refill (with the cards that
 * wait for it), the fuel running dry before it, and the calendar's meetings not over. */
export function aheadItems(
  list: readonly LapView[],
  fuels: readonly AgentFuel[],
  waiting: readonly Card[],
  at: number,
  on: (agent: Agent) => boolean,
  meets: readonly Meeting[] = [],
): AheadItem[] {
  const out: AheadItem[] = [];
  for (const meeting of meets) {
    if (meeting.end > at) out.push({ key: `meet:${meeting.id}`, kind: "meet", at: meeting.start, meeting });
  }
  for (const lap of list) {
    if (lapAhead(lap, on) && (lap.nextAt ?? 0) > at) out.push({ key: `lap:${lap.id}`, kind: "lap", at: lap.nextAt as number, lap, agent: hasAgent(lap.kind) ? lapAgent(lap) : null });
  }
  for (const fuel of fuels) {
    if (fuel.refill === null || fuel.refill <= at) continue;
    const cards = waiting.filter((card) => agentOf(card.schedule?.start.agent) === fuel.agent && !card.schedule?.line).length;
    out.push({ key: `refill:${fuel.agent}`, kind: "refill", at: fuel.refill, agent: fuel.agent, cards });
    if (fuel.dry !== null && fuel.dry < fuel.refill) out.push({ key: `dry:${fuel.agent}`, kind: "dry", at: fuel.dry, agent: fuel.agent, refill: fuel.refill });
  }
  return out.sort((a, b) => a.at - b.at);
}

/** How a card up next is given from the Overview: as its project starts its sessions, as the
 * Board's own Give gives it (what a card was started with last is for giving it again once its
 * session closed, not for a card up next). */
export function trayChoice(project: Project | null): AgentStartChoice | null {
  // A newer Pitwall's agent: none is picked here, and the core refuses the give (`give_start`).
  return projectForeign(project) ? null : projectAgentChoice(project);
}

/* ---------- today's spans ---------- */

/** A stretch of today an agent worked in a project, from the day's file. */
export type PastSpan = { start: number; end: number; agent: Agent };

/** Each project's worked stretches today, and when its server last crashed. */
export type DayMarks = { spans: Map<string, PastSpan[]>; crashes: Map<string, number> };

export function dayMarks(day: DaySummary | null): DayMarks {
  const spans = new Map<string, PastSpan[]>();
  const crashes = new Map<string, number>();
  for (const project of day?.projects ?? []) {
    const agents = new Map(project.sessions.map((session) => [session.id, session.agent]));
    spans.set(
      project.path,
      project.work.map((span) => ({ start: span.start, end: span.end, agent: (span.session && agents.get(span.session)) || "claude" })),
    );
    if (project.crashes.length) crashes.set(project.path, Math.max(...project.crashes));
  }
  return { spans, crashes };
}

/** Today's file, as last asked for (lib/night asks while the road is drawn, once a minute). */
export const today = ref<DayMarks>({ spans: new Map(), crashes: new Map() });

let asking = false;

/** Asks the core for today's file; an answer that doesn't come leaves what was there. */
export async function loadToday(): Promise<void> {
  if (asking) return;
  asking = true;
  try {
    const summary = await api.daySummary(null);
    // Kept for the Today page too, which shows it at once (lib/dayCache).
    keepDay(null, summary);
    today.value = dayMarks(summary);
  } catch {
    // Kept as it was.
  } finally {
    asking = false;
  }
}

/* ---------- put together from the stores ---------- */

const listed = computed(() => snapshot.value?.projects ?? []);

/** The road's lanes, in the list's own order (a lane never moves under the eye; the tower orders
 * them), and last, behind its line, the projects folder's while something of it is open. */
export const lanes = computed<Lane[]>(() => {
  const rows = sessions.value?.sessions ?? [];
  const cards = board.value ?? [];
  const out: Lane[] = listed.value.filter(onRoad).map((project) => ({
    path: project.path,
    name: project.name,
    project,
    serving: serving(project),
    agents: laneAgents(project, rows, agentOn),
    reviews: cards.filter((card) => card.path === project.path && card.column === "review"),
  }));
  const root = rootLane(rootPlace.value, rows, agentOn);
  if (root) out.push(root);
  return out;
});

/** The laps of a listed project, and every lap the core sent. */
export const lapList = computed<LapView[]>(() => laps.value?.laps ?? []);

/** The lanes a lap runs on right now, by path. */
export const lapping = computed(() => {
  const running = lapList.value.filter((lap) => lap.running);
  return new Set(lanes.value.filter((lane) => running.some((lap) => lapOn(lap.place, lane))).map((lane) => lane.path));
});

export const tower = computed(() => towerOrder(lanes.value, lapping.value));

export const radio = computed(() => radioItems(lanes.value, today.value.crashes));

/** Each agent that is on, with a reading, in the core's order: Claude first. The road and
 * what is ahead show every one's refill; the fuel panel, `shownFuels`. */
export const fuels = computed<AgentFuel[]>(() => {
  const at = now.value;
  const out: AgentFuel[] = [];
  for (const agent of AGENT_IDS) {
    if (!agentOn(agent)) continue;
    const part = partOf(agent);
    const each = agentFuel(agent, part.fuel(fuel.value)?.limits, part.refill(fuel.value, at) !== null, at);
    if (each) out.push(each);
  }
  return out;
});

/** The cards up next that wait for their moment, of the lanes' projects: parked before their
 * refill's gate, or (their refill come) in the line given one by one. */
export const waiting = computed<Card[]>(() => {
  const paths = new Set(lanes.value.map((lane) => lane.path));
  return (board.value ?? []).filter((card) => card.column === "queued" && card.schedule && paths.has(card.path) && agentOn(agentOf(card.schedule.start.agent)));
});

/** `agent`'s fuel shows in the Overview's fuel panel, as Settings › Agents says: on until the user turns it off. */
function fuelShown(agent: Agent): boolean {
  const settings = snapshot.value?.settings;
  return (agent === "claude" ? settings?.fuelInOverview : settings?.agents?.[agent]?.fuelInOverview) !== false;
}

/** The fuel panel's agents: the ones the user didn't hide there. */
export const shownFuels = computed(() => fuels.value.filter((fuel) => fuelShown(fuel.agent)));

export const ahead = computed(() => aheadItems(lapList.value, fuels.value, waiting.value, now.value, agentOn, meetings.value));

/** The cards up next of the lanes' projects, not told to wait: the tray, to drive onto their lane. */
export const tray = computed<Card[]>(() => {
  const paths = new Set(lanes.value.map((lane) => lane.path));
  // A card a newer Pitwall gave to an agent this one doesn't know is given only from the Board,
  // with an agent picked for it there: the tray's give would start its project's agent.
  return (board.value ?? []).filter((card) => card.column === "queued" && !card.schedule && !card.foreignAgent && paths.has(card.path));
});

/** A card's agent on the tray: the one its give would start. */
export function trayAgent(card: Card): Agent {
  const project = listed.value.find((entry) => entry.path === card.path) ?? null;
  return agentOf(trayChoice(project)?.agent);
}
