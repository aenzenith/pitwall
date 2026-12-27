<script setup lang="ts">
// A message on its way out: the user's, or an agent's they said yes to. One that didn't go says why,
// and is sent again or put back into its box at a click, never by itself.
import AgentMark from "../../components/AgentMark.vue";
import Icon from "../../components/Icon.vue";
import Spinner from "../../components/Spinner.vue";
import { boxOf, namingOf, problemText, tried } from "../../lib/gchat/store";
import { messageHtml } from "../../lib/gchat/text";
import { t } from "../../lib/i18n";
import { api } from "../../lib/store";
import type { GChatOut } from "../../lib/types";

const props = defineProps<{ out: GChatOut; small?: boolean }>();

async function back(): Promise<void> {
  await tried(async () => {
    const { text, files } = await api.gchatDiscard(props.out.id);
    const box = boxOf(props.out.space, props.out.thread);
    box.files = [...files, ...box.files];
    // While a message is edited there, what was written before it waits aside.
    const at = box.edit ? "before" : "text";
    box[at] = [text, box[at]].filter(Boolean).join("\n\n");
  });
}
</script>

<template>
  <div :class="['s', { small, failed: out.state === 'failed' }]">
    <span class="av"><Icon v-if="out.state === 'failed'" name="info" :size="15" /><Spinner v-else :size="13" /></span>
    <div class="b">
      <!-- eslint-disable-next-line vue/no-v-html -- cleaned with DOMPurify (lib/gchat/text) -->
      <div v-if="out.text" class="t" v-html="messageHtml(out.text, namingOf(null))"></div>
      <small v-if="out.files.length" class="f"><Icon name="paperclip" :size="11" />{{ out.files.join(", ") }}</small>
      <small class="w"><AgentMark v-if="out.agent" :agent="out.agent" :size="11" /><span>{{ out.state === "failed" ? problemText(out.problem ?? "server") : t(out.state === "sending" ? "gchat.out.sending" : "gchat.out.waiting") }}</span></small>
      <div v-if="out.state === 'failed'" class="a">
        <button type="button" data-h="btn" data-cut="3" @click="tried(() => api.gchatRetry(out.id))">{{ t(out.problem === "unsure" ? "gchat.out.sendAnyway" : "gchat.out.retry") }}</button>
        <button type="button" data-h="btn" data-quiet data-cut="3" @click="back">{{ t(out.agent ? "gchat.out.drop" : "gchat.out.back") }}</button>
      </div>
    </div>
  </div>
</template>

<style scoped src="../mail/reset.css"></style>
<style scoped>
.s {
  display: flex;
  gap: 12px;
  padding: 5px 14px 5px 12px;
}
.s.small {
  gap: 10px;
  padding: 5px 8px;
}
.av {
  width: 32px;
  flex-shrink: 0;
  display: grid;
  justify-items: center;
  padding-top: 3px;
  color: var(--text-faint);
}
.small .av {
  width: 26px;
}
.failed .av,
.failed .w {
  color: var(--bad-text);
}
.b {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 4px;
}
.t {
  max-width: 720px;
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
