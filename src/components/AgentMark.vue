<script setup lang="ts">
// An agent's mark (`<AgentMark :agent :size>`), as its row in lib/agentParts names it: Claude's
// exactly as ClaudeLogo draws it everywhere today, Codex's the OpenAI mark. `color` goes to either;
// without it each keeps its own.
import ClaudeLogo from "./ClaudeLogo.vue";
import AntigravityLogo from "./AntigravityLogo.vue";
import OpenAILogo from "./OpenAILogo.vue";
import { partOf } from "../lib/agentParts";
import type { Agent } from "../lib/types";

defineProps<{ agent: Agent; size?: number; color?: string }>();
</script>

<template>
  <OpenAILogo v-if="partOf(agent)?.mark === 'openai'" :size="size ?? 16" v-bind="color ? { color } : {}" />
  <AntigravityLogo v-else-if="partOf(agent)?.mark === 'antigravity'" :size="size ?? 16" v-bind="color ? { color } : {}" />
  <ClaudeLogo v-else :size="size ?? 16" v-bind="color ? { color } : {}" />
</template>
