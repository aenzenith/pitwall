// The days the Today page last showed, and today's as any page last asked for it (the Overview's
// road asks once a minute, lib/overview: loadToday). The page draws one at once and asks the core
// again meanwhile, which reads the day's file and runs Git in every listed project. In the page's
// memory only, as what it shows is: never written down.

import { dayName } from "./day";
import type { DaySummary } from "./types";

/** Today and a few days looked back at. */
const KEEP = 8;
const kept = new Map<string, DaySummary>();

/** `date`: the day asked for, `YYYY-MM-DD`; null is today. */
export function keepDay(date: string | null, summary: DaySummary): void {
  const key = date ?? "";
  kept.delete(key);
  kept.set(key, summary);
  if (kept.size > KEEP) kept.delete(kept.keys().next().value as string);
}

/** The day as last kept; today's only while it is still today. */
export function keptDay(date: string | null): DaySummary | null {
  const summary = kept.get(date ?? "") ?? null;
  return summary && date === null && summary.date !== dayName(Date.now()) ? null : summary;
}
