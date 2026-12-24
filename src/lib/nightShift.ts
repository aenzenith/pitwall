// The night shift as the windows know it (src-tauri/src/core/night.rs): its state, the plan being
// made for the next one (this page's memory alone), the guess of when each card runs, and what its
// rows and its list of events say. The core decides everything; nothing here gives a card.

import { getCurrentWindow } from "@tauri-apps/api/window";
import type { UnlistenFn } from "@tauri-apps/api/event";
import { computed, ref } from "vue";

import { accountInUseOf } from "./accounts";
import { agentCan, agentInfo, agentName, agentOf, agentOn } from "./agents";
import { partOf } from "./agentParts";
import { columnCards, folderName } from "./board";
import { duration } from "./day";
import { agentKey } from "./format";
import { clockText, current, left } from "./fuel";
import { language, t, type Key } from "./i18n";
import { agentChoiceOf, choiceAgent, projectAgentChoice, projectForeign } from "./start";
import { api, board, fuel, now, snapshot } from "./store";
import type { Agent, AgentStartChoice, Card, ClaudeStart, UsageWindow } from "./types";
import { cardRequest } from "./panel";

/* ---------- what the core says ---------- */

/** `from`, `to`: minutes into the day; `keep`: percent of each agent's week left alone. */
export type NightRules = { from: number; to: number; keep: number; codex: boolean; moveOn: boolean; awake: boolean; tell: boolean };
export type NightStage = "waiting" | "giving" | "running" | "done" | "back";
export type NightWhy = "notOpened" | "refused" | "crash" | "project" | "busy" | "agent" | "asked" | "refill" | "share" | "noReading" | "off" | "notListed" | "hours" | "stopped";
export type NightAsk = "question" | "permission" | "idle" | "cut";
export type NightItem = {
  card: string;
  path: string;
  start: ClaudeStart;
  stage: NightStage;
  why: NightWhy | null;
  until: number | null;
  givenAt: number | null;
  endedAt: number | null;
  ask: NightAsk | null;
  askedAt: number | null;
  tool: string | null;
  long: boolean;
  cut: { at: number; resets: number | null; told: boolean } | null;
  handed: boolean;
  half: boolean;
  ms: number | null;
  share: number | null;
};
export type NightEvent = {
  at: number;
  kind: "started" | "given" | "handed" | "done" | "asked" | "cut" | "wentOn" | "back" | "left" | "long" | "share" | "away" | "stopping" | "ended";
  card?: string;
  agent?: Agent;
  why?: NightWhy;
  ask?: NightAsk;
  tool?: string;
  until?: number;
  ms?: number;
};
export type NightShift = {
  rules: NightRules;
  starts: number;
  ends: number;
  begun: boolean;
  stopping: boolean;
  ended: number | null;
  seen: boolean;
  items: NightItem[];
  events: NightEvent[];
  /** Percent of each agent's week used meanwhile. */
  spent: Partial<Record<Agent, number>>;
};
export type NightState = { rules: NightRules; shift: NightShift | null; elsewhere: boolean };
export type CardEstimate = { path: string; agent: Agent; ms: number | null; share: number | null };

/** Null until the core answers. */
export const night = ref<NightState | null>(null);
let heard = 0;

/** The main window's, from the start: the morning's summary comes up on whatever page shows. */
export async function connectNight(): Promise<UnlistenFn> {
  const unlisten = await getCurrentWindow().listen<NightState>("night", (event) => {
    heard++;
    night.value = event.payload;
  });
  const before = heard;
  try {
    const state = await api.nightState();
    if (heard === before) night.value = state;
  } catch {
    // The next `night` event fills it.
  }
  return unlisten;
}

/** The shift set or under way; none once it ended. */
export const going = computed(() => (night.value?.shift && night.value.shift.ended === null ? night.value.shift : null));
/** The last one, over. */
export const over = computed(() => (night.value?.shift && night.value.shift.ended !== null ? night.value.shift : null));

/** The board shows the shift in place of its columns; and its summary is asked for again. */
export const nightOpen = ref(false);
export const summaryAsked = ref(false);

/* ---------- the plan ---------- */

export type PlanCard = { id: string; start: AgentStartChoice };

/** The cards picked for the next shift, in their order; null until the plan first opens. */
export const plan = ref<PlanCard[] | null>(null);
/** What the user set for it; null follows the core's (the last shift's). */
export const planRules = ref<NightRules | null>(null);

/** One folder is the other or stands inside it: the core gives such cards one at a time. */
export function meet(a: string, b: string): boolean {
  const parts = (path: string): string[] => path.split(/[\\/]+/).filter(Boolean);
  const [short, long] = [parts(a), parts(b)].sort((x, y) => x.length - y.length);
  return short.every((part, at) => part === long[at]);
}

