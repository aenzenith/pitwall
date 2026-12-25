<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, ref } from "vue";

import { dayName } from "../lib/day";
import { language, t } from "../lib/i18n";
import { lift, liftAttr } from "../lib/hud/lift";
import { shiftDay } from "../lib/period";
import Icon from "./Icon.vue";

/**
 * A day picked as KitSelect picks a choice: the kit's field with the day in it, and under it, lifted
 * over everything, a month to pick from. ←, →, ↑ and ↓ move a day or a week, Page Up and Page Down a
 * month, ↵ picks, Esc closes; "No date" empties it. `value` and `pick` are days (`2026-12-25`).
 */
const props = defineProps<{ value: string | null; shown: string; label: string; warm?: boolean }>();
const emit = defineEmits<{ pick: [day: string | null] }>();

const root = ref<HTMLElement | null>(null);
const button = ref<HTMLButtonElement | null>(null);
const pop = ref<HTMLElement | null>(null);
const open = ref(false);
const place = ref<Record<string, string>>({});
/** The day the keyboard is on; its month is the one shown. */
const on = ref(dayName(Date.now()));
const today = ref(on.value);

const dateOf = (day: string): Date => new Date(`${day}T12:00:00`);
const title = computed(() => dateOf(on.value).toLocaleDateString(language.value, { month: "long", year: "numeric" }));
/** The week's first day as the language has it (0 Sunday). */
const first = computed(() => (["en", "ja"].includes(language.value) ? 0 : 1));
const weekdays = computed(() => Array.from({ length: 7 }, (_, at) => new Date(2023, 0, 1 + first.value + at).toLocaleDateString(language.value, { weekday: "short" })));

/** Six weeks from the week the month begins in, so the plate keeps its height. */
const days = computed(() => {
  const month = on.value.slice(0, 7);
  const start = `${month}-01`;
  const back = (dateOf(start).getDay() - first.value + 7) % 7;
  return Array.from({ length: 42 }, (_, at) => {
    const day = shiftDay(start, at - back);
    return { day, n: Number(day.slice(8)), out: !day.startsWith(month) };
  });
});

const WIDTH = 252;
const HEIGHT = 306;

function show(): void {
  const box = button.value?.getBoundingClientRect();
  if (!box || open.value) return;
  today.value = dayName(Date.now());
  on.value = props.value ?? today.value;
  const above = box.bottom + HEIGHT + 8 > window.innerHeight && box.top > HEIGHT;
  place.value = {
    ...(above ? { bottom: `${window.innerHeight - box.top + 4}px` } : { top: `${box.bottom + 4}px` }),
    left: `${Math.max(8, Math.min(box.left, window.innerWidth - WIDTH - 8))}px`,
    width: `${WIDTH}px`,
  };
  open.value = true;
  window.addEventListener("pointerdown", onOutside, true);
  window.addEventListener("scroll", onScroll, true);
  window.addEventListener("blur", hide);
  window.addEventListener("resize", hide);
  void nextTick(() => {
    lift(pop.value);
    pop.value?.focus({ preventScroll: true });
  });
}

function hide(): void {
  open.value = false;
  window.removeEventListener("pointerdown", onOutside, true);
  window.removeEventListener("scroll", onScroll, true);
  window.removeEventListener("blur", hide);
  window.removeEventListener("resize", hide);
}

function close(): void {
  hide();
  button.value?.focus({ preventScroll: true });
}

function onOutside(event: PointerEvent): void {
  if (!(event.target instanceof Node && root.value?.contains(event.target))) hide();
}

function onScroll(event: Event): void {
  if (!(event.target instanceof Node && pop.value?.contains(event.target))) hide();
}

/** The same day of the month before or after, or that month's last. */
function turn(by: number): void {
  const at = dateOf(on.value);
  const last = new Date(at.getFullYear(), at.getMonth() + by + 1, 0).getDate();
  on.value = dayName(new Date(at.getFullYear(), at.getMonth() + by, Math.min(at.getDate(), last), 12).getTime());
}

function pick(day: string | null): void {
  close();
  if (day !== props.value) emit("pick", day);
}

function onKey(event: KeyboardEvent): void {
  const step = { ArrowLeft: -1, ArrowRight: 1, ArrowUp: -7, ArrowDown: 7 }[event.key];
  if (step) on.value = shiftDay(on.value, step);
  else if (event.key === "PageUp") turn(-1);
  else if (event.key === "PageDown") turn(1);
  else if (event.key === "Enter" && event.target === pop.value) pick(on.value);
  else if (event.key === "Escape") close();
  else return;
  event.preventDefault();
  event.stopPropagation();
}

onBeforeUnmount(hide);
</script>

