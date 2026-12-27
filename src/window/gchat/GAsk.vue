<script setup lang="ts">
// An agent asks to write into Google Chat: who, for which project and card, where, and the words
// themselves, open to correction. Only the user's click here sends them; "Always here" gives that
// chat's agents the right to write unasked (its settings take it back). It takes no keyboard of its
// own accord.
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";

import AgentMark from "../../components/AgentMark.vue";
import Icon from "../../components/Icon.vue";
import { agentKey } from "../../lib/format";
import { askWords, openChat, problemOf, problemText, side } from "../../lib/gchat/store";
import { t } from "../../lib/i18n";
import { fileSize } from "../../lib/mail";
import { api } from "../../lib/store";
import type { GChatAnswer, GChatAsk } from "../../lib/types";
import GAva from "./GAva.vue";

const props = defineProps<{ ask: GChatAsk; /** How many more wait behind it. */ more?: number; /** In a dialog, away from its chat: headed by the chat it goes to, with the ways to open that and to close, which is a no. */ over?: boolean }>();

const text = ref(askWords.get(props.ask.id) ?? props.ask.text);
watch(text, (words) => askWords.set(props.ask.id, words));
const busy = ref(false);
const problem = ref("");
const area = ref<HTMLTextAreaElement | null>(null);

/** Where in the chat it goes: the message it answers, or a thread. */
const place = computed(() => (props.ask.under ? t("gchat.ask.under", { name: props.ask.under }) : props.ask.thread ? t("gchat.ask.inThread") : ""));
/** From which project and card, and where to. */
const where = computed(() => [props.ask.project, props.ask.card ? t("gchat.ask.card", { title: props.ask.card }) : "", place.value].filter(Boolean).join(" · "));
const wants = computed(() => t(agentKey(props.ask.emoji ? "gchat.ask.wantsReact" : "gchat.ask.wants", props.ask.agent)));

const row = computed(() => side.value.rows.find((each) => each.space === props.ask.space) ?? { space: props.ask.space, title: props.ask.title, kind: props.ask.kind });

const pictures = ref<Record<number, string | null>>({});
onMounted(() => {
  fit();
  props.ask.files.forEach((file, at) => {
    if (file.kind.startsWith("image/")) void api.gchatAskPicture(props.ask.id, at).then((src) => (pictures.value[at] = src), () => undefined);
  });
});

function fit(): void {
  if (!area.value) return;
  area.value.style.height = "auto";
  area.value.style.height = `${Math.min(area.value.scrollHeight + 2, 200)}px`;
}

let gone = false;
onBeforeUnmount(() => (gone = true));
/** A click or a key meant for what was there a moment ago (the ask before it, the page it came up
 *  over) answers nothing. */
const SETTLES = 400;
const came = performance.now();
async function answer(with_: GChatAnswer): Promise<void> {
  if (busy.value || performance.now() - came < SETTLES) return;
  busy.value = true;
  problem.value = "";
  try {
    await api.gchatAnswer(props.ask.id, with_);
  } catch (error) {
    if (!gone) problem.value = problemText(problemOf(error));
  } finally {
    if (!gone) busy.value = false;
  }
}
const send = (always: boolean): Promise<void> => answer({ kind: "send", always, ...(props.ask.emoji ? {} : { text: text.value }) });
const refuse = (): Promise<void> => answer({ kind: "refuse", words: "" });

defineExpose({ fit, refuse });
</script>

