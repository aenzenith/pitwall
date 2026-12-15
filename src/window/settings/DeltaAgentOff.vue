<script setup lang="ts">
import { computed } from "vue";

import { agents } from "../../lib/agents";
import { agentKey } from "../../lib/format";
import { t } from "../../lib/i18n";
import type { Agent } from "../../lib/types";

/**
 * The agent Delta runs as, about to be turned off: asked first (the user's word, 13 Dec), since
 * Delta goes on with the other agent while that one is on, else stops until it is back. Under the
 * agents' rows in Settings › Agents and in the first run's agents step.
 */
const props = defineProps<{ agent: Agent }>();
defineEmits<{ cancel: []; confirm: [] }>();

const other = computed(() => agents.value.some((each) => each.id !== props.agent && each.on));
</script>

<template>
  <div class="ask" data-h="pane" data-plain data-cut="6 6 6 6" role="alert">
    <span>{{ t(agentKey(other ? "settings.agents.deltaMoves" : "settings.agents.deltaStops", agent)) }}</span>
    <span class="ask-row">
      <button type="button" data-h="btn" class="control" @click="$emit('cancel')">{{ t("common.cancel") }}</button>
      <button type="button" data-h="btn" data-tone="bad" class="control danger" @click="$emit('confirm')">{{ t("settings.agents.deltaOff") }}</button>
    </span>
  </div>
</template>

<style scoped src="./settings.css"></style>
<style scoped>
.ask {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 10px 12px;
  font-size: 12.5px;
  line-height: 1.45;
  color: var(--ink);
}

.ask-row {
  display: flex;
  justify-content: flex-end;
  gap: 8px;
}
</style>
