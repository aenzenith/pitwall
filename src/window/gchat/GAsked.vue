<script setup lang="ts">
// An agent's ask in a pane that stands beside its chat or over it (a thread, the chat's details):
// it shows here only while the talk isn't on screen to show it, so that the user can read on and
// answer when they like.
import { computed, onBeforeUnmount, watch } from "vue";

import { asks, talksDrawn, talkSeen } from "../../lib/gchat/store";
import GAsk from "./GAsk.vue";

const props = defineProps<{ space: string }>();
const own = Symbol();
watch(() => props.space, (space) => talkSeen(own, space, true), { immediate: true });
onBeforeUnmount(() => talkSeen(own, null));
const asked = computed(() => (talksDrawn.value.has(props.space) ? [] : asks.value.filter((ask) => ask.space === props.space)));
</script>

<template>
  <div v-for="ask in asked.slice(0, 1)" :key="ask.id" class="asked" data-h="pane" data-plain data-tone="claude" data-cut="7 7 7 7"><GAsk :ask="ask" :more="asked.length - 1" /></div>
</template>

<style scoped>
.asked {
  flex-shrink: 0;
  max-height: 60%;
  overflow: auto;
  /* Laid out at the pane's full width while it opens and shuts (GChatView). */
  min-width: calc(var(--held, 0px) - 28px);
  margin: 2px 14px 12px;
}
</style>