<template>
  <div class="ask" role="group" :aria-label="t(agentKey(ask.emoji ? 'gchat.ask.reactTitle' : 'gchat.ask.title', ask.agent), { chat: ask.title })">
    <div v-if="over" class="hd">
      <GAva :row="row" :size="36" />
      <span class="tw"><b>{{ ask.title }}</b><small class="src" :title="where"><AgentMark :agent="ask.agent" :size="11" /><span>{{ wants }} · {{ ask.project }}</span></small></span>
      <span v-if="more" class="mo" :title="t('gchat.ask.more', { count: more })">+{{ more }}</span>
      <button type="button" class="ib" data-h="btn" data-quiet :title="t('gchat.ask.openChat')" :aria-label="t('gchat.ask.openChat')" @click="openChat(ask.space)"><Icon name="chat" :size="14" /></button>
      <button type="button" class="ib" data-h="btn" data-quiet :disabled="busy" :title="t('gchat.ask.refuse')" :aria-label="t('gchat.ask.refuse')" @click="refuse"><Icon name="close" :size="13" /></button>
    </div>
    <div v-else class="hd"><small class="src"><AgentMark :agent="ask.agent" :size="12" /><span>{{ wants }} · {{ where }}</span></small><span v-if="more" class="mo" :title="t('gchat.ask.more', { count: more })">+{{ more }}</span></div>
    <small v-if="over && place" class="src"><Icon name="reply" :size="12" /><span>{{ place }}</span></small>
    <div v-if="ask.emoji" class="big">{{ ask.emoji }}</div>
    <textarea v-else ref="area" v-model="text" data-h="field" class="tx" rows="2" :aria-label="t('gchat.ask.text')" @input="fit"></textarea>
    <div v-if="ask.files.length" class="fs">
      <span v-for="(file, at) in ask.files" :key="at" class="f" data-h="card" data-cut="4"><img v-if="pictures[at]" :src="pictures[at] ?? ''" alt="" /><Icon v-else name="file" :size="13" />{{ file.name }}<small>{{ fileSize(file.size) }}</small></span>
    </div>
    <p v-if="ask.everyone" class="warn"><Icon name="info" :size="12" />{{ t("gchat.ask.everyone") }}</p>
    <p v-if="problem" class="warn bad" role="alert">{{ problem }}</p>
    <div class="ab">
      <button type="button" data-h="btn" data-cut="3" :disabled="busy" @click="refuse">{{ t("gchat.ask.refuse") }}</button>
      <button v-if="ask.always" type="button" data-h="btn" data-cut="3" :disabled="busy" :title="t('gchat.ask.alwaysHint')" @click="send(true)">{{ t("gchat.ask.always") }}</button>
      <button type="button" data-h="btn" data-primary data-cut="3" :disabled="busy || (!ask.emoji && !text.trim() && !ask.files.length)" @click="send(false)"><Icon name="send" :size="12" />{{ t("gchat.ask.send") }}</button>
    </div>
  </div>
</template>

<style scoped src="../mail/reset.css"></style>
<style scoped>
.ask {
  display: flex;
  flex-direction: column;
  gap: 12px;
  padding: 14px;
}
.hd {
  display: flex;
  align-items: center;
  gap: 10px;
}
.tw,
.hd > .src {
  flex: 1;
  min-width: 0;
}
.tw b {
  display: block;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 13.5px;
  font-weight: 600;
  color: var(--text-strong);
}
.src {
  display: flex;
  align-items: center;
  gap: 6px;
  font-size: 11.5px;
  line-height: 1.5;
  color: var(--text-subtle);
}
.src span {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.mo {
  font-family: var(--font-mono);
  font-size: 11.5px;
  color: var(--text-muted);
}
.ib {
  width: 24px;
  height: 24px;
  flex-shrink: 0;
  display: grid;
  place-items: center;
  padding: 0;
  color: var(--text-muted);
}
/* The dialog's buttons stand in its corner, not in the middle of the picture beside them. */
.ib,
.mo:has(+ .ib) {
  align-self: flex-start;
  margin-top: -10px;
}
.mo:has(+ .ib) {
  line-height: 24px;
}
.ib:last-child {
  margin-right: -10px;
}
.ib + .ib {
  margin-left: -6px;
}
.big {
  font-size: 26px;
  line-height: 1.2;
}
.tx {
  width: 100%;
  min-height: 40px;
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
.fs {
  display: flex;
  flex-wrap: wrap;
  gap: 7px;
}
.f {
  display: inline-flex;
  align-items: center;
  gap: 7px;
  min-height: 28px;
  padding: 3px 9px;
  font-size: 12px;
  color: var(--text-soft);
}
.f img {
  height: 40px;
  max-width: 90px;
  object-fit: contain;
}
.f small {
  font-family: var(--font-mono);
  font-size: 10.5px;
  color: var(--text-faint);
}
.warn {
  display: flex;
  align-items: center;
  gap: 7px;
  margin: 0;
  font-size: 12px;
  color: var(--warn-text, var(--text-soft));
}
.warn.bad {
  color: var(--bad-text);
}
.ab {
  display: flex;
  flex-wrap: wrap;
  justify-content: flex-end;
  align-items: center;
  gap: 8px;
}
.ab button:first-child {
  margin-right: auto;
}
.ab button {
  flex-shrink: 0;
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 26px;
  padding: 0 12px;
  font-size: 12px;
  white-space: nowrap;
  color: var(--text-strong);
}
</style>
