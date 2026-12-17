<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";

import Icon from "../components/Icon.vue";
import { lane, namesAgents, timeRange, type Live } from "../lib/day";
import { claudeLine, namesAgent } from "../lib/format";
import { t } from "../lib/i18n";
import { pickRequest } from "../lib/open";
import { keepDay, keptDay } from "../lib/dayCache";
import { api, now, snapshot, visible } from "../lib/store";
import { useTeleportTarget } from "../lib/teleport";
import { provideTooltip } from "../lib/tooltip";
import type { DaySummary } from "../lib/types";
import DayHeader from "./day/DayHeader.vue";
import DayLegend from "./day/DayLegend.vue";
import DaySide from "./day/DaySide.vue";
import DayTimeline from "./day/DayTimeline.vue";
import DayTotals from "./day/DayTotals.vue";

/** Today is fetched again this often while it is shown. */
const REFRESH_MS = 30_000;

/** The day shown: today's as last kept (lib/dayCache) until the core answers again. */
const day = ref<DaySummary | null>(keptDay(null));
/** The day shown, `YYYY-MM-DD`; null is today. */
const date = ref<string | null>(null);
const selectedPath = ref<string | null>(day.value?.projects[0]?.path ?? null);
/** The tooltip as drawn, kept inside the window (lib/tooltip). */
const tipEl = ref<HTMLElement | null>(null);
const tooltip = provideTooltip(tipEl);
const tip = tooltip.tip;
const announced = tooltip.announced;
/** The tooltip lies over every root, the open terminal panel too: a tip root on `<body>`. */
const teleportTo = useTeleportTarget();

let asked = 0;

function show(summary: DaySummary): void {
  day.value = summary;
  // The selection stays put while the lanes reorder.
  if (!summary.projects.some((p) => p.path === selectedPath.value)) selectedPath.value = summary.projects[0]?.path ?? null;
}

async function load(): Promise<void> {
  const ask = ++asked;
  const asking = date.value;
  try {
    const summary = await api.daySummary(asking);
    keepDay(asking, summary);
    if (ask !== asked) return;
    show(summary);
  } catch {
    // Kept as it was; the next refresh tries again.
  }
}

/* ---------- the day ---------- */

const projects = computed(() => day.value?.projects ?? []);

/** Whole hours around what happened (and now, today), at least eight of them. */
const range = computed(() => timeRange(day.value));

/** The day's tokens, each agent's apart (D8), with the share of its week they took. */
const spend = computed(() => day.value?.spend ?? null);
const codexSpend = computed(() => day.value?.codexSpend ?? null);
/** The day names its agents: Claude isn't the only one on, or another was at work or used tokens that day. */
const agents = computed(() => namesAgents(projects.value, namesAgent.value) || !!codexSpend.value?.tokens);

const lanes = computed(() => projects.value.map((project) => lane(project, range.value, spend.value, codexSpend.value)));

/** Live, whatever day is shown: where Claude waits on you (a notification not read yet) or
    works, by project; waiting wins, as in the project list. */
const liveProjects = computed(() => {
  const found = new Map<string, Live>();
  for (const p of snapshot.value?.projects ?? []) {
    if (p.claude) found.set(p.path, { phase: "waiting", text: claudeLine(p, now.value), done: p.claude.kind === "finished" });
    else if (p.claudeWorking) found.set(p.path, { phase: "working", text: t("claude.working") });
  }
  return found;
});

const selected = computed(() => projects.value.find((p) => p.path === selectedPath.value) ?? projects.value[0] ?? null);

// A project brought up on its terminal from outside the window (lib/open: pickRequest): selected
// among the day's projects too, when the day shown has it.
watch(pickRequest, (asked) => {
  if (asked && projects.value.some((p) => p.path === asked.path)) selectedPath.value = asked.path;
});

/* ---------- life ---------- */

let timer: number | undefined;

watch(date, () => {
  tooltip.hide();
  // A day looked at before shows at once; any other keeps the one shown until it comes.
  const kept = keptDay(date.value);
  if (kept) show(kept);
  void load();
});

onMounted(() => {
  void load();
  // Today keeps up while the window is on screen; off screen it waits, and catches up on return.
  timer = window.setInterval(() => {
    if (visible.value && (!day.value || day.value.today)) void load();
  }, REFRESH_MS);
});

watch(visible, (on) => {
  if (on && (!day.value || day.value.today)) void load();
});

onBeforeUnmount(() => window.clearInterval(timer));
</script>

