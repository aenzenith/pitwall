<script setup lang="ts">
// A thread beside its chat: its first message, the answers under it, and a box that answers there.
import { computed, nextTick, onBeforeUnmount, ref, watch } from "vue";

import Icon from "../../components/Icon.vue";
import Spinner from "../../components/Spinner.vue";
import type { PaneActs } from "../../lib/gchat/acts";
import { boxOf, me, meet, moved, outbox, problemOf, problemText, rowOf, windowFocused } from "../../lib/gchat/store";
import { lastOf } from "../../lib/gchat/text";
import { t } from "../../lib/i18n";
import { api } from "../../lib/store";
import type { GChatMsg, GChatProblem } from "../../lib/types";
import GAsked from "./GAsked.vue";
import GComposer from "./GComposer.vue";
import GMessage from "./GMessage.vue";
import GSending from "./GSending.vue";

const props = defineProps<{ thread: string; space: string }>();
const emit = defineEmits<{ close: [] }>();

const msgs = ref<GChatMsg[] | null>(null);
const problem = ref<GChatProblem | null>(null);
const list = ref<HTMLElement | null>(null);
const composer = ref<InstanceType<typeof GComposer> | null>(null);
const waiting = computed(() => outbox.value.filter((each) => each.thread === props.thread));

let asked = 0;
let readUp = "";
async function read(opening = false): Promise<void> {
  const mine = ++asked;
  const thread = props.thread;
  const box = list.value;
  const stuck = opening || !box || box.scrollHeight - box.scrollTop - box.clientHeight < 60;
  try {
    const talk = await api.gchatThread(thread);
    if (mine !== asked) return;
    meet(talk.people);
    msgs.value = talk.msgs;
    problem.value = null;
    await nextTick();
    if (stuck && list.value) list.value.scrollTop = list.value.scrollHeight;
    seen();
  } catch (error) {
    if (mine === asked && !msgs.value) problem.value = problemOf(error);
  }
}
function seen(): void {
  const last = lastOf(msgs.value);
  if (!last || !windowFocused.value || readUp === last.name || last.mine) return;
  readUp = last.name;
  void api.gchatReadThread(props.thread).catch(() => undefined);
}
watch(
  () => props.thread,
  () => {
    msgs.value = null;
    problem.value = null;
    readUp = "";
    void read(true).then(() => composer.value?.focus());
  },
  { immediate: true },
);
let timer: ReturnType<typeof setTimeout> | undefined;
watch(moved, ({ space }) => {
  if (space && space !== props.space) return;
  clearTimeout(timer);
  timer = setTimeout(() => void read(), 150);
});
watch(windowFocused, (on) => on && seen());
watch(
  () => waiting.value.length,
  async () => {
    await nextTick();
    if (list.value) list.value.scrollTop = list.value.scrollHeight;
  },
);
onBeforeUnmount(() => clearTimeout(timer));

const acts = computed<PaneActs>(() => ({
  quote: (msg) => composer.value?.quote(msg),
  edit: (msg) => composer.value?.edit(msg),
  // A draft would take the edited message's place.
  draft: boxOf(props.space, props.thread).edit ? undefined : () => composer.value?.draft(),
}));
function editLast(): void {
  const own = lastOf((msgs.value ?? []).filter((msg) => msg.mine && msg.user === me.value && !msg.deleted && msg.text));
  if (own) composer.value?.edit(own);
}
function jump(name: string): void {
  const found = list.value?.querySelector<HTMLElement>(`[data-msg="${CSS.escape(name)}"]`);
  found?.scrollIntoView({ block: "center" });
}
</script>

<template>
  <section class="scol" data-h="sheet" data-bend="right" data-cut="14 4 14 4" data-grid="0 0 0 0" :aria-label="t('gchat.thread.title')">
    <header class="sh">
      <b>{{ t("gchat.thread.title") }}</b><small>{{ rowOf(space)?.title }}</small><span class="g"></span>
      <button type="button" class="ib" data-h="btn" data-quiet :title="t('common.close')" :aria-label="t('common.close')" @click="emit('close')"><Icon name="close" :size="13" /></button>
    </header>
    <i class="hr" data-h="rule" data-k="1.25" aria-hidden="true"></i>
    <div ref="list" class="sl" data-shots role="log"><div class="in">
      <p v-if="problem" class="mid">{{ problemText(problem) }}</p>
      <p v-else-if="!msgs" class="mid"><Spinner :size="14" /></p>
      <template v-for="(msg, at) in msgs ?? []" :key="msg.name">
        <GMessage :msg="msg" :space="space" small sided :acts="acts" @jump="jump" />
        <div v-if="at === 0 && (msgs?.length ?? 0) > 1" class="cnt"><span>{{ t("gchat.thread.count", { count: (msgs?.length ?? 1) - 1 }) }}</span><i data-h="rule"></i></div>
      </template>
      <GSending v-for="each in waiting" :key="each.id" :out="each" small />
    </div></div>
    <GAsked :space="space" />
    <GComposer ref="composer" :key="thread" :space="space" :thread="thread" :hint="t('gchat.thread.hint')" small @edit-last="editLast" />
  </section>
</template>

<style scoped src="../mail/reset.css"></style>
<style scoped>
.scol {
  min-height: 0;
  min-width: 0;
  display: flex;
  flex-direction: column;
  overflow: clip;
}
/* Laid out at the pane's full width while it opens and shuts (GChatView). */
.sh,
.cw {
  min-width: var(--held, 0);
}
.in {
  min-width: calc(var(--held, 0px) - 16px);
}
.sh {
  flex-shrink: 0;
  display: flex;
  align-items: center;
  gap: 8px;
  height: 54px;
  padding: 2px 12px 0 18px;
  font-size: 13.5px;
  color: var(--text-strong);
}
/* Under the head: what scrolls ends at a line, not in the air. */
.hr {
  flex-shrink: 0;
}
.sh small {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 11.5px;
  color: var(--text-subtle);
}
.g {
  flex: 1;
}
.ib {
  width: 28px;
  height: 28px;
  display: grid;
  place-items: center;
  padding: 0;
  color: var(--text-muted);
}
.sl {
  flex: 1;
  min-height: 0;
  overflow: hidden auto;
  padding: 4px 8px 12px;
}
.cnt {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 8px 10px;
  font-size: 11.5px;
  color: var(--text-faint);
}
.cnt i {
  flex: 1;
  height: 1px;
}
.mid {
  display: flex;
  justify-content: center;
  margin: 0;
  padding: 24px 10px;
  font-size: 12.5px;
  text-align: center;
  color: var(--text-subtle);
}
</style>
