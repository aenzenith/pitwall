<script setup lang="ts">
// A chat, read and written: its messages under their days, the line where the new ones begin, what
// is on its way out, and its box. The page's middle column and the floating window show it alike.
// Its last message counts as read once it is on screen in a window that has the keyboard.
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";

import Icon from "../../components/Icon.vue";
import Spinner from "../../components/Spinner.vue";
import type { PaneActs } from "../../lib/gchat/acts";
import { asks, boxOf, lookAt, lookAway, me, leaveTalk, olderTalk, openTalk, outbox, problemOf, problemText, readTalk, rowOf, say, side, talks, talkSeen, windowFocused } from "../../lib/gchat/store";
import { lastOf } from "../../lib/gchat/text";
import { t } from "../../lib/i18n";
import { dayLabel } from "../../lib/mail";
import { api, now } from "../../lib/store";
import type { GChatMsg, GChatOut } from "../../lib/types";
import ToEndButton from "../chat/ToEndButton.vue";
import GAsk from "./GAsk.vue";
import GComposer from "./GComposer.vue";
import GMessage from "./GMessage.vue";
import GSending from "./GSending.vue";

const props = defineProps<{ space: string; small?: boolean; /** The layer of its way back to the end: over the page, or over the window it floats in. */ z?: number; /** Another pane stands over it. */ covered?: boolean; /** A message to bring up as it opens. */ at?: string | null }>();
const emit = defineEmits<{ thread: [name: string] }>();

const state = computed(() => talks.get(props.space) ?? null);
const row = computed(() => rowOf(props.space));
const root = ref<HTMLElement | null>(null);
const list = ref<HTMLElement | null>(null);
const inner = ref<HTMLElement | null>(null);
const composer = ref<InstanceType<typeof GComposer> | null>(null);

type Line = { msg: GChatMsg; day: string; fresh: boolean; cont: boolean; loose: boolean; thread: { count: number; last: number; users: string[]; fresh: boolean } | null };
/** Written within this of the one before by the same hand: no second face. */
const NEAR = 5 * 60 * 1000;
const dayKey = (at: number): string => new Date(at).toDateString();

const lines = computed<Line[]>(() => {
  const msgs = state.value?.talk?.msgs ?? [];
  const mark = state.value?.mark ?? 0;
  const heads = new Set(msgs.filter((msg) => !msg.reply).map((msg) => msg.thread));
  const under = new Map<string, NonNullable<Line["thread"]>>();
  for (const msg of msgs) {
    if (!msg.reply || !heads.has(msg.thread) || msg.deleted) continue;
    const info = under.get(msg.thread) ?? { count: 0, last: 0, users: [], fresh: false };
    info.count += 1;
    info.last = Math.max(info.last, msg.at);
    if (!info.users.includes(msg.user)) info.users.push(msg.user);
    if (!msg.mine && mark && msg.at > mark) info.fresh = true;
    under.set(msg.thread, info);
  }
  const out: Line[] = [];
  let newSaid = !mark;
  for (const msg of msgs) {
    if (msg.reply && heads.has(msg.thread)) continue;
    const before = out[out.length - 1];
    const newDay = !before || dayKey(before.msg.at) !== dayKey(msg.at);
    const fresh = !newSaid && msg.at > mark && !msg.mine;
    if (fresh) newSaid = true;
    const thread = msg.reply ? null : (under.get(msg.thread) ?? null);
    out.push({
      msg,
      day: newDay ? dayLabel(msg.at, now.value) : "",
      fresh,
      cont: !newDay && !fresh && !!before && before.msg.user === msg.user && msg.at - before.msg.at < NEAR && !before.thread && !msg.reply && !before.msg.reply && !before.msg.private && !msg.private,
      loose: msg.reply,
      thread,
    });
  }
  return out;
});
const waiting = computed<GChatOut[]>(() => outbox.value.filter((each) => each.space === props.space && !each.thread));
/** Under another pane that one shows it (GAsked): one card, so that words corrected in it are the ones sent. */
const asked = computed(() => (props.covered ? [] : asks.value.filter((ask) => ask.space === props.space)));

/* ---------- where it stands ---------- */

const EDGE = 48;
/** At its end, and kept there as it grows (a picture, a message, the box getting taller) until the
 * user scrolls up. */
let stuck = true;
/** Where it last stood: what lies further from the end without having gone up has only grown. */
let top = 0;
const away = ref(false);
function toEnd(): void {
  anchor = null;
  if (list.value) {
    list.value.scrollTop = list.value.scrollHeight;
    top = list.value.scrollTop;
  }
  stuck = true;
  away.value = false;
}
/** The message new ones begin with, kept where it was put until the user scrolls: pictures over it
 * come in later and are as tall as they are. */
