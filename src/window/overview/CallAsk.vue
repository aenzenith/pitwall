<script setup lang="ts">
import { computed, nextTick, onMounted, ref, watch } from "vue";

import Icon from "../../components/Icon.vue";
import Spinner from "../../components/Spinner.vue";
import { t } from "../../lib/i18n";
import { composing, keys } from "../../lib/platform";
import type { Agent } from "../../lib/types";
import type { Ask, AskRow } from "./askCall";

/**
 * What a session waits on, in the call's own look (askCall: a chat's card or a terminal's dialog):
 * its label, its sentence or question, the command and what is said of it, and its choices as rows,
 * each with its digit. ↑/↓ move, 1–9 pick at once (a multiple choice's tick), Return picks the row
 * the keys rest on, Esc is the no (a permission's stop, a question's skip). A row that takes words
 * (a question's own answer, a no told to Claude) is a field, sent with Return. A form of several
 * questions shows them as tabs over the one shown (←/→, Tab and ⇧Tab move between them), Next
 * under it once it has its answer (Return too, in a multiple choice), its answers sent together
 * once each has one.
 */
/** `headed`: false where the call already names the wait over it (a lap's run, its state line).
 * `agent`: whose wait it is, the tone of its Next and Send. */
const props = withDefaults(defineProps<{ ask: Ask; sent: boolean; headed?: boolean; agent?: Agent }>(), { headed: true, agent: "claude" });
const emit = defineEmits<{ pick: [row: AskRow, words: string]; toggle: [row: AskRow]; submit: [words: string]; esc: []; go: [tab: number]; words: [text: string] }>();

const root = ref<HTMLElement | null>(null);
/** The row the keys rest on. */
const at = ref(Math.max(0, Math.min(props.ask.start, props.ask.rows.length - 1)));
/** The words of the row that takes them, and which row's field is open (a "tell" opens when picked). */
const words = ref(props.ask.draft);
watch(words, (text) => emit("words", text));
// A choice picked in place of the words typed takes them out of the field too: what shows is what goes.
watch(
  () => props.ask.draft,
  (text) => (words.value = text),
);
const sendButton = ref<HTMLButtonElement | null>(null);
const telling = ref<string | null>(null);
const fields = ref<HTMLInputElement[]>([]);

const shown = (row: AskRow): boolean => row.input === "free" || telling.value === row.key;

/** A form's single choice keeps its answer (a round mark, the row lit): the keys and the pointer
 * only draw a faint plate where they rest, so that passing over the rows never seems to change it.
 * Elsewhere a pick answers at once, and the row the keys rest on is the lit one. */
const keeps = computed(() => !!props.ask.tabs && !props.ask.multi);
const lit = (index: number): boolean => (keeps.value ? props.ask.rows[index]?.chosen === true : at.value === index);
const pointed = (index: number): boolean => keeps.value && at.value === index && !props.ask.rows[index]?.chosen;

/** The pointer off the rows: the keys back on the answer, unless its words are being typed. */
function leaveRows(): void {
  if (!keeps.value || props.sent || document.activeElement instanceof HTMLInputElement) return;
  const chosen = props.ask.rows.findIndex((row) => row.chosen);
  if (chosen >= 0) at.value = chosen;
}

function focusRoot(): void {
  root.value?.focus({ preventScroll: true });
}

function focusField(row: AskRow): void {
  void nextTick(() => fields.value.find((el) => el.dataset.row === row.key)?.focus({ preventScroll: true }));
}

/** A form whose every question has its answer: the keyboard on its send button. */
function focusStart(): void {
  if (props.ask.tabs && props.ask.ready && !props.sent) void nextTick(() => sendButton.value?.focus({ preventScroll: true }));
  else focusRoot();
}

onMounted(focusStart);
// The answer that completes a form takes the keyboard to its send button, but never out of a field
// being typed in (its first letter completes it: the rest would press the button, or walk to
// another call), nor off a multiple choice's boxes (Space would send where it ticked).
watch(
  () => props.ask.ready,
  (ready) => {
    if (ready && props.ask.tabs && !props.ask.multi && !root.value?.querySelector("input:focus")) focusStart();
  },
);

/** A row chosen (a click, its digit, Return on it). */
function choose(row: AskRow, from: "key" | "click" = "click"): void {
  if (props.sent) return;
  at.value = props.ask.rows.indexOf(row);
  if (row.input === "free") return focusField(row);
  if (props.ask.multi) return emit("toggle", row);
  if (row.input === "tell") {
    telling.value = row.key;
    return focusField(row);
  }
  if (from === "key" && (props.ask.strict || props.ask.points)) return;
  emit("pick", row, "");
}

