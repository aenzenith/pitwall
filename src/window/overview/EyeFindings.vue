<script setup lang="ts">
/**
 * What a card's second look found, in the call's place of what its agent last said: who wrote and who
 * read, what the change may hold beside the card's own work, what came of the earlier findings, and
 * the new ones to tick. The ticked ones and the user's note go to the card's own session, never by
 * themselves.
 */
import { computed, h, type FunctionalComponent } from "vue";

import AgentMark from "../../components/AgentMark.vue";
import Icon from "../../components/Icon.vue";
import Markdown from "../../components/Markdown.vue";
import Spinner from "../../components/Spinner.vue";
import { duration } from "../../lib/chat/tasks";
import { filesWindowOf, openLine, projectFiles, showFiles } from "../../lib/explorer";
import { agentKey, ago } from "../../lib/format";
import { t } from "../../lib/i18n";
import { composing } from "../../lib/platform";
import { KIND_KEY, type EyeFinding, type EyeRecord } from "../../lib/secondEye";
import { now } from "../../lib/store";
import EyeGoing from "./EyeGoing.vue";
import type { Eye } from "./eye";

const props = defineProps<{ eye: Eye; record: EyeRecord; path: string | null; canDone: boolean; doneBusy: boolean; canSend: boolean; hasSession: boolean; error: string }>();
const emit = defineEmits<{ back: []; done: []; changes: []; leave: [] }>();

const text = computed(() => (props.record.outcome?.kind === "text" ? props.record.outcome.text : null));
const found = computed(() => (props.record.outcome?.kind === "findings" ? props.record.outcome.findings : []));
const count = computed(() => props.eye.picked.length);
const clean = computed(() => text.value === null && !found.value.length && !props.record.earlier.some((each) => each.fixed !== true));
const fixer = computed(() => props.record.writer);

const meta = computed(() => {
  const parts = [t("secondEye.files", { count: props.record.files }), duration(props.record.took)];
  if (props.record.round > 1) parts.unshift(t("secondEye.round", { round: props.record.round }));
  else parts.push(t("secondEye.readOnly"));
  return parts.join(" · ");
});

type Note = { key: string; text: string; tip?: string; warn: boolean };
const notes = computed<Note[]>(() => {
  const { mixed, others, foreign, cut, unnamed, withheld } = props.record.notes;
  const out: Note[] = [];
  if (props.eye.stale) out.push({ key: "stale", text: t(agentKey("secondEye.stale", fixer.value)), warn: true });
  if (mixed.length) out.push({ key: "mixed", text: t("secondEye.mixed", { count: mixed.length }), tip: mixed.join("\n"), warn: true });
  if (others) out.push({ key: "others", text: t("secondEye.others"), warn: true });
  if (foreign) out.push({ key: "foreign", text: t("secondEye.foreign"), warn: true });
  if (cut) out.push({ key: "cut", text: t(agentKey("secondEye.cut", props.record.reader), { count: cut }), warn: true });
  if (unnamed) out.push({ key: "unnamed", text: t("secondEye.unnamed", { count: unnamed }), warn: true });
  if (withheld.length) out.push({ key: "withheld", text: t("secondEye.withheld", { count: withheld.length }), tip: withheld.join("\n"), warn: false });
  return out;
});

const sendLabel = computed(() => {
  if (text.value !== null && !props.record.sent) return t(agentKey("secondEye.sendText", fixer.value));
  if (count.value) return t(agentKey("secondEye.send", fixer.value), { count: count.value });
  return t(agentKey(props.eye.draft.note.trim() ? "secondEye.sendNote" : "secondEye.sendNone", fixer.value));
});
const sendable = computed(() => props.canSend && !props.eye.busy && !props.eye.going && !props.eye.view?.held && ((text.value !== null && !props.record.sent) || count.value > 0 || !!props.eye.draft.note.trim()));

const sentLine = computed(() => {
  const sent = props.record.sent;
  if (!sent) return "";
  const when = ago(sent.at, now.value);
  return sent.ids.length ? t(agentKey("secondEye.sent", fixer.value), { count: sent.ids.length, ago: when }) : t(agentKey("secondEye.sentText", fixer.value), { ago: when });
});

/** What stands between backticks is code. */
const Coded: FunctionalComponent<{ text: string }> = ({ text }) => {
  const cut = text.split("`");
  return cut.length % 2 ? cut.map((each, at) => (at % 2 ? h("code", each) : each)) : text;
};
Coded.props = ["text"];

const place = (finding: EyeFinding): string => (finding.file === null ? "" : finding.line === null ? finding.file : `${finding.file}:${finding.line}`);

/** A finding's line in the project's Files window. */
function open(finding: EyeFinding): void {
  if (!props.path || finding.file === null) return;
  showFiles(props.path);
  const win = filesWindowOf(props.path);
  if (win) win.side = "files";
  openLine(projectFiles(props.path), finding.file, finding.line ?? 1);
  emit("leave");
}

function onEnter(event: KeyboardEvent): void {
  if (composing(event) || !sendable.value) return;
  event.preventDefault();
  void props.eye.send();
}
</script>

