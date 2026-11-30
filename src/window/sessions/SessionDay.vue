<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from "vue";

import { clock, clockRange, dayName, duration, hourTicks, pct } from "../../lib/day";
import { KIT } from "../../lib/hud/kit";
import { t } from "../../lib/i18n";
import { ALL, periodLabel, type Period } from "../../lib/period";
import { sessionRange } from "../../lib/sessions";
import type { SessionRow } from "../../lib/types";

/** A session's day: its work (solid) and its waits on you (hatched) on the hours around them,
 * and what they add up to. `period`: the days shown (null: today); every day's has the sums
 * alone, no hours to draw them on. `sweep`: when the details' sheet last turned over, on the kit's
 * clock: the track draws in again from then (-9: from its own entrance). */
const props = withDefaults(defineProps<{ row: SessionRow; now: number; period?: Period; sweep?: number }>(), { period: null, sweep: -9 });

const today = computed(() => props.row.today);
const spans = computed(() => today.value?.spans ?? []);
/** Still running, today: the hours reach now, and now is marked. */
const live = computed(() => props.period === null && props.row.phase !== "ended");
const label = computed(() => periodLabel(props.period, dayName(props.now)));
const range = computed(() => sessionRange(spans.value, props.now, live.value));

/** The hour row's width, so labels are spaced to fit and step aside for now. */
const axis = ref<HTMLElement | null>(null);
const axisWidth = ref(0);
const observer = new ResizeObserver(([entry]) => (axisWidth.value = entry.contentRect.width));

watch(axis, (element, old) => {
  if (old) observer.unobserve(old);
  if (element) observer.observe(element);
});

onBeforeUnmount(() => observer.disconnect());

const ticks = computed(() => hourTicks(range.value, axisWidth.value, live.value ? props.now : null));
const nowLeft = computed(() => (live.value && range.value ? `${pct(props.now, range.value)}%` : null));

const blocks = computed(() =>
  spans.value.map((span, i) => {
    const left = pct(span.start, range.value);
    const lasted = duration(span.end - span.start);
    return {
      key: i,
      kind: span.kind,
      style: { left: `${left}%`, width: `${Math.max(pct(span.end, range.value) - left, 0.6)}%` },
      title: `${t(span.kind === "work" ? "day.tip.work" : "day.tip.wait", { duration: lasted })} · ${clockRange(span.start, span.end)}`,
    };
  }),
);

/* ---------- the track as the kit draws it (the canvas's trackPainter, pages/sessions.js) ---------- */

const HALF_HOUR = 30 * 60 * 1000;
const out3 = (x: number): number => 1 - (1 - Math.min(1, Math.max(0, x))) ** 3;

/** The span at work right now: a wait on you breathes (`.span.wait.on`). */
const active = computed(() => {
  if (!live.value) return -1;
  const row = props.row;
  const kind = row.phase === "working" ? "work" : row.phase === "waiting" && (row.turn?.kind === "permission" || row.turn?.kind === "asking") ? "wait" : null;
  if (!kind) return -1;
  let at = -1;
  spans.value.forEach((span, i) => {
    if (span.kind === kind && props.now - span.end < 90_000 && (at < 0 || span.end >= spans.value[at].end)) at = i;
  });
  return at;
});

const track = ref<HTMLElement | null>(null);
const spansEl = ref<HTMLElement | null>(null);

/** The spans' sweep, held at the kit's own `rev` each frame (a paused animation of their clip, so
 * nothing is written into the page): the edge and the kit's light at it keep one clock, whatever
 * the frame rate. Kept at its end once whole; made again for each new `.spans` (each turn). A paused
 * animation stays on the document's timeline, holding its element, until it is cancelled: the old one
 * is cancelled when a new `.spans` takes its place and when the bar goes, or every Sessions page left
 * would stay in memory. */
