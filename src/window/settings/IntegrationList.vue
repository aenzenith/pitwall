<script setup lang="ts">
import { t } from "../../lib/i18n";
import type { IntegrationRow } from "../../lib/integrations";
import { tabKey } from "../../lib/tabs";

/**
 * Settings › Integrations' left column, as Settings › Agents' (AgentList): every integration with
 * its mark, a line of how it stands, and its switch once it has something to switch. A click on a
 * row shows that integration's part (`pick`); the switch is the user's word on it (`turn`), which
 * goes to the core by the integration's own command.
 */
const props = defineProps<{ items: IntegrationRow[]; picked: string }>();
const emit = defineEmits<{ pick: [id: string]; turn: [id: string, on: boolean] }>();

/** ↑/↓, Home and End pick along the list, as the rail beside it moves along its tabs. */
function onKey(event: KeyboardEvent, row: IntegrationRow): void {
  const next = tabKey(event, props.items.length, props.items.findIndex((each) => each.id === row.id));
  if (next !== null) emit("pick", props.items[next].id);
}

function turn(row: IntegrationRow, event: Event): void {
  emit("turn", row.id, (event.target as HTMLInputElement).checked);
}
</script>

<template>
  <div class="agent-list" data-h="list" role="tablist" aria-orientation="vertical" :aria-label="t('settings.integrations')" @change.stop>
    <div v-for="row in items" :key="row.id" data-h="row" data-press :class="['agent-row', { on: picked === row.id, faded: row.faded }]" @click="emit('pick', row.id)">
      <button type="button" role="tab" class="agent-pick" :aria-selected="picked === row.id" :tabindex="picked === row.id ? 0 : -1" @keydown="onKey($event, row)">
        <span class="agent-mark"><component :is="row.mark" :size="20" /></span>
        <span class="agent-text">
          <span class="agent-name">{{ row.name }}</span>
          <span :class="['agent-state', { waits: row.warn }]">{{ row.line }}</span>
        </span>
      </button>
      <input
        v-if="row.on !== null && row.on !== undefined"
        type="checkbox"
        role="switch"
        data-h="switch"
        :checked="row.on"
        :aria-label="row.name"
        @click.stop
        @change="turn(row, $event)"
      />
    </div>
  </div>
</template>

<style scoped src="./settings.css"></style>
<style scoped>
/* As the Agents tab's list: a row an integration, its mark, its name over how it stands, its switch. */
.agent-list {
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.agent-row {
  height: 56px;
  display: flex;
  align-items: center;
  gap: 11px;
  padding: 0 10px 0 0;
}

/* Off: its mark and name fade, its switch stays as it is. */
.agent-row.faded .agent-mark,
.agent-row.faded .agent-name {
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
  color: var(--text-soft);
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

/* A token turned down: the warning's colour, in words. */
.agent-state.waits {
  font-family: var(--font);
  color: var(--warn-text);
}
</style>
