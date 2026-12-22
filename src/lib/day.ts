// The day's timeline as numbers and text: spans, the hours shown, the blocks on each lane and
// their tooltips. No component state; what reads the language (`clock`, `duration`, `t`) follows it.

import { partOf } from "./agentParts";
import { agentOf } from "./agents";
import { AGENT_ORDER, agentKey } from "./format";
import { compactText, percentText } from "./fuel";
import { language, t } from "./i18n";
import type { Agent, DayProject, DaySession, DaySpan, DaySpend, DaySummary, ProjectSpend } from "./types";

export const HOUR = 3_600_000;
/** The timeline shows at least this many hours. */
const MIN_HOURS = 8;

export type Tip = { title: string; detail: string; tone: "claude" | "server" | "crash" | "plain" };
/** `at`: when it starts, the order the keyboard steps through a lane in. */
export type Block = { key: string; kind: "server" | "work" | "wait" | "commit" | "crash"; at: number; style: Record<string, string>; text: string; tip: Tip };
/** The hours the timeline shows, whole ones: from `from` to `to`, `hours` of them. */
export type TimeRange = { from: number; to: number; hours: number };
/** An hour on the axis; only the major ones that aren't under the now marker have a label. */
export type Tick = { at: number; left: string; label: string; major: boolean };
/** A project's lane: how long it was busy (overlaps once), that as text, what happened on it.
 * `tokens` Claude's, beside its week share; `codexTokens` Codex's, apart (empty without any), its
 * week's share (`codexWeek`) beside them where Claude's leave the room. */
export type Lane = { project: DayProject; time: number; total: string; tokens: string; week: string; codexTokens: string; codexWeek: string; blocks: Block[] };
/** One of the day's figures. `agent`: an agent's share of its week, in that agent's colour. */
export type Figure = { label: string; value: string; agent?: Agent; hint?: string };
/** Claude, live: waiting on you (a notification not read yet) or working; `text` says which. */
/** An agent right now: working or waiting on you, `done` when the wait is a turn that ended. */
export type Live = { phase: "waiting" | "working"; text: string; done?: boolean };
/** A project's part of the bar of where the time went. */
export type SplitPart = { path: string; name: string; grow: number; share: string; color: string; tip: Tip };

/* ---------- days ---------- */

/** The local day `at` falls on, `YYYY-MM-DD`. */
export function dayName(at: number): string {
  const d = new Date(at);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}

/* ---------- formats ---------- */

/** One time formatter per language, made on first use: a day has hundreds of times to show. */
const clocks = new Map<string, Intl.DateTimeFormat>();

/** `14:05`, in the app's language. */
export function clock(at: number): string {
  const locale = language.value;
  let format = clocks.get(locale);
  if (!format) {
    format = new Intl.DateTimeFormat(locale, { hour: "2-digit", minute: "2-digit", hourCycle: "h23" });
    clocks.set(locale, format);
  }
  return format.format(at);
}

/** `09:12 – 17:40`. */
export function clockRange(start: number, end: number): string {
  return `${clock(start)} – ${clock(end)}`;
}

export function duration(ms: number): string {
  if (ms <= 0) return "—";
  const minutes = Math.round(ms / 60_000);
  if (minutes < 1) return t("time.lessThanMinute");
  const hours = Math.floor(minutes / 60);
  return hours ? t("time.duration", { hours, minutes: String(minutes % 60).padStart(2, "0") }) : t("time.durationMinutes", { minutes });
}

/** `duration`, with the days of a span a day long or more: `5 d 2 h` (a week's refill), never
 * `122 h 00 min`. */
export function longDuration(ms: number): string {
  const hours = Math.floor(Math.round(ms / 60_000) / 60);
  if (hours < 24) return duration(ms);
  return t("time.durationDays", { days: Math.floor(hours / 24), hours: hours % 24 });
}

/* ---------- spans ---------- */

/** How long `spans` cover together, overlaps counted once. */
export function covered(spans: DaySpan[]): number {
  let total = 0;
  let from = 0;
  let to = -Infinity;
  for (const span of [...spans].sort((a, b) => a.start - b.start)) {
    if (span.start > to) {
      if (to > from) total += to - from;
      from = span.start;
      to = span.end;
    } else {
      to = Math.max(to, span.end);
    }
  }
  if (to > from) total += to - from;
  return total;
}

export function sum(spans: DaySpan[]): number {
  return spans.reduce((total, span) => total + span.end - span.start, 0);
}

export function spansOf(project: DayProject): DaySpan[] {
  return [...project.work, ...project.wait, ...project.server];
}

