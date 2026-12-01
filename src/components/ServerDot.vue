<script setup lang="ts">
import { computed } from "vue";
import { serverDot } from "../lib/hud/tick";
import { t } from "../lib/i18n";
import type { Project } from "../lib/types";

// A project's dev server beside its row's bar, the same in every list that has the bar
// (lib/hud/tick): the kit's dot at the sidebar's size, green while it runs, amber with an issue,
// breathing while it starts or stops, red once it crashed, a pale grey while it is stopped. The
// bar beside it is the agent's alone.
const props = defineProps<{ project: Project }>();

const dot = computed(() => serverDot(props.project));
</script>

<template>
  <span
    class="server-dot"
    data-h="dot"
    :data-tone="dot.tone"
    :data-pulse="dot.pulse ? '' : undefined"
    role="img"
    :aria-label="t(`status.${project.status}`)"
    :title="t(`status.${project.status}`)"
  ></span>
</template>

<style scoped>
.server-dot {
  width: 7px;
  height: 7px;
  flex-shrink: 0;
}
</style>
