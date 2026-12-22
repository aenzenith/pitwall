// How a session is started from Pitwall: with which model, in which mode and, for a board card,
// when. The lists offered are the core's (`AgentInfo.models`, `AgentInfo.modes`: each agent's own,
// src-tauri/src/start.rs, which takes nothing else), named as each agent names them
// (lib/agentParts); a project's own start, and what the Fuel reading says of a model's week and of
// the refill. Pure but for the language (`t`).

import { agentInfo, agentOf, agentOn, agentsOn } from "./agents";
import { askedModels, heldModels } from "./agentModels";
import { partOf, projectPart, type StartPart } from "./agentParts";
import { clockText, current, left, LOW_LEFT, percentText } from "./fuel";
import { t } from "./i18n";
import { projectSettings } from "./projectSettings";
import type { Agent, AgentStartChoice, ClaudeStart, Fuel, Project, UsageWindow } from "./types";
import { isAgent } from "./types";

/** `agent`'s models and modes as the core offers them (`AgentInfo.models`, `AgentInfo.modes`), its
 * own mode first; empty until the core's first snapshot. */
export function modelsOf(agent: Agent): string[] {
  // An agent whose CLI names its models is asked for them; until it answered, the core's own list.
  const asked = agentInfo(agent)?.caps.asksModels ? askedModels(agent) : [];
  return asked.length ? asked : (agentInfo(agent)?.models ?? []);
}

/** The list a kept model is held against: an agent that is asked for its models has none until it
 * answered, and isn't asked for this (the core looks again as the session starts). */
function modelsKnown(agent: Agent): string[] {
  const info = agentInfo(agent);
  return info?.caps.asksModels ? heldModels(agent) : (info?.models ?? []);
}

export function modesOf(agent: Agent): string[] {
  return agentInfo(agent)?.modes ?? [];
}

/** A model's name, and a mode's, as `agent` names them; no model is the agent's own choice. */
export function modelLabel(agent: Agent, model: string | null | undefined): string {
  return partOf(agent).modelName(model ?? null);
}

export function modeLabel(agent: Agent, mode: string): string {
  return t(partOf(agent).modeKey(mode));
}

/** A word kept in a file as one of `list`; with the list not known yet (no snapshot), as it was
 * kept, so that nothing written before the list came is taken for the agent's own. */
function known(list: string[], word: string | null | undefined): string | null {
  if (!word) return null;
  return list.length === 0 || list.includes(word) ? word : null;
}

/** A start of `agent` as the window says it to the core. */
export function startChoice(agent: Agent, model: string | null, mode: string): AgentStartChoice {
  return partOf(agent).bare ? { model, mode } : { agent, model, mode };
}

/** `agent`'s part of a start as a file keeps it, with every part said: a model that isn't one of
 * its list is the agent's own choice, a mode that isn't is its own (normal). */
export function choiceFor(agent: Agent, part: StartPart): AgentStartChoice {
  return startChoice(agent, known(modelsKnown(agent), part.model), known(modesOf(agent), part.mode) ?? "normal");
}

/** The agent a choice is for: none is Claude. */
export function choiceAgent(choice: AgentStartChoice | null | undefined): Agent {
  return agentOf(choice?.agent);
}

/** How a session of `agent` in `project` starts when nothing else is chosen: its own settings'. */
export function projectChoiceOf(project: Project | null | undefined, agent: Agent): AgentStartChoice {
  return choiceFor(agent, projectPart(project ? projectSettings(project) : null, agent));
}

/** The agent a session of `project` goes to when none is picked: its own settings' while that
 * agent is on, else the first one on (Claude, while it is). The core picks the same
 * (`give_start` in src-tauri/src/core/board.rs). */
export function projectAgent(project: Project | null | undefined): Agent {
  const chosen = agentOf(project ? projectSettings(project).agent : undefined);
  return agentOn(chosen) ? chosen : (agentsOn.value[0] ?? "claude");
}

/** The word of a newer Pitwall's agent `project`'s settings name, none of this version's: nothing
 * starts by the project's agent until one is picked (the core refuses it, `give_start`). */