/** First and last moment anything happened in `projects`. */
export function bounds(projects: DayProject[]): [number, number] | null {
  let lo = Infinity;
  let hi = -Infinity;
  for (const project of projects) {
    for (const span of spansOf(project)) {
      lo = Math.min(lo, span.start);
      hi = Math.max(hi, span.end);
    }
    for (const at of [...project.commits.map((c) => c.at), ...project.crashes]) {
      lo = Math.min(lo, at);
      hi = Math.max(hi, at);
    }
  }
  return Number.isFinite(lo) ? [lo, hi] : null;
}

/* ---------- the timeline ---------- */

/** Whole hours around what happened (and now, today), at least MIN_HOURS of them. */
export function timeRange(d: DaySummary | null): TimeRange | null {
  if (!d) return null;
  const span = bounds(d.projects);
  const hours = Math.round((d.end - d.start) / HOUR);
  let lo = span ? span[0] : d.today ? d.now : d.start + 9 * HOUR;
  let hi = span ? span[1] : lo;
  if (d.today) {
    lo = Math.min(lo, d.now);
    hi = Math.max(hi, d.now);
  }
  let from = Math.max(0, Math.floor((lo - d.start) / HOUR));
  let to = Math.min(hours, Math.ceil((hi - d.start) / HOUR) + (d.today ? 1 : 0));
  if (to - from < MIN_HOURS) {
    to = Math.min(hours, from + MIN_HOURS);
    from = Math.max(0, to - MIN_HOURS);
  }
  return { from: d.start + from * HOUR, to: d.start + to * HOUR, hours: to - from };
}

/** Where `at` falls across the range, 0–100. */
export function pct(at: number, r: TimeRange | null): number {
  if (!r) return 0;
  return Math.min(100, Math.max(0, ((at - r.from) / (r.to - r.from)) * 100));
}

function place(start: number, end: number, r: TimeRange | null): Record<string, string> {
  const left = pct(start, r);
  return { left: `${left}%`, width: `${Math.max(pct(end, r) - left, 0.25)}%` };
}

/**
 * The hour marks: labels spaced to fit the axis's `width` (px; 0 before it is measured) and
 * stepping aside for the now marker, at `now` while today is shown.
 */
export function hourTicks(r: TimeRange | null, width: number, now: number | null): Tick[] {
  if (!r) return [];
  const perHour = width ? width / r.hours : 60;
  const step = [1, 2, 3, 4, 6].find((hours) => hours * perHour >= 46) ?? 6;
  return Array.from({ length: r.hours + 1 }, (_, i) => {
    const at = r.from + i * HOUR;
    const major = i % step === 0;
    const underNow = now !== null && (Math.abs(at - now) / HOUR) * perHour < 50;
    return { at, left: `${pct(at, r)}%`, label: major && !underNow ? clock(at) : "", major };
  });
}

function sessionTitle(project: DayProject, id: string | undefined): string {
  return project.sessions.find((s) => s.id === id)?.title ?? "";
}

/** The agent of a span's session: Claude's for one with no session, as a day written before there
 * were agents has them. */
function spanAgent(project: DayProject, id: string | undefined): Agent {
  return project.sessions.find((s) => s.id === id)?.agent ?? "claude";
}

/** Whether the day names its agents: Claude isn't the only one on (`many`: lib/format namesAgent),
 * or another worked or waited that day. A day of Claude's alone, with Claude alone on, reads as it
 * always did. */
export function namesAgents(projects: DayProject[], many: boolean): boolean {
  return many || projects.some((p) => p.sessions.some((s) => !partOf(agentOf(s.agent)).bare));
}

/** How long each agent worked (`which` "wait": waited on you) in some projects, in the count's
 * order: Claude's always, another's when it did at all. */
function workedBy(projects: DayProject[], which: "work" | "wait" = "work"): Array<{ agent: Agent; ms: number; any: boolean }> {
  return AGENT_ORDER.flatMap((agent) => {
    const spans = projects.flatMap((p) => p[which].filter((span) => spanAgent(p, span.session) === agent));
    return partOf(agent).emptyDay || spans.length ? [{ agent, ms: sum(spans), any: spans.length > 0 }] : [];
  });
}

/** An agent's tokens in a project that day, when it used any, with their share of that agent's
 * week: each agent's apart (D8). */
export function tokensOf(p: DayProject, agent: Agent): ProjectSpend | null {
  const spend = partOf(agent).projectSpend(p);
  return spend?.tokens ? spend : null;
}

