<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from "vue";

import Icon from "../../components/Icon.vue";
import Spinner from "../../components/Spinner.vue";
import { useBackdropClose } from "../../lib/dialog";
import { useReturnFocus } from "../../lib/dialogFocus";
import { clickup, clickupBindAsked, clickupOf, failureOf, failureText, listPath, matches, type ClickUpFailure, type TaskRow } from "../../lib/clickup";
import { t } from "../../lib/i18n";
import { snapshot } from "../../lib/store";
import type { Card, Project } from "../../lib/types";

/**
 * "From ClickUp" (Y1): the open tasks of the list the project is bound to (its own, else its team's), those assigned to the
 * token's account first, picked and taken onto its board as cards up next (`taken`), never given to
 * an agent by themselves. A task a card holds shows as on the board and can't be picked. A 429
 * waits until ClickUp lets requests go again, then reads the list once more.
 */
const props = defineProps<{ project: Project }>();
const emit = defineEmits<{ taken: [cards: Card[]]; close: []; openSettings: [] }>();

const dialog = ref<HTMLDialogElement | null>(null);
const backdrop = useBackdropClose(dialog);
useReturnFocus();
const searchField = ref<HTMLInputElement | null>(null);

const tasks = ref<TaskRow[] | null>(null);
const failure = ref<ClickUpFailure | null>(null);
const which = ref<"mine" | "all">("mine");
const query = ref("");
const picked = ref<Set<string>>(new Set());
const taking = ref(false);
const takeError = ref("");
const now = ref(Date.now());
let tick: ReturnType<typeof setInterval> | null = null;

const bound = computed(() => clickupOf(snapshot.value, props.project));
const place = computed(() => (bound.value ? `${props.project.name} · ${[bound.value.teamName, listPath(bound.value)].filter(Boolean).join(" › ")}` : props.project.name));

const mine = computed(() => tasks.value?.filter((task) => task.mine) ?? []);
/** The tasks shown, those a card already holds after the others, each group in the list's order. */
const shownTasks = computed(() => {
  const shown = (which.value === "mine" ? mine.value : (tasks.value ?? [])).filter((task) => matches(task.name, query.value));
  return [...shown.filter((task) => !task.board), ...shown.filter((task) => task.board)];
});
/** The seconds a rate limit has left. */
const waitLeft = computed(() => Math.max(1, Math.ceil(((failure.value?.until ?? now.value) - now.value) / 1000)));

/** `loading`, `pick` (rows, or none for the filter or the search), or a failure's own state. */
const state = computed(() => {
  if (failure.value) {
    if (failure.value.kind === "noList") return "nolist";
    if (failure.value.kind === "token") return "token";
    if (failure.value.kind === "limit") return "limit";
    return "failed";
  }
  return tasks.value ? "pick" : "loading";
});

async function load(): Promise<void> {
  failure.value = null;
  tasks.value = null;
  try {
    const read = await clickup.tasks(props.project.path);
    tasks.value = read;
    picked.value = new Set([...picked.value].filter((id) => read.some((task) => task.id === id && !task.board)));
  } catch (reason) {
    failure.value = failureOf(reason);
  }
}

onMounted(() => {
  // The search takes the keyboard: typing finds a task at once.
  dialog.value?.showModal();
  searchField.value?.focus();
  void load();
  tick = setInterval(() => {
    now.value = Date.now();
    // The wait is over: the list is read again, once.
    if (failure.value?.kind === "limit" && failure.value.until && now.value >= failure.value.until) void load();
  }, 1000);
});

onBeforeUnmount(() => {
  if (tick) clearInterval(tick);
});

function toggle(task: TaskRow): void {
  if (task.board) return;
  const next = new Set(picked.value);
  if (next.has(task.id)) next.delete(task.id);
  else next.add(task.id);
  picked.value = next;
}

/** The row the keys are on: the kit's light stands on it (`data-on`), the picked ones lit under it
 * (`data-sel`); a click leaves no light behind. */
const keyed = ref<string | null>(null);

function onRowFocus(event: FocusEvent, task: TaskRow): void {
  keyed.value = (event.target as HTMLElement).matches(":focus-visible") ? task.id : null;
}

function onRowKey(event: KeyboardEvent, task: TaskRow): void {
  // ⌘↵ / Ctrl+↵ is the sheet's own (it sends), never a row's tick.
  if (event.metaKey || event.ctrlKey || event.altKey) return;
  if (event.key === " " || event.key === "Enter") {
    event.preventDefault();
    toggle(task);
  } else if (event.key === "ArrowDown" || event.key === "ArrowUp") {
    event.preventDefault();
    let next = event.currentTarget as HTMLElement | null;
    do next = (event.key === "ArrowDown" ? next?.nextElementSibling : next?.previousElementSibling) as HTMLElement | null;
    while (next && next.tabIndex < 0);
    next?.focus();
  }
}

