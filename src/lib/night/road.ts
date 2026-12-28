// The night's road as it stands: the Overview's model (lib/overview) in the road's own measures,
// times in its minutes, every lap, card and refill tied to its lane. Worked out when the stores
// change, never per frame: the painter (lib/night/paint) only reads it.

import { computed } from "vue";

import { agentOf, agentOn } from "../agents";
import { blockedSessions } from "../blockedOffer";
import { decidingSessions } from "../canvas";
import { clock, codeOf, failedStep, hostSettings, greenGone, isHidden, runEnd } from "../checkpoint";
import { t } from "../i18n";
import { laneRunText, lapAgent, runWaits } from "../laps";
import { meetings, SERVICE_NAMES } from "../meetings";
import { cardOf, coming } from "../nightShift";
import { fuels, lanes, lapAhead, lapList, lapOn, today, unreadRun, waiting } from "../overview";
import { terminalOrder } from "../panel";
import { paneLayouts } from "../panes";
import { sessions, snapshot } from "../store";
import { minutes, type Road, type RoadArch, type RoadCard, type RoadCi, type RoadDry, type RoadGantry, type RoadGate, type RoadLane, type RoadMeet } from "./paint";
import { tabOrder, tabsShown } from "./tabOrder";

/** Each lane's agents that run in its project's tabs, in the tabs' order (lib/night/tabOrder), by
 * path: the same map while that order holds, so a pane looked at or a tab renamed stirs no road. */
const tabbed = computed<Map<string, string[]>>((was) => {
  const rows = sessions.value?.sessions ?? [];
  const next = new Map<string, string[]>();
  for (const lane of lanes.value) {
    const tabs = tabsShown(lane.project.terminals, terminalOrder.value[lane.path], paneLayouts.value[lane.path]);
    next.set(lane.path, tabOrder(lane.agents, tabs, rows));
  }
  const same = was && was.size === next.size && [...next].every(([path, keys]) => was.get(path)?.join("\n") === keys.join("\n"));
  return same ? was : next;
});