const SWEEP: Keyframe[] = [{ clipPath: "inset(0 100% 0 0)" }, { clipPath: "inset(0 0 0 0)" }];
let sweepAnim: Animation | null = null;
function sweepTo(rev: number): void {
  const el = spansEl.value;
  if (!el) return;
  if (!sweepAnim || (sweepAnim.effect as KeyframeEffect | null)?.target !== el) {
    sweepAnim?.cancel();
    sweepAnim = el.animate(SWEEP, { duration: 1000, fill: "both" });
    sweepAnim.pause();
  }
  sweepAnim.currentTime = rev * 1000;
}

/** Under the spans: the hours faintly (each hour brighter than its half), the floor, and the line of
 * light at the edge of the spans' sweep (0.15 s after the sheet turned or came in, over 0.7 s). The
 * spans and now are the page's own, drawn as the Today page's lanes draw theirs (`.spans`), swept
 * in at this light (sweepTo). */
// eslint-disable-next-line @typescript-eslint/no-explicit-any
function paintTrack(g: any): void {
  const r = range.value;
  if (!r) return;
  const { put, R, ent, time, still } = g;
  const xt = (at: number): number => R.x + ((at - r.from) / (r.to - r.from)) * R.w;
  const rev = still ? 1 : out3((time - Math.max(g.born, props.sweep) - 0.15) / 0.7);
  if (rev < 1) g.animate();
  sweepTo(rev);
  const xr = R.x + rev * R.w;
  const cy = R.y + R.h / 2;
  for (let at = r.from; at <= r.to; at += HALF_HOUR) put(0, xt(at), cy, 0.25, R.h / 2 - 1, "ink", ((at - r.from) % (2 * HALF_HOUR) ? 0.035 : 0.09) * ent);
  put(0, R.x + R.w / 2, R.y + R.h - 0.5, R.w / 2, 0.25, "ink", 0.08 * ent, 0, 1);
  if (rev < 1 && rev > 0) put(10, xr, cy, 0.5, R.h / 2, g.lock, 0.5 * (1 - rev) * ent, 0, 0, 0, 0, 0, 26);
}
watch(track, (el, was) => {
  if (was) KIT.paint(was, null);
  if (el) KIT.paint(el, paintTrack);
});
onBeforeUnmount(() => {
  if (track.value) KIT.paint(track.value, null);
  sweepAnim?.cancel();
  sweepAnim = null;
});

/** The bar as one sentence, for screen readers. */
const summary = computed(() => {
  const day = today.value;
  if (!day || !spans.value.length) return "";
  const first = Math.min(...spans.value.map((span) => span.start));
  const last = Math.max(...spans.value.map((span) => span.end));
  return t("sessions.day.summary", { work: duration(day.work), wait: duration(day.wait), range: clockRange(first, last) });
});

const stats = computed(() => {
  const day = today.value;
  if (!day) return [];
  const list = [
    { key: "work", label: t("sessions.stat.worked"), value: duration(day.work) },
    { key: "wait", label: t("sessions.stat.waited"), value: duration(day.wait) },
    { key: "turns", label: t("sessions.stat.turns"), value: String(day.turns) },
  ];
  if (props.row.subagents > 0) list.push({ key: "agents", label: t("sessions.stat.subagents"), value: String(props.row.subagents) });
  return list;
});
</script>

<template>
  <section class="block" :aria-label="label">
    <div class="section-label">{{ label }}</div>

    <template v-if="range">
      <div ref="track" class="track" data-h="spark" role="img" :aria-label="summary">
        <i v-for="tick in ticks.filter((tick) => tick.major)" :key="tick.at" class="hour" :style="{ left: tick.left }"></i>
        <!-- Made again at each turn of the sheet (`sweep`), so the spans sweep in again. -->
        <span ref="spansEl" :key="sweep" class="spans">
          <i v-for="block in blocks" :key="block.key" :class="['span', block.kind, { on: block.key === active }]" :style="block.style" :title="block.title"></i>
        </span>
        <i v-if="nowLeft" class="now" :style="{ left: nowLeft }"></i>
      </div>
      <div ref="axis" class="axis" aria-hidden="true">
        <span v-for="tick in ticks" :key="tick.at" class="tick" :style="{ left: tick.left, transform: `translateX(-${tick.left})` }">{{ tick.label }}</span>
        <span v-if="nowLeft" class="tick now-label" :style="{ left: nowLeft, transform: `translateX(-${nowLeft})` }" :title="clock(now)">{{
          t("sessions.day.now")
        }}</span>
      </div>
    </template>
    <p v-else-if="period !== ALL" class="none">{{ t("sessions.day.none") }}</p>

    <dl v-if="stats.length" class="stats" :style="{ '--columns': stats.length === 4 ? 2 : 3 }">
      <div v-for="stat in stats" :key="stat.key" class="stat">
        <dt class="stat-label">{{ stat.label }}</dt>
        <dd :class="['stat-value', { empty: stat.value === '—' }]">{{ stat.value }}</dd>
      </div>
    </dl>
  </section>
