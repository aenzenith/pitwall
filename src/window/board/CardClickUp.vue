<script setup lang="ts">
import { computed, inject, onBeforeUnmount, ref, watch } from "vue";

import Icon from "../../components/Icon.vue";
import Markdown from "../../components/Markdown.vue";
import Spinner from "../../components/Spinner.vue";
import { clickup, clickupReady, dueText, failureText, openingFailed, priorityKey, type TaskDetails, type TaskRow } from "../../lib/clickup";
import { isLate, taskAsked } from "../../lib/clickupTask";
import { ago } from "../../lib/format";
import { t } from "../../lib/i18n";
import { snapshot } from "../../lib/store";
import type { CardClickUp, ClickUpOpening } from "../../lib/types";
import ClickUpMark from "../settings/ClickUpMark.vue";
import { BOARD_ACTIONS } from "./context";

/**
 * A board card's ClickUp task in its details (lib/clickup): the task, its list, its status, due date
 * and priority, why its last write didn't go through ("Try again"), the images it didn't take, how
 * much of its subtasks and checklists is done and its last comment (read as the row shows, held here
 * alone), and the ways into it: the task's own window (board/task/TaskWindow), or ClickUp. When its
 * words changed since the card took them, they show first, to take or to leave. A task being opened
 * from the card shows where it stands instead: on its way, sent without a clear answer ("Listeye
 * bak", which binds the card to the task it finds or lists those that may be it), or not there
 * ("Tekrar dene"). A card bound to none, on the board, offers to open one (`offer`). Shown by both
 * of the board's details, the card's own (CardDetail) and its session's (sessions/SessionDetail).
 */
const props = defineProps<{ card: string; bond?: CardClickUp | null; opening?: ClickUpOpening | null; offer?: boolean }>();

/** The board's actions, on the Board page; the Sessions page has none. */
const actions = inject(BOARD_ACTIONS, null);

const failed = computed(() => (props.bond?.failed ? t("clickup.writeFailed", { status: props.bond.failed.status, why: failureText({ kind: props.bond.failed.why }) }) : ""));
const priority = computed(() => priorityKey(props.bond?.priority));
const late = computed(() => isLate(props.bond?.due));

/* ---------- what the task holds, read as it shows ---------- */

const details = ref<TaskDetails | null>(null);
let asked = 0;

function readDetails(): void {
  if (!props.bond || !clickupReady(snapshot.value)) return;
  const mine = ++asked;
  clickup.details(props.card).then(
    (read) => mine === asked && (details.value = read),
    () => undefined,
  );
}

// By value: a board that changed elsewhere hands a new bond, and asks for nothing again.
watch(
  [() => props.card, () => props.bond?.id],
  () => {
    details.value = null;
    readDetails();
  },
  { immediate: true },
);
// The task's window closed: what was changed in it shows.
watch(taskAsked, (now, before) => !now && before && readDetails());
onBeforeUnmount(() => (asked += 1));

function openWindow(write = false): void {
  if (props.bond) taskAsked.value = { task: props.bond.id, card: props.card, write };
}

/** A count of what is done: "2 / 5". */
const progress = computed(() => {
  const read = details.value;
  if (!read) return [];
  return [...(read.subtasks.of ? [{ ...read.subtasks, name: t("clickup.task.subs") }] : []), ...read.checklists.filter((list) => list.of)].slice(0, 4);
});

/** The task's words changed: the card takes them, or keeps its own (and isn't told of these again). */
function takeWords(): void {
  void act(async () => {
    await clickup.takeWords(props.card);
    if (details.value) details.value = { ...details.value, changed: null };
  });
}

function keepWords(): void {
  const print = details.value?.changed?.print;
  if (!print) return;
  void act(async () => {
    await clickup.keepWords(props.card, print);
    if (details.value) details.value = { ...details.value, changed: null };
  });
}

/* ---------- a task being opened ---------- */

const working = ref(false);
const several = ref<TaskRow[]>([]);
/** "Listeye bak" read only part of the list, and found nothing in it. */
const partial = ref(false);
const actError = ref("");

watch(
  [() => props.card, () => props.opening?.state, () => props.opening?.at],
  () => {
    several.value = [];
    partial.value = false;
    actError.value = "";
  },
);

async function act(run: () => Promise<unknown>): Promise<void> {
  if (working.value) return;
  working.value = true;
  actError.value = "";
  try {
    await run();
  } catch (reason) {
    actError.value = failureText(reason);
  } finally {
    working.value = false;
  }
}

/** The tasks found are this card's and this sending's alone: an answer that comes once the
 * details show another card (or another try) is let go. */
function check(): void {
  const card = props.card;
  const at = props.opening?.at;
  void act(async () => {
    const found = await clickup.check(card);
    if (props.card !== card || props.opening?.at !== at) return;
    several.value = found.tasks;
    partial.value = !found.bound && !found.whole && !found.tasks.length;
  });
}

