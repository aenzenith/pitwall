<script setup lang="ts">
// Google Chat's page (the user's pick, 27 Dec: Y1): the chats on the left, the one being read in the
// middle, its thread or its details on the right. Before the account is connected it says what the
// page is for and has the way in.
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";

import ContextMenu from "../../components/ContextMenu.vue";
import Icon from "../../components/Icon.vue";
import Spinner from "../../components/Spinner.vue";
import { floatChat, KIND_ICON, openChat, picked, place, problemOf, problemText, rowOf, say, sheet, side, view, loadView } from "../../lib/gchat/store";
import { projectName, rowMenu } from "../../lib/gchat/rows";
import { t } from "../../lib/i18n";
import { composing } from "../../lib/platform";
import { api } from "../../lib/store";
import GAva from "./GAva.vue";
import GFeed from "./GFeed.vue";
import GInfo from "./GInfo.vue";
import GList from "./GList.vue";
import GPop from "./GPop.vue";
import GStatus from "./GStatus.vue";
import GTalk from "./GTalk.vue";
import GThread from "./GThread.vue";

const emit = defineEmits<{ openSettings: [] }>();

const account = computed(() => view.value?.account ?? null);
const out = computed(() => !!view.value && !account.value);
const row = computed(() => rowOf(picked.value));
const unread = computed(() => side.value.rows.reduce((sum, each) => sum + (each.muted ? 0 : each.unread), 0));

/* The right column. */
const beside = ref<"thread" | "info" | null>(null);
const thread = ref("");
const threadIn = ref("");
const at = ref<string | null>(null);
const talk = ref<InstanceType<typeof GTalk> | null>(null);
function openThread(name: string, space = picked.value ?? ""): void {
  thread.value = name;
  threadIn.value = space;
  beside.value = "thread";
}
watch(picked, () => beside.value === "thread" && threadIn.value !== picked.value && (beside.value = null));
watch(place, () => {
  if (beside.value === "info" && place.value !== "talk") beside.value = null;
  // One opened from the lists, and then a chat it isn't in.
  if (beside.value === "thread" && place.value === "talk" && threadIn.value !== picked.value) beside.value = null;
});
const withSide = computed(() => (beside.value === "thread" && !!thread.value) || (beside.value === "info" && place.value === "talk" && !!picked.value));

/* It opens and shuts by its width, the chat giving up that room as it goes; what it holds is laid
   out at its full width all the way, so no line of it wraps anew. The chat's top edge, which rises
   to the right while nothing stands there, comes level at the same pace. */
const leaving = ref(false);
const rise = ref<number | undefined>();
const RISE = 16;
let sized: ResizeObserver | null = null;
function sideComes(el: Element): void {
  leaving.value = false;
  sized?.disconnect();
  // Its head has the full width, however wide the pane is.
  sized = new ResizeObserver(() => (rise.value = RISE * (1 - (el as HTMLElement).offsetWidth / (el.querySelector("header")?.offsetWidth || 1))));
  sized.observe(el);
}
function sideGone(): void {
  leaving.value = false;
  sized?.disconnect();
  rise.value = undefined;
}

/* No room for three columns (the style's own 880 px): the pane stands over the chat. */
const page = ref<HTMLElement | null>(null);
const narrow = ref(false);
let width: ResizeObserver | null = null;

async function jump(space: string, name: string): Promise<void> {
  if (place.value === "talk" && picked.value === space) return void talk.value?.jump(name);
  at.value = name;
  openChat(space);
  await nextTick();
  setTimeout(() => (at.value = null), 1500);
}

/* The search. */
const query = ref("");
const searchIn = ref("");
const field = ref<HTMLInputElement | null>(null);
let was: "talk" | "home" | "mentions" = "home";
function search(): void {
  if (place.value !== "search") was = place.value;
  place.value = "search";
}
function searchHere(): void {
  searchIn.value = picked.value ?? "";
  search();
  field.value?.focus();
}
function leaveSearch(): void {
  query.value = "";
  searchIn.value = "";
  if (place.value === "search") place.value = was === "talk" && !picked.value ? "home" : was;
  field.value?.blur();
}
function onKey(event: KeyboardEvent): void {
  if (composing(event) || event.defaultPrevented) return;
  if (event.key === "Escape" && beside.value && !document.querySelector("dialog[open]")) {
    event.preventDefault();
    beside.value = null;
    talk.value?.focus();
  }
}

