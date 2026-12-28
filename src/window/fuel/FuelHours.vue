<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, useId } from "vue";

import Rich from "../../components/Rich.vue";
import { clockText, compactText } from "../../lib/fuel";
import { climbAt, climbOf, hoursOf, monotone, quartersOf, resample } from "../../lib/fuelHours";
import { language, t } from "../../lib/i18n";
import type { Agent, DaySummary } from "../../lib/types";

/**
 * The Fuel page's day as it added up, on an axis from 00:00 to 24:00: today's tokens through the
 * day as a line, yesterday's at each time of its day as a dashed one behind it, and how far today
 * is from it now; each hour's tokens stand as faint bars under them. From the counts the two days'
 * files hold (`samples`). Its frame (the axis, its hours and their names) stands at its full
 * height from the first moment, before the day's file is read, so nothing under it moves when the
 * counts come in: they are drawn into it then. Pointed at, a moment tells today's count then and
 * yesterday's at the same time. Its marks are its own SVG, none of the kit's (`data-hinert`): they
 * change as the pointer moves.
 */
const props = defineProps<{ agent: Agent; stale: boolean; day: DaySummary | null; yesterday: DaySummary | null }>();

/** The plot's height; the hours' marks hang under it. */
const H = 96;
const BASE = H - 0.5;
/** Room over the highest count, for yesterday's label. */
const TOP = 14;
/** The hours' bars at most. */
const BARS = 26;
/** A tick's name stays this far from now's. */
const CLEAR = 32;
/** The steps the curves are read at, the shortest that keeps their points this far apart. */
const STEPS = [15, 30, 60, 120].map((minutes) => minutes * 60_000);
const STEP_PX = 10;

const id = useId().replace(/[^\w-]/g, "-");
const lang = computed(() => language.value);
const tone = computed(() => (props.stale ? "idle" : props.agent));

/* ---------- its width: the side's ---------- */

const box = ref<HTMLElement | null>(null);
const W = ref(300);
let sizes: ResizeObserver | null = null;
onMounted(() => {
  if (!box.value) return;
  W.value = Math.max(120, Math.round(box.value.clientWidth));
  sizes = new ResizeObserver(([entry]) => {
    W.value = Math.max(120, Math.round(entry.contentRect.width));
  });
  sizes.observe(box.value);
});
onBeforeUnmount(() => sizes?.disconnect());

/* ---------- the two days ---------- */

/** Today's file, once read. */
const live = computed(() => (props.day?.today ? props.day : null));

/** The day the axis spans: today's file's, else (until it is read) today on this Mac's clock. */
const frame = computed(() => {
  if (live.value) return { start: live.value.start, end: live.value.end, now: live.value.now };
  const start = new Date();
  start.setHours(0, 0, 0, 0);
  const end = new Date(start);
  end.setDate(end.getDate() + 1);
  return { start: start.getTime(), end: end.getTime(), now: Date.now() };
});

const span = computed(() => frame.value.end - frame.value.start);
/** Now, in ms since today's start. */
const nowAt = computed(() => Math.min(Math.max(frame.value.now, frame.value.start), frame.value.end) - frame.value.start);

/** Today's climb, held level from its last count to now; a level line at none when it counted
 * nothing yet. None until its file is read. */
const today = computed(() => {
  if (!live.value) return null;
  const climb = climbOf(live.value, props.agent) ?? [[0, 0]];
  const [lastAt, lastTokens] = climb[climb.length - 1];
  if (nowAt.value > lastAt) climb.push([nowAt.value, lastTokens]);
  return climb.length > 1 ? climb : null;
});

/** Yesterday's climb at each time of its day, cut to today's length (a day with a clock change). */
const before = computed(() => {
  if (!live.value) return null;
  const climb = climbOf(props.yesterday, props.agent);
  return climb ? climb.filter(([at]) => at <= span.value) : null;
});

const todayTotal = computed(() => (today.value ? today.value[today.value.length - 1][1] : 0));
const beforeTotal = computed(() => (before.value ? before.value[before.value.length - 1][1] : 0));
const most = computed(() => Math.max(1, todayTotal.value, beforeTotal.value));

const x = (at: number) => (at / span.value) * W.value;
const y = (tokens: number) => BASE - (tokens / most.value) * (BASE - TOP);
const plot = (climb: Array<[number, number]>) => climb.map(([at, tokens]) => [x(at), y(tokens)] as [number, number]);

/** The two days' curves, read every so many minutes so that they bend round. */
const step = computed(() => STEPS.find((ms) => x(ms) >= STEP_PX) ?? STEPS[STEPS.length - 1]);
const todayCurve = computed(() => (today.value ? monotone(plot(resample(today.value, step.value))) : null));
const beforeCurve = computed(() => (before.value ? monotone(plot(resample(before.value, step.value))) : null));

