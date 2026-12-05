<script setup lang="ts">
/** The calendar's mark, drawn colourless in the text's colour: a page of a calendar, a day on it. */
withDefaults(defineProps<{ size?: number; stroke?: number }>(), { size: 20, stroke: 2 });
</script>

<template>
  <svg :width="size" :height="size" viewBox="0 0 24 24" fill="none" stroke="currentColor" :stroke-width="stroke" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <rect x="4" y="5" width="16" height="15" rx="2.5" />
    <path d="M4 10h16M9 3v4M15 3v4" />
    <path d="M9.5 15h5" />
  </svg>
</template>
