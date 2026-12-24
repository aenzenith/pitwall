<script setup lang="ts">
// "Open canvas" in the head of the tab whose session put one up, until it is answered (lib/canvas).
import { computed } from "vue";

import Icon from "../components/Icon.vue";
import { canvasOfTab, canvasTip, showCanvas } from "../lib/canvas";
import { t } from "../lib/i18n";

const props = defineProps<{ tab: number }>();
const canvas = computed(() => canvasOfTab(props.tab));
</script>

<template>
  <button v-if="canvas" type="button" data-h="btn" data-quiet data-canvases class="canvas-button" :title="canvasTip(canvas)" @pointerdown.stop @dblclick.stop @click.stop="showCanvas(canvas.id)">
    <Icon name="layout" :size="12" />
    <span>{{ t("canvas.open") }}</span>
  </button>
</template>

<style scoped>
.canvas-button {
  flex-shrink: 0;
  width: auto;
  height: 22px;
  gap: 5px;
  padding: 0 7px;
  border: 0;
  background: transparent;
  font-size: 12px;
  color: var(--claude-text);
  white-space: nowrap;
}

.canvas-button:hover {
  color: var(--text-lit);
}
</style>