let anchor: HTMLElement | null = null;
function toFresh(): void {
  if (list.value && anchor?.isConnected) list.value.scrollTop = Math.max(0, anchor.offsetTop - 60);
}
function settled(): void {
  anchor = null;
}
/* Older ones are read as the user comes near the top, and while what was read doesn't fill the pane:
 * a page can be a few threads' answers, folded under their first messages. */
const NEAR_TOP = 160;
/** Pages read in one go: Google counts them, so past these the user asks for more. */
const PAGES = 5;
let filling: Promise<void> | null = null;
let jumping = false;
const gaveUp = ref(false);
function fill(): Promise<void> {
  return (filling ??= older().finally(() => (filling = null)));
}
async function older(): Promise<void> {
  const space = props.space;
  for (let page = 0; ; page += 1) {
    const box = list.value;
    if (!box?.clientHeight || jumping || props.space !== space || box.scrollTop >= NEAR_TOP || !state.value?.talk || state.value.talk.end || state.value.older) return;
    gaveUp.value = page >= PAGES;
    if (gaveUp.value) return;
    const from = box.scrollHeight - box.scrollTop;
    const came = await olderTalk(space);
    await nextTick();
    if (!list.value || props.space !== space) return;
    // What was looked at stays where it was as the older ones come in over it.
    list.value.scrollTop = list.value.scrollHeight - from;
    if (!came) {
      gaveUp.value = true;
      return;
    }
  }
}
function onScroll(): void {
  const box = list.value;
  if (!box) return;
  const left = box.scrollHeight - box.scrollTop - box.clientHeight;
  const up = box.scrollTop < top - 1;
  top = box.scrollTop;
  if (left >= EDGE && stuck && !up) return toEnd();
  stuck = left < EDGE;
  away.value = left >= 1;
  if (stuck) read();
  if (box.scrollTop >= NEAR_TOP) gaveUp.value = false;
  else if (!gaveUp.value) void fill();
}

/** Marked unread from a message on: it stays so until something new comes, or it is opened again. */
let held = "";
const lastName = computed(() => lastOf(state.value?.talk?.msgs)?.name ?? "");
watch(
  () => state.value?.talk?.readAt ?? 0,
  (at, before) => {
    if (at < before) held = lastName.value;
  },
);
function read(): void {
  const talk = state.value?.talk;
  const last = lastOf(talk?.msgs);
  if (!talk || !last || !stuck || props.covered || !windowFocused.value || document.hidden || last.at <= talk.readAt || held === last.name || side.value.stand !== "ok") return;
  void api.gchatRead(props.space).catch(() => undefined);
}

let size: ResizeObserver | null = null;
onMounted(() => {
  size = new ResizeObserver(() => {
    if (anchor) toFresh();
    else if (stuck) toEnd();
    if (list.value && list.value.scrollHeight <= list.value.clientHeight && !gaveUp.value) void fill();
  });
  if (inner.value) size.observe(inner.value);
  if (list.value) size.observe(list.value);
});
onBeforeUnmount(() => {
  size?.disconnect();
  leaveTalk(props.space);
  lookAway(props.space);
  talkSeen(own, null);
});
const own = Symbol();
watch([() => props.space, () => props.covered], ([space, covered]) => talkSeen(own, covered ? null : space), { immediate: true });

async function enter(space: string): Promise<void> {
  const wanted = props.at;
  stuck = true;
  anchor = null;
  held = "";
  away.value = false;
  gaveUp.value = false;
  lookAt(space);
  await openTalk(space);
  if (props.space !== space) return;
  await nextTick();
  if (wanted) return jump(wanted);
  const fresh = list.value?.querySelector<HTMLElement>("[data-fresh]");
  if (fresh && list.value && fresh.offsetTop < list.value.scrollHeight - list.value.clientHeight) {
    anchor = fresh;
    toFresh();
    stuck = false;
  } else toEnd();
  read();
  composer.value?.focus();
  // One still under way was the chat's before.
  await filling;
  if (props.space === space && !gaveUp.value) void fill();
}
watch(
  () => props.space,
  (space, before) => {
    if (before) {
      leaveTalk(before);
      lookAway(before);
    }
    void enter(space);
  },
  { immediate: true },
);
watch(
  () => props.at,
  (name) => name && state.value?.talk && void jump(name),
);
watch(lastName, async (name, before) => {
  if (!name || !before) return;
  const last = lastOf(state.value?.talk?.msgs);
  if (last?.mine) stuck = true;
  await nextTick();
  if (stuck) toEnd();
  read();
});
watch([windowFocused, () => props.covered], () => read());
watch(
  () => waiting.value.length + asked.value.length,
  async () => {
    await nextTick();
    if (stuck) toEnd();
  },
);

