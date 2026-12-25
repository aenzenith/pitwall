<script setup lang="ts">
import { computed, nextTick, onMounted, ref, watch } from "vue";

import Icon from "../../../components/Icon.vue";
import Spinner from "../../../components/Spinner.vue";
import { agentsOn } from "../../../lib/agents";
import { pageAsked } from "../../../lib/checkpoint";
import { clickup, failureText } from "../../../lib/clickup";
import { taskApi, useTask, type TaskAsk } from "../../../lib/clickupTask";
import { useBackdropClose } from "../../../lib/dialog";
import { openUnfocused, useReturnFocus } from "../../../lib/dialogFocus";
import { t } from "../../../lib/i18n";
import { cardRequest } from "../../../lib/panel";
import { composing } from "../../../lib/platform";
import { projectAgent } from "../../../lib/start";
import { board, snapshot } from "../../../lib/store";
import ClickUpMark from "../../settings/ClickUpMark.vue";
import TaskChecks from "./TaskChecks.vue";
import TaskFiles from "./TaskFiles.vue";
import TaskProps from "./TaskProps.vue";
import TaskSubs from "./TaskSubs.vue";
import TaskTalk from "./TaskTalk.vue";
import TaskText from "./TaskText.vue";

/**
 * A ClickUp task over the page (lib/clickupTask): its words, state, people, days, subtasks,
 * checklists, files and custom fields on the left, its comments beside them. What is changed is
 * written to ClickUp as it is picked. A subtask opens in the same window: its parent above it in the
 * head, the one before and after it beside the head's buttons. Opened from a card (`ask.card`).
 */
const props = defineProps<{ ask: TaskAsk }>();
const emit = defineEmits<{ close: [] }>();

const dialog = ref<HTMLDialogElement | null>(null);
const backdrop = useBackdropClose(dialog);
useReturnFocus();

const id = ref(props.ask.task);
const open = useTask(id);
const { view, failure, notice, undo } = open;

/** The project the task belongs to here: its card's, else that of the card it was opened from. */
const from = computed(() => board.value?.find((card) => card.id === props.ask.card) ?? null);
const own = computed(() => board.value?.find((card) => card.id === view.value?.card) ?? null);
const path = computed(() => (own.value ?? from.value)?.path ?? null);
const project = computed(() => snapshot.value?.projects.find((known) => known.path === path.value) ?? null);
const agent = computed(() => (project.value ? projectAgent(project.value) : (agentsOn.value[0] ?? "claude")));

onMounted(() => {
  if (props.ask.write) dialog.value?.showModal();
  else openUnfocused(dialog.value);
});

/* ---------- from task to task ---------- */

/** The subtasks beside the one shown, in their parent's order. */
const beside = ref<string[]>([]);
const at = computed(() => beside.value.indexOf(id.value));
const main = ref<HTMLElement | null>(null);

function go(to: string): void {
  if (view.value) beside.value = view.value.subtasks.map((sub) => sub.id);
  id.value = to;
}

function up(): void {
  const parent = view.value?.parent;
  if (!parent) return;
  beside.value = [];
  id.value = parent.id;
}

function step(by: number): void {
  const next = beside.value[at.value + by];
  if (next) id.value = next;
}

// Another ask while it is open (a notification): that task.
watch(
  () => props.ask,
  (ask) => {
    beside.value = [];
    id.value = ask.task;
  },
);
watch(id, () => {
  naming.value = null;
  if (main.value) main.value.scrollTop = 0;
});

function showCard(): void {
  const card = own.value;
  if (!card) return;
  cardRequest.value = { id: card.id, path: card.path };
  pageAsked.value = "board";
  dialog.value?.close();
}

/* ---------- its title ---------- */

/** The title being written, and the one it is written over. */
const naming = ref<{ text: string; was: string } | null>(null);
const nameBox = ref<HTMLTextAreaElement | null>(null);

function fit(): void {
  const el = nameBox.value;
  if (!el) return;
  el.style.height = "0";
  el.style.height = `${el.scrollHeight}px`;
}

function rename(): void {
  if (!view.value) return;
  naming.value = { text: view.value.name, was: view.value.name };
  void nextTick(() => {
    fit();
    nameBox.value?.select();
  });
}

