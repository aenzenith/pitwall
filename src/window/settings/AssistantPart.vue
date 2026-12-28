<script setup lang="ts">
import { computed, onMounted, ref, watch } from "vue";

import AgentMark from "../../components/AgentMark.vue";
import KitSelect, { type KitOption } from "../../components/KitSelect.vue";
import { accountName, accountsOf } from "../../lib/accounts";
import { agentCan, agentName, agentOn } from "../../lib/agents";
import { ASSISTANT_PROMPT_MAX, assistantSettings, useAssistantForm } from "../../lib/assistant";
import { clickupOn } from "../../lib/clickup";
import { compactText, moneyText } from "../../lib/fuel";
import { language, t, type Key } from "../../lib/i18n";
import { gchatOn } from "../../lib/gchat/store";
import { mailOn } from "../../lib/mail";
import { isMac, keys, TERMINAL_MOD } from "../../lib/platform";
import { assistantModelOf, partOf } from "../../lib/agentParts";
import { modelLabel, modelsOf } from "../../lib/start";
import { api, snapshot } from "../../lib/store";
import type { Agent, AssistantAllowWord, AssistantCost, AssistantGroup, AssistantReads, AssistantSettings } from "../../lib/types";
import { AGENT_IDS, isAgent } from "../../lib/types";
import DeltaMark from "../assistant/DeltaMark.vue";
import VoiceSettings, { type VoiceSettingsValue } from "./VoiceSettings.vue";

/**
 * Settings › Asistan (core/assistant.rs; the user's word, 13 Dec): Delta on or off, the agent, the
 * account and the model it runs as, what each kind of its acts may do (ask first on its card, do it
 * by itself, or nothing), what of the integrations it may read (ClickUp, the calendar, mail; each
 * off until the user turns it on, and read only while the integration itself is on), the user's own
 * words under Pitwall's instructions, and its bar. Each change goes to the core at once
 * (`assistant_set`), the prompt as its field is left; this Mac's own.
 */
const emit = defineEmits<{ projects: []; integration: [id: "clickup" | "calendar" | "mail" | "gchat"] }>();

const saved = assistantSettings;
/** Each change goes to the core at once, on top of what was last sent (lib/assistant). */
const { error, sent, put, putSwitch } = useAssistantForm();

/** The prompt as it is typed, sent when its field is left. */
const prompt = ref(saved.value.prompt);
watch(
  () => saved.value.prompt,
  (now) => (prompt.value = now),
);

function setOn(event: Event): void {
  void putSwitch(event, (on) => ({ on }), () => saved.value.on);
}

/** The agents Delta may run as: those that run in a chat of Pitwall's, on or not. */
const AGENTS = computed<Agent[]>(() => AGENT_IDS.filter((agent) => agentCan(agent, "assistant")));

function pickAgent(agent: Agent): void {
  if (agent === saved.value.agent || !agentOn(agent)) return;
  void put({ agent, account: null });
}

/** The agent Delta runs as; none while the settings name a newer Pitwall's agent this version
 * doesn't know (`foreign`): no agent is shown picked and its account and model wait for a pick. */
const known = computed<Agent | null>(() => (isAgent(saved.value.agent) ? saved.value.agent : null));
const foreign = computed<string | null>(() => (known.value ? null : saved.value.agent));
const agent = computed<Agent>(() => known.value ?? "claude");

const accountOptions = computed<KitOption[]>(() =>
  accountsOf(agent.value).map((account) => ({ value: account.main ? "" : account.id, label: account.main ? t("accounts.main") : accountName(account) })),
);
const accountValue = computed(() => saved.value.account ?? "");

function pickAccount(value: string): void {
  void put({ account: value || null });
}

const modelOptions = computed<KitOption[]>(() => [
  { value: "", label: t("assistant.settings.modelDefault") },
  ...modelsOf(agent.value).map((model) => ({ value: model, label: modelLabel(agent.value, model) })),
]);
const modelValue = computed(() => assistantModelOf(saved.value, agent.value) ?? "");

function pickModel(value: string): void {
  const field = partOf(agent.value).assistantModel;
  if (field) void put({ [field]: value || null });
}

