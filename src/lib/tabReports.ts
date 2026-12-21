import type { Agent, ProgramReport, TerminalView } from "./types";

/** Where an agent stands, as a tab's tick and a lane's light draw it: at work since, waiting on
 * you (on a permission, a question, or a finished turn not looked at yet) since, or idle. */
export type Stand = { state: "working" | "permission" | "asking" | "finished" | "idle"; since: number | null; tool: string | null };

/**
 * A session's stand with what the program in its tab last said of itself (OSC 7501, core
 * `ProgramView`) weighed in: the report counts only when it came after the stand's `since`, and
 * only for the agent it named. A wait the session tells already keeps its own words (the hook's
 * tool); a newer `blocked` is a wait on a permission or a question, a newer `working` is at work,
 * and a newer `idle` or `done` ends a turn at work or a dialog (Esc), never a finished turn not
 * looked at. With no session to weigh (`stand` null) a report tells a wait or a turn at work alone.
 * A display only: the core decides nothing by it.
 */
export function weigh(stand: Stand | null, report: ProgramReport | undefined, agent: Agent | null): Stand | null {
  if (!report || (agent !== null && report.agent !== agent)) return stand;
  if (stand && stand.since !== null && report.at <= stand.since) return stand;
  const asks = stand?.state === "permission" || stand?.state === "asking";
  switch (report.state) {
    case "blocked":
      return asks ? stand : { state: report.kind === "question" ? "asking" : "permission", since: report.at, tool: null };
    case "working":
      return stand?.state === "working" ? stand : { state: "working", since: report.at, tool: null };
    default:
      if (!stand) return null;
      return stand.state === "working" || asks ? { state: "idle", since: report.at, tool: null } : stand;
  }
}

/** The reports of `terms` worth weighing, by tab: of the agents that are on (`on`). */
export function tabReports(terms: readonly TerminalView[], on: (agent: Agent) => boolean): Map<number, ProgramReport> {
  const reports = new Map<number, ProgramReport>();
  for (const term of terms) {
    if (term.program && on(term.program.agent)) reports.set(term.id, term.program);
  }
  return reports;
}

/** Whether a tab may stand for an agent no session of it tells of: one opened for an agent (a shell
 * tab's program is shown on the session it runs alone). */
export function agentTab(term: TerminalView): boolean {
  return term.kind !== "shell" && term.kind !== "chat";
}