async function named(): Promise<void> {
  const written = naming.value;
  naming.value = null;
  const to = written?.text.replace(/\s+/g, " ").trim();
  if (!written || !to || to === written.was) return;
  const task = id.value;
  const failed = await open.run(() => taskApi.change(task, { kind: "name", to, was: written.was }), { guess: (shown) => ({ ...shown, name: to }) });
  if (failed?.kind !== "clash" || id.value !== task) return;
  // Changed in ClickUp meanwhile: the user's words stay in the box, over ClickUp's now.
  naming.value = { text: to, was: failed.theirs ?? "" };
  notice.value = t("clickup.task.nameClash", { name: failed.theirs ?? "" });
  void nextTick(() => {
    fit();
    nameBox.value?.focus();
  });
}

function onNameKey(event: KeyboardEvent): void {
  if (composing(event)) return;
  if (event.key === "Escape") naming.value = null;
  else if (event.key === "Enter") nameBox.value?.blur();
  else return;
  event.preventDefault();
  event.stopPropagation();
}
</script>

<template>
  <dialog
    ref="dialog"
    data-h="pane"
    data-hroot="dialog"
    data-modal
    data-cut="8 8 8 8"
    class="tw"
    :aria-label="view?.name ?? t('clickup.task.window')"
    @close="emit('close')"
    @pointerdown="backdrop.down"
    @click="backdrop.click"
  >
    <header>
      <ClickUpMark :size="14" :stroke="2.2" />
      <span v-if="view?.listName" class="crumb">{{ view.listName }}</span>
      <template v-if="view?.parent">
        <Icon name="chevron" :size="10" />
        <button type="button" data-h="btn" data-quiet class="up" :title="view.parent.name" @click="up">{{ view.parent.name || `CU-${view.parent.id}` }}</button>
      </template>
      <Icon v-if="view" name="chevron" :size="10" />
      <span class="id">CU-{{ id }}</span>
      <template v-if="at >= 0 && beside.length > 1">
        <button type="button" data-h="btn" data-quiet class="ic" :disabled="at === 0" :aria-label="t('clickup.task.before')" :title="t('clickup.task.before')" @click="step(-1)"><Icon name="chevron" :size="12" class="turned-up" /></button>
        <button type="button" data-h="btn" data-quiet class="ic" :disabled="at === beside.length - 1" :aria-label="t('clickup.task.after')" :title="t('clickup.task.after')" @click="step(1)"><Icon name="chevron-down" :size="12" /></button>
      </template>
      <i />
      <span v-if="undo" class="undo" role="status"
        ><span class="undo-text">{{ undo.text }}</span
        ><button type="button" data-h="btn" class="t" @click="undo.back()">{{ t("clickup.task.undo") }}</button></span
      >
      <button v-if="own && own.id !== ask.card" type="button" data-h="btn" class="t" @click="showCard"><Icon name="board" :size="12" />{{ t("clickup.task.showCard") }}</button>
      <button type="button" data-h="btn" class="t" @click="clickup.open(id)"><Icon name="arrow-up-right" :size="12" />{{ t("clickup.openSite") }}</button>
      <button type="button" data-h="btn" data-quiet class="ic" :aria-label="t('common.close')" @click="dialog?.close()"><Icon name="close" :size="13" /></button>
    </header>

    <div v-if="failure" class="state">
      <p>{{ failureText(failure) }}</p>
      <button type="button" data-h="btn" class="t" @click="open.read()"><Icon name="restart" :size="12" />{{ t("clickup.retry") }}</button>
    </div>
    <div v-else class="cols">
      <div ref="main" class="main" data-hclip>
        <p v-if="notice" class="notice" role="alert">
          {{ notice }}<button type="button" data-h="btn" data-quiet class="ic" :aria-label="t('common.close')" @click="notice = ''"><Icon name="close" :size="11" /></button>
        </p>
        <template v-if="view">
          <textarea v-if="naming" ref="nameBox" v-model="naming.text" data-h="field" rows="1" class="title" :aria-label="t('clickup.create.name')" @input="fit" @keydown="onNameKey" @blur="named" />
          <h2 v-else :title="t('clickup.task.rename')" tabindex="0" @click="rename" @keydown.enter.prevent="rename">{{ view.name }}</h2>
          <div class="parts">
            <TaskProps :open="open" :task="view" />
            <TaskText :key="view.id" :open="open" :task="view" />
            <TaskSubs :open="open" :task="view" :path="path" @go="go" />
            <TaskChecks :open="open" :task="view" />
            <TaskFiles :open="open" :task="view" />
          </div>
        </template>
        <p v-else class="loading"><Spinner :size="12" />{{ t("clickup.task.loading") }}</p>
      </div>
      <aside data-h="card" data-cut="6"><TaskTalk :open="open" :card="own?.id ?? ask.card" :agent="agent" :write="ask.write" /></aside>
    </div>
  </dialog>
