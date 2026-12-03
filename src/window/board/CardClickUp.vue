<script setup lang="ts">
import { computed } from "vue";

import Icon from "../../components/Icon.vue";
import { clickup, failureText } from "../../lib/clickup";
import { t } from "../../lib/i18n";
import type { CardClickUp } from "../../lib/types";

/**
 * A board card's ClickUp task in its details (lib/clickup): the task, its list and its status, why
 * its last write didn't go through, "Try again" for that write and "Open in ClickUp". Shown by both
 * of the board's details, the card's own (CardDetail) and its session's (sessions/SessionDetail).
 */
const props = defineProps<{ card: string; bond: CardClickUp }>();

const failed = computed(() => (props.bond.failed ? t("clickup.writeFailed", { status: props.bond.failed.status, why: failureText({ kind: props.bond.failed.why }) }) : ""));
</script>

<template>
  <section class="block" :aria-label="t('clickup.name')">
    <div class="section-label" lang="en">{{ t("clickup.name") }}</div>
    <div class="cu-grid">
      <span class="cu-k">{{ t("clickup.task") }}</span><span class="cu-v mono">CU-{{ bond.id }}</span>
      <span v-if="bond.listName" class="cu-k">{{ t("clickup.list") }}</span><span v-if="bond.listName" class="cu-v">{{ bond.listName }}</span>
      <span v-if="bond.status" class="cu-k">{{ t("clickup.status") }}</span><span v-if="bond.status" class="cu-v">{{ bond.status }}</span>
    </div>
    <p v-if="failed" class="cu-err">{{ failed }}</p>
    <div class="cu-acts">
      <button v-if="bond.failed" type="button" class="text-button" data-h="btn" @click="clickup.retry(card)"><Icon name="restart" :size="12" />{{ t("clickup.retry") }}</button>
      <button type="button" class="text-button" data-h="btn" @click="clickup.open(bond.id)"><Icon name="arrow-up-right" :size="12" />{{ t("clickup.openSite") }}</button>
    </div>
  </section>
</template>

<style scoped src="../detail/detail.css"></style>
<style scoped>
/* The task, its list and its status in two columns; a failed write under them. */
.cu-grid {
  display: grid;
  grid-template-columns: 64px minmax(0, 1fr);
  row-gap: 6px;
  font-size: 12.5px;
}

.cu-k {
  color: var(--text-faint);
}

.cu-v {
  color: var(--text-soft);
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.cu-v.mono {
  font-family: var(--font-mono);
  font-size: 12px;
}

.cu-err {
  margin: 10px 0 0;
  font-size: 12.5px;
  line-height: 1.5;
  color: var(--warn-text);
}

.cu-acts {
  display: flex;
  gap: 8px;
  margin-top: 12px;
}
</style>
