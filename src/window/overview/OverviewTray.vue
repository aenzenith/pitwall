<script setup lang="ts">
import { computed } from "vue";

import AgentMark from "../../components/AgentMark.vue";
import { t } from "../../lib/i18n";
import { lanes, tray, trayAgent } from "../../lib/overview";
import type { Card } from "../../lib/types";
import { sending } from "./acts";

/**
 * The tray (Sıradaki kartlar): the board's cards up next of the lanes' projects, not told to wait,
 * to be driven onto their lane: dropped near now each is given at once, dropped on its agent's
 * refill arch it waits for that refill (the page holds the drag, OverviewView); a click looks at
 * its lane. `road`: the road is drawn (with no WebGL 2 there is none to drive onto).
 */
defineProps<{ held: string | null; road: boolean }>();
const emit = defineEmits<{ grab: [event: PointerEvent, card: Card] }>();

const cards = computed(() => tray.value.filter((card) => !sending.value.has(card.id)));

/** A card's project, as its lane names it. */
function projectName(card: Card): string {
  return lanes.value.find((lane) => lane.path === card.path)?.name ?? "";
}
</script>

<template>
  <section class="glass tray" :aria-label="t('overview.tray')">
    <div class="gh">
      <span>{{ t("overview.tray") }}</span><span class="num">{{ cards.length || "" }}</span>
    </div>
    <div class="cards">
      <div
        v-for="card in cards"
        :key="card.id"
        :class="['card', { held: held === card.id }]"
        :title="card.title"
        @pointerdown="emit('grab', $event, card)"
      >
        <AgentMark :agent="trayAgent(card)" :size="12" /><span class="ctl">{{ card.title }}</span><span class="cpj">{{ projectName(card) }}</span>
      </div>
    </div>
    <div v-if="!cards.length" class="empty">{{ t("overview.tray.empty") }}</div>
    <div v-else-if="road" class="hint">{{ t("overview.tray.hint") }}</div>
  </section>
</template>
