<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";

import AgentMark from "../../../components/AgentMark.vue";
import Icon from "../../../components/Icon.vue";
import Markdown from "../../../components/Markdown.vue";
import Spinner from "../../../components/Spinner.vue";
import { agentsOn } from "../../../lib/agents";
import { failureOf, failureText } from "../../../lib/clickup";
import { draftOf, mergeTalk, namedIn, namingAt, personName, taskApi, type OpenTask, type Person, type Said, type TalkFrom } from "../../../lib/clickupTask";
import { agentKey, ago } from "../../../lib/format";
import { fold } from "../../../lib/fuzzy";
import { t } from "../../../lib/i18n";
import { composing, keys, primary } from "../../../lib/platform";
import type { Agent } from "../../../lib/types";
import TaskConfirm from "./TaskConfirm.vue";

/** The task's comments and the box they are written in: one of its own, a reply under another, or
 * one of the account's written anew. `@` names a person, and the project's agent may draft the words
 * into the box; nothing goes but what the user sends. What is typed stays until it went. */
const props = defineProps<{ open: OpenTask; card: string | null; agent: Agent; write?: boolean }>();

const task = computed(() => props.open.id.value);
const draft = computed(() => draftOf(task.value));
const people = computed(() => props.open.choices.value?.people ?? []);
const me = computed(() => props.open.choices.value?.me);

/* ---------- the comments ---------- */

const said = ref<Said[] | null>(null);
const before = ref<TalkFrom | null>(null);
const failed = ref("");
const older = ref(false);
const flow = ref<HTMLElement | null>(null);
/** Every reply of a comment, once asked for. */
const replies = ref<Record<string, Said[]>>({});
let asked = 0;

const atEnd = (): boolean => !flow.value || flow.value.scrollHeight - flow.value.scrollTop - flow.value.clientHeight < 40;
const toEnd = (): void => void nextTick(() => flow.value && (flow.value.scrollTop = flow.value.scrollHeight));

async function read(end = false): Promise<void> {
  const mine = ++asked;
  const id = task.value;
  try {
    const talk = await taskApi.talk(id);
    if (mine !== asked || id !== task.value) return;
    const stay = !end && said.value !== null && !atEnd();
    if (!said.value) before.value = talk.before;
    said.value = mergeTalk(said.value ?? [], talk.comments);
    failed.value = "";
    if (!stay) toEnd();
    // Those opened are read again too: a reply may have come.
    for (const under of Object.keys(replies.value)) void readReplies(under);
  } catch (reason) {
    if (mine === asked && id === task.value && !said.value) failed.value = failureText(reason);
  }
}

async function readOlder(): Promise<void> {
  if (!before.value || older.value) return;
  older.value = true;
  const id = task.value;
  try {
    const talk = await taskApi.talk(id, before.value);
    if (id !== task.value) return;
    const height = flow.value?.scrollHeight ?? 0;
    const have = new Set((said.value ?? []).map((one) => one.id));
    said.value = [...talk.comments.filter((one) => !have.has(one.id)), ...(said.value ?? [])];
    before.value = talk.before;
    // What was in sight stays where it was.
    void nextTick(() => flow.value && (flow.value.scrollTop += flow.value.scrollHeight - height));
  } catch (reason) {
    problem.value = failureText(reason);
  } finally {
    older.value = false;
  }
}

async function readReplies(id: string): Promise<void> {
  try {
    replies.value = { ...replies.value, [id]: await taskApi.replies(id) };
  } catch (reason) {
    if (!replies.value[id]) problem.value = failureText(reason);
  }
}

const repliesOf = (one: Said): Said[] => replies.value[one.id] ?? one.replies;
const hidden = (one: Said): number => (replies.value[one.id] ? 0 : Math.max(0, one.replyCount - one.replies.length));
const count = computed(() => (said.value ?? []).reduce((sum, one) => sum + 1 + Math.max(one.replyCount, repliesOf(one).length), 0));

/** The people it names stand out in its words. */
function drawn(one: Said): string {
  return namedIn(one.text, one.named).reduce((text, person) => text.split(`@${person.name}`).join(`**@${person.name}**`), one.text);
}

/* ---------- the box ---------- */

