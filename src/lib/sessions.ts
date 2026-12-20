// The Sessions page as numbers and text: which section a session sits in and in what order, what
// its status line says, where it runs, its spend and its hours. No component state; what reads
// the language (`t`, `clock`, `duration`) follows it.

import { duration, HOUR, type TimeRange } from "./day";
import { ago, editorName } from "./format";
import { compactText, modelName, moneyText } from "./fuel";
import { fuzzy } from "./fuzzy";
import { t, type Key } from "./i18n";
import { stamp } from "./period";
import { partOf } from "./agentParts";
import { agentOf } from "./types";
import type { Agent, Project, SessionOrigin, SessionRow, SessionSpan, TerminalView, Turn } from "./types";

/** The list's sections, top to bottom. `open`: running, nothing going on, nothing unseen. */
export type Section = "waiting" | "working" | "open" | "ended";
export const SECTIONS: Section[] = ["waiting", "working", "open", "ended"];

/** The page's filter tabs, and the sections each shows. */
export type Filter = "all" | "waiting" | "working" | "ended";
export const FILTERS: Array<{ id: Filter; label: Key; sections: Section[] }> = [
  { id: "all", label: "sessions.filter.all", sections: SECTIONS },
  { id: "waiting", label: "sessions.filter.waiting", sections: ["waiting"] },
  { id: "working", label: "sessions.filter.working", sections: ["working"] },
  { id: "ended", label: "sessions.filter.ended", sections: ["ended"] },
];

export const SECTION_LABELS: Record<Section, Key> = {
  waiting: "sessions.section.waiting",
  working: "sessions.section.working",
  open: "sessions.section.open",
  ended: "sessions.section.ended",
};

export function sectionOf(row: SessionRow): Section {
  return row.phase === "idle" ? "open" : row.phase;
}

/** Its name, else the project's with the id's first part: `paddock · 9bb85e86`. */
export function sessionTitle(row: SessionRow): string {
  return row.title || `${row.project} · ${row.id.slice(0, 8)}`;
}

/* ---------- order ---------- */

/** Waits that block (a permission prompt, a question) come before a finished turn. */
export const WAIT_RANK: Record<Turn["kind"], number> = { permission: 0, asking: 1, finished: 2 };

function lastSpanEnd(row: SessionRow): number | null {
  const spans = row.today?.spans ?? [];
  return spans.length ? Math.max(...spans.map((span) => span.end)) : null;
}

/** When it last did something: its last span's end, else when its phase began. */
export function lastActive(row: SessionRow): number | null {
  return lastSpanEnd(row) ?? row.since ?? row.turn?.at ?? null;
}

/** When an ended session ended. */
export function endedAt(row: SessionRow): number | null {
  return row.since ?? lastSpanEnd(row) ?? row.turn?.at ?? null;
}

/** Earliest first, unknown last. */
function earlier(a: number | null, b: number | null): number {
  return (a ?? Infinity) - (b ?? Infinity);
}

/** Latest first, unknown last. */
function later(a: number | null, b: number | null): number {
  return (b ?? -Infinity) - (a ?? -Infinity);
}

const ORDER: Record<Section, (a: SessionRow, b: SessionRow) => number> = {
  // What blocks first, then whoever has waited longest.
  waiting: (a, b) => WAIT_RANK[a.turn?.kind ?? "finished"] - WAIT_RANK[b.turn?.kind ?? "finished"] || earlier(a.turn?.at ?? null, b.turn?.at ?? null),
  // Working longest first.
  working: (a, b) => earlier(a.since, b.since),
  // The latest active first.
  open: (a, b) => later(lastActive(a), lastActive(b)),
  // The latest ended first.
  ended: (a, b) => later(endedAt(a), endedAt(b)),
};

/** The sections shown, each with its sessions' ids in order; empty ones left out. A group of the
 * user's (O10, lib/sessionsMeta) is a section of its own, before the states, holding its sessions
 * whatever their state. */
export type LayoutSection = { section: Section; ids: string[] } | { section: "group"; ids: string[]; group: { id: string; name: string } };
export type Layout = LayoutSection[];

/** A section's key: its state's name, or its group's. */
export function sectionKey(group: LayoutSection): string {
  return group.section === "group" ? `group:${group.group.id}` : group.section;
}

/** In a group, by state (the list's sections' order), then as each state orders its own. */
function byState(a: SessionRow, b: SessionRow): number {
  const [sa, sb] = [sectionOf(a), sectionOf(b)];
  return SECTIONS.indexOf(sa) - SECTIONS.indexOf(sb) || (sa === sb ? ORDER[sa](a, b) : 0) || a.id.localeCompare(b.id);
}

