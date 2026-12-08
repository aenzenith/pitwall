<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from "vue";

import type { ChatUi, TaskEntry } from "../../lib/chat/store";
import { axis, grouped, timeSpan } from "../../lib/chat/tasks";
import { t } from "../../lib/i18n";
import TaskLine from "./TaskLine.vue";
import TaskWatch from "./TaskWatch.vue";

/**
 * The card's Görevler (Y4, the user's pick of 8 Dec): on the left what is at work and what is over,
 * each task with what it started under it and its trace on the turn's time; on the right the task
 * picked (`ui.task`), else the first one at work, else the last one over. A narrow card shows one
 * of the two: the list, or the task picked with a way back to it.
 */
const props = defineProps<{ id: number; path: string; ui: ChatUi; tasks: TaskEntry[]; now: number }>();
const emit = defineEmits<{ long: [title: string, text: string] }>();

const NARROW = 560;
const root = ref<HTMLElement | null>(null);
const narrow = ref(false);
const sizer = new ResizeObserver(() => {
  const width = root.value?.offsetWidth ?? 0;
  if (width) narrow.value = width < NARROW;
});
onMounted(() => {
  if (root.value) sizer.observe(root.value);
});
onBeforeUnmount(() => sizer.disconnect());

const groups = computed(() => grouped(props.tasks));
const live = computed(() => props.tasks.some((task) => task.state === "running"));
const span = computed(() => timeSpan(props.tasks, props.now));
const marks = computed(() => (span.value ? axis(span.value, live.value) : null));

const picked = computed(() => props.tasks.find((task) => task.key === props.ui.task) ?? null);
const watched = computed<TaskEntry | null>(() => {
  if (picked.value) return picked.value;
  if (narrow.value) return null;
  return groups.value.running[0]?.task ?? groups.value.over[groups.value.over.length - 1]?.task ?? null;
});
const listShown = computed(() => !narrow.value || !picked.value);

function pick(task: TaskEntry): void {
  props.ui.task = task.key;
}
</script>

<template>
  <div ref="root" :class="['tasks-pane', { narrow, split: !narrow && !!watched }]">
    <div v-if="listShown" class="list">
      <div v-if="marks" class="axis" aria-hidden="true">
        <span v-for="(mark, i) in marks" :key="i">{{ mark }}</span>
      </div>
      <template v-if="groups.running.length">
        <div class="group">
          {{ t("chat.side.groupRunning") }}<span class="n">{{ groups.running.length }}</span>
        </div>
        <TaskLine
          v-for="row in groups.running"
          :key="row.task.key"
          :task="row.task"
          :tasks="tasks"
          :path="path"
          :now="now"
          :span="span"
          :on="!narrow && watched?.key === row.task.key"
          :child="row.child"
          :more="row.more"
          @pick="pick(row.task)"
        />
      </template>
      <template v-if="groups.over.length">
        <div class="group">
          {{ t("chat.side.groupOver") }}<span class="n">{{ groups.over.length }}</span>
        </div>
        <TaskLine
          v-for="row in groups.over"
          :key="row.task.key"
          :task="row.task"
          :tasks="tasks"
          :path="path"
          :now="now"
          :span="span"
          :on="!narrow && watched?.key === row.task.key"
          :child="row.child"
          :more="row.more"
          @pick="pick(row.task)"
        />
      </template>
    </div>
    <TaskWatch
      v-if="watched && (!narrow || picked)"
      :id="id"
      class="watch"
      :path="path"
      :task="watched"
      :now="now"
      :back="narrow"
      @back="ui.task = null"
      @long="(title, text) => emit('long', title, text)"
    />
  </div>
</template>

<style scoped>
.tasks-pane.split {
  display: grid;
  grid-template-columns: minmax(0, 1fr) minmax(0, 1.05fr);
  align-items: start;
}

.list {
  min-width: 0;
}

/* Beside a long list, the watched task stays in sight as the card scrolls. */
.split .watch {
  position: sticky;
  top: 0;
  border-left: 1px solid var(--line);
}

.axis {
  display: flex;
  justify-content: space-between;
  height: 22px;
  align-items: center;
  padding: 0 12px 0 32px;
  border-bottom: 1px solid var(--line-soft);
  font-family: var(--font-mono);
  font-size: 10px;
  color: var(--text-faint);
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
}

.group {
  display: flex;
  align-items: center;
  gap: 8px;
  height: 26px;
  padding: 0 12px;
  border-bottom: 1px solid var(--line-soft);
  font-family: var(--font-mono);
  font-size: 10px;
  letter-spacing: 0.12em;
  text-transform: uppercase;
  color: var(--text-faint);
}

.group .n {
  letter-spacing: 0;
  color: var(--text-subtle);
  font-variant-numeric: tabular-nums;
}

:lang(ja) .group,
:lang(zh) .group {
  letter-spacing: 0;
}
</style>