const box = ref<HTMLTextAreaElement | null>(null);
const problem = ref("");
const sending = ref(false);
/** The comment written anew, its words in the box meanwhile; what stood there comes back after. */
const editing = computed(() => draft.value.editing);
const sendKeys = keys("mod+Enter");

function focusBox(): void {
  void nextTick(() => {
    const el = box.value;
    el?.focus();
    el?.setSelectionRange(el.value.length, el.value.length);
  });
}

function reply(to: Said): void {
  leaveEdit();
  draft.value.under = { id: to.id, who: to.who || t("clickup.someone") };
  focusBox();
}

function edit(one: Said): void {
  leaveEdit();
  draft.value.editing = { id: one.id, named: one.named, kept: draft.value.comment, under: draft.value.under };
  draft.value.under = null;
  draft.value.comment = one.text;
  drafted.value = null;
  focusBox();
}

function leaveEdit(kept = draft.value): void {
  if (!kept.editing) return;
  kept.comment = kept.editing.kept;
  kept.under = kept.editing.under;
  kept.editing = null;
}

async function send(): Promise<void> {
  const text = draft.value.comment.trim();
  if (!text || sending.value || drafting.value) return;
  sending.value = true;
  problem.value = "";
  naming.value = null;
  const id = task.value;
  const kept = draft.value;
  const anew = editing.value;
  const under = kept.under;
  const known = [...people.value, ...(anew?.named ?? [])].filter((person, at, all) => all.findIndex((other) => other.id === person.id) === at);
  const named = namedIn(text, known);
  try {
    if (anew) await taskApi.saidEdit(anew.id, text, named);
    else await taskApi.say(id, under?.id ?? null, text, named);
    // Only what went leaves the box: what was typed meanwhile stays.
    if (anew) {
      if (kept.editing === anew && kept.comment.trim() === text) leaveEdit(kept);
    } else {
      // Another comment may be written anew by now: this one waits under it (`kept`).
      const rest = (now: string): string => (now.trimStart().startsWith(text) ? now.trimStart().slice(text.length).trimStart() : now);
      if (kept.editing) kept.editing.kept = rest(kept.editing.kept);
      else kept.comment = rest(kept.comment);
      const holds = kept.editing ?? kept;
      if (holds.under?.id === under?.id) holds.under = null;
    }
    if (id === task.value) drafted.value = null;
    if (id === task.value) {
      if (under) await readReplies(under.id);
      await read(!under && !anew);
    }
  } catch (reason) {
    problem.value = failureText(reason);
    // It may be there after all: what is there is shown, and the words stay in the box.
    if (failureOf(reason).kind === "unsure") {
      if (under) void readReplies(under.id);
      void read(true);
    }
  } finally {
    sending.value = false;
  }
}

/* ---------- a person named ---------- */

const naming = ref<{ at: number; query: string } | null>(null);
const active = ref(0);
const found = computed(() => {
  const query = naming.value && fold(naming.value.query);
  if (query === null) return [];
  return people.value.filter((person) => person.name && fold(person.name).split(/\s+/).concat(fold(person.name)).some((word) => word.startsWith(query))).slice(0, 6);
});

function look(): void {
  const el = box.value;
  naming.value = el && el.selectionStart === el.selectionEnd ? namingAt(el.value, el.selectionStart) : null;
  active.value = 0;
}

function name(person: Person): void {
  const el = box.value;
  const at = naming.value?.at;
  if (!el || at === undefined) return;
  const text = draft.value.comment;
  const said = `@${person.name} `;
  draft.value.comment = text.slice(0, at) + said + text.slice(el.selectionStart);
  naming.value = null;
  void nextTick(() => {
    el.focus();
    el.setSelectionRange(at + said.length, at + said.length);
  });
}

function sign(): void {
  const el = box.value;
  if (!el) return;
  const at = el.selectionStart;
  const text = draft.value.comment;
  const put = at > 0 && !/\s/.test(text[at - 1]!) ? " @" : "@";
  draft.value.comment = text.slice(0, at) + put + text.slice(at);
  void nextTick(() => {
    el.focus();
    el.setSelectionRange(at + put.length, at + put.length);
    look();
  });
}

