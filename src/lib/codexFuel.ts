// Codex's fuel as the window reads it (codex_usage.rs through the Fuel payload): its part of the
// payload, and when its limit refills. CX5's file.

import { computed, ref } from "vue";

import { partOf } from "./agentParts";
import { agentsOn, multiAgent } from "./agents";
import { fuel } from "./store";
import type { Agent, AgentFuel, AgentsFuel, Fuel } from "./types";

/** The agent picked at the Fuel page's top, with more than one on: kept while the app runs, and
 * set by a click on an agent's fuel alert (`reveal-fuel`). */
export const fuelPicked = ref<Agent>("claude");

/** Codex's part of the Fuel payload: null while Codex is off (or an older core). */
export function codexFuel(fuel: Fuel | null): AgentFuel | null {
  return (fuel as AgentsFuel | null)?.codex ?? null;
}

/** The agents with a part on the Fuel page: Claude, and Codex while it is on and the core sends its. */
export const fuelAgents = computed<Agent[]>(() => agentsOn.value.filter((each) => partOf(each).onFuelPage(fuel.value)));

/** Whose fuel the Fuel page shows, and the sidebar's share beside it: the agent picked while more
 * than one has a part, else the one that has (Claude when none). */
export const fuelShown = computed<Agent>(() => (multiAgent.value && fuelAgents.value.length > 1 && fuelAgents.value.includes(fuelPicked.value) ? fuelPicked.value : (fuelAgents.value[0] ?? "claude")));