const GROUPS: Array<{ id: AssistantGroup; name: Key; hint: Key }> = [
  { id: "tabs", name: "assistant.group.tabs", hint: "assistant.settings.tabsHint" },
  { id: "servers", name: "assistant.group.servers", hint: "assistant.settings.serversHint" },
  { id: "board", name: "assistant.group.board", hint: "assistant.settings.boardHint" },
  { id: "laps", name: "assistant.group.laps", hint: "assistant.settings.lapsHint" },
  { id: "app", name: "assistant.group.app", hint: "assistant.settings.appHint" },
];
const WORDS: Array<{ id: AssistantAllowWord; name: Key }> = [
  { id: "ask", name: "assistant.settings.ask" },
  { id: "self", name: "assistant.settings.self" },
  { id: "off", name: "assistant.settings.off" },
];

/** One row's word, alone: the form puts it on top of what is being sent (lib/assistant). */
function allow(group: AssistantGroup, word: AssistantAllowWord): void {
  if (sent.value.allow[group] !== word) void put({ allow: { [group]: word } });
}

/** The integrations Delta may read, each with whether the integration itself is on (Settings ›
 * Integrations): while it is off Delta reads nothing of it, whatever its switch here says. The
 * calendar is macOS's alone. */
type ReadSource = keyof AssistantReads;
const READS = computed<Array<{ id: ReadSource; name: Key; hint: Key; off: Key; on: boolean }>>(() => [
  { id: "clickup", name: "clickup.name", hint: "settings.assistant.reads.clickupHint", off: "settings.assistant.reads.clickupOff", on: clickupOn(snapshot.value) },
  ...(isMac
    ? [{ id: "calendar" as const, name: "calendar.name" as const, hint: "settings.assistant.reads.calendarHint" as const, off: "settings.assistant.reads.calendarOff" as const, on: snapshot.value?.settings.integrations?.calendar?.on === true }]
    : []),
  { id: "mail", name: "mail.nav", hint: "settings.assistant.reads.mailHint", off: "settings.assistant.reads.mailOff", on: mailOn.value },
  { id: "gchat", name: "gchat.nav", hint: "settings.assistant.reads.gchatHint", off: "settings.assistant.reads.gchatOff", on: gchatOn.value },
]);

function setRead(event: Event, source: ReadSource): void {
  void putSwitch(event, (on) => ({ reads: { [source]: on } }), () => saved.value.reads[source]);
}

function keepPrompt(): void {
  const words = prompt.value.slice(0, ASSISTANT_PROMPT_MAX);
  if (words !== sent.value.prompt) void put({ prompt: words });
}

const KEEPS: Array<{ id: AssistantSettings["keep"]; name: Key }> = [
  { id: "day", name: "assistant.settings.keepDay" },
  { id: "always", name: "assistant.settings.keepAlways" },
];

const callKeys = keys(`${TERMINAL_MOD}+J`);

/* ---------- the morning brief ---------- */

/** `9` → `09:00`, `930` → `09:30`, `9:5` → `09:05`; null when it isn't a time (as the laps' time
 * field reads it, window/laps/WhenField). */
function readTime(text: string): string | null {
  const clean = text.trim();
  let h: number;
  let m: number;
  const colon = /^(\d{1,2})[:.](\d{1,2})$/.exec(clean);
  if (colon) {
    h = Number(colon[1]);
    m = Number(colon[2]);
  } else if (/^\d{1,4}$/.test(clean)) {
    const digits = clean.length <= 2 ? clean.padEnd(clean.length + 2, "0") : clean.padStart(4, "0");
    h = Number(digits.slice(0, -2));
    m = Number(digits.slice(-2));
  } else return null;
  if (h > 23 || m > 59) return null;
  return `${String(h).padStart(2, "0")}:${String(m).padStart(2, "0")}`;
}

const briefBad = ref(false);
/** The time as it is typed: a snapshot meanwhile redraws the part, and would put the saved one back
 * in the field. One that is no time stays as typed, to be put right. */
const typedAt = ref<string | null>(null);

function leaveBriefAt(): void {
  if (!briefBad.value) typedAt.value = null;
}

function setBriefAt(event: Event): void {
  const at = readTime((event.target as HTMLInputElement).value);
  briefBad.value = at === null;
  if (at === null) return;
  typedAt.value = at;
  if (at !== sent.value.brief.at) void put({ brief: { at } });
}

