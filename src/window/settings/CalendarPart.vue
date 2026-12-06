<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";

import Icon from "../../components/Icon.vue";
import Spinner from "../../components/Spinner.vue";
import { calendarAsking, calendarSetOn, calendarSettings, calendarView, loadCalendarView } from "../../lib/calendar";
import { t } from "../../lib/i18n";
import { api } from "../../lib/store";
import CalendarMark from "./CalendarMark.vue";

/**
 * Settings › Integrations › Takvim, the picked integration's part: its head, then where macOS
 * stands on Pitwall reading the calendars (asked the first time it is connected; refused, the way
 * to System Settings), then, while it is on, the calendars read, grouped by the account each is in
 * (none ticked off: every one), and its two switches: the meetings on the Overview (on until the
 * user turns it off) and quiet while one is under way (off until the user turns it on). Asked of
 * the core as this shows (`seen`) and as the window comes back.
 */
const props = withDefaults(defineProps<{ seen?: boolean }>(), { seen: true });

const error = ref("");

const own = calendarSettings;

/** `asking`: macOS asks the user; `none`: never asked; `denied`: refused, or write-only (which
 * reads nothing); `off`: allowed, turned off; `ok`. */
const state = computed(() => {
  if (calendarAsking.value) return "asking";
  const view = calendarView.value;
  if (!view) return "none";
  if (view.access === "notAsked") return own.value.on ? "denied" : "none";
  if (view.access !== "allowed") return "denied";
  return own.value.on ? "ok" : "off";
});

const headLine = computed(() => {
  if (state.value === "asking") return t("calendar.state.asking");
  if (state.value === "denied") return t("calendar.state.denied");
  if (state.value === "none") return t("calendar.state.none");
  if (state.value === "off") return t("calendar.state.off");
  return pickedLine.value;
});

/** The calendars there are, by account, in the system's order. */
const groups = computed(() => {
  const out = new Map<string, Array<{ id: string; title: string }>>();
  for (const calendar of calendarView.value?.calendars ?? []) {
    const account = calendar.account || t("calendar.otherAccount");
    if (!out.has(account)) out.set(account, []);
    out.get(account)?.push({ id: calendar.id, title: calendar.title });
  }
  return [...out.entries()].map(([account, calendars]) => ({ account, calendars }));
});

const allIds = computed(() => (calendarView.value?.calendars ?? []).map((calendar) => calendar.id));

/** The calendars read: those picked that are still there; every one when none is. */
const picked = computed(() => {
  const chosen = (own.value.calendars ?? []).filter((id) => allIds.value.includes(id));
  return chosen.length ? chosen : allIds.value;
});

const pickedLine = computed(() => (picked.value.length === allIds.value.length ? t("calendar.state.all") : t("calendar.state.some", { count: picked.value.length })));

async function pick(id: string, event: Event): Promise<void> {
  const box = event.target as HTMLInputElement;
  const next = box.checked ? [...picked.value, id] : picked.value.filter((each) => each !== id);
  // The last one ticked stays: none ticked would read every one.
  if (!next.length) {
    box.checked = true;
    return;
  }
  error.value = "";
  try {
    await api.calendarPick(next.length === allIds.value.length ? [] : next);
  } catch (reason) {
    box.checked = !box.checked;
    error.value = String(reason);
  }
}

async function option(name: "overview" | "quiet", event: Event): Promise<void> {
  const box = event.target as HTMLInputElement;
  error.value = "";
  try {
    await api.calendarOption(name, box.checked);
  } catch (reason) {
    box.checked = own.value[name];
    error.value = String(reason);
  }
}

async function connect(): Promise<void> {
  error.value = "";
  try {
    await calendarSetOn(true);
  } catch (reason) {
    error.value = String(reason);
  }
}

function load(): void {
  if (props.seen) void loadCalendarView();
}
watch(() => props.seen, load);
onMounted(() => {
  load();
  window.addEventListener("focus", load);
});
onBeforeUnmount(() => window.removeEventListener("focus", load));
</script>

