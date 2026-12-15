<script setup lang="ts">
import Icon from "../../components/Icon.vue";
import Spinner from "../../components/Spinner.vue";
import type { VoiceCard } from "../../lib/chat/voiceInput";
import { t, type Key } from "../../lib/i18n";
import ChatIcon from "./ChatIcon.vue";

/**
 * The speech model, offered at the first press without it and fetched here (SMK): over the chat's
 * box, and over Delta's bar (lib/chat/voiceInput holds what it shows).
 */
withDefaults(
  defineProps<{
    card: VoiceCard;
    /** Where the model is picked: the chat's Settings › Terminal, or Delta's Settings › Asistan. */
    where?: Key;
  }>(),
  { where: "chatInput.voice.card.where" },
);
</script>

<template>
  <div data-h="pane" data-plain data-cut="7 7 7 7" class="vcard" role="group" :aria-label="t('chatInput.voice.card.title')">
    <div class="vhead">
      <Spinner v-if="card.download" :size="13" />
      <ChatIcon v-else name="mic" :size="15" class="vic" />
      <span class="vtitle">{{ t(card.download ? "chatInput.voice.card.downloading" : card.problem ? "chatInput.voice.card.failed" : "chatInput.voice.card.title") }}</span>
      <button
        class="vx"
        type="button"
        data-h="btn"
        data-quiet
        :title="t(card.download ? 'chatInput.voice.card.stop' : 'chatInput.voice.card.close')"
        :aria-label="t(card.download ? 'chatInput.voice.card.stop' : 'chatInput.voice.card.close')"
        @click="card.close"
      >
        <Icon name="close" :size="12" />
      </button>
    </div>
    <template v-if="card.download">
      <div class="vprog"><i :style="{ width: `${card.share * 100}%` }"></i></div>
      <div class="vmeta">
        <span>{{ card.progress }}</span>
        <span class="vafter">{{ t("chatInput.voice.card.after") }}</span>
      </div>
    </template>
    <template v-else>
      <p>{{ card.problem ? t(card.problem) : t("chatInput.voice.card.body", { size: card.size }) }}</p>
      <div class="vacts">
        <button class="vbtn pri" type="button" data-h="btn" data-primary @click="card.fetch">
          <Icon name="download" :size="13" />{{ t(card.problem ? "chatInput.voice.card.retry" : "chatInput.voice.card.download") }}
        </button>
        <button class="vbtn ghost" type="button" data-h="btn" data-ghostbtn @click="card.close">{{ t("chatInput.voice.card.notNow") }}</button>
        <span class="vwhere">{{ t(where) }}</span>
      </div>
    </template>
  </div>
</template>

<style scoped>
.vcard {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 12px 12px 12px 14px;
  border: 1px solid var(--line-strong);
  border-radius: 10px;
  background: var(--bg-panel);
}

.vhead {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 13px;
  font-weight: 500;
  color: var(--text-strong);
}

.vic {
  flex-shrink: 0;
  color: var(--text-soft);
}

.vtitle {
  flex: 1;
  min-width: 0;
}

.vx {
  flex-shrink: 0;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 22px;
  height: 22px;
  padding: 0;
  border: none;
  border-radius: 6px;
  background: transparent;
  color: var(--text-subtle);
}

.vx:hover {
  background: var(--bg-icon-hover);
  color: var(--text);
}

.vcard p {
  margin: 0;
  font-size: 12.5px;
  line-height: 1.55;
  color: var(--text-muted);
}

.vacts {
  display: flex;
  align-items: center;
  gap: 8px;
}

.vbtn {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 28px;
  padding: 0 12px;
  border: 1px solid var(--line-strong);
  border-radius: 7px;
  background: var(--bg-control);
  font: inherit;
  font-size: 12.5px;
  color: var(--text);
  white-space: nowrap;
}

.vbtn:hover {
  background: var(--bg-control-hover);
}

.vbtn.pri {
  border-color: var(--text-strong);
  background: var(--text-strong);
  color: var(--bg-app);
}

.vbtn.pri:hover {
  background: var(--text-lit);
}

.vbtn.ghost {
  border-color: transparent;
  background: transparent;
  color: var(--text-muted);
}

.vbtn.ghost:hover {
  background: var(--bg-control-hover);
  color: var(--text);
}

.vwhere {
  margin-left: auto;
  font-size: 12px;
  color: var(--text-faint);
  text-align: right;
}

.vprog {
  height: 4px;
  overflow: hidden;
  border-radius: 2px;
  background: var(--bg-control-hover);
}

.vprog i {
  display: block;
  height: 100%;
  border-radius: 2px;
  background: var(--text-soft);
  transition: width 0.2s linear;
}

.vmeta {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 12px;
  font-variant-numeric: tabular-nums;
  color: var(--text-muted);
}

.vafter {
  margin-left: auto;
}

@media (prefers-reduced-motion: reduce) {
  .vprog i {
    transition: none;
  }
}

/* ---- the HUD kit (`h-gl`): the card is its pane, its buttons its own plates ---- */
:root.h-gl .vcard[data-h] {
  border-color: transparent;
  border-radius: 0;
  background: transparent;
}

:root.h-gl .vx[data-h],
:root.h-gl .vx[data-h]:hover:not(:disabled) {
  border-radius: 0;
  background: transparent;
}

:root.h-gl .vbtn[data-h],
:root.h-gl .vbtn[data-h]:hover:not(:disabled) {
  border-color: transparent;
  border-radius: 0;
  background: transparent;
}

:root.h-gl .vbtn.pri[data-h] {
  color: var(--strong);
}

:root.h-gl :is(.vprog, .vprog i) {
  border-radius: 0;
}

:root:not(.h-gl) .vbtn[data-h] {
  box-shadow: none;
}
</style>
