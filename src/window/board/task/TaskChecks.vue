<script setup lang="ts">
import { computed, nextTick, ref, watch } from "vue";

import Icon from "../../../components/Icon.vue";
import { taskApi, type CheckChange, type CheckItem, type Checklist, type OpenTask, type TaskView } from "../../../lib/clickupTask";
import { t } from "../../../lib/i18n";
import { composing } from "../../../lib/platform";
import TaskConfirm from "./TaskConfirm.vue";

/** The task's checklists: an item ticked, written anew, added or deleted, and so a list itself. */
const props = defineProps<{ open: OpenTask; task: TaskView }>();

function send(change: CheckChange, guess?: (lists: Checklist[]) => Checklist[]): ReturnType<OpenTask["run"]> {
  const id = props.task.id;
  return props.open.run(() => taskApi.check(id, change), { guess: guess && ((task) => ({ ...task, checklists: guess(task.checklists) })) });
}

const inList = (id: string, change: (items: CheckItem[]) => CheckItem[]) => (lists: Checklist[]) => lists.map((list) => (list.id === id ? { ...list, items: change(list.items) } : list));

function tick(list: Checklist, item: CheckItem): void {
  const on = !item.done;
  void send(
    { kind: "tick", list: list.id, item: item.id, on },
    inList(list.id, (items) => items.map((known) => (known.id === item.id ? { ...known, done: on } : known))),
  );
}

const done = (list: Checklist): number => list.items.filter((item) => item.done).length;

/* ---------- written: a new item (by list), a new list, one's name ---------- */

const adding = ref<Record<string, string>>({});
const newList = ref<string | null>(null);
const newListBox = ref<HTMLInputElement | null>(null);
/** The list or the item whose name is being written. */
const naming = ref<{ id: string; text: string } | null>(null);

async function add(event: KeyboardEvent, list: Checklist): Promise<void> {
  const name = (adding.value[list.id] ?? "").trim();
  if (composing(event) || !name) return;
  // Emptied at once, so the next one is typed right after; back in the box when it didn't go.
  adding.value = { ...adding.value, [list.id]: "" };
  const failed = await send({ kind: "add", list: list.id, name });
  if (failed && !adding.value[list.id]) adding.value = { ...adding.value, [list.id]: name };
}

function openNew(): void {
  newList.value = "";
  void nextTick(() => newListBox.value?.focus());
}

async function addList(event: KeyboardEvent): Promise<void> {
  const name = (newList.value ?? "").trim();
  if (composing(event) || !name) return;
  newList.value = null;
  if (await send({ kind: "addList", name })) newList.value = name;
}

function nameIt(id: string, text: string): void {
  naming.value = { id, text };
  void nextTick(() => document.querySelector<HTMLInputElement>(".tw .naming")?.select());
}

function named(list: Checklist, item?: CheckItem): void {
  const written = naming.value;
  naming.value = null;
  const name = written?.text.trim();
  if (!written || !name || name === (item ?? list).name) return;
  if (item)
    void send(
      { kind: "name", list: list.id, item: item.id, name },
      inList(list.id, (items) => items.map((known) => (known.id === item.id ? { ...known, name } : known))),
    );
  else void send({ kind: "nameList", list: list.id, name }, (lists) => lists.map((known) => (known.id === list.id ? { ...known, name } : known)));
}

function onNameKey(event: KeyboardEvent): void {
  if (composing(event)) return;
  if (event.key === "Escape") naming.value = null;
  else if (event.key !== "Enter") return;
  event.preventDefault();
  event.stopPropagation();
  (event.target as HTMLElement).blur();
}

/* ---------- deleted ---------- */

const asking = ref<{ list: Checklist; item?: CheckItem } | null>(null);
const askText = computed(() => (asking.value?.item ? t("clickup.task.itemAsk", { name: asking.value.item.name }) : asking.value ? t("clickup.task.listAsk", { name: asking.value.list.name }) : ""));

function remove(): void {
  const gone = asking.value;
  asking.value = null;
  if (!gone) return;
  const { list, item } = gone;
  if (item)
    void send(
      { kind: "drop", list: list.id, item: item.id },
      inList(list.id, (items) => items.filter((known) => known.id !== item.id)),
    );
  else void send({ kind: "dropList", list: list.id }, (lists) => lists.filter((known) => known.id !== list.id));
}

watch(
  () => props.task.id,
  () => {
    adding.value = {};
    newList.value = null;
    naming.value = null;
    asking.value = null;
  },
);
</script>

