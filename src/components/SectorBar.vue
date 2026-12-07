<script setup lang="ts">
// A run's jobs as a timing screen's sectors (lib/checkpoint): each job a segment, green when it passed,
// red when it failed, filling by the last green run's length while it runs, grey while it waits or
// was skipped. A run that started no job is one dashed, empty sector. The road's gates draw the
// same bar (lib/night/paint).
import { t } from "../lib/i18n";
import { stepFill, span } from "../lib/checkpoint";
import { now } from "../lib/store";
import type { RunStep } from "../lib/types";

withDefaults(defineProps<{ steps: RunStep[]; size?: "sm" | "md" | "lg"; labels?: boolean }>(), { size: "md", labels: false });

function title(step: RunStep): string {
  return step.took ? `${step.name} · ${span(step.took)}` : step.name;
}
</script>

<template>
  <span :class="['sectors', size, { labels }]">
    <span v-if="!steps.length" class="sec nojob" :title="t('checkpoint.run.noJobs')">
      <span class="bar"></span>
      <span v-if="labels" class="secl">{{ t("checkpoint.gate.noJobs") }}</span>
    </span>
    <span v-for="(step, i) in steps" :key="i" :class="['sec', step.state]" :title="title(step)">
      <span class="bar"><span v-if="step.state === 'running'" class="fill" :style="{ width: Math.round(stepFill(step, now) * 100) + '%' }"></span></span>
      <span v-if="labels" class="secl">{{ step.name }}</span>
    </span>
  </span>
</template>

<style scoped>
.sectors {
  display: inline-flex;
  gap: 3px;
  min-width: 0;
  flex-shrink: 0;
}
.sec {
  display: flex;
  flex-direction: column;
  gap: 3px;
  flex: 1 1 0;
  min-width: 10px;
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
