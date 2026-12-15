// Delta's past conversations as its bar lists them (core/assistant.rs, `assistant_past`): by the day
// of each one's last message, newest first. No component state; what reads the language follows it.

import { clock, dayName } from "./day";
import { language, t } from "./i18n";
import { dayShort, shiftDay } from "./period";
import type { AssistantPast } from "./types";

/** One weekday formatter per language, made on first use. */
const weekdays = new Map<string, Intl.DateTimeFormat>();

/** `Tuesday`, its first letter a capital in every language (Spanish and Russian write it small). */
function weekday(date: string): string {
  const locale = language.value;
  let format = weekdays.get(locale);
  if (!format) {
    format = new Intl.DateTimeFormat(locale, { weekday: "long" });
    weekdays.set(locale, format);
  }
  const [year, month, day] = date.split("-").map(Number);
  const name = format.format(new Date(year, month - 1, day, 12));
  return name.charAt(0).toLocaleUpperCase(locale) + name.slice(1);
}

/** A day as the list names it: today, yesterday, the weekday within the week, then its date. */
export function pastDay(day: string, today: string): string {
  if (day === today) return t("day.today");
  if (day === shiftDay(today, -1)) return t("day.yesterday");
  for (let back = 2; back < 7; back++) if (day === shiftDay(today, -back)) return weekday(day);
  return dayShort(day);
}

/** When a conversation's last message was: its log's, else the day it began. */
export const pastAt = (item: AssistantPast): number => item.at ?? item.day;

export type PastGroup = { day: string; label: string; items: AssistantPast[] };

/** The conversations by the day of their last message, in the order the core gives (newest first). */
export function pastGroups(list: AssistantPast[], now: number): PastGroup[] {
  const today = dayName(now);
  const groups: PastGroup[] = [];
  for (const item of list) {
    const day = dayName(pastAt(item));
    const last = groups[groups.length - 1];
    if (last?.day === day) last.items.push(item);
    else groups.push({ day, label: pastDay(day, today), items: [item] });
  }
  return groups;
}

/** A conversation's day and time, as the talk's head names one taken up again: `Yesterday 18:12`. */
export function pastStamp(item: AssistantPast, now: number): string {
  const at = pastAt(item);
  return `${pastDay(dayName(at), dayName(now))} ${clock(at)}`;
}