export function layout(rows: SessionRow[], sections: Section[] = SECTIONS, groups: Array<{ id: string; name: string; sessions: string[] }> = []): Layout {
  const shown = rows.filter((row) => sections.includes(sectionOf(row)));
  // A session in more than one group sits in the first.
  const inGroup = new Map<string, string>();
  for (const group of groups) for (const id of group.sessions) if (!inGroup.has(id)) inGroup.set(id, group.id);
  const grouped: Layout = groups
    .map((group) => ({
      section: "group" as const,
      group: { id: group.id, name: group.name },
      ids: shown.filter((row) => inGroup.get(row.id) === group.id).sort(byState).map((row) => row.id),
    }))
    .filter((group) => group.ids.length);
  const states: Layout = sections
    .map((section) => ({
      section,
      ids: shown
        .filter((row) => !inGroup.has(row.id) && sectionOf(row) === section)
        .sort((a, b) => ORDER[section](a, b) || a.id.localeCompare(b.id))
        .map((row) => row.id),
    }))
    .filter((group) => group.ids.length);
  return [...grouped, ...states];
}

/**
 * `next`, with the places of `frozen` kept (a row under the pointer or the keyboard never moves):
 * a session stays in its section and place whatever its state does meanwhile, even out of the
 * filter's sections, while it is in `present` (default: `next`); a new one joins the end of its
 * section, a gone one leaves. The groups come first, as `next` orders them.
 */
export function keepOrder(frozen: Layout, next: Layout, present: Set<string> = new Set(next.flatMap((group) => group.ids))): Layout {
  const placed = new Set<string>();
  const ids = new Map<string, string[]>();
  const heads = new Map<string, LayoutSection>();
  for (const group of frozen) {
    const kept = group.ids.filter((id) => present.has(id));
    kept.forEach((id) => placed.add(id));
    ids.set(sectionKey(group), kept);
    heads.set(sectionKey(group), group);
  }
  for (const group of next) {
    const key = sectionKey(group);
    // A group renamed meanwhile goes by its new name.
    heads.set(key, group);
    const fresh = group.ids.filter((id) => !placed.has(id));
    if (fresh.length) ids.set(key, [...(ids.get(key) ?? []), ...fresh]);
  }
  const groupKeys = [...next, ...frozen].filter((group) => group.section === "group").map(sectionKey);
  const order = [...new Set([...groupKeys, ...SECTIONS])];
  return order.flatMap((key) => {
    const list = ids.get(key);
    const head = heads.get(key);
    return list?.length && head ? [{ ...head, ids: list }] : [];
  });
}

/** What bringing a session up does, as its button and menu say it: an ended one opens again in a
 * Pitwall terminal, and so does a Codex one outside Pitwall's tabs wherever it runs; a Claude one
 * running where Pitwall can't reach only has the project's window come up; the rest come up where
 * they run (one that has just stopped: in a Pitwall terminal, opened again). */
export function bringKeys(row: SessionRow): { label: Key; title: Key } {
  const reopen = { label: "sessions.action.reopenTerminal", title: "sessions.action.reopenTitle" } as const;
  if (row.phase === "ended" || (!partOf(agentOf(row.agent)).seenElsewhere && row.origin.kind !== "pitwall")) return reopen;
  if (runsElsewhere(row)) return { label: "common.openInEditor", title: unlinkedEditor(row.origin) ? "sessions.unlinked.body" : "sessions.elsewhere.body" };
  return { label: "sessions.action.bringUp", title: "sessions.action.bringUpTitle" };
}

/** Matches `q` (trimmed, lower case) by its name or its project's (a whole path would match
 * nearly anything). */
export function matches(row: SessionRow, q: string): boolean {
  return !q || !!(fuzzy(sessionTitle(row), q) ?? fuzzy(row.project, q));
}

/* ---------- status ---------- */

/** `hot`: waiting on you (Claude's colour); `live`: working; `quiet`: open or ended. */
export type Status = { text: string; tone: "hot" | "live" | "quiet" };

/** How long, at least "< 1 min". */
function lasting(ms: number): string {
  return duration(Math.max(ms, 1));
}

/** The row's status: `Bash wants permission · 3 min`, `Working for 6 min`, `Ended · 19:12` (with
 * its day, when that isn't today: `Ended · 2 Oct 19:12`). */