/** A form's multiple choice done with (Return): on to its Next, from its last question the form
 * sent. False: Return does what it does outside a form. */
function onward(): boolean {
  const ask = props.ask;
  if (!ask.tabs || !ask.multi || !ask.answered || props.sent) return false;
  if (ask.next !== null) goTab(ask.next);
  else if (ask.ready) emit("submit", words.value);
  else return false;
  return true;
}

function send(row: AskRow): void {
  if (props.sent) return;
  if (onward()) return;
  if (props.ask.multi) emit("submit", words.value);
  else if (row.input === "free" && !words.value.trim()) return;
  else {
    emit("pick", row, words.value);
    // A form complete with these words: on to its send button, as with a choice.
    if (props.ask.tabs) void nextTick(() => props.ask.ready && focusStart());
  }
}

function move(delta: number): void {
  const count = props.ask.rows.length;
  if (!count) return;
  at.value = (at.value + delta + count) % count;
  const row = props.ask.rows[at.value];
  if (row.input === "free") focusField(row);
  else focusRoot();
}

/** A form's question to another, by ←/→ or Tab (`delta`), or a click on its tab. */
function goTab(to: number): void {
  const tabs = props.ask.tabs;
  if (!tabs || props.sent) return;
  if (to !== props.ask.tab) emit("go", (to + tabs.length) % tabs.length);
}

function onKey(event: KeyboardEvent): void {
  if (event.defaultPrevented || event.metaKey || event.ctrlKey || event.altKey || composing(event)) return;
  const target = event.target;
  const field = target instanceof HTMLInputElement ? target : null;
  const row = props.ask.rows[at.value];
  let used = true;
  if (props.ask.tabs && (event.key === "Tab" || (!field && (event.key === "ArrowLeft" || event.key === "ArrowRight")))) {
    goTab(props.ask.tab + (event.key === "ArrowLeft" || (event.key === "Tab" && event.shiftKey) ? -1 : 1));
  } else if (field) {
    const own = props.ask.rows.find((each) => each.key === field.dataset.row);
    if (event.key === "Enter" && own) send(own);
    else if (event.key === "Escape") {
      telling.value = null;
      focusRoot();
    } else if ((event.key === "ArrowUp" || event.key === "ArrowDown") && !field.value) move(event.key === "ArrowDown" ? 1 : -1);
    else used = false;
  } else {
    const digit = /^[1-9]$/.test(event.key) ? Number(event.key) : 0;
    const picked = digit ? props.ask.rows.find((each) => each.n === digit) : undefined;
    // A key still held from what stood here before answers nothing.
    if (event.repeat && (digit || event.key === "Enter")) used = true;
    else if (picked) choose(picked, "key");
    else if (event.key === "ArrowDown" || event.key === "ArrowUp") move(event.key === "ArrowDown" ? 1 : -1);
    else if (event.key === "Enter" && row && !(target instanceof HTMLButtonElement)) {
      if (!row.input && onward()) {
        // A form's answered multiple choice: Return is its Next.
      } else if (props.ask.multi && !row.input) emit("toggle", row);
      else if (row.input === "tell" && telling.value === row.key) send(row);
      else if (row.input === "tell" || row.input === "free") choose(row);
      else if (!props.sent && !props.ask.strict) emit("pick", row, "");
    } else if (event.key === " " && props.ask.multi && row && !row.input && !(target instanceof HTMLButtonElement)) emit("toggle", row);
    else if (event.key === "Escape") {
      if (telling.value) telling.value = null;
      else if (!props.sent) emit("esc");
    } else used = false;
  }
  if (used) {
    event.preventDefault();
    event.stopPropagation();
  }
}

const hasDescriptions = computed(() => props.ask.rows.some((row) => !!row.description));
</script>