const line = computed(() => todayCurve.value?.path ?? "");
const area = computed(() => (line.value ? `${line.value} L${x(nowAt.value).toFixed(2)},${BASE} L0,${BASE} Z` : ""));
const ghost = computed(() => beforeCurve.value?.path ?? "");

/** Now's point on today's line, and yesterday's at the same time, on its curve. */
const now = computed(() => {
  const nx = x(nowAt.value);
  return { x: nx, y: y(todayTotal.value), before: beforeCurve.value ? beforeCurve.value.at(nx) : null };
});

/** The hours' bars, each under its hour. */
const bars = computed(() => {
  if (!live.value) return [];
  const hours = hoursOf(live.value, props.agent, live.value.now);
  const top = Math.max(1, ...hours.map((h) => h.tokens));
  return hours
    .map((h, i) => ({ i, x: x(h.from) + 1.5, w: Math.max(0.5, x(h.to) - x(h.from) - 3), h: (h.tokens / top) * BARS, from: h.from, to: h.to }))
    .filter((bar) => bar.h > 0)
    .map((bar) => ({ ...bar, h: Math.max(1, bar.h) }));
});

/** Each hour's mark under the base line, a longer one every six. */
const marks = computed(() => {
  const out: Array<{ x: number; big: boolean }> = [];
  for (let h = 0; h <= 24; h++) out.push({ x: Math.min(W.value, x(h * 3_600_000)), big: h % 6 === 0 });
  return out;
});
const quarters = computed(() => quartersOf(frame.value.start));

/** The axis's names: 00:00, 06:00, 12:00, 18:00 and 24:00, but those too near now's, and now's. */
const ticks = computed(() => {
  const nx = now.value.x;
  const names = [...quarters.value.map((at) => ({ x: x(at), text: clockText(frame.value.start + at, lang.value) })), { x: W.value, text: "24:00" }]
    .filter((tick) => Math.abs(tick.x - nx) > CLEAR)
    .map((tick) => ({ ...tick, now: false }));
  names.push({ x: nx, text: clockText(frame.value.now, lang.value), now: true });
  const half = 16;
  return names.map((tick) => ({ ...tick, align: tick.x < half ? "start" : tick.x > W.value - half ? "end" : "middle" }));
});

/* ---------- now against yesterday ---------- */

function signed(tokens: number): string {
  return new Intl.NumberFormat(lang.value, { notation: "compact", maximumFractionDigits: 1, signDisplay: "exceptZero" }).format(tokens);
}

const beforeLabel = computed(() => (before.value ? { y: Math.max(9, y(beforeTotal.value) - 5), text: t("fuel.side.yesterday", { tokens: compactText(beforeTotal.value, lang.value) }) } : null));

/** About how wide a chip of `text` is: 10 px mono, a wide character twice a narrow one. */
function chipWidth(text: string): number {
  let width = 14;
  for (const ch of text) width += /[\u1100-\uffff]/.test(ch) ? 10 : 6.1;
  return width;
}

/** How far today is from yesterday at this time, by a bracket between the two right of now (left
 * of it at the day's very end), in a chip beside the bracket where the hours still to come leave
 * room for it, never over the line of the day so far. Else it stands at the plot's right end, the
 * first of these that touches neither the bracket nor yesterday's name: over the bracket, under
 * the name, under the bracket; with none, over the bracket, and the name gives way. */
const gap = computed(() => {
  const n = now.value;
  if (n.before === null || !before.value) return null;
  const text = signed(todayTotal.value - climbAt(before.value, nowAt.value));
  const width = chipWidth(t("fuel.side.delta", { delta: text }));
  const top = Math.min(n.y, n.before);
  const bottom = Math.max(n.y, n.before);
  const right = n.x + 12 <= W.value;
  const bx = right ? n.x + 7 : n.x - 7;
  if (right && bx + 6 + width <= W.value) {
    return { text, top, bottom, bx, tip: -3, named: true, style: { top: `${Math.min(H - 10, Math.max(8, (top + bottom) / 2)) - 8}px`, left: `${bx + 6}px` } };
  }
  const name = beforeLabel.value;
  const clear = (at: number) => at + 16 < top - 2 || at > bottom + 2;
  const named = (at: number) => !name || at > name.y + 2 || at + 16 < name.y - 10;
  const at = [top - 24, name ? name.y + 4 : -1, bottom + 8].find((at) => at >= 0 && at <= H - 16 && clear(at) && named(at));
  return {
    text,
    top,
    bottom,
    bx,
    tip: right ? -3 : 3,
    named: at !== undefined,
    style: { top: `${at ?? Math.max(0, top - 24)}px`, left: `${Math.max(0, W.value - width)}px` },
  };
});


