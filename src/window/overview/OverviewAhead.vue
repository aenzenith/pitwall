<script setup lang="ts">
import { computed } from "vue";

import AgentMark from "../../components/AgentMark.vue";
import Icon from "../../components/Icon.vue";
import { clock } from "../../lib/day";
import { agentKey } from "../../lib/format";
import { t } from "../../lib/i18n";
import { look } from "../../lib/night/live";
import { ahead, type AheadItem } from "../../lib/overview";
import { now } from "../../lib/store";
import { fly } from "./acts";
import { dayOf, length } from "./words";

/**
 * Ahead (Yolda): the next moments on the road, the soonest first: the laps' next runs, each
 * agent's refill with the cards that wait for it, the moment its fuel runs dry before that. A row
 * flies the camera there; pointed at, its gate on the road lights up.
 */

/** The rows shown. */
const SHOWN = 4;

const shown = computed(() => ahead.value.slice(0, SHOWN));

function text(item: AheadItem): string {
  if (item.kind === "lap") return item.lap.name;
  if (item.kind === "refill") return t(agentKey("overview.road.refill", item.agent));
  return t(agentKey("overview.road.dry", item.agent));
}

function sub(item: AheadItem): string {
  const parts: string[] = [];
  if (item.kind === "lap") parts.push(item.lap.project ?? item.lap.folder);
  else if (item.kind === "refill" && item.cards) parts.push(t("board.cardCount", { count: item.cards }));
  else if (item.kind === "dry") parts.push(t("overview.ahead.dry", { time: length(item.refill - item.at) }));
  parts.push(t("overview.ahead.in", { time: length(item.at - now.value) }));
  return parts.join(" · ");
}

/** What a row lights on the road while pointed at. */
function gate(item: AheadItem): string {
  return item.key;
}
</script>

<template>
  <div v-if="shown.length" class="ahead">
    <div class="gh">
      <span>{{ t("overview.ahead") }}</span><span>{{ t("overview.hours", { count: look.hours }) }}</span>
    </div>
    <i class="ghr" data-h="rule" data-fade="right" aria-hidden="true"></i>
    <button
      v-for="item in shown"
      :key="item.key"
      type="button"
      data-h="row"
      :class="['arow', item.kind, item.kind === 'lap' ? '' : item.agent, { on: look.fly === item.key }]"
      @mouseenter="look.hotGate = gate(item)"
      @mouseleave="look.hotGate = null"
      @focus="look.hotGate = gate(item)"
      @blur="look.hotGate = null"
      @click="fly(item.key)"
    >
      <span class="at num">
        <span>{{ clock(item.at) }}</span>
        <small v-if="dayOf(item.at, now)">{{ dayOf(item.at, now) }}</small>
      </span>
      <span class="ak">
        <Icon v-if="item.kind === 'lap'" name="laps" :size="13" />
        <Icon v-else-if="item.kind === 'dry'" name="fuel" :size="13" />
        <AgentMark v-else :agent="item.agent" :size="12" />
      </span>
      <span class="ax"><b>{{ text(item) }}</b><small>{{ sub(item) }}</small></span>
    </button>
  </div>
</template>
