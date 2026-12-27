<script setup lang="ts">
// The emojis to pick from, searched in the app's language: those used lately, the company's own,
// and the standard ones by their tabs. For a message's words and for a reaction alike.
import { computed, onMounted, ref, watch } from "vue";

import Icon from "../../components/Icon.vue";
import { emojiTabs, lately, loadEmojis, searchEmojis, TAB_FACES, TAB_KEYS, usedEmoji, type Emoji } from "../../lib/gchat/emoji";
import { customs, loadCustoms, sheet } from "../../lib/gchat/store";
import { language, t } from "../../lib/i18n";
import { composing } from "../../lib/platform";
import type { GChatEmoji } from "../../lib/types";

const props = withDefaults(defineProps<{ /** The standard ones alone (a space's mark, a status). */ plain?: boolean }>(), { plain: false });
const emit = defineEmits<{ pick: [emoji: string, custom: GChatEmoji | null] }>();

const query = ref("");
const tab = ref(-1);
const over = ref("");

onMounted(() => {
  void loadEmojis();
  if (!props.plain) void loadCustoms();
});
watch(language, () => void loadEmojis());

const found = computed<Emoji[]>(() => (query.value.trim() ? searchEmojis(query.value) : tab.value >= 0 ? (emojiTabs.value[tab.value] ?? []) : lately.value.map((each) => [each, "", ""] as Emoji)));
const own = computed(() => {
  if (props.plain || (tab.value >= 0 && !query.value.trim())) return [];
  const word = query.value.trim().toLowerCase().replace(/:/g, "");
  return customs.value.filter((each) => !word || each.title.toLowerCase().includes(word)).slice(0, 60);
});

function pick(emoji: string): void {
  usedEmoji(emoji);
  emit("pick", emoji, null);
}
function onKey(event: KeyboardEvent): void {
  if (event.key !== "Enter" || composing(event)) return;
  event.preventDefault();
  if (found.value[0]) pick(found.value[0][0]);
  else if (own.value[0]) emit("pick", own.value[0].name, own.value[0]);
}
</script>

<template>
  <div class="emo">
    <label class="es" data-h="field"><Icon name="search" :size="13" /><input v-model="query" data-first type="text" spellcheck="false" autocomplete="off" :placeholder="t('gchat.emoji.search')" :aria-label="t('gchat.emoji.search')" @keydown="onKey" /></label>
    <div class="etabs" data-h="seg" role="tablist">
      <button type="button" role="tab" :class="{ on: tab === -1 }" :aria-selected="tab === -1" :aria-pressed="tab === -1" :title="t('gchat.emoji.lately')" :aria-label="t('gchat.emoji.lately')" @click="(tab = -1), (query = '')"><Icon name="clock" :size="14" /></button>
      <button v-for="(face, at) in TAB_FACES" :key="face" type="button" role="tab" :class="['em', { on: tab === at }]" :aria-selected="tab === at" :aria-pressed="tab === at" :title="t(`gchat.emoji.${TAB_KEYS[at]}`)" :aria-label="t(`gchat.emoji.${TAB_KEYS[at]}`)" @click="(tab = at), (query = '')">{{ face }}</button>
    </div>
    <div class="ebox">
      <div class="section-label el">{{ query.trim() ? t("gchat.emoji.found") : tab < 0 ? t("gchat.emoji.lately") : t(`gchat.emoji.${TAB_KEYS[tab]}`) }}</div>
      <div class="eg"><button v-for="each in found" :key="each[0]" type="button" class="em pick" :title="each[1]" :aria-label="each[1] || each[0]" @mouseenter="over = each[1]" @click="pick(each[0])">{{ each[0] }}</button></div>
      <p v-if="query.trim() && !found.length && !own.length" class="none">{{ t("gchat.emoji.none") }}</p>
      <template v-if="tab < 0 && !query.trim() && emojiTabs[0]?.length">
        <div class="section-label el">{{ t(`gchat.emoji.${TAB_KEYS[0]}`) }}</div>
        <div class="eg"><button v-for="each in emojiTabs[0]" :key="each[0]" type="button" class="em pick" :title="each[1]" :aria-label="each[1] || each[0]" @mouseenter="over = each[1]" @click="pick(each[0])">{{ each[0] }}</button></div>
      </template>
      <template v-if="own.length">
        <div class="section-label el">{{ t("gchat.emoji.company") }}</div>
        <div class="eg"><button v-for="each in own" :key="each.name" type="button" class="pick" :title="each.title" :aria-label="each.title" @mouseenter="over = each.title" @click="emit('pick', each.name, each)"><img v-if="each.picture" :src="each.picture" alt="" /><span v-else class="word">{{ each.title }}</span></button></div>
      </template>
    </div>
    <div class="ef"><span>{{ over }}</span><button v-if="!plain" type="button" class="ab" data-h="btn" data-quiet @click="sheet = { kind: 'emojis' }">{{ t("gchat.emoji.manage") }}</button></div>
  </div>
</template>

<style scoped src="../mail/reset.css"></style>
<style scoped>
.emo {
  padding: 6px;
  display: flex;
  flex-direction: column;
  gap: 8px;
  min-height: 0;
}
.es {
  display: flex;
  align-items: center;
  gap: 8px;
  height: 28px;
  padding: 0 10px;
  color: var(--text-faint);
}
.es input {
  flex: 1;
  min-width: 0;
  border: 0;
  outline: 0;
  background: transparent;
  color: var(--text);
  font: inherit;
  font-size: 12.5px;
  -webkit-user-select: text;
  user-select: text;
}
.etabs {
  display: flex;
  height: 28px;
}
.etabs button {
  flex: 1;
  display: grid;
  place-items: center;
  padding: 0;
  color: var(--text-muted);
}
.em {
  font-family: "Apple Color Emoji", "Segoe UI Emoji", "Noto Color Emoji", sans-serif;
  font-size: 15px;
}
.ebox {
  height: 236px;
  overflow: auto;
}
.el {
  padding: 4px 2px 5px;
}
.eg {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(31px, 1fr));
}
.pick {
  height: 31px;
  padding: 0;
  border: 0;
  background: transparent;
  color: var(--text);
  display: grid;
  place-items: center;
  overflow: hidden;
}
.em.pick {
  font-size: 19px;
  line-height: 1;
}
.pick:hover,
.pick:focus-visible {
  background: var(--fill);
  outline: none;
}
.pick img {
  width: 22px;
  height: 22px;
  object-fit: contain;
}
.word {
  font-family: var(--font-mono);
  font-size: 9px;
  color: var(--text-muted);
}
.none {
  margin: 8px 2px;
  font-size: 12px;
  color: var(--text-faint);
}
.ef {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  min-height: 22px;
  padding: 0 2px;
  font-size: 11.5px;
  color: var(--text-faint);
}
.ef span {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.ab {
  width: auto;
  flex-shrink: 0;
  height: 22px;
  padding: 0 8px;
  font-size: 11.5px;
  color: var(--text-muted);
}
</style>
