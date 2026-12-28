<script setup lang="ts">
import { computed } from "vue";

import AgentMark from "../../components/AgentMark.vue";
import Icon from "../../components/Icon.vue";
import { agentKey } from "../../lib/format";
import { t } from "../../lib/i18n";
import { radio, type RadioItem } from "../../lib/overview";
import { now } from "../../lib/store";
import { answer, answersHere, restart, runHeld, skipHeld } from "./acts";
import { sayMoment, since } from "./words";

/**
 * The radio (Telsiz): what calls for you, in the order it is answered (lib/overview: `radioItems`):
 * the first two, and how many wait behind them. ↵ on the page answers the first.
 */

/** Shown at once; the rest are counted. */
const SHOWN = 2;

const shown = computed(() => radio.value.slice(0, SHOWN));

/** What it is, beside the project's name. */
function what(item: RadioItem): string {
  if (item.kind === "permission") return t("claude.permission");
  if (item.kind === "asking") return t("claude.asking");
  if (item.kind === "finished") return t("claude.finished");
  if (item.kind === "crash") return t("overview.tower.crashed");
  if (item.kind === "review") return t("overview.tower.review");
  return t("overview.radio.held");
}

/** The line under it: whose answer it waits for, the card's title, since when the server is down,
 * the command's name. A permission's tool is set apart, by its name only. */
function line(item: RadioItem): string {
  if (item.kind === "asking") return t(agentKey("overview.radio.answer", item.agent.agent));
  if (item.kind === "finished") return t(agentKey("overview.radio.done", item.agent.agent));
  if (item.kind === "crash") return item.at === null ? "" : sayMoment("overview.radio.down", "overview.radio.downDay", item.at, now.value);
  if (item.kind === "review") return item.card.title;
  if (item.kind === "held") return item.command.name;
  return "";
}
</script>

<template>
  <section class="glass radio" :aria-label="t('overview.radio')">
    <div class="gh">
      <span>{{ t("overview.radio") }}</span>
      <span v-if="radio.length"><span class="num">{{ radio.length }}</span> · <kbd>↵</kbd> {{ t("overview.radio.opens") }}</span>
    </div>
    <TransitionGroup name="rd" tag="div" class="calls">
      <div
        v-for="item in shown"
        :key="item.key"
        :class="['call', item.kind === 'permission' || item.kind === 'asking' || item.kind === 'finished' ? `wait ${item.agent.agent}` : item.kind]"
        @click="answer(item)"
      >
        <span class="cic">
          <AgentMark v-if="item.kind === 'permission' || item.kind === 'asking' || item.kind === 'finished'" :agent="item.agent.agent" :size="14" />
          <Icon v-else-if="item.kind === 'crash'" name="server" :size="14" />
          <Icon v-else-if="item.kind === 'held'" name="clock" :size="14" />
          <Icon v-else name="board" :size="14" />
        </span>
        <span class="cx">
          <span class="c1"><b>{{ item.lane.name }}</b><span class="cw">{{ what(item) }}</span></span>
          <span class="c2">
            <code v-if="item.kind === 'permission' && item.agent.tool">{{ item.agent.tool }}</code>
            <span v-else class="ctt">{{ line(item) }}</span>
          </span>
        </span>
        <span class="cr2">
          <span v-if="item.at !== null && item.kind !== 'crash'" class="cago num">{{ since(item.at, now) }}</span>
          <button v-if="item.kind === 'crash'" type="button" class="mb rn" @click.stop="restart(item.lane.path)">{{ t("common.restart") }}</button>
          <span v-else-if="item.kind === 'held'" class="pair">
            <button type="button" class="mb" @click.stop="skipHeld(item.lane.path, item.command.id)">{{ t("detail.skip") }}</button>
            <button type="button" class="mb rn" @click.stop="runHeld(item.lane.path, item.command.id)">{{ t("common.run") }}</button>
          </span>
          <button v-else-if="item.kind === 'review'" type="button" class="mb" @click.stop="answer(item)">{{ t("overview.road.review") }}</button>
          <button v-else type="button" class="mb cl" :title="answersHere(item.agent) ? t('overview.call.openTitle') : item.agent.session ? t('sessions.action.bringUpTitle') : undefined" @click.stop="answer(item)">
            {{ item.kind === "asking" ? t("overview.radio.reply") : item.kind === "finished" && answersHere(item.agent) ? t("overview.radio.read") : t("sessions.action.bringUp") }}
          </button>
        </span>
      </div>
    </TransitionGroup>
    <div v-if="!radio.length" class="empty">{{ t("overview.radio.empty") }}</div>
    <div v-if="radio.length > SHOWN" class="more">{{ t("overview.radio.more", { count: radio.length - SHOWN }) }}</div>
  </section>
</template>
