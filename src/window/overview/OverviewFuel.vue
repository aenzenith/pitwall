<script setup lang="ts">
import { computed } from "vue";

import AgentMark from "../../components/AgentMark.vue";
import { agentName } from "../../lib/agents";
import { percentText, windowName } from "../../lib/fuel";
import { language, t } from "../../lib/i18n";
import { cockpit, ghostOf } from "../../lib/night/cockpit";
import { fuels, lanes, shownFuels, type AgentFuel } from "../../lib/overview";
import { now, snapshot } from "../../lib/store";
import FuelCut from "./FuelCut.vue";
import { cut, length, moment, sayMoment } from "./words";

/**
 * The fuel (Yakıt): each agent that is on and shown here (Settings › Agents), what is left of the limit that leads (its 5-hour
 * window, else its week) as an arc, when it refills, and whether it lasts until then at the pace so
 * far. Read as the Fuel page reads it: nothing more is asked for it. Each agent is a dial (the HUD
 * kit's `dial`, lib/night/cockpit): the kit draws its gauge and its ghost needle (where
 * the needle will stand at the refill at the pace so far) under these words, and its share rolls in.
 * With more than two agents the dials don't fit side by side: each agent is a row (the user's pick,
 * Y2), its share and its bar on one line, and under them how long until it refills and, at the
 * right end, when.
 */

/** A row each, once a third agent has a reading. */
const rowed = computed(() => shownFuels.value.length > 2);

/** The agents whose sessions the limit cut, one the user hid here too: its dial stays away, its cut
 * sessions don't. */
const cutFuels = computed(() => fuels.value.filter((fuel) => (snapshot.value?.cuts ?? []).some((each) => each.agent === fuel.agent)));

/** The cut ones on lines of their own under the rest: two dials cut at once, which have no room for
 * it under each, and an agent hidden here. */
const lined = computed(() => {
  const shown = new Set(shownFuels.value.map((fuel) => fuel.agent));
  const hidden = cutFuels.value.filter((fuel) => !shown.has(fuel.agent));
  if (rowed.value) return hidden;
  return cutFuels.value.length > 1 || hidden.length ? cutFuels.value : [];
});

