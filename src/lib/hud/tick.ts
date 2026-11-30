// A project's row as the kit's state words (`data-state`, `data-agent`): the canvas's WORLD.stateOf,
// read from what the app's list already holds. A wait comes first, then a crash, a turn to look at, a
// turn under way, the server, an idle session.

import { rowAgent } from "../format";
import type { Project } from "../types";

export type ProjectTick = { state: "wait" | "crash" | "review" | "work" | "warn" | "run" | "idle" | "off"; agent: string | undefined };

export function projectTick(project: Project): ProjectTick {
  const agent = rowAgent(project) ?? undefined;
  const turn = project.claude?.kind;
  if (turn === "permission" || turn === "asking") return { state: "wait", agent };
  if (project.status === "crashed") return { state: "crash", agent: undefined };
  if (turn === "finished") return { state: "review", agent };
  if (project.claudeWorking) return { state: "work", agent };
  if (project.status === "running") return { state: project.issue ? "warn" : "run", agent: undefined };
  if (project.status === "busy") return { state: "run", agent: undefined };
  return { state: "off", agent: undefined };
}
