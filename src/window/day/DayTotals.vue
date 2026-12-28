<script setup lang="ts">
import { computed, ref } from "vue";

import { dayTotals, projectColors, timeSplit, type Lane, type SplitPart } from "../../lib/day";
import { language, t } from "../../lib/i18n";
import { useTooltip } from "../../lib/tooltip";
import type { DayProject, DaySpend } from "../../lib/types";

/** `selected`: the path of the project the side panel shows; `spend`: Claude's tokens that day,
 * `codexSpend` Codex's, apart; `agents`: the day names its agents (lib/day: namesAgents). */
const props = defineProps<{ projects: DayProject[]; spend: DaySpend | null; codexSpend?: DaySpend | null; agents?: boolean; lanes: Lane[]; selected: string | null }>();
const emit = defineEmits<{ select: [path: string] }>();

const tooltip = useTooltip();
/** The bar of where the time went; its parts anchor the legend's tooltips. */
const splitEl = ref<HTMLElement | null>(null);

const totals = computed(() => dayTotals(props.projects, props.spend, props.codexSpend ?? null, props.agents));
const colors = computed(() => projectColors(props.projects.map((p) => p.path)));
const percent = computed(() => new Intl.NumberFormat(language.value, { style: "percent", maximumFractionDigits: 0 }));
const split = computed(() => timeSplit(props.lanes, colors.value, percent.value));

/** A legend entry focused from the keyboard: the tooltip of its part of the bar. */
function focusPart(event: FocusEvent, part: SplitPart): void {
  if (!(event.currentTarget as HTMLElement).matches(":focus-visible")) return;
  const element = Array.from(splitEl.value?.children ?? []).find((child) => (child as HTMLElement).dataset.part === part.path);
  if (element) tooltip.showAt(element, part.tip);
}
</script>

<template>
  <div class="summary">
    <div :class="['totals', { agents }]">
      <div v-for="total in totals" :key="total.label" class="total" :title="total.hint">
        <span class="section-label">{{ total.label }}</span>
        <span :class="['total-value', total.agent]">{{ total.value }}</span>
      </div>
    </div>

    <!-- Where the time went: each project's share, in its colour. -->
    <template v-if="split.length">
      <!-- The bar is the pointer's; the keyboard and VoiceOver use the legend below, which
           picks the same projects and shows the same tooltips. -->
      <div ref="splitEl" class="split" aria-hidden="true">
        <span
          v-for="part in split"
          :key="part.path"
          class="part"
          :data-part="part.path"
          :class="{ on: part.path === selected }"
          :style="{ flexGrow: part.grow }"
          @pointerenter="tooltip.show($event, part.tip)"
          @pointerleave="tooltip.hide()"
          @click="emit('select', part.path)"
        ></span>
      </div>
      <div class="split-legend" role="group" :aria-label="t('day.focus')">
        <button
          v-for="part in split"
          :key="part.path"
          type="button"
          :class="{ on: part.path === selected }"
          :aria-label="`${part.tip.title} ${part.tip.detail}`"
          :aria-pressed="part.path === selected"
          @click="emit('select', part.path)"
          @focus="focusPart($event, part)"
          @blur="tooltip.hide()"
        >
          <i></i>{{ part.name }}<span class="share">{{ part.share }}</span>
        </button>
      </div>
    </template>
  </div>
</template>

<style scoped>
.summary {
  flex-shrink: 0;
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.totals {
  display: flex;
  flex-wrap: wrap;
  gap: 8px 26px;
}

/* Each agent with its own figures: closer, so a day of two keeps them on one line where it can. */
.totals.agents {
  column-gap: 20px;
}

/* Square like the timeline's blocks; slivers stay visible. */
/* The HUD's split (the canvas's Today): light only for state, so the parts are one quiet tone and
   the project picked is lit. */
.split {
  display: flex;
  gap: 3px;
  height: 5px;
  margin-top: 6px;
}

.part {
  flex: 0 1 0;
  min-width: 3px;
  cursor: pointer;
  background: var(--text-faint);
  opacity: 0.55;
}
.part.on {
  background: var(--text-strong);
  opacity: 1;
  box-shadow: 0 0 6px color-mix(in srgb, var(--text-strong) 45%, transparent);
}

.part:hover {
  filter: brightness(1.2);
}

/* On a light ground brighter is fainter: the bar under the pointer goes darker there. */
:root[data-theme="light"] .part:hover {
  filter: brightness(0.82);
}

.split-legend {
  display: flex;
  flex-wrap: wrap;
  gap: 6px 16px;
}

.split-legend button {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 0;
  border: 0;
  background: transparent;
  font-size: 12px;
  color: var(--text-muted);
}

.split-legend button:hover,
.split-legend button.on {
  color: var(--text-strong);
}

.split-legend i {
  display: none;
}
.split-legend button {
  font-family: var(--font-mono);
}

.share {
  color: var(--text-faint);
  font-variant-numeric: tabular-nums;
}

.total {
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.total-value {
  font-size: 22px;
  font-weight: 600;
  letter-spacing: -0.01em;
  color: var(--text-strong);
  font-variant-numeric: tabular-nums;
}

/* The share of an agent's week, in that agent's colour as on the Fuel page. */
.total-value.claude {
  color: var(--claude-text);
}
.total-value.codex {
  color: var(--codex-text);
}
.total-value.antigravity {
  color: var(--antigravity-text);
}

/* A small window: the figures close up and the legend goes (the lanes below name the same projects
   and pick them), so the timeline keeps room for its lanes. */
@media (max-height: 700px) and (max-width: 1040px) {
  .summary {
    gap: 6px;
  }
  .totals,
  .totals.agents {
    gap: 6px 16px;
  }
  .total {
    gap: 0;
  }
  .total-value {
    font-size: 16px;
  }
  .split-legend {
    display: none;
  }
}
</style>
