<script setup lang="ts">
import { computed } from "vue";

import AgentMark from "../../components/AgentMark.vue";
import Icon from "../../components/Icon.vue";
import { clock } from "../../lib/day";
import { agentKey } from "../../lib/format";
import { t } from "../../lib/i18n";
import { join, live, near, SERVICE_NAMES } from "../../lib/meetings";
import { look } from "../../lib/night/live";
import { ahead, type AheadItem } from "../../lib/overview";
import { now } from "../../lib/store";
import { fly } from "./acts";
import { dayOf, hoursText, length } from "./words";

/**
 * Ahead (Yolda): the next moments on the road, the soonest first: the laps' next runs, each
 * agent's refill with the cards that wait for it, the moment its fuel runs dry before that, the
 * calendar's meetings (one under way stays until it ends). A row flies the camera there; pointed
 * at, its gate on the road lights up. A meeting's row has its "Katıl" beside it, never inside the
 * row's own button: worded on the first meeting and one near, an arrow on the others; a double
 * click on the row joins it too.
 */

/** The rows shown. */
const SHOWN = 4;

const shown = computed(() => ahead.value.slice(0, SHOWN));

function text(item: AheadItem): string {
  if (item.kind === "meet") return item.meeting.title || t("overview.meeting.untitled");
  if (item.kind === "lap") return item.lap.name;
  if (item.kind === "refill") return t(agentKey("overview.road.refill", item.agent));
  return t(agentKey("overview.road.dry", item.agent));
}

function sub(item: AheadItem): string {
  const parts: string[] = [];
  if (item.kind === "meet") {
    const meeting = item.meeting;
    const when = live(meeting, now.value)
      ? t("overview.meeting.left", { time: length(meeting.end - now.value) })
      : t("overview.ahead.in", { time: length(meeting.start - now.value) });
    return `${SERVICE_NAMES[meeting.service]} · ${when}`;
  }
  if (item.kind === "lap") parts.push(item.lap.project ?? item.lap.folder);
  else if (item.kind === "refill" && item.cards) parts.push(t("board.cardCount", { count: item.cards }));
  else if (item.kind === "dry") parts.push(t("overview.ahead.dry", { time: length(item.refill - item.at) }));
  parts.push(t("overview.ahead.in", { time: length(item.at - now.value) }));
  return parts.join(" · ");
}

/** The first meeting among the rows: its "Katıl" is worded, as is a near one's. */
const firstMeet = computed(() => shown.value.find((item) => item.kind === "meet")?.key ?? null);

function worded(item: AheadItem): boolean {
  return item.kind === "meet" && (item.key === firstMeet.value || near(item.meeting, now.value));
}

/** What a row lights on the road while pointed at. */
function gate(item: AheadItem): string {
  return item.key;
}
</script>

<template>
  <div v-if="shown.length" class="ahead">
    <div class="gh">
      <span>{{ t("overview.ahead") }}</span><span>{{ hoursText(look.hours) }}</span>
    </div>
    <i class="ghr" data-h="rule" data-fade="right" aria-hidden="true"></i>
    <div
      v-for="item in shown"
      :key="item.key"
      :class="['arw', { meet: item.kind === 'meet', worded: worded(item) }]"
      @mouseenter="look.hotGate = gate(item)"
      @mouseleave="look.hotGate = null"
    >
      <button
        type="button"
        data-h="row"
        :class="['arow', item.kind, item.kind === 'lap' || item.kind === 'meet' ? '' : item.agent, { on: look.fly === item.key, live: item.kind === 'meet' && live(item.meeting, now) }]"
        @focus="look.hotGate = gate(item)"
        @blur="look.hotGate = null"
        @click="fly(item.key)"
        @dblclick="item.kind === 'meet' && join(item.meeting.id)"
      >
        <span class="at num">
          <span>{{ clock(item.at) }}</span>
          <small v-if="dayOf(item.at, now)">{{ dayOf(item.at, now) }}</small>
        </span>
        <span class="ak">
          <Icon v-if="item.kind === 'lap'" name="laps" :size="13" />
          <Icon v-else-if="item.kind === 'dry'" name="fuel" :size="13" />
          <Icon v-else-if="item.kind === 'meet'" name="calendar" :size="13" />
          <AgentMark v-else :agent="item.agent" :size="12" />
        </span>
        <span class="ax"><b>{{ text(item) }}</b><small>{{ sub(item) }}</small></span>
        <!-- The room "Katıl" stands in, as wide as it is in every language. -->
        <span v-if="item.kind === 'meet'" :class="['mb', 'jsz', { only: !worded(item) }]" aria-hidden="true">
          <template v-if="worded(item)">{{ t("overview.meeting.join") }}</template><Icon name="arrow-up-right" :size="11" />
        </span>
      </button>
      <button
        v-if="item.kind === 'meet'"
        type="button"
        data-h="btn"
        data-cut="4"
        :data-primary="near(item.meeting, now) ? '' : undefined"
        :class="['mb', 'jbtn', { only: !worded(item), near: near(item.meeting, now) }]"
        :aria-label="t('overview.meeting.join')"
        :title="worded(item) ? undefined : t('overview.meeting.join')"
        @focus="look.hotGate = gate(item)"
        @blur="look.hotGate = null"
        @click="join(item.meeting.id)"
      >
        <template v-if="worded(item)">{{ t("overview.meeting.join") }}</template><Icon name="arrow-up-right" :size="11" />
      </button>
    </div>
  </div>
</template>