<template>
  <div :class="['agent-head', { faded: state !== 'ok' }]">
    <span class="head-mark"><CalendarMark :size="26" :stroke="1.9" /></span>
    <span class="head-text">
      <span class="agent-name">{{ t("calendar.name") }}</span>
      <span class="agent-line">{{ headLine }}</span>
    </span>
  </div>
  <!-- Never asked: what it does, and the button that has macOS ask. -->
  <div v-if="state === 'none' || state === 'asking'" class="hook stack">
    <span class="hook-title">{{ t("calendar.connectTitle") }}</span>
    <small>{{ t("calendar.connectBody") }}</small>
    <div class="buttons">
      <button type="button" data-h="btn" class="control" :disabled="state === 'asking'" @click="connect">
        <span :class="{ hidden: state === 'asking' }">{{ t("calendar.connect") }}</span>
        <Spinner v-if="state === 'asking'" :size="12" class="spin" />
      </button>
    </div>
  </div>
  <!-- Refused (or write-only): the way to System Settings. -->
  <div v-else-if="state === 'denied'" class="hook stack">
    <span class="hook-title">{{ t("calendar.deniedTitle") }}</span>
    <small>{{ t("calendar.deniedBody") }}</small>
    <div class="buttons">
      <button type="button" data-h="btn" class="control" @click="api.calendarPrivacy()"><Icon name="arrow-up-right" :size="12" />{{ t("calendar.openSettings") }}</button>
    </div>
  </div>
  <!-- Off by the user's word: nothing is read. -->
  <div v-else-if="state === 'off'" class="hook stack">
    <span class="hook-title">{{ t("calendar.offTitle") }}</span>
    <small>{{ t("calendar.offBody") }}</small>
  </div>
  <template v-else>
    <div class="section-label part-label">{{ t("calendar.show") }}</div>
    <div class="rows" role="group">
      <label data-h="row" class="row">
        <span class="name">{{ t("calendar.overview") }}</span>
        <input type="checkbox" role="switch" data-h="switch" :checked="own.overview" @change="option('overview', $event)" />
      </label>
      <label data-h="row" class="row">
        <span class="name">
          {{ t("calendar.quiet") }}
          <small class="hint">{{ t("calendar.quietHint") }}</small>
        </span>
        <input type="checkbox" role="switch" data-h="switch" :checked="own.quiet" @change="option('quiet', $event)" />
      </label>
    </div>
    <div class="section-label part-label">{{ t("calendar.calendars") }}</div>
    <small class="lead">{{ t("calendar.calendarsHint") }}</small>
    <p v-if="!groups.length" class="none">{{ t("calendar.noCalendars") }}</p>
    <div v-for="group in groups" :key="group.account" class="account">
      <span class="account-name">{{ group.account }}</span>
      <div class="rows" role="group" :aria-label="group.account">
        <label v-for="calendar in group.calendars" :key="calendar.id" data-h="row" class="row check">
          <input
            type="checkbox"
            data-h="check"
            :checked="picked.includes(calendar.id)"
            :disabled="picked.length === 1 && picked[0] === calendar.id"
            @change="pick(calendar.id, $event)"
          />
          <span class="name">{{ calendar.title || t("calendar.untitled") }}</span>
        </label>
      </div>
    </div>
    <small class="privacy">{{ t("calendar.privacy") }}</small>
  </template>
  <p v-if="error" class="error" role="alert">{{ error }}</p>
</template>

<style scoped src="./settings.css"></style>
<style scoped>
/* As ClickUp's head: the mark, the name, a line of how it stands. */
.agent-head {
  display: flex;
  align-items: center;
  gap: 14px;
  padding-bottom: 8px;
}

.head-mark {
  width: 30px;
  flex-shrink: 0;
  display: inline-flex;
  justify-content: center;
  color: var(--text-soft);
}

.faded .head-mark,
.faded .agent-name {
  opacity: 0.6;
}

.head-text {
  flex: 1 1 auto;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 3px;
}

.agent-name {
  font-size: 17px;
  font-weight: 600;
  color: var(--strong);
}

.agent-line {
  font-family: var(--mono, var(--font-mono));
  font-size: 11.5px;
  color: var(--faint);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.hook.stack {
  flex-direction: column;
  align-items: stretch;
  gap: 4px;
  padding: 12px 0 6px;
}

.hook.stack > .hook-title {
  margin-bottom: 2px;
  font-size: 13px;
  color: var(--ink);
}

.hook.stack > small {
  font-size: 11.5px;
  line-height: 1.5;
  color: var(--muted);
}

.hook.stack > .buttons {
  margin-top: 10px;
}

.control {
  position: relative;
  display: inline-flex;
  align-items: center;
  gap: 6px;
}

.control .hidden {
  visibility: hidden;
}

.spin {
  position: absolute;
  inset: 0;
  margin: auto;
}

.part-label {
  margin: 18px 0 2px;
}

.name .hint {
  display: block;
  margin-top: 2px;
  font-size: 11.5px;
  line-height: 1.5;
  color: var(--muted);
}

.lead {
  display: block;
  margin-bottom: 6px;
  font-size: 11.5px;
  line-height: 1.5;
  color: var(--muted);
}

/* An account's calendars: its name, then a box to tick for each. */
.account {
  margin-top: 8px;
}

.account-name {
  display: block;
  font-size: 11.5px;
  font-weight: 600;
  color: var(--faint);
}

.row.check {
  gap: 10px;
  min-height: 34px;
  padding: 4px 0;
}

.none {
  margin: 6px 0 0;
  font-size: 12px;
  color: var(--muted);
}

.privacy {
  display: block;
  margin-top: 16px;
  font-size: 11.5px;
  line-height: 1.5;
  color: var(--faint);
}

.error {
  margin: 8px 0 0;
  font-size: 12px;
}
</style>