<template>
  <section v-for="(list, at) in task.checklists" :key="list.id" class="part">
    <div class="lab head">
      <input v-if="naming?.id === list.id" v-model="naming.text" data-h="field" class="naming" :aria-label="t('clickup.task.listName')" spellcheck="false" autocomplete="off" @keydown="onNameKey" @blur="named(list)" />
      <template v-else>
        <span>{{ list.name }}</span
        ><em v-if="list.items.length">{{ done(list) }}/{{ list.items.length }}</em>
        <button type="button" data-h="btn" data-quiet class="mini over" :aria-label="t('clickup.task.listRename')" :title="t('clickup.task.listRename')" @click="nameIt(list.id, list.name)"><Icon name="pencil" :size="11" /></button>
        <button type="button" data-h="btn" data-quiet class="mini over" :aria-label="t('clickup.task.listDelete')" :title="t('clickup.task.listDelete')" @click="asking = { list }"><Icon name="trash" :size="11" /></button>
      </template>
      <i />
      <button v-if="at === 0 && newList === null" type="button" data-h="btn" class="t small" @click="openNew">{{ t("clickup.task.listAdd") }}</button>
    </div>
    <div v-if="list.items.length" data-h="list" class="list">
      <div v-for="item in list.items" :key="item.id" data-h="row" class="row item" :style="item.depth ? { paddingLeft: `${10 + item.depth * 20}px` } : undefined" :data-sel="asking?.item?.id === item.id ? '1' : undefined">
        <input type="checkbox" data-h="check" :checked="item.done" :aria-label="item.name" @change="tick(list, item)" />
        <input v-if="naming?.id === item.id" v-model="naming.text" data-h="field" class="naming" :aria-label="t('clickup.task.itemName')" spellcheck="false" autocomplete="off" @keydown="onNameKey" @blur="named(list, item)" />
        <template v-else>
          <span :class="['name', { done: item.done }]" :title="item.name" @click="tick(list, item)">{{ item.name }}</span>
          <button type="button" data-h="btn" data-quiet class="mini over" :aria-label="t('clickup.task.itemRename')" :title="t('clickup.task.itemRename')" @click="nameIt(item.id, item.name)"><Icon name="pencil" :size="11" /></button>
          <button type="button" data-h="btn" data-quiet class="mini over" :aria-label="t('clickup.task.itemDelete')" :title="t('clickup.task.itemDelete')" @click="asking = { list, item }"><Icon name="trash" :size="11" /></button>
        </template>
      </div>
    </div>
    <TaskConfirm v-if="asking?.list.id === list.id" :key="asking.item?.id ?? list.id" :text="askText" @yes="remove" @no="asking = null" />
    <label v-else data-h="field" class="add">
      <Icon name="plus" :size="12" />
      <input :value="adding[list.id] ?? ''" :placeholder="t('clickup.task.itemAdd')" :aria-label="t('clickup.task.itemAdd')" spellcheck="false" autocomplete="off" @input="adding = { ...adding, [list.id]: ($event.target as HTMLInputElement).value }" @keydown.enter.prevent="add($event, list)" />
    </label>
  </section>

  <section v-if="!task.checklists.length || newList !== null" class="part">
    <div class="lab">
      <span>{{ newList !== null && task.checklists.length ? t("clickup.task.newList") : t("clickup.task.lists") }}</span
      ><i />
      <button v-if="newList === null" type="button" data-h="btn" class="t small" @click="openNew">{{ t("clickup.task.listAdd") }}</button>
    </div>
    <label v-if="newList !== null" data-h="field" class="add">
      <Icon name="checklist" :size="12" />
      <input ref="newListBox" v-model="newList" :placeholder="t('clickup.task.listName')" :aria-label="t('clickup.task.listName')" spellcheck="false" autocomplete="off" @keydown.enter.prevent="addList" @keydown.esc.stop.prevent="newList = null" @blur="!newList?.trim() && (newList = null)" />
    </label>
  </section>
</template>

<style scoped src="../reset.css"></style>
<style scoped src="./task.css"></style>
<style scoped>
.naming {
  flex: 1;
  min-width: 0;
  height: 26px;
  padding: 0 9px;
  font: inherit;
  font-weight: 400;
  color: var(--ink);
  outline: none;
  -webkit-user-select: text;
  user-select: text;
}

.over {
  opacity: 0;
}

.item:hover .over,
.item:focus-within .over,
.head:hover .over,
.head:focus-within .over {
  opacity: 1;
}

/* A heading's take no room until they show: its line begins right after its count. */
.head:not(:hover, :focus-within) .over {
  width: 0;
  margin-left: -9px;
  overflow: hidden;
}

.head .over + .over {
  margin-left: -7px;
}
</style>
