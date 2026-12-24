<script setup lang="ts">
// A card's second look while it goes, or while it waits its turn, and Stop.
import AgentMark from "../../components/AgentMark.vue";
import Icon from "../../components/Icon.vue";
import Spinner from "../../components/Spinner.vue";
import { duration } from "../../lib/chat/tasks";
import { agentKey } from "../../lib/format";
import { t } from "../../lib/i18n";
import { now } from "../../lib/store";
import type { Eye } from "./eye";

defineProps<{ eye: Eye }>();
</script>

<template>
  <div v-if="eye.going" class="going" role="status">
    <Spinner v-if="eye.going.since !== null" :size="12" /><Icon v-else name="clock" :size="12" />
    <AgentMark :agent="eye.going.reader" :size="12" />
    <span>{{ t(agentKey(eye.going.since === null ? "secondEye.queued" : "secondEye.reading", eye.going.reader)) }}</span>
    <span v-if="eye.going.since !== null" class="time" aria-hidden="true">{{ duration(now - eye.going.since) }}</span>
    <span class="sp"></span>
    <button type="button" class="eb" data-h="btn" @click="eye.stop"><Icon name="stop" :size="10" />{{ t("common.stop") }}</button>
  </div>
</template>

<style scoped src="./eye.css"></style>

<style scoped>
.going {
  display: flex;
  align-items: center;
  gap: 8px;
  color: var(--fl-ink);
}

.time {
  color: var(--fl-label);
  font-variant-numeric: tabular-nums;
}

.sp {
  flex: 1 1 auto;
}
</style>
