<script setup lang="ts">
import { ref } from "vue";

import AgentMark from "../../components/AgentMark.vue";
import { agents } from "../../lib/agents";
import { runsDelta } from "../../lib/assistant";
import { t } from "../../lib/i18n";
import { api } from "../../lib/store";
import { tabKey } from "../../lib/tabs";
import type { Agent, AgentDetail, AgentInfo } from "../../lib/types";
import DeltaAgentOff from "./DeltaAgentOff.vue";

/**
 * Settings › Agents' left column: every agent with its mark, a line of how it stands, and its
 * switch. A click on a row shows that agent's part (`pick`). The switch is the user's word on
 * the agent (`agent_set_on`): once turned off, Pitwall never turns it on again. Claude's switch
 * is on and can't be moved: it is always on. An agent that isn't on this computer is faded, with
 * no switch.
 * Everything here goes to the core by its own command, never with Settings' form.
 */
defineProps<{ picked: Agent; details: AgentDetail[] }>();
const emit = defineEmits<{ pick: [agent: Agent] }>();

const error = ref("");

/** The row's second line: the agent's version once it is on and at work, else what stands in
 * the way. */
function state(info: AgentInfo, detail: AgentDetail | undefined): { text: string; waits: boolean } {
  const version = detail?.version ?? "";
  // One on until the user turns it off (Claude) is never "not found" and has no hook to wait on.
  if (info.presumed) return { text: info.on ? version : t("settings.agents.state.off"), waits: false };
  if (!info.found) return { text: t("settings.agents.state.notFound"), waits: false };
  if (!info.on) return { text: t("settings.agents.state.off"), waits: false };
  // One Pitwall puts no hook into has none to wait on or miss.
  if (!info.caps.hook) return { text: version, waits: false };
  if (info.hook === "waiting") return { text: t("settings.agents.state.approval"), waits: true };
  if (info.hook === "missing") return { text: t("settings.agents.state.noHook"), waits: false };
  return { text: version, waits: false };
}

/** ↑/↓, Home and End pick along the list, as the rail beside it moves along its tabs. */
function onKey(event: KeyboardEvent, info: AgentInfo): void {
  const list = agents.value;
  const next = tabKey(event, list.length, list.findIndex((each) => each.id === info.id));
  if (next !== null) emit("pick", list[next].id);
}

/** The agent Delta runs as, about to be turned off: asked first (DeltaAgentOff). */
const asking = ref<Agent | null>(null);

async function turn(info: AgentInfo, event: Event): Promise<void> {
  const box = event.target as HTMLInputElement;
  error.value = "";
  if (!box.checked && runsDelta(info.id)) {
    box.checked = true;
    asking.value = info.id;
    return;
  }
  await set(info, box.checked, box);
}

async function set(info: AgentInfo, on: boolean, box: HTMLInputElement | null): Promise<void> {
  asking.value = null;
  try {
    await api.agentSetOn(info.id, on);
  } catch (reason) {
    // Not taken: the switch shows what is stored again.
    if (box) box.checked = info.on;
    error.value = String(reason);
  }
}

function confirmOff(): void {
  const info = agents.value.find((each) => each.id === asking.value);
  if (info) void set(info, false, null);
}
</script>

<template>
  <div class="agent-list" data-h="list" role="tablist" aria-orientation="vertical" :aria-label="t('settings.agents')" @change.stop>
    <div v-for="info in agents" :key="info.id" data-h="row" data-press :class="['agent-row', { on: picked === info.id, faded: !info.found }]" @click="emit('pick', info.id)">
      <button type="button" role="tab" class="agent-pick" :aria-selected="picked === info.id" :tabindex="picked === info.id ? 0 : -1" @keydown="onKey($event, info)">
        <span class="agent-mark"><AgentMark :agent="info.id" :size="20" /></span>
        <span class="agent-text">
          <span class="agent-name">{{ info.name }}</span>
          <span :class="['agent-state', { waits: state(info, details.find((detail) => detail.id === info.id)).waits }]">
            {{ state(info, details.find((detail) => detail.id === info.id)).text }}
          </span>
        </span>
      </button>
      <input
        v-if="info.on || info.found"
        type="checkbox"
        role="switch"
        data-h="switch"
        :checked="info.on"
        :aria-label="info.name"
        @click.stop
        @change="turn(info, $event)"
      />
    </div>
    <!-- Delta runs as the agent about to go off: asked here first. -->
    <DeltaAgentOff v-if="asking" class="delta-ask" :agent="asking" @cancel="asking = null" @confirm="confirmOff" />
    <p v-if="error" class="error" role="alert">{{ error }}</p>
  </div>
</template>

<style scoped src="./settings.css"></style>
<style scoped>
/* The canvas's ag-list: a row an agent, its mark, its name over how it stands, its switch. */
.agent-list {
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
}

/* The whole row picks; its switch only turns the agent on or off. */
.agent-row {
  height: 56px;
  display: flex;
  align-items: center;
  gap: 11px;
  padding: 0 10px 0 0;
}

.delta-ask {
  margin-top: 8px;
}

.agent-row.faded {
  opacity: 0.55;
}

.agent-pick {
  flex: 1 1 auto;
  min-width: 0;
  height: 100%;
  display: flex;
  align-items: center;
  gap: 11px;
  padding: 0 0 0 14px;
  border: 0;
  background: transparent;
  color: inherit;
  font: inherit;
  text-align: left;
}

.agent-mark {
  width: 22px;
  flex-shrink: 0;
  display: inline-flex;
  justify-content: center;
}

.agent-text {
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.agent-name {
  font-size: 13.5px;
  font-weight: 500;
  color: var(--ink);
}

.agent-row.on .agent-name {
  color: var(--strong);
}

.agent-state {
  min-height: 1lh;
  font-family: var(--mono, var(--font-mono));
  font-size: 11px;
  color: var(--faint);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

/* Waiting for the user's approval in the agent: the warning's colour, in words. */
.agent-state.waits {
  font-family: var(--font);
  color: var(--warn-text);
}

.error {
  padding: 0 10px;
  font-size: 12px;
}

/* Claude's: always on. */
input[role="switch"]:disabled {
  cursor: default;
}
</style>