export function projectForeign(project: Project | null | undefined): string | null {
  const word = project ? projectSettings(project).agent : undefined;
  return word && !isAgent(word) ? word : null;
}

/** How a session of `project` starts when nothing else is chosen: its agent's, as its settings
 * say. */
export function projectAgentChoice(project: Project | null | undefined): AgentStartChoice {
  return projectChoiceOf(project, projectAgent(project));
}

/** A start as the core keeps it (a card's), for the agent it names, with every part said. */
export function agentChoiceOf(start: ClaudeStart | null | undefined): AgentStartChoice {
  const agent = agentOf(start?.agent);
  return choiceFor(agent, partOf(agent).kept(start));
}

/** The model's own week in the reading, as it stands at `now`: the limit named after it
 * (`seven_day_opus`), or a week's limit whose model the API names by that word. Null when the
 * reading has none. */
export function modelWeek(fuel: Fuel | null, model: string, now: number): UsageWindow | null {
  const weeks = (fuel?.limits.usage?.windows ?? []).filter((window) => window.id.startsWith("seven_day_"));
  const named = (window: UsageWindow): boolean => (window.name ?? "").toLowerCase().split(/[^a-z0-9]+/).includes(model);
  const found = weeks.find((window) => window.id === `seven_day_${model}`) ?? weeks.find(named);
  return found ? current(found, now) : null;
}

/** What is left of a model's week, beside its name: `haftasından %38 kaldı`. `tone`: red when
 * little is left (as on the Fuel page), Claude's when under half, plain otherwise. */
export type WeekLeft = { text: string; tone: "low" | "under" | "plain" };

export function weekLeft(fuel: Fuel | null, model: string, now: number, lang: string): WeekLeft | null {
  const week = modelWeek(fuel, model, now);
  if (!week) return null;
  const share = left(week.used);
  return { text: t("start.weekLeft", { share: percentText(share, lang) }), tone: share <= LOW_LEFT ? "low" : share < 50 ? "under" : "plain" };
}

/** When the 5-hour session refills, while the reading knows a moment still ahead; null
 * otherwise (no reading, no session limit, a session that hasn't started or has refilled). */
export function refillAt(fuel: Fuel | null, now: number, agent: Agent = "claude"): number | null {
  return partOf(agent).refill(fuel, now);
}

/** Turkish joins "at" to the time as a suffix that follows the last number as it is read:
 * 16:40'ta, 17:00'de, 9:30'da, 9:05'te. */
function turkishAt(hour: number, minute: number): string {
  // A full hour is read as the hour alone.
  const n = minute === 0 ? hour : minute;
  // bir, iki, üç, dört, beş, altı, yedi, sekiz, dokuz
  const units = ["", "de", "de", "te", "te", "te", "da", "de", "de", "da"];
  // sıfır, on, yirmi, otuz, kırk, elli
  const tens = ["da", "da", "de", "da", "ta", "de"];
  return n % 10 === 0 ? (tens[n / 10] ?? "da") : units[n % 10];
}

/** What a text that names a moment takes: `time` (`16:40`), and the words some languages hang
 * on it: Turkish's suffix (`at`), Spanish's article (`las`, `la` for one o'clock). */
export function timeParams(at: number, lang: string): { time: string; at: string; las: string } {
  const date = new Date(at);
  return { time: clockText(at, lang), at: turkishAt(date.getHours(), date.getMinutes()), las: date.getHours() === 1 ? "la" : "las" };
}

/** The day a Codex moment falls on (`Thu`, `Per`), when it isn't today: its week's refill can be
 * days away. None for Claude's, a few hours away, read by the time alone. */
export function momentDay(at: number, agent: Agent | null | undefined, lang: string, now = Date.now()): string | null {
  if (!partOf(agentOf(agent)).refillsByDay || new Date(at).toDateString() === new Date(now).toDateString()) return null;
  return new Date(at).toLocaleDateString(lang, { weekday: "short" });
}
