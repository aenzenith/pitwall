<script lang="ts">
import { ref } from "vue";

import { partOf } from "../../lib/agentParts";
import { agentKey } from "../../lib/format";
import { AGENT_IDS, type Agent, type RadioState, type RadioTool } from "../../lib/types";

/** The tools there are, as the core lists them: they wait for nothing, so they are asked for
 * once, when the section is first made, and kept while the app runs. */
const tools = ref<RadioTool[]>([]);
/** What the core said when last asked, of each agent's radio: kept while the app runs, so the
 * section opens as it was. */
const asked = ref(Object.fromEntries(AGENT_IDS.map((agent) => [agent, null])) as Record<Agent, RadioState | null>);
/** The ask under way, of each: one at a time, however often the section comes into view. */
const flying = Object.fromEntries(AGENT_IDS.map((agent) => [agent, null])) as Record<Agent, Promise<void> | null>;
/** Counted up as a turn on or off begins and ends: an answer asked for before then is not taken. */
const turns = Object.fromEntries(AGENT_IDS.map((agent) => [agent, 0])) as Record<Agent, number>;
</script>

<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted } from "vue";

import Collapse from "../../components/Collapse.vue";
import Icon from "../../components/Icon.vue";
import Spinner from "../../components/Spinner.vue";
import { t, type Key } from "../../lib/i18n";
import { api, snapshot } from "../../lib/store";

/**
 * Settings › Claude's team radio: on or off (Pitwall among Claude Code's MCP servers), and what
 * Claude may do over it, a switch per tool. With `agent` Codex, Codex's radio in its part of
 * Settings › Agents: its own on or off (Pitwall among Codex's MCP servers, `codex_radio_*`), the
 * tools' switches the same ones as Claude's. Everything here is the radio's own: each change
 * goes to the core by its own command, never with the form (`@change.stop`).
 *
 * On or off and each tool's switch are the snapshot's, and the tools there are the core's own
 * list (`radio_tools`): all there at once, so the rows stand with the section. What only Claude
 * Code can tell (its CLI found or not, the sessions connected) is the core's answer
 * (`radio_state`), which only the badge and the line under the head wait for. It is asked each
 * time the section comes into view and after a change, never on a timer; the core answers from
 * what Claude Code said in the last half minute.
 *
 * The tools stand in groups, each a row that says how many of its tools are on and opens onto them;
 * closed at first. A group has no switch of its own.
 */

/** What each tool does, by its name. Which tools there are is the core's to say. */
const TEXT: Record<string, Key> = {
  server_status: "radio.tool.server_status",
  server_output: "radio.tool.server_output",
  server_restart: "radio.tool.server_restart",
  run_command: "radio.tool.run_command",
  board_add: "radio.tool.board_add",
  board_note: "radio.tool.board_note",
  // [seam C1 server tools]
  stop_command: "radio.tool.stop_command",
  // [seam A board tools]
  board_list: "radio.tool.board_list",
  board_edit: "radio.tool.board_edit",
  board_move: "radio.tool.board_move",
  board_delete: "radio.tool.board_delete",
  board_take: "radio.tool.board_take",
  clickup_create: "radio.tool.clickup_create",
  clickup_read: "radio.tool.clickup_read",
  clickup_comment: "radio.tool.clickup_comment",
  clickup_subtask: "radio.tool.clickup_subtask",
  clickup_check: "radio.tool.clickup_check",
  gchat_spaces: "radio.tool.gchat_spaces",
  gchat_read: "radio.tool.gchat_read",
  gchat_search: "radio.tool.gchat_search",
  gchat_send: "radio.tool.gchat_send",
  gchat_react: "radio.tool.gchat_react",
  gchat_wait: "radio.tool.gchat_wait",
  // [seam B lap tools]
  lap_list: "radio.tool.lap_list",
  lap_add: "radio.tool.lap_add",
  lap_edit: "radio.tool.lap_edit",
  lap_pause: "radio.tool.lap_pause",
  lap_delete: "radio.tool.lap_delete",
  // [seam C2 team tools]
  team_status: "radio.tool.team_status",
  fuel_status: "radio.tool.fuel_status",
  // [seam D tab tools]
  tab_list: "radio.tool.tab_list",
  tab_open: "radio.tool.tab_open",
  tab_close: "radio.tool.tab_close",
  tab_send: "radio.tool.tab_send",
  tab_wake: "radio.tool.tab_wake",
  tab_result: "radio.tool.tab_result",
  tab_wait: "radio.tool.tab_wait",
  tab_rename: "radio.tool.tab_rename",
  tab_pin: "radio.tool.tab_pin",
  tab_keep_awake: "radio.tool.tab_keep_awake",
  page_shots: "radio.tool.page_shots",
  canvas_show: "radio.tool.canvas_show",
  canvas_answers: "radio.tool.canvas_answers",
};