/* The user's own status. */
const own = ref<HTMLElement | null>(null);
const stating = ref(false);
const TONE = { active: "run", away: "warn", dnd: "bad", idle: "off" } as const;
const state = computed(() => side.value.status?.state ?? "active");

/* The chat's head. */
const menu = ref<InstanceType<typeof ContextMenu> | null>(null);
function more(event: MouseEvent): void {
  if (!row.value) return;
  const box = (event.currentTarget as HTMLElement).getBoundingClientRect();
  menu.value?.show({ clientX: box.left, clientY: box.bottom + 4 }, rowMenu(row.value, { info: () => (beside.value = "info") }));
}
const about = computed(() => {
  const chat = row.value;
  if (!chat) return "";
  if (chat.kind === "direct" || chat.kind === "app") return chat.kind === "app" ? t("gchat.msg.app") : (side.value.people[chat.user ?? ""]?.email ?? "");
  return [chat.people ? t("gchat.people.count", { count: chat.people }) : "", chat.outside ? t("gchat.info.outside") : ""].filter(Boolean).join(" · ");
});

/* The way in. */
const signing = ref(false);
async function signIn(): Promise<void> {
  if (signing.value) return void api.gchatSignInCancel();
  signing.value = true;
  try {
    view.value = await api.gchatSignIn();
  } catch (error) {
    const problem = problemOf(error);
    if (problem !== "cancelled") say(problemText(problem));
  } finally {
    signing.value = false;
  }
}

onMounted(() => {
  if (!view.value) void loadView();
  window.addEventListener("keydown", onKey);
  width = new ResizeObserver(([entry]) => (narrow.value = entry.contentRect.width <= 880));
  if (page.value) width.observe(page.value);
});
onBeforeUnmount(() => {
  width?.disconnect();
  sized?.disconnect();
  window.removeEventListener("keydown", onKey);
});
</script>

