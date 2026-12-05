<script setup lang="ts">
import { computed, onBeforeUnmount, ref } from "vue";

import { clock, duration } from "../../lib/day";
import { t } from "../../lib/i18n";
import { horizon, look, onFrame, setHorizon, wake } from "../../lib/night/live";
import { HOURS_LEAST, HOURS_MOST } from "../../lib/night/road";
import { now } from "../../lib/store";
import { hoursText } from "./words";

/**
 * The horizon's ruler on the Overview's bar (the user's pick of 5 Dec, Y1 with Y2's reading): the
 * wheel's whole range, 1.5 to 12 hours, on a scale of ratios (a turn of the wheel moves the mark as
 * far wherever it stands), its mark where the camera's horizon is this frame and a small notch where
 * it is heading for; beside it, the clock the road reaches to and how far that is. Dragged, the mark
 * takes to 2, 4, 8 and 12; a moment flown to holds it, as it holds the wheel.
 */

/** The ruler's width: narrower where the bar's label gives way too (the page's 1180 px). */
const narrow = window.matchMedia("(max-width: 1180px)");
const W = ref(narrow.matches ? 150 : 200);
const onNarrow = (): void => {
  W.value = narrow.matches ? 150 : 200;
};
narrow.addEventListener("change", onNarrow);
onBeforeUnmount(() => narrow.removeEventListener("change", onNarrow));
const H = 30;
/** The room at both ends, for the mark and the last number. */
const P = 7;
/** The line's height in the ruler. */
const BASE = 11;
/** The hours the ruler names; every other whole hour has a small tick. */
const MARKS = [2, 4, 8, 12];
const TICKS = Array.from({ length: 11 }, (_, i) => i + 2);
/** How near (px) a dragged mark takes to a named hour. */
const PULL = 5;
/** One arrow key: about one turn of the wheel. */
const STEP = 1.15;

const LOW = Math.log(HOURS_LEAST);
const RANGE = Math.log(HOURS_MOST) - LOW;

function x(hours: number): number {
  return P + ((Math.log(hours) - LOW) / RANGE) * (W.value - 2 * P);
}

function hoursAt(px: number): number {
  return Math.exp(LOW + Math.min(1, Math.max(0, (px - P) / (W.value - 2 * P))) * RANGE);
}

/** The camera's horizon as last drawn, and the one it is heading for. */
const shown = ref(horizon.target);
const target = ref(horizon.target);

const off = onFrame((_scene, frame) => {
  if (Math.abs(frame.hours - shown.value) > 0.0005) shown.value = frame.hours;
  if (target.value !== horizon.target) target.value = horizon.target;
});
onBeforeUnmount(off);

const xs = computed(() => x(shown.value));
const heading = computed(() => Math.abs(target.value - shown.value) > 0.04);
const endClock = computed(() => clock(now.value + shown.value * 3_600_000));
/** `+5 h 18 min`; a whole hour without its minutes: `+4 h`. */
const endLength = computed(() => {
  const minutes = Math.round(shown.value * 60);
  return `+${minutes % 60 ? duration(minutes * 60_000) : t("overview.hours", { count: minutes / 60 })}`;
});
/** The widest the length can read, so that the box keeps one width as it changes. */
const widest = computed(() => `+${t("time.duration", { hours: 11, minutes: "59" })}`);

function pick(hours: number): void {
  if (look.fly) return;
  setHorizon(Math.min(HOURS_MOST, Math.max(HOURS_LEAST, hours)));
  target.value = horizon.target;
  wake();
}

/* ---------- the pointer ---------- */

function pickMark(event: PointerEvent, hours: number): void {
  if (event.button === 0) pick(hours);
}

const svg = ref<SVGSVGElement | null>(null);
let dragging = false;

function at(event: PointerEvent): void {
  const box = svg.value?.getBoundingClientRect();
  if (!box?.width) return;
  let px = (event.clientX - box.left) * (W.value / box.width);
  for (const hours of MARKS) if (Math.abs(px - x(hours)) < PULL) px = x(hours);
  pick(hoursAt(px));
}

function grab(event: PointerEvent): void {
  if (look.fly || event.button !== 0) return;
  dragging = true;
  (event.currentTarget as Element).setPointerCapture(event.pointerId);
  at(event);
}

function drag(event: PointerEvent): void {
  if (dragging) at(event);
}

function letGo(): void {
  dragging = false;
}

/* ---------- the keys ---------- */

/** ← → (and ↓ ↑) a turn of the wheel nearer or further, Home and End the ends of the range. The
 * keys are the ruler's: the page's arrows (another lane) don't take them. */
function onKey(event: KeyboardEvent): void {
  if (event.metaKey || event.ctrlKey || event.altKey) return;
  const k = event.key;
  const to =
    k === "ArrowRight" || k === "ArrowUp"
      ? target.value * STEP
      : k === "ArrowLeft" || k === "ArrowDown"
        ? target.value / STEP
        : k === "Home"
          ? HOURS_LEAST
          : k === "End"
            ? HOURS_MOST
            : null;
  if (to === null) return;
  event.preventDefault();
  pick(to);
}
</script>