/** The groups in their order, each with how its tools' names begin; a tool none of them names is
 * the last one's. */
const GROUPS: Array<{ id: string; name: Key; begins: string[] }> = [
  { id: "servers", name: "radio.group.servers", begins: ["server_", "run_command", "stop_command"] },
  { id: "board", name: "assistant.group.board", begins: ["board_"] },
  { id: "tabs", name: "assistant.group.tabs", begins: ["tab_"] },
  { id: "laps", name: "assistant.group.laps", begins: ["lap_"] },
  { id: "clickup", name: "clickup.name", begins: ["clickup_"] },
  { id: "gchat", name: "gchat.nav", begins: ["gchat_"] },
  { id: "pages", name: "radio.group.pages", begins: ["canvas_", "page_"] },
  { id: "team", name: "radio.group.team", begins: [] },
];

/** `stacked`: in Settings › Agents' part, under its own name there: no margin of its own. */
const props = withDefaults(defineProps<{ agent?: Agent; stacked?: boolean }>(), { agent: "claude", stacked: false });


const radio = computed(() => snapshot.value?.settings.radio);
const on = computed(() => partOf(props.agent).radioOn(snapshot.value?.settings));
const mine = computed(() => asked.value[props.agent]);
/** A tool's switch as it is stored. */
const allowed = (name: string): boolean => !!radio.value?.tools[name];
const groups = computed(() => {
  const of = (name: string): string => GROUPS.find((group) => group.begins.some((begin) => name.startsWith(begin)))?.id ?? "team";
  return GROUPS.map((group) => {
    const own = tools.value.filter((tool) => of(tool.name) === group.id);
    return { ...group, tools: own, on: own.filter((tool) => allowed(tool.name)).length };
  }).filter((group) => group.tools.length);
});
const opened = ref<ReadonlySet<string>>(new Set());

function toggle(id: string): void {
  const next = new Set(opened.value);
  if (!next.delete(id)) next.add(id);
  opened.value = next;
}
/** Being turned on or off: Claude Code's CLI is at work. */
const busy = ref(false);
const error = ref("");

// Asked for as the section is made, not when it comes into view: the rows are there by then.
if (!tools.value.length) {
  void api.radioTools().then(
    (listed) => listed && (tools.value = listed),
    () => undefined,
  );
}

const badge = computed(() => {
  if (!on.value) return t("radio.off");
  return mine.value?.status === "on" ? t("radio.onSessions", { count: mine.value.sessions }) : t("radio.on");
});

function ask(): Promise<void> {
  const agent = props.agent;
  flying[agent] ??= (async () => {
    const before = turns[agent];
    try {
      const state = await partOf(agent).calls.radioState();
      // A turn on or off meanwhile knows better.
      if (before === turns[agent]) asked.value[agent] = state;
    } catch {
      // Kept as it was: the snapshot still says on or off.
    }
  })().finally(() => (flying[agent] = null));
  return flying[agent];
}

async function turn(next: boolean): Promise<void> {
  if (busy.value) return;
  const agent = props.agent;
  busy.value = true;
  error.value = "";
  turns[agent]++;
  try {
    asked.value[agent] = await partOf(agent).calls.radioSet(next);
  } catch (reason) {
    error.value = String(reason);
  } finally {
    turns[agent]++;
    busy.value = false;
  }
  if (!error.value) return;
  // How it stands now is asked, once an ask from before the turn is out of the way.
  await flying[agent];
  void ask();
}

