<script setup lang="ts">
// The user's own status, as their colleagues see it in Google Chat: there or not, not to be
// disturbed for a while, and a few words beside their name.
import { computed, ref } from "vue";

import Icon from "../../components/Icon.vue";
import KitSelect from "../../components/KitSelect.vue";
import { side, tried } from "../../lib/gchat/store";
import { t } from "../../lib/i18n";
import { longWhen } from "../../lib/mail";
import { composing } from "../../lib/platform";
import { api, now } from "../../lib/store";
import type { GChatStatusChange } from "../../lib/types";
import GEmoji from "./GEmoji.vue";
import GPop from "./GPop.vue";

const emit = defineEmits<{ close: [] }>();

const own = computed(() => side.value.status ?? null);
const HOUR = 3600;
/** Until tonight's end, in seconds. */
function tonight(): number {
  const end = new Date();
  end.setHours(24, 0, 0, 0);
  return Math.max(60, Math.round((end.getTime() - Date.now()) / 1000));
}
const SPANS = [
  { value: "1800", label: t("gchat.status.halfHour") },
  { value: String(HOUR), label: t("gchat.status.hour") },
  { value: String(4 * HOUR), label: t("gchat.status.fourHours") },
  { value: "today", label: t("gchat.status.today") },
  { value: "week", label: t("gchat.status.week") },
];
const seconds = (span: string): number => (span === "today" ? tonight() : span === "week" ? 7 * 24 * HOUR : Number(span));
const dnd = ref(String(HOUR));
const until = ref("today");
const emoji = ref(own.value?.emoji || "💬");
const words = ref(own.value?.text ?? "");
const face = ref<HTMLElement | null>(null);
const picking = ref(false);

async function set(change: GChatStatusChange): Promise<void> {
  if (await tried(() => api.gchatStatus(change))) emit("close");
}
const say = (): void => {
  if (words.value.trim()) void set({ kind: "words", emoji: emoji.value, text: words.value.trim(), seconds: seconds(until.value) });
};
const state = computed(() => own.value?.state ?? "active");
</script>

<template>
  <div class="st">
    <div data-h="list" class="l">
      <button type="button" class="r" data-h="row" :data-on="state === 'active' || state === 'idle' ? '1' : undefined" @click="set({ kind: 'state', to: 'active' })"><i data-h="dot" data-tone="run"></i><span>{{ t("gchat.status.active") }}</span><small>{{ t("gchat.status.activeNote") }}</small></button>
      <button type="button" class="r" data-h="row" :data-on="state === 'away' ? '1' : undefined" @click="set({ kind: 'state', to: 'away' })"><i data-h="dot" data-tone="warn"></i><span>{{ t("gchat.status.away") }}</span></button>
      <div class="r two"><button type="button" class="r in" data-h="row" :data-on="state === 'dnd' ? '1' : undefined" @click="set({ kind: 'state', to: 'dnd', seconds: seconds(dnd) })"><i data-h="dot" data-tone="bad"></i><span>{{ t("gchat.status.dnd") }}</span><small v-if="state === 'dnd' && own?.until">{{ t("gchat.status.until", { when: longWhen(own.until, now) }) }}</small></button><KitSelect :options="SPANS" :value="dnd" :label="t('gchat.status.howLong')" align="end" class="sp" @pick="dnd = $event" /></div>
    </div>
    <div class="section-label gl">{{ t("gchat.status.words") }}</div>
    <div class="w">
      <button ref="face" type="button" class="fa" data-h="btn" data-cut="4" :title="t('gchat.box.emoji')" :aria-label="t('gchat.box.emoji')" @click="picking = !picking">{{ emoji }}</button>
      <input v-model="words" data-h="field" type="text" maxlength="64" :placeholder="t('gchat.status.wordsHint')" :aria-label="t('gchat.status.words')" @keydown.enter="!composing($event) && say()" />
    </div>
    <div class="w end">
      <button v-if="own?.text" type="button" class="ab" data-h="btn" data-quiet data-cut="3" @click="set({ kind: 'clear' })"><Icon name="close" :size="10" />{{ t("gchat.status.clear") }}</button>
      <span class="g"></span>
      <KitSelect :options="SPANS" :value="until" :label="t('gchat.status.howLong')" align="end" class="sp" @pick="until = $event" />
      <button type="button" class="ab" data-h="btn" data-primary data-cut="3" :disabled="!words.trim()" @click="say">{{ t("common.save") }}</button>
    </div>
    <GPop v-if="picking" :anchor="face" :w="372" :label="t('gchat.box.emoji')" @close="picking = false"><GEmoji plain @pick="(picked) => ((emoji = picked), (picking = false))" /></GPop>
  </div>
</template>

<style scoped src="../mail/reset.css"></style>
<style scoped>
.st {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 4px;
}
.l {
  display: flex;
  flex-direction: column;
  gap: 1px;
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
  font-size: 12.5px;
  color: var(--text);
}
.r.two {
  gap: 6px;
  padding: 0;
}
.r.in {
  flex: 1;
  min-width: 0;
}
.r i {
  width: 7px;
  height: 7px;
  flex-shrink: 0;
}
.r span {
  white-space: nowrap;
}
.r small {
  margin-left: auto;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 11.5px;
  color: var(--text-faint);
}
.gl {
  padding: 4px 4px 0;
}
.w {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 0 4px;
}
.w.end {
  padding-bottom: 2px;
}
.fa {
  width: 34px;
  height: 28px;
  padding: 0;
  font-family: "Apple Color Emoji", "Segoe UI Emoji", "Noto Color Emoji", sans-serif;
  font-size: 15px;
}
.w input {
  flex: 1;
  min-width: 0;
  height: 28px;
  padding: 0 11px;
  font: inherit;
  font-size: 12.5px;
  color: var(--text);
  outline: none;
  -webkit-user-select: text;
  user-select: text;
}
.sp {
  width: 122px;
  flex-shrink: 0;
}
.g {
  flex: 1;
}
.ab {
  width: auto;
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 28px;
  padding: 0 12px;
  font-size: 12px;
  color: var(--text-strong);
}
</style>
