<script setup lang="ts">
import { computed, onMounted, ref, watch } from "vue";

import Icon from "../../components/Icon.vue";
import KitSelect, { type KitOption } from "../../components/KitSelect.vue";
import Rich from "../../components/Rich.vue";
import { hostsOn } from "../../lib/checkpoint";
import { t, type Key } from "../../lib/i18n";
import { EVENT_LABELS, type LapEvent, type LapWhen } from "../../lib/laps";
import { isMac } from "../../lib/platform";
import { snapshot } from "../../lib/store";

/**
 * Ne zaman's Bir olay olunca: six cards to pick the event from; once it is picked, the event, the
 * project it is waited for in (none for a meeting, which has no project) and the brakes. A meeting
 * is offered only where Pitwall reads the calendar: a Mac, with the calendar on.
 */
type EventWhen = Extract<LapWhen, { kind: "event" }>;
const props = defineProps<{ when: EventWhen }>();
const emit = defineEmits<{ "update:when": [when: LapWhen] }>();

type IconName = InstanceType<typeof Icon>["$props"]["name"];
const EVENTS: Array<{ id: LapEvent; icon: IconName }> = [
  { id: "card", icon: "eye" },
  { id: "ci", icon: "pull-request" },
  { id: "commit", icon: "commit" },
  { id: "server", icon: "server" },
  { id: "vulnerability", icon: "tools" },
  { id: "meeting", icon: "clock" },
];

/** The dialog's column scrolls: what a pick opens under it comes into view. */
const root = ref<HTMLElement | null>(null);
const show = (): void => root.value?.scrollIntoView({ block: "nearest" });
watch(() => props.when.event, show, { flush: "post" });
onMounted(() => {
  if (props.when.event === null) show();
});

const calendarOn = computed(() => snapshot.value?.settings.integrations?.calendar?.on === true);
const events = computed(() => EVENTS.filter((one) => one.id !== "meeting" || (isMac && calendarOn.value) || props.when.event === "meeting"));

function change(part: Partial<EventWhen>): void {
  emit("update:when", { ...props.when, ...part });
}

function pick(event: LapEvent): void {
  change({ event, project: event === "meeting" ? null : props.when.project });
}

const eventOptions = computed<KitOption[]>(() => events.value.map((one) => ({ value: one.id, label: t(EVENT_LABELS[one.id]) })));

/** Every project is the empty value. */
const projectOptions = computed<KitOption[]>(() => {
  const listed = (snapshot.value?.projects ?? []).map((one) => ({ value: one.path, label: one.name }));
  const gone = props.when.project && !listed.some((one) => one.value === props.when.project) ? [{ value: props.when.project, label: t("laps.event.goneProject"), quiet: true }] : [];
  return [{ value: "", label: t("laps.event.anyProject") }, ...gone, ...listed];
});

const gapOptions = computed<KitOption[]>(() => ([10, 60, 1440] as const).map((minutes) => ({ value: String(minutes), label: t(`laps.event.gap.${minutes}`) })));

const perDayOptions = computed<KitOption[]>(() => {
  const own = props.when.perDay;
  const counts = own === null || own === 3 || own === 10 ? [3, 10] : [3, 10, own].sort((a, b) => a - b);
  return [...counts.map((count) => ({ value: String(count), label: t("laps.event.perDay.most", { count }) })), { value: "none", label: t("laps.event.perDay.none") }];
});

/** A brake's sentence around its select: a full stop left alone after it is dropped. */
function open(key: "laps.event.gap" | "laps.event.perDay"): string {
  return t(key).replace(/\}[.。]$/, "}");
}

const hint = computed<Key | null>(() => {
  if (props.when.event === "ci" && !hostsOn.value) return "laps.event.noHost";
  if (props.when.event === "meeting" && !calendarOn.value) return "laps.event.noCalendar";
  return props.when.event === "vulnerability" ? "laps.event.scan" : null;
});
</script>

<template>
  <div v-if="when.event === null" ref="root" class="events">
    <div class="grid" role="group" :aria-label="t('laps.event.pick')">
      <button v-for="one in events" :key="one.id" type="button" class="event" data-h="card" data-cut="7" @click="pick(one.id)">
        <Icon :name="one.icon" :size="14" class="event-icon" />
        <span class="event-text">
          <span class="event-name">{{ t(EVENT_LABELS[one.id]) }}</span>
          <span class="event-hint">{{ t(`laps.event.${one.id}.hint`) }}</span>
        </span>
      </button>
    </div>
    <span class="hint">{{ t("laps.event.rule") }}</span>
  </div>

  <div v-else ref="root" class="events">
    <div class="picks">
      <KitSelect class="pick" :options="eventOptions" :value="when.event" :label="t('laps.event.pick')" @pick="(id) => pick(id as LapEvent)" />
      <KitSelect v-if="when.event !== 'meeting'" class="pick" :options="projectOptions" :value="when.project ?? ''" :label="t('laps.event.project')" @pick="(path) => change({ project: path || null })" />
    </div>
    <span v-if="hint" class="hint">{{ t(hint) }}</span>
    <span class="label brake">{{ t("laps.event.brake") }}</span>
    <div class="sentence">
      <Rich :text="open('laps.event.gap')">
        <template #gap><KitSelect :options="gapOptions" :value="String(when.gapMin)" :label="t('laps.event.brake')" @pick="(minutes) => change({ gapMin: Number(minutes) })" /></template>
      </Rich>
    </div>
    <div class="sentence">
      <Rich :text="open('laps.event.perDay')">
        <template #count><KitSelect :options="perDayOptions" :value="when.perDay === null ? 'none' : String(when.perDay)" :label="t('laps.event.brake')" @pick="(count) => change({ perDay: count === 'none' ? null : Number(count) })" /></template>
      </Rich>
    </div>
  </div>
</template>

<style scoped src="../dialog.css"></style>
<style scoped src="./laps.css"></style>

<style scoped>
.events {
  /* Scrolled into view with room for the last field's frame. */
  scroll-margin-bottom: 8px;
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 8px;
}

.event {
  display: flex;
  align-items: flex-start;
  gap: 10px;
  min-width: 0;
  padding: 10px 12px;
  border: 0;
  background: transparent;
  text-align: left;
  white-space: normal;
}

.event-icon {
  flex-shrink: 0;
  margin-top: 1px;
  color: var(--text-muted);
}

.event-text {
  display: flex;
  flex-direction: column;
  gap: 3px;
  min-width: 0;
}

.event-name {
  font-size: 12.5px;
  font-weight: 500;
  color: var(--text-strong);
}

.event-name,
.event-hint {
  overflow-wrap: anywhere;
}

.event-hint {
  font-size: 11.5px;
  color: var(--text-muted);
}

.picks {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
}

.pick {
  flex: 1 1 200px;
  min-width: 0;
}

.brake {
  margin-top: 4px;
}

.sentence {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
  font-size: 12.5px;
  color: var(--text);
}
</style>
