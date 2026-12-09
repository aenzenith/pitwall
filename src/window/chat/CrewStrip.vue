<script setup lang="ts">
import { computed, onBeforeUnmount, reactive, watch } from "vue";

import Icon from "../../components/Icon.vue";
import Spinner from "../../components/Spinner.vue";
import type { TaskEntry } from "../../lib/chat/store";
import { clock, doing, placed, taskTag, taskTitle, titleMono } from "../../lib/chat/tasks";
import { t } from "../../lib/i18n";

/**
 * The strip over the status line (Y4, the user's pick of 8 Dec): every task at work, a row each,
 * what it is and what it is at, while the card is shut. One that ends stays a moment with its
 * end (`LINGER`), then leaves; the strip goes with the last one. A click opens the card's Görevler
 * on that task.
 */
const props = defineProps<{ tasks: TaskEntry[]; path: string; now: number }>();
const emit = defineEmits<{ pick: [key: string] }>();

const MOST = 4;
const LINGER = 3000;

/** The tasks that just ended, until their moment is over. */
const leaving = reactive(new Map<string, ReturnType<typeof setTimeout>>());
watch(
  () => props.tasks.filter((task) => task.state === "running").map((task) => task.key),
  (now, was) => {
    for (const key of was ?? []) {
      if (now.includes(key) || leaving.has(key)) continue;
      const task = props.tasks.find((each) => each.key === key);
      if (!task || task.history) continue;
      leaving.set(
        key,
        setTimeout(() => leaving.delete(key), LINGER),
      );
    }
    for (const key of now) {
      const timer = leaving.get(key);
      if (timer !== undefined) {
        clearTimeout(timer);
        leaving.delete(key);
      }
    }
  },
);
onBeforeUnmount(() => {
  for (const timer of leaving.values()) clearTimeout(timer);
});

const rows = computed(() => placed(props.tasks.filter((task) => task.state === "running" || leaving.has(task.key))));
const shown = computed(() =>
  rows.value.slice(0, MOST).map((row) => {
    const now = doing(row.task, props.tasks, props.path);
    // Nothing to tell of what it is at (a shell, a Codex job): its name takes that room as well.
    return { ...row, title: taskTitle(row.task), tag: taskTag(row.task), mono: titleMono(row.task), doing: now, whole: row.task.state === "running" && !now };
  }),
);
const more = computed(() => rows.value.slice(MOST).filter((row) => row.task.state === "running").length);

function time(task: TaskEntry): string {
  if (!task.started) return "";
  return clock((task.state === "running" ? props.now : (task.ended ?? props.now)) - task.started);
}

function ended(task: TaskEntry): string {
  if (task.state === "failed") return t("chat.task.failed");
  if (task.state === "stopped") return t("chat.task.stopped");
  return t("chat.task.done");
}
</script>

<template>
  <div v-if="rows.length" class="crew" data-h="pane" data-plain data-cut="6 6 6 6" role="group" :aria-label="t('chat.task.crew')">
    <button
      v-for="row in shown"
      :key="row.task.key"
      type="button"
      data-h="row"
      :class="['crew-line', row.task.state, { child: row.child, whole: row.whole }]"
      @click="emit('pick', row.task.key)"
    >
      <span :class="['st', row.task.state, row.task.kind]">
        <Spinner v-if="row.task.state === 'running'" :size="10" />
        <Icon v-else-if="row.task.state === 'done'" name="check" :size="12" />
        <Icon v-else-if="row.task.state === 'failed'" name="close" :size="12" />
        <Icon v-else name="stop" :size="10" />
      </span>
      <span class="who">
        <span :class="['name', { mono: row.mono }]">{{ row.title }}</span>
        <span v-if="row.tag" class="tag">{{ row.tag }}</span>
      </span>
      <span v-if="!row.whole" class="doing">
        <template v-if="row.task.state !== 'running'"
          ><span :class="['end', row.task.state]">{{ ended(row.task) }}</span></template
        >
        <template v-else-if="row.doing"
          ><span class="verb">{{ row.doing.verb }}</span><span v-if="row.doing.arg" :class="['arg', { mono: row.doing.mono }]">{{ row.doing.arg }}</span></template
        >
      </span>
      <span class="time">{{ time(row.task) }}</span>
    </button>
    <div v-if="more" class="more">{{ t("chat.task.more", { count: more }) }}</div>
  </div>
</template>

<style scoped>
.crew {
  display: flex;
  flex-direction: column;
  padding: 2px 0;
  border: 1px solid var(--line-strong);
  border-radius: 8px;
  background: var(--bg-panel);
  container-type: inline-size;
}

.crew-line {
  position: relative;
  display: grid;
  grid-template-columns: 14px minmax(0, 1.4fr) minmax(0, 1fr) auto;
  align-items: center;
  column-gap: 9px;
  width: 100%;
  height: 28px;
  padding: 0 12px 0 10px;
  border: 0;
  background: none;
  color: var(--text);
  font: inherit;
  font-size: 12.5px;
  text-align: left;
}

.crew-line + .crew-line {
  border-top: 1px solid var(--line-soft);
}

.crew-line:hover {
  background: var(--bg-row-hover);
}

.crew-line:focus-visible {
  outline: 2px solid var(--focus-ring);
  outline-offset: -2px;
}

.st {
  display: inline-flex;
  justify-content: center;
  color: var(--text-muted);
}

.st.running {
  color: var(--claude);
}

.st.running.codex {
  color: var(--codex);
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

.who {
  display: flex;
  align-items: center;
  gap: 7px;
  min-width: 0;
}

.whole .who {
  grid-column: 2 / 4;
}

.child .who {
  position: relative;
  padding-left: 16px;
}

.child .who::before {
  content: "";
  position: absolute;
  left: 3px;
  top: -9px;
  width: 8px;
  height: 13px;
  border-left: 1px solid var(--line);
  border-bottom: 1px solid var(--line);
}

/* The name keeps its words longest: the tag gives way first. */
.name {
  flex: 0 1 auto;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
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
  max-width: 45%;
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

.doing {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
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

.end.done {
  color: var(--run-text);
}

.end.failed {
  color: var(--crash-text);
}

.time {
  font-size: 11px;
  color: var(--text-subtle);
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
}

.more {
  height: 24px;
  padding: 0 12px 0 33px;
  border-top: 1px solid var(--line-soft);
  font-size: 11.5px;
  line-height: 24px;
  color: var(--text-faint);
}

/* A narrow chat: who and how long; what it is at waits for the card. */
@container (max-width: 460px) {
  .crew-line {
    grid-template-columns: 14px minmax(0, 1fr) auto;
  }

  .doing {
    display: none;
  }

  .whole .who {
    grid-column: auto;
  }
}

/* ---- the HUD kit (lib/hud: `h-gl` on the root): the strip is the kit's pane, its rows the kit's,
   lit under the pointer by the kit. */
:root.h-gl .crew[data-h] {
  border-color: transparent;
  border-radius: 0;
  background: transparent;
}

:root.h-gl .crew-line[data-h]:hover {
  background: transparent;
}

:root.h-gl .tag {
  border-radius: 0;
}
</style>