</template>

<style scoped src="../reset.css"></style>
<style scoped src="./task.css"></style>
<style scoped>
.tw {
  width: 1120px;
  max-width: calc(100vw - 48px);
  height: 820px;
  max-height: calc(100vh - 64px);
  padding: 0;
  border: 0;
  font-size: 13px;
  color: var(--ink);
  -webkit-user-select: none;
  user-select: none;
}

.tw[open] {
  display: flex;
  flex-direction: column;
}

header {
  display: flex;
  align-items: center;
  gap: 9px;
  height: 50px;
  flex-shrink: 0;
  padding: 0 14px 0 24px;
  font-size: 12.5px;
  color: var(--text-subtle);
  white-space: nowrap;
}

header > svg {
  flex-shrink: 0;
}

header i {
  flex: 1;
}

.crumb {
  flex: 0 1 auto;
  min-width: 40px;
  overflow: hidden;
  text-overflow: ellipsis;
}

.id {
  flex-shrink: 0;
  font-family: var(--font-mono);
  font-size: 12px;
  -webkit-user-select: text;
  user-select: text;
}

.up {
  flex: 0 1 auto;
  min-width: 60px;
  max-width: 260px;
  height: 28px;
  padding: 0 6px;
  display: block;
  overflow: hidden;
  text-overflow: ellipsis;
  font-size: 12.5px;
  color: var(--soft);
}

.ic {
  flex-shrink: 0;
  width: 28px;
  height: 28px;
  padding: 0;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  color: var(--muted);
}

.turned-up {
  transform: rotate(-90deg);
}

.undo {
  min-width: 0;
  display: flex;
  align-items: center;
  gap: 10px;
  margin-right: 6px;
  color: var(--text-soft);
}

.undo-text {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
}

.cols {
  flex: 1;
  min-height: 0;
  display: grid;
  grid-template-columns: minmax(0, 1fr) 356px;
  gap: 24px;
  padding: 0 16px 16px 24px;
}

.main {
  min-width: 0;
  overflow-y: auto;
  overscroll-behavior: contain;
  padding: 4px 8px 16px 0;
}

.parts {
  display: flex;
  flex-direction: column;
  gap: 20px;
}

h2,
.title {
  width: 100%;
  margin: 0 0 16px;
  font-family: inherit;
  font-size: 22px;
  line-height: 1.3;
  font-weight: 600;
  letter-spacing: -0.01em;
  color: var(--text-strong);
  overflow-wrap: anywhere;
}

h2 {
  cursor: text;
}

.title {
  display: block;
  padding: 2px 8px;
  margin-left: -8px;
  outline: none;
  resize: none;
  overflow: hidden;
  -webkit-user-select: text;
  user-select: text;
}

aside {
  min-height: 0;
  padding: 12px 14px 14px 16px;
}

.notice {
  position: sticky;
  top: 0;
  z-index: 1;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  margin: 0 0 10px;
  font-size: 12.5px;
  line-height: 1.45;
  color: var(--warn-text);
}

.loading,
.state {
  display: flex;
  align-items: center;
  gap: 8px;
  margin: 0;
  color: var(--text-subtle);
}

.state {
  flex: 1;
  flex-direction: column;
  justify-content: center;
  gap: 14px;
}

.state p {
  margin: 0;
}

/* A narrow window: the comments under the task, all of it one scroll. */
@media (max-width: 860px) {
  .cols {
    grid-template-columns: minmax(0, 1fr);
    grid-auto-rows: auto;
    overflow-y: auto;
  }

  .main {
    overflow: visible;
  }

  aside {
    height: 460px;
  }
}
</style>