/* ---------- Delta's own spend, read as the part opens (held a minute by the core) ---------- */

const cost = ref<AssistantCost | null>(null);
onMounted(() => {
  api.assistantCost().then(
    (read) => (cost.value = read),
    () => undefined,
  );
});

function costText(part: { tokens: number; cost: number } | undefined): string {
  if (!part || part.tokens === 0) return t("settings.assistant.cost.none");
  return t("settings.assistant.cost.value", { tokens: compactText(part.tokens, language.value), cost: moneyText(part.cost, "USD", language.value) });
}

/** The bar's voice messages, Delta's own (Settings › Terminal › Sohbet's, apart). */
const voiceValue = computed<VoiceSettingsValue>(() => ({
  voiceModel: saved.value.voiceModel,
  voiceSend: saved.value.voiceSend,
  voiceDelay: saved.value.voiceDelay,
  voiceLanguage: saved.value.voiceLanguage,
}));
</script>

<template>
  <div :class="['asst', { off: !saved.on }]" @change.stop>
    <div class="hero">
      <span class="mz"><DeltaMark :agent="agent" :size="48" /></span>
      <div class="hook-text">
        <span class="nm">{{ t("assistant.name") }}</span>
        <small>{{ saved.on ? t("assistant.settings.heroOn", { keys: callKeys }) : t("assistant.settings.heroOff") }}</small>
      </div>
      <span class="sp"></span>
      <input type="checkbox" role="switch" data-h="switch" :checked="saved.on" :aria-label="t('assistant.settings.switch')" @change="setOn" />
    </div>
    <p class="lead">{{ t("assistant.settings.lead") }}</p>
    <p v-if="error" class="err" role="alert">{{ error }}</p>

    <div class="body">
      <div id="as-agent-part" class="section section-label">{{ t("assistant.settings.agentPart") }}</div>
      <div class="rows" role="group" aria-labelledby="as-agent-part">
        <div class="row">
          <span class="name">
            <span id="as-agent">{{ t("assistant.settings.agent") }}</span>
            <small>{{ foreign ? t("assistant.settings.agentForeign", { agent: foreign }) : t("assistant.settings.agentHint") }}</small>
          </span>
          <span data-h="seg" class="seg" role="group" aria-labelledby="as-agent">
            <button v-for="each in AGENTS" :key="each" type="button" :aria-pressed="known === each" :disabled="!agentOn(each)" @click="pickAgent(each)">
              <AgentMark :agent="each" :size="12" />{{ agentName(each) }}
            </button>
          </span>
        </div>
        <div v-if="known" class="row">
          <span class="name"><span>{{ t("assistant.settings.account") }}</span></span>
          <KitSelect class="pick" :options="accountOptions" :value="accountValue" :shown="accountOptions.length ? null : { label: t('accounts.main') }" :label="t('assistant.settings.account')" align="end" @pick="pickAccount" />
        </div>
        <div v-if="known" class="row">
          <span class="name"><span>{{ t("assistant.settings.model") }}</span></span>
          <KitSelect class="pick" :options="modelOptions" :value="modelValue" :label="t('assistant.settings.model')" align="end" @pick="pickModel" />
        </div>
      </div>

      <div id="as-cost-part" class="section section-label">{{ t("settings.assistant.cost.part") }}</div>
      <div class="rows" role="group" aria-labelledby="as-cost-part">
        <div class="row">
          <span class="name">
            <span>{{ t("settings.assistant.cost.today") }}</span>
            <small>{{ t("settings.assistant.cost.todayHint") }}</small>
          </span>
          <span class="always num">{{ cost ? costText(cost.today) : "—" }}</span>
        </div>
        <div class="row">
          <span class="name"><span>{{ t("settings.assistant.cost.week") }}</span></span>
          <span class="always num">{{ cost ? costText(cost.week) : "—" }}</span>
        </div>
      </div>

      <div id="as-allow-part" class="section section-label">{{ t("assistant.settings.allowPart") }}</div>
      <div class="rows" role="group" aria-labelledby="as-allow-part">
        <div class="row">
          <span class="name">
            <span>{{ t("assistant.settings.read") }}</span>
            <small>{{ t("assistant.settings.readHint") }}</small>
          </span>
          <span class="always">{{ t("assistant.settings.always") }}</span>
        </div>
        <div v-for="group in GROUPS" :key="group.id" class="row">
          <span class="name">
            <span :id="`as-${group.id}`">{{ t(group.name) }}</span>
            <small>{{ t(group.hint) }}</small>
          </span>
          <span data-h="seg" class="seg" role="group" :aria-labelledby="`as-${group.id}`">
            <button v-for="word in WORDS" :key="word.id" type="button" :aria-pressed="saved.allow[group.id] === word.id" @click="allow(group.id, word.id)">{{ t(word.name) }}</button>
          </span>
        </div>
      </div>
      <small class="later">{{ t("assistant.settings.allowNote") }}</small>

      <div id="as-reads-part" class="section section-label">{{ t("settings.assistant.reads.part") }}</div>
      <div class="rows" role="group" aria-labelledby="as-reads-part">
        <label v-for="source in READS" :key="source.id" class="row">
          <span class="name">
            <span>{{ t(source.name) }}</span>
            <small>{{ t(source.hint) }}</small>
            <small v-if="!source.on" class="gone">
              {{ t(source.off) }}
              <button type="button" class="link" @click.prevent="emit('integration', source.id)">{{ t("settings.assistant.reads.open") }}</button>
            </small>
          </span>
          <input type="checkbox" role="switch" data-h="switch" :checked="saved.reads[source.id]" @change="setRead($event, source.id)" />
        </label>
      </div>
      <small class="later">{{ t("settings.assistant.reads.note") }}</small>

      <div id="as-prompt-part" class="section section-label">{{ t("assistant.settings.promptPart") }}</div>
      <div class="row top">
        <span class="name">
          <span id="as-prompt">{{ t("assistant.settings.prompt") }}</span>
          <small>{{ t("assistant.settings.promptHint") }}</small>
        </span>
      </div>
      <textarea
        v-model="prompt"
        data-h="field"
        class="ins"
        rows="4"
        spellcheck="false"
        :maxlength="ASSISTANT_PROMPT_MAX"
        :placeholder="t('assistant.settings.promptPlaceholder')"
        aria-labelledby="as-prompt"
        @blur="keepPrompt"
      ></textarea>

      <div id="as-brief-part" class="section section-label">{{ t("settings.assistant.brief.part") }}</div>
      <div class="rows" role="group" aria-labelledby="as-brief-part">
        <label class="row">
          <span class="name">
            <span>{{ t("settings.assistant.brief.on") }}</span>
            <small>{{ t("settings.assistant.brief.onHint") }}</small>
          </span>
          <input
            type="checkbox"
            role="switch"
            data-h="switch"
            :checked="saved.brief.on"
            @change="putSwitch($event, (on) => ({ brief: { on } }), () => saved.brief.on)"
          />
        </label>
        <div :class="['row', { quiet: !saved.brief.on }]">
          <span class="name">
            <span id="as-brief-at">{{ t("settings.assistant.brief.at") }}</span>
            <small :class="{ bad: briefBad }">{{ briefBad ? t("laps.when.badTime") : t("settings.assistant.brief.atHint") }}</small>
          </span>
          <input data-h="field" class="time num" maxlength="5" :value="typedAt ?? sent.brief.at" aria-labelledby="as-brief-at" @input="typedAt = ($event.target as HTMLInputElement).value" @change="setBriefAt" @blur="leaveBriefAt" />
        </div>
      </div>

      <div id="as-bar-part" class="section section-label">{{ t("assistant.settings.barPart") }}</div>
      <div class="rows" role="group" aria-labelledby="as-bar-part">
        <div class="row">
          <span class="name">
            <span>{{ t("assistant.settings.shortcut") }}</span>
            <small>{{ t("assistant.settings.shortcutHint") }}</small>
          </span>
          <kbd class="key">{{ callKeys }}</kbd>
        </div>
        <label class="row">
          <span class="name">
            <span>{{ t("assistant.settings.voice") }}</span>
            <small>{{ t("assistant.settings.voiceHint") }}</small>
          </span>
          <input type="checkbox" role="switch" data-h="switch" :checked="saved.voice" @change="putSwitch($event, (voice) => ({ voice }), () => saved.voice)" />
        </label>
        <div class="row">
          <span class="name">
            <span id="as-keep">{{ t("assistant.settings.keep") }}</span>
            <small>{{ t("assistant.settings.keepHint") }}</small>
          </span>
          <span data-h="seg" class="seg" role="group" aria-labelledby="as-keep">
            <button v-for="each in KEEPS" :key="each.id" type="button" :aria-pressed="saved.keep === each.id" @click="put({ keep: each.id })">{{ t(each.name) }}</button>
          </span>
        </div>
      </div>

      <!-- The bar's voice messages, as the chat's (Settings › Terminal › Sohbet › Sesli mesaj), dimmed
           while the bar has no microphone. -->
      <div id="as-voice-part" class="section section-label">{{ t("chatSurface.settings.voice.title") }}</div>
      <div :class="['rows', { quiet: !saved.voice }]" role="group" aria-labelledby="as-voice-part">
        <VoiceSettings :value="voiceValue" send-hint="assistant.settings.voiceSendHint" delay-hint="assistant.settings.voiceDelayHint" ids="as-voice" @set="put($event)" />
      </div>
      <small class="later">
        {{ t("assistant.settings.folderNote") }}
        <button type="button" class="link" @click="emit('projects')">{{ t("assistant.settings.folderLink") }}</button>
      </small>
    </div>
  </div>
