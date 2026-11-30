<script setup lang="ts">
import { computed } from "vue";

import { LOW_LEFT, percentText } from "../lib/fuel";
import { language, t } from "../lib/i18n";
import type { Agent } from "../lib/types";

/**
 * One dial of the popover's strip, drawn by the HUD kit as the Fuel page's are (window/fuel/FuelGauge):
 * `big` is the lead's arc (`data-h="dial"`); `mini` starts a line as a short bar (`data-h="bar"`). The
 * strip writes the share beside it. Its colour is the agent's, red when little is left, and none for an
 * older reading.
 */
const props = defineProps<{ variant: "big" | "mini"; left: number; name: string; stale: boolean; agent?: Agent }>();

const low = computed(() => props.left <= LOW_LEFT);
const tone = computed(() => (props.stale ? "idle" : low.value ? "bad" : (props.agent ?? "claude")));
const v = computed(() => Math.round(Math.min(100, Math.max(0, props.left))));
const value = computed(() => percentText(props.left, language.value));
</script>

<template>
  <span
    v-if="variant === 'big'"
    class="fueldial big"
    data-h="dial"
    :data-tone="tone"
    :data-v="v"
    :data-short="low && !stale ? '1' : '0'"
    data-refill="0"
    role="img"
    :aria-label="t('fuel.gauge.label', { name, value })"
  ></span>
  <span v-else class="fueldial mini" data-h="bar" data-max="100" :data-tone="tone" :data-v="v" role="img" :aria-label="t('fuel.gauge.label', { name, value })"></span>
</template>

<style scoped>
.fueldial {
  position: relative;
  flex-shrink: 0;
  display: block;
}

.fueldial.big {
  width: 42px;
  height: 42px;
}

.fueldial.mini {
  width: 22px;
  height: 4px;
}
</style>
