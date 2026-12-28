<script setup lang="ts">
// Messages from more than one chat, by the chat they stand in: what is unread, what names the user,
// what a search found. Each can be answered in place or opened where it stands.
import { computed, onBeforeUnmount, reactive, ref, watch } from "vue";

import Icon from "../../components/Icon.vue";
import KitDate from "../../components/KitDate.vue";
import KitSelect from "../../components/KitSelect.vue";
import Spinner from "../../components/Spinner.vue";
import type { PaneActs } from "../../lib/gchat/acts";
import { boxOf, meet, moved, openChat, people, problemOf, problemText, rowOf, side, tried } from "../../lib/gchat/store";
import { t } from "../../lib/i18n";
import { dayLabel } from "../../lib/mail";
import { api, now } from "../../lib/store";
import type { GChatFoundOne, GChatMsg, GChatProblem } from "../../lib/types";
import GAva from "./GAva.vue";
import GComposer from "./GComposer.vue";
import GMessage from "./GMessage.vue";

const props = defineProps<{ which: "home" | "mentions" | "search"; /** What is looked for, in every chat or in one. */ query?: string; in?: string }>();
const emit = defineEmits<{ thread: [name: string, space: string]; jump: [space: string, name: string]; space: [space: string] }>();

const found = ref<GChatFoundOne[] | null>(null);
const next = ref<string | null>(null);
const problem = ref<GChatProblem | null>(null);
const busy = ref(false);

/* What a search is narrowed to. */
const from = ref("");
const has = ref<"" | "file" | "link">("");
const since = ref("");
const until = ref("");
const who = computed(() => [{ value: "", label: t("gchat.search.anyone"), quiet: true }, ...Object.values(people).filter((person) => person.name && !person.app).sort((a, b) => a.name.localeCompare(b.name)).map((person) => ({ value: person.user, label: person.name, detail: person.email }))]);
const where = computed(() => [{ value: "", label: t("gchat.search.everywhere"), quiet: true }, ...side.value.rows.map((row) => ({ value: row.space, label: row.title }))]);
const holds = computed(() => [{ value: "", label: t("gchat.search.anything"), quiet: true }, { value: "file", label: t("gchat.search.hasFile") }, { value: "link", label: t("gchat.search.hasLink") }]);
/** A day of the field's (`2026-12-27`) as its first moment here. */
const dayStart = (day: string): number => new Date(`${day}T00:00:00`).getTime();

let asked = 0;
async function ask(more = false): Promise<void> {
  const mine = ++asked;
  const word = (props.query ?? "").trim();
  if (props.which === "search" && !word && !from.value && !has.value && !props.in) {
    found.value = [];
    next.value = null;
    problem.value = null;
    busy.value = false;
    return;
  }
  busy.value = true;
  problem.value = null;
  if (!more && props.which === "search") found.value = null;
  try {
    const token = more ? next.value : null;
    const came =
      props.which === "search"
        ? await api.gchatSearch({
            query: word,
            ...(props.in ? { space: props.in } : {}),
            ...(from.value ? { from: from.value } : {}),
            ...(has.value ? { has: has.value } : {}),
            ...(since.value ? { since: dayStart(since.value) } : {}),
            ...(until.value ? { until: dayStart(until.value) + 24 * 3600 * 1000 } : {}),
            ...(token ? { token } : {}),
          })
        : await api.gchatFeed(props.which === "home" ? "unread" : "mentions", token);
    if (mine !== asked) return;
    meet(came.people);
    const held = new Set((more ? (found.value ?? []) : []).map((one) => one.msg.name));
    found.value = [...(more ? (found.value ?? []) : []), ...came.found.filter((one) => !held.has(one.msg.name))];
    next.value = came.next ?? null;
  } catch (error) {
    if (mine === asked) problem.value = problemOf(error);
  } finally {
    if (mine === asked) busy.value = false;
  }
}
/** The chat whose box is open under its unread. */
const replying = ref<string | null>(null);
let timer: ReturnType<typeof setTimeout> | undefined;
function later(wait: number): void {
  clearTimeout(timer);
  timer = setTimeout(() => void ask(), wait);
}
watch(
  () => props.which,
  () => {
    found.value = null;
    replying.value = null;
    void ask();
  },
  { immediate: true },
);
watch([() => props.query, () => props.in, from, has, since, until], () => props.which === "search" && later(320));
watch(moved, () => props.which !== "search" && later(1200));
onBeforeUnmount(() => clearTimeout(timer));

