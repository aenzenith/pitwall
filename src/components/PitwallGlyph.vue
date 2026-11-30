<script setup lang="ts">
// Pitwall's mark, in one colour: two arcs of the pit wall over its three lamps, framed to fill its
// box. Drawn a little heavier when small, so the arcs stay apart at the size of a line of text.
withDefaults(defineProps<{ size?: number }>(), { size: 16 });
</script>

<template>
  <svg
    :width="size"
    :height="size"
    viewBox="2 3.25 20 20"
    fill="none"
    stroke="currentColor"
    :stroke-width="size < 16 ? 2 : 1.7"
    stroke-linecap="round"
    aria-hidden="true"
  >
    <path d="M3.5 15.5a8.5 8.5 0 0 1 17 0" />
    <path d="M7 15.5a5 5 0 0 1 10 0" />
    <circle cx="7" cy="19" r="1.3" fill="currentColor" stroke="none" />
    <circle cx="12" cy="19" r="1.3" fill="currentColor" stroke="none" />
    <circle cx="17" cy="19" r="1.3" fill="currentColor" stroke="none" />
  </svg>
</template>
