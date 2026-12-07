<script setup lang="ts">
// A run's jobs as a timing screen's sectors (lib/checkpoint): each job a segment, green when it passed,
// red when it failed, filling by the last green run's length while it runs, grey while it waits or
// was skipped. A run that started no job is one dashed, empty sector. The road's gates draw the
// same bar (lib/night/paint). However many jobs a run has, the bar keeps to its width: a word under
// each sector while they have room for one, else one line under the whole bar ("28/30 jobs").
// The pointer on a sector shows its job's whole name and how long it took, in Pitwall's own tooltip.
import { computed, onBeforeUnmount, onMounted, ref } from "vue";

import HoverTip from "./HoverTip.vue";
import { useHoverTip } from "../lib/hoverTip";
import { t } from "../lib/i18n";
import { stepFill, span } from "../lib/checkpoint";
import { now } from "../lib/store";
import type { RunStep } from "../lib/types";

const props = withDefaults(defineProps<{ steps: RunStep[]; size?: "sm" | "md" | "lg"; labels?: boolean }>(), { size: "md", labels: false });

/** The sector the pointer is on (its job's index; -1 the empty sector of a run with no job). */
const tip = useHoverTip<number>();
const tipShown = computed(() => {
  const at = tip.shown.value;
  if (!at) return null;
  if (at.key < 0) return { anchor: at.anchor, title: t("checkpoint.run.noJobs"), lines: [] };
  const step = props.steps[at.key];
  if (!step) return null;
  const line = step.took ? span(step.took) : step.state === "running" ? t("checkpoint.running") : null;
  return { anchor: at.anchor, title: step.part ? `${step.name} › ${step.part}` : step.name, lines: line ? [line] : [] };
});
function tipEnter(event: PointerEvent, key: number): void {
  if (event.pointerType !== "touch") tip.enter(event.currentTarget as Element, key);
}

/** The room a sector needs for a word under it. */
const WORD_ROOM = 26;
/** More jobs than this narrow the gaps between them. */
const MANY = 12;

const root = ref<HTMLElement | null>(null);
const width = ref(0);
let watcher: ResizeObserver | null = null;
onMounted(() => {
  if (!root.value) return;
  watcher = new ResizeObserver(([entry]) => (width.value = entry.contentRect.width));
  watcher.observe(root.value);
});
onBeforeUnmount(() => watcher?.disconnect());

/** A word under each sector: only while each has the room for one. */
const named = computed(() => props.labels && width.value > 0 && width.value / Math.max(1, props.steps.length) >= WORD_ROOM);
/** One line under the whole bar in their place: how many jobs passed. */
const summed = computed(() => props.labels && props.steps.length > 0 && !named.value);
const passed = computed(() => props.steps.filter((step) => step.state === "ok").length);
</script>

<template>
  <span ref="root" :class="['sectors', size, { labels, many: steps.length > MANY, summed }]">
    <span v-if="!steps.length" class="sec nojob" @pointerenter="tipEnter($event, -1)" @pointerleave="tip.leave()" @pointerdown="tip.hide()">
      <span class="bar"></span>
      <span v-if="labels" class="secl">{{ t("checkpoint.gate.noJobs") }}</span>
    </span>
    <span v-for="(step, i) in steps" :key="i" :class="['sec', step.state]" @pointerenter="tipEnter($event, i)" @pointerleave="tip.leave()" @pointerdown="tip.hide()">
      <span class="bar"><span v-if="step.state === 'running'" class="fill" :style="{ width: Math.round(stepFill(step, now) * 100) + '%' }"></span></span>
      <span v-if="named" class="secl">{{ step.name }}</span>
    </span>
    <span v-if="summed" class="secl sum">{{ t("checkpoint.gate.jobs", { done: passed, all: steps.length }) }}</span>
    <HoverTip v-if="tipShown" :anchor="tipShown.anchor" :title="tipShown.title" :lines="tipShown.lines" />
  </span>
</template>

<style scoped>
.sectors {
  display: inline-flex;
  gap: 3px;
  min-width: 0;
  flex-shrink: 0;
}
/* A matrix of many jobs: hairline gaps, so the sectors keep to the bar's width. */
.sectors.many {
  gap: 1px;
}
/* The count under the whole bar takes a line of its own. */
.sectors.summed {
  flex-wrap: wrap;
  row-gap: 3px;
}
.sec {
  display: flex;
  flex-direction: column;
  gap: 3px;
  flex: 1 1 0;
  min-width: 0;
}
.bar {
  position: relative;
  display: block;
  height: 5px;
  overflow: hidden;
  background: color-mix(in srgb, var(--text-faint) 26%, transparent);
}
.sm .bar {
  height: 4px;
}
.lg .bar {
  height: 7px;
}
.sec.ok .bar {
  background: var(--run);
  box-shadow: 0 0 6px var(--run-glow);
}
.sec.failed .bar {
  background: var(--crash);
  box-shadow: 0 0 7px color-mix(in srgb, var(--crash) 60%, transparent);
}
.sec.running .bar {
  background: color-mix(in srgb, var(--text-strong) 14%, transparent);
}
.sec.running .fill {
  position: absolute;
  inset: 0 auto 0 0;
  background: linear-gradient(90deg, color-mix(in srgb, var(--text-strong) 55%, transparent), var(--text-strong));
  box-shadow: 0 0 8px color-mix(in srgb, var(--text-strong) 45%, transparent);
  transition: width 1s linear;
}
.sec.skipped .bar {
  background: color-mix(in srgb, var(--text-faint) 14%, transparent);
}
.secl {
  font-family: var(--font-mono);
  font-size: 9.5px;
  line-height: 1;
  letter-spacing: 0.02em;
  color: var(--text-faint);
  text-align: center;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.secl.sum {
  flex: 0 0 100%;
}
.sec.failed .secl {
  color: var(--crash-text);
}
/* No job started: a dashed red sleeve, empty inside. */
.sec.nojob .bar {
  background: repeating-linear-gradient(90deg, color-mix(in srgb, var(--crash) 70%, transparent) 0 6px, transparent 6px 10px);
  opacity: 0.85;
}
.sec.nojob .secl {
  color: var(--crash-text);
}
.sec.running .secl {
  color: var(--text-soft);
}
</style>
