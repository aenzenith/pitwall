<script setup lang="ts">
import { computed } from "vue";

import AgentMark from "../../components/AgentMark.vue";
import { agentName } from "../../lib/agents";
import { codexFuel } from "../../lib/codexFuel";
import { clockText, dayClockText, isStale, leadOf, left, leftAtRefill, percentText } from "../../lib/fuel";
import { language, t } from "../../lib/i18n";
import { fuel, now } from "../../lib/store";
import type { Agent, AgentDetail } from "../../lib/types";

/**
 * The head of an agent's part of Settings › Agents (the canvas's): its mark and name, under the name
 * its CLI with the version it said and its home folder (`agent_details`), and while it is on, its
 * fuel at the head's end as the Fuel page reads it: the dial of the limit that leads (the session,
 * else the week) with the share left on it and the pace's ghost needle, and beside it the limit's
 * name and when it refills. `faded`: the agent isn't on this computer, and the name stands alone.
 */
const props = defineProps<{ agent: Agent; detail: AgentDetail | null; faded?: boolean; on?: boolean }>();

/** Each agent's CLI, by its own name: brands, the same in every language. */
const CLI: Record<Agent, string> = { claude: "Claude Code", codex: "Codex CLI" };

const line = computed(() => {
  const cli = props.detail?.version ? `${CLI[props.agent]} ${props.detail.version}` : CLI[props.agent];
  return props.detail?.home ? `${cli} · ${props.detail.home}` : cli;
});

/** Twenty hours ahead or more, a refill is told with its day. */
const NEAR_MS = 20 * 60 * 60 * 1000;

/** Its fuel as last read (the account in use), none before a reading or on a plan with no limit. */
const gauge = computed(() => {
  if (!props.on || props.faded) return null;
  const limits = props.agent === "codex" ? codexFuel(fuel.value)?.limits : fuel.value?.limits;
  const lead = leadOf(limits, now.value);
  if (!limits || !lead) return null;
  const share = left(lead.used);
  const ghost = leftAtRefill(lead, now.value);
  const at = lead.resetsAt;
  const when = at === null || at === undefined ? null : at - now.value < NEAR_MS ? clockText(at, language.value) : dayClockText(at, language.value);
  return {
    share,
    ghost: ghost === null ? undefined : String(Math.round(Math.max(0, ghost) * 10) / 10),
    short: ghost !== null && ghost <= 0,
    stale: isStale(limits),
    value: percentText(share, language.value),
    name: t(lead.id === "five_hour" ? "fuel.session" : "fuel.name.weekShort"),
    refill: when ? t("chatDialog.usage.refills", { when }) : null,
  };
});
</script>

<template>
  <div :class="['agent-head', { faded }]">
    <span class="head-mark"><AgentMark :agent="agent" :size="26" /></span>
    <span class="head-text">
      <span class="agent-name">{{ agentName(agent) }}</span>
      <span v-if="!faded" class="agent-line">{{ line }}</span>
    </span>
    <span v-if="gauge" class="head-fuel">
      <!-- The words beside the dial, not in it, as FuelGauge has them: without the kit's light the
           dial is a masked ring, and its mask would cut them too. -->
      <span class="face">
        <span
          class="dial"
          data-h="dial"
          :data-tone="gauge.stale ? 'idle' : agent"
          :data-v="String(Math.round(gauge.share * 10) / 10)"
          :data-ghost="gauge.ghost"
          :data-short="gauge.short && !gauge.stale ? '1' : '0'"
          role="img"
          :aria-label="t('fuel.gauge.label', { name: gauge.name, value: gauge.value })"
        ></span>
        <span class="core" aria-hidden="true">
          <b>{{ gauge.value }}</b>
          <small>{{ t("fuel.gauge.left") }}</small>
        </span>
      </span>
      <span class="fuel-text" aria-hidden="true">
        <small>{{ gauge.name }}</small>
        <span v-if="gauge.refill" class="refill">{{ gauge.refill }}</span>
      </span>
    </span>
  </div>
</template>

<style scoped>
/* The canvas's ag-head: the mark, the name over its CLI's line, the fuel at the end. */
.agent-head {
  display: flex;
  align-items: center;
  gap: 14px;
  padding-bottom: 8px;
}

.head-mark {
  width: 30px;
  flex-shrink: 0;
  display: inline-flex;
  justify-content: center;
}

.faded .head-mark {
  opacity: 0.55;
}

.head-text {
  flex: 1 1 auto;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 3px;
}

.agent-name {
  font-size: 17px;
  font-weight: 600;
  color: var(--strong);
}

.faded .agent-name {
  opacity: 0.6;
}

.agent-line {
  font-family: var(--mono, var(--font-mono));
  font-size: 11.5px;
  color: var(--faint);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.head-fuel {
  flex-shrink: 0;
  display: inline-flex;
  align-items: center;
  gap: 12px;
}

.face {
  position: relative;
  width: 66px;
  height: 66px;
  flex-shrink: 0;
}

.dial {
  position: absolute;
  inset: 0;
}

.core {
  position: absolute;
  inset: 0;
  padding-top: 3px;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  line-height: 1.05;
}

.core b {
  font-size: 12.5px;
  font-weight: 600;
  color: var(--strong);
}

.core small {
  font-size: 9.5px;
  color: var(--muted);
}

.fuel-text {
  display: flex;
  flex-direction: column;
  gap: 3px;
}

.fuel-text small {
  font-size: 11px;
  color: var(--muted);
}

.refill {
  font-family: var(--mono, var(--font-mono));
  font-size: 11.5px;
  color: var(--soft);
  white-space: nowrap;
}
</style>
