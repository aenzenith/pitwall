// A project's row as the kit's state words (`data-state`, `data-agent`), the same in every list: the
// bar is the agent's alone (a wait, a turn that ended, a turn under way), and the dev server stands in
// its own dot beside it (serverDot), so neither hides the other (the user's word, 2026-12-01).

import { rowAgent } from "../format";
import type { Project, Turn } from "../types";

export type ProjectTick = { state: "wait" | "crash" | "review" | "work" | "warn" | "run" | "idle" | "off" | undefined; agent: string | undefined };

/** A project's bar: its agent's wait or ended turn, else its turn under way; none without either. */
export function projectTick(project: Project): ProjectTick {
  const agent = rowAgent(project) ?? undefined;
  if (project.claude) return { state: waitTick(project.claude.kind), agent };
  if (project.claudeWorking) return { state: "work", agent };
  return { state: undefined, agent: undefined };
}

/** A project's dev server as the kit's dot (`data-h="dot"`, the sidebar's), the same in every list:
 * green while it runs (amber with an issue), breathing while it starts or stops, red when it
 * crashed, a pale grey when it is stopped. */
export function serverDot(project: Project): { tone: "run" | "warn" | "bad" | "off"; pulse: boolean } {
  if (project.status === "running") return { tone: project.issue ? "warn" : "run", pulse: false };
  if (project.status === "busy") return { tone: "run", pulse: true };
  if (project.status === "crashed") return { tone: "bad", pulse: false };
  return { tone: "off", pulse: false };
}

/** A wait as the kit's tick, the same in every list: a turn that ended is "review" (its agent's
 * capped, still bar), a question or a permission "wait". A session waiting with no turn known
 * waits on a turn that ended, as the sessions' own rule has it (lib/sessions). */
export function waitTick(kind: Turn["kind"] | null | undefined): "wait" | "review" {
  return (kind ?? "finished") === "finished" ? "review" : "wait";
}

/** A live dot's state (an agent working or waiting, `done` when the wait is a turn that ended) as
 * the kit's tick; "idle" when there is none. */
export function liveTick(live: { phase: "waiting" | "working"; done?: boolean } | null | undefined): "wait" | "review" | "work" | "idle" {
  if (!live) return "idle";
  if (live.phase === "working") return "work";
  return live.done ? "review" : "wait";
}