/** The window's name over the arcs, when every agent's leads with the same one. */
const heading = computed(() => {
  const list = shownFuels.value;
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
  if (fuel.dry !== null && (fuel.refill === null || fuel.dry < fuel.refill)) return sayMoment("overview.fuel.dry", "overview.fuel.dryDay", fuel.dry, now.value);
  return fuel.refill === null ? "" : t("overview.fuel.lasts");
}

/** The share's words around its digits, and its digits on three wheels (a blank one folds away):
 * they roll in from nothing once the cockpit's sheets have come. */
function odometer(fuel: AgentFuel): { before: string; wheels: Array<number | null>; after: string } {
  const text = share(fuel);
  const first = text.search(/\d/);
  if (first < 0) return { before: text, wheels: [null, null, null], after: "" };
  let last = first;
  while (last + 1 < text.length && /\d/.test(text[last + 1])) last++;
  const digits = text.slice(first, last + 1).slice(-3).padStart(3, " ");
  const wheels = [...digits].map((ch) => (ch === " " || !cockpit.rolled ? null : Number(ch)));
  return { before: text.slice(0, first), wheels, after: text.slice(last + 1) };
}

/** The ghost needle's meaning, on the dial's tooltip. */
function ghostTitle(fuel: AgentFuel): string {
  const ghost = ghostOf(fuel, now.value);
  if (ghost === null) return "";
  return ghost < 0 ? t("overview.fuel.ghostShort", { share: percentText(-ghost, language.value) }) : t("overview.fuel.ghost", { share: percentText(ghost, language.value) });
}

/** A row's tooltip, which has no needle: what will be left at the refill at the pace so far, or that
 * it runs dry before it. None without a pace, nor once it is empty. */
function paceTitle(fuel: AgentFuel): string {
  if (fuel.empty || fuel.refill === null) return "";
  if (fuel.dry !== null && fuel.dry < fuel.refill) return sayMoment("overview.fuel.paceShort", "overview.fuel.paceShortDay", fuel.refill, now.value);
  const ghost = ghostOf(fuel, now.value);
  return ghost === null || ghost < 0 ? "" : sayMoment("overview.fuel.pace", "overview.fuel.paceDay", fuel.refill, now.value, { share: percentText(ghost, language.value) });
}

/** The ghost needle for the kit's dial: where the share will stand at the refill at the pace so
 * far, below zero what will be missing (none without a pace). */
function ghostV(fuel: AgentFuel): number | undefined {
  const ghost = ghostOf(fuel, now.value);
  return ghost === null ? undefined : Math.round(ghost * 10) / 10;
}

function refillParts(fuel: AgentFuel): string[] {
  return refillLine(fuel).split(" · ").filter((part) => part.trim());
}

function short(fuel: AgentFuel): boolean {
  return fuel.empty || (fuel.dry !== null && (fuel.refill === null || fuel.dry < fuel.refill));
}

/** A row's line under its share: when it runs dry first, in few words (the refill's moment stands
 * beside it; the whole sentence is its tooltip), else how long until it refills. */
function rowLine(fuel: AgentFuel): string {
  if (short(fuel)) return fuel.empty || fuel.dry === null ? lastsLine(fuel) : t("fuel.strip.empty", { time: moment(fuel.dry, now.value) });
  return fuel.refill === null || fuel.refill <= now.value ? "" : length(fuel.refill - now.value);
}
</script>

<template>
  <section v-if="shownFuels.length || lined.length" :class="['glass', 'fuel', rowed ? 'rowed' : 'dialed']" data-h="sheet" data-bend="right" data-cut="14 4 14 4" data-grid="0 88 67.5 58" :aria-label="t('fuel.title')">
    <div class="gh">
      <span>{{ t("fuel.title") }}</span><span>{{ heading }}</span>
    </div>
    <i class="ghr" data-h="rule" data-fade="right" aria-hidden="true"></i>
    <div v-if="rowed" class="rows">
      <div v-for="fuel in shownFuels" :key="fuel.agent" :class="['row', fuel.agent, { short: short(fuel) }]" :data-agent="fuel.agent" role="group" :aria-label="agentName(fuel.agent)" :title="paceTitle(fuel)">
        <AgentMark class="mk" :agent="fuel.agent" :size="14" />
        <b class="share num">{{ share(fuel) }}</b>
        <i class="lv" data-h="bar" data-max="100" :data-tone="short(fuel) ? 'bad' : fuel.agent" :data-v="Math.round(fuel.left)" aria-hidden="true"></i>
        <small :class="['sub', 'num', { bad: short(fuel) }]" :title="short(fuel) && !fuel.empty ? lastsLine(fuel) : undefined">{{ rowLine(fuel) }}</small>
        <span class="at num">{{ fuel.refill === null ? "" : moment(fuel.refill, now) }}</span>
        <FuelCut class="cutline" :fuel="fuel" across />
      </div>
    </div>
    <i v-if="!rowed && shownFuels.length > 1" class="vr" data-h="rule" data-k=".6" aria-hidden="true"></i>
    <div v-if="!rowed && shownFuels.length" class="dials">
      <div v-for="fuel in shownFuels" :key="fuel.agent" :class="['dial', fuel.agent, { short: short(fuel) }]" :data-agent="fuel.agent" role="group" :aria-label="agentName(fuel.agent)" :title="ghostTitle(fuel)">
        <i
          class="dz"
          data-h="dial"
          :data-tone="fuel.agent"
          :data-v="Math.round(fuel.left * 10) / 10"
          :data-ghost="ghostV(fuel)"
          :data-short="short(fuel) ? '' : undefined"
          :data-burn="working(fuel) ? '' : undefined"
          :data-refill="fuel.refill === null ? '0' : undefined"
          aria-hidden="true"
        ></i>
        <div class="core">
          <AgentMark class="mk" :agent="fuel.agent" :size="12" />
          <b class="num" role="img" :aria-label="share(fuel)">
            <span v-if="odometer(fuel).before.trim()" aria-hidden="true">{{ odometer(fuel).before.trim() }}</span>
            <span v-for="(wheel, i) in odometer(fuel).wheels" :key="i" :class="['dg', { none: wheel === null }]" aria-hidden="true"
              ><i :style="{ transform: `translateY(${-22 * (wheel ?? 0)}px)` }"><u v-for="d in 10" :key="d">{{ d - 1 }}</u></i></span
            >
            <span v-if="odometer(fuel).after.trim()" aria-hidden="true">{{ odometer(fuel).after.trim() }}</span>
          </b>
          <small>{{ (leftWords[0] + leftWords[1]).trim() }}</small>
        </div>
        <div class="wk num">{{ working(fuel) ? t("overview.working", { count: working(fuel) }) : "" }}</div>
        <div class="ln">
          <div v-for="part in refillParts(fuel)" :key="part">{{ part }}</div>
          <div v-if="lastsLine(fuel)" :class="['l3', { bad: short(fuel) }]">{{ lastsLine(fuel) }}</div>
        </div>
        <FuelCut v-if="!lined.length" :fuel="fuel" />
      </div>
    </div>
    <div v-if="lined.length" class="cuts">
      <FuelCut v-for="fuel in lined" :key="fuel.agent" :fuel="fuel" marked />
    </div>
  </section>
</template>