/** What happened on a project's lane, each with its place and tooltip. */
export function blocks(project: DayProject, r: TimeRange | null): Block[] {
  const list: Block[] = [];
  const range = (span: DaySpan): string => clockRange(span.start, span.end);

  project.server.forEach((span, i) =>
    list.push({ key: `s${i}`, kind: "server", at: span.start, style: place(span.start, span.end, r), text: "", tip: { title: t("day.tip.server", { duration: duration(span.end - span.start) }), detail: range(span), tone: "server" } }),
  );

  // A session's name on the first of its blocks in a row; the next blocks are the same work.
  let last: string | undefined;
  project.work.forEach((span, i) => {
    const title = sessionTitle(project, span.session);
    const text = span.session !== last ? title : "";
    last = span.session;
    list.push({
      key: `w${i}`,
      kind: "work",
      at: span.start,
      style: place(span.start, span.end, r),
      text,
      tip: { title: t(agentKey("day.tip.work", spanAgent(project, span.session)), { duration: duration(span.end - span.start) }), detail: title ? `${range(span)} · ${title}` : range(span), tone: "claude" },
    });
  });

  project.wait.forEach((span, i) => {
    const title = sessionTitle(project, span.session);
    const minutes = Math.round((span.end - span.start) / 60_000);
    list.push({
      key: `a${i}`,
      kind: "wait",
      at: span.start,
      style: place(span.start, span.end, r),
      text: minutes >= 1 ? t("time.durationMinutes", { minutes }) : "",
      tip: { title: t(agentKey("day.tip.wait", spanAgent(project, span.session)), { duration: duration(span.end - span.start) }), detail: title ? `${range(span)} · ${title}` : range(span), tone: "claude" },
    });
  });

  project.commits.forEach((commit, i) =>
    list.push({ key: `c${i}`, kind: "commit", at: commit.at, style: { left: `${pct(commit.at, r)}%` }, text: "", tip: { title: t("day.tip.commit", { time: clock(commit.at) }), detail: commit.subject, tone: "plain" } }),
  );

  project.crashes.forEach((at, i) =>
    list.push({ key: `x${i}`, kind: "crash", at, style: { left: `${pct(at, r)}%` }, text: "✕", tip: { title: t("day.tip.crash", { time: clock(at) }), detail: "", tone: "crash" } }),
  );

  return list;
}

export function lane(project: DayProject, r: TimeRange | null, spend: DaySpend | null = null, codexSpend: DaySpend | null = null): Lane {
  const time = covered(spansOf(project));
  const tokens = tokensOf(project, "claude");
  const codex = tokensOf(project, "codex");
  return {
    project,
    time,
    // A project with an agent's tokens alone that day has nothing else to count.
    total: time ? duration(time) : project.commits.length || !(tokens || codex) ? t("day.commitCount", { count: project.commits.length }) : "",
    tokens: tokens ? tokenText(tokens.tokens) : "",
    week: tokens ? weekText(tokens.week, spend?.estimated ?? false) : "",
    codexTokens: codex ? tokenText(codex.tokens) : "",
    codexWeek: codex && !tokens ? weekText(codex.week, codexSpend?.estimated ?? false) : "",
    blocks: blocks(project, r),
  };
}

/* ---------- totals ---------- */

/** `17.2M`, `17,2 Mn`: as the Fuel page counts tokens. */
export function tokenText(count: number): string {
  return compactText(count, language.value);
}

/** A share of the week's limit: a tenth of a percent under 10 %, `≈` when it was worked out; empty
    when the limit wasn't read. */
export function weekText(value: number | null, estimated: boolean): string {
  if (value === null) return "";
  const lang = language.value;
  const text = value > 0 && value < 0.05 ? t("day.under", { value: percentText(0.1, lang, 1) }) : percentText(value, lang, value < 10 ? 1 : 0);
  return estimated ? t("day.estimated", { value: text }) : text;
}

/** Whether the day has an agent's tokens to show. */
function spent(spend: DaySpend | null): spend is DaySpend {
  return !!spend && spend.tokens > 0;
}

/** The day's figures, over every project; Claude's tokens when it used any, `codex`'s apart, each
    with its week's share beside them when that is known, and why no project has a part of it on a
    day known to be of more than one account. Each agent that worked that day has its
    own line of how long; while the day names its agents (`agents`), each that waited on you its own
    line of that, and the tokens and the shares their agent's name (D8). */
export function dayTotals(projects: DayProject[], spend: DaySpend | null = null, codex: DaySpend | null = null, agents = false): Figure[] {
  const waited = agents
    ? workedBy(projects, "wait").map(({ agent, ms }) => ({ label: t(agentKey("day.claudeWaited", agent)), value: duration(ms) }))
    : [{ label: t("day.waitedOnYou"), value: duration(sum(projects.flatMap((p) => p.wait))) }];
  const totals: Figure[] = [
    { label: t("day.active"), value: duration(covered(projects.flatMap(spansOf))) },
    ...workedBy(projects).map(({ agent, ms }) => ({ label: t(agentKey("day.claudeWorked", agent)), value: duration(ms) })),
    ...waited,
    { label: t("day.commits"), value: String(projects.reduce((n, p) => n + p.commits.length, 0)) },
  ];
  const used = (agent: Agent, of: DaySpend): void => {
    totals.push({ label: t(agents ? agentKey("day.claudeTokens", agent) : "day.tokens"), value: tokenText(of.tokens) });
    const share = weekText(of.week, of.estimated);
    if (share) totals.push({ label: t(agents ? agentKey("day.claudeWeekShare", agent) : "day.weekShare"), value: share, agent, hint: of.undivided ? t("day.weekShareMain") : undefined });
  };
  if (spent(spend)) used("claude", spend);
  if (agents && spent(codex)) used("codex", codex);
  return totals;
}

