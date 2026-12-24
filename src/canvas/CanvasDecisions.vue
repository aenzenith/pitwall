<script setup lang="ts">
// What a canvas asks, beside it, and the way of the answer: the questions with a control of their
// kind and a note each, a note for all, and the button that sends them; once sent, what was decided
// and where the answer stands (core/canvas.rs: `Stand`). Nothing is sent but by the button or its
// key pressed here.
import { computed, nextTick, onBeforeUnmount, ref } from "vue";

import Collapse from "../components/Collapse.vue";
import { agentKey } from "../lib/format";
import { language, t } from "../lib/i18n";
import { keys } from "../lib/platform";
import { api } from "../lib/store";
import type { CanvasOption, CanvasPick, CanvasQuestion, CanvasView } from "../lib/types";
import { answers, close, decision, draftOf, open, picked, pickRecommended, press, type Tab } from "./desk";

const props = defineProps<{ tab: Tab; view: CanvasView }>();
/** The canvas goes to an option's element. */
const emit = defineEmits<{ go: [anchor: string | undefined] }>();

const root = ref<HTMLElement | null>(null);

const questions = computed(() => props.tab.questions);
const draft = computed(() => draftOf(props.view.id));
const asking = computed(() => open(props.view, draft.value));
const done = computed(() => questions.value.filter((question) => answers(question, draft.value.picks[question.id])).length);
/** Something of the agent's own picks is still to take. */
const suggests = computed(() => questions.value.some((question) => question.recommended !== undefined));
const agent = computed(() => props.view.agent);

function pick(question: CanvasQuestion, option: CanvasOption): void {
  press(question, option, draft.value);
  if (picked(question, option, draft.value)) emit("go", option.anchor);
}

function setPick(question: CanvasQuestion, value: CanvasPick | undefined): void {
  draft.value.error = "";
  if (value === undefined) delete draft.value.picks[question.id];
  else draft.value.picks[question.id] = value;
}

function yesNo(question: CanvasQuestion, value: boolean): void {
  setPick(question, draft.value.picks[question.id] === value ? undefined : value);
}

/** A number as typed, `2,5` too, brought inside its bounds; nothing readable is no answer. */
function setNumber(question: CanvasQuestion, event: Event): void {
  const field = event.target as HTMLInputElement;
  const text = field.value.trim().replace(",", ".");
  const typed = text === "" ? Number.NaN : Number(text);
  const value = Number.isFinite(typed) ? Math.min(question.max ?? Number.MAX_SAFE_INTEGER, Math.max(question.min ?? -Number.MAX_SAFE_INTEGER, typed)) : undefined;
  setPick(question, value);
  field.value = value === undefined ? "" : figure(value);
}

function figure(value: number): string {
  return value.toLocaleString(language.value, { useGrouping: false, maximumFractionDigits: 6 });
}

function recommends(question: CanvasQuestion, option: CanvasOption): boolean {
  return Array.isArray(question.recommended) ? question.recommended.includes(option.id) : question.recommended === option.id;
}

/** The agent's own pick in words, for a question whose control can't mark it. */
function recommendedWords(question: CanvasQuestion): string {
  const value = question.recommended;
  if (typeof value === "boolean") return t(value ? "canvas.answer.yes" : "canvas.answer.no");
  return typeof value === "number" ? [figure(value), question.unit].filter(Boolean).join(" ") : String(value ?? "");
}

/** What was decided, in words; null: nothing. */
function said(question: CanvasQuestion): string | null {
  const value = draft.value.picks[question.id];
  if (!answers(question, value)) return null;
  if (typeof value === "boolean") return t(value ? "canvas.answer.yes" : "canvas.answer.no");
  if (typeof value === "number") return [figure(value), question.unit].filter(Boolean).join(" ");
  const names = (Array.isArray(value) ? value : [value]).map((id) => question.options?.find((option) => option.id === id)?.label ?? id);
  return question.type === "text" ? String(value).trim() : names.join(", ");
}

function addNote(id: string): void {
  draft.value.noting[id] = true;
  void nextTick(() => root.value?.querySelector<HTMLElement>(`[data-note="${id}"]`)?.focus());
}

/* ---------- the way of the answer ---------- */

async function act(run: () => Promise<unknown>): Promise<void> {
  const own = draft.value;
  if (own.busy) return;
  own.busy = true;
  own.error = "";
  try {
    await run();
  } catch (reason) {
    own.error = String(reason);
  } finally {
    own.busy = false;
  }
}