export const road = computed<Road>(() => {
  const order = tabbed.value;
  const list = lanes.value;
  const index = new Map(list.map((lane, i) => [lane.path, i]));
  const marks = today.value;
  const blocked = blockedSessions.value;
  const cuts = new Set((snapshot.value?.cuts ?? []).map((each) => each.session));
  const deciding = decidingSessions.value;

  const roadLanes: RoadLane[] = list.map((lane) => {
    const crashed = marks.crashes.get(lane.path);
    return {
      path: lane.path,
      name: lane.name,
      serving: lane.serving,
      crashedAt: crashed === undefined ? null : minutes(crashed),
      agents: lane.agents.map((agent) => ({ ...agent, since: agent.since === null ? null : minutes(agent.since), bg: agent.bg ? { ...agent.bg, since: minutes(agent.bg.since) } : null, blocked: !!agent.session && blocked.has(agent.session), decides: !!agent.session && deciding.has(agent.session), cut: !!agent.session && cuts.has(agent.session) })),
      tabs: order.get(lane.path) ?? [],
      past: (marks.spans.get(lane.path) ?? []).map((span) => ({ start: minutes(span.start), end: minutes(span.end), agent: span.agent })),
      review: lane.reviews[0]?.id ?? null,
      reviews: lane.reviews.length,
      root: !!lane.root,
    };
  });

  const gates: RoadGate[] = [];
  const gantries: RoadGantry[] = [];
  for (const lap of lapList.value) {
    // A project's job on its lane; the projects folder's on its own while it is on the road.
    const on = list.findIndex((each) => lapOn(lap.place, each));
    const lane = on < 0 ? undefined : on;
    if (lane === undefined) {
      // A lap of no lane (another folder's, or a project the road doesn't show): a gantry over the whole
      // road. Its run under way stands at now; a failed last run, just behind it, and so does one
      // whose result wasn't opened yet; its next, ahead.
      const where = lap.place.kind === "project" ? (lap.project ?? lap.folder) : lap.folder;
      // Its last run that ended (the one under way has no result yet).
      const last = [...lap.last].reverse().find((run) => run.result !== null);
      const failed = last?.result === "failed";
      const unread = unreadRun(lap);
      const base = { lap: lap.id, name: lap.name, where, agent: lapAgent(lap), tool: null, failed };
      if (lap.running) {
        const asks = !!lap.running.asking;
        const wait = runWaits(lap.running);
        gantries.push({ ...base, key: `run:${lap.id}`, kind: wait ? "wait" : "run", at: minutes(lap.running.startedAt), tool: lap.running.permission, asks });
      } else if (failed && last) gantries.push({ ...base, key: `fail:${lap.id}`, kind: "fail", at: minutes(last.due) });
      else if (unread) gantries.push({ ...base, key: `done:${lap.id}`, kind: "done", at: minutes(unread.due), ended: unread.result });
      if (lapAhead(lap, agentOn) && lap.nextAt !== null) gantries.push({ ...base, key: `next:${lap.id}`, kind: "next", at: minutes(lap.nextAt) });
      continue;
    }
    if (lap.running) gates.push({ key: `run:${lap.id}`, lap: lap.id, lane, at: minutes(lap.running.startedAt), name: lap.name, running: true, says: laneRunText(lap.running, lap), ...(runWaits(lap.running) ? { waits: lapAgent(lap) } : {}) });
    else {
      // A run that ended and whose result wasn't opened yet: a gate at its moment, until it is.
      const unread = unreadRun(lap);
      if (unread) gates.push({ key: `done:${lap.id}`, lap: lap.id, lane, at: minutes(unread.due), name: lap.name, running: false, ended: unread.result });
    }
    if (lapAhead(lap, agentOn) && lap.nextAt !== null) gates.push({ key: `next:${lap.id}`, lap: lap.id, lane, at: minutes(lap.nextAt), name: lap.name, running: false });
  }

  // Kontrol noktası: each lane's newest CI run a gate, and each review asked of the user, while its
  // host's "Show on the Overview" is on (lib/checkpoint), but a red run the user hid. Where it stands
  // moves with now (paint: gateAt).
  list.forEach((lane, i) => {
    const code = lane.root ? null : codeOf(lane.path);
    if (!code || hostSettings(code.host)?.overview === false) return;
    for (const ask of code.asks) {
      const ci: RoadCi = { state: "ask", steps: [], head: t("checkpoint.gate.ask", { id: ask.id }), sub: ask.author };
      gates.push({ key: `ci-ask:${lane.path}:${ask.id}`, lap: `ci-ask:${lane.path}:${ask.id}`, lane: i, at: minutes(ask.at), name: "", running: false, ci });
    }
    const run = code.run;
    if (!run || run.state === "stopped" || isHidden(code) || greenGone(code)) return;
    const pr = code.pr ? `#${code.pr.id}` : code.branch;
    const steps = run.steps.map((step) => ({ s: step.state, from: step.started ? minutes(step.started) : undefined, len: step.expected ? step.expected / 60_000 : undefined }));
    const base = { key: `ci:${lane.path}`, lap: `ci:${lane.path}`, lane: i, name: "", running: false };
    if (run.state === "running") {
      const end = runEnd(run);
      const done = run.steps.filter((step) => step.state === "ok").length;
      const head = end ? t("checkpoint.gate.ends", { time: clock(end) }) : t("checkpoint.gate.running");
      gates.push({ ...base, at: minutes(end ?? run.started), ci: { state: "running", steps, head, sub: `${pr} · ${t("checkpoint.gate.jobs", { done, all: run.steps.length })}` } });
    } else if (run.state === "waiting") {
      const done = run.steps.filter((step) => step.state === "ok").length;
      gates.push({ ...base, at: minutes(run.started), ci: { state: "waiting", steps, head: t("checkpoint.gate.waiting"), sub: `${pr} · ${t("checkpoint.gate.jobs", { done, all: run.steps.length })}` } });
    } else if (run.state === "nostart") {
      gates.push({ ...base, at: minutes(run.ended ?? run.started), ci: { state: "nostart", steps: [], head: t("checkpoint.gate.nostart"), sub: `${pr} · ${t("checkpoint.gate.noJobs")}` } });
    } else if (run.state === "failed") {
      const red = failedStep(run);
      gates.push({ ...base, at: minutes(run.ended ?? run.started), ci: { state: "failed", steps, head: t("checkpoint.gate.failed"), sub: red ? `${pr} · ${red.name}` : pr } });
    } else if (run.ended) {
      gates.push({ ...base, at: minutes(run.ended), ci: { state: "ok", steps, head: t("checkpoint.gate.ok"), sub: pr } });
    }
  });

  const cards = waiting.value;
  const arches: RoadArch[] = [];
  const dries: RoadDry[] = [];
  for (const fuel of fuels.value) {
    if (fuel.refill === null) continue;
    const count = cards.filter((card) => agentOf(card.schedule?.start.agent) === fuel.agent && !card.schedule?.line).length;
    arches.push({ agent: fuel.agent, at: minutes(fuel.refill), cards: count, schedulable: fuel.schedulable });
    if (fuel.dry !== null && fuel.dry < fuel.refill) dries.push({ agent: fuel.agent, at: minutes(fuel.dry), refill: minutes(fuel.refill) });
  }

  const parked: RoadCard[] = [];
  const line: RoadCard[] = [];
  for (const card of cards) {
    const lane = index.get(card.path);
    if (lane === undefined || !card.schedule) continue;
    const agent = agentOf(card.schedule.start.agent);
    if (card.schedule.line) line.push({ id: card.id, lane, agent, at: null });
    else parked.push({ id: card.id, lane, agent, at: minutes(card.schedule.at) });
  }

  // The night shift's cards not given yet, each where it is expected (lib/nightShift).
  for (const slot of coming.value) {
    const card = cardOf(slot.id);
    const lane = card && index.get(card.path);
    if (typeof lane === "number" && slot.start !== null) parked.push({ id: slot.id, lane, agent: slot.agent, at: minutes(slot.start) });
  }

  const meets: RoadMeet[] = meetings.value.map((meeting) => ({
    key: `meet:${meeting.id}`,
    id: meeting.id,
    at: minutes(meeting.start),
    end: minutes(meeting.end),
    title: meeting.title,
    service: SERVICE_NAMES[meeting.service],
  }));

  return { lanes: roadLanes, gates, gantries, arches, dries, parked, line, meetings: meets };
});

