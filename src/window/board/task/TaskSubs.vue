<script setup lang="ts">
import { computed, ref, watch } from "vue";

import Icon from "../../../components/Icon.vue";
import Spinner from "../../../components/Spinner.vue";
import { agentsOn } from "../../../lib/agents";
import { columnLabel } from "../../../lib/board";
import { clickup, dueText, failureText } from "../../../lib/clickup";
import { isDone, isLate, personName, taskApi, tickedStatus, type OpenTask, type SubTask, type TaskView } from "../../../lib/clickupTask";
import { t } from "../../../lib/i18n";
import { composing } from "../../../lib/platform";
import { board } from "../../../lib/store";
import TaskConfirm from "./TaskConfirm.vue";

/** The task's subtasks: each one's box, state, people and day, a click opening it in the same window.
 * One is added in the box under them, deleted from its row, and "To cards" makes cards of those
 * picked, on the board of the project the task was opened from (`path`). */
const props = defineProps<{ open: OpenTask; task: TaskView; path: string | null }>();
const emit = defineEmits<{ go: [id: string] }>();

const done = computed(() => props.task.subtasks.filter((sub) => isDone(sub.status)).length);
const me = computed(() => props.open.choices.value?.me);

/** Whose it is, in a word: the first one, and how many more. */
function who(sub: SubTask): string {
  const [first] = sub.people;
  if (!first) return t("clickup.task.nobody");
  return sub.people.length > 1 ? `${personName(first, me.value)} +${sub.people.length - 1}` : personName(first, me.value);
}

function cardOf(sub: SubTask): string {
  const card = board.value?.find((known) => known.id === sub.card);
  return card ? t(columnLabel(card.column, agentsOn.value)) : t("clickup.pick.onBoard");
}

/* ---------- done and back ---------- */

function setStatus(sub: SubTask, to: string, undoable: boolean): void {
  const kind = props.open.choices.value?.statuses.find((status) => status.name === to)?.kind ?? "custom";
  const was = sub.status.name;
  void props.open.run(() => taskApi.change(sub.id, { kind: "status", to }), {
    other: true,
    guess: (task) => ({ ...task, subtasks: task.subtasks.map((known) => (known.id === sub.id ? { ...known, status: { name: to, kind } } : known)) }),
  });
  if (undoable) props.open.offerUndo(t("clickup.task.undo.sub", { name: sub.name, status: to }), () => setStatus({ ...sub, status: { name: to, kind } }, was, false));
}

function tick(event: Event, sub: SubTask): void {
  const to = tickedStatus(props.open.choices.value?.statuses ?? [], !isDone(sub.status));
  if (to) setStatus(sub, to, true);
  // The box follows what the task says, never the click alone.
  else (event.target as HTMLInputElement).checked = isDone(sub.status);
}

/* ---------- added, deleted ---------- */

const adding = ref("");
const sending = ref(false);

async function add(event: KeyboardEvent): Promise<void> {
  const name = adding.value.trim();
  if (composing(event) || !name || sending.value) return;
  sending.value = true;
  const id = props.task.id;
  const failed = await props.open.run(() => taskApi.subtaskAdd(id, name));
  sending.value = false;
  if (!failed && adding.value.trim() === name) adding.value = "";
}

const asking = ref<SubTask | null>(null);

function remove(): void {
  const sub = asking.value;
  const id = props.task.id;
  asking.value = null;
  if (sub) void props.open.run(() => taskApi.subtaskDelete(id, sub.id), { guess: (task) => ({ ...task, subtasks: task.subtasks.filter((known) => known.id !== sub.id) }) });
}

/* ---------- made cards ---------- */

const picking = ref(false);
const picked = ref<Set<string>>(new Set());
const taking = ref(false);
const takeFailed = ref("");
const takeable = (sub: SubTask): boolean => !sub.card && !isDone(sub.status);
const canTake = computed(() => !!props.path && props.task.subtasks.some(takeable));

function startPicking(): void {
  picked.value = new Set(props.task.subtasks.filter(takeable).map((sub) => sub.id));
  takeFailed.value = "";
  asking.value = null;
  picking.value = true;
}

function togglePick(sub: SubTask): void {
  if (!takeable(sub)) return;
  const next = new Set(picked.value);
  if (!next.delete(sub.id)) next.add(sub.id);
  picked.value = next;
}

async function take(): Promise<void> {
  if (!props.path || !picked.value.size || taking.value) return;
  taking.value = true;
  takeFailed.value = "";
  try {
    await clickup.take(props.path, [...picked.value]);
    picking.value = false;
    await props.open.read();
  } catch (reason) {
    takeFailed.value = failureText(reason);
  } finally {
    taking.value = false;
  }
}

watch(
  () => props.task.id,
  () => {
    picking.value = false;
    asking.value = null;
    adding.value = "";
  },
);

function press(sub: SubTask): void {
  if (picking.value) togglePick(sub);
  else emit("go", sub.id);
}