/* ---------- pointed at ---------- */

const pointed = ref<number | null>(null);

function point(event: PointerEvent): void {
  if (!box.value) return;
  const r = box.value.getBoundingClientRect();
  pointed.value = Math.min(nowAt.value, Math.max(0, ((event.clientX - r.left) / r.width) * span.value));
}

const read = computed(() => {
  const at = pointed.value;
  if (at === null || !today.value) return null;
  const px = x(at);
  const mine = climbAt(today.value, at);
  const theirs = before.value ? climbAt(before.value, at) : null;
  const hour = bars.value.find((bar) => at >= bar.from && at < bar.to)?.i ?? null;
  return {
    x: px,
    y: todayCurve.value?.at(px) ?? y(mine),
    before: beforeCurve.value?.at(px) ?? null,
    hour,
    clock: clockText(frame.value.start + at, lang.value),
    mine: compactText(mine, lang.value),
    theirs: theirs === null ? null : compactText(theirs, lang.value),
    // Over the pointer, sliding from its left end at the day's start to its right end at the
    // day's end, so it never leaves the plot.
    style: { left: `${px}px`, transform: `translateX(${-(px / W.value) * 100}%)` },
  };
});
</script>

<template>
  <div
    ref="box"
    :class="['hours', 'fuel-hours', { pointed: read }]"
    :data-tone="tone"
    data-hinert
    role="img"
    :aria-label="t('fuel.side.hours')"
    @pointermove="point"
    @pointerleave="pointed = null"
  >
    <svg :width="W" :height="H + 6" :viewBox="`0 0 ${W} ${H + 6}`" aria-hidden="true">
      <defs>
        <linearGradient :id="`${id}-fill`" x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" style="stop-color: var(--tone); stop-opacity: 0.26" />
          <stop offset="1" style="stop-color: var(--tone); stop-opacity: 0" />
        </linearGradient>
        <filter :id="`${id}-glow`" x="-10%" y="-50%" width="120%" height="200%"><feGaussianBlur stdDeviation="2.4" /></filter>
      </defs>

      <line v-for="at in quarters.slice(1)" :key="at" class="grid" :x1="x(at)" :x2="x(at)" :y1="TOP - 4" :y2="BASE" />
      <line class="base" x1="0" :x2="W" :y1="BASE" :y2="BASE" />
      <line v-for="(m, i) in marks" :key="`m${i}`" :class="['mark', { big: m.big }]" :x1="m.x" :x2="m.x" :y1="BASE" :y2="BASE + (m.big ? 5 : 3)" />

      <rect v-for="bar in bars" :key="`b${bar.i}`" :class="['bar', 'rise', { lit: read?.hour === bar.i }]" :x="bar.x" :y="BASE - bar.h" :width="bar.w" :height="bar.h" />

      <path v-if="ghost" class="ghost rise" :d="ghost" />
      <text v-if="beforeLabel && gap?.named !== false" class="ghost-name rise" :x="W - 1" :y="beforeLabel.y" text-anchor="end">{{ beforeLabel.text }}</text>

      <template v-if="line">
        <path class="area rise" :d="area" :fill="`url(#${id}-fill)`" />
        <path class="glow draw" :d="line" pathLength="1" :filter="`url(#${id}-glow)`" />
        <path class="line draw" :d="line" pathLength="1" />
      </template>

      <g v-if="today" class="late">
        <template v-if="gap">
          <path class="bracket" :d="`M${gap.bx + gap.tip},${gap.top} H${gap.bx} V${gap.bottom} H${gap.bx + gap.tip}`" />
          <circle class="then" :cx="now.x" :cy="now.before ?? 0" r="2.6" />
        </template>
        <circle class="ring" :cx="now.x" :cy="now.y" r="3" />
        <circle class="dot" :cx="now.x" :cy="now.y" r="3" />
        <circle class="eye" :cx="now.x" :cy="now.y" r="1.2" />
      </g>

      <g v-if="read">
        <line class="cross" :x1="read.x" :x2="read.x" :y1="TOP - 4" :y2="BASE" />
        <circle v-if="read.before !== null" class="then" :cx="read.x" :cy="read.before" r="2.6" />
        <circle class="dot" :cx="read.x" :cy="read.y" r="3" />
      </g>
    </svg>

    <span v-if="gap" class="chip late" :style="gap.style">
      <Rich :text="t('fuel.side.delta')"><template #delta><b>{{ gap.text }}</b></template></Rich>
    </span>
    <span v-if="read" class="chip tag" :style="read.style">
      {{ read.clock }} ·
      <Rich :text="t('fuel.side.todayAt')"><template #tokens><b class="mine">{{ read.mine }}</b></template></Rich>
      <template v-if="read.theirs !== null">
        ·
        <Rich :text="t('fuel.side.yesterday')"><template #tokens><b>{{ read.theirs }}</b></template></Rich>
      </template>
    </span>

    <div class="ticks" aria-hidden="true">
      <span v-for="tick in ticks" :key="`${tick.now}${tick.text}`" :class="[tick.align, { now: tick.now }]" :style="{ left: `${tick.x}px` }">{{ tick.text }}</span>
    </div>
  </div>