/** The moment the camera flown to `key` looks at (`lap:<id>`, `refill:<agent>`, `dry:<agent>`,
 * `meet:<id>`; the road's minutes): a lap's coming run (its gate or its gantry), an agent's refill,
 * the moment its fuel runs dry or a meeting's start; null when the road holds none of it. */
export function momentOf(key: string, r: Road = road.value): number | null {
  const [kind, id] = key.split(":");
  const at =
    kind === "lap"
      ? (r.gates.find((gate) => gate.lap === id && !gate.running && !gate.ended)?.at ?? r.gantries.find((each) => each.lap === id && each.kind === "next")?.at)
      : kind === "refill"
        ? r.arches.find((arch) => arch.agent === id)?.at
        : kind === "meet"
          ? r.meetings?.find((meet) => meet.id === id)?.at
          : r.dries.find((dry) => dry.agent === id)?.at;
  return at ?? null;
}

/** The horizons the road is drawn to (hours): the wheel's range. */
export const HOURS_LEAST = 1.5;
export const HOURS_MOST = 12;

/** The least horizon (hours) that keeps a moment `ahead` minutes away on the road with room past it
 * (it stands at four fifths of the way at most); null when even the furthest horizon can't hold it. */
export function hoursFor(ahead: number): number | null {
  const hours = Math.max(HOURS_LEAST, ahead / 60 / 0.8);
  if (hours <= HOURS_MOST) return hours;
  // Nearer the end of the furthest road, the camera stops short of it and still sees the moment.
  return ahead / 60 < HOURS_MOST ? HOURS_MOST : null;
}