/** How a card starts at night when nothing else is picked for it: as its Give would. */
export function startOf(card: Card): AgentStartChoice {
  const kept = card.schedule?.start ?? card.start;
  if (kept && agentOn(agentOf(kept.agent))) return agentChoiceOf(kept);
  return projectAgentChoice(snapshot.value?.projects.find((project) => project.path === card.path));
}

const queued = computed<Card[]>(() => (snapshot.value?.projects ?? []).flatMap((project) => columnCards(board.value ?? [], project.path, "queued")));

/** Pitwall can't tell what a session of `agent` does: only its hook would, and it isn't in. */
function unfollowed(agent: Agent): boolean {
  return partOf(agent).toldByHookAlone && agentInfo(agent)?.hook === "missing";
}

/** Codex's hook isn't at work in the account its cards start with: a dialog of theirs goes unseen. */
export function codexUnheard(): boolean {
  const account = accountInUseOf("codex");
  return (account && !account.main ? account.hook : agentInfo("codex")?.hook) !== "working";
}

/** An agent's cards up next are left out of what is offered, since it can't be followed. */
export const leftOut = computed<boolean>(() => queued.value.some((card) => unfollowed(choiceAgent(startOf(card)))));

/** A card the shift can take: up next of a listed project, for an agent Pitwall follows. */
function fits(card: Card): boolean {
  const project = snapshot.value?.projects.find((each) => each.path === card.path);
  if (!project || card.column !== "queued" || card.foreignAgent || (!card.start && projectForeign(project))) return false;
  const agent = choiceAgent(startOf(card));
  return agentOn(agent) && agentCan(agent, "cards") && !unfollowed(agent);
}

/** Every card the shift could take, by project as listed, each as its board orders them. */
export const offered = computed<Card[]>(() => queued.value.filter(fits));

/** One card of each project: a second one is the user's to add. */
export function firstPlan(): PlanCard[] {
  const picked: Card[] = [];
  for (const card of offered.value) if (!picked.some((other) => meet(other.path, card.path))) picked.push(card);
  return picked.map((card) => ({ id: card.id, start: startOf(card) }));
}

/** The plan with the cards that are still up next; one moved or deleted meanwhile is dropped. */
export const planned = computed<Array<PlanCard & { card: Card; second: boolean }>>(() => {
  const cards = new Map(offered.value.map((card) => [card.id, card]));
  const rows: Array<PlanCard & { card: Card; second: boolean }> = [];
  for (const each of plan.value ?? []) {
    const card = cards.get(each.id);
    if (card) rows.push({ ...each, card, second: rows.some((row) => meet(row.card.path, card.path)) });
  }
  return rows;
});

/** A mode in which the agent may stop to ask; one that only reads has nothing to ask for. */
export function mayAsk(start: AgentStartChoice): boolean {
  return start.mode !== "readOnly";
}

/** When a shift set now starts and ends: at once, when its hours run already. On this Mac's clock,
 * so a night the clocks change in keeps its hours. */
export function hoursOf(rules: Pick<NightRules, "from" | "to">, at: number): { from: number; to: number } {
  const next = (after: number, minutes: number): number => {
    const day = new Date(after);
    const on = (days: number): number => new Date(day.getFullYear(), day.getMonth(), day.getDate() + days, Math.floor(minutes / 60), minutes % 60).getTime();
    return on(0) > after ? on(0) : on(1);
  };
  const [from, to] = [next(at, rules.from), next(at, rules.to)];
  return to < from ? { from: at, to } : { from, to: next(from, rules.to) };
}

/* ---------- when each card runs, as far as it can be told ---------- */

/** What is left of an agent now: its week's share, and when its session refills while it is empty. */
export type AgentLeft = { week: number | null; emptyUntil: number | null; refill: number | null; read: boolean };

function windowOf(agent: Agent, id: string, at: number): UsageWindow | null {
  const found = partOf(agent).fuel(fuel.value)?.limits.usage?.windows.find((window) => window.id === id);
  return found ? current(found, at) : null;
}

export function agentLeft(agent: Agent, at: number): AgentLeft {
  const [week, session] = [windowOf(agent, "seven_day", at), windowOf(agent, "five_hour", at)];
  return {
    week: week ? left(week.used) : null,
    emptyUntil: session && session.used >= 99.5 ? session.resetsAt : null,
    refill: session?.resetsAt ?? null,
    read: !!week,
  };
}