async function setTool(name: string, event: Event): Promise<void> {
  const box = event.target as HTMLInputElement;
  try {
    await api.radioTool(name, box.checked);
  } catch {
    // Not taken: the switch shows what is stored again.
    box.checked = allowed(name);
  }
}

/** "All" is on while every tool is: then it turns them all off, else all on. */
const allOn = computed(() => tools.value.length > 0 && tools.value.every((tool) => allowed(tool.name)));

async function setAll(event: Event): Promise<void> {
  const box = event.target as HTMLInputElement;
  try {
    await api.radioToolsAll(box.checked);
  } catch {
    box.checked = allOn.value;
  }
}

/* ---------- asked when it comes into view ---------- */

const root = ref<HTMLElement | null>(null);
let watcher: IntersectionObserver | null = null;

onMounted(() => {
  watcher = new IntersectionObserver((entries) => {
    if (!entries.some((entry) => entry.isIntersecting)) return;
    // Looked at anew: what went wrong the last time has been read.
    error.value = "";
    void ask();
  });
  if (root.value) watcher.observe(root.value);
});

onBeforeUnmount(() => watcher?.disconnect());
</script>

<template>
  <!-- A part of the Claude tab (as Agents, under its name: no margin of its own), its head a row
       as the canvas's: its name, what it is and how it stands on one line, what it does under
       them, and at the row's end the one thing to do. -->
  <div ref="root" :class="['radio', { section: !stacked }]" @change.stop>
    <div class="hook">
      <div class="hook-text">
        <span class="hook-title wraps">
          {{ t("radio.title") }}
          <span class="kind">{{ t(agentKey("radio.kind", agent)) }}</span>
          <span :class="['badge', { on }]">{{ badge }}</span>
        </span>
        <small>{{ t(agentKey("radio.hint", agent)) }}</small>
      </div>
      <!-- Off, turning it on is the thing to do: lit. -->
      <button type="button" data-h="btn" :data-primary="on ? undefined : ''" class="control" :disabled="busy" :aria-busy="busy" @click="turn(!on)">
        <!-- Both labels keep their room, one over the other: the button is one width on or off,
             and under its spinner. -->
        <span :class="['labels', { hidden: busy }]">
          <span :class="{ away: on }" :aria-hidden="on">{{ t("radio.turnOn") }}</span>
          <span :class="{ away: !on }" :aria-hidden="!on">{{ t("radio.turnOff") }}</span>
        </span>
        <Spinner v-if="busy" class="over" :size="12" />
      </button>
    </div>
    <!-- One line at most: what just went wrong, else what stands in the way. -->
    <p v-if="error" class="error" role="alert">{{ error }}</p>
    <p v-else-if="mine?.missing" class="note">{{ t(agentKey("radio.missing", agent)) }}</p>

    <div v-if="tools.length" class="tools" role="group" :aria-labelledby="`radio-tools-${agent}`">
      <div class="tools-head">
        <div class="tools-title">
          <span :id="`radio-tools-${agent}`">{{ t(agentKey("radio.tools", agent)) }}</span>
          <small>{{ t("radio.scope") }}</small>
        </div>
        <!-- Every tool's switch at once, standing over theirs. -->
        <label data-h="row" class="all">
          <span>{{ t("radio.all") }}</span>
          <input type="checkbox" role="switch" data-h="switch" :checked="allOn" @change="setAll" />
        </label>
      </div>
      <div v-for="group in groups" :key="group.id" class="tool-group">
        <button type="button" data-h="row" class="group-row" :aria-expanded="opened.has(group.id)" @click="toggle(group.id)">
          <Icon name="chevron" :size="11" class="group-turn" />
          <span class="group-name">{{ t(group.name) }}</span>
          <span class="group-count">{{ t("radio.count", { on: group.on, total: group.tools.length }) }}</span>
        </button>
        <!-- The whole row is the switch's: its name, what it does, whether it reads or acts. -->
        <Collapse :show="opened.has(group.id)">
          <div class="rows group-tools" role="group" :aria-label="t(group.name)">
            <label v-for="tool in group.tools" :key="tool.name" data-h="row" :class="['tool', { off: !allowed(tool.name) }]">
              <span class="tool-name">{{ tool.name }}</span>
              <span class="tool-text">{{ TEXT[tool.name] ? t(TEXT[tool.name]) : "" }}</span>
              <span :class="['tool-kind', { acts: tool.acts }]">{{ t(tool.acts ? "radio.acts" : "radio.reads") }}</span>
              <input type="checkbox" role="switch" data-h="switch" :checked="allowed(tool.name)" @change="setTool(tool.name, $event)" />
            </label>
          </div>
        </Collapse>
      </div>
    </div>
  </div>