function send(): void {
  const key = props.tab.key;
  if (props.view.stand === "ended")
    void act(async () => {
      await api.canvasResume(props.view.id);
      close(key);
    });
  else if (asking.value) {
    const own = draft.value;
    // Pressed from a field: a number half typed is taken in first (its change comes with the blur).
    if (document.activeElement instanceof HTMLInputElement) document.activeElement.blur();
    void act(async () => {
      const stand = await api.canvasSend(props.view.id, decision(own));
      own.editing = false;
      // It went, or goes by itself: its tab has nothing left to ask. Any other stand needs the user.
      if (stand === "sent" || stand === "dialog" || stand === "starting") close(key);
    });
  }
}

function change(): void {
  // One that is still on its way is taken back; one that went is written again.
  if (props.view.stand === "sent") draft.value.editing = true;
  else void act(() => api.canvasLetGo(props.view.id));
}

const copied = ref(false);
let copiedFor: number | undefined;
function copy(): void {
  void act(async () => {
    if (!(await api.canvasCopy(props.view.id, decision(draft.value)))) return;
    copied.value = true;
    window.clearTimeout(copiedFor);
    copiedFor = window.setTimeout(() => (copied.value = false), 1600);
  });
}
onBeforeUnmount(() => window.clearTimeout(copiedFor));

/** Where the answer stands, in a sentence; none while the user decides. */
const stands = computed(() => {
  switch (props.view.stand) {
    case "dialog":
      return t(agentKey("canvas.stand.dialog", agent.value));
    case "starting":
      return t(agentKey("canvas.stand.starting", agent.value));
    case "ended":
      return t(agentKey("canvas.stand.ended", agent.value));
    case "away":
      return t(agentKey("canvas.stand.away", agent.value));
    case "unheard":
      return t("canvas.stand.unheard");
    case "typed":
      return t(agentKey("canvas.stand.typed", agent.value));
    case "sent":
      return t(agentKey("canvas.sentHint", agent.value));
    case "past":
      return t("canvas.pastHint");
    default:
      return "";
  }
});

/** The list shows what was decided only while this page still holds it. */
const told = computed(() => done.value > 0 || !!draft.value.free.trim() || Object.values(draft.value.notes).some((note) => note.trim()));

defineExpose({
  send,
  /** The keyboard comes here from the canvas, to no control: its keys send, nothing else is pressed. */
  take: () => root.value?.focus(),
  /** A board of the canvas was pressed: its question comes into view. */
  reveal: (id: string) => root.value?.querySelector(`[data-question="${id}"]`)?.scrollIntoView({ block: "nearest", behavior: matchMedia("(prefers-reduced-motion: reduce)").matches ? "auto" : "smooth" }),
});
</script>

