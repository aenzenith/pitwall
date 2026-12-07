<script setup lang="ts">
// Bitbucket's and GitHub's marks for Settings › Integrations, drawn colourless as the others are.
defineProps<{ host: "bitbucket" | "github"; size?: number }>();
</script>
<template>
  <svg v-if="host === 'bitbucket'" :width="size ?? 20" :height="size ?? 20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round"><path d="M3.5 4h17l-2.6 15.2a1 1 0 0 1-1 .8H7.1a1 1 0 0 1-1-.8z" /><path d="M14.5 15h-5l-1-6h7z" /></svg>
  <svg v-else :width="size ?? 20" :height="size ?? 20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M9 19c-4 1.5-4-2-6-2.5m12 5v-3.5c0-1 .1-1.4-.5-2 2.8-.3 5.5-1.4 5.5-6a4.6 4.6 0 0 0-1.3-3.2 4.2 4.2 0 0 0-.1-3.2s-1.1-.3-3.5 1.3a12 12 0 0 0-6.2 0C6.5 2.8 5.4 3.1 5.4 3.1a4.2 4.2 0 0 0-.1 3.2A4.6 4.6 0 0 0 4 9.5c0 4.6 2.7 5.7 5.5 6-.6.6-.6 1.2-.5 2V21" /></svg>
</template>