export function statusLine(row: SessionRow, now: number): Status {
  switch (row.phase) {
    case "waiting": {
      const turn = row.turn;
      if (!turn) return { text: t("sessions.status.waiting"), tone: "hot" };
      const at = turn.at ?? row.since;
      // Without a time, the wait's kind alone.
      if (!at) return { text: t(({ finished: "claude.finished", asking: "claude.asking", permission: "claude.permission" } as const)[turn.kind]), tone: "hot" };
      const wait = lasting(now - at);
      if (turn.kind === "permission") {
        return { text: row.tool ? t("sessions.status.permissionTool", { tool: row.tool, duration: wait }) : t("sessions.status.permission", { duration: wait }), tone: "hot" };
      }
      if (turn.kind === "asking") return { text: t("sessions.status.asking", { duration: wait }), tone: "hot" };
      return { text: t("sessions.status.finished", { ago: ago(at, now) }), tone: "hot" };
    }
    case "working":
      return { text: row.since ? t("sessions.status.working", { duration: lasting(now - row.since) }) : t("claude.working"), tone: "live" };
    case "idle": {
      const at = lastActive(row);
      // Its process was ended to free memory (core/rest.rs); it is idle all the same.
      if (row.resting) return { text: at ? t("sessions.status.resting", { ago: ago(at, now) }) : t("sessions.status.restingNow"), tone: "quiet" };
      return { text: at ? t("sessions.status.idle", { ago: ago(at, now) }) : t("sessions.status.idleNow"), tone: "quiet" };
    }
    case "ended": {
      const at = endedAt(row);
      return { text: at ? t("sessions.status.ended", { time: stamp(at, now) }) : t("sessions.status.endedNow"), tone: "quiet" };
    }
  }
}

/* ---------- where it runs ---------- */

export type OriginIcon = "pitwall" | "editor" | "terminal" | "external" | "info";

/** `short` for the row (a VS Code window by its name when that isn't the project's), `long` for
 * the details and the row's tooltip; `icon` null: none. */
export type OriginView = { icon: OriginIcon | null; short: string; long: string };

/** Where a session of `agent` runs, as the row and the details name it. Codex's is known only in
 * the tabs and chats Pitwall started it in: any other it was seen running in is "elsewhere" (one
 * never seen running, as for Claude, unknown). */
export function originView(origin: SessionOrigin, project: string, editor: string | undefined, agent: Agent = "claude"): OriginView {
  if (!partOf(agent).seenElsewhere && origin.kind !== "pitwall" && origin.kind !== "chat" && origin.kind !== "unknown") {
    const text = t("sessions.origin.elsewhere");
    return { icon: null, short: text, long: text };
  }
  const app = editorName(editor);
  switch (origin.kind) {
    case "pitwall":
    case "chat": {
      const text = t("sessions.origin.pitwall");
      return { icon: "pitwall", short: text, long: text };
    }
    case "vscodeTab":
      return { icon: "editor", short: origin.window && origin.window !== project ? origin.window : app, long: t("sessions.origin.window", { editor: app, window: origin.window }) };
    case "vscodeTerminal": {
      const terminal = t("sessions.origin.editorTerminal", { editor: app });
      return { icon: "terminal", short: origin.window && origin.window !== project ? origin.window : terminal, long: t("sessions.origin.window", { editor: terminal, window: origin.window }) };
    }
    case "terminal": {
      const text = origin.app || t("sessions.origin.terminal");
      return { icon: "terminal", short: text, long: text };
    }
    case "other": {
      if (unlinkedEditor(origin)) return { icon: "editor", short: app, long: t("sessions.origin.vscodeUnlinked", { editor: app }) };
      const text = t("sessions.origin.other");
      return { icon: "external", short: text, long: origin.entrypoint ? `${text} · ${origin.entrypoint}` : text };
    }
    case "unknown": {
      return { icon: "info", short: t("sessions.origin.unknown"), long: t("sessions.origin.unknownLong") };
    }
  }
}

/** A Claude Code tab in an editor window without the extension: no window record names it, so it
 * can't be brought up there. */
export function unlinkedEditor(origin: SessionOrigin): boolean {
  return origin.kind === "other" && origin.entrypoint === "claude-vscode";
}

/**
 * Running somewhere Pitwall can't reach into (a terminal app, the SDK…): bringing it up only
 * brings up the project's window, as a running session is never opened a second time. One whose
 * process is gone, its row not ended yet, isn't there any more: it opens again in a Pitwall
 * terminal.
 */
export function runsElsewhere(row: SessionRow): boolean {
  return row.phase !== "ended" && row.running === true && (row.origin.kind === "terminal" || row.origin.kind === "other");
}