/** One project's figures; an empty `value` is shown as a dash. Claude's tokens when the day has
    any, the project's or not; `codex`'s apart the same way; each with the project's part of the
    week's share beside them, when it is known. Each agent that worked there that day has its own
    tile of how long; while the day names its agents (`agents`), each that waited on you there its own
    tile of that, and the tokens and the shares their agent's name. */
export function projectTiles(p: DayProject, spend: DaySpend | null = null, codex: DaySpend | null = null, agents = false): Array<Figure & { note: string }> {
  const server = covered(p.server);
  const waited = agents
    ? workedBy([p], "wait").map(({ agent, ms, any }) => ({ label: t(agentKey("day.claudeWaited", agent)), value: any ? duration(ms) : "", note: "" }))
    : [{ label: t("day.waitedOnYou"), value: p.wait.length ? duration(sum(p.wait)) : "", note: "" }];
  const tiles: Array<Figure & { note: string }> = [
    ...workedBy([p]).map(({ agent, ms, any }) => ({ label: t(agentKey("day.claudeWorked", agent)), value: any ? duration(ms) : "", note: "" })),
    ...waited,
    { label: t("day.serverUp"), value: server ? duration(server) : "", note: p.crashes.length ? t("day.crashCount", { count: p.crashes.length }) : "" },
    { label: t("day.commits"), value: p.commits.length ? String(p.commits.length) : "", note: "" },
  ];
  const used = (agent: Agent, of: DaySpend): void => {
    const own = tokensOf(p, agent);
    tiles.push({ label: t(agents ? agentKey("day.claudeTokens", agent) : "day.tokens"), value: own ? tokenText(own.tokens) : "", note: "" });
    const share = own ? weekText(own.week, of.estimated) : "";
    if (share) tiles.push({ label: t(agents ? agentKey("day.claudeWeekShare", agent) : "day.weekShare"), value: share, note: "", agent });
  };
  if (spent(spend)) used("claude", spend);
  if (agents && spent(codex)) used("codex", codex);
  return tiles;
}

/** `part`'s width in a session's bar of work and waiting, as a CSS percentage. */
export function sessionShare(part: number, session: DaySession): string {
  const whole = session.work + session.wait;
  return whole ? `${(part / whole) * 100}%` : "0%";
}

/* ---------- where the time went ---------- */

/** Project colours, picked at random for now: from the path, so a project keeps its colour.
    Hues far apart, and none of Claude's orange, the server's green or a crash's red: tokens
    (styles/tokens.css), each theme with its own six. */
const PALETTE = ["var(--data-1)", "var(--data-2)", "var(--data-3)", "var(--data-4)", "var(--data-5)", "var(--data-6)"];

function hash(text: string): number {
  let h = 2166136261;
  for (let i = 0; i < text.length; i++) {
    h ^= text.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  return h >>> 0;
}

/** Each project its colour; two projects of the day never share one while the palette lasts. */
export function projectColors(paths: string[]): Map<string, string> {
  const taken = new Set<number>();
  const map = new Map<string, string>();
  for (const path of [...paths].sort()) {
    let at = hash(path) % PALETTE.length;
    for (let i = 0; i < PALETTE.length && taken.has(at); i++) at = (at + 1) % PALETTE.length;
    taken.add(at);
    map.set(path, PALETTE[at]);
  }
  return map;
}

/** Each project's share of the day's time, as its lane counts it. */
export function timeSplit(lanes: Lane[], colors: Map<string, string>, percent: Intl.NumberFormat): SplitPart[] {
  const parts = lanes.filter((lane) => lane.time > 0);
  const whole = parts.reduce((total, lane) => total + lane.time, 0);
  return parts.map((lane) => {
    const share = percent.format(lane.time / whole);
    return {
      path: lane.project.path,
      name: lane.project.name,
      grow: lane.time / whole,
      share,
      color: colors.get(lane.project.path) ?? PALETTE[0],
      tip: { title: lane.project.name, detail: `${lane.total} · ${share}`, tone: "plain" },
    };
  });
}