<template>
  <section ref="root" class="cask" tabindex="-1" :aria-label="ask.head" :aria-busy="sent" @keydown="onKey">
    <div v-if="ask.tabs" class="tabs" data-h="seg" role="tablist">
      <button
        v-for="(each, index) in ask.tabs"
        :key="each.key"
        type="button"
        role="tab"
        tabindex="-1"
        :aria-selected="index === ask.tab"
        :class="['tab', { on: index === ask.tab }]"
        :disabled="sent"
        @click="goTab(index)"
      >
        <span class="tl">{{ each.label }}</span><Icon v-if="each.done" name="check" :size="11" class="done" />
      </button>
    </div>
    <!-- Under a form's tabs the tab names its question: no label over it (the user's word). -->
    <div v-if="!ask.tabs && headed" class="said-h">{{ ask.head }}</div>
    <p v-if="ask.lead" :class="['lead', { question: ask.question }]">{{ ask.lead }}</p>
    <pre v-if="ask.command" class="cmd selectable">{{ ask.command }}</pre>
    <p v-for="note in ask.notes" :key="note" class="note selectable">{{ note }}</p>

    <div v-if="ask.rows.length" :class="['rows', { roomy: hasDescriptions }]" :role="ask.multi ? 'group' : 'listbox'" :aria-label="ask.lead || ask.head" @mouseleave="leaveRows">
      <template v-for="(row, index) in ask.rows" :key="row.key">
        <label v-if="shown(row)" :class="['row', 'field', { on: lit(index), at: at === index, pointed: pointed(index) }]" data-h="field" @pointerdown="at = index">
          <span v-if="ask.multi || keeps" :class="['box', ask.multi ? 'ghost' : 'round']" aria-hidden="true"></span>
          <span class="k">{{ row.n }}</span>
          <input
            ref="fields"
            v-model="words"
            :data-row="row.key"
            class="words"
            type="text"
            spellcheck="false"
            :placeholder="ask.hint(row)"
            :aria-label="row.label"
            :disabled="sent"
            @focus="at = index"
          />
          <Spinner v-if="sent && at === index" :size="11" />
          <span v-else class="enter" aria-hidden="true">↵</span>
        </label>
        <button
          v-else
          type="button"
          data-h="row"
          :class="['row', { on: lit(index), pointed: pointed(index), no: row.deny, ticked: row.checked === true }]"
          :role="ask.multi ? 'checkbox' : 'option'"
          :aria-checked="ask.multi ? row.checked === true : undefined"
          :aria-selected="ask.multi ? undefined : lit(index)"
          :disabled="sent"
          tabindex="-1"
          @mouseenter="at = index"
          @click="choose(row)"
        >
          <span v-if="ask.multi" class="box" aria-hidden="true"><Icon v-if="row.checked" name="check" :size="10" /></span>
          <span v-else-if="keeps" class="box round" aria-hidden="true"></span>
          <span class="k">{{ row.n }}</span>
          <span class="txt">
            <span class="lbl">{{ row.label }}</span>
            <span v-if="row.description" class="desc">{{ row.description }}</span>
          </span>
          <Spinner v-if="sent && at === index" :size="11" class="busy" />
        </button>
      </template>
    </div>

    <div class="foot">
      <!-- A form's Next, but on its last question: Send beside it, quieter, for a form answered whole. -->
      <button v-if="ask.next !== null" type="button" class="next" data-h="btn" data-primary :data-tone="agent" :disabled="sent || !ask.answered" @click="goTab(ask.next)">
        {{ t("setup.next") }}<span class="arrow" aria-hidden="true">→</span>
      </button>
      <button
        v-if="ask.submit"
        ref="sendButton"
        type="button"
        :class="['send', { quiet: ask.next !== null }]"
        data-h="btn"
        :data-primary="ask.next === null ? '' : undefined"
        :data-ghostbtn="ask.next === null ? undefined : ''"
        :data-tone="ask.next === null ? agent : undefined"
        :disabled="sent || !ask.ready"
        @click="emit('submit', words)"
      >
        <Spinner v-if="sent" :size="11" />{{ ask.submit }}
      </button>
      <span class="sp"></span>
      <button type="button" class="esc" data-h="btn" data-ghostbtn :disabled="sent" @click="emit('esc')"><span class="k">{{ keys("Escape") }}</span>{{ ask.esc }}</button>
    </div>
  </section>
</template>

<style scoped>
.cask {
  display: flex;
  flex-direction: column;
  min-height: 0;
  outline: none;
}

/* A form's questions, by their headers: the one shown as a row the keys rest on is drawn, a check
   once one has its answer. The question comes right under them, as under a label. */
.tabs {
  flex-shrink: 0;
  display: flex;
  flex-wrap: wrap;
  gap: 4px;
  margin: -2px 0 0;
}