<template>
  <main ref="page" class="gc">
    <header class="bar" data-on-road data-tauri-drag-region>
      <div class="heading" data-tauri-drag-region><span class="title">{{ t("gchat.page") }}</span><span class="subtitle">{{ account ? [account.address, unread ? t("gchat.unread", { count: unread }) : ""].filter(Boolean).join(" · ") : t("gchat.notConnected") }}</span></div>
      <span class="grow" data-tauri-drag-region></span>
      <template v-if="account">
        <label class="search" data-h="field"><Icon name="search" :size="13" /><input ref="field" v-model="query" type="search" spellcheck="false" :placeholder="t('gchat.search.placeholder')" :aria-label="t('gchat.search.placeholder')" @focus="search" @keydown.esc.stop.prevent="leaveSearch" /><button v-if="place === 'search'" type="button" class="x" data-h="btn" data-quiet :aria-label="t('gchat.search.leave')" :title="t('gchat.search.leave')" @click="leaveSearch"><Icon name="close" :size="10" /></button></label>
        <button ref="own" type="button" class="ab" data-h="btn" data-cut="5" :data-sel="stating ? '1' : undefined" :title="t('gchat.status.title')" @click="stating = !stating"><i data-h="dot" :data-tone="TONE[state]" class="sd"></i><span v-if="side.status?.text" class="sw">{{ side.status.emoji }} {{ side.status.text }}</span><template v-else>{{ t(`gchat.status.${state}`) }}</template><Icon name="chevron-down" :size="11" /></button>
        <button type="button" class="ab" data-h="btn" data-primary data-cut="5" @click="sheet = { kind: 'new', tab: 'chat' }"><Icon name="plus" :size="13" />{{ t("gchat.new.chat") }}</button>
      </template>
    </header>

    <div v-if="out || !view" class="body solo">
      <section class="ccol" data-h="sheet" data-bend="none" data-cut="4 14 4 14" data-grid="0 0 0 0">
        <div v-if="!view" class="empty"><Spinner :size="18" /></div>
        <div v-else class="empty">
          <Icon name="chat" :size="28" /><b>{{ t("gchat.empty.title") }}</b><span>{{ t("gchat.empty.text") }}</span>
          <button v-if="view.built || view.ownClient" type="button" class="ab" data-h="btn" data-primary data-cut="5" @click="signIn"><Spinner v-if="signing" :size="12" /><Icon v-else name="globe" :size="14" />{{ t(signing ? "gchat.signInStop" : "gchat.signIn") }}</button>
          <button type="button" class="ab" data-h="btn" data-quiet data-cut="4" @click="emit('openSettings')">{{ t("gchat.empty.settings") }}</button>
          <small>{{ t("gchat.empty.foot") }}</small>
        </div>
      </section>
    </div>

    <div v-else :class="['body', { withside: withSide, held: withSide || leaving }]">
      <GList @info="beside = 'info'" />
      <GFeed v-if="place !== 'talk'" :which="place" :query="query" :in="searchIn" @thread="openThread" @jump="jump" @space="searchIn = $event" />
      <section v-else-if="picked" class="ccol" data-h="sheet" data-bend="right" :data-rise="rise" data-cut="12 12 4 4" data-grid="0 0 0 0">
        <div class="ch">
          <GAva v-if="row" :row="row" :size="32" />
          <button type="button" class="ct" @click="beside = beside === 'info' ? null : 'info'"><b>{{ row?.title ?? "…" }}</b><small v-if="about">{{ about }}</small></button>
          <button v-for="path in row?.everywhere ? [] : row?.projects.slice(0, 2)" :key="path" type="button" class="ab sm pj" data-h="btn" data-cut="3" :title="t('gchat.boundTo')" @click="beside = 'info'"><Icon name="link" :size="11" />{{ projectName(path) }}</button>
          <span class="grow"></span>
          <button type="button" class="ib" data-h="btn" data-quiet :title="t('gchat.search.here')" :aria-label="t('gchat.search.here')" @click="searchHere"><Icon name="search" :size="15" /></button>
          <button type="button" class="ib" data-h="btn" data-quiet :title="t('gchat.float.open')" :aria-label="t('gchat.float.open')" @click="floatChat(picked)"><Icon name="panel-float" :size="15" /></button>
          <button type="button" class="ib" data-h="btn" data-quiet :data-sel="beside === 'info' ? '1' : undefined" :title="t('gchat.info.title')" :aria-label="t('gchat.info.title')" @click="beside = beside === 'info' ? null : 'info'"><Icon name="info" :size="15" /></button>
          <button type="button" class="ib" data-h="btn" data-quiet :title="t('gchat.more')" :aria-label="t('gchat.more')" aria-haspopup="menu" @click="more"><Icon name="more" :size="15" /></button>
        </div>
        <i class="hr" data-h="rule" data-k="1.25" aria-hidden="true"></i>
        <GTalk ref="talk" :space="picked" :at="at" :covered="withSide && narrow" @thread="openThread" />
      </section>
      <section v-else class="ccol" data-h="sheet" data-bend="right" data-cut="12 12 4 4" data-grid="0 0 0 0"><div class="empty"><Icon :name="KIND_ICON.space" :size="22" /><span>{{ t("gchat.pick") }}</span></div></section>
      <Transition name="side" @before-enter="sideComes" @before-leave="leaving = true" @after-leave="sideGone">
        <div v-if="withSide" class="slot">
          <GThread v-if="beside === 'thread' && thread" :key="thread" :thread="thread" :space="threadIn" @close="beside = null" />
          <GInfo v-else-if="picked" :space="picked" @close="beside = null" @jump="(name) => talk?.jump(name)" />
        </div>
      </Transition>
    </div>
    <GPop v-if="stating" :anchor="own" :w="348" end :label="t('gchat.status.title')" @close="stating = false"><GStatus @close="stating = false" /></GPop>
    <ContextMenu ref="menu" />
  </main>
</template>