function onKey(event: KeyboardEvent): void {
  if (composing(event)) return;
  if (event.key === "Enter" && primary(event)) void send();
  else if (naming.value && found.value.length && ["ArrowDown", "ArrowUp", "Enter", "Tab"].includes(event.key)) {
    if (event.key === "ArrowDown") active.value = (active.value + 1) % found.value.length;
    else if (event.key === "ArrowUp") active.value = (active.value + found.value.length - 1) % found.value.length;
    else name(found.value[active.value]!);
  } else if (event.key === "Escape" && naming.value && found.value.length) naming.value = null;
  else if (event.key === "Escape" && editing.value) leaveEdit();
  else return;
  event.preventDefault();
  event.stopPropagation();
}

/* ---------- drafted by the agent ---------- */

const drafting = ref(false);
/** The words the user gave for the draft that stands in the box, for another try. */
const drafted = ref<string | null>(null);
const canDraft = computed(() => agentsOn.value.includes(props.agent));

async function write(): Promise<void> {
  if (drafting.value) return void taskApi.draftCancel();
  drafting.value = true;
  problem.value = "";
  const id = task.value;
  const kept = draft.value;
  const words = drafted.value ?? kept.comment;
  try {
    const text = await taskApi.draft(id, props.card, words);
    if (kept.editing) kept.editing.kept = text;
    else kept.comment = text;
    drafted.value = words;
    if (id === task.value) focusBox();
  } catch (reason) {
    if (failureOf(reason).kind !== "draftCancelled") problem.value = failureText(reason);
  } finally {
    drafting.value = false;
  }
}

/* ---------- a comment's own acts ---------- */

const asking = ref<{ id: string; under: string | null } | null>(null);
const acting = ref<string | null>(null);

async function act(id: string, run: () => Promise<unknown>, under: string | null = null): Promise<void> {
  if (acting.value) return;
  acting.value = id;
  problem.value = "";
  try {
    await run();
  } catch (reason) {
    problem.value = failureText(reason);
  }
  acting.value = null;
  if (under) await readReplies(under);
  await read();
}

function remove(): void {
  const gone = asking.value;
  asking.value = null;
  if (!gone) return;
  if (editing.value?.id === gone.id) leaveEdit();
  if (draft.value.under?.id === gone.id) draft.value.under = null;
  void act(gone.id, () => taskApi.saidDelete(gone.id), gone.under);
}

/* ---------- read again ---------- */

watch(task, () => {
  if (drafting.value) void taskApi.draftCancel();
  said.value = null;
  before.value = null;
  replies.value = {};
  problem.value = "";
  asking.value = null;
  naming.value = null;
  drafted.value = null;
  void read(true);
});

// With the task: as it is read again (each minute, the window's return), so are its comments.
let seen = 0;
watch(
  () => props.open.view.value,
  (view) => {
    if (view && Date.now() - seen > 20_000 && said.value) {
      seen = Date.now();
      void read();
    }
  },
);

onMounted(() => {
  seen = Date.now();
  void read(true);
  if (props.write) focusBox();
});
onBeforeUnmount(() => {
  asked += 1;
  if (drafting.value) void taskApi.draftCancel();
});

function sayWhen(at: number | null): string {
  return at ? ago(at, Date.now()) : "";
}
</script>

