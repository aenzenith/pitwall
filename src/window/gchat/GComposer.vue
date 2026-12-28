<script setup lang="ts">
// A chat's box, or a thread's: words with their marks as in Posta's composer, files picked, pasted
// or dropped, an emoji (`:`), a name (`@`), a Meet link, a Drive file, a calendar event, a card or
// a commit of a project's, a take of the user's voice, and an agent's draft, which only fills the
// box. Return sends it, ⇧Return makes a line; ↑ in an empty box changes the last message written.
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";

import AgentMark from "../../components/AgentMark.vue";
import ContextMenu from "../../components/ContextMenu.vue";
import Icon from "../../components/Icon.vue";
import KitSelect from "../../components/KitSelect.vue";
import Spinner from "../../components/Spinner.vue";
import { agentsFor } from "../../lib/agents";
import { voiceUsable } from "../../lib/chat/voice";
import { useVoiceInput } from "../../lib/chat/voiceInput";
import { agentKey } from "../../lib/format";
import { projectOf } from "../../lib/gchat/acts";
import { loadEmojis, searchEmojis, usedEmoji } from "../../lib/gchat/emoji";
import { boxOf, lineOf, nameOf, namingOf, problemOf, problemText, rowOf, say, tried } from "../../lib/gchat/store";
import { boxHtml, customChip, EVERYONE, mentionChip } from "../../lib/gchat/text";
import { t } from "../../lib/i18n";
import { fileSize } from "../../lib/mail";
import { editorHtml } from "../../lib/mailMarkdown";
import { projectAgent } from "../../lib/start";
import { api, snapshot } from "../../lib/store";
import type { Agent, GChatEmoji, GChatHeld, GChatMsg, GChatPerson } from "../../lib/types";
import VoiceModelCard from "../chat/VoiceModelCard.vue";
import VoiceTakeRow from "../chat/VoiceTakeRow.vue";
import MailEditor from "../mail/MailEditor.vue";
import GAva from "./GAva.vue";
import GEmoji from "./GEmoji.vue";
import GInsert from "./GInsert.vue";
import GPop from "./GPop.vue";

const props = defineProps<{ space: string; thread?: string | null; /** What the empty box says. */ hint: string; small?: boolean }>();
const emit = defineEmits<{ sent: []; editLast: [] }>();

const box = computed(() => boxOf(props.space, props.thread));
const row = computed(() => rowOf(props.space));
const editor = ref<InstanceType<typeof MailEditor> | null>(null);
const frame = ref<HTMLElement | null>(null);
const root = ref<HTMLElement | null>(null);
const marks = ref(false);

type Open = "emoji" | "names" | "words" | "meet" | "card" | "commit" | "draft" | null;
const open = ref<Open>(null);
const anchor = ref<HTMLElement | null>(null);
function toggle(what: Open, event?: Event): void {
  if (open.value === what) return shut();
  editor.value?.keep();
  anchor.value = (event?.currentTarget as HTMLElement | undefined) ?? plus.value;
  open.value = what;
}
function shut(): void {
  open.value = null;
  editor.value?.focus();
}

/* ---------- its size, as Google counts it ---------- */

const MOST = 32_000;
const bytes = computed(() => new TextEncoder().encode(box.value.text).length);
const tooLong = computed(() => bytes.value > MOST);
const can = computed(() => !tooLong.value && !taking.value && (!!box.value.text.trim() || (!box.value.edit && (!!box.value.files.length || (box.value.forward && !!box.value.quote)))));

/* ---------- names and emojis as they are typed ---------- */

const there = ref<GChatPerson[] | null>(null);
async function readNames(): Promise<void> {
  if (there.value) return;
  try {
    there.value = await api.gchatNamesIn(props.space);
  } catch {
    there.value = [];
  }
}
watch(
  () => props.space,
  () => (there.value = null),
);

const typed = ref("");
const cut = ref(0);
const at = ref(0);
/** Those not in the space yet, and the word they were found for. */
const others = ref<GChatPerson[]>([]);
let othersFor = "";
let othersTimer: ReturnType<typeof setTimeout> | undefined;
let othersAsk = 0;