</template>

<style scoped src="./settings.css"></style>
<style scoped>
.radio {
  display: flex;
  flex-direction: column;
  font-size: 13px;
}

/* The canvas's radio-h: a little closer to its name above than a row. */
.radio > .hook {
  padding: 10px 0 2px;
  gap: 16px;
}

.hook-title {
  column-gap: 12px;
}

/* What the radio is to the agent, beside its name. */
.kind {
  font-family: var(--mono, var(--font-mono));
  font-size: 11px;
  color: var(--faint);
  white-space: nowrap;
}

.radio > .hook .control {
  white-space: nowrap;
}

.labels {
  display: grid;
}

.labels > span {
  grid-area: 1 / 1;
}

.away {
  visibility: hidden;
}

.note,
.radio > .error {
  margin: 6px 0 0;
  font-size: 12.5px;
  overflow-wrap: anywhere;
}

.tools {
  margin-top: 14px;
  display: flex;
  flex-direction: column;
}

/* What the list is and, under it, how far it reaches; at its end, every switch at once. */
.tools-head {
  display: flex;
  align-items: center;
  gap: 14px;
  padding: 4px 0 8px;
}

.tools-title {
  display: flex;
  flex-direction: column;
  flex: 1;
  min-width: 0;
  gap: 4px;
  font-size: 13px;
  color: var(--ink);
}

.tools-title small {
  font-size: 11.5px;
  color: var(--muted);
}

/* Its word in the reads-or-acts column, its switch in the switches' column. */
.all {
  display: flex;
  align-items: center;
  flex-shrink: 0;
  gap: 14px;
  margin-right: -12px;
  padding: 5px 12px;
  font-family: var(--mono, var(--font-mono));
  font-size: 10.5px;
  color: var(--muted);
  white-space: nowrap;
}

/* A group of tools: its name and how many are on, opening onto them. Its box reaches as far out as
   the rows in it, which the opening would cut otherwise. */
.tool-group {
  margin: 0 -12px;
}

.group-row {
  width: 100%;
  min-height: 38px;
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 5px 12px;
  font: inherit;
  font-size: 13px;
  color: var(--ink);
  text-align: left;
}

.group-turn {
  flex-shrink: 0;
  color: var(--muted);
  transition: transform 0.2s cubic-bezier(0.2, 0, 0, 1);
}

.group-row[aria-expanded="true"] .group-turn {
  transform: rotate(90deg);
}

.group-name {
  flex: 1 1 auto;
  min-width: 0;
}

.group-count {
  flex-shrink: 0;
  font-family: var(--mono, var(--font-mono));
  font-size: 11px;
  color: var(--muted);
}

/* Under their group's name, past its chevron. */
.group-tools {
  padding: 0 0 8px 21px;
}

/* A tool a line: its name, what it does, whether it reads or acts, its switch. */
.tool {
  display: grid;
  grid-template-columns: 128px minmax(0, 1fr) auto 36px;
  align-items: center;
  gap: 14px;
  min-height: 36px;
  padding: 5px 12px;
}

.tool > input {
  justify-self: end;
}

.tool-name {
  font-family: var(--mono, var(--font-mono));
  font-size: 11.5px;
  color: var(--ink);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.tool-text {
  font-size: 12px;
  line-height: 1.4;
  color: var(--soft);
}

.tool.off .tool-text {
  color: var(--muted);
}

/* Reads or acts, in words: acting a shade brighter. */
.tool-kind {
  font-family: var(--mono, var(--font-mono));
  font-size: 10.5px;
  color: var(--faint);
  text-align: right;
  white-space: nowrap;
}

.tool-kind.acts {
  color: var(--muted);
}
</style>