</template>

<style scoped src="../detail/detail.css"></style>
<style scoped>
/* The canvas's track (.dt-track, 26px): no well, the spans on the glass over a hairline floor. The
   kit draws the hours, the floor and the sweep's light with WebGL (paintTrack); the spans and now
   are these, as the Today page's lanes have them (day/DayLane: .block.work, .block.wait, .now). */
.track {
  position: relative;
  height: 26px;
  box-shadow: inset 0 -1px 0 var(--line-soft);
  overflow: hidden;
}

.track i {
  position: absolute;
  top: 0;
  bottom: 0;
}

.spans {
  position: absolute;
  inset: 0;
}

:root.h-gl .track {
  box-shadow: none;
}

:root.h-gl .track .hour {
  opacity: 0;
}

/* The hours, faintly, under the spans. */
.hour {
  width: 1px;
  background: var(--line-card);
}

/* As high as the Today page's, square, and in its colours. */
.track .span {
  top: 5px;
  bottom: 5px;
  box-sizing: border-box;
}

.span.work {
  background: var(--work);
  box-shadow: var(--work-shine);
}

.span.wait {
  border: 1px dashed color-mix(in srgb, var(--claude) 85%, transparent);
  background: repeating-linear-gradient(135deg, color-mix(in srgb, var(--claude) 32%, transparent) 0 3px, transparent 3px 7px);
}

/* Swept in from the left with the kit's light at its edge (paintTrack, sweepTo), hidden until the
   kit's first frame of them; still, or without the kit's light, they stand at once. */
:root.h-gl:not(.h-still):not(.h-frozen) .spans {
  clip-path: inset(0 100% 0 0);
}

/* The wait on you right now breathes. */
:root:not(.h-still):not(.h-frozen) .span.wait.on {
  animation: breathe 3s ease-in-out infinite;
}

@keyframes breathe {
  50% {
    opacity: 0.4;
  }
}

.now {
  width: 1.5px;
  margin-left: -0.75px;
  background: var(--text-strong);
  box-shadow: 0 0 8px color-mix(in srgb, var(--text-strong) 50%, transparent);
  opacity: 0.85;
}

/* Each label on its hour, moved back by its own width times how far along it is: centred in the
   middle, flush with the bar at its ends, so none reaches past the bar. */
.axis {
  position: relative;
  height: 14px;
  margin-top: -6px;
}

.tick {
  position: absolute;
  top: 0;
  font-family: var(--font-mono);
  font-size: 11px;
  line-height: 14px;
  color: var(--text-faint);
  white-space: nowrap;
}

.now-label {
  color: var(--text-muted);
  font-family: var(--font);
}

.none {
  margin: 0;
  font-size: 12px;
  color: var(--text-subtle);
}

.stats {
  display: grid;
  /* Three side by side; four as two pairs, never three and one. */
  grid-template-columns: repeat(var(--columns), minmax(0, 1fr));
  gap: 10px;
  margin: 4px 0 0;
}

.stat {
  display: flex;
  flex-direction: column-reverse;
  gap: 2px;
  min-width: 0;
}

.stat-value {
  margin: 0;
  font-size: 17px;
  font-weight: 600;
  color: var(--text-strong);
  white-space: nowrap;
}

.stat-value.empty {
  color: var(--text-faint);
}

.stat-label {
  font-size: 12px;
  color: var(--text-subtle);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
</style>