/** Brings a message up, reading older ones for it some pages back. */
async function jump(name: string): Promise<void> {
  const talk = state.value?.talk;
  const msg = talk?.msgs.find((each) => each.name === name);
  if (msg?.reply && !lines.value.some((line) => line.msg.name === name)) return emit("thread", msg.thread);
  jumping = true;
  try {
    await filling;
    if (await bringUp(name)) return;
  } finally {
    jumping = false;
  }
  say(t("gchat.talk.notHere"));
}
async function bringUp(name: string): Promise<boolean> {
  for (let page = 0; page < 6; page += 1) {
    const found = list.value?.querySelector<HTMLElement>(`[data-msg="${CSS.escape(name)}"]`);
    if (found) {
      stuck = false;
      anchor = null;
      found.scrollIntoView({ block: "center" });
      found.classList.remove("told");
      void found.offsetWidth;
      found.classList.add("told");
      return true;
    }
    if (!state.value?.talk || state.value.talk.end || !(await olderTalk(props.space))) break;
    await nextTick();
  }
  return false;
}

/* ---------- what its messages can do ---------- */

const acts = computed<PaneActs>(() => ({
  thread: (msg) => emit("thread", msg.thread),
  quote: (msg) => composer.value?.quote(msg),
  edit: (msg) => composer.value?.edit(msg),
  // A draft would take the edited message's place.
  draft: boxOf(props.space).edit ? undefined : () => composer.value?.draft(),
}));
function editLast(): void {
  const own = lastOf(lines.value.filter((line) => line.msg.mine && line.msg.user === me.value && !line.msg.deleted && line.msg.text));
  if (own) composer.value?.edit(own.msg);
}

/* ---------- files dropped anywhere on it ---------- */

const dropping = ref(false);
let over = 0;
const hasFiles = (event: DragEvent): boolean => !!event.dataTransfer?.types.includes("Files");
function onDrop(event: DragEvent): void {
  over = 0;
  dropping.value = false;
  if (!hasFiles(event) || event.defaultPrevented) return;
  event.preventDefault();
  void composer.value?.files([...(event.dataTransfer?.files ?? [])]);
}
async function again(): Promise<void> {
  await readTalk(props.space, true);
  await nextTick();
  toEnd();
}
async function signIn(): Promise<void> {
  try {
    await api.gchatSignIn();
  } catch (error) {
    const problem = problemOf(error);
    if (problem !== "cancelled") say(problemText(problem));
  }
}
defineExpose({ jump, focus: () => composer.value?.focus(), files: (files: File[]) => composer.value?.files(files) });
</script>

<template>
  <div ref="root" class="tk" @dragenter="hasFiles($event) && ((over += 1), (dropping = true))" @dragleave="hasFiles($event) && (over -= 1) <= 0 && (dropping = false)" @dragover="hasFiles($event) && $event.preventDefault()" @drop="onDrop" @pointerdown="lookAt(space)">
    <div v-if="side.stand === 'offline'" class="strip" data-h="row" data-state="warn" data-tick="2"><Icon name="wifi-off" :size="14" /><span>{{ t("gchat.talk.offline") }}</span></div>
    <div v-else-if="side.stand === 'expired'" class="strip" data-h="row" data-state="warn" data-tick="2"><Icon name="lock" :size="14" /><span>{{ t("gchat.talk.expired") }}</span><button type="button" class="ab" data-h="btn" data-cut="3" @click="signIn">{{ t("gchat.signInAgain") }}</button></div>
    <div v-else-if="side.stand === 'refused'" class="strip" data-h="row" data-state="warn" data-tick="2"><Icon name="lock" :size="14" /><span>{{ t("gchat.talk.refused") }}{{ side.problem ? ` ${problemText(side.problem)}` : "" }}</span></div>
    <div v-if="row?.offRecord" class="strip soft"><Icon name="clock" :size="13" /><span>{{ t("gchat.talk.offRecord") }}</span></div>
    <div ref="list" class="ml" data-shots role="log" :aria-label="row?.title" @scroll.passive="onScroll" @wheel.passive="settled" @pointerdown="settled" @keydown="settled">
      <div ref="inner" class="mi">
        <p v-if="state?.older" class="mid"><Spinner :size="13" /></p>
        <p v-else-if="state?.talk?.end && lines.length" class="mid">{{ t("gchat.talk.begin") }}</p>
        <div v-else-if="gaveUp && state?.talk && !state.talk.end" class="mid"><button type="button" class="ab" data-h="btn" data-cut="3" @click="fill">{{ t("gchat.older") }}</button></div>
        <div v-if="!state?.talk && state?.loading" class="mid tall"><Spinner :size="16" /></div>
        <div v-else-if="!state?.talk && state?.problem" class="mid tall"><Icon name="info" :size="18" /><span>{{ problemText(state.problem) }}</span><button type="button" class="ab" data-h="btn" data-cut="3" @click="again">{{ t("gchat.again") }}</button></div>
        <div v-else-if="state?.talk && !lines.length" class="mid tall"><Icon name="chat" :size="20" /><span>{{ t("gchat.talk.empty") }}</span></div>
        <template v-for="line in lines" :key="line.msg.name">
          <div v-if="line.day" class="day"><i data-h="rule"></i><span>{{ line.day }}</span><i data-h="rule"></i></div>
          <div v-if="line.fresh" class="day fresh" data-fresh><i data-h="rule" data-tone="claude"></i><span>{{ t("gchat.talk.new") }}</span></div>
          <GMessage :msg="line.msg" :space="space" :cont="line.cont" :small="small" sided :acts="acts" :thread="line.thread" :loose="line.loose" @jump="jump" />
        </template>
        <GSending v-for="each in waiting" :key="each.id" :out="each" :small="small" />
      </div>
    </div>
    <div class="foot"><ToEndButton v-if="away && !covered" :z="z ?? 21" :within="root" @go="toEnd" /></div>
    <div v-for="(ask, at) in asked.slice(0, 1)" :key="ask.id" class="asked" data-h="pane" data-plain data-tone="claude" data-cut="7 7 7 7"><GAsk :ask="ask" :more="asked.length - 1 - at" /></div>
    <GComposer ref="composer" :key="space" :space="space" :hint="t('gchat.box.hint', { chat: row?.title ?? '' })" :small="small" @sent="toEnd" @edit-last="editLast" />
    <div v-if="dropping" class="drop" data-h="pane" data-plain><Icon name="upload" :size="20" /><b>{{ t("gchat.box.drop") }}</b></div>
  </div>