<template>
  <div class="tt">
    <div class="lab">
      <span>{{ t("clickup.talk.title") }}</span
      ><em v-if="count">{{ count }}{{ before ? "+" : "" }}</em>
    </div>
    <div ref="flow" class="flow" data-hclip>
      <button v-if="before" type="button" data-h="btn" data-quiet class="q older" :disabled="older" @click="readOlder"><Spinner v-if="older" :size="11" />{{ t("clickup.talk.older") }}</button>
      <p v-if="failed" class="quiet">
        {{ failed }} <button type="button" data-h="btn" data-quiet class="q" @click="read(true)">{{ t("clickup.retry") }}</button>
      </p>
      <p v-else-if="!said" class="quiet"><Spinner :size="11" />{{ t("clickup.talk.loading") }}</p>
      <p v-else-if="!said.length" class="quiet">{{ t("clickup.talk.none") }}</p>
      <div v-for="one in said ?? []" :key="one.id" class="c">
        <div class="by">
          <b>{{ one.mine ? t("clickup.task.you") : one.who || t("clickup.someone") }}</b
          ><span>{{ sayWhen(one.at) }}</span>
        </div>
        <Markdown :class="['words', { over: one.resolved }]" :text="drawn(one)" />
        <p v-if="!one.whole" class="part-said">{{ t("clickup.talk.notWhole") }}</p>
        <p v-if="one.given" class="part-said">{{ one.resolved ? t("clickup.talk.resolved") : t("clickup.talk.given", { who: personName(one.given, me) }) }}</p>

        <button v-if="hidden(one)" type="button" data-h="btn" data-quiet class="q more" @click="readReplies(one.id)">{{ t("clickup.talk.replies", { count: hidden(one) }) }}</button>
        <div v-for="under in repliesOf(one)" :key="under.id" class="r">
          <div class="by">
            <b>{{ under.mine ? t("clickup.task.you") : under.who || t("clickup.someone") }}</b
            ><span>{{ sayWhen(under.at) }}</span>
          </div>
          <Markdown class="words" :text="drawn(under)" />
          <TaskConfirm v-if="asking?.id === under.id" :text="t('clickup.talk.ask')" @yes="remove" @no="asking = null" />
          <div v-else-if="under.mine" class="own">
            <button v-if="under.whole" type="button" data-h="btn" data-quiet class="q" @click="edit(under)"><Icon name="pencil" :size="12" />{{ t("common.edit") }}</button>
            <button type="button" data-h="btn" data-quiet class="q" @click="asking = { id: under.id, under: one.id }"><Icon name="trash" :size="12" />{{ t("common.delete") }}</button>
          </div>
        </div>

        <TaskConfirm v-if="asking?.id === one.id" :text="t('clickup.talk.ask')" @yes="remove" @no="asking = null" />
        <div v-else class="own">
          <button type="button" data-h="btn" data-quiet class="q" @click="reply(one)"><Icon name="reply" :size="12" />{{ t("clickup.talk.reply") }}</button>
          <button v-if="one.given" type="button" data-h="btn" data-quiet class="q" :disabled="acting === one.id" @click="act(one.id, () => taskApi.saidResolve(one.id, !one.resolved))"><Icon :name="one.resolved ? 'restart' : 'check'" :size="12" />{{ t(one.resolved ? "clickup.talk.reopen" : "clickup.talk.resolve") }}</button>
          <button v-if="one.mine && one.whole" type="button" data-h="btn" data-quiet class="q" @click="edit(one)"><Icon name="pencil" :size="12" />{{ t("common.edit") }}</button>
          <button v-if="one.mine" type="button" data-h="btn" data-quiet class="q" @click="asking = { id: one.id, under: null }"><Icon name="trash" :size="12" />{{ t("common.delete") }}</button>
        </div>
      </div>
    </div>

    <div class="write">
      <div v-if="editing || draft.under || drafted !== null" class="mode">
        <Icon :name="draft.under && !editing ? 'reply' : 'pencil'" :size="11" />
        <span>{{ editing ? t("clickup.talk.editing") : draft.under ? t("clickup.talk.replying", { who: draft.under.who }) : t(agentKey("mail.agent.drafted", agent)) }}</span>
        <button v-if="editing || draft.under" type="button" data-h="btn" data-quiet class="x" :aria-label="t('common.cancel')" @click="editing ? leaveEdit() : (draft.under = null)"><Icon name="close" :size="10" /></button>
      </div>
      <div v-if="naming && found.length" class="menu" data-h="card" data-cut="6">
        <div data-h="list" role="listbox" :aria-label="t('clickup.talk.name')">
          <div v-for="(person, at) in found" :key="person.id" data-h="row" class="m" role="option" :aria-selected="at === active" :data-sel="at === active ? '1' : undefined" @mousedown.prevent="name(person)" @mousemove="active = at"><Icon name="user" :size="12" />{{ person.name }}</div>
        </div>
      </div>
      <textarea ref="box" v-model="draft.comment" data-h="field" :class="{ tall: draft.comment.length > 120 }" :placeholder="t('clickup.talk.write')" :aria-label="t('clickup.talk.write')" :readonly="drafting" @input="look" @click="look" @keydown="onKey" @blur="naming = null" />
      <p v-if="problem" class="failed" role="alert">{{ problem }}</p>
      <div class="foot">
        <button type="button" data-h="btn" data-quiet class="i" :disabled="!people.length || drafting" :aria-label="t('clickup.talk.name')" :title="t('clickup.talk.name')" @mousedown.prevent @click="sign"><Icon name="at" :size="13" /></button>
        <button v-if="canDraft && !editing" type="button" data-h="btn" class="t" data-tone="claude" @click="write">
          <Spinner v-if="drafting" :size="11" /><AgentMark v-else :agent="agent" :size="12" />{{ drafting ? t("common.cancel") : drafted !== null ? t("clickup.talk.draftAgain") : t(agentKey("mail.agent.write", agent)) }}
        </button>
        <span class="grow" />
        <button type="button" data-h="btn" data-primary class="t" :disabled="!draft.comment.trim() || sending || drafting" :title="sendKeys" @click="send"><Spinner v-if="sending" :size="11" />{{ editing ? t("common.save") : t("clickup.talk.send") }}</button>
      </div>
    </div>
  </div>