<style scoped src="../mail/reset.css"></style>
<style scoped>
.gc {
  container: gchat / inline-size;
  position: relative;
  flex-grow: 1;
  min-width: 0;
  min-height: 0;
  display: flex;
  flex-direction: column;
  overflow: clip;
}
.bar {
  flex-shrink: 0;
  display: flex;
  align-items: center;
  gap: 10px;
  height: 56px;
  padding: 0 18px 0 22px;
}
.heading {
  min-width: 0;
  display: flex;
  flex-direction: column;
}
.title {
  font-size: 15px;
  font-weight: 600;
  color: var(--text-strong);
}
.subtitle {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 12px;
  color: var(--text-subtle);
}
.grow {
  flex: 1;
  align-self: stretch;
}
.search {
  display: flex;
  align-items: center;
  gap: 7px;
  flex: 0 1 260px;
  min-width: 120px;
  height: 28px;
  padding: 0 5px 0 10px;
  color: var(--text-faint);
}
.search input {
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
.search input::-webkit-search-cancel-button {
  display: none;
}
.x {
  width: 20px;
  height: 20px;
  display: grid;
  place-items: center;
  padding: 0;
  color: var(--text-faint);
}
.ab {
  width: auto;
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 28px;
  padding: 0 12px 0 10px;
  font-size: 12.5px;
  white-space: nowrap;
  color: var(--text-strong);
}
.ab.sm {
  height: 24px;
  padding: 0 9px;
  font-size: 11.5px;
  color: var(--text-soft);
}
.pj {
  font-family: var(--font-mono);
}
.sd {
  width: 7px;
  height: 7px;
}
.sw {
  max-width: 150px;
  overflow: hidden;
  text-overflow: ellipsis;
}
.body {
  flex: 1;
  min-height: 0;
  display: flex;
  gap: 14px;
  padding: 20px 14px 14px;
  --list: 248px;
  --side: 336px;
}
.body > :first-child {
  flex: 0 0 var(--list);
  transition: flex-basis 0.22s cubic-bezier(0.2, 0.8, 0.2, 1);
}
.body > :nth-child(2),
.body.solo > :first-child {
  flex: 1 1 0;
  min-width: 0;
}
.slot {
  flex: none;
  display: flex;
  min-height: 0;
  width: var(--side);
}
.slot > * {
  flex: 1;
}
.side-enter-active,
.side-leave-active {
  transition:
    width 0.22s cubic-bezier(0.2, 0.8, 0.2, 1),
    margin-left 0.22s cubic-bezier(0.2, 0.8, 0.2, 1);
}
/* On its way, what it holds keeps its full width (each scroller's insides, not the scroller: the
   kit cuts its marks at that one's box). */
.side-enter-active,
.side-leave-active {
  --held: var(--side);
}
/* Shut, it takes the gap before it along. */
.side-enter-from,
.side-leave-to {
  width: 0;
  margin-left: -14px;
}
@container gchat (max-width: 1080px) {
  .body {
    --side: 300px;
  }
  .body.withside {
    --list: 208px;
  }
}
/* No room for three: the pane beside the chat takes its whole place until it is closed. */
@container gchat (max-width: 880px) {
  .body {
    --list: 208px;
    --side: calc(100cqw - 250px);
  }
  .slot {
    margin-left: -14px;
  }
  .body.held > :nth-child(2) {
    --held: var(--side);
  }
  .body.held:not(:has(> .side-enter-active, > .side-leave-active)) > :nth-child(2) {
    visibility: hidden;
  }
  .pj {
    display: none;
  }
}
@media (prefers-reduced-motion: reduce) {
  .body > :first-child,
  .side-enter-active,
  .side-leave-active {
    transition: none;
  }
}
.ccol {
  min-width: 0;
  min-height: 0;
  display: flex;
  flex-direction: column;
  overflow: hidden;
}
.ch {
  flex-shrink: 0;
  display: flex;
  align-items: center;
  gap: 10px;
  min-width: var(--held, 0);
  height: 54px;
  padding: 2px 14px 0 18px;
}
/* Under the head: what scrolls ends at a line, not in the air. */
.hr {
  flex-shrink: 0;
}
.ct {
  min-width: 0;
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  padding: 0;
  border: 0;
  background: none;
  font: inherit;
  text-align: left;
}
.ct b,
.ct small {
  max-width: 100%;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.ct b {
  font-size: 14px;
  font-weight: 600;
  color: var(--text-strong);
}
.ct small {
  font-size: 11.5px;
  color: var(--text-subtle);
}
.ib {
  width: 28px;
  height: 28px;
  flex-shrink: 0;
  display: grid;
  place-items: center;
  padding: 0;
  color: var(--text-muted);
}
.empty {
  max-width: 430px;
  margin: auto;
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 11px;
  font-size: 12.5px;
  line-height: 1.55;
  text-align: center;
  color: var(--text-subtle);
}
.empty b {
  font-size: 15px;
  font-weight: 500;
  color: var(--text-strong);
}
.empty small {
  font-size: 11.5px;
  color: var(--text-faint);
}
</style>