async function take(): Promise<void> {
  if (taking.value || !picked.value.size) return;
  taking.value = true;
  takeError.value = "";
  try {
    // In the list's order, as they show.
    const ids = (tasks.value ?? []).filter((task) => picked.value.has(task.id)).map((task) => task.id);
    const cards = await clickup.take(props.project.path, ids);
    emit("taken", cards);
    dialog.value?.close();
  } catch (reason) {
    // A 429, a token turned down or a list unbound show as the dialog's own state (a 429's wait
    // reads the list again by itself); anything else is said under the list.
    const failed = failureOf(reason);
    if (failed.kind === "limit" || failed.kind === "token" || failed.kind === "noList") failure.value = failed;
    else takeError.value = failureText(reason);
  } finally {
    taking.value = false;
  }
}

/** Settings › Integrations › ClickUp, open on this project to bind it to a list. */
function bindProject(): void {
  clickupBindAsked.value = props.project.path;
  emit("openSettings");
  dialog.value?.close();
}

function openSettings(): void {
  emit("openSettings");
  dialog.value?.close();
}
</script>

<template>
  <dialog
    ref="dialog"
    data-h="pane"
    data-hroot="dialog"
    data-modal
    data-cut="8 8 8 8"
    class="dialog cup"
    :aria-label="t('clickup.pick.title')"
    @close="emit('close')"
    @pointerdown="backdrop.down"
    @click="backdrop.click"
  >
    <div class="body">
      <div class="head">
        <div class="title">{{ t("clickup.pick.title") }}</div>
        <div class="project">{{ place }}</div>
      </div>

      <div v-if="state === 'pick' || state === 'loading'" class="tools">
        <div class="seg" role="group" data-h="seg">
          <button type="button" :class="{ on: which === 'mine' }" :aria-pressed="which === 'mine'" @click="which = 'mine'">
            {{ t("clickup.pick.mine") }} <span class="n">{{ tasks ? mine.length : "–" }}</span>
          </button>
          <button type="button" :class="{ on: which === 'all' }" :aria-pressed="which === 'all'" @click="which = 'all'">
            {{ t("clickup.pick.all") }} <span class="n">{{ tasks ? tasks.length : "–" }}</span>
          </button>
        </div>
        <label class="search" data-h="field">
          <Icon name="search" :size="13" />
          <input ref="searchField" v-model="query" type="search" :placeholder="t('clickup.pick.search')" :aria-label="t('clickup.pick.search')" spellcheck="false" />
        </label>
      </div>

      <div v-if="state === 'pick' && shownTasks.length" class="rows" data-h="list" role="listbox" aria-multiselectable="true" :aria-label="t('clickup.pick.title')">
        <div
          v-for="task in shownTasks"
          :key="task.id"
          :class="['row', { board: task.board }]"
          data-h="row"
          role="option"
          :aria-checked="picked.has(task.id)"
          :data-sel="picked.has(task.id) ? '1' : undefined"
          :data-on="keyed === task.id ? '1' : undefined"
          :aria-disabled="task.board"
          :tabindex="task.board ? -1 : 0"
          @click="toggle(task)"
          @keydown="onRowKey($event, task)"
          @focus="onRowFocus($event, task)"
          @blur="keyed = null"
        >
          <span v-if="task.board" class="onboard">{{ t("clickup.pick.onBoard") }}</span>
          <input v-else type="checkbox" data-h="check" :checked="picked.has(task.id)" tabindex="-1" aria-hidden="true" @click.stop="toggle(task)" />
          <span class="name">{{ task.name }}</span>
          <span class="status">{{ task.status }}</span>
          <span class="id">CU-{{ task.id }}</span>
        </div>
      </div>

      <div v-else-if="state === 'pick'" class="state col">
        <b>{{ t(query.trim() ? "clickup.pick.noMatch" : which === "mine" ? "clickup.pick.emptyMine" : "clickup.pick.empty") }}</b>
      </div>

      <div v-else-if="state === 'loading'" class="state"><Spinner :size="14" /><span>{{ t("clickup.pick.loading") }}</span></div>

      <div v-else-if="state === 'nolist'" class="state col">
        <b>{{ t("clickup.pick.noList") }}</b>
        <button type="button" class="control" data-h="btn" @click="bindProject">{{ t("clickup.pick.bind") }}</button>
      </div>

      <div v-else-if="state === 'token'" class="state col bad">
        <b>{{ t("clickup.pick.token") }}</b>
        <button type="button" class="control" data-h="btn" @click="openSettings">{{ t("clickup.pick.openSettings") }}</button>
      </div>

      <div v-else-if="state === 'limit'" class="state col warn">
        <b>{{ t("clickup.pick.limit") }}</b>
        <span>{{ t("clickup.pick.limitBody", { count: waitLeft }) }}</span>
      </div>

      <div v-else class="state col">
        <b>{{ t("clickup.pick.failed") }}</b>
        <span>{{ failureText(failure) }}</span>
        <button type="button" class="control" data-h="btn" @click="load">{{ t("clickup.retry") }}</button>
      </div>

      <p v-if="takeError" class="take-error" role="alert">{{ takeError }}</p>

      <div class="actions">
        <span class="grow"></span>
        <button type="button" class="control" data-h="btn" @click="dialog?.close()">{{ t("common.cancel") }}</button>
        <button type="button" class="control primary" data-h="btn" data-primary :disabled="state !== 'pick' || !picked.size || taking" @click="take">
          <span :class="{ hidden: taking }">{{ picked.size ? t("clickup.pick.takeCount", { count: picked.size }) : t("clickup.pick.takeNone") }}</span>
          <Spinner v-if="taking" :size="11" class="spin" />
        </button>
      </div>
    </div>
  </dialog>
