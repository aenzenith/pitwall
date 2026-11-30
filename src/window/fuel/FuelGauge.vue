<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from "vue";

import AgentMark from "../../components/AgentMark.vue";
import { LOW_LEFT, percentText } from "../../lib/fuel";
import { language, t } from "../../lib/i18n";
import { stillMotion } from "../../lib/slide";
import type { Agent } from "../../lib/types";

/**
 * One dial of the cluster on a plate of the HUD's glass (`data-h="sheet"`): the kit's dial
 * (`data-h="dial"`) draws the share left as its arc, with a ghost needle at what the pace so far
 * leaves at the refill (`ghost`) and its warning when the pace runs it out before then (`short`);
 * the agent's mark, the figure and "left" on its centre, the limit's name under them, `caption`
 * under the face and `until` after it. `big` is the lead's in the middle, its plate flat-topped;
 * the `side` ones beside it lean out toward their side (`place`), smaller.
 */
const props = defineProps<{
  size: "big" | "side";
  place: "left" | "big" | "right";
  agent: Agent;
  left: number;
  ghost: number | null;
  short: boolean;
  name: string;
  caption: string;
  until: string | null;
  stale: boolean;
}>();

const RUN_MS = 700;

/** The figure runs to a new share rather than jumping; the arc follows it. */
const shown = ref(props.left);
let frame = 0;

watch(
  () => props.left,
  (to) => {
    cancelAnimationFrame(frame);
    const from = shown.value;
    if (from === to || stillMotion()) {
      shown.value = to;
      return;
    }
    const start = performance.now();
    const step = (at: number): void => {
      const k = Math.min(1, Math.max(0, (at - start) / RUN_MS));
      shown.value = from + (to - from) * (1 - (1 - k) ** 3);
      if (k < 1) frame = requestAnimationFrame(step);
    };
    frame = requestAnimationFrame(step);
  },
);

onBeforeUnmount(() => cancelAnimationFrame(frame));

const low = computed(() => props.left <= LOW_LEFT);
const value = computed(() => percentText(props.left, language.value));
const figure = computed(() => percentText(shown.value, language.value));

/** The plate's shape: the big one flat-topped with even cuts, a side one rising toward its side. */
const bend = computed(() => (props.place === "big" ? "none" : props.place));
const cut = computed(() => (props.place === "big" ? "16 16 16 16" : props.place === "left" ? "6 18 6 18" : "18 6 18 6"));
const grid = computed(() => (props.size === "big" ? "0 0 0 0" : "0 0 44 40"));
/** Running low: the plate is lit warm from its centre, in the colour of trouble. */
const warm = computed(() => (low.value && !props.stale ? `0.5 0.42 ${props.short ? 0.9 : 0.6} ${props.size === "big" ? 190 : 120}` : undefined));
const tone = computed(() => (props.stale ? "idle" : props.agent));
const dialV = computed(() => String(Math.max(0, Math.round(shown.value * 10) / 10)));
const ghostV = computed(() => (props.ghost === null ? undefined : String(Math.round(props.ghost * 10) / 10)));
</script>

<template>
  <div
    :class="['gauge', size, place, { low, stale }]"
    data-h="sheet"
    :data-bend="bend"
    :data-cut="cut"
    :data-grid="grid"
    :data-delay="size === 'big' ? 0.02 : 0.1"
    :data-warm="warm"
    data-warm-tone="bad"
  >
    <div class="face">
      <div
        class="dial"
        data-h="dial"
        :data-tone="tone"
        :data-v="dialV"
        :data-ghost="ghostV"
        :data-short="short && !stale ? '1' : '0'"
        role="img"
        :aria-label="t('fuel.gauge.label', { name, value })"
      ></div>
      <div class="core" aria-hidden="true">
        <span class="mark"><AgentMark :agent="agent" :size="size === 'big' ? 15 : 12" /></span>
        <b class="value">{{ figure }}</b>
        <small class="left">{{ t("fuel.gauge.left") }}</small>
      </div>
      <span class="name" aria-hidden="true" :title="name">{{ name }}</span>
    </div>
    <span class="caption" :title="until ? `${caption} · ${until}` : caption">
      <span class="when">{{ caption }}</span>
      <span v-if="until" class="until">{{ until }}</span>
    </span>
  </div>
</template>

<style scoped>
/* `--dial`, set by the cluster, follows the window: the big plate's face, the side ones' 64 % of it. */
.gauge {
  position: relative;
  min-width: 0;
  display: flex;
  flex-direction: column;
  align-items: center;
  padding: 14px 14px 16px;
}

.gauge.big {
  flex: 0 1 calc(var(--dial, 300px) + 28px);
}

.gauge.side {
  flex: 0 1 calc(var(--dial, 300px) * 0.64 + 28px);
  padding-block: 10px 12px;
  /* The side plates stand lower than the big one, as on a dashboard. */
  margin-top: calc(var(--dial, 300px) * 0.24);
}

/* The face: a square the dial fills, its words sized by its width. */
.face {
  position: relative;
  width: 100%;
  aspect-ratio: 1;
  container-type: inline-size;
}

.dial {
  position: absolute;
  inset: 0;
}

.core {
  position: absolute;
  left: 0;
  right: 0;
  top: 50%;
  transform: translateY(-54%);
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 2px;
  pointer-events: none;
}

.mark {
  height: 16px;
  display: flex;
  align-items: center;
  margin-bottom: 1.5cqi;
}

.value {
  min-width: 3ch;
  font-size: 15.8cqi;
  line-height: 1;
  font-weight: 500;
  letter-spacing: -0.03em;
  text-align: center;
  font-variant-numeric: tabular-nums;
  color: var(--text-strong);
}

.left {
  font-size: clamp(11px, 4.3cqi, 14px);
  color: var(--text-muted);
}

.gauge.low:not(.stale) .value {
  color: var(--crash-text);
}

/* The limit's name in capitals, under the figure, between the arc's ends. */
.name {
  position: absolute;
  left: 10%;
  right: 10%;
  top: calc(50% + 30cqi);
  font-size: clamp(9.5px, 3.6cqi, 11.5px);
  font-weight: 600;
  letter-spacing: 0.1em;
  text-transform: uppercase;
  text-align: center;
  color: var(--text-soft);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  pointer-events: none;
}

:lang(zh) .name,
:lang(ja) .name {
  letter-spacing: 0;
}

/* Under the face, tucked into the arc's open foot. */
.caption {
  max-width: 100%;
  margin-top: -9%;
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 2px;
  min-height: 34px;
  padding: 0 4px;
  text-align: center;
  font-size: 12.5px;
  font-variant-numeric: tabular-nums;
  color: var(--text-soft);
}

.side .caption {
  font-size: 12px;
  color: var(--text-muted);
}

.when,
.until {
  max-width: 100%;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.until {
  color: var(--text-muted);
}

/* The caption is a clause ("refills Tue 21:00"): it starts a line here. */
.when::first-letter {
  text-transform: uppercase;
}

.stale .caption,
.stale .name,
.stale .value {
  color: var(--text-muted);
}
</style>
