<script setup lang="ts">
import { computed } from "vue";

import Icon from "../../components/Icon.vue";
import Spinner from "../../components/Spinner.vue";
import type { TaskEntry } from "../../lib/chat/store";
import { clock, doing, duration, taskTag, taskTitle, titleMono, trace } from "../../lib/chat/tasks";
import { compactNumber } from "../../lib/chat/tools";
import { t } from "../../lib/i18n";

/**
 * A row of the card's Görevler list (Y4, the user's pick of 8 Dec): its state, its name and tag,
 * how long it ran; at work, a second line with what it is at; under them its trace on the turn's
 * time (`span`). A child of another task stands indented under it, a hairline joining them.
 */
const props = defineProps<{
  task: TaskEntry;
  tasks: TaskEntry[];
  path: string;
  now: number;
  span: { from: number; to: number } | null;
  on: boolean;
  child: boolean;
  more: boolean;
}>();
const emit = defineEmits<{ pick: [] }>();

const running = computed(() => props.task.state === "running");
const title = computed(() => taskTitle(props.task));
const tag = computed(() => taskTag(props.task));
const now = computed(() => doing(props.task, props.tasks, props.path));

/** At work, the clock; over, how long it took, else what it cost (the watch tells both). */
const meta = computed(() => {
  const { started, ended, state, tokens } = props.task;
  if (state === "failed") return t("chat.task.failed");
  if (state === "stopped") return t("chat.task.stopped");
  if (running.value) return started ? clock(props.now - started) : "";
  if (started && ended) return duration(ended - started);
  return tokens ? t("chat.task.tokens", { count: compactNumber(tokens) }) : "";
});

const line = computed(() => (props.span ? trace(props.task, props.span, props.now) : null));
</script>

<template>
  <button type="button" data-h="row" :class="['task-line', { on, child, more, running }]" :aria-pressed="on" @click="emit('pick')">
    <span :class="['st', task.state, task.kind]">
      <Spinner v-if="running" :size="10" />
      <Icon v-else-if="task.state === 'done'" name="check" :size="12" />
      <Icon v-else-if="task.state === 'failed'" name="close" :size="12" />
      <Icon v-else name="stop" :size="10" />
    </span>
    <span class="top">
      <span :class="['name', { mono: titleMono(task) }]">{{ title }}</span>
      <span v-if="tag" class="tag">{{ tag }}</span>
    </span>
    <span :class="['meta', { bad: task.state === 'failed' }]">{{ meta }}</span>
    <span v-if="now" class="now">
      <span class="verb">{{ now.verb }}</span><span v-if="now.arg" :class="['arg', { mono: now.mono }]">{{ now.arg }}</span>
    </span>
    <span v-if="line" class="trace" aria-hidden="true">
      <span :class="['bar', task.state, task.kind]" :style="{ left: `${line.left * 100}%`, width: `max(2px, ${line.width * 100}%)` }"></span>
    </span>
  </button>
</template>

<style scoped>
.task-line {
  position: relative;
  display: grid;
  grid-template-columns: 14px minmax(0, 1fr) auto;
  align-items: center;
  column-gap: 8px;
  width: 100%;
  min-width: 0;
  padding: 7px 12px 7px 10px;
  border: 0;
  border-bottom: 1px solid var(--line-soft);
  background: none;
  color: var(--text);
  font: inherit;
  text-align: left;
}

.task-line:hover {
  background: var(--bg-row-hover);
}

.task-line.on {
  background: var(--bg-selected);
}

.task-line:focus-visible {
  outline: 2px solid var(--focus-ring);
  outline-offset: -2px;
}

/* A child: indented, a hairline from its parent's state to its own. */
.task-line.child {
  padding-left: 32px;
}

.task-line.child::before,
.task-line.child.more::after {
  content: "";
  position: absolute;
  left: 16px;
  border-left: 1px solid var(--line);
}

.task-line.child::before {
  top: 0;
  height: 16px;
  width: 9px;
  border-bottom: 1px solid var(--line);
}

.task-line.child.more::after {
  top: 16px;
  bottom: 0;
}

.st {
  grid-row: 1;
  display: inline-flex;
  justify-content: center;
  align-items: center;
  height: 18px;
  color: var(--text-muted);
}

.st.running {
  color: var(--claude);
}

.st.running.codex {
  color: var(--codex);
}
.st.running.antigravity {
  color: var(--antigravity);
}

.st.running.shell,
.st.running.other {
  color: var(--text-muted);
}

.st.done {
  color: var(--run);
}

.st.failed {
  color: var(--crash-text);
}

.st.stopped {
  color: var(--text-faint);
}

.top {
  display: flex;
  align-items: center;
  gap: 7px;
  min-width: 0;
  height: 18px;
}

/* The name keeps its words longest: the tag gives way first. */
.name {
  flex: 0 1 auto;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 12.5px;
  color: var(--text-strong);
}

.name.mono,
.arg.mono {
  font-family: var(--font-mono);
}

.name.mono {
  font-size: 12px;
}

.tag {
  flex: 0 8 auto;
  min-width: 24px;
  max-width: 50%;
  overflow: hidden;
  text-overflow: ellipsis;
  padding: 0 5px;
  border: 1px solid var(--line);
  border-radius: 3px;
  font-family: var(--font-mono);
  font-size: 10px;
  line-height: 15px;
  color: var(--text-subtle);
  white-space: nowrap;
}

.meta {
  font-size: 11px;
  color: var(--text-subtle);
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
}

.meta.bad {
  color: var(--crash-text);
}

.now {
  grid-column: 2 / 4;
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
  margin-top: 1px;
  font-size: 11.5px;
  color: var(--text-subtle);
}

.verb {
  flex-shrink: 0;
}

.arg {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 11px;
  color: var(--text-muted);
}

/* Its trace on the turn's time: a dashed track, the time it ran on it. */
.trace {
  grid-column: 2 / 4;
  position: relative;
  height: 6px;
  margin-top: 5px;
}

.trace::before {
  content: "";
  position: absolute;
  left: 0;
  right: 0;
  top: 50%;
  border-top: 1px dashed var(--line);
}

.bar {
  position: absolute;
  top: 1px;
  height: 4px;
  background: var(--text-faint);
  opacity: 0.55;
}

.bar.running {
  background: linear-gradient(90deg, transparent, var(--claude));
  opacity: 1;
}

.bar.running.codex {
  background: linear-gradient(90deg, transparent, var(--codex));
}
.bar.running.antigravity {
  background: linear-gradient(90deg, transparent, var(--antigravity));
}

.bar.running.shell,
.bar.running.other {
  background: linear-gradient(90deg, transparent, var(--text-muted));
}

.bar.done {
  background: var(--run);
  opacity: 0.35;
}

.bar.failed {
  background: var(--crash-text);
  opacity: 0.45;
}

/* ---- the HUD kit (lib/hud: `h-gl` on the root): the row is the kit's, its light under the
   pointer; a tag's corners cut as the kit's are. */
:root.h-gl .task-line[data-h]:hover {
  background: transparent;
}

:root.h-gl .tag {
  border-radius: 0;
}
</style>
