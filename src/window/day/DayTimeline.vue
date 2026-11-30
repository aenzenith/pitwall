<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";

import { clock, hourTicks, pct, type Lane, type Live, type TimeRange } from "../../lib/day";
import { t } from "../../lib/i18n";
import type { DaySummary } from "../../lib/types";
import DayLane from "./DayLane.vue";

/** `range`: the hours shown; `selected`: the selected project's path; `live`: Claude, right now, by project path. */
const props = defineProps<{ day: DaySummary; lanes: Lane[]; range: TimeRange | null; selected: string | null; live: Map<string, Live> }>();
const emit = defineEmits<{ select: [path: string] }>();

/** The hour row's width, so labels are spaced to fit and step aside for the now marker. */
const axis = ref<HTMLElement | null>(null);
const axisWidth = ref(0);
const axisObserver = new ResizeObserver(([entry]) => (axisWidth.value = entry.contentRect.width));

watch(axis, (element, old) => {
  if (old) axisObserver.unobserve(old);
  if (element) axisObserver.observe(element);
});

/** The lanes drawn: at first one more than the window can show under the head, the totals and the
 * axis (about 280 px; a lane is about 60 px high), then that many more each frame until all are,
 * so a day of many projects doesn't hold up the page's first frame. Once all are drawn, all stay
 * drawn (a project that comes later, another day). */
const FIRST = Math.max(4, Math.ceil((window.innerHeight - 280) / 60) + 1);
const shown = ref(FIRST);
let growing = 0;
function grow(): void {
  growing = 0;
  if (shown.value >= props.lanes.length) {
    shown.value = Infinity;
    return;
  }
  growing = requestAnimationFrame(() => {
    shown.value += FIRST;
    grow();
  });
}
const drawn = computed(() => (shown.value >= props.lanes.length ? props.lanes : props.lanes.slice(0, shown.value)));

onMounted(grow);

onBeforeUnmount(() => {
  axisObserver.disconnect();
  cancelAnimationFrame(growing);
});

const ticks = computed(() => hourTicks(props.range, axisWidth.value, props.day.today ? props.day.now : null));
const nowLeft = computed(() => (props.day.today ? `${pct(props.day.now, props.range)}%` : null));
</script>

<template>
  <div class="timeline" role="group" :aria-label="t('day.timeline')">
    <div ref="axis" class="axis">
      <span v-for="tick in ticks" :key="tick.at" class="tick" :style="{ left: tick.left }">{{ tick.label }}</span>
      <span v-if="nowLeft" class="now-pill" :style="{ left: nowLeft }"><i></i>{{ clock(day.now) }}</span>
    </div>

    <!-- The kit's list (lib/hud): its selection light glides from lane to lane, cut by the box as it scrolls. -->
    <div class="lanes" data-h="list" data-hclip>
      <DayLane
        v-for="lane in drawn"
        :key="lane.project.path"
        :lane="lane"
        :on="lane.project.path === selected"
        :ticks="ticks"
        :now-left="nowLeft"
        :live="live.get(lane.project.path)"
        @select="emit('select', lane.project.path)"
      />
    </div>
  </div>
</template>

<style scoped>
.timeline {
  flex: 1 1 auto;
  min-height: 0;
  display: flex;
  flex-direction: column;
  gap: 4px;
}

/* Lines up with the tracks: lane padding 10 + label 160 + gap 18, and the lane's 10 on the right. */
.axis {
  position: relative;
  flex-shrink: 0;
  height: 20px;
  margin: 0 10px 0 188px;
}

.tick {
  position: absolute;
  top: 0;
  transform: translateX(-50%);
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--text-faint);
  white-space: nowrap;
}

.now-pill {
  position: absolute;
  top: -1px;
  z-index: 1;
  transform: translateX(-50%);
  height: 18px;
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding: 0 7px;
  font-family: var(--font-mono);
  font-size: 11px;
  font-weight: 600;
  /* The canvas's now: lit words on the glass, no pill. */
  color: var(--text-strong);
  white-space: nowrap;
}

.now-pill i {
  display: none;
  position: relative;
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: var(--run);
}

/* The dot's pulse: a disc of its colour grown out of it, 5 px at most, and faded; only scaled and
   faded, so the compositor runs it (a spread shadow had the pill redrawn every frame). Drawn at
   its largest and scaled down, so it stays sharp. */
.now-pill i::after {
  content: "";
  position: absolute;
  inset: -5px;
  border-radius: 50%;
  background: var(--run);
  animation: pulse 2s ease-in-out infinite;
}

@keyframes pulse {
  0%,
  100% {
    transform: scale(0.375);
    opacity: 0.55;
  }
  50% {
    transform: scale(1);
    opacity: 0;
  }
}

.lanes {
  flex: 1 1 auto;
  min-height: 0;
  overflow-x: hidden;
  overflow-y: auto;
  display: flex;
  flex-direction: column;
  gap: 2px;
  /* The kit draws the selected lane's brackets and its light on the lane's edges (lib/hud), and a
     box that scrolls cuts what lies past it: this one reaches 4 px past the lanes above and below
     (into the gap under the axis and the one over the legend) and 6 px at their sides (into the
     sheet's own room), so a lane's light stays whole while the lanes stand where the axis has them. */
  margin: -4px -6px;
  padding: 4px 6px;
  /* The sheet ends above the terminal panel (DayView: `--panel-over`), so the lanes need no room for it. */
}

</style>
