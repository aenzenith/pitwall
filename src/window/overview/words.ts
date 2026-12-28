// What the Overview's panels say of times and numbers: a moment's clock (with its day when it isn't
// today), how long, how long ago, and a translated sentence cut where its value goes so that the
// value can be set apart (a bold number) without a key of its own.

import { clock, longDuration } from "../../lib/day";
import { agentKey, ago } from "../../lib/format";
import { language, t, type Key } from "../../lib/i18n";
import type { LaneAgent } from "../../lib/overview";
import { timeParams } from "../../lib/start";

/** `16:40`; a moment of another day (a Codex week's refill, tomorrow's lap) with its day:
 * `Thu 16:40`. */
export function moment(at: number, now = Date.now()): string {
  const day = dayOf(at, now);
  return day ? `${day} ${clock(at)}` : clock(at);
}

/** A moment's day when it isn't today (`Thu`), else null: set under its clock where a column is
 * too narrow for both. */
export function dayOf(at: number, now = Date.now()): string | null {
  if (new Date(at).toDateString() === new Date(now).toDateString()) return null;
  return new Date(at).toLocaleDateString(language.value, { weekday: "short" });
}

/** A sentence that names a moment (lib/start: `timeParams`): `key` for one today, `dayKey` for one of
 * another day, whose name some languages hang words of its own on ("am Fr um 00:15"). */
export function sayMoment(key: Key, dayKey: Key, at: number, now = Date.now(), params: Record<string, string | number> = {}): string {
  const day = dayOf(at, now);
  return day ? t(dayKey, { ...params, ...timeParams(at, language.value), day }) : t(key, { ...params, ...timeParams(at, language.value) });
}

const tenths = new Map<string, Intl.NumberFormat>();

/** A horizon in hours, to a tenth at most and in the language's own way: `5,3 sa`, `12 h`. */
export function hoursText(hours: number): string {
  const locale = language.value;
  let format = tenths.get(locale);
  if (!format) {
    format = new Intl.NumberFormat(locale, { maximumFractionDigits: 1 });
    tenths.set(locale, format);
  }
  return t("overview.hours", { count: format.format(Math.round(hours * 10) / 10) });
}

/** `14 min`, `1 h 05 min`, `5 d 2 h`. */
export function length(ms: number): string {
  return longDuration(ms);
}

/** `3 min ago`. */
export function since(at: number, now: number): string {
  return ago(at, now);
}

/**
 * A sentence cut around its value: `[before, value, after]`. The value is the first place `value`
 * shows in the sentence (a count's digits, a share); not found, the whole sentence comes first.
 */
export function around(text: string, value: string): [string, string, string] {
  const at = value ? text.indexOf(value) : -1;
  if (at < 0) return [text, "", ""];
  return [text.slice(0, at), value, text.slice(at + value.length)];
}

/** A sentence with a stand-in for its value, cut where the value goes: for a value that isn't a
 * number the sentence's own words would never hold (`{value} left` → `["", "left"]`). */
export function cut(key: Key, param: string, params: Record<string, string | number> = {}): [string, string] {
  const mark = "\u0000";
  const text = t(key, { ...params, [param]: mark });
  const at = text.indexOf(mark);
  return at < 0 ? [text, ""] : [text.slice(0, at), text.slice(at + 1)];
}

/** Where an agent of a lane stands, in a few words: a permission with its tool's name only. */
export function stateOf(agent: Pick<LaneAgent, "agent" | "state" | "tool">): string {
  if (agent.state === "working") return t(agentKey("detail.claudeWorking", agent.agent));
  if (agent.state === "permission") return agent.tool ? `${t("claude.permission")} · ${agent.tool}` : t("claude.permission");
  if (agent.state === "asking") return t("claude.asking");
  if (agent.state === "finished") return t("claude.finished");
  return t("overview.lane.idle");
}
