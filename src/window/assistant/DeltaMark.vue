<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref, watch } from "vue";
import type { Agent } from "../../lib/types";
import type { DeltaMood } from "../../lib/assistant";
import { deltaFace, type DeltaFace } from "../../lib/deltaFace";

/**
 * Delta's mark: a soft triangle with two eyes in its agent's colour, drawn and moved by
 * `lib/deltaFace` (the user's pick, 14 Dec: the face that laps, on a dark track). Drawn at the size
 * the place gives it.
 */
const props = withDefaults(defineProps<{ agent?: Agent; state?: DeltaMood; size?: number }>(), { agent: "claude", state: "idle", size: 18 });

const svg = ref<SVGSVGElement | null>(null);
let face: DeltaFace | null = null;

onMounted(() => {
  if (svg.value) face = deltaFace(svg.value, props.state, props.agent);
});

watch(
  () => [props.state, props.agent] as const,
  ([state, agent]) => face?.set(state, agent),
);

onBeforeUnmount(() => {
  face?.destroy();
  face = null;
});
</script>

<template>
  <svg ref="svg" class="dmark" :width="size" :height="size" viewBox="0 0 24 24" aria-hidden="true" />
</template>

<style scoped>
/* The face's glass and the dark track its light laps on, per theme. */
.dmark {
  --dm-glass: #161a20;
  --dm-track: #454b55;
  flex-shrink: 0;
  overflow: visible;
}

:root[data-theme="light"] .dmark {
  --dm-glass: #fff;
  --dm-track: #c5cad1;
}
</style>