const fold = (text: string): string => text.toLocaleLowerCase().normalize("NFD").replace(/\p{M}/gu, "").replace(/ı/g, "i");
function fits(person: GChatPerson, word: string): boolean {
  if (!word) return true;
  const name = fold(person.name);
  return name.startsWith(word) || name.split(/\s+/).some((part) => part.startsWith(word)) || fold(person.email ?? "").startsWith(word);
}
type Pick = { key: string; person?: GChatPerson; everyone?: boolean; add?: boolean; emoji?: string; custom?: GChatEmoji; label: string; note?: string };
const many = computed(() => row.value?.kind === "space" || row.value?.kind === "group");
const picks = computed<Pick[]>(() => {
  if (open.value === "names") {
    const word = fold(typed.value.trim());
    const out: Pick[] = (there.value ?? []).filter((person) => fits(person, word)).slice(0, 7).map((person) => ({ key: person.user, person, label: person.name, note: person.app ? t("gchat.msg.app") : undefined }));
    if (many.value && (!word || "all".startsWith(word))) out.push({ key: EVERYONE, everyone: true, label: "@all", note: t("gchat.box.everyone") });
    const inside = new Set((there.value ?? []).map((person) => person.user));
    // Found for a word typed on since: only who fits what stands there now, since a pick adds them.
    for (const person of others.value) if (!inside.has(person.user) && (othersFor === typed.value || fits(person, word))) out.push({ key: person.user, person, add: true, label: person.name || (person.email ?? ""), note: t("gchat.box.addToSpace") });
    return out;
  }
  if (open.value === "words") return searchEmojis(typed.value).slice(0, 8).map(([emoji, name]) => ({ key: emoji, emoji, label: name }));
  return [];
});