<template>
  <div class="fbody" data-hfade>
    <div class="duo">
      <span class="who"><AgentMark :agent="record.writer" :size="13" />{{ t(agentKey("secondEye.wrote", record.writer)) }}</span>
      <Icon name="arrow-right" :size="12" class="to" />
      <span class="who"><AgentMark :agent="record.reader" :size="13" />{{ t(agentKey(record.round > 1 ? "secondEye.readAgain" : "secondEye.readIt", record.reader)) }}</span>
      <span class="sp"></span>
      <span class="meta">{{ meta }}</span>
    </div>

    <div class="scroll selectable">
      <ul v-if="notes.length" class="notes">
        <li v-for="note in notes" :key="note.key" :class="{ warn: note.warn }" :title="note.tip"><Icon name="info" :size="12" /><span>{{ note.text }}</span></li>
      </ul>

      <template v-if="record.earlier.length">
        <div class="label">{{ t("secondEye.earlier", { count: record.earlier.length }) }}</div>
        <template v-for="each in record.earlier" :key="each.id">
          <div v-if="each.fixed" class="find fixed">
            <Icon name="check" :size="13" class="tick" />
            <div>
              <b><Coded :text="each.title" /></b>
              <p>{{ t("secondEye.fixed") }} <Coded :text="each.said" /></p>
            </div>
          </div>
          <label v-else class="find">
            <input type="checkbox" data-h="check" :checked="eye.draft.picked.has(each.id)" @change="eye.toggle(each.id)" />
            <div>
              <span :class="['kind', each.kind]">{{ t(KIND_KEY[each.kind]) }}</span> <b><Coded :text="each.title" /></b>
              <p>{{ t(each.fixed === false ? "secondEye.open" : "secondEye.untold") }} <Coded :text="each.said || each.detail" /></p>
              <button v-if="each.file" type="button" class="at" :title="t('secondEye.openFile')" @click.prevent="open(each)">{{ place(each) }}</button>
            </div>
          </label>
        </template>
      </template>

      <template v-if="text !== null">
        <div class="label">{{ t(agentKey("secondEye.answer", record.reader)) }}</div>
        <p class="hint">{{ t("secondEye.answerHint") }}</p>
        <Markdown :text="text" class="answer" />
      </template>
      <template v-else-if="found.length">
        <div class="label">{{ t(record.round > 1 ? "secondEye.foundNew" : "secondEye.found", { count: found.length }) }}</div>
        <label v-for="each in found" :key="each.id" class="find">
          <input type="checkbox" data-h="check" :checked="eye.draft.picked.has(each.id)" @change="eye.toggle(each.id)" />
          <div>
            <span :class="['kind', each.kind]">{{ t(KIND_KEY[each.kind]) }}</span> <b><Coded :text="each.title" /></b>
            <p v-if="each.detail"><Coded :text="each.detail" /></p>
            <button v-if="each.file" type="button" class="at" :title="t('secondEye.openFile')" @click.prevent="open(each)">{{ place(each) }}</button>
          </div>
        </label>
      </template>
      <p v-else class="proof">{{ t(agentKey(record.round > 1 ? "secondEye.noneNew" : "secondEye.none", record.reader)) }}</p>
    </div>

    <EyeGoing v-if="eye.going" :eye="eye" class="under" />
    <template v-else-if="!clean">
      <label class="field under" data-h="field"><input v-model="eye.draft.note" type="text" maxlength="4000" autocomplete="off" spellcheck="false" :placeholder="t('secondEye.note')" :aria-label="t('secondEye.note')" @keydown.enter="onEnter" /></label>
      <label v-if="canSend && !eye.stale" class="again"><input type="checkbox" data-h="check" :checked="record.again" @change="eye.again(($event.target as HTMLInputElement).checked)" />{{ t("secondEye.again") }}</label>
    </template>

    <p v-if="sentLine" class="said" role="status"><Icon name="check" :size="12" />{{ sentLine }}</p>
    <p v-if="eye.view?.held" class="said" role="status"><Spinner :size="11" />{{ t("secondEye.came.starting") }}</p>
    <p v-if="record.failed && !eye.going" class="bad" role="status">{{ eye.failed }}</p>
    <p v-if="error || eye.error || eye.unsent" class="bad" role="alert">{{ error || eye.error || eye.unsent }}</p>
    <p v-if="!hasSession && !clean" class="hint">{{ t("secondEye.came.noSession") }}</p>

    <div class="acts">
      <button v-if="!clean && canSend && !eye.ended" type="button" class="eb" data-h="btn" :data-tone="fixer" :disabled="!sendable" :aria-busy="eye.busy" @click="eye.send()">
        <Spinner v-if="eye.busy" :size="11" /><AgentMark v-else :agent="fixer" :size="12" />{{ sendLabel }}
      </button>
      <button v-if="eye.ended" type="button" class="eb" data-h="btn" :data-tone="fixer" :disabled="eye.busy" :aria-busy="eye.busy" @click="eye.send(true)">
        <Spinner v-if="eye.busy" :size="11" /><AgentMark v-else :agent="fixer" :size="12" />{{ t("secondEye.resume") }}
      </button>
      <button v-if="(eye.stale || record.sent) && !eye.going && eye.reader" type="button" class="eb" data-h="btn" data-primary :disabled="eye.busy" @click="eye.read"><Icon name="restart" :size="11" />{{ t("secondEye.readOnceMore") }}</button>
      <button type="button" class="eb" data-h="btn" :disabled="!path" @click="emit('changes')"><Icon name="source-control" :size="11" />{{ t("overview.call.changes") }}</button>
      <span class="ends">
        <button type="button" class="eb" data-h="btn" data-ghostbtn @click="emit('back')">{{ t("secondEye.back") }}</button>
        <button type="button" class="eb" data-h="btn" data-tone="run" :disabled="!canDone || doneBusy" :aria-busy="doneBusy" @click="emit('done')">
          <Spinner v-if="doneBusy" :size="11" /><Icon v-else name="check" :size="11" />{{ t(clean ? "secondEye.done" : "secondEye.leave") }}
        </button>
      </span>
    </div>
  </div>