<template>
  <aside ref="root" class="decide" tabindex="-1" :aria-label="t('canvas.decisions')">
    <template v-if="asking">
      <div class="head">
        <strong>{{ t(questions.length ? "canvas.decisions" : "canvas.note") }}</strong>
        <span v-if="questions.length" class="count">{{ done }} / {{ questions.length }}</span>
      </div>
      <div class="questions">
        <section v-for="(question, at) in questions" :key="question.id" class="question" :data-question="question.id">
          <span v-if="at" class="between" data-h="rule" aria-hidden="true"></span>
          <span class="no" aria-hidden="true">{{ at + 1 }}</span>
          <div :id="`q-${question.id}`" class="ask">
            <strong>{{ question.title ?? question.question }}</strong>
            <p v-if="question.title">{{ question.question }}</p>
          </div>
          <!-- One choice lies in a list, whose lock goes to the row picked; several are rows of their own. -->
          <div v-if="question.type === 'single' || question.type === 'multi'" class="options" :data-h="question.type === 'single' ? 'list' : undefined" :role="question.type === 'single' ? 'radiogroup' : 'group'" :aria-labelledby="`q-${question.id}`">
            <button
              v-for="option in question.options"
              :key="option.id"
              type="button"
              data-h="row"
              :role="question.type === 'single' ? 'radio' : 'checkbox'"
              :class="['option', { on: picked(question, option, draft) }]"
              :aria-checked="picked(question, option, draft)"
              @click="pick(question, option)"
            >
              <span class="box" data-h="check" aria-hidden="true"></span>
              <span class="label">{{ option.label }}<em v-if="recommends(question, option)">{{ t("canvas.recommended") }}</em></span>
            </button>
          </div>
          <div v-else-if="question.type === 'yesno'" class="line">
            <span data-h="seg" role="group" :aria-labelledby="`q-${question.id}`">
              <button v-for="value in [true, false]" :key="String(value)" type="button" :aria-pressed="draft.picks[question.id] === value" @click="yesNo(question, value)">{{ t(value ? "canvas.answer.yes" : "canvas.answer.no") }}</button>
            </span>
            <em v-if="question.recommended !== undefined">{{ t("canvas.recommendedIs", { value: recommendedWords(question) }) }}</em>
          </div>
          <div v-else-if="question.type === 'number'" class="line">
            <label class="number" data-h="field">
              <input type="text" inputmode="decimal" autocomplete="off" :value="typeof draft.picks[question.id] === 'number' ? figure(draft.picks[question.id] as number) : ''" :aria-labelledby="`q-${question.id}`" @change="setNumber(question, $event)" @keydown.enter="setNumber(question, $event)" />
              <span v-if="question.unit" class="unit">{{ question.unit }}</span>
            </label>
            <em v-if="question.recommended !== undefined">{{ t("canvas.recommendedIs", { value: recommendedWords(question) }) }}</em>
          </div>
          <label v-else class="words" data-h="field">
            <textarea
              rows="2"
              maxlength="4000"
              :value="typeof draft.picks[question.id] === 'string' ? (draft.picks[question.id] as string) : ''"
              :placeholder="recommendedWords(question) || t('canvas.textPlaceholder')"
              :aria-labelledby="`q-${question.id}`"
              spellcheck="false"
              @input="setPick(question, ($event.target as HTMLTextAreaElement).value || undefined)"
            ></textarea>
          </label>
          <Collapse :show="!!draft.noting[question.id]">
            <label class="words note" data-h="field">
              <textarea v-model="draft.notes[question.id]" rows="2" maxlength="4000" :data-note="question.id" :placeholder="t('canvas.notePlaceholder')" :aria-label="t('canvas.notePlaceholder')" spellcheck="false"></textarea>
            </label>
          </Collapse>
          <button v-if="!draft.noting[question.id]" type="button" class="add" @click="addNote(question.id)">{{ t("canvas.addNote") }}</button>
        </section>
      </div>
      <div class="foot ruled">
        <span class="foot-rule" data-h="rule" aria-hidden="true"></span>
        <label class="words" data-h="field">
          <textarea v-model="draft.free" :rows="questions.length ? 2 : 6" maxlength="8000" :placeholder="t('canvas.freePlaceholder')" :aria-label="t('canvas.freePlaceholder')" spellcheck="false" @input="draft.error = ''"></textarea>
        </label>
        <p v-if="draft.error || view.stand === 'failed'" class="wrong" role="alert">{{ draft.error || t("canvas.stand.failed") }}</p>
        <div class="acts">
          <button v-if="suggests" type="button" data-h="btn" data-ghostbtn @click="pickRecommended(questions, draft)">{{ t("canvas.pickRecommended") }}</button>
          <button type="button" data-h="btn" data-primary :data-tone="agent" :disabled="draft.busy" @click="send">{{ t(agentKey("canvas.send", agent)) }}<kbd>{{ keys("mod+Enter") }}</kbd></button>
        </div>
      </div>
    </template>

    <template v-else>
      <div class="head">
        <strong>{{ t(view.stand === "past" ? (view.answered ? "canvas.answered" : "canvas.notAnswered") : view.stand === "sent" ? "canvas.sent" : "canvas.held") }}</strong>
      </div>
      <p class="stands" role="status">{{ stands }}</p>
      <div class="questions told">
        <template v-if="told">
          <div v-for="(question, at) in questions" :key="question.id" class="answer">
            <span class="no" aria-hidden="true">{{ at + 1 }}</span>
            <span :class="['said', { open: said(question) === null }]"><small>{{ question.title ?? question.question }}</small>{{ said(question) ?? t("canvas.answer.undecided") }}<small v-if="draft.notes[question.id]?.trim()">{{ draft.notes[question.id].trim() }}</small></span>
          </div>
          <div v-if="draft.free.trim()" class="answer"><span class="no" aria-hidden="true">+</span><span class="said">{{ draft.free.trim() }}</span></div>
        </template>
      </div>
      <div class="foot">
        <p v-if="draft.error" class="wrong" role="alert">{{ draft.error }}</p>
        <div class="acts">
          <!-- One that stands in the terminal's input is sent there, or cleared there. -->
          <button v-if="view.stand !== 'typed' && view.stand !== 'past'" type="button" data-h="btn" data-ghostbtn :disabled="draft.busy" @click="change">{{ t(view.stand === "sent" ? "canvas.change" : "canvas.takeBack") }}</button>
          <button v-if="view.stand === 'away' || view.stand === 'unheard'" type="button" data-h="btn" data-primary :data-tone="agent" :disabled="draft.busy" @click="copy">{{ t(copied ? "canvas.copied" : "canvas.copy") }}</button>
          <button v-else-if="view.stand === 'ended'" type="button" data-h="btn" data-primary :data-tone="agent" :disabled="draft.busy" @click="send">{{ t("canvas.resume") }}</button>
        </div>
      </div>
    </template>
  </aside>
