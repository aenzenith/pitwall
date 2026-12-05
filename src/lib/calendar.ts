// Settings › Integrations › Takvim (window/settings/CalendarPart.vue; core/calendar.rs): where the
// system stands on Pitwall reading the calendars, and the calendars there are, asked of the core as
// Settings shows and as its window comes back (the access may have changed in System Settings
// meanwhile). The switches and the calendars picked are the settings' own, in the snapshot.

import { computed, ref } from "vue";

import { isMac } from "./platform";
import { api, snapshot } from "./store";
import type { CalendarSettings, CalendarView } from "./types";

/** The core's own, as it has them when it has none stored. */
const DEFAULTS: CalendarSettings = { on: false, calendars: [], overview: true, quiet: false };

export const calendarSettings = computed<CalendarSettings>(() => ({ ...DEFAULTS, ...snapshot.value?.settings.integrations?.calendar }));

/** What the core last said of the system; null until it was asked. */
export const calendarView = ref<CalendarView | null>(null);

/** macOS is asking the user for the calendars (the first time they are turned on). */
export const calendarAsking = ref(false);

export async function loadCalendarView(): Promise<void> {
  if (!isMac) return;
  try {
    calendarView.value = await api.calendarView();
  } catch {
    // Asked again as Settings shows next.
  }
}

/** On asks macOS first, the first time, and stays off when it is refused; what it says comes back. */
export async function calendarSetOn(on: boolean): Promise<void> {
  if (on) calendarAsking.value = true;
  try {
    calendarView.value = await api.calendarSetOn(on);
  } finally {
    calendarAsking.value = false;
  }
}