</template>

<style scoped src="./settings.css"></style>
<style scoped>
.asst {
  display: flex;
  flex-direction: column;
  font-size: 13px;
}

.asst.off .body {
  opacity: 0.45;
  pointer-events: none;
}

/* The voice's rows while the bar's microphone is off, and the brief's time while it is off: there,
   unused. */
.rows.quiet,
.row.quiet {
  opacity: 0.45;
  pointer-events: none;
}

.hero {
  display: flex;
  align-items: center;
  gap: 16px;
  padding: 4px 0 6px;
}

.mz {
  width: 48px;
  height: 48px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  flex-shrink: 0;
}

.nm {
  font-size: 17px;
  font-weight: 600;
  color: var(--ink);
}

.hook-text {
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.hook-text small,
.name small {
  font-size: 12px;
  line-height: 1.45;
  color: var(--muted);
}

.name {
  display: flex;
  flex-direction: column;
  gap: 3px;
}

.sp {
  flex: 1;
}

.lead {
  margin: 4px 0 0;
  font-size: 12.5px;
  line-height: 1.5;
  color: var(--muted);
}

.err {
  margin: 8px 0 0;
  font-size: 12.5px;
  color: var(--bad-text);
}

.seg button {
  display: inline-flex;
  align-items: center;
  gap: 6px;
}

.pick {
  width: 220px;
  flex-shrink: 0;
}

/* An integration that is off in Settings › Integrations: Delta reads nothing of it there. */
.name small.gone {
  color: var(--soft);
}

.always {
  font-size: 12px;
  color: var(--muted);
  white-space: nowrap;
}

.num {
  font-variant-numeric: tabular-nums;
}

/* The brief's time, as the laps' time field (laps.css's `.input.num.time`). */
.time {
  width: 62px;
  height: 26px;
  flex-shrink: 0;
  padding: 0 6px;
  font-family: var(--font-mono);
  font-size: 12px;
  text-align: center;
}

.name small.bad {
  color: var(--bad-text);
}

.row.top {
  min-height: 0;
  padding-bottom: 8px;
}

.ins {
  width: 100%;
  box-sizing: border-box;
  min-height: 84px;
  height: auto;
  padding: 10px 12px;
  font: 13px/1.5 var(--font);
  resize: vertical;
}

.later {
  display: block;
  margin-top: 6px;
  font-size: 12px;
  line-height: 1.5;
  color: var(--muted);
}

/* The switcher's keys (Switcher.vue). */
.key {
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--text-muted);
  padding: 1px 5px;
  border: 1px solid var(--line-strong);
  border-radius: 2px;
  background: var(--bg-key);
}

/* A link in the note's flow, as Settings' own (SettingsView's `.link`): words, no plate. */
.link {
  padding: 0;
  border: 0;
  background: transparent;
  font: inherit;
  font-size: 12px;
  color: var(--soft);
  text-decoration: underline;
  text-decoration-color: var(--line);
  text-underline-offset: 3px;
}

.link:hover {
  color: var(--lit);
  text-decoration-color: currentColor;
}
</style>