.tab {
  height: 26px;
  max-width: 180px;
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 0 10px;
  border: 0;
  border-radius: 7px;
  background: transparent;
  color: var(--fl-label);
  font: inherit;
  font-size: 12px;
  cursor: pointer;
}

.tab:hover:not(:disabled) {
  background: var(--fl-row-hover);
  color: var(--fl-ink);
}

.tab.on {
  background: var(--fl-row-on);
  box-shadow: inset 0 0 0 1px var(--fl-row-ring);
  color: var(--fl-ink);
}

.tab:disabled {
  cursor: default;
}

.tl {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.done {
  flex-shrink: 0;
  color: var(--fl-label);
}

.tab.on .done {
  color: var(--fl-ink);
}

.said-h {
  flex-shrink: 0;
  font-size: 10.5px;
  font-weight: 600;
  letter-spacing: 0.1em;
  text-transform: uppercase;
  color: var(--fl-label);
}

:lang(zh) .said-h,
:lang(ja) .said-h {
  letter-spacing: 0.04em;
}

.lead {
  margin: 8px 0 0;
  font-size: 13px;
  line-height: 1.5;
  color: var(--fl-ink);
  overflow-wrap: anywhere;
}

.lead.question {
  font-size: 14px;
  font-weight: 500;
  line-height: 1.45;
}

.cmd {
  flex: 0 1 auto;
  min-height: 0;
  max-height: 168px;
  margin: 10px 0 0;
  padding: 8px 11px;
  overflow: auto;
  border: 1px solid var(--fl-cmd-line);
  border-radius: 8px;
  background: var(--fl-cmd);
  font-family: var(--font-mono);
  font-size: 12px;
  line-height: 1.55;
  color: var(--fl-ink);
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}

.note {
  margin: 8px 0 0;
  font-size: 12px;
  line-height: 1.5;
  color: var(--fl-files);
  overflow-wrap: anywhere;
}

.rows {
  flex-shrink: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
  margin-top: 12px;
}

.row {
  min-height: 36px;
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 0 10px;
  border: 0;
  border-radius: 8px;
  background: transparent;
  color: var(--fl-ink);
  font: inherit;
  text-align: left;
  cursor: pointer;
}

.rows.roomy .row:not(.field) {
  padding-top: 6px;
  padding-bottom: 6px;
}

.row:hover:not(:disabled) {
  background: var(--fl-row-hover);
}

.row.on {
  background: var(--fl-row-on);
  box-shadow: inset 0 0 0 1px var(--fl-row-ring);
}

/* Where the keys rest in a form's single choice, its answer lit elsewhere: a plate, no ring. */
.row.pointed {
  background: var(--fl-row-hover);
}

.row:disabled {
  cursor: default;
}

.row:disabled:not(.on) {
  opacity: 0.55;
}

.k {
  flex-shrink: 0;
  min-width: 18px;
  height: 18px;
  padding: 0 4px;
  box-sizing: border-box;
  border-radius: 5px;
  background: var(--fl-key);
  font-family: var(--font-mono);
  font-size: 10.5px;
  line-height: 18px;
  text-align: center;
  color: var(--fl-label);
}

.row.on .k {
  color: var(--fl-ink);
}

.box {
  flex-shrink: 0;
  width: 14px;
  height: 14px;
  box-sizing: border-box;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border: 1.5px solid var(--fl-box);
  border-radius: 4px;
  color: var(--fl-ink);
}

.row.ticked .box {
  border-color: var(--fl-ink);
}

/* A form's single choice: a round mark, its answer's filled. */
.box.round {
  border-radius: 50%;
}

.row.on .box.round {
  border-color: var(--fl-ink);
}

.row.on .box.round::after {
  content: "";
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: var(--fl-ink);
}

/* A field's place for the box it has none of: its digit stands under the others'. */
.box.ghost {
  visibility: hidden;
}

/* A row is a button, and a button keeps its label on one line (tokens.css): a choice's words wrap
   inside the call instead of running out of it. */
.txt {
  flex: 1 1 auto;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 1px;
  white-space: normal;
}

.lbl {
  font-size: 13px;
  line-height: 1.4;
  overflow-wrap: anywhere;
}

.desc {
  font-size: 11.5px;
  line-height: 1.4;
  color: var(--fl-label);
  overflow-wrap: anywhere;
}

/* A no: the crash's red in its words alone, and only under the pointer. */
.row.no:hover:not(:disabled) .lbl {
  color: var(--crash-text);
}

.busy {
  flex-shrink: 0;
  color: var(--fl-label);
}

.field {
  cursor: text;
}

.words {
  flex: 1 1 auto;
  min-width: 0;
  height: 26px;
  padding: 0;
  border: 0;
  background: transparent;
  color: var(--fl-ink);
  font: inherit;
  font-size: 13px;
  outline: none;
}

.words::placeholder {
  color: var(--fl-label);
}

.enter {
  flex-shrink: 0;
  font-size: 12px;
  color: var(--fl-label);
  opacity: 0;
}

.field.at .enter {
  opacity: 1;
}

.foot {
  flex-shrink: 0;
  display: flex;
  align-items: center;
  gap: 6px;
  margin-top: 12px;
}

.sp {
  flex: 1 1 auto;
}

.send {
  height: 26px;
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 0 11px;
  border: 1px solid var(--fl-send-line);
  border-radius: 7px;
  background: var(--fl-send);
  color: var(--fl-ink);
  font: inherit;
  font-size: 12px;
  cursor: pointer;
}

.send:hover:not(:disabled) {
  background: var(--fl-send-hover);
}

.send:disabled {
  opacity: 0.5;
  cursor: default;
}

/* Send beside a form's Next: its words alone until the pointer is on it. */
.send.quiet {
  border-color: transparent;
  background: transparent;
  color: var(--fl-label);
}

.send.quiet:hover:not(:disabled) {
  background: var(--fl-row-hover);
  color: var(--fl-ink);
}

/* A form's Next: drawn as the row the keys rest on, no colour of its own. */
.next {
  height: 26px;
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 0 10px 0 11px;
  border: 0;
  border-radius: 7px;
  background: var(--fl-row-on);
  box-shadow: inset 0 0 0 1px var(--fl-row-ring);
  color: var(--fl-ink);
  font: inherit;
  font-size: 12px;
  cursor: pointer;
}

.next:hover:not(:disabled) {
  background: var(--fl-send-hover);
}

.next:disabled {
  opacity: 0.5;
  cursor: default;
}

.arrow {
  font-size: 12px;
  line-height: 1;
}

.esc {
  height: 24px;
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 0 6px;
  border: 0;
  border-radius: 6px;
  background: transparent;
  color: var(--fl-label);
  font: inherit;
  font-size: 12px;
  cursor: pointer;
}

.esc:hover:not(:disabled) {
  background: var(--fl-row-hover);
  color: var(--fl-ink);
}

.esc:disabled {
  opacity: 0.5;
  cursor: default;
}

/* The kit's seg, whose height and frame are its row of one line: here its tabs wrap, and it is
   as wide as they are. */
.tabs[data-h] {
  align-self: flex-start;
  max-width: 100%;
  height: auto;
  padding: 0;
}

:root:not(.h-gl) .tabs[data-h] {
  box-shadow: none;
}

/* ---- the HUD kit (lib/hud: `h-gl` on the root) ----
   As the chat's question card: the questions' tabs are the kit's seg, the choices its rows (lit
   under the pointer, locked where the keys rest), a row that takes words its field, Next and Send
   its buttons in the agent's tone, Esc and a Send beside Next its ghost buttons. Their own grounds
   and frames step back. */
:root.h-gl .tab,
:root.h-gl .tab:hover:not(:disabled),
:root.h-gl .tab.on,
:root.h-gl .row,
:root.h-gl .row:hover:not(:disabled),
:root.h-gl .row.on {
  border-color: transparent;
  border-radius: 0;
  background: transparent;
  box-shadow: none;
}

/* The buttons keep their corners, for the keyboard's ring (tokens.css). */
:root.h-gl .next,
:root.h-gl .next:hover:not(:disabled),
:root.h-gl .send,
:root.h-gl .send:hover:not(:disabled),
:root.h-gl .esc,
:root.h-gl .esc:hover:not(:disabled) {
  border-color: transparent;
  background: transparent;
  box-shadow: none;
}

:root.h-gl .row.pointed {
  background: var(--fill);
}

:root.h-gl .box:not(.round) {
  border-radius: 0;
}

:root.h-gl .next[data-tone="claude"],
:root.h-gl .send[data-tone="claude"] {
  color: var(--claude-text);
}

:root.h-gl .next[data-tone="codex"],
:root.h-gl .send[data-tone="codex"] {
  color: var(--codex-text);
}
:root.h-gl .next[data-tone="antigravity"],
:root.h-gl .send[data-tone="antigravity"] {
  color: var(--antigravity-text);
}
</style>