<template>
  <div class="day">
    <DayHeader v-model:date="date" :day="day" />

    <!-- The HUD's room (lib/hud): the day's totals and its timeline stacked on the left, the
         project's side on the right, each a sheet; the terminal panel lies over them, open, and
         never makes them shorter. -->
    <div class="body">
      <div class="column" :aria-busy="day ? undefined : 'true'">
        <!-- The sheets stand from the first frame: until the day comes (the core reads its file and
             asks Git in every listed project) they hold its place, empty, so their glass comes in
             meanwhile and the same sheets take the day. -->
        <template v-if="!day || projects.length">
          <section class="sheet sum" data-h="sheet" data-bend="left" data-cut="4 14 4 14" data-grid="0 0 0 0">
            <DayTotals v-if="day" :projects="projects" :spend="spend" :codex-spend="codexSpend" :agents="agents" :lanes="lanes" :selected="selected?.path ?? null" @select="selectedPath = $event" />
            <div v-else :class="['waiting-sum', { agents: namesAgent }]" aria-hidden="true">
              <span class="waiting-totals"><i v-for="n in 4" :key="n"><b></b><b></b></i></span>
              <b class="waiting-split"></b>
            </div>
          </section>
          <section class="sheet tl" data-h="sheet" data-bend="left" data-top="flat" data-cut="4 14 4 14" data-grid="0 0 0 0">
            <template v-if="day">
              <DayTimeline :day="day" :lanes="lanes" :range="range" :selected="selected?.path ?? null" :live="liveProjects" @select="selectedPath = $event" />
              <DayLegend :agents="agents" />
            </template>
            <div v-else class="waiting-lanes" aria-hidden="true">
              <i v-for="n in 8" :key="n"><b></b><b></b></i>
            </div>
          </section>
        </template>

        <section v-else-if="day" class="sheet empty" data-h="sheet" data-bend="left" data-cut="4 14 4 14" data-grid="0 0 0 0">
          <Icon name="calendar" :size="28" />
          <p>{{ t("day.empty") }}<br />{{ t(agents ? "day.emptyHint.agents" : "day.emptyHint") }}</p>
        </section>
      </div>

      <DaySide :selected="selected" :spend="spend" :codex-spend="codexSpend" :agents="agents" />
    </div>

    <span id="lane-keys" class="sr-only">{{ t("day.laneKeys") }}</span>
    <div class="sr-only" aria-live="polite">{{ announced }}</div>

    <Teleport :to="teleportTo()">
      <div v-if="tip" ref="tipEl" class="tip" data-hroot="tip" data-h="pane" data-cut="5 5 5 5" role="tooltip" :style="{ left: `${tip.x}px`, top: `${tip.y}px` }">
        <span :class="['tip-title', tip.tone]">{{ tip.title }}</span>
        <span v-if="tip.detail" class="tip-detail">{{ tip.detail }}</span>
      </div>
    </Teleport>
  </div>
</template>

<style scoped>
.day {
  flex-grow: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  overflow: clip;
}

/* The sheets' room (the canvas's Today): two columns under the head, down to the terminal panel's
   tab row; open, the panel lies over them and they keep their height (the user's word, 2026-12-11). */
.body {
  flex: 1 1 auto;
  min-height: 0;
  display: flex;
  gap: 12px;
  padding: 16px 14px 12px;
}

.column {
  flex-grow: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 12px;
}

.sheet {
  position: relative;
  min-width: 0;
  display: flex;
  flex-direction: column;
}

.sum {
  flex-shrink: 0;
  padding: 16px 22px 14px 24px;
}

.tl {
  flex: 1 1 auto;
  min-height: 0;
  gap: 10px;
  padding: 14px 18px 12px 22px;
}

/* ---------- the day's place while it comes ---------- */

/* As tall as the totals it stands for (DayTotals: a line of figures, the split and its legend;
   taller while the day names its agents), so nothing moves when they come. */
.waiting-sum {
  height: 91px;
  display: flex;
  flex-direction: column;
  gap: 22px;
}

.waiting-sum.agents {
  height: 143px;
}

.waiting-totals {
  display: flex;
  gap: 26px;
}

.waiting-totals i {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.waiting-sum b,
.waiting-lanes b {
  display: block;
  border-radius: 2px;
  background: var(--bg-well);
}

.waiting-totals b:first-child {
  width: 56px;
  height: 8px;
}

.waiting-totals b:last-child {
  width: 84px;
  height: 20px;
}

.waiting-split {
  height: 5px;
}

/* The lanes' places, under the axis's: a name and its time, then the track's floor. */
.waiting-lanes {
  flex: 1 1 auto;
  min-height: 0;
  overflow: hidden;
  display: flex;
  flex-direction: column;
  gap: 2px;
  padding-top: 24px;
}

.waiting-lanes i {
  position: relative;
  flex-shrink: 0;
  height: 61px;
  box-sizing: border-box;
  display: flex;
  flex-direction: column;
  justify-content: center;
  gap: 7px;
  padding: 0 10px 0 36px;
}

/* Where a lane's track lies (DayLane: padding 10, its label 160 and the gap 18). */
.waiting-lanes i::after {
  content: "";
  position: absolute;
  left: 188px;
  right: 10px;
  bottom: 7px;
  height: 1px;
  background: var(--line-soft);
}

.waiting-lanes b:first-child {
  width: 96px;
  height: 9px;
}

.waiting-lanes b:last-child {
  width: 56px;
  height: 7px;
}

.empty {
  flex-grow: 1;
  align-items: center;
  justify-content: center;
  gap: 14px;
  text-align: center;
  color: var(--text-muted);
}

.empty p {
  margin: 0;
  line-height: 1.6;
}

/* ---------- tooltip ---------- */

.tip {
  position: fixed;
  z-index: 90;
  transform: translate(-50%, calc(-100% - 8px));
  display: flex;
  flex-direction: column;
  gap: 3px;
  max-width: 340px;
  padding: 9px 11px;
  border-radius: 9px;
  background: var(--bg-tip);
  -webkit-backdrop-filter: var(--glass-blur-strong);
  backdrop-filter: var(--glass-blur-strong);
  border: 1px solid var(--line-bold);
  box-shadow: var(--shadow-tip);
  font-size: 12px;
  pointer-events: none;
}

/* The kit draws the tip's pane (lib/hud: a tip root); its own glass steps back while it does. */
:root.h-gl .tip {
  border-color: transparent;
  background: transparent;
  box-shadow: none;
  -webkit-backdrop-filter: none;
  backdrop-filter: none;
}

.tip-title {
  font-weight: 600;
  color: var(--text-strong);
}

.tip-title.claude {
  color: var(--claude-soft);
}

.tip-title.server {
  color: var(--run-text);
}

.tip-title.crash {
  color: var(--crash-text);
}

.tip-detail {
  font-family: var(--font-mono);
  color: var(--text-muted);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
</style>
