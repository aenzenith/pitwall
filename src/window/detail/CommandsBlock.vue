<script setup lang="ts">
import { computed } from "vue";

import Icon from "../../components/Icon.vue";
import Spinner from "../../components/Spinner.vue";
import { commandStatus, heldLine, uptime } from "../../lib/format";
import { t } from "../../lib/i18n";
import { useNativeMenu } from "../../lib/nativeMenu";
import { api, now } from "../../lib/store";
import type { CommandView, Project } from "../../lib/types";

/** `tab`: the output tab shown, whose command row is lit. */
const props = defineProps<{ project: Project; tab: string | null }>();
/** A command waiting for "Run?" to be confirmed. */
const confirming = defineModel<string | null>("confirming", { required: true });
/** `show`: its output tab; `edit`: the command dialog (`null` for a new command). */
const emit = defineEmits<{ show: [id: string]; edit: [id: string | null]; remove: [id: string] }>();

const commands = computed(() => props.project.commands ?? []);
const menu = useNativeMenu();

function mark(c: CommandView): string {
  return { running: "●", busy: "", ok: "✓", failed: "✕", idle: "·" }[commandStatus(c, now.value)];
}

/** A run leaves the terminal panel as it is, folded or on the tab it shows (the user's word,
 * 2026-11-02): its output gets its tab in the panel's row, shown once picked there or by the row. */
function run(c: CommandView): void {
  if (c.confirm && confirming.value !== c.id) {
    confirming.value = c.id;
    return;
  }
  confirming.value = null;
  void api.runCommand(props.project.path, c.id);
}

/** A command that started with the server and waits: the button is the go-ahead, no second
 * question. */
function runHeld(c: CommandView): void {
  confirming.value = null;
  void api.runCommand(props.project.path, c.id);
}

function stop(c: CommandView): void {
  void api.stopCommand(props.project.path, c.id);
}

/** Right-click on a command: the native menu with what the row can do. */
function commandMenu(c: CommandView, event: MouseEvent): void {
  const running = c.status === "running";
  void menu.popup(event, [
    { text: t(running ? "common.stop" : "common.run"), enabled: c.status !== "busy", action: () => (running ? stop(c) : run(c)) },
    { text: t("detail.menuEdit"), action: () => emit("edit", c.id) },
    "separator",
    { text: t("common.delete"), action: () => emit("remove", c.id) },
  ]);
}
</script>

<template>
  <section class="block commands" :aria-label="t('common.commands')">
    <div class="commands-head">
      <div class="section-label">{{ t("common.commands") }}</div>
      <button type="button" class="k-btn k-add" data-h="btn" data-ghostbtn data-cut="3" @click="emit('edit', null)">{{ t("detail.add") }}</button>
    </div>
    <p v-if="!commands.length" class="empty-commands">{{ t("detail.noCommands") }}</p>
    <div
      v-for="c in commands"
      :key="c.id"
      :class="['cmd-row', { focused: tab === c.id, held: c.held && confirming !== c.id, confirm: confirming === c.id }]"
      data-h="row"
      data-tick="0"
      :data-state="c.held && confirming !== c.id ? 'wait' : c.status === 'running' ? 'run' : c.status === 'failed' ? 'crash' : undefined"
      :data-agent="c.held && confirming !== c.id ? 'warn' : undefined"
      :data-on="tab === c.id ? '1' : undefined"
      @contextmenu="commandMenu(c, $event)"
    >
      <!-- Started with the server and not run: its name, its line and why it waits, with the way
           to run it or let it be. -->
      <template v-if="c.held && confirming !== c.id">
        <span :class="['mark', 'held-mark', { asked: c.held === 'user' }]">
          <Icon :name="c.held === 'user' ? 'clock' : 'skip'" :size="12" />
        </span>
        <span class="cmd-name held-name">{{ c.name }}</span>
        <span class="held-actions">
          <button type="button" class="k-btn small-btn" data-h="btn" @click="api.skipHeld(project.path, c.id)">{{ t("detail.skip") }}</button>
          <button v-if="c.held === 'user'" type="button" class="k-btn small-btn" data-h="btn" data-primary data-tone="warn" @click="runHeld(c)">{{ t("common.run") }}</button>
          <button v-else type="button" class="k-btn small-btn" data-h="btn" @click="runHeld(c)">{{ t("detail.runNow") }}</button>
        </span>
        <span class="cmd-line held-line">{{ c.command }}</span>
        <span :class="['held-why', { asked: c.held === 'user' }]">{{ heldLine(c.held) }}</span>
      </template>
      <template v-else-if="confirming === c.id">
        <span class="mark confirm-mark"><Icon name="shield" :size="12" /></span>
        <span class="confirm-text">{{ t("detail.confirmRun", { name: c.name }) }}</span>
        <button type="button" class="k-btn small-btn" data-h="btn" @click="confirming = null">{{ t("common.cancel") }}</button>
        <button type="button" class="k-btn small-btn" data-h="btn" data-primary data-tone="warn" @click="run(c)">{{ t("common.run") }}</button>
      </template>
      <template v-else>
        <span :class="['mark', commandStatus(c, now)]">
          <Spinner v-if="c.status === 'busy'" :size="10" />
          <i v-else-if="commandStatus(c, now) === 'running' || commandStatus(c, now) === 'idle'" class="cmd-dot" data-h="dot" :data-tone="commandStatus(c, now) === 'running' ? 'run' : 'off'"></i>
          <template v-else>{{ mark(c) }}</template>
        </span>
        <button type="button" class="cmd-open" :title="t('detail.showOutput', { name: c.name })" @click="emit('show', c.id)">
          <span class="cmd-name">{{ c.name }}</span>
          <span class="cmd-line">{{ c.command }}</span>
        </button>
        <span v-if="c.status === 'running'" class="cmd-state">{{ uptime(c.startedAt, now) }}</span>
        <button type="button" class="k-icon cmd-edit" data-h="btn" data-quiet :aria-label="t('common.editName', { name: c.name })" :title="t('common.edit')" @click="emit('edit', c.id)">
          <Icon name="pencil" :size="13" />
        </button>
        <button
          v-if="c.status === 'running'"
          type="button"
          class="k-icon"
          data-h="btn"
          data-quiet
          :aria-label="t('common.stopName', { name: c.name })"
          :title="t('common.stop')"
          @click="stop(c)"
        >
          <Icon name="stop" :size="12" />
        </button>
        <button
          v-else
          type="button"
          class="k-icon"
          data-h="btn"
          data-quiet
          :disabled="c.status === 'busy'"
          :aria-label="t('common.runName', { name: c.name })"
          :title="t('common.run')"
          @click="run(c)"
        >
          <Icon name="play" :size="12" />
        </button>
      </template>
    </div>
  </section>