</template>

<style scoped src="./eye.css"></style>

<style scoped>
.fbody {
  flex: 0 1 auto;
  min-height: 0;
  display: flex;
  flex-direction: column;
  padding: 14px 18px 16px;
  font-size: 12.5px;
  line-height: 1.55;
  overflow: hidden;
}

.duo {
  flex-shrink: 0;
  display: flex;
  align-items: center;
  gap: 9px;
  min-width: 0;
}

.who {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  font-weight: 500;
  color: var(--fl-ink);
  white-space: nowrap;
}

.to,
.meta {
  color: var(--fl-label);
}

.meta {
  font-size: 12px;
  white-space: nowrap;
}

.sp {
  flex: 1 1 auto;
}

.scroll {
  flex: 0 1 auto;
  min-height: 0;
  margin: 10px -18px 0 0;
  padding-right: 18px;
  overflow-y: auto;
}

.notes {
  margin: 0 0 4px;
  padding: 0;
  list-style: none;
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.notes li {
  display: flex;
  gap: 7px;
  font-size: 12px;
  color: var(--fl-label);
}

.notes li.warn {
  color: var(--warn-text, var(--warn));
}

.notes :deep(svg) {
  flex-shrink: 0;
  margin-top: 3px;
}

.label {
  margin: 10px 0 2px;
  font-size: 10.5px;
  font-weight: 600;
  letter-spacing: 0.1em;
  text-transform: uppercase;
  color: var(--fl-label);
}

.scroll > .label:first-child {
  margin-top: 0;
}

.find {
  display: grid;
  grid-template-columns: 16px minmax(0, 1fr);
  gap: 11px;
  padding: 9px 0;
  color: var(--fl-ink);
}

.find + .find {
  border-top: 1px solid var(--fl-head-line);
}

.find > input,
.find > .tick {
  margin: 2px 0 0;
}

.tick {
  color: var(--run-text);
}

.find b {
  font-weight: 600;
  overflow-wrap: anywhere;
}

.find p {
  margin: 3px 0 0;
  color: var(--fl-files);
  white-space: pre-line;
  overflow-wrap: anywhere;
}

.find :deep(code) {
  font-family: var(--font-mono);
  font-size: 0.94em;
}

.kind {
  margin-right: 5px;
  font-weight: 600;
  color: var(--fl-label);
}

.kind.error {
  color: var(--crash-text);
}

.kind.risk {
  color: var(--warn-text, var(--warn));
}

.at {
  max-width: 100%;
  margin-top: 3px;
  padding: 0;
  border: 0;
  background: transparent;
  font-family: var(--font-mono);
  font-size: 11.5px;
  color: var(--fl-label);
  text-align: left;
  overflow-wrap: anywhere;
  cursor: pointer;
}

.at:hover {
  color: var(--fl-ink);
  text-decoration: underline;
  text-underline-offset: 2px;
}

.proof {
  margin: 10px 0 0;
  color: var(--fl-files);
}

.hint {
  margin: 4px 0 6px;
  font-size: 12px;
  color: var(--fl-label);
}

.answer {
  font-size: 13px;
  color: var(--fl-ink);
}

.under {
  flex-shrink: 0;
  margin-top: 12px;
}

.again {
  align-self: flex-start;
  flex-shrink: 0;
  display: inline-flex;
  align-items: center;
  gap: 8px;
  margin-top: 10px;
  color: var(--fl-files);
}

.said,
.bad {
  flex-shrink: 0;
  margin: 10px 0 0;
  display: flex;
  align-items: center;
  gap: 7px;
  font-size: 12px;
  color: var(--fl-files);
}

.bad {
  color: var(--crash-text);
}

.acts {
  flex-shrink: 0;
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 6px;
  margin-top: 14px;
}

/* Where a language leaves them no room beside the others, the two go under them together. */
.ends {
  display: flex;
  gap: 6px;
  margin-left: auto;
}
</style>
