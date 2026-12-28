<script setup lang="ts">
// A message on its way out: the user's, or an agent's they said yes to. One that didn't go says why,
// and is sent again or put back into its box at a click, never by itself. It stands on the user's own
// side, where it stays once it went.
import { computed } from "vue";

import AgentMark from "../../components/AgentMark.vue";
import Icon from "../../components/Icon.vue";
import Spinner from "../../components/Spinner.vue";
import { boxOf, nameOf, namingOf, problemText, tried } from "../../lib/gchat/store";
import { messageHtml, plainWords } from "../../lib/gchat/text";
import { t } from "../../lib/i18n";
import { api } from "../../lib/store";
import type { GChatOut } from "../../lib/types";

const props = defineProps<{ out: GChatOut; small?: boolean }>();
const quoteLine = computed(() => (props.out.quote ? plainWords(props.out.quote.text, namingOf(null)).replace(/\s+/g, " ") : ""));

async function back(): Promise<void> {
  await tried(async () => {
    const { text, files, quote, forward } = await api.gchatDiscard(props.out.id);
    const box = boxOf(props.out.space, props.out.thread);
    box.files = [...files, ...box.files];
    // A forward is nothing without its message; an answer's quote gives way to one picked since.
    if (quote && (forward || !box.quote)) Object.assign(box, { quote, forward });
    // While a message is edited there, what was written before it waits aside.
    const at = box.edit ? "before" : "text";
    box[at] = [text, box[at]].filter(Boolean).join("\n\n");
  });
}
</script>

<template>
  <div :class="['s', { small, failed: out.state === 'failed' }]">
    <div class="bb" data-h="card" data-primary data-cut="7">
      <div v-if="out.quote" class="q" data-h="row" data-state="off" data-tick="2">
        <b>{{ out.quote.from !== undefined ? (out.quote.from ? t("gchat.msg.forwardedFrom", { chat: out.quote.from }) : t("gchat.msg.forwarded")) : nameOf(out.quote.user) }}</b>
        <span>{{ quoteLine || (out.quote.files ? t("gchat.msg.files", { count: out.quote.files }) : "…") }}</span>
      </div>
      <!-- eslint-disable-next-line vue/no-v-html -- cleaned with DOMPurify (lib/gchat/text) -->
      <div v-if="out.text" class="t" v-html="messageHtml(out.text, namingOf(null))"></div>
      <small v-if="out.files.length" class="f"><Icon name="paperclip" :size="11" />{{ out.files.join(", ") }}</small>
    </div>
    <small class="w"><Icon v-if="out.state === 'failed'" name="info" :size="13" /><Spinner v-else :size="11" /><AgentMark v-if="out.agent" :agent="out.agent" :size="11" /><span>{{ out.state === "failed" ? problemText(out.problem ?? "server") : t(out.state === "sending" ? "gchat.out.sending" : "gchat.out.waiting") }}</span></small>
    <div v-if="out.state === 'failed'" class="a">
      <button type="button" data-h="btn" data-cut="3" @click="tried(() => api.gchatRetry(out.id))">{{ t(out.problem === "unsure" ? "gchat.out.sendAnyway" : "gchat.out.retry") }}</button>
      <button type="button" data-h="btn" data-quiet data-cut="3" @click="back">{{ t(out.agent ? "gchat.out.drop" : "gchat.out.back") }}</button>
    </div>
  </div>
</template>

<style scoped src="../mail/reset.css"></style>
<style scoped>
.s {
  display: flex;
  flex-direction: column;
  align-items: flex-end;
  gap: 5px;
  width: 100%;
  max-width: 860px;
  margin-inline: auto;
  padding: 0 14px 5px 12px;
}
.s.small {
  padding: 0 8px 5px;
}
.failed .w {
  color: var(--bad-text);
}
.bb {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 5px;
  max-width: min(620px, 82%);
  padding: 8px 13px 9px;
}
.small .bb {
  max-width: 88%;
  padding: 7px 11px 8px;
}
/* As it stands in a message (GMessage). */
.q {
  display: flex;
  flex-direction: column;
  gap: 1px;
  max-width: 100%;
  padding: 4px 12px;
  font-size: 12px;
  color: var(--text-muted);
}
.q b {
  font-weight: 500;
  color: var(--text-soft);
}
.q span {
  display: -webkit-box;
  -webkit-box-orient: vertical;
  -webkit-line-clamp: 2;
  line-clamp: 2;
  overflow: hidden;
  overflow-wrap: anywhere;
}
.t {
  font-size: 13.5px;
  line-height: 1.5;
  color: var(--text-muted);
  overflow-wrap: anywhere;
}
.t :deep(p) {
  margin: 0;
}
.t :deep(.men) {
  color: var(--run-text);
}
.f,
.w {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  font-size: 11.5px;
  color: var(--text-subtle);
}
.a {
  display: flex;
  gap: 6px;
}
.a button {
  /* The kit's quiet button is an icon's, 26 wide: one with words takes theirs. */
  width: auto;
  height: 24px;
  padding: 0 10px;
  font-size: 12px;
  color: var(--text-soft);
}
</style>