function onKey(event: KeyboardEvent, sub: SubTask): void {
  if (event.target !== event.currentTarget) return;
  if (event.key === "Enter" || (picking.value && event.key === " ")) {
    event.preventDefault();
    press(sub);
  } else if (event.key === "ArrowDown" || event.key === "ArrowUp") {
    event.preventDefault();
    const row = event.currentTarget as HTMLElement;
    ((event.key === "ArrowDown" ? row.nextElementSibling : row.previousElementSibling) as HTMLElement | null)?.focus();
  }
}
</script>

<template>
  <section v-if="task.nests || task.subtasks.length" class="part">
    <div class="lab">
      <span>{{ t("clickup.task.subs") }}</span
      ><em v-if="task.subtasks.length">{{ done }}/{{ task.subtasks.length }}</em
      ><i />
      <button v-if="canTake && !picking" type="button" data-h="btn" class="t small" @click="startPicking">{{ t("clickup.task.toCards") }}</button>
    </div>
    <div v-if="task.subtasks.length" data-h="list" class="list">
      <div v-for="sub in task.subtasks" :key="sub.id" data-h="row" class="row sub" :data-sel="(picking && picked.has(sub.id)) || asking?.id === sub.id ? '1' : undefined" tabindex="0" @click="press(sub)" @keydown="onKey($event, sub)">
        <input v-if="picking" type="checkbox" data-h="check" tabindex="-1" :checked="picked.has(sub.id)" :disabled="!takeable(sub)" :aria-label="sub.name" @click.stop="togglePick(sub)" />
        <input v-else type="checkbox" data-h="check" :checked="isDone(sub.status)" :disabled="!open.choices.value" :aria-label="sub.name" @click.stop @change="tick($event, sub)" />
        <span :class="['name', { done: isDone(sub.status) }]" :title="sub.name">{{ sub.name }}</span>
        <span v-if="sub.card" class="meta card"><Icon name="board" :size="11" />{{ cardOf(sub) }}</span>
        <span class="meta st" :title="sub.status.name">{{ sub.status.name }}</span>
        <span class="meta wh" :title="sub.people.map((person) => personName(person, me)).join(', ')">{{ who(sub) }}</span>
        <span class="end">
          <span :class="['meta', 'du', { warm: isLate(sub.due) && !isDone(sub.status) }]">{{ sub.due ? dueText(sub.due) : "" }}</span>
          <button v-if="!picking" type="button" data-h="btn" data-quiet class="mini del" :aria-label="t('clickup.task.subDelete')" :title="t('clickup.task.subDelete')" @click.stop="asking = sub"><Icon name="trash" :size="12" /></button>
        </span>
        <Icon name="chevron" :size="11" class="go" />
      </div>
    </div>

    <TaskConfirm v-if="asking" :key="asking.id" :text="t('clickup.task.subAsk', { name: asking.name })" @yes="remove" @no="asking = null" />
    <template v-else-if="picking">
      <div class="acts">
        <span class="grow hint">{{ t("clickup.task.toCardsHint") }}</span>
        <button type="button" data-h="btn" class="t" @click="picking = false">{{ t("common.cancel") }}</button>
        <button type="button" data-h="btn" data-primary class="t" :disabled="!picked.size || taking" @click="take"><Spinner v-if="taking" :size="11" />{{ t("clickup.task.toCardsGo", { count: picked.size }) }}</button>
      </div>
      <p v-if="takeFailed" class="failed" role="alert">{{ takeFailed }}</p>
    </template>
    <label v-else-if="task.nests" data-h="field" class="add">
      <Spinner v-if="sending" :size="12" /><Icon v-else name="plus" :size="12" />
      <input v-model="adding" :placeholder="t('clickup.task.subAdd')" :aria-label="t('clickup.task.subAdd')" :readonly="sending" spellcheck="false" autocomplete="off" @keydown.enter.prevent="add" />
    </label>
  </section>
</template>

<style scoped src="../reset.css"></style>
<style scoped src="./task.css"></style>
<style scoped>
.card {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  color: var(--claude-text);
}

.st,
.wh {
  width: 84px;
  overflow: hidden;
  text-overflow: ellipsis;
}

/* The day, and in its place the row's bin while the row is under the pointer or the keyboard. */
.end {
  position: relative;
  width: 52px;
  height: 24px;
  display: flex;
  align-items: center;
  justify-content: flex-end;
}

.du.warm {
  color: var(--warn-text);
}

.del {
  position: absolute;
  right: 0;
  opacity: 0;
}

.sub:hover .del,
.sub:focus-within .del {
  opacity: 1;
}

.sub:hover .end:has(.del) .du,
.sub:focus-within .end:has(.del) .du {
  visibility: hidden;
}

/* A narrow window keeps the names: the status and the person go, the rest of the row stays. */
@media (max-width: 1100px) {
  .st,
  .wh {
    display: none;
  }
}

.go {
  flex-shrink: 0;
  color: var(--text-faint);
}

.failed {
  margin: 0;
  font-size: 12.5px;
  color: var(--warn-text);
}
</style>