function onCaret(): void {
  const list = open.value === "names" || open.value === "words";
  if (open.value && !list) return;
  const before = editor.value?.before() ?? "";
  const name = /(?:^|[\s(\u00a0])@([\p{L}\p{N}._-]*(?: [\p{L}\p{N}._-]+)?)$/u.exec(before);
  const emoji = name ? null : /(?:^|[\s(\u00a0]):([\p{L}\p{N}_+-]{2,24})$/u.exec(before);
  const found = name ?? emoji;
  if (!found) {
    if (list) open.value = null;
    return;
  }
  const word = found[1];
  if (word !== typed.value || !list) at.value = 0;
  typed.value = word;
  cut.value = word.length + 1;
  if (name) void readNames();
  else void loadEmojis();
  open.value = name ? "names" : "words";
  anchor.value = root.value;
  clearTimeout(othersTimer);
  const mine = ++othersAsk;
  if (!name || word.length < 2 || row.value?.kind !== "space") {
    others.value = [];
    return;
  }
  othersTimer = setTimeout(() => {
    void api.gchatPeople(word).then((list) => mine === othersAsk && came(word, list), () => mine === othersAsk && came(word, []));
  }, 260);
}
function came(word: string, list: GChatPerson[]): void {
  const on = picks.value[at.value]?.key;
  othersFor = word;
  others.value = list.filter((person) => !person.app).slice(0, 4);
  // The row Return would take stays the one it was.
  at.value = Math.max(0, picks.value.findIndex((pick) => pick.key === on));
}

async function take(pick: Pick | undefined): Promise<void> {
  if (!pick) return;
  open.value = null;
  if (pick.emoji) {
    usedEmoji(pick.emoji);
    editor.value?.insert(pick.emoji, cut.value);
  } else if (pick.everyone) editor.value?.insert(`${mentionChip(EVERYONE, "all")}\u00a0`, cut.value);
  else if (pick.person) {
    const person = pick.person;
    editor.value?.insert(`${mentionChip(person.user, person.name || (person.email ?? ""))}\u00a0`, cut.value);
    if (pick.add) {
      if (await tried(() => api.gchatMemberAdd(props.space, [person.user]))) {
        there.value = null;
        say(t("gchat.info.added"));
      }
    }
  }
}

/* ---------- keys ---------- */

function heard(event: KeyboardEvent): boolean {
  // A take stands in the box's place: nothing is typed under it nor sent (Esc is the voice's own).
  if (myTake.value) {
    if (event.key !== "Tab" && !event.metaKey && !event.ctrlKey) event.preventDefault();
    return true;
  }
  const list = (open.value === "names" || open.value === "words") && picks.value.length > 0;
  const own = (): boolean => {
    event.preventDefault();
    event.stopPropagation();
    return true;
  };
  if (list) {
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      at.value = (at.value + (event.key === "ArrowDown" ? 1 : -1) + picks.value.length) % picks.value.length;
      return own();
    }
    if (event.key === "Enter" || event.key === "Tab") {
      void take(picks.value[at.value]);
      return own();
    }
  }
  if (event.key === "Enter" && !event.shiftKey && !event.altKey) {
    void send();
    return own();
  }
  if (event.key === "Escape") {
    if (open.value) open.value = null;
    else if (box.value.edit) leaveEdit();
    else if (box.value.quote) dropQuote();
    else return false;
    return own();
  }
  if (event.key === "ArrowUp" && !box.value.text && !box.value.files.length && !box.value.edit) {
    emit("editLast");
    return own();
  }
  return false;
}

/* ---------- sending ---------- */

const saving = ref(false);
async function send(): Promise<void> {
  if (!can.value || saving.value) return;
  const held = box.value;
  if (held.edit) {
    const { name } = held.edit;
    const { text } = held;
    if (text.trim() === held.edit.text.trim()) return leaveEdit();
    saving.value = true;
    const went = await tried(() => api.gchatEdit(name, text));
    saving.value = false;
    if (!went || held.edit?.name !== name) return;
    if (held.text === text) leaveEdit();
    // Typed on while it was saved: that isn't saved yet.
    else held.edit = { ...held.edit, text };
    return;
  }
  const was = { text: held.text, files: held.files, quote: held.quote, forward: held.forward };
  Object.assign(held, { text: "", files: [], quote: null, forward: false });
  open.value = null;
  emit("sent");
  try {
    await api.gchatSend({ id: crypto.randomUUID(), space: props.space, ...(props.thread ? { thread: props.thread } : {}), text: was.text, files: was.files.map((file) => file.token), ...(was.quote ? { quote: was.quote.name, forward: was.forward } : {}) });
  } catch (error) {
    // What was typed meanwhile stays under what comes back.
    held.text = [was.text, held.text].filter(Boolean).join("\n\n");
    held.files = [...was.files, ...held.files];
    if (was.quote && (was.forward || !held.quote)) Object.assign(held, { quote: was.quote, forward: was.forward });
    say(problemText(problemOf(error)));
  }
}

/** What was written before comes back, once: an edit being saved is left by its own end. */
function leaveEdit(): void {
  if (!box.value.edit || saving.value) return;
  box.value.edit = null;
  box.value.text = box.value.before;
  box.value.before = "";
  void nextTick(() => editor.value?.focus());
}

function dropQuote(): void {
  box.value.quote = null;
  box.value.forward = false;
}

/* ---------- files ---------- */

const taking = ref(0);
const pictures = ref<Record<string, string | null>>({});
function hold(files: GChatHeld[]): void {
  box.value.files = [...box.value.files, ...files];
}
watch(
  () => box.value.files.map((file) => file.token).join(),
  () => {
    for (const file of box.value.files) {
      if (!file.kind.startsWith("image/") || file.token in pictures.value) continue;
      pictures.value[file.token] = null;
      void api.gchatAttachPicture(file.token).then((src) => (pictures.value[file.token] = src), () => undefined);
    }
  },
  { immediate: true },
);
async function pickFiles(): Promise<void> {
  await tried(async () => {
    const { held, left } = await api.gchatAttachPick();
    hold(held);
    tellLeft(left);
  });
  editor.value?.focus();
}
/** The files that weren't taken, by their names. */
function tellLeft(names: string[]): void {
  if (names.length) say(t("gchat.box.left", { names: names.slice(0, 3).join(", ") + (names.length > 3 ? ` +${names.length - 3}` : "") }));
}
const TOO_BIG = 200 * 1024 * 1024;
async function takeFiles(files: File[]): Promise<void> {
  if (box.value.edit) return;
  const left: string[] = [];
  for (const file of files) {
    if (file.size > TOO_BIG) {
      left.push(file.name);
      continue;
    }
    taking.value += 1;
    try {
      const data = await new Promise<string>((done, fail) => {
        const reader = new FileReader();
        reader.onload = () => done(String(reader.result).replace(/^[^,]*,/, ""));
        reader.onerror = () => fail(new Error("refused"));
        reader.readAsDataURL(file);
      });
      hold([await api.gchatAttachBytes(file.name || "image.png", data)]);
    } catch (error) {
      if (problemOf(error) === "tooBig") left.push(file.name);
      else say(problemText(problemOf(error)));
    } finally {
      taking.value -= 1;
    }
  }
  tellLeft(left);
}
function dropFile(file: GChatHeld): void {
  box.value.files = box.value.files.filter((each) => each.token !== file.token);
  void api.gchatAttachDrop(file.token);
}

/* ---------- the "+" menu ---------- */

const plus = ref<HTMLElement | null>(null);
const menu = ref<InstanceType<typeof ContextMenu> | null>(null);
const picking = ref(false);
function openPlus(event: MouseEvent): void {
  editor.value?.keep();
  const at = (event.currentTarget as HTMLElement).getBoundingClientRect();
  menu.value?.show(
    { clientX: at.left, clientY: at.top - 4 },
    [
      { kind: "item", key: "file", label: t("gchat.box.file"), icon: "paperclip", enabled: !box.value.edit, run: () => void pickFiles() },
      { kind: "item", key: "drive", label: t("gchat.box.drive"), icon: "folder", hint: t("gchat.box.driveHint"), run: () => void pickDrive() },
      { kind: "item", key: "meet", label: t("gchat.box.meet"), icon: "video", run: () => void toggle("meet") },
      { kind: "item", key: "calendar", label: t("gchat.box.calendar"), icon: "calendar", hint: t("gchat.box.calendarHint"), run: newEvent },
      { kind: "sep", key: "s" },
      { kind: "item", key: "card", label: t("gchat.box.card"), icon: "board", run: () => void toggle("card") },
      { kind: "item", key: "commit", label: t("gchat.box.commit"), icon: "commit", run: () => void toggle("commit") },
    ],
    true,
  );
}
const safe = (text: string): string => text.replace(/[[\]]/g, "");
async function pickDrive(): Promise<void> {
  picking.value = true;
  try {
    const files = await api.gchatDrive();
    if (files.length) put(files.map((file) => `[${safe(file.name)}](${file.url})`).join("\n"));
  } catch (error) {
    const problem = problemOf(error);
    if (problem !== "cancelled") say(problemText(problem));
  } finally {
    picking.value = false;
  }
}
/** Google Calendar's own form, in the browser: the event is made there, by the user. */
function newEvent(): void {
  void api.openUrl(`https://calendar.google.com/calendar/render?action=TEMPLATE&text=${encodeURIComponent(row.value?.title ?? "")}`);
}
/** Markdown of the app's own making at the caret. */
function put(markdown: string): void {
  // The user went to another chat while it was made: it waits in the box it was asked for.
  if (!editor.value) {
    box.value.text = [box.value.text, markdown].filter(Boolean).join("\n\n");
    return;
  }
  open.value = null;
  editor.value.insert(`${inline(markdown)}\u00a0`, 0);
}
function inline(markdown: string): string {
  const page = document.createElement("div");
  page.innerHTML = editorHtml(markdown);
  return [...page.children].map((line) => (/^(DIV|P)$/.test(line.tagName) ? line.innerHTML : line.outerHTML)).join("<br>") || page.innerHTML;
}

/* ---------- Meet ---------- */

const ACCESS = ["TRUSTED", "OPEN", "RESTRICTED"] as const;
const access = ref<(typeof ACCESS)[number]>("TRUSTED");
const making = ref(false);
async function meet(join: boolean): Promise<void> {
  if (making.value) return;
  making.value = true;
  try {
    const url = await api.gchatMeet(access.value);
    put(`[${url.replace(/^https:\/\//, "")}](${url})`);
    if (join) void api.openUrl(url);
  } catch (error) {
    say(problemText(problemOf(error)));
  } finally {
    making.value = false;
  }
}

/* ---------- an agent's draft ---------- */

const words = ref("");
const draftPath = ref("");
const drafting = ref(false);
const draftProjects = computed(() => [{ value: "", label: t("gchat.draft.noProject"), quiet: true }, ...(snapshot.value?.projects ?? []).map((project) => ({ value: project.path, label: project.name }))]);
const canDraft = computed(() => agentsFor("background").length > 0);
const agent = computed<Agent>(() => {
  const own = projectAgent(snapshot.value?.projects.find((project) => project.path === draftPath.value) ?? null);
  const list = agentsFor("background");
  return draftPath.value && list.includes(own) ? own : (list[0] ?? "claude");
});
function openDraft(event?: Event): void {
  // It would take the place of the message being edited.
  if (box.value.edit) return;
  draftPath.value = projectOf(props.space)?.path ?? "";
  toggle("draft", event);
}
async function draft(): Promise<void> {
  if (drafting.value) return;
  drafting.value = true;
  const held = box.value;
  // An edit begun meanwhile keeps its words: the draft goes to what waits aside.
  const put = (text: string): string => {
    const at = held.edit ? "before" : "text";
    const was = held[at];
    held[at] = text;
    return was;
  };
  try {
    const text = await api.gchatDraft(props.space, props.thread ?? null, draftPath.value || null, words.value.trim());
    const before = put(text);
    words.value = "";
    if (before.trim()) say(t("gchat.draft.placed"), { label: t("gchat.draft.back"), run: () => void put(before) });
    if (box.value === held) shut();
  } catch (error) {
    const problem = problemOf(error);
    if (problem !== "cancelled") say(problemText(problem));
  } finally {
    drafting.value = false;
  }
}

/* ---------- the user's voice ---------- */

let takes = 0;
const TAKE = Number.MIN_SAFE_INTEGER + 1 + (Math.floor(Math.random() * 1e6) + ++takes) * 2;
const mic = ref<HTMLElement | null>(null);
const field = computed<HTMLElement | null>(() => editor.value?.el ?? null);
const chatPrefs = computed(() => snapshot.value?.settings.chat);
const micShown = computed(() => voiceUsable());
const { myTake, recording, rowHints, rowHint, micTitle, takeClock, card: voiceCard, micDown, micMove, micUp, micCancelled, micKey } = useVoiceInput({
  chat: () => TAKE,
  shown: () => micShown.value,
  disabled: () => false,
  // Its words stay in the box: a message to people goes at the user's own Return.
  prefs: () => ({ voiceModel: chatPrefs.value?.voiceModel ?? "small", voiceSend: false, voiceDelay: 0 }),
  prompt: () => row.value?.title ?? "Pitwall",
  field: field as never,
  mic,
  ours: () => !!root.value?.contains(document.activeElement),
  text: () => box.value.text,
  put: (_, text) => (box.value.text = text),
  send: () => undefined,
  say: (text, action) => say(text, action ?? undefined),
});

/** Nothing is pasted or put in unseen either while a take stands over the box. */
function hush(event: Event): void {
  if (!myTake.value) return;
  event.preventDefault();
  event.stopPropagation();
}

/* ---------- what its pane asks of it ---------- */

function start(): void {
  void nextTick(() => editor.value?.focus());
}
defineExpose({
  focus: start,
  quote(msg: GChatMsg): void {
    box.value.quote = msg;
    box.value.forward = false;
    start();
  },
  edit(msg: GChatMsg): void {
    if (saving.value) return;
    if (!box.value.edit) box.value.before = box.value.text;
    box.value.edit = msg;
    box.value.text = msg.text;
    start();
  },
  draft: () => openDraft(),
  files: takeFiles,
});
onMounted(() => void readNames());
onBeforeUnmount(() => {
  clearTimeout(othersTimer);
  if (drafting.value) void api.gchatDraftCancel();
});
const drawn = (markdown: string): string => boxHtml(markdown, namingOf(box.value.edit));
</script>

<template>
  <div ref="root" class="cw">
    <VoiceModelCard v-if="voiceCard" :card="voiceCard" class="vc" />
    <div ref="frame" class="box" data-h="pane" data-plain data-cut="7 7 7 7">
      <div v-if="box.edit || box.quote" class="on">
        <Icon :name="box.edit ? 'pencil' : box.forward ? 'forward' : 'quote'" :size="12" />
        <span class="ot"><b>{{ box.edit ? t("gchat.box.editing") : box.forward ? t("gchat.box.forwarding") : t("gchat.box.quoting", { name: nameOf(box.quote?.user ?? "") }) }}</b><span v-if="box.quote && !box.edit">{{ lineOf(box.quote) }}</span></span>
        <button type="button" class="ib" data-h="btn" data-quiet :title="t('common.cancel')" :aria-label="t('common.cancel')" :disabled="saving" @click="box.edit ? leaveEdit() : dropQuote()"><Icon name="close" :size="11" /></button>
      </div>
      <div v-if="(box.files.length && !box.edit) || taking" class="atts">
        <span v-for="file in box.files" :key="file.token" class="chip" data-h="card" data-cut="4">
          <img v-if="pictures[file.token]" :src="pictures[file.token] ?? ''" alt="" /><Icon v-else name="file" :size="12" /><span>{{ file.name }}</span><small>{{ fileSize(file.size) }}</small>
          <button type="button" class="x" data-h="btn" data-quiet :aria-label="t('gchat.box.dropFile', { name: file.name })" @click="dropFile(file)"><Icon name="close" :size="9" /></button>
        </span>
        <span v-if="taking" class="chip" data-h="card" data-cut="4"><Spinner :size="11" /></span>
      </div>
      <div :class="['ed', { hushed: !!myTake }]" @paste.capture="hush" @beforeinput.capture="hush">
        <MailEditor ref="editor" v-model="box.text" slim :bar="marks" :placeholder="hint" :label="hint" :drawn="drawn" :heard="heard" @files="takeFiles" @caret="onCaret" />
        <VoiceTakeRow v-if="myTake" :take="myTake" :clock="takeClock" :hints="rowHints" :hint="rowHint" />
      </div>
      <div class="tools">
        <button ref="plus" type="button" class="ib" data-h="btn" data-quiet :title="t('gchat.box.add')" :aria-label="t('gchat.box.add')" aria-haspopup="menu" @click="openPlus"><Icon name="plus" :size="16" /></button>
        <button type="button" class="ib" data-h="btn" data-quiet data-sel :aria-pressed="marks" :title="t('gchat.box.marks')" :aria-label="t('gchat.box.marks')" @click="marks = !marks"><Icon name="heading" :size="15" /></button>
        <button type="button" class="ib" data-h="btn" data-quiet :data-sel="open === 'emoji' ? '1' : undefined" :title="t('gchat.box.emoji')" :aria-label="t('gchat.box.emoji')" @click="toggle('emoji', $event)"><Icon name="smile" :size="16" /></button>
        <button v-if="!small" type="button" class="ib" data-h="btn" data-quiet :title="t('gchat.box.file')" :aria-label="t('gchat.box.file')" :disabled="!!box.edit" @click="pickFiles"><Icon name="paperclip" :size="15" /></button>
        <button v-if="!small" type="button" class="ib" data-h="btn" data-quiet :data-sel="open === 'meet' ? '1' : undefined" :title="t('gchat.box.meet')" :aria-label="t('gchat.box.meet')" @click="toggle('meet', $event)"><Icon name="video" :size="16" /></button>
        <button
          v-if="micShown"
          ref="mic"
          type="button"
          class="ib"
          data-h="btn"
          data-quiet
          :data-sel="recording ? '1' : undefined"
          :title="micTitle"
          :aria-label="micTitle"
          @pointerdown="micDown"
          @pointermove="micMove"
          @pointerup="micUp"
          @pointercancel="micCancelled"
          @keydown.enter.prevent="micKey"
          @keydown.space.prevent="micKey"
        >
          <Icon name="mic" :size="15" />
        </button>
        <span v-if="picking" class="hint"><Spinner :size="11" />{{ t("gchat.box.driveOpen") }}</span>
        <span class="grow"></span>
        <small v-if="bytes > MOST - 4000" :class="['cnt', { over: tooLong }]">{{ Math.round((bytes / MOST) * 100) }}%</small>
        <button v-if="canDraft && !box.edit" type="button" class="ab" data-h="btn" data-cut="3" :data-tone="agent === 'claude' ? 'claude' : undefined" :data-sel="open === 'draft' ? '1' : undefined" :title="t(agentKey('gchat.draft.title', agent))" :aria-label="t(agentKey('gchat.draft.title', agent))" @click="openDraft"><Spinner v-if="drafting" :size="11" /><AgentMark v-else :agent="agent" :size="11" /><span v-if="!small">{{ t("gchat.draft.button") }}</span></button>
        <button type="button" class="send" data-h="btn" data-primary data-cut="4" :disabled="!can || saving || !!myTake" :title="t(box.edit ? 'common.save' : 'gchat.box.send')" :aria-label="t(box.edit ? 'common.save' : 'gchat.box.send')" @click="send"><Icon :name="box.edit ? 'check' : 'send'" :size="14" /></button>
      </div>
    </div>

    <GPop v-if="(open === 'names' || open === 'words') && picks.length" :anchor="frame" :w="330" up quiet :label="t(open === 'names' ? 'gchat.box.names' : 'gchat.box.emoji')" @close="open = null">
      <div data-h="list" class="ls" role="listbox">
        <button v-for="(pick, index) in picks" :key="pick.key" type="button" class="r" data-h="row" role="option" tabindex="-1" :aria-selected="index === at" :data-on="index === at ? '1' : undefined" @mousedown.prevent @mouseenter="at = index" @click="take(pick)">
          <GAva v-if="pick.person" :user="pick.person.user" :size="22" /><span v-else-if="pick.emoji" class="em">{{ pick.emoji }}</span><Icon v-else name="users" :size="15" /><span class="nm">{{ pick.label }}</span><small v-if="pick.note">{{ pick.note }}</small>
        </button>
      </div>
    </GPop>
    <GPop v-if="open === 'emoji'" :anchor="anchor" :w="372" up :label="t('gchat.box.emoji')" @close="open = null"><GEmoji @pick="(emoji, custom) => (custom ? editor?.insert(`${customChip(custom.name, custom.picture ?? null, custom.title)}\u00a0`) : editor?.insert(emoji))" /></GPop>
    <GPop v-if="open === 'card' || open === 'commit'" :anchor="plus" :w="430" up :label="t(open === 'card' ? 'gchat.box.card' : 'gchat.box.commit')" @close="shut"><GInsert :space="space" :what="open" @pick="put" /></GPop>
    <GPop v-if="open === 'meet'" :anchor="anchor" :w="372" up :label="t('gchat.box.meet')" @close="shut">
      <div class="form">
        <b class="fh"><Icon name="video" :size="15" />{{ t("gchat.meet.title") }}</b>
        <div class="fr"><span>{{ t("gchat.meet.who") }}</span><div class="seg" data-h="seg" role="radiogroup" :aria-label="t('gchat.meet.who')"><button v-for="each in ACCESS" :key="each" type="button" role="radio" :aria-checked="access === each" :aria-pressed="access === each" :class="{ on: access === each }" @click="access = each">{{ t(`gchat.meet.${each}`) }}</button></div></div>
        <small>{{ t(`gchat.meet.${access}.hint`) }}</small>
        <div class="fr end"><button type="button" class="ab" data-h="btn" data-cut="3" :disabled="making" @click="meet(true)">{{ t("gchat.meet.addJoin") }}</button><button type="button" class="ab" data-h="btn" data-primary data-first data-cut="3" :disabled="making" @click="meet(false)"><Spinner v-if="making" :size="11" />{{ t("gchat.meet.add") }}</button></div>
      </div>
    </GPop>
    <GPop v-if="open === 'draft'" :anchor="anchor" :w="392" up end :label="t(agentKey('gchat.draft.title', agent))" @close="drafting ? undefined : shut()">
      <div class="form">
        <b class="fh"><AgentMark :agent="agent" :size="14" />{{ t(agentKey("gchat.draft.title", agent)) }}</b>
        <textarea v-model="words" data-h="field" data-first class="note" rows="3" maxlength="2000" :placeholder="t('gchat.draft.note')" :aria-label="t('gchat.draft.note')" :disabled="drafting" @keydown.enter.meta.prevent="draft" @keydown.enter.ctrl.prevent="draft"></textarea>
        <div class="fr"><span>{{ t("gchat.draft.project") }}</span><KitSelect :options="draftProjects" :value="draftPath" :label="t('gchat.draft.project')" align="end" class="fs" @pick="draftPath = $event" /></div>
        <small>{{ t(agentKey("gchat.draft.hint", agent)) }}</small>
        <div class="fr end"><button v-if="drafting" type="button" class="ab" data-h="btn" data-cut="3" @click="api.gchatDraftCancel()">{{ t("common.cancel") }}</button><button type="button" class="ab" data-h="btn" data-primary data-cut="3" :disabled="drafting" @click="draft"><Spinner v-if="drafting" :size="11" />{{ t(drafting ? "gchat.draft.busy" : "gchat.draft.go") }}</button></div>
      </div>
    </GPop>
    <ContextMenu ref="menu" />
  </div>
</template>

<style scoped src="../mail/reset.css"></style>
<style scoped>
.cw {
  position: relative;
  flex-shrink: 0;
  padding: 0 14px 14px;
}
.vc {
  margin-bottom: 8px;
}
.box {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 10px 8px 7px 14px;
}
.on {
  display: flex;
  align-items: center;
  gap: 9px;
  font-size: 12px;
  color: var(--text-muted);
}
.ot {
  flex: 1;
  min-width: 0;
  display: flex;
  gap: 8px;
}
.ot b {
  flex-shrink: 0;
  font-weight: 500;
  color: var(--text-soft);
}
.ot span {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.atts {
  display: flex;
  flex-wrap: wrap;
  gap: 7px;
  max-height: 132px;
  overflow: auto;
}
.chip {
  display: inline-flex;
  align-items: center;
  gap: 7px;
  max-width: 260px;
  min-height: 30px;
  padding: 3px 5px 3px 9px;
  font-size: 12px;
  color: var(--text-soft);
}
.chip span {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.chip img {
  max-width: 54px;
  height: 32px;
  object-fit: contain;
}
.chip small {
  flex-shrink: 0;
  font-family: var(--font-mono);
  font-size: 10.5px;
  color: var(--text-faint);
}
.x {
  width: 18px;
  height: 18px;
  flex-shrink: 0;
  display: grid;
  place-items: center;
  padding: 0;
  color: var(--text-faint);
}
.ed {
  position: relative;
  min-height: 21px;
}
/* A take's row stands over the box: its words, its placeholder and its caret are kept there unseen. */
.ed.hushed > :first-child {
  opacity: 0;
  pointer-events: none;
}
.ed :deep(.men) {
  color: var(--run-text);
  font-weight: 500;
}
.ed :deep(.cem img) {
  width: 20px;
  height: 20px;
  vertical-align: -4px;
  object-fit: contain;
}
.tools {
  display: flex;
  align-items: center;
  gap: 2px;
  margin-left: -7px;
}
.grow {
  flex: 1;
}
.ib {
  width: 28px;
  height: 28px;
  flex-shrink: 0;
  display: grid;
  place-items: center;
  padding: 0;
  color: var(--text-muted);
}
.hint {
  display: inline-flex;
  align-items: center;
  gap: 7px;
  margin-left: 8px;
  font-size: 11.5px;
  color: var(--text-subtle);
}
.cnt {
  margin-right: 8px;
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--text-faint);
}
.cnt.over {
  color: var(--bad-text);
}
.ab {
  width: auto;
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 26px;
  padding: 0 10px;
  font-size: 12px;
  white-space: nowrap;
  color: var(--text-soft);
}
.tools .ab {
  margin-right: 6px;
}
.send {
  width: 34px;
  height: 28px;
  display: grid;
  place-items: center;
  padding: 0;
  color: var(--text-strong);
}
.ls {
  display: flex;
  flex-direction: column;
  gap: 1px;
  max-height: 300px;
  overflow: auto;
}
.r {
  flex-shrink: 0;
  display: flex;
  align-items: center;
  gap: 11px;
  height: 34px;
  padding: 0 12px;
  text-align: left;
  font: inherit;
  font-size: 13px;
  color: var(--text);
}
.nm {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.r small {
  flex-shrink: 0;
  font-size: 11.5px;
  color: var(--text-faint);
}
.em {
  width: 22px;
  text-align: center;
  font-family: "Apple Color Emoji", "Segoe UI Emoji", "Noto Color Emoji", sans-serif;
  font-size: 17px;
}
.form {
  display: flex;
  flex-direction: column;
  gap: 11px;
  padding: 10px;
}
.form small {
  font-size: 11.5px;
  line-height: 1.5;
  color: var(--text-subtle);
}
.fh {
  display: flex;
  align-items: center;
  gap: 9px;
  font-size: 13.5px;
  font-weight: 600;
  color: var(--text-strong);
}
.fr {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 12.5px;
  color: var(--text-soft);
}
.fr > span {
  flex: 1;
}
.fr.end {
  justify-content: flex-end;
}
.fs {
  width: 190px;
}
.seg {
  display: inline-flex;
  height: 26px;
}
.seg button {
  padding: 0 10px;
  font-size: 12px;
  color: var(--text-muted);
}
.seg button.on {
  color: var(--text-strong);
}
.note {
  width: 100%;
  padding: 9px 12px;
  font: inherit;
  font-size: 13px;
  line-height: 1.5;
  color: var(--text);
  outline: none;
  resize: none;
  -webkit-user-select: text;
  user-select: text;
}
</style>