<template>
  <div ref="root" class="kdate">
    <button
      ref="button"
      type="button"
      class="kdate-button"
      data-h="field"
      aria-haspopup="dialog"
      :aria-expanded="open"
      :aria-label="value ? `${label}: ${shown}` : label"
      @click="open ? hide() : show()"
      @keydown.down.prevent="show"
    >
      <span :class="['kdate-text', { quiet: !value, warm }]">{{ shown }}</span>
      <Icon name="calendar" :size="12" class="kdate-more" />
    </button>
    <div v-if="open" ref="pop" class="kdate-pop" :popover="liftAttr" role="dialog" :aria-label="label" tabindex="-1" data-hroot="menu" data-z="92" data-h="pane" data-cut="6 6 6 6" :style="place" @keydown="onKey">
      <div class="kdate-head">
        <button type="button" class="kdate-step" data-h="btn" data-quiet :aria-label="t('kitDate.before')" @click="turn(-1)"><Icon name="back" :size="13" /></button>
        <span aria-live="polite">{{ title }}</span>
        <button type="button" class="kdate-step" data-h="btn" data-quiet :aria-label="t('kitDate.after')" @click="turn(1)"><Icon name="chevron" :size="13" /></button>
      </div>
      <div class="kdate-grid">
        <span v-for="day in weekdays" :key="day" class="kdate-week" aria-hidden="true">{{ day }}</span>
        <button
          v-for="cell in days"
          :key="cell.day"
          type="button"
          tabindex="-1"
          :class="['kdate-day', { out: cell.out, today: cell.day === today, on: cell.day === on, picked: cell.day === value }]"
          :aria-pressed="cell.day === value"
          @click="pick(cell.day)"
        >
          {{ cell.n }}
        </button>
      </div>
      <div class="kdate-foot">
        <button type="button" class="kdate-word" data-h="btn" data-quiet @click="pick(today)">{{ t("day.today") }}</button>
        <button v-if="value" type="button" class="kdate-word" data-h="btn" data-quiet @click="pick(null)">{{ t("kitDate.none") }}</button>
      </div>
    </div>
  </div>
</template>

<style scoped>
.kdate {
  display: flex;
  min-width: 0;
}

.kdate-button {
  flex: 1 1 auto;
  min-width: 0;
  display: inline-flex;
  align-items: center;
  gap: 8px;
  height: 28px;
  padding: 0 9px 0 10px;
  border: 1px solid var(--line-strong);
  border-radius: var(--radius-control);
  background: var(--bg-control);
  color: var(--text);
  font: inherit;
  font-size: 12.5px;
  text-align: left;
  white-space: nowrap;
  cursor: default;
}

:root.h-gl .kdate-button {
  border-color: transparent;
  background: transparent;
}

.kdate-text {
  flex: 1 1 auto;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
}

.kdate-text.quiet {
  color: var(--text-muted);
}

.kdate-text.warm {
  color: var(--warn-text);
}

.kdate-more {
  flex-shrink: 0;
  color: var(--text-muted);
}

.kdate-pop {
  position: fixed;
  z-index: 60;
  box-sizing: border-box;
  padding: 10px;
  border: 1px solid var(--line-strong);
  border-radius: var(--radius-card);
  background: var(--bg-control);
  box-shadow: var(--shadow-menu);
  font-size: 12.5px;
  outline: none;
}

.kdate-pop[popover] {
  inset: auto;
  margin: 0;
  color: inherit;
}

:root:is([data-surface="main"], [data-surface="terminals"])[data-theme="dark"] .kdate-pop {
  background: var(--bg-dialog);
  -webkit-backdrop-filter: var(--glass-blur-strong);
  backdrop-filter: var(--glass-blur-strong);
}

:root.h-gl .kdate-pop[popover] {
  border-color: transparent;
  background: transparent;
  box-shadow: none;
  -webkit-backdrop-filter: none;
  backdrop-filter: none;
}

.kdate-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  height: 28px;
  margin-bottom: 6px;
  font-weight: 600;
  color: var(--text-strong);
}

.kdate-step,
.kdate-word {
  border: 0;
  background: transparent;
  font: inherit;
  cursor: default;
}

.kdate-step {
  width: 28px;
  height: 28px;
  padding: 0;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  color: var(--text-subtle);
}

.kdate-grid {
  display: grid;
  grid-template-columns: repeat(7, 1fr);
  gap: 2px;
}

.kdate-week {
  height: 22px;
  line-height: 22px;
  text-align: center;
  font-size: 11px;
  color: var(--text-faint);
}

.kdate-day {
  height: 28px;
  padding: 0;
  border: 0;
  border-radius: 6px;
  background: transparent;
  font: inherit;
  font-variant-numeric: tabular-nums;
  color: var(--text);
  cursor: default;
}

.kdate-day.out {
  color: var(--text-faint);
}

.kdate-day.today {
  font-weight: 700;
  color: var(--text-strong);
}

.kdate-day:hover,
.kdate-day.on {
  background: var(--bg-icon-hover);
}

.kdate-day.picked {
  background: var(--bg-lit);
  color: var(--text-strong);
}

.kdate-foot {
  display: flex;
  justify-content: space-between;
  margin-top: 6px;
}

.kdate-word {
  width: auto;
  height: 26px;
  padding: 0 9px;
  font-size: 12px;
  color: var(--text-soft);
}
</style>
