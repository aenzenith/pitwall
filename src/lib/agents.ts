// The coding agents as the window sees them (src-tauri/src/agent.rs, the snapshot's `agents`):
// which are on and whether more than one is. With Claude alone on, every place that could name
// an agent looks as it did before there were agents (`multiAgent` false).

import { computed } from "vue";

import { AGENT_PARTS } from "./agentParts";
import { snapshot } from "./store";
import { agentOf } from "./types";
import type { Agent, AgentInfo } from "./types";

export { agentOf };

/** An agent's name: a brand, the same in every language, as the core names it too. */
export function agentName(agent: Agent): string {
  return (AGENT_PARTS[agent] ?? AGENT_PARTS.claude).name;
}

/** Every agent as the core lists them, on or not; empty until the first snapshot. */
export const agents = computed<AgentInfo[]>(() => snapshot.value?.agents ?? []);

/** The agents that are on, in the core's order; Claude alone until the core says otherwise. */
export const agentsOn = computed<Agent[]>(() => {
  const listed = agents.value;
  return listed.length ? listed.filter((agent) => agent.on).map((agent) => agent.id) : ["claude"];
});

/** More than one agent is on: the places that name an agent show which. */
export const multiAgent = computed(() => agentsOn.value.length > 1);

export function agentInfo(agent: Agent): AgentInfo | null {
  return agents.value.find((info) => info.id === agent) ?? null;
}

export function agentOn(agent: Agent): boolean {
  return agentsOn.value.includes(agent);
}

/** What a place of the window gives an agent, by what the core says it can do (agent.rs's `Caps`):
 * a tab of its own (`start`); a card, a lap in a tab or a project's agent, which wait on its turns
 * (`Caps::follows`: started, told of by its hook, opened again); a chat; Delta; a run in the
 * background (a lap's there, a mail's draft). */
export type AgentUse = "tab" | "cards" | "chat" | "assistant" | "background";

/** `agent` can be given `use`. Before the first snapshot, as before there were agents: Claude can. */
export function agentCan(agent: Agent, use: AgentUse): boolean {
  const caps = agentInfo(agent)?.caps;
  if (!caps) return agent === "claude" && !agents.value.length;
  if (use === "tab") return caps.start;
  if (use === "cards") return caps.start && caps.hook && caps.resume;
  if (use === "chat") return caps.chat;
  // A core before Delta had a cap of its own ran it on every agent with a chat.
  if (use === "assistant") return caps.assistant ?? caps.chat;
  return caps.background;
}

/** The agents on that can be given `use`, in the core's order. */
export function agentsFor(use: AgentUse): Agent[] {
  return agentsOn.value.filter((agent) => agentCan(agent, use));
}
