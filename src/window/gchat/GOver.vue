<script setup lang="ts">
// What Google Chat puts over the whole of Pitwall's window, mounted once: its dialogs, a
// picture shown large, the word at the foot after something was done, and an agent's message that
// waits for a yes while the chat it is for isn't on screen: a dialog of its own, one ask at a time.
import { computed, ref, watch } from "vue";

import { light } from "../../lib/gchat/light";
import { asks, problemOf, problemText, said, say, sheet, talksSeen } from "../../lib/gchat/store";
import { t } from "../../lib/i18n";
import ImageLightbox from "../board/ImageLightbox.vue";
import MailAsk, { type AskButton } from "../mail/MailAsk.vue";
import GAskDialog from "./GAskDialog.vue";
import GNew from "./GNew.vue";
import GSheet from "./GSheet.vue";

/** Asks whose chat is on screen show there, over its box. */
const away = computed(() => asks.value.filter((ask) => !talksSeen.value.has(ask.space)));

const buttons = computed<AskButton[]>(() => (sheet.value?.kind === "confirm" ? [{ id: "no", label: t("common.cancel") }, { id: "yes", label: sheet.value.yes, tone: sheet.value.danger ? "danger" : "primary" }] : []));
async function answered(id: string): Promise<void> {
  const held = sheet.value;
  sheet.value = null;
  if (id !== "yes" || held?.kind !== "confirm") return;
  try {
    await held.run();
  } catch (error) {
    say(problemText(problemOf(error)));
  }
}
const serial = ref(0);
watch(sheet, () => (serial.value += 1));
</script>

<template>
  <GNew v-if="sheet?.kind === 'new'" :key="serial" :tab="sheet.tab" @close="sheet = null" />
  <MailAsk v-else-if="sheet?.kind === 'confirm'" :key="`c${serial}`" :title="sheet.title" :text="sheet.text" :buttons="buttons" safe="no" @answer="answered" />
  <GSheet v-else-if="sheet" :key="`s${serial}`" :sheet="sheet" @close="sheet = null" />
  <ImageLightbox v-if="light" :images="light.shots" :start="light.start" :thumb="light.thumb" @close="light = null" />

  <GAskDialog v-if="away.length" :ask="away[0]" :more="away.length - 1" />

  <Transition name="said">
    <div v-if="said" :key="said.n" class="said" data-hroot="window" data-h="pane" data-plain data-cut="5 5 5 5" data-z="89" role="status"><span>{{ said.text }}</span><button v-if="said.action" type="button" data-h="btn" data-quiet data-cut="3" @click="(said.action.run(), (said = null))">{{ said.action.label }}</button></div>
  </Transition>
</template>

<style scoped src="../mail/reset.css"></style>
<style scoped>
.said {
  position: fixed;
  left: 50%;
  bottom: 66px;
  z-index: 89;
  display: flex;
  align-items: center;
  gap: 12px;
  max-width: min(560px, calc(100vw - 48px));
  min-height: 34px;
  padding: 6px 14px;
  font-size: 12.5px;
  line-height: 1.45;
  color: var(--text-strong);
  transform: translateX(-50%);
}
.said button {
  /* The kit's quiet button is an icon's, 26 wide: one with words takes theirs. */
  width: auto;
  flex-shrink: 0;
  height: 24px;
  padding: 0 10px;
  font-size: 12px;
  color: var(--text-link);
}
.said-enter-active,
.said-leave-active {
  transition: opacity 0.14s ease-out;
}
.said-enter-from,
.said-leave-to {
  opacity: 0;
}
</style>