/** The Pitwall terminal it runs (or ran) in, while that tab is still open. */
export function sessionTerminal(row: SessionRow, projects: Project[]): TerminalView | null {
  const origin = row.origin;
  if (origin.kind !== "pitwall") return null;
  for (const project of projects) {
    const found = project.terminals.find((terminal) => terminal.id === origin.terminal);
    if (found) return found;
  }
  return null;
}

/** How long before a question or permission still open a look stops (the core's `PROMPT_LEAD_MS`). */
export const PROMPT_LEAD_MS = 8_000;

/** Whether a turn that ended at `at` stays unseen through a look, held back by a question or
 * permission still open in a running session of the project (`rows`: the sessions as listed). */
export function heldBack(at: number, where: string, rows: SessionRow[]): boolean {
  return rows.some(
    (other) =>
      other.running !== false &&
      other.phase === "waiting" &&
      (other.turn?.kind === "asking" || other.turn?.kind === "permission") &&
      (other.path ?? other.folder) === where &&
      other.turn.at - PROMPT_LEAD_MS < at,
  );
}

/** A session that waits on you with a finished turn a look would mark seen: what "Mark as seen"
 * marks. An open question or permission prompt keeps waiting until it is answered, and so does a
 * turn that ended after one opened in the project, so it isn't offered there. */
export function finishedWaits(row: SessionRow, rows: SessionRow[] = []): boolean {
  if (row.phase !== "waiting" || (row.turn?.kind ?? "finished") !== "finished") return false;
  return !row.turn || !heldBack(row.turn.at, row.path ?? row.folder, rows);
}

/** Its project's other sessions that wait on you with a finished turn: marking it seen marks them
 * too (seen is kept per project). */
export function othersWaiting(row: SessionRow, rows: SessionRow[]): number {
  const where = row.path ?? row.folder;
  return rows.filter((other) => other.id !== row.id && finishedWaits(other, rows) && (other.path ?? other.folder) === where).length;
}

/**
 * What Claude waits on you with in each listed project, by the project's path: the most pressing
 * of its sessions' waits (a permission prompt, a question, then a finished turn not seen yet).
 * A project where nothing waits has no entry.
 */
export function sessionWaits(rows: SessionRow[]): Map<string, Turn["kind"]> {
  const waits = new Map<string, Turn["kind"]>();
  for (const row of rows) {
    if (row.path === null || row.phase !== "waiting") continue;
    const kind = row.turn?.kind ?? "finished";
    const known = waits.get(row.path);
    if (!known || WAIT_RANK[kind] < WAIT_RANK[known]) waits.set(row.path, kind);
  }
  return waits;
}

/** The command that continues it in a terminal. */
export function resumeCommand(row: SessionRow): string {
  return partOf(agentOf(row.agent)).resumeLine(row.id);
}

/* ---------- spend ---------- */

/** A row's `2.1M · $3.40` (the details say the cost is the API's); just the tokens when none of
 * it has a price; `—` without any. */
export function spendText(spend: SessionRow["spend"], lang: string): string {
  if (!spend || !spend.tokens.total) return "—";
  const tokens = compactText(spend.tokens.total, lang);
  return spend.costUsd > 0 || spend.priced ? `${tokens} · ${moneyText(spend.costUsd, "USD", lang)}` : tokens;
}

/** Its models as people say them, each once: `Opus 5.5, Haiku 4.5`. */
export function modelsText(spend: SessionRow["spend"]): string {
  return [...new Set((spend?.models ?? []).map(modelName))].join(", ");
}

/* ---------- its day ---------- */

/** Whole hours around its spans (and now, while it runs), at least two of them. */
export function sessionRange(spans: SessionSpan[], now: number, live: boolean): TimeRange | null {
  if (!spans.length) return null;
  let lo = Math.min(...spans.map((span) => span.start));
  let hi = Math.max(...spans.map((span) => span.end));
  if (live) {
    lo = Math.min(lo, now);
    hi = Math.max(hi, now);
  }
  const from = new Date(lo);
  from.setMinutes(0, 0, 0);
  const to = new Date(hi);
  if (to.getMinutes() || to.getSeconds() || to.getMilliseconds()) {
    to.setMinutes(0, 0, 0);
    to.setHours(to.getHours() + 1);
  }
  const hours = Math.max(2, Math.round((to.getTime() - from.getTime()) / HOUR));
  return { from: from.getTime(), to: from.getTime() + hours * HOUR, hours };
}
