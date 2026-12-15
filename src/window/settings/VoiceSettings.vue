<script setup lang="ts">
import { computed, onMounted, ref } from "vue";

import KitSelect, { type KitOption } from "../../components/KitSelect.vue";
import Spinner from "../../components/Spinner.vue";
import { cancelDownload, downloadModel, megabytes, modelBytes, refreshVoice, useVoice, voice, voiceUsable, type DownloadProblem, type VoiceModel } from "../../lib/chat/voice";
import { VOICE_DELAYS, voiceDelayOf } from "../../lib/chat/wire";
import { language, LANGUAGES, languageName, t, type Key } from "../../lib/i18n";
import { keys } from "../../lib/platform";
import { api } from "../../lib/store";

/**
 * A surface's voice messages in Settings, as Settings › Terminal › Sohbet › Sesli mesaj has them
 * (ChatSection): the model, whether the text goes by itself and after how long, the language
 * spoken, the shortcut and the models on this machine. Settings › Asistan's own for Delta's bar
 * (the user's word, 13 Dec: "aynı terminal sohbet ayarlarındaki gibi"); each change goes up as a
 * patch (`set`), the page sending it to the core. The models are this machine's, the chat's too.
 */
export type VoiceSettingsValue = { voiceModel: VoiceModel; voiceSend: boolean; voiceDelay: number; voiceLanguage: string };

const props = defineProps<{
  value: VoiceSettingsValue;
  /** The words under "send by itself" and the wait, in the surface's own (its box, its bar). */
  sendHint: Key;
  delayHint: Key;
  /** The ids its labels are named by, one surface's apart from another's. */
  ids: string;
}>();
const emit = defineEmits<{ set: [patch: Partial<VoiceSettingsValue>] }>();

useVoice();
onMounted(() => void refreshVoice());

const VOICE_MODELS: Array<{ id: VoiceModel; name: Key }> = [
  { id: "small", name: "chatSurface.settings.voice.small" },
  { id: "large", name: "chatSurface.settings.voice.large" },
];
const DOWNLOAD_PROBLEMS: Record<DownloadProblem, Key> = {
  network: "chatInput.voice.download.network",
  http: "chatInput.voice.download.http",
  size: "chatInput.voice.download.size",
  hash: "chatInput.voice.download.size",
  write: "chatInput.voice.download.write",
};

const supported = computed(() => voiceUsable());
const size = (model: VoiceModel): string => megabytes(modelBytes(model), language.value);

/** whisper's code for each of the app's languages, after the app's own. */
const languageOptions = computed<KitOption[]>(() => [
  { value: "app", label: t("chatSurface.settings.voice.languageApp", { language: languageName(language.value) }) },
  ...LANGUAGES.map((each) => ({ value: each.code === "zh-Hans" ? "zh" : each.code, label: languageName(each.code) })),
]);

/** The wait before a take's text goes: none, or so many seconds in the window's own numbers. */
const delayName = (ms: number): string =>
  ms ? t("chatSurface.settings.voice.seconds", { n: new Intl.NumberFormat(language.value, { maximumFractionDigits: 1 }).format(ms / 1000) }) : t("chatSurface.settings.voice.delayNow");
const shownDelay = computed(() => voiceDelayOf(props.value.voiceDelay));

/** The models on this machine, and the one picked even when it isn't. */
const voiceRows = computed(() =>
  VOICE_MODELS.filter((each) => each.id === props.value.voiceModel || voice.status?.models.some((m) => m.model === each.id && m.ready)).map((each) => {
    const ready = !!voice.status?.models.find((m) => m.model === each.id)?.ready;
    const fetching = voice.download?.model === each.id ? voice.download : null;
    const problem = voice.downloadFailed?.model === each.id ? voice.downloadFailed.problem : null;
    return { ...each, ready, fetching, problem };
  }),
);

const deleting = ref<VoiceModel | null>(null);
const error = ref("");

async function deleteModel(model: VoiceModel): Promise<void> {
  deleting.value = model;
  error.value = "";
  try {
    await api.voiceDelete(model);
  } catch (reason) {
    error.value = String(reason);
  }
  await refreshVoice();
  deleting.value = null;
}

function set(patch: Partial<VoiceSettingsValue>): void {
  emit("set", patch);
}
</script>

