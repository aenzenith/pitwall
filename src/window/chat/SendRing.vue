<script setup lang="ts">
/**
 * The wait before a voice message's text goes, filling round Send (SM3), inside a button that
 * stands `position: relative`. While the kit draws, its own light runs round the button's cut edge
 * instead (the button's `data-trace`) and the ring stays hidden.
 */
defineProps<{ ms: number }>();
</script>

<template>
  <svg class="ring" width="34" height="34" viewBox="0 0 34 34" aria-hidden="true">
    <circle cx="17" cy="17" r="15" class="ring-track" />
    <circle cx="17" cy="17" r="15" class="ring-arc" :style="{ animationDuration: `${ms}ms` }" transform="rotate(-90 17 17)" />
  </svg>
</template>

<style scoped>
.ring {
  position: absolute;
  inset: -3px;
  pointer-events: none;
}

:root.h-gl .ring {
  display: none;
}

.ring-track {
  fill: none;
  stroke: var(--claude-line);
  stroke-width: 2;
}

.ring-arc {
  fill: none;
  stroke: var(--claude);
  stroke-width: 2;
  stroke-linecap: round;
  stroke-dasharray: 94.25;
  stroke-dashoffset: 94.25;
  animation: ring-fill linear forwards;
}

@keyframes ring-fill {
  to {
    stroke-dashoffset: 0;
  }
}
</style>