/** A card with nothing to tell its time by is drawn this long. */
export const UNKNOWN_MS = 45 * 60_000;

export type SimCard = { id: string; path: string; agent: Agent; ms: number | null; share: number | null };
/** A card in the guess; `start` null: it isn't given, for `why` (null: for the one before it in its
 * folder). */
export type Slot = { id: string; agent: Agent; start: number | null; end: number | null; known: boolean; why: "refill" | "share" | "hours" | "noReading" | null; handed: boolean };
export type SimWorld = {
  from: number;
  to: number;
  keep: number;
  codex: boolean;
  left: Partial<Record<Agent, AgentLeft>>;
  /** Cards at work: their agent and folder are taken until then. */
  busy: Array<{ agent: Agent; path: string; until: number }>;
  /** The same card's time and share with Codex, when it may be handed over. */
  asCodex: (card: SimCard) => { ms: number | null; share: number | null };
};

/** A card at work this long leaves its folder to itself for the night (the core's `LONG_MS`). */
const LONG_MS = 3 * 3_600_000;

/** The order the core would give them in, by the times and shares guessed: each agent one at a
 * time, a folder's cards one after another as they are lined up, whatever agent each is for, and
 * nothing past the share kept or the hours. A card behind one that won't go, or that takes too
 * long, isn't given either. */
export function simulate(cards: SimCard[], world: SimWorld): Slot[] {
  const free = new Map<Agent, number>();
  const taken: Array<{ path: string; until: number }> = [];
  const spent = new Map<Agent, number>();
  for (const each of world.busy) {
    free.set(each.agent, Math.max(free.get(each.agent) ?? 0, each.until));
    taken.push({ path: each.path, until: each.until });
  }

  type Try = { at: number; why: Slot["why"] };
  const earliest = (card: SimCard, agent: Agent): Try => {
    const fuel = world.left[agent];
    if (!fuel?.read) return { at: Infinity, why: "noReading" };
    if (fuel.week !== null && fuel.week - (spent.get(agent) ?? 0) <= world.keep) return { at: Infinity, why: "share" };
    const folder = Math.max(world.from, ...taken.filter((each) => meet(each.path, card.path)).map((each) => each.until));
    const refill = fuel.emptyUntil ?? 0;
    const at = Math.max(folder, free.get(agent) ?? 0, refill);
    return { at, why: refill === at && refill > world.from ? "refill" : null };
  };

  const waiting = [...cards];
  const slots = new Map<string, Slot>();
  while (waiting.length) {
    let best: { card: SimCard; agent: Agent; at: number; why: Slot["why"]; handed: boolean } | null = null;
    for (const [i, card] of waiting.entries()) {
      if (waiting.slice(0, i).some((before) => meet(before.path, card.path))) continue;
      const own = earliest(card, card.agent);
      let next = { card, agent: card.agent, ...own, handed: false };
      const hands = world.codex && card.agent === "claude" && (own.why === "refill" || own.why === "share");
      if (hands) {
        const other = earliest(card, "codex");
        if (other.at < own.at) next = { card, agent: "codex", ...other, handed: true };
      }
      if (!best || next.at < best.at) best = next;
    }
    if (!best) break;
    waiting.splice(waiting.indexOf(best.card), 1);
    const { card, agent, at, why, handed } = best;
    if (at >= world.to) {
      const held = taken.some((each) => each.until === Infinity && meet(each.path, card.path));
      slots.set(card.id, { id: card.id, agent, start: null, end: null, known: false, why: held ? null : (why ?? "hours"), handed: false });
      taken.push({ path: card.path, until: Infinity });
      continue;
    }
    const takes = handed ? world.asCodex(card) : card;
    const end = at + (takes.ms ?? UNKNOWN_MS);
    free.set(agent, end);
    taken.push({ path: card.path, until: end - at >= LONG_MS ? Infinity : end });
    spent.set(agent, (spent.get(agent) ?? 0) + (takes.share ?? 0));
    slots.set(card.id, { id: card.id, agent, start: at, end, known: takes.ms !== null, why, handed });
  }
  return cards.flatMap((card) => slots.get(card.id) ?? []);
}

export const estimates = ref<CardEstimate[]>([]);

export async function loadEstimates(): Promise<void> {
  try {
    estimates.value = await api.nightEstimates();
  } catch {
    // Unknown, then.
  }
}

export function estimateOf(path: string, agent: Agent): { ms: number | null; share: number | null } {
  return estimates.value.find((each) => each.path === path && each.agent === agent) ?? { ms: null, share: null };
}

