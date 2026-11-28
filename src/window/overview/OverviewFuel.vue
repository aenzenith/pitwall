<script setup lang="ts">
import { computed } from "vue";

import AgentMark from "../../components/AgentMark.vue";
import { percentText, windowName } from "../../lib/fuel";
import { language, t } from "../../lib/i18n";
import { fuels, lanes, type AgentFuel } from "../../lib/overview";
import { now } from "../../lib/store";
import { cut, length, moment, momentParams } from "./words";

/**
 * The fuel (Yakıt): each agent that is on, what is left of the limit that leads (its 5-hour
 * window, else its week) as an arc, when it refills, and whether it lasts until then at the pace so
 * far. Read as the Fuel page reads it: nothing more is asked for it.
 */

/** The ring's length round (r = 19). */
const ROUND = 2 * Math.PI * 19;

/** The window's name over the arcs, when every agent's leads with the same one. */
const heading = computed(() => {
  const list = fuels.value;
  if (!list.length || list.some((fuel) => fuel.lead.id !== list[0].lead.id)) return "";
  return windowName(list[0].lead, t);
});

/** `left` and its share, cut so the share stands out. */
const leftWords = computed(() => cut("fuel.left", "value"));

function share(fuel: AgentFuel): string {
  return percentText(fuel.left, language.value);
}

/** The agent's sessions at work on the road. */
function working(fuel: AgentFuel): number {
  return lanes.value.reduce((n, lane) => n + lane.agents.filter((agent) => agent.agent === fuel.agent && agent.state === "working").length, 0);
}

function refillLine(fuel: AgentFuel): string {
  if (fuel.refill === null) return "";
  return t("overview.fuel.refill", { time: moment(fuel.refill, now.value), in: length(fuel.refill - now.value) });
}

function lastsLine(fuel: AgentFuel): string {
  if (fuel.empty) return t("overview.fuel.empty");
  if (fuel.dry !== null && (fuel.refill === null || fuel.dry < fuel.refill)) return t("overview.fuel.dry", momentParams(fuel.dry, now.value));
  return fuel.refill === null ? "" : t("overview.fuel.lasts");
}

function short(fuel: AgentFuel): boolean {
  return fuel.empty || (fuel.dry !== null && (fuel.refill === null || fuel.dry < fuel.refill));
}
</script>

<template>
  <section v-if="fuels.length" class="glass fuel" :aria-label="t('fuel.title')">
    <div class="gh">
      <span>{{ t("fuel.title") }}</span><span>{{ heading }}</span>
    </div>
    <div v-for="fuel in fuels" :key="fuel.agent" :class="['frow', fuel.agent, { short: short(fuel) }]">
      <svg class="ring" width="46" height="46" viewBox="0 0 46 46" aria-hidden="true">
        <circle cx="23" cy="23" r="19" class="rtk" />
        <circle cx="23" cy="23" r="19" class="rfl" :stroke-dasharray="`${(ROUND * fuel.left) / 100} ${ROUND}`" transform="rotate(-90 23 23)" />
      </svg>
      <div class="fv">
        <div class="fl1">
          <AgentMark class="mk" :agent="fuel.agent" :size="12" />
          <span v-if="leftWords[0].trim()">{{ leftWords[0].trim() }}</span>
          <b class="num">{{ share(fuel) }}</b>
          <span>{{ leftWords[1].trim() }}</span>
          <span v-if="working(fuel)" class="fn num">{{ t("overview.working", { count: working(fuel) }) }}</span>
        </div>
        <div v-if="refillLine(fuel)" class="fl2">{{ refillLine(fuel) }}</div>
        <div v-if="lastsLine(fuel)" :class="['fl3', { bad: short(fuel) }]">{{ lastsLine(fuel) }}</div>
      </div>
    </div>
  </section>
</template>