/** The unread by their chats, the ones that want the user first; a search's as they came. */
type Group = { space: string; title: string; msgs: GChatMsg[] };
const groups = computed<Group[]>(() => {
  const by = new Map<string, Group>();
  for (const one of found.value ?? []) {
    if (props.which === "home") {
      const row = rowOf(one.space);
      if (!row?.unread || row.muted) continue;
    }
    const group = by.get(one.space) ?? { space: one.space, title: rowOf(one.space)?.title || one.title, msgs: [] };
    group.msgs.push(one.msg);
    by.set(one.space, group);
  }
  const out = [...by.values()];
  if (props.which === "home") {
    for (const group of out) group.msgs.sort((a, b) => a.at - b.at);
    const wants = (group: Group): number => (rowOf(group.space)?.namesMe ? 2 : rowOf(group.space)?.kind === "direct" ? 1 : 0);
    out.sort((a, b) => wants(b) - wants(a) || (b.msgs[b.msgs.length - 1]?.at ?? 0) - (a.msgs[a.msgs.length - 1]?.at ?? 0));
  }
  return out;
});
const why = (space: string): string => {
  const row = rowOf(space);
  return !row?.unread ? "" : row.namesMe ? t("gchat.namesYou") : t("gchat.home.fresh", { count: row.unread });
};
/** Every chat with something unread, those whose messages aren't read into the page yet too. */
const total = computed(() => side.value.rows.reduce((sum, row) => sum + (row.muted ? 0 : row.unread), 0));

const composers = reactive<Record<string, InstanceType<typeof GComposer> | null>>({});
function reply(space: string, act?: (box: InstanceType<typeof GComposer>) => void): void {
  replying.value = space;
  setTimeout(() => {
    const box = composers[space];
    if (box) (act ?? ((each) => each.focus()))(box);
  });
}
function actsIn(space: string): PaneActs {
  return {
    thread: (msg) => emit("thread", msg.thread, space),
    quote: (msg) => reply(space, (box) => box.quote(msg)),
    draft: boxOf(space).edit ? undefined : () => reply(space, (box) => box.draft()),
  };
}
const marking = ref(false);
async function readAll(): Promise<void> {
  if (marking.value) return;
  marking.value = true;
  if ((await tried(api.gchatReadAll)) && props.which === "home") void ask();
  marking.value = false;
}
const cont = (msgs: GChatMsg[], at: number): boolean => props.which === "home" && at > 0 && msgs[at - 1].user === msgs[at].user && msgs[at].at - msgs[at - 1].at < 5 * 60 * 1000;
</script>

<template>
  <section class="fd" data-shots data-h="sheet" data-bend="right" data-cut="12 12 4 4" data-grid="0 0 0 0">
    <header class="fh">
      <template v-if="which === 'home'">
        <b>{{ t("gchat.home.title") }}</b><small v-if="total">{{ t("gchat.home.sum", { count: total }) }}</small><span class="g"></span>
        <button v-if="total" type="button" class="ab" data-h="btn" data-cut="3" :disabled="marking" @click="readAll"><Spinner v-if="marking" :size="12" /><Icon v-else name="check" :size="12" />{{ t("gchat.home.readAll") }}</button>
      </template>
      <template v-else-if="which === 'mentions'"><b>{{ t("gchat.mentions.title") }}</b><small>{{ t("gchat.mentions.sub") }}</small></template>
      <template v-else>
        <b>{{ query?.trim() ? t("gchat.search.for", { query: query.trim() }) : t("gchat.search.title") }}</b><span class="g"></span>
        <KitSelect :options="where" :value="props.in ?? ''" :label="t('gchat.search.where')" :search="t('gchat.search.findChat')" align="end" class="ks" @pick="emit('space', $event)" />
        <KitSelect :options="who" :value="from" :label="t('gchat.search.from')" :search="t('gchat.search.findPerson')" align="end" class="ks" @pick="from = $event" />
        <KitSelect :options="holds" :value="has" :label="t('gchat.search.holds')" align="end" class="ks" @pick="has = $event as typeof has" />
        <KitDate :value="since || null" :shown="since ? dayLabel(dayStart(since), now) : t('gchat.search.since')" :label="t('gchat.search.since')" class="kd" @pick="since = $event ?? ''" /><KitDate :value="until || null" :shown="until ? dayLabel(dayStart(until), now) : t('gchat.search.until')" :label="t('gchat.search.until')" class="kd" @pick="until = $event ?? ''" />
      </template>
    </header>
    <i class="hr" data-h="rule" data-k="1.25" aria-hidden="true"></i>
    <div class="fl">
      <p v-if="problem" class="mid"><Icon name="info" :size="18" /><span>{{ problemText(problem) }}</span><button type="button" class="ab" data-h="btn" data-cut="3" @click="ask()">{{ t("gchat.again") }}</button></p>
      <p v-else-if="!found && busy" class="mid"><Spinner :size="16" /></p>
      <p v-else-if="!groups.length && which === 'home' && total" class="mid"><Icon name="chat" :size="20" /><span>{{ t("gchat.home.sum", { count: total }) }}</span></p>
      <p v-else-if="!groups.length" class="mid"><Icon :name="which === 'home' ? 'check' : which === 'mentions' ? 'at' : 'search'" :size="20" /><span>{{ t(which === "home" ? "gchat.home.none" : which === "mentions" ? "gchat.mentions.none" : query?.trim() || from || has || props.in ? "gchat.search.none" : "gchat.search.start") }}</span></p>
      <div v-for="(group, nth) in groups" :key="group.space" class="cx">
        <i v-if="nth" class="cr" data-h="rule" aria-hidden="true"></i>
        <div class="ch">
          <GAva :row="rowOf(group.space) ?? { kind: 'space', title: group.title, space: group.space }" :size="26" /><b>{{ group.title }}</b><small v-if="which === 'home'">{{ why(group.space) }}</small><span class="g"></span>
          <button v-if="which === 'home'" type="button" class="ib" data-h="btn" data-quiet :title="t('gchat.markRead')" :aria-label="t('gchat.markRead')" @click="tried(() => api.gchatRead(group.space))"><Icon name="check" :size="14" /></button>
          <button type="button" class="ab" data-h="btn" data-quiet data-cut="3" @click="openChat(group.space)">{{ t("common.open") }}<Icon name="chevron" :size="11" /></button>
        </div>
        <div v-for="(msg, at) in group.msgs" :key="msg.name" class="one">
          <GMessage :msg="msg" :space="group.space" small :cont="cont(group.msgs, at)" :acts="actsIn(group.space)" :find="which === 'search' ? query : ''" @jump="emit('jump', group.space, $event)" />
          <button v-if="which !== 'home'" type="button" class="go" data-h="btn" data-quiet data-cut="3" @click="emit('jump', group.space, msg.name)">{{ t("gchat.search.goTo") }}</button>
        </div>
        <GComposer v-if="replying === group.space" :ref="(el) => (composers[group.space] = el as InstanceType<typeof GComposer> | null)" :space="group.space" :hint="t('gchat.box.hint', { chat: group.title })" small class="rp" />
        <button v-else-if="which === 'home'" type="button" class="ab rb" data-h="btn" data-cut="3" @click="reply(group.space)"><Icon name="reply" :size="12" />{{ t("gchat.home.reply") }}</button>
      </div>
      <button v-if="next" type="button" class="ab more" data-h="btn" data-cut="3" :disabled="busy" @click="ask(true)"><Spinner v-if="busy" :size="11" />{{ t("gchat.older") }}</button>
    </div>
  </section>