/** The guess for `cards` between two moments, with what is left of the agents now. */
export function guess(cards: Array<{ id: string; path: string; agent: Agent }>, span: { from: number; to: number }, rules: Pick<NightRules, "keep" | "codex">, busy: SimWorld["busy"] = []): Slot[] {
  const agents: Agent[] = [...new Set<Agent>([...cards.map((card) => card.agent), "codex"])].filter(agentOn);
  return simulate(
    cards.map((card) => ({ ...card, ...estimateOf(card.path, card.agent) })),
    {
      ...span,
      keep: rules.keep,
      codex: rules.codex && agentOn("codex"),
      left: Object.fromEntries(agents.map((agent) => [agent, agentLeft(agent, now.value)])),
      busy,
      asCodex: (card) => estimateOf(card.path, "codex"),
    },
  );
}

/** The shift's cards not given yet, with when each is expected: the road's, and the live tracks'. */
export const coming = computed<Slot[]>(() => {
  const shift = going.value;
  if (!shift || shift.stopping) return [];
  const at = Math.max(now.value, shift.starts);
  const agent = (item: NightItem): Agent => agentOf(item.start.agent);
  const busy = shift.items.filter((item) => (item.stage === "running" || item.stage === "giving") && !item.ask).map((item) => {
    const until = Math.max(now.value + 60_000, (item.givenAt ?? now.value) + (estimateOf(item.path, agent(item)).ms ?? UNKNOWN_MS));
    return { agent: agent(item), path: item.path, until: Math.max(until, item.cut?.resets ?? 0) };
  });
  // A folder whose card waits on the user takes no more tonight.
  const shut = shift.items.filter((item) => item.ask || item.half || item.long);
  // Nor does one whose earlier card came back.
  const behind = (at: number, path: string): boolean => shift.items.slice(0, at).some((other) => other.stage === "back" && meet(other.path, path));
  const cards = shift.items.filter((item, i) => item.stage === "waiting" && !behind(i, item.path) && !shut.some((other) => meet(other.path, item.path)));
  return guess(
    cards.map((item) => ({ id: item.card, path: item.path, agent: agent(item) })),
    { from: at, to: shift.ends },
    shift.rules,
    busy,
  );
});

/* ---------- words ---------- */

export function cardOf(id: string | undefined): Card | null {
  return (id && board.value?.find((card) => card.id === id)) || null;
}

export function titleOf(id: string | undefined): string {
  return cardOf(id)?.title ?? t("night.cardGone");
}

export function projectName(path: string): string {
  return snapshot.value?.projects.find((project) => project.path === path)?.name ?? folderName(path);
}

export function minutesText(minutes: number): string {
  return `${String(Math.floor(minutes / 60)).padStart(2, "0")}:${String(minutes % 60).padStart(2, "0")}`;
}

const clock = (at: number): string => clockText(at, language.value);
const lasted = (ms: number): string => duration(Math.max(ms, 1));

const WAIT_WORDS: Record<NightWhy, Key> = {
  notOpened: "night.why.notOpened",
  refused: "night.why.refused",
  crash: "night.why.crash",
  project: "night.why.project",
  busy: "night.why.busy",
  agent: "night.why.agent",
  asked: "night.why.asked",
  refill: "night.why.refill",
  share: "night.why.share",
  noReading: "night.why.noReading",
  off: "night.why.off",
  notListed: "night.why.notListed",
  hours: "night.why.hours",
  stopped: "night.why.stopped",
};
const ASK_WORDS: Record<NightAsk, Key> = { question: "night.ask.question", permission: "night.ask.permission", idle: "night.ask.idle", cut: "night.ask.cut" };

/** Why a card isn't given, in a few words. */
export function whyText(why: NightWhy, until: number | null = null): string {
  return why === "refill" && until !== null ? t("night.why.refillAt", { time: clock(until) }) : t(WAIT_WORDS[why]);
}

/** Still in the agent's hands and stopped at the user: what the summary puts first. */
export function waitsOnUser(item: NightItem): boolean {
  return item.stage === "running" && (item.ask !== null || (item.cut !== null && night.value?.shift?.ended !== null)) && cardOf(item.card)?.column === "claude";
}

export type ItemLook = { icon: "check" | "bell" | "clock" | "play" | "skip"; tone: "ok" | "wait" | "live" | "quiet"; text: string };