</template>

<style scoped>
.hours {
  position: relative;
}

svg {
  display: block;
  overflow: visible;
}

.grid {
  stroke: var(--line-soft);
}

.base {
  stroke: var(--line-strong);
}

.mark {
  stroke: var(--line-strong);
}

.mark.big {
  stroke: var(--text-faint);
  stroke-opacity: 0.6;
}

.bar {
  fill: var(--tone);
  fill-opacity: 0.16;
}

.bar.lit {
  fill-opacity: 0.5;
}

.ghost {
  fill: none;
  stroke: var(--text-muted);
  stroke-opacity: 0.6;
  stroke-width: 1.2;
  stroke-dasharray: 3 3;
}

.ghost-name {
  font-family: var(--font-mono);
  font-size: 9.5px;
  fill: var(--text-faint);
}

.line,
.glow {
  fill: none;
  stroke: var(--tone);
  stroke-linejoin: round;
  stroke-linecap: round;
}

.line {
  stroke-width: 1.7;
}

.glow {
  stroke-width: 4;
  stroke-opacity: 0.35;
}

.bracket {
  fill: none;
  stroke: var(--text-soft);
  stroke-opacity: 0.8;
}

.then {
  fill: var(--bg-tile);
  stroke: var(--text-soft);
}

.dot {
  fill: var(--tone);
}

.eye {
  fill: #fff;
}

.ring {
  fill: none;
  stroke: var(--tone);
  transform-box: fill-box;
  transform-origin: center;
  animation: ring 1.8s ease-out infinite;
}

.cross {
  stroke: var(--text-soft);
  stroke-opacity: 0.6;
}

/* While a moment is pointed at, it tells its own; now's gap and yesterday's name step aside. */
.pointed .chip.late,
.pointed .ghost-name,
.pointed .bracket,
.pointed .late .then {
  visibility: hidden;
}

.chip {
  position: absolute;
  z-index: 1;
  height: 16px;
  padding: 0 6px;
  font-family: var(--font-mono);
  font-size: 10px;
  line-height: 14px;
  white-space: nowrap;
  color: var(--text-muted);
  background: var(--bg-tile);
  border: 1px solid var(--line-strong);
  pointer-events: none;
  font-variant-numeric: tabular-nums;
}

.chip b {
  font-weight: 400;
  color: var(--text);
}

.chip b.mine {
  color: var(--tone);
}

.tag {
  top: 0;
}

.ticks {
  position: relative;
  height: 12px;
  margin-top: 1px;
  font-family: var(--font-mono);
  font-size: 10px;
  line-height: 12px;
  color: var(--text-faint);
  font-variant-numeric: tabular-nums;
}

.ticks > span {
  position: absolute;
  top: 0;
  transform: translateX(-50%);
  white-space: nowrap;
}

.ticks > span.start {
  transform: none;
}

.ticks > span.end {
  transform: translateX(-100%);
}

.ticks > span.now {
  color: var(--tone);
}

:root[data-theme="light"] .ticks > span.now {
  color: color-mix(in srgb, var(--tone) 60%, var(--ink));
}

/* As the counts come in (the frame stands already): today's line is drawn from the left, what
   stands under it comes up, now's point and its gap last. */
.draw {
  stroke-dasharray: 1;
  animation: draw 1.1s cubic-bezier(0.3, 0.6, 0.2, 1) both;
}

.rise {
  animation: rise 0.9s 0.45s ease-out both;
}

.late {
  animation: rise 0.4s 1.05s ease-out both;
}

@keyframes draw {
  from {
    stroke-dashoffset: 1;
  }
  to {
    stroke-dashoffset: 0;
  }
}

@keyframes rise {
  from {
    opacity: 0;
  }
}

@keyframes ring {
  from {
    transform: scale(1);
    opacity: 0.7;
  }
  to {
    transform: scale(3.6);
    opacity: 0;
  }
}
</style>

<style>
/* Still (the kit's h-still: less motion asked for, the ground frozen, Performans) and shots
   (h-frozen): drawn whole at once, without its pulse. Performans draws no glow. */
:is(html.h-still, html.h-frozen) .fuel-hours :is(.draw, .rise, .late) {
  animation: none;
}

:is(html.h-still, html.h-frozen) .fuel-hours .ring,
html[data-look="performance"] .fuel-hours .glow {
  display: none;
}
</style>