<template>
  <span :class="['hzr', { held: !!look.fly }]" data-h="seg">
    <span
      class="rule"
      role="slider"
      tabindex="0"
      :aria-label="t('overview.horizon')"
      :aria-valuemin="HOURS_LEAST"
      :aria-valuemax="HOURS_MOST"
      :aria-valuenow="Math.round(target * 10) / 10"
      :aria-valuetext="hoursText(target)"
      :aria-disabled="look.fly ? 'true' : undefined"
      @pointerdown="grab"
      @pointermove="drag"
      @pointerup="letGo"
      @pointercancel="letGo"
      @keydown="onKey"
    >
      <!-- Its marks change each frame of an ease: nothing in it is the kit's (data-hinert). -->
      <svg ref="svg" :width="W" :height="H" :viewBox="`0 0 ${W} ${H}`" data-hinert aria-hidden="true">
        <line class="track" :x1="P" :x2="W - P" :y1="BASE" :y2="BASE" />
        <line class="tick" :x1="x(HOURS_LEAST)" :x2="x(HOURS_LEAST)" :y1="BASE - 3" :y2="BASE + 3" />
        <line
          v-for="hours in TICKS"
          :key="hours"
          :class="['tick', { named: MARKS.includes(hours) }]"
          :x1="x(hours)"
          :x2="x(hours)"
          :y1="BASE"
          :y2="BASE + (MARKS.includes(hours) ? 5 : 3)"
        />
        <line class="fill" :x1="P" :x2="xs" :y1="BASE" :y2="BASE" />
        <text
          v-for="hours in MARKS"
          :key="`n${hours}`"
          :class="{ lit: Math.abs(shown - hours) < 0.06 }"
          :x="hours === HOURS_MOST ? x(hours) + 3 : x(hours)"
          :y="26"
          :text-anchor="hours === HOURS_MOST ? 'end' : 'middle'"
          @pointerdown.stop="pickMark($event, hours)"
        >
          {{ hours }}
        </text>
        <path :class="['aim', { on: heading }]" d="M-3.5 0H3.5L0 4.5Z" :transform="`translate(${x(target)} ${BASE - 9})`" />
        <rect class="mark" x="-1" :y="BASE - 7" width="2" height="14" :transform="`translate(${xs} 0)`" />
      </svg>
    </span>
    <span class="read" data-hinert aria-hidden="true">
      <span class="at">{{ endClock }}</span>
      <span class="len">{{ endLength }}</span>
      <span class="len size">{{ widest }}</span>
    </span>
  </span>
</template>

<style scoped>
.hzr {
  display: inline-flex;
  align-items: stretch;
  height: 36px;
  color: var(--ov-ink);
  background: rgba(0, 0, 0, 0.22);
  border: 1px solid var(--ov-line);
  border-radius: 7px;
  flex-shrink: 0;
}

/* The kit draws the plate where it draws. */
:global(:root.h-gl) .hzr {
  background: none;
  border-color: transparent;
}

.rule {
  display: flex;
  align-items: center;
  padding-left: 4px;
  cursor: pointer;
  outline: none;
}

/* The keyboard's ring goes round the whole plate, the ruler and its reading. */
.hzr:has(.rule:focus-visible) {
  outline: 1px solid rgba(255, 255, 255, 0.8);
  outline-offset: 2px;
}

.held .rule {
  cursor: default;
}

/* A moment flown to holds the horizon: it is left by Esc, the back button or a click on the road. */
.held svg {
  opacity: 0.45;
}

svg {
  display: block;
  overflow: visible;
}

.track {
  stroke: currentColor;
  stroke-opacity: 0.16;
}

.fill {
  stroke: currentColor;
  stroke-opacity: 0.78;
  stroke-width: 1.5;
}

.tick {
  stroke: currentColor;
  stroke-opacity: 0.16;
}

.tick.named {
  stroke: var(--ov-muted);
  stroke-opacity: 1;
}

text {
  font-family: var(--font-mono);
  font-size: 9.5px;
  fill: var(--ov-muted);
  cursor: pointer;
}

text.lit {
  fill: var(--ov-ink);
}

.held text {
  cursor: default;
}

.aim {
  fill: currentColor;
  fill-opacity: 0.78;
  opacity: 0;
  transition: opacity 0.2s;
}

.aim.on {
  opacity: 1;
}

.mark {
  fill: currentColor;
  filter: drop-shadow(0 0 4px rgba(255, 255, 255, 0.55));
}

/* The clock the road reaches to over how far that is; the widest length, unseen, sets the width. */
.read {
  display: inline-grid;
  align-content: center;
  justify-items: end;
  padding: 0 10px 0 9px;
  border-left: 1px solid var(--ov-line);
  font-family: var(--font-mono);
  font-variant-numeric: tabular-nums;
  line-height: 1.15;
  white-space: nowrap;
}

.read .at {
  grid-area: 1 / 1;
  font-size: 12.5px;
  color: var(--ov-ink);
}

.read .len {
  grid-area: 2 / 1;
  font-size: 10px;
  color: var(--ov-dim);
}

.read .size {
  visibility: hidden;
}

/* At the window's narrowest the clock alone says where the road reaches. */
@media (max-width: 1000px) {
  .read .len {
    display: none;
  }
}
</style>
