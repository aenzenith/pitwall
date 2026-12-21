import { agentOn } from "./agents";
import { chatAgent } from "./chat/agent";
import { peekChat } from "./chat/store";
import { t } from "./i18n";
import { statusLine } from "./sessions";
import { now, sessions } from "./store";
import { agentTab, tabReports, weigh, type Stand } from "./tabReports";
import type { Agent, SessionRow, TerminalView } from "./types";

/** An agent's live state in a tab: at work, or waiting on you; its words for it, and whose it is
 * (the colour of the tab's tick). */
export type TabState = { phase: "waiting" | "working"; text: string; agent: Agent };

/** A session row's stand, for weighing a tab's report against it; none for one that ended. */
function standOf(row: SessionRow): Stand | null {
  if (row.phase === "working") return { state: "working", since: row.since, tool: null };
  if (row.phase === "waiting") return { state: row.turn?.kind ?? "permission", since: row.turn?.at ?? row.since, tool: row.tool };
  if (row.phase === "idle") return { state: "idle", since: row.since, tool: null };
  return null;
}

/** A stand as a tab's state: at work, or waiting on you; nothing when idle. The words are the
 * row's own while the stand is the row's (`own`), else made as the Sessions page makes them. */
function stateOf(stand: Stand | null, agent: Agent, row: SessionRow | null, own: Stand | null): TabState | null {
  if (!stand || stand.state === "idle") return null;
  const phase = stand.state === "working" ? "working" : "waiting";
  const kind = stand.state === "working" ? null : stand.state;
  const told: SessionRow =
    row && stand === own
      ? row
      : ({ ...row, phase, since: stand.since, tool: stand.tool, turn: kind && stand.since !== null ? { kind, at: stand.since } : null } as SessionRow);
  return { phase, text: statusLine(told, now.value).text, agent };
}

/**
 * The agent in each tab, by the terminal's id: at work, or waiting on you (a turn finished and not
 * looked at yet, a question, a permission prompt). Nothing for a tab with neither. Any tab of
 * Pitwall's the sessions name, with what the program in it said of itself weighed in
 * (`tabReports.ts`: a dialog Claude Code opened before its hook could tell, Codex's permission
 * without the hook, a turn Esc ended); of `terms`, an agent's tab no session names tells its
 * program's wait or work, and a chat tells its own state (its frames), where no session row of the
 * hook's tells it. Reactive: read inside a `computed`.
 */
export function tabStates(terms: readonly TerminalView[]): Map<number, TabState> {
  const states = new Map<number, TabState>();
  const reports = tabReports(terms, agentOn);
  const told = new Set<number>();
  for (const row of sessions.value?.sessions ?? []) {
    if (row.origin.kind !== "pitwall") continue;
    const tab = row.origin.terminal;
    const own = standOf(row);
    if (!own) continue;
    told.add(tab);
    const state = stateOf(weigh(own, reports.get(tab), row.agent), row.agent, row, own);
    if (!state) continue;
    // Two in one terminal (one left running in the background): the one that waits on you tells.
    if (state.phase === "working" && states.get(tab)?.phase === "waiting") continue;
    states.set(tab, state);
  }
  for (const term of terms) {
    const report = reports.get(term.id);
    if (!report || told.has(term.id) || !agentTab(term)) continue;
    const state = stateOf(weigh(null, report, null), report.agent, null, null);
    if (state) states.set(term.id, state);
  }
  for (const term of terms) {
    if (term.kind !== "chat" || states.has(term.id)) continue;
    const chat = peekChat(term.id);
    const agent = chatAgent(term);
    const state = chat?.state ?? term.chat?.state;
    if (state === "running") states.set(term.id, { phase: "working", text: t("chat.tab.working"), agent });
    else if (state === "requires_action" || (chat?.pending.length ?? 0) > 0) states.set(term.id, { phase: "waiting", text: t("chat.tab.waiting"), agent });
  }
  return states;
}