/** What a card's row says while the shift runs, and after. */
export function itemLook(item: NightItem, at: number): ItemLook {
  const column = cardOf(item.card)?.column;
  switch (item.stage) {
    case "waiting":
      return { icon: "clock", tone: "quiet", text: item.why && item.why !== "agent" ? whyText(item.why, item.until) : t("night.why.agent") };
    case "giving":
      return { icon: "play", tone: "live", text: t("night.giving") };
    case "back":
      return { icon: "skip", tone: "quiet", text: whyText(item.why ?? "refused") };
    case "done": {
      const time = lasted(item.ms ?? 0);
      if (item.half) return { icon: "skip", tone: "wait", text: t("night.half") };
      return { icon: "check", tone: "ok", text: t(column === "done" ? "night.closed" : "night.review", { duration: time }) };
    }
    case "running": {
      // After the shift the board alone knows it reached review.
      if (column === "review" || column === "done") return { icon: "check", tone: "ok", text: t(column === "done" ? "night.closed" : "night.review", { duration: lasted((cardOf(item.card)?.movedAt ?? at) - (item.givenAt ?? at)) }) };
      if (item.ask) return { icon: "bell", tone: "wait", text: t(ASK_WORDS[item.ask]) };
      if (item.cut) return { icon: "clock", tone: "wait", text: item.cut.resets ? t("night.cutUntil", { time: clock(item.cut.resets) }) : t("night.cut") };
      return { icon: "play", tone: "live", text: t(item.long ? "night.runningLong" : "night.running", { duration: lasted(at - (item.givenAt ?? at)) }) };
    }
  }
}

const EVENT_ASKS: Record<NightAsk, Key> = { question: "night.event.question", permission: "night.event.permissionUnnamed", idle: "night.event.idle", cut: "night.event.stuck" };

export function eventText(event: NightEvent): string {
  const title = titleOf(event.card);
  const agent = event.agent ?? "claude";
  switch (event.kind) {
    case "started":
      return t("night.event.started");
    case "given":
      return t(agentKey("night.event.given", agent), { title });
    case "handed":
      return t("night.event.handed", { title });
    case "done":
      return t("night.event.done", { title, duration: lasted(event.ms ?? 0) });
    case "asked":
      if (event.ask === "permission" && event.tool) return t("night.event.permission", { title, tool: event.tool });
      return t(EVENT_ASKS[event.ask ?? "question"], { title });
    case "cut":
      return event.until ? t("night.event.cutUntil", { title, time: clock(event.until) }) : t("night.event.cut", { title });
    case "wentOn":
      return t("night.event.wentOn", { title });
    case "back":
      return t(event.why === "crash" ? "night.event.crash" : "night.event.back", { title });
    case "left":
      return t("night.event.left", { title });
    case "long":
      return t("night.event.long", { title });
    case "share":
      return t(agentKey("night.event.share", agent));
    case "away":
      return t("night.event.away", { duration: lasted(event.ms ?? 0) });
    case "stopping":
      return t("night.event.stopping");
    case "ended":
      return t("night.event.ended");
  }
}

/** What a waiting card waits with, in a sentence for the summary. */
export function askSentence(item: NightItem): string {
  const agent = agentOf(item.start.agent);
  const time = clock(item.askedAt ?? item.cut?.at ?? item.givenAt ?? 0);
  if (item.ask === "permission") return item.tool ? t(agentKey("night.wait.permission", agent), { time, tool: item.tool }) : t(agentKey("night.wait.permissionUnnamed", agent), { time });
  if (item.ask === "question") return t(agentKey("night.wait.question", agent), { time });
  if (item.ask === "idle") return t(agentKey("night.wait.idle", agent), { time });
  return t(agentKey("night.wait.cut", agent), { time });
}

/** The agents a shift's cards ran with, in the app's order. */
export function agentsOf(items: NightItem[]): Agent[] {
  const all = items.map((item) => agentOf(item.start.agent));
  return (["claude", "codex", "antigravity"] as Agent[]).filter((agent) => all.includes(agent));
}

export { agentName };

/* ---------- looking through them in the morning ---------- */

/** The cards "Sırayla incele" goes through: as one leaves review, the next is picked on the board. */
export const reviewing = ref<string[]>([]);

export function reviewNext(): void {
  while (reviewing.value.length && cardOf(reviewing.value[0])?.column !== "review") reviewing.value = reviewing.value.slice(1);
  const card = cardOf(reviewing.value[0]);
  if (card) cardRequest.value = { id: card.id, path: card.path };
}

/** A card on its project's board, picked. */
export function showCard(id: string): void {
  const card = cardOf(id);
  if (!card) return;
  nightOpen.value = false;
  cardRequest.value = { id: card.id, path: card.path };
}

/** The session a night card waits in, brought up where it runs; its card when it can't be. */
export function answerNight(item: NightItem): void {
  const card = cardOf(item.card);
  if (!card?.session) return showCard(item.card);
  void api.revealClaude(card.path, card.session).catch(() => showCard(item.card));
}