</template>

<style scoped src="../reset.css"></style>
<style scoped src="./task.css"></style>
<style scoped>
.tt {
  display: flex;
  flex-direction: column;
  min-height: 0;
  height: 100%;
  font-size: 13px;
}

.flow {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  overscroll-behavior: contain;
  display: flex;
  flex-direction: column;
  gap: 18px;
  padding: 12px 0;
}

.by {
  display: flex;
  align-items: baseline;
  gap: 8px;
}

.by b {
  font-weight: 600;
  color: var(--text-strong);
}

.by span {
  font-size: 12px;
  color: var(--text-faint);
}

.words {
  margin-top: 3px;
  line-height: 1.5;
  overflow-wrap: anywhere;
  color: var(--text-soft);
  -webkit-user-select: text;
  user-select: text;
}

.words.over {
  color: var(--text-faint);
}

.r {
  margin: 10px 0 0 16px;
}

.own {
  display: flex;
  flex-wrap: wrap;
  gap: 4px;
  margin: 5px 0 0 -8px;
}

.q {
  width: auto;
  height: 24px;
  padding: 0 8px;
  display: inline-flex;
  align-items: center;
  gap: 6px;
  font-size: 12px;
  color: var(--text-subtle);
}

.q.older {
  align-self: center;
  flex-shrink: 0;
}

.q.more {
  margin: 6px 0 0 8px;
}

.quiet,
.part-said,
.failed {
  margin: 0;
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 7px;
  font-size: 12.5px;
  line-height: 1.45;
  color: var(--text-subtle);
}

.part-said {
  margin-top: 4px;
  font-size: 12px;
  color: var(--text-faint);
}

.failed {
  color: var(--warn-text);
}

.write {
  position: relative;
  flex-shrink: 0;
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding-top: 10px;
}

.write textarea {
  width: 100%;
  height: 76px;
  padding: 9px 11px;
  font: inherit;
  line-height: 1.5;
  color: var(--ink);
  outline: none;
  resize: none;
  -webkit-user-select: text;
  user-select: text;
}

.write textarea.tall {
  height: 132px;
}

.write textarea::placeholder {
  color: var(--faint);
}

.foot {
  display: flex;
  align-items: center;
  gap: 6px;
}

.foot .grow {
  flex: 1;
}

.i {
  width: 28px;
  height: 28px;
  padding: 0;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  color: var(--muted);
}

.t[data-tone] {
  color: var(--claude-text);
}

.mode {
  display: flex;
  align-items: center;
  gap: 7px;
  min-height: 20px;
  font-size: 12px;
  color: var(--text-subtle);
}

.x {
  width: 20px;
  height: 20px;
  padding: 0;
  display: inline-flex;
  align-items: center;
  justify-content: center;
}

.menu {
  width: 220px;
  padding: 5px;
}

.m {
  display: flex;
  align-items: center;
  height: 28px;
  gap: 9px;
  padding: 0 10px;
  font-size: 12.5px;
  color: var(--text);
}
</style>