</template>

<style scoped src="../mail/reset.css"></style>
<style scoped>
.fd {
  min-width: 0;
  min-height: 0;
  display: flex;
  flex-direction: column;
  overflow: hidden;
}
.fh {
  flex-shrink: 0;
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px 10px;
  min-height: 54px;
  min-width: var(--held, 0);
  padding: 12px 16px 10px 20px;
  font-size: 14px;
  color: var(--text-strong);
}
/* Under the head: what scrolls ends at a line, not in the air. */
.hr {
  flex-shrink: 0;
}
.fh small {
  font-size: 12px;
  color: var(--text-subtle);
}
.g {
  flex: 1;
}
.ks {
  width: 144px;
}
.kd {
  width: 118px;
}
.ab {
  width: auto;
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 24px;
  padding: 0 10px;
  font-size: 12px;
  white-space: nowrap;
  color: var(--text-soft);
}
.fl {
  flex: 1;
  min-height: 0;
  overflow: hidden auto;
  display: flex;
  flex-direction: column;
  gap: 12px;
  padding: 12px 12px 18px;
}
.fl > :not(.more) {
  min-width: calc(var(--held, 0px) - 24px);
}
.cx {
  flex-shrink: 0;
  width: 100%;
}
/* The chats lie on the pane itself, a line between one and the next. */
.cr {
  display: block;
  margin: 0 8px 12px;
}
.ch {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 0 0 6px 8px;
  font-size: 13px;
  color: var(--text-strong);
}
.ch b {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.ch small {
  flex-shrink: 0;
  font-size: 11.5px;
  color: var(--claude-text);
}
.ib {
  width: 26px;
  height: 26px;
  display: grid;
  place-items: center;
  padding: 0;
  color: var(--text-muted);
}
.one {
  position: relative;
}
.go {
  width: auto;
  margin: 0 0 4px 36px;
  height: 22px;
  padding: 0 8px;
  font-size: 11.5px;
  color: var(--text-subtle);
}
.rb {
  margin: 6px 0 0 44px;
}
.rp {
  margin-top: 8px;
  padding: 0;
}
.more {
  align-self: center;
}
.mid {
  flex: 1;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 12px;
  margin: 0;
  min-height: 200px;
  font-size: 12.5px;
  text-align: center;
  color: var(--text-subtle);
}
</style>