</template>

<style scoped src="./detail.css"></style>
<style scoped>
/* Commands: no line under it; the output brings its own. */
.commands {
  gap: 4px;
  border-bottom: 0;
}

/* A row of the kit's, 8px past the block on both sides; the content keeps the block's edges, so the
   run button sits as far from the side as the dev server's buttons. The row whose output the panel
   shows keeps the kit's light (`data-on`), the CSS glass's too (hud.css). */
.cmd-row {
  display: flex;
  align-items: center;
  gap: 10px;
  min-height: 42px;
  margin: 0 -8px;
  padding: 0 4px 0 8px;
}


.mark {
  width: 16px;
  display: inline-flex;
  justify-content: center;
  flex-shrink: 0;
  font-size: 12px;
  font-weight: 600;
  color: var(--text-faint);
}

.cmd-dot {
  width: 6px;
  height: 6px;
}

.mark.ok {
  color: var(--run);
}

.mark.failed {
  color: var(--crash-text);
}

.mark.busy {
  color: var(--text-muted);
}

.cmd-open {
  display: flex;
  flex-direction: column;
  gap: 1px;
  flex-grow: 1;
  min-width: 0;
  padding: 4px 0;
  border: 0;
  background: transparent;
  text-align: left;
}

/* The edit button shows on hover, like a list row's accessory; it keeps its place either way. */
.cmd-edit {
  margin-right: -4px;
  opacity: 0;
}

.cmd-row:hover .cmd-edit,
.cmd-edit:focus-visible {
  opacity: 1;
}

/* Only while it runs: how long it has been up. */
.cmd-state {
  font-size: 11.5px;
  white-space: nowrap;
  color: var(--muted);
}

.confirm-text {
  flex-grow: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-weight: 500;
  color: var(--warn-text);
}

.confirm-mark {
  color: var(--warn);
}

.small-btn {
  height: 24px;
  padding: 0 10px;
}

/* A command that waits beside its server: its mark, name and buttons on the first line, its
   command line and why it waits under them. */
.cmd-row.held {
  display: grid;
  grid-template-columns: 16px minmax(0, 1fr) auto;
  gap: 1px 10px;
  padding: 6px 8px 8px;
}

.held-why {
  color: var(--text-subtle);
}

/* Asked about before it runs: the wait's tone (the canvas's held row). */
.held-mark.asked {
  color: var(--warn);
}

.held-why.asked {
  color: var(--warn-text);
}

.held-name {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.held-actions {
  display: flex;
  gap: 6px;
}

.held-line,
.held-why {
  grid-column: 2 / 4;
}

.held-why {
  margin-top: 3px;
  font-size: 12px;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

</style>
