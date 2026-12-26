// An ACP agent's models by family (Antigravity's): it lists one model a thinking level, each with
// a slug of its own ("gemini-helium-high", "Gemini Helium (High)"), where Claude Code and Codex
// list a model and its levels apart. The window shows the family once and its levels on the effort
// meter; what goes to the chat is always the member's whole slug (`set_model`).

import type { ChatEffort, ChatModelInfo } from "./wire";

/** A thinking level as the meter names it. */
export type Level = Exclude<ChatEffort, "auto"> | "none";

/** The levels from the least to the most. */
const LEVELS: Level[] = ["none", "low", "medium", "high", "xhigh", "max"];

/** The word a model's name ends with, in brackets, for each. */
const WORDS: Record<string, Level> = { none: "none", low: "low", medium: "medium", high: "high", extra: "xhigh", max: "max" };

export type Member = { level: Level; model: ChatModelInfo };
/** A row of the model menu: a family of levels, least first, or one model alone (no members). */
export type Family = { name: string; members: Member[]; model: ChatModelInfo };

function split(model: ChatModelInfo): { name: string; level: Level } | null {
  const match = /^(.+?)\s*\(([^()]+)\)$/.exec(model.displayName?.trim() ?? "");
  const level = match && WORDS[match[2].trim().toLowerCase()];
  return match && level ? { name: match[1], level } : null;
}

/** `models` grouped by family, each where its first member was listed. A model whose name gives no
 * known level, a family of one, and a level listed twice stand on their own under their full name. */
export function familiesOf(models: ChatModelInfo[]): Family[] {
  const named = new Map<string, Member[]>();
  const alone = new Set<string>();
  for (const model of models) {
    const part = split(model);
    if (!part) continue;
    const members = named.get(part.name) ?? [];
    if (members.some((each) => each.level === part.level)) alone.add(model.value);
    else named.set(part.name, [...members, { level: part.level, model }]);
  }
  const out: Family[] = [];
  const done = new Set<string>();
  for (const model of models) {
    const part = alone.has(model.value) ? null : split(model);
    const members = part ? (named.get(part.name) ?? []) : [];
    if (!part || members.length < 2) out.push({ name: model.displayName || model.value, members: [], model });
    else if (!done.has(part.name)) {
      done.add(part.name);
      out.push({ name: part.name, members: [...members].sort((a, b) => LEVELS.indexOf(a.level) - LEVELS.indexOf(b.level)), model });
    }
  }
  return out;
}

/** The family and the level of the model `value`; null for one that stands on its own. */
export function memberOf(families: Family[], value: string | null | undefined): { family: Family; level: Level } | null {
  for (const family of families) {
    const member = family.members.find((each) => each.model.value === value);
    if (member) return { family, level: member.level };
  }
  return null;
}

/** The model a click on `family` picks: its member nearest to `level`, or to medium with none. */
export function nearestMember(family: Family, level: Level | null): ChatModelInfo {
  const wanted = LEVELS.indexOf(level ?? "medium");
  const far = (each: Member) => Math.abs(LEVELS.indexOf(each.level) - wanted);
  return family.members.reduce<Member | null>((best, each) => (best && far(best) <= far(each) ? best : each), null)?.model ?? family.model;
}