</template>

<style scoped src="../mail/reset.css"></style>
<style scoped>
.tk {
  position: relative;
  flex: 1;
  min-height: 0;
  min-width: 0;
  display: flex;
  flex-direction: column;
}
.ml {
  flex: 1;
  min-height: 0;
  overflow: hidden auto;
}
/* The messages, their days, an agent's ask and the box stand in one column in the middle.
   Where a pane takes its whole place, it keeps its width as it gives that up (GChatView). */
.tk {
  --wide: max(100%, var(--held, 0px));
}
.cw {
  width: min(var(--wide), 888px);
  margin-left: max(0px, (var(--wide) - 888px) / 2);
}
.mi {
  min-width: var(--held, 0);
}
.strip {
  min-width: calc(var(--held, 0px) - 28px);
}
.mi {
  min-height: 100%;
  display: flex;
  flex-direction: column;
  justify-content: flex-end;
  padding: 10px 6px 12px 8px;
}
.mid {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 10px;
  margin: 0;
  padding: 10px;
  font-size: 12px;
  color: var(--text-faint);
}
.mid.tall {
  flex: 1;
  flex-direction: column;
  min-height: 160px;
  font-size: 12.5px;
  text-align: center;
  color: var(--text-subtle);
}
.day {
  width: 100%;
  max-width: 860px;
  margin-inline: auto;
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 10px 14px 6px;
  font-size: 11.5px;
  color: var(--text-faint);
}
.day i {
  flex: 1;
  height: 1px;
}
.day.fresh span {
  font-weight: 600;
  color: var(--claude-text);
}
.strip {
  flex-shrink: 0;
  display: flex;
  align-items: center;
  gap: 10px;
  margin: 0 14px 6px;
  padding: 8px 12px 8px 14px;
  font-size: 12.5px;
  line-height: 1.45;
  color: var(--text-soft);
}
.strip span {
  flex: 1;
}
.strip.soft {
  padding: 2px 14px;
  font-size: 11.5px;
  color: var(--text-subtle);
}
.ab {
  display: inline-flex;
  align-items: center;
  height: 24px;
  padding: 0 11px;
  font-size: 12px;
  white-space: nowrap;
  color: var(--text-soft);
}
.asked {
  flex-shrink: 0;
  max-height: 60%;
  overflow: auto;
  width: min(var(--wide) - 28px, 860px);
  margin: 2px 14px 10px max(14px, (var(--wide) - 860px) / 2);
}
/* The messages' lower edge: the way back to the end stands over its middle. */
.foot {
  position: relative;
  flex-shrink: 0;
  height: 1px;
  margin-top: -1px;
}
.drop {
  position: absolute;
  inset: 8px 12px 12px;
  z-index: 4;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 10px;
  pointer-events: none;
  color: var(--text-strong);
}
</style>