<template>
  <p v-if="!supported" class="later">{{ t("chatSurface.settings.voice.unsupported") }}</p>
  <template v-else>
    <div class="row">
      <span class="name">
        <span :id="`${ids}-model`">{{ t("chatSurface.settings.voice.model") }}</span>
        <small>{{ t("chatSurface.settings.voice.modelHint") }}</small>
      </span>
      <span data-h="seg" class="seg" role="group" :aria-labelledby="`${ids}-model`">
        <button v-for="choice in VOICE_MODELS" :key="choice.id" type="button" :aria-pressed="value.voiceModel === choice.id" @click="value.voiceModel === choice.id || set({ voiceModel: choice.id })">
          {{ t(choice.name) }} <span class="size">{{ size(choice.id) }}</span>
        </button>
      </span>
    </div>
    <label class="row">
      <span class="name">
        <span>{{ t("chatSurface.settings.voice.send") }}</span>
        <small>{{ t(sendHint) }}</small>
      </span>
      <input type="checkbox" role="switch" data-h="switch" :checked="value.voiceSend" @change="set({ voiceSend: ($event.target as HTMLInputElement).checked })" />
    </label>
    <!-- The wait goes with the switch: dimmed while the text stays in the field. -->
    <div :class="['row', { off: !value.voiceSend }]">
      <span class="name">
        <span :id="`${ids}-delay`">{{ t("chatSurface.settings.voice.delay") }}</span>
        <small>{{ t(delayHint) }}</small>
      </span>
      <span data-h="seg" class="seg waits" role="group" :aria-labelledby="`${ids}-delay`">
        <button v-for="ms in VOICE_DELAYS" :key="ms" type="button" :aria-pressed="shownDelay === ms" :disabled="!value.voiceSend" @click="shownDelay === ms || set({ voiceDelay: ms })">{{ delayName(ms) }}</button>
      </span>
    </div>
    <div class="row">
      <span class="name">
        <span>{{ t("chatSurface.settings.voice.language") }}</span>
        <small>{{ t("chatSurface.settings.voice.languageHint") }}</small>
      </span>
      <KitSelect class="pick" :options="languageOptions" :value="value.voiceLanguage" :label="t('chatSurface.settings.voice.language')" align="end" @pick="set({ voiceLanguage: $event })" />
    </div>
    <div class="row">
      <span class="name">
        <span>{{ t("chatSurface.settings.voice.shortcut") }}</span>
        <small>{{ t("chatSurface.settings.voice.shortcutHint") }}</small>
      </span>
      <kbd class="key">{{ keys("mod+Shift+M") }}</kbd>
    </div>
    <div v-for="each in voiceRows" :key="each.id" class="row">
      <span class="name">
        <span>{{ t(each.ready ? "chatSurface.settings.voice.downloaded" : each.fetching ? "chatSurface.settings.voice.downloading" : "chatSurface.settings.voice.notDownloaded") }}</span>
        <small v-if="each.fetching">{{ t("chatInput.voice.card.progress", { done: megabytes(each.fetching.done, language), total: megabytes(each.fetching.total, language) }) }}</small>
        <small v-else-if="each.problem" class="warn">{{ t(DOWNLOAD_PROBLEMS[each.problem]) }}</small>
        <small v-else-if="each.ready">{{ t("chatSurface.settings.voice.modelSize", { model: t(each.name), size: size(each.id) }) }}</small>
        <small v-else>{{ t("chatSurface.settings.voice.notDownloadedHint", { model: t(each.name) }) }}</small>
      </span>
      <button v-if="each.fetching" data-h="btn" class="control" type="button" @click="cancelDownload()">{{ t("chatInput.voice.card.stop") }}</button>
      <button v-else-if="each.ready" data-h="btn" class="control" type="button" :disabled="deleting === each.id" @click="deleteModel(each.id)">
        <span :class="{ hidden: deleting === each.id }">{{ t("chatSurface.settings.voice.delete") }}</span>
        <Spinner v-if="deleting === each.id" class="over" :size="12" />
      </button>
      <button v-else data-h="btn" class="control" type="button" :disabled="!!voice.download" @click="downloadModel(each.id)">{{ t(each.problem ? "chatInput.voice.card.retry" : "chatInput.voice.card.download") }}</button>
    </div>
    <p v-if="error" class="err" role="alert">{{ error }}</p>
  </template>
</template>

<style scoped src="./settings.css"></style>
<style scoped>
/* A name and, under it, what to know of it. */
.name {
  display: flex;
  flex-direction: column;
  gap: 3px;
}

.name small {
  font-size: 12px;
  line-height: 1.45;
  color: var(--muted);
}

.name small.warn {
  color: var(--bad-text);
}

.row.off .name {
  color: var(--muted);
}

.row.off .seg {
  opacity: 0.5;
}

/* Five short waits side by side. */
.seg.waits button {
  padding: 0 8px;
}

/* A model's size, fainter beside its name. */
.seg .size {
  color: var(--muted);
}

.pick {
  width: 220px;
  flex-shrink: 0;
}

.later {
  margin: 0;
  font-size: 12px;
  line-height: 1.5;
  color: var(--muted);
}

.err {
  margin: 8px 0 0;
  font-size: 12.5px;
  color: var(--bad-text);
}

/* The switcher's keys (Switcher.vue), as Settings › Asistan's other shortcut. */
.key {
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--text-muted);
  padding: 1px 5px;
  border: 1px solid var(--line-strong);
  border-radius: 2px;
  background: var(--bg-key);
}

.row .control {
  position: relative;
  height: 28px;
  font-size: 12.5px;
}
</style>
