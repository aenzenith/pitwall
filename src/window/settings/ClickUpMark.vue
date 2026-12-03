<script setup lang="ts">
/** ClickUp's mark, drawn colourless in the text's colour: its two strokes, no brand colour. */
withDefaults(defineProps<{ size?: number; stroke?: number }>(), { size: 20, stroke: 2.2 });
</script>

<template>
  <svg :width="size" :height="size" viewBox="0 0 24 24" fill="none" stroke="currentColor" :stroke-width="stroke" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <path d="M5 11.5 12 5.5l7 6" />
    <path d="M4.5 16.5c2.2 2 4.6 3 7.5 3s5.3-1 7.5-3" />
  </svg>
</template>
