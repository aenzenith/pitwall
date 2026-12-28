<script setup lang="ts">
import { computed } from "vue";

import AgentMark from "../../components/AgentMark.vue";
import { agentName } from "../../lib/agents";
import { clockText } from "../../lib/fuel";
import { language, t } from "../../lib/i18n";
import type { Agent } from "../../lib/types";

/** A card's stretch: `guess` where its end isn't known by anything, `state` how it stands. */
export type NightBlock = { id: string; agent: Agent; title: string; start: number; end: number; state: "coming" | "guess" | "live" | "over" | "wait" };

/**
 * The night in hours, a track for each agent: its cards one after another, its session's refill as
 * a dashed line, and while the shift runs the moment it is. A picture of the list under it, which
 * says the same in words; a click picks a card there.
 */
const props = defineProps<{ from: number; to: number; agents: Agent[]; blocks: NightBlock[]; refills: Array<{ agent: Agent; at: number }>; at?: number | null }>();
const emit = defineEmits<{ pick: [id: string] }>();

const HOUR = 3_600_000;
const place = (moment: number): number => Math.min(100, Math.max(0, ((moment - props.from) / Math.max(1, props.to - props.from)) * 100));

/** Whole hours of the clock, every one or as many as leave their words room; the ends always. */
const hours = computed(() => {
  const span = props.to - props.from;
  const step = [1, 2, 3, 4, 6].find((each) => span / (each * HOUR) <= 9) ?? 6;
  const first = new Date(props.from);
  first.setMinutes(0, 0, 0);
  const marks: number[] = [props.from];
  for (let at = first.getTime() + step * HOUR; at < props.to; at += step * HOUR) marks.push(at);
  marks.push(props.to);
  // One right beside an end gives way to it.
  const near = (span / 9) * 0.6;
  return marks.filter((at, i) => i === 0 || i === marks.length - 1 || (at - props.from > near && props.to - at > near));
});

/** The refill's words go to the side of its line with more room before a card. */
function leftOf(moment: number, blocks: Array<{ left: number; width: number }>): boolean {
  const at = place(moment);
  const before = Math.max(0, ...blocks.filter((block) => block.left < at).map((block) => block.left + block.width));
  const after = Math.min(100, ...blocks.filter((block) => block.left >= at).map((block) => block.left));
  return at - before > after - at;
}

const tracks = computed(() =>
  props.agents.map((agent) => ({
    agent,
    blocks: props.blocks.filter((block) => block.agent === agent && block.end > props.from && block.start < props.to).map((block) => ({ ...block, left: place(block.start), width: Math.max(0.8, place(block.end) - place(block.start)) })),
    refill: props.refills.find((each) => each.agent === agent && each.at > props.from && each.at < props.to)?.at ?? null,
  })),
);
const clock = (at: number): string => clockText(at, language.value);
</script>

<template>
  <div class="tracks" role="img" :aria-label="t('night.trackLabel')">
    <div class="hours">
      <span v-for="(hour, i) in hours" :key="hour" :class="{ first: i === 0, last: i === hours.length - 1 }" :style="{ left: `${place(hour)}%` }">{{ clock(hour) }}</span>
    </div>
    <div v-for="track in tracks" :key="track.agent" class="track">
      <span class="mark" :title="agentName(track.agent)"><AgentMark :agent="track.agent" :size="14" /></span>
      <div class="rail">
        <i v-for="hour in hours.slice(1, -1)" :key="hour" class="tick" :style="{ left: `${place(hour)}%` }"></i>
        <span
          v-for="block in track.blocks"
          :key="block.id"
          :class="['block', track.agent, block.state]"
          :style="{ left: `${block.left}%`, width: `${block.width}%` }"
          :title="`${block.title} · ${clock(block.start)} – ${clock(block.end)}`"
          @click="emit('pick', block.id)"
          ><b>{{ block.title }}</b></span
        >
        <span v-if="track.refill !== null" :class="['refill', { left: leftOf(track.refill, track.blocks) }]" :style="{ left: `${place(track.refill)}%` }"
          ><em><span class="whole">{{ t("night.refillMark", { time: clock(track.refill) }) }}</span><span class="short">{{ clock(track.refill) }}</span></em></span
        >
        <span v-if="at" class="now" :style="{ left: `${place(at)}%` }" :title="t('night.now')"></span>
      </div>
    </div>
  </div>
</template>

<style scoped>
.hours {
  position: relative;
  height: 16px;
  margin: 0 0 6px 28px;
  font: 11.5px/16px var(--font-mono);
  color: var(--text-subtle);
}

.hours span {
  position: absolute;
  transform: translateX(-50%);
}

.hours .first {
  transform: none;
}

.hours .last {
  transform: translateX(-100%);
}

@container night-main (max-width: 560px) {
  .hours span:nth-child(even):not(.last),
  .hours span:nth-last-child(2):not(.first) {
    visibility: hidden;
  }
}

.track {
  display: flex;
  align-items: center;
  gap: 14px;
  margin-top: 10px;
}

.mark {
  display: flex;
}

.rail {
  position: relative;
  flex: 1;
  min-width: 0;
  height: 38px;
  border-bottom: 1px solid var(--line);
}

.tick {
  position: absolute;
  top: 0;
  bottom: 0;
  width: 1px;
  background: var(--line);
}

/* Two pixels of ground between neighbours, so that one after the other reads as two. */
.block {
  position: absolute;
  top: 5px;
  height: 26px;
  padding: 0 8px;
  display: flex;
  align-items: center;
  overflow: hidden;
  color: #14161b;
  background: var(--tone);
  border-right: 2px solid var(--bg-app);
}

:root[data-theme="light"] .block {
  color: #fff;
}

.block.claude {
  --tone: var(--claude);
}

.block.codex {
  --tone: var(--codex);
}

.block.antigravity {
  --tone: var(--antigravity);
}

.block b {
  font-size: 11.5px;
  font-weight: 600;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.block.coming {
  opacity: 0.72;
}

/* Nothing tells its time: an outline, its end open. */
.block.guess {
  background: color-mix(in srgb, var(--tone) 16%, transparent);
  box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--tone) 55%, transparent);
}

.block.guess,
:root[data-theme="light"] .block.guess {
  color: var(--text);
}

/* Done: its ground alone steps back, its name stays read. */
.block.over {
  background: color-mix(in srgb, var(--tone) 40%, transparent);
}

.block.over,
:root[data-theme="light"] .block.over {
  color: var(--text);
}

.block.wait {
  background: repeating-linear-gradient(135deg, var(--tone) 0 5px, color-mix(in srgb, var(--tone) 60%, transparent) 5px 10px);
}

.refill {
  position: absolute;
  top: -4px;
  bottom: -4px;
  width: 0;
  border-left: 2px dashed var(--claude-soft);
  pointer-events: none;
}

.refill em {
  position: absolute;
  left: 7px;
  top: 14px;
  padding: 0 5px;
  font-style: normal;
  font-size: 11.5px;
  line-height: 18px;
  white-space: nowrap;
  color: var(--claude-soft);
  background: color-mix(in srgb, var(--bg-app) 78%, transparent);
}

.refill .short {
  display: none;
}

@container night-main (max-width: 560px) {
  .refill .whole {
    display: none;
  }

  .refill .short {
    display: inline;
  }
}

.refill.left em {
  left: auto;
  right: 7px;
}

.now {
  position: absolute;
  top: -4px;
  bottom: -4px;
  width: 2px;
  margin-left: -1px;
  background: var(--text-strong);
}
</style>
