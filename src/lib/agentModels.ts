// The models of an agent that is asked for them (`caps.asksModels`: Antigravity's `agy models`,
// Codex's `model/list`), as its own CLI lists them, through the core's `agent_models`. Read the
// first time a picker shows them and again by the next picker once an hour old (as the core holds
// them) or half a minute after a refusal; the list at hand stays meanwhile. Ids and names are the
// agent's own words, shown as they come.

import { reactive } from "vue";
import { api } from "./store";
import type { Agent } from "./types";

type AgentModel = { id: string; name: string };
type Reading = { state: "idle" | "reading" | "read" | "failed"; list: AgentModel[]; at: number };

const HOLD_MS = 60 * 60_000;
const RETRY_MS = 30_000;

const readings = reactive(new Map<Agent, Reading>());

/** Asks the core for `agent`'s list, once at a time. */
function read(agent: Agent): void {
  const list = readings.get(agent)?.list ?? [];
  if (readings.get(agent)?.state === "reading") return;
  readings.set(agent, { state: "reading", list, at: Date.now() });
  api
    .agentModels(agent)
    .then((pairs) => readings.set(agent, { state: "read", list: pairs.map(([id, name]) => ({ id, name })), at: Date.now() }))
    .catch(() => readings.set(agent, { state: "failed", list, at: Date.now() }));
}

/** The ids `agent` lists, empty until it answered; asks for them when they are due. */
export function askedModels(agent: Agent): string[] {
  const now = readings.get(agent);
  const age = Date.now() - (now?.at ?? 0);
  // Asked after the render that wanted it, never inside it.
  if (!now || (now.state === "read" && age > HOLD_MS) || (now.state === "failed" && age > RETRY_MS)) queueMicrotask(() => read(agent));
  return heldModels(agent);
}

/** The ids `agent` last listed, asking nothing. */
export function heldModels(agent: Agent): string[] {
  return (readings.get(agent)?.list ?? []).map((model) => model.id);
}

/** A model's name as `agent` gives it; an id the list doesn't hold (yet) shows as itself. */
export function askedModelName(agent: Agent, id: string): string {
  return readings.get(agent)?.list.find((model) => model.id === id)?.name ?? id;
}