function bindTo(task: TaskRow): void {
  void act(() => clickup.checkPick(props.card, task.id));
}

function attach(): void {
  void act(() => clickup.attach(props.card));
}
</script>

<template>
  <section class="block" :aria-label="t('clickup.name')">
    <div class="section-label" lang="en">{{ t("clickup.name") }}</div>

    <!-- Bound: the task as last read or written. -->
    <template v-if="bond">
      <div v-if="details?.changed" class="cu-changed" data-h="card" data-cut="6">
        <b>{{ t("clickup.changed.title") }}</b>
        <span class="cu-new">{{ details.changed.name }}</span>
        <Markdown v-if="details.changed.text.trim()" class="cu-text" :text="details.changed.text" />
        <div class="cu-acts">
          <button type="button" class="text-button" data-h="btn" data-primary :disabled="working" @click="takeWords">{{ t("clickup.changed.take") }}</button>
          <button type="button" class="text-button" data-h="btn" :disabled="working" @click="keepWords">{{ t("clickup.changed.keep") }}</button>
        </div>
      </div>
      <div class="cu-grid">
        <span class="cu-k">{{ t("clickup.task") }}</span><span class="cu-v mono">CU-{{ bond.id }}</span>
        <span v-if="bond.listName" class="cu-k">{{ t("clickup.list") }}</span><span v-if="bond.listName" class="cu-v">{{ bond.listName }}</span>
        <span v-if="bond.status" class="cu-k">{{ t("clickup.status") }}</span><span v-if="bond.status" class="cu-v">{{ bond.status }}</span>
        <span v-if="bond.due" class="cu-k">{{ t("clickup.due") }}</span><span v-if="bond.due" :class="['cu-v', { warm: late }]">{{ dueText(bond.due) }}</span>
        <span v-if="priority" class="cu-k">{{ t("clickup.priority") }}</span
        ><span v-if="priority" class="cu-v"><Icon name="flag" :size="11" :class="['flag', { warm: (bond.priority ?? 9) <= 2 }]" /> {{ t(priority) }}</span>
        <template v-for="(part, at) in progress" :key="at"
          ><span class="cu-k" :title="part.name">{{ part.name }}</span
          ><span class="cu-v">{{ t("clickup.progress", { done: part.done, of: part.of }) }}</span></template
        >
      </div>
      <p v-if="failed" class="cu-err">{{ failed }}</p>
      <p v-if="bond.attachLeft?.length" class="cu-err">{{ t("clickup.attachLeft", { count: bond.attachLeft.length }) }}</p>

      <div v-if="details?.last" class="cu-c">
        <span class="cu-who">{{ details.last.who || t("clickup.someone") }}<span v-if="details.last.at" class="cu-dim"> · {{ ago(details.last.at, Date.now()) }}</span></span>
        <span class="cu-said">{{ details.last.text }}</span>
      </div>

      <p v-if="actError" class="cu-err">{{ actError }}</p>
      <div class="cu-acts">
        <button v-if="bond.failed" type="button" class="text-button" data-h="btn" @click="clickup.retry(card)"><Icon name="restart" :size="12" />{{ t("clickup.retry") }}</button>
        <button v-if="bond.attachLeft?.length" type="button" class="text-button" data-h="btn" :disabled="working" @click="attach"><Icon name="paperclip" :size="12" />{{ t("clickup.attachAgain") }}</button>
        <template v-if="clickupReady(snapshot)">
          <button type="button" class="text-button" data-h="btn" data-primary @click="openWindow()"><Icon name="maximize" :size="12" />{{ t("clickup.openTask") }}</button>
          <button type="button" class="text-button" data-h="btn" @click="openWindow(true)"><Icon name="chat" :size="12" />{{ t("clickup.writeComment") }}</button>
        </template>
        <button v-else type="button" class="text-button" data-h="btn" @click="clickup.open(bond.id)"><Icon name="arrow-up-right" :size="12" />{{ t("clickup.openSite") }}</button>
      </div>
    </template>

    <!-- On its way, or waiting its turn. -->
    <template v-else-if="opening && (opening.state === 'waiting' || opening.state === 'sending')">
      <p class="cu-why"><Spinner :size="11" />{{ t("clickup.create.opening") }}</p>
      <div v-if="opening.state === 'waiting'" class="cu-acts">
        <button type="button" class="text-button" data-h="btn" @click="clickup.createDrop(card)">{{ t("clickup.create.drop") }}</button>
      </div>
    </template>

    <!-- Sent, no clear answer: it may be there. -->
    <template v-else-if="opening && opening.state === 'unsure'">
      <p class="cu-warn">{{ t("clickup.create.unsure") }}</p>
      <p class="cu-why">{{ t("clickup.create.unsureBody", { list: opening.listName }) }}</p>
      <template v-if="several.length">
        <p class="cu-why">{{ t("clickup.create.several") }}</p>
        <div class="cu-found">
          <div v-for="task in several" :key="task.id" class="cu-row">
            <span class="cu-name">{{ task.name }}</span>
            <span class="cu-v mono">CU-{{ task.id }}</span>
            <span v-if="task.board" class="cu-v">{{ t("clickup.pick.onBoard") }}</span>
            <button v-else type="button" class="text-button" data-h="btn" :disabled="working" @click="bindTo(task)">{{ t("clickup.create.bind") }}</button>
          </div>
        </div>
      </template>
      <p v-else-if="partial" class="cu-why">{{ t("clickup.create.partial") }}</p>
      <p v-if="actError" class="cu-err">{{ actError }}</p>
      <div class="cu-acts">
        <button type="button" class="text-button" data-h="btn" data-primary :disabled="working" @click="check"><Icon name="search" :size="12" />{{ t("clickup.create.check") }}</button>
        <button type="button" class="text-button" data-h="btn" :disabled="working" @click="clickup.createDrop(card)">{{ t("clickup.create.drop") }}</button>
      </div>
    </template>

    <!-- Not there: turned down, never sent, or looked for and not found. -->
    <template v-else-if="opening && opening.state === 'failed'">
      <p class="cu-err first">{{ openingFailed(opening.why) }}</p>
      <div class="cu-acts">
        <button type="button" class="text-button" data-h="btn" @click="clickup.createAgain(card)"><Icon name="restart" :size="12" />{{ t("clickup.retry") }}</button>
        <button type="button" class="text-button" data-h="btn" @click="clickup.createDrop(card)">{{ t("clickup.create.drop") }}</button>
      </div>
    </template>

    <!-- Bound to none, on the board: a new task, or one there is. -->
    <template v-else-if="offer && actions">
      <p class="cu-none">{{ t("clickup.create.none") }}</p>
      <div class="cu-acts">
        <button type="button" class="text-button" data-h="btn" @click="actions.openTask(card)"><ClickUpMark :size="12" :stroke="2.3" />{{ t("clickup.create.title") }}</button>
        <button type="button" class="text-button" data-h="btn" @click="actions.edit(card)"><Icon name="link" :size="12" />{{ t("clickup.create.linkExisting") }}</button>
      </div>
    </template>
  </section>
