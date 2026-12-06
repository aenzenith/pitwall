// The calendar's meetings on the Overview (core/calendar.rs; Settings › Integrations › Takvim):
// what the snapshot holds while the Overview shows them, never their links. "Katıl" asks the core
// to open a meeting's link in the browser, by the meeting's id.

import { computed } from "vue";

import { api, now, snapshot } from "./store";
import type { Meeting } from "./types";

/** How long before its start a meeting is near (ms): its "Katıl" lights on the road and in Yolda,
 * and the bar's chip shows it until it ends. */
export const NEAR_MS = 10 * 60_000;

/** The services' names, as they name themselves in every language. */
export const SERVICE_NAMES: Record<Meeting["service"], string> = { meet: "Meet", zoom: "Zoom", teams: "Teams" };

/** The meetings not over yet, the soonest first. */
export const meetings = computed<Meeting[]>(() => (snapshot.value?.meetings ?? []).filter((meeting) => meeting.end > now.value));

/** Under way at `at`. */
export function live(meeting: Meeting, at: number): boolean {
  return meeting.start <= at && at < meeting.end;
}

/** Under way, or beginning within `NEAR_MS`. */
export function near(meeting: Meeting, at: number): boolean {
  return live(meeting, at) || (meeting.start > at && meeting.start - at <= NEAR_MS);
}

/** The bar's chip: the soonest meeting near or under way. */
export const nearMeeting = computed<Meeting | null>(() => meetings.value.find((meeting) => near(meeting, now.value)) ?? null);

/** How long the same meeting isn't opened again (ms): a double click, on "Katıl" or on a meeting's
 * row, opens its link once. */
const AGAIN_MS = 2000;

let last: { id: string; at: number } | null = null;

/** "Katıl": the core opens the link; a meeting it no longer holds opens nothing. */
export function join(id: string): void {
  const at = Date.now();
  if (last && last.id === id && at - last.at < AGAIN_MS) return;
  last = { id, at };
  void api.calendarJoin(id).catch(() => {});
}