</template>

<style scoped>
.decide {
  outline: none;
  min-height: 0;
  display: flex;
  flex-direction: column;
  padding: 12px 0 12px;
}

.head {
  flex-shrink: 0;
  display: flex;
  justify-content: space-between;
  padding: 0 16px 10px;
}

.head strong {
  font-weight: 600;
  color: var(--text-strong);
}

.count {
  font-variant-numeric: tabular-nums;
  color: var(--text-subtle);
}

.questions {
  flex: 1 1 auto;
  min-height: 0;
  overflow-y: auto;
  padding: 2px 16px 16px;
}

/* The question's number has a column of its own; everything else of it stands beside that. */
.question {
  position: relative;
  padding-left: 24px;
}

.question + .question {
  margin-top: 16px;
  padding-top: 16px;
}

.between {
  position: absolute;
  top: 0;
  left: 0;
  right: 0;
}

.no {
  flex-shrink: 0;
  width: 24px;
  line-height: 20px;
  font-variant-numeric: tabular-nums;
  color: var(--text-subtle);
}

.question > .no {
  position: absolute;
  left: 0;
}

.ask {
  margin-bottom: 10px;
  line-height: 20px;
  overflow-wrap: anywhere;
}

.ask strong {
  font-size: 13.5px;
  font-weight: 600;
  color: var(--text-strong);
}

.ask p {
  margin: 2px 0 0;
  font-size: 12.5px;
  line-height: 1.5;
  color: var(--text-muted);
}

em {
  font-style: normal;
  font-size: 12px;
  color: var(--claude-text);
}

.options {
  margin: 0 -10px;
}

/* Each of several picked has corners of its own. */
.options[role="group"] {
  display: grid;
  gap: 4px;
}

/* A long choice goes on in the next line: a button's words stay in one unless told. */
.option {
  width: 100%;
  height: auto;
  align-items: flex-start;
  gap: 10px;
  padding: 7px 10px;
  font: inherit;
  line-height: 19px;
  color: var(--text);
  text-align: left;
  white-space: normal;
}

.option.on {
  color: var(--text-strong);
}

.box {
  margin-top: 2px;
}

.label {
  flex: 1 1 auto;
  min-width: 0;
  overflow-wrap: anywhere;
}

.label em {
  margin-left: 8px;
  white-space: nowrap;
}

.line {
  display: flex;
  align-items: center;
  gap: 12px;
}

.number {
  width: 116px;
  box-sizing: border-box;
}

.unit {
  flex-shrink: 0;
  font-size: 12px;
  color: var(--text-subtle);
}

.words {
  display: block;
  height: auto;
  padding: 7px 10px;
}

.words textarea {
  display: block;
  width: 100%;
  resize: none;
  font: inherit;
  font-size: 12.5px;
  line-height: 1.45;
}

.note {
  margin-top: 7px;
}

.add {
  margin-top: 8px;
  padding: 0;
  border: 0;
  background: transparent;
  font: inherit;
  font-size: 12px;
  color: var(--text-subtle);
}

.add:hover {
  color: var(--text-strong);
}

.foot {
  position: relative;
  flex-shrink: 0;
  padding: 0 16px;
}

.ruled {
  padding-top: 12px;
}

.foot-rule {
  position: absolute;
  left: 0;
  right: 0;
  top: 0;
}

.acts {
  display: flex;
  justify-content: flex-end;
  flex-wrap: wrap;
  gap: 8px;
  margin-top: 10px;
}

.acts kbd {
  font: inherit;
  font-size: 11px;
  opacity: 0.65;
}

.wrong {
  margin: 9px 0 0;
  font-size: 12.5px;
  color: var(--bad-text);
}

.stands {
  flex-shrink: 0;
  margin: 0;
  padding: 0 16px 12px;
  color: var(--text-muted);
}

.answer {
  display: flex;
  padding: 9px 0;
  border-bottom: 1px solid var(--line);
}

.said {
  min-width: 0;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}

.said.open {
  color: var(--text-faint);
}

.said small {
  display: block;
  font-size: 12px;
  color: var(--text-subtle);
}
</style>