</template>

<style scoped src="../detail/detail.css"></style>
<style scoped>
/* The task, its list and its status in two columns; a failed write under them. */
.cu-grid {
  display: grid;
  grid-template-columns: 88px minmax(0, 1fr);
  column-gap: 10px;
  row-gap: 7px;
  font-size: 12.5px;
}

.cu-k {
  color: var(--text-faint);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.cu-v {
  color: var(--text-soft);
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.cu-v.mono {
  font-family: var(--font-mono);
  font-size: 12px;
}

.cu-v.warm,
.flag.warm {
  color: var(--warn-text);
}

.flag {
  vertical-align: -1px;
  color: var(--text-faint);
}

.cu-err {
  margin: 10px 0 0;
  font-size: 12.5px;
  line-height: 1.5;
  color: var(--warn-text);
}

.cu-err.first,
.cu-warn {
  margin: 0;
}

.cu-warn {
  font-size: 12.5px;
  line-height: 1.5;
  color: var(--warn-text);
}

.cu-why {
  margin: 8px 0 0;
  display: flex;
  gap: 7px;
  align-items: baseline;
  font-size: 12.5px;
  line-height: 1.5;
  color: var(--text-subtle);
}

.cu-why:first-child {
  margin-top: 0;
}

.cu-none {
  margin: 0;
  font-size: 12.5px;
  color: var(--text-subtle);
}

.cu-c {
  margin-top: 14px;
  display: flex;
  flex-direction: column;
  gap: 2px;
  font-size: 12.5px;
  line-height: 1.5;
}

.cu-who {
  color: var(--text-soft);
}

.cu-dim {
  color: var(--text-faint);
}

.cu-said {
  color: var(--text-subtle);
  white-space: pre-wrap;
  overflow-wrap: anywhere;
  display: -webkit-box;
  -webkit-box-orient: vertical;
  -webkit-line-clamp: 5;
  overflow: hidden;
}

.cu-changed {
  margin-bottom: 14px;
  padding: 12px 14px;
  display: flex;
  flex-direction: column;
  gap: 6px;
  font-size: 12.5px;
}

.cu-changed b {
  font-weight: 600;
  color: var(--text-strong);
}

.cu-new {
  color: var(--text);
  overflow-wrap: anywhere;
}

.cu-text {
  max-height: 180px;
  overflow-y: auto;
  color: var(--text-soft);
}

.cu-changed .cu-acts {
  margin-top: 6px;
}

.cu-found {
  margin-top: 8px;
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.cu-row {
  display: grid;
  grid-template-columns: minmax(0, 1fr) auto auto;
  align-items: center;
  gap: 10px;
  font-size: 12.5px;
}

.cu-name {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: var(--text-soft);
}

.cu-acts {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  margin-top: 12px;
}
</style>