</template>

<style scoped src="./reset.css"></style>
<style scoped src="../dialog.css"></style>
<style scoped>
.dialog {
  width: 600px;
  max-width: calc(100vw - 32px);
  padding: 0;
  color: var(--ink);
  font-size: 13px;
}

.body {
  padding: 18px 20px 16px;
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.head {
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.title {
  font-size: 15px;
  font-weight: 600;
}

.project {
  font-family: var(--font-mono);
  font-size: 12px;
  color: var(--muted);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.tools {
  display: flex;
  gap: 10px;
  align-items: center;
}

.seg {
  display: flex;
  flex-shrink: 0;
}

.seg button {
  height: 28px;
  padding: 0 11px;
  border: 0;
  background: none;
  color: var(--text-muted);
  font: inherit;
  font-size: 12.5px;
  white-space: nowrap;
}

.seg button.on {
  color: var(--text-strong);
}

.seg .n {
  margin-left: 4px;
  font-family: var(--font-mono);
  font-size: 11.5px;
  color: var(--text-faint);
}

.search {
  flex: 1;
  min-width: 0;
  display: flex;
  align-items: center;
  gap: 7px;
  height: 28px;
  padding: 0 10px;
  color: var(--text-faint);
}

.search input {
  flex: 1;
  min-width: 0;
  border: 0;
  background: none;
  outline: none;
  color: var(--ink);
  font: inherit;
  font-size: 12.5px;
  -webkit-user-select: text;
  user-select: text;
}

.search input::placeholder {
  color: var(--faint);
}

/* The kit's list: its rows lit by the kit (picked ones' ground, the keys' light), no hand ground. */
.rows {
  max-height: min(360px, 50vh);
  overflow-y: auto;
  display: flex;
  flex-direction: column;
  gap: 2px;
  margin: 0 -6px;
  padding: 2px 0;
}

.row {
  flex-shrink: 0;
  display: grid;
  grid-template-columns: 44px minmax(0, 1fr) auto 108px;
  align-items: center;
  gap: 10px;
  height: 36px;
  padding: 0 10px 0 2px;
  outline: none;
  cursor: pointer;
}

.row.board {
  cursor: default;
}

.row input {
  justify-self: center;
  margin: 0;
}

.row .name {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: var(--text);
}

.row .status {
  color: var(--text-subtle);
  font-size: 12px;
  white-space: nowrap;
}

.row .id {
  font-family: var(--font-mono);
  font-size: 11.5px;
  color: var(--text-faint);
  text-align: right;
  white-space: nowrap;
}

.row.board .name,
.row.board .status {
  color: var(--text-faint);
}

.onboard {
  justify-self: center;
  font-size: 10.5px;
  color: var(--text-faint);
  white-space: nowrap;
}

.state {
  display: flex;
  align-items: center;
  gap: 9px;
  min-height: 120px;
  justify-content: center;
  color: var(--text-subtle);
  font-size: 12.5px;
  border-top: 1px solid var(--line-soft);
  border-bottom: 1px solid var(--line-soft);
}

.state.col {
  flex-direction: column;
  gap: 6px;
  text-align: center;
  padding: 22px 40px;
  line-height: 1.5;
}

.state.col b {
  color: var(--text);
  font-weight: 600;
  font-size: 13px;
}

.state.col .control {
  margin-top: 8px;
}

.state.bad b {
  color: var(--crash-text);
}

.state.warn b {
  color: var(--warn-text);
}

.take-error {
  margin: 0;
  font-size: 12px;
  color: var(--crash-text);
}

.actions {
  display: flex;
  gap: 8px;
  align-items: center;
}

.grow {
  flex: 1;
}

.control .hidden {
  visibility: hidden;
}

.spin {
  position: absolute;
  inset: 0;
  margin: auto;
}
</style>
