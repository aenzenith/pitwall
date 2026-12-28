<script setup lang="ts">
// A chat's own page beside it: what it is, how it tells of itself, the projects it is bound to and
// what their agents may do in it, who is in it, what is pinned and what was shared. What is
// changed here is changed in Google Chat, for everyone where it is everyone's.
import { computed, ref, watch } from "vue";

import ContextMenu from "../../components/ContextMenu.vue";
import Icon from "../../components/Icon.vue";
import KitSelect from "../../components/KitSelect.vue";
import Spinner from "../../components/Spinner.vue";
import { infoWords, lineOf, me, meet, moved, nameOf, openInGoogle, personOf, problemOf, problemText, rowOf, say, sheet, side, tried, view } from "../../lib/gchat/store";
import { askLeave, defaultSection, moveTo, newSection, sectionTitle, setTell, tellsFor } from "../../lib/gchat/rows";
import { t } from "../../lib/i18n";
import { shortWhen } from "../../lib/mail";
import { api, now, snapshot } from "../../lib/store";
import type { GChatFoundOne, GChatInfo, GChatMember, GChatMsg, GChatPerson, GChatProblem, GChatRight } from "../../lib/types";
import GAsked from "./GAsked.vue";
import GAva from "./GAva.vue";
import GEmoji from "./GEmoji.vue";
import GPeople from "./GPeople.vue";
import GPop from "./GPop.vue";

const props = defineProps<{ space: string }>();
const emit = defineEmits<{ close: []; jump: [name: string] }>();

const info = ref<GChatInfo | null>(null);
const problem = ref<GChatProblem | null>(null);
const row = computed(() => rowOf(props.space));

async function read(): Promise<void> {
  const space = props.space;
  try {
    const came = await api.gchatInfo(space);
    if (space !== props.space) return;
    meet(Object.fromEntries(came.members.map((member) => [member.person.user, member.person])));
    info.value = came;
    problem.value = null;
  } catch (error) {
    if (space === props.space) problem.value = problemOf(error);
  }
}
type Tab = "people" | "pins" | "files" | "links";
const tab = ref<Tab>("people");

/** Something changed in Google Chat: the pane takes what came back. */
async function take(act: () => Promise<GChatInfo>): Promise<void> {
  const space = props.space;
  const came = await act();
  if (space === props.space) info.value = came;
}
/** The same, saying why when it didn't. A dialog's own act is `take`: it stays open and says it. */
const change = (act: () => Promise<GChatInfo>): Promise<boolean> => tried(() => take(act));

/* ---------- what it is ---------- */

const face = ref<HTMLElement | null>(null);
const facing = ref(false);
const isSpace = computed(() => info.value?.kind === "space");
const can = computed(() => isSpace.value && !!info.value?.manages);
function rename(): void {
  sheet.value = { kind: "name", title: t("gchat.info.rename"), label: t("gchat.info.name"), value: info.value?.title ?? "", yes: t("common.save"), run: (name) => take(() => api.gchatSpaceEdit(props.space, "name", name)) };
}
const writing = ref<"description" | "guidelines" | null>(null);
const words = ref("");
/** The one being saved. What is typed is held until Google took it or the user cancels: it is there
 * again after a failure, another chat or another page. */
const savingWords = ref("");
const wordsKey = computed(() => `${props.space}/${writing.value}`);
function write(what: "description" | "guidelines"): void {
  writing.value = what;
  words.value = infoWords.get(wordsKey.value) ?? info.value?.[what] ?? "";
}
function leaveWords(): void {
  if (savingWords.value === wordsKey.value) return;
  infoWords.delete(wordsKey.value);
  writing.value = null;
}
async function saveWords(): Promise<void> {
  const what = writing.value;
  const key = wordsKey.value;
  if (!what || savingWords.value) return;
  savingWords.value = key;
  if (await change(() => api.gchatSpaceEdit(props.space, what, words.value))) {
    infoWords.delete(key);
    if (wordsKey.value === key) writing.value = null;
  }
  savingWords.value = "";
}

/* ---------- how it tells ---------- */

const tells = computed(() => tellsFor(info.value?.kind ?? "space").map((value) => ({ value, label: t(`gchat.tell.${value}`) })));
async function tell(change: { setting?: string; muted?: boolean }): Promise<boolean> {
  const space = props.space;
  const went = await setTell(space, change);
  if (went && info.value && space === props.space) info.value = { ...info.value, ...change };
  return went;
}
/* A switch the click turned goes back to what stands in Google Chat when that didn't change. */
async function mute(event: Event): Promise<void> {
  const box = event.target as HTMLInputElement;
  if (!(await tell({ muted: box.checked }))) box.checked = !!info.value?.muted;
}
async function keepHistory(event: Event): Promise<void> {
  const box = event.target as HTMLInputElement;
  if (!(await change(() => api.gchatSpaceEdit(props.space, "history", box.checked ? "on" : "off")))) box.checked = !info.value?.offRecord;
}
const sections = computed(() => side.value.sections.filter((section) => section.kind === "CUSTOM_SECTION" || section.kind === defaultSection({ kind: info.value?.kind ?? "space" })).map((section) => ({ value: section.name, label: sectionTitle(section) })));
const section = computed(() => row.value?.section ?? side.value.sections.find((each) => each.kind === defaultSection({ kind: info.value?.kind ?? "space" }))?.name ?? null);
function toSection(value: string): void {
  if (value === "+") newSection(props.space);
  else void moveTo(props.space, value);
}

/* ---------- its projects, and what their agents may do ---------- */

const RIGHTS: GChatRight[] = ["none", "read", "ask", "send"];
const rights = computed(() => RIGHTS.map((value) => ({ value, label: t(`gchat.right.${value}`) })));
const bound = computed(() => (view.value?.bound ?? info.value?.bound ?? []).filter((each) => each.space === props.space));
const everywhere = computed(() => bound.value.some((each) => each.path === "*"));
const free = computed(() => [...(everywhere.value ? [] : [{ value: "*", label: t("board.allProjects") }]), ...(snapshot.value?.projects ?? []).filter((project) => !bound.value.some((each) => each.path === project.path)).map((project) => ({ value: project.path, label: project.name }))]);
const unbindTitle = (path: string): string => t(everywhere.value && path !== "*" ? "gchat.reach.back" : "gchat.info.unbind");
async function bind(path: string, agents: GChatRight): Promise<void> {
  await tried(async () => (view.value = await api.gchatBind(props.space, path, agents)));
}
async function unbind(path: string): Promise<void> {
  await tried(async () => (view.value = await api.gchatUnbind(props.space, path)));
}

/* ---------- who is in it ---------- */

const adding = ref(false);
const picked = ref<GChatPerson[]>([]);
const saving = ref(false);
async function add(): Promise<void> {
  if (!picked.value.length || saving.value) return;
  saving.value = true;
  const space = props.space;
  await tried(async () => {
    const came = await api.gchatMemberAdd(space, picked.value.map((person) => person.user));
    if (space !== props.space) return;
    info.value = came;
    picked.value = [];
    adding.value = false;
    say(t("gchat.info.added"));
  });
  saving.value = false;
}
const menu = ref<InstanceType<typeof ContextMenu> | null>(null);
/** The member the pointer or the keyboard is on: a class, not `:hover` alone, so that the kit, which
    draws the row's button, hears of it. */
const over = ref("");
const held = ref("");
function memberMenu(event: MouseEvent, member: GChatMember): void {
  const mail = member.person.email;
  const own = member.person.user === me.value;
  menu.value?.show(event, [
    ...(mail ? [{ kind: "item" as const, key: "mail", label: t("gchat.info.copyMail"), icon: "copy" as const, run: () => void api.copyText(mail) }] : []),
    ...(can.value && !own && !member.group
      ? [
          { kind: "head" as const, key: "h", label: t("gchat.info.role") },
          ...(["owner", "manager", "member"] as const).map((role) => ({ kind: "item" as const, key: role, label: t(`gchat.role.${role}`), icon: member.role === role ? ("check" as const) : undefined, run: () => void change(() => api.gchatMemberRole(member.member, role)) })),
          { kind: "sep" as const, key: "s" },
          {
            kind: "item" as const,
            key: "out",
            label: t("gchat.info.remove"),
            icon: "close" as const,
            danger: true,
            run: () => (sheet.value = { kind: "confirm", title: t("gchat.info.removeTitle", { name: member.person.name || nameOf(member.person.user) }), text: t("gchat.info.removeText"), yes: t("gchat.info.removeYes"), danger: true, run: () => take(() => api.gchatMemberRemove(member.member)) }),
          },
        ]
      : []),
  ]);
}
const memberNote = (member: GChatMember): string => (member.invited ? t("gchat.info.invited") : member.role !== "member" ? t(`gchat.role.${member.role}`) : member.outside ? t("gchat.info.outsider") : member.person.app ? t("gchat.msg.app") : "");

/* ---------- pinned and shared ---------- */

const pins = ref<GChatMsg[] | null>(null);
const shared = ref<{ of: Tab; list: GChatFoundOne[]; next: string | null } | null>(null);
const reading = ref(false);
/** Why the tab's list couldn't be read, while there is none to show. */
const tabProblem = ref<GChatProblem | null>(null);
let tabAsked = 0;
async function readTab(more = false): Promise<void> {
  const mine = ++tabAsked;
  const space = props.space;
  const of = tab.value;
  tabProblem.value = null;
  reading.value = of !== "people";
  if (of === "people") return;
  try {
    if (of === "pins") {
      const came = await api.gchatPins(space);
      if (mine === tabAsked) pins.value = came;
    } else {
      const came = await api.gchatShared(space, of === "links", more ? (shared.value?.next ?? null) : null);
      meet(came.people);
      if (mine === tabAsked) shared.value = { of, list: [...(more && shared.value?.of === of ? shared.value.list : []), ...came.found], next: came.next ?? null };
    }
  } catch (error) {
    if (mine !== tabAsked) return;
    if (of === "pins" ? pins.value : shared.value?.of === of) say(problemText(problemOf(error)));
    else tabProblem.value = problemOf(error);
  } finally {
    if (mine === tabAsked) reading.value = false;
  }
}
watch(tab, () => void readTab());
watch(moved, ({ space }) => space === props.space && tab.value === "pins" && void readTab());
async function unpin(msg: GChatMsg): Promise<void> {
  if (await tried(() => api.gchatPin(msg.name, false))) pins.value = (pins.value ?? []).filter((each) => each.name !== msg.name);
}
type Shared = { key: string; name: string; note: string; icon: "file" | "image" | "folder" | "link" | "video" | "calendar"; msg: GChatMsg; at: number; url: string };
const things = computed<Shared[]>(() =>
  (shared.value?.of === tab.value ? shared.value.list : []).flatMap(({ msg }): Shared[] => {
    const by = `${nameOf(msg.user)} · ${shortWhen(msg.at, now.value)}`;
    if (tab.value === "files") return msg.files.map((file, at) => ({ key: `${msg.name}/${at}`, name: file.name || t("gchat.file.unnamed"), note: by, icon: file.link ? ("folder" as const) : /^image\//.test(file.kind) ? ("image" as const) : ("file" as const), msg, at, url: file.link ?? "" }));
    return msg.links.filter((link) => link.kind !== "gif").map((link, at) => ({ key: `${msg.name}/l${at}`, name: link.title || link.url.replace(/^https:\/\/(www\.)?/, ""), note: by, icon: link.kind === "meet" ? ("video" as const) : link.kind === "drive" ? ("folder" as const) : link.kind === "calendar" ? ("calendar" as const) : ("link" as const), msg, at, url: link.url }));
  }),
);
async function openThing(thing: Shared): Promise<void> {
  if (thing.url) return void api.openUrl(thing.url);
  await tried(async () => {
    if (await api.gchatFileSave(thing.msg.name, thing.at)) say(t("gchat.file.saved"), { label: t("gchat.file.show"), run: () => void api.gchatFileReveal() });
  });
}
const TABS: Tab[] = ["people", "pins", "files", "links"];
const other = computed(() => (row.value?.user ? personOf(row.value.user) : null));

/* ---------- another chat, another pane ---------- */

watch(
  () => props.space,
  () => {
    info.value = null;
    problem.value = null;
    pins.value = null;
    shared.value = null;
    adding.value = false;
    picked.value = [];
    writing.value = null;
    facing.value = false;
    tab.value = "people";
    void readTab();
    void read();
  },
  { immediate: true },
);
</script>

<template>
  <section class="scol" data-h="sheet" data-bend="right" data-cut="14 4 14 4" data-grid="0 0 0 0" :aria-label="t('gchat.info.title')">
    <header class="sh"><b>{{ t("gchat.info.title") }}</b><span class="g"></span><button type="button" class="ib" data-h="btn" data-quiet :title="t('common.close')" :aria-label="t('common.close')" @click="emit('close')"><Icon name="close" :size="13" /></button></header>
    <i class="hr" data-h="rule" data-k="1.25" aria-hidden="true"></i>
    <div class="sl"><div class="in">
      <p v-if="problem" class="none">{{ problemText(problem) }}</p>
      <p v-else-if="!info" class="none"><Spinner :size="14" /></p>
      <template v-else>
        <div class="hero">
          <button v-if="can" ref="face" type="button" class="fc" data-h="btn" data-quiet :title="t('gchat.info.emoji')" :aria-label="t('gchat.info.emoji')" @click="facing = !facing"><GAva :row="{ kind: info.kind, title: info.title, emoji: info.emoji, space }" :size="44" /></button>
          <GAva v-else :row="row ?? { kind: info.kind, title: info.title, emoji: info.emoji, space }" :size="44" dot />
          <div class="ht">
            <span class="hn"><b>{{ info.title }}</b><button v-if="can" type="button" class="ib s" data-h="btn" data-quiet :title="t('gchat.info.rename')" :aria-label="t('gchat.info.rename')" @click="rename"><Icon name="pencil" :size="11" /></button></span>
            <small v-if="other?.email">{{ other.email }}</small>
            <small v-if="info.outside">{{ t("gchat.info.outside") }}</small>
          </div>
        </div>
        <template v-if="isSpace">
          <div v-for="what in (['description', 'guidelines'] as const)" :key="what" class="wd">
            <template v-if="writing === what">
              <textarea v-model="words" data-h="field" rows="4" :maxlength="what === 'description' ? 4096 : 5000" :aria-label="t(`gchat.info.${what}`)" :readonly="savingWords === wordsKey" @input="infoWords.set(wordsKey, words)" @keydown.esc.stop.prevent="leaveWords"></textarea>
              <div class="end"><button type="button" class="ab" data-h="btn" data-cut="3" :disabled="savingWords === wordsKey" @click="leaveWords">{{ t("common.cancel") }}</button><button type="button" class="ab" data-h="btn" data-primary data-cut="3" :disabled="!!savingWords" @click="saveWords"><Spinner v-if="savingWords === wordsKey" :size="10" />{{ t("common.save") }}</button></div>
            </template>
            <template v-else>
              <p v-if="info[what]" :class="{ q: what === 'guidelines' }"><small v-if="what === 'guidelines'">{{ t("gchat.info.guidelines") }}</small>{{ info[what] }}</p>
              <button v-if="can" type="button" class="lk" @click="write(what)">{{ t(info[what] ? `gchat.info.${what}Edit` : `gchat.info.${what}Add`) }}</button>
            </template>
          </div>
        </template>
        <div class="rows">
          <div class="r"><span>{{ t("gchat.tell.title") }}</span><KitSelect :options="tells" :value="info.setting ?? null" :label="t('gchat.tell.title')" placeholder="…" align="end" class="ks" @pick="tell({ setting: $event })" /></div>
          <label class="r"><span>{{ t("gchat.tell.mute") }}</span><input type="checkbox" role="switch" data-h="switch" :checked="info.muted" @change="mute" /></label>
          <div v-if="sections.length" class="r"><span>{{ t("gchat.section.title") }}</span><KitSelect :options="[...sections, { value: '+', label: t('gchat.section.newWith'), quiet: true }]" :value="section" :label="t('gchat.section.title')" align="end" class="ks" @pick="toSection" /></div>
          <label v-if="can" class="r"><span>{{ t("gchat.info.history") }}</span><input type="checkbox" role="switch" data-h="switch" :checked="!info.offRecord" @change="keepHistory" /></label>
        </div>

        <template v-if="info.kind !== 'app'">
          <div class="gl section-label"><span>{{ t("gchat.info.projects") }}</span></div>
          <div v-for="each in bound" :key="each.path" class="bd" data-h="card" data-cut="5">
            <div class="bh"><Icon name="link" :size="12" /><b :class="{ all: each.path === '*' }">{{ each.path === "*" ? t("board.allProjects") : each.project }}</b><button type="button" class="ib s" data-h="btn" data-quiet :title="unbindTitle(each.path)" :aria-label="unbindTitle(each.path)" @click="unbind(each.path)"><Icon name="close" :size="10" /></button></div>
            <KitSelect :options="rights" :value="each.agents" :label="t('gchat.right.title')" @pick="bind(each.path, $event as GChatRight)" />
            <small>{{ t(`gchat.right.${each.agents}.hint`) }}</small>
          </div>
          <KitSelect v-if="free.length" :options="free" :value="null" :label="t(everywhere ? 'gchat.reach.except' : 'gchat.info.bind')" :action="{ label: t(everywhere ? 'gchat.reach.except' : 'gchat.info.bind'), icon: 'plus' }" :search="t('gchat.info.findProject')" class="ba" @pick="bind($event, bound.find((each) => each.path === '*')?.agents ?? 'ask')" />
          <p v-if="!bound.length" class="none l">{{ t("gchat.info.bindHint") }}</p>
        </template>

        <div class="tabs" data-h="seg" role="tablist"><button v-for="each in TABS" :key="each" type="button" role="tab" :aria-selected="tab === each" :aria-pressed="tab === each" :class="{ on: tab === each }" @click="tab = each">{{ t(`gchat.info.tab.${each}`) }}</button></div>
        <template v-if="tab === 'people'">
          <div class="gl section-label"><span>{{ t("gchat.info.count", { count: info.members.length }) }}</span><button v-if="info.kind === 'space'" type="button" class="ab" data-h="btn" data-cut="3" :data-sel="adding ? '1' : undefined" @click="adding = !adding"><Icon name="plus" :size="10" />{{ t("gchat.info.add") }}</button></div>
          <div v-if="adding" class="ad"><GPeople v-model="picked" :there="info.members.map((member) => member.person.user)" :placeholder="t('gchat.people.placeholder')" /><div class="end"><button type="button" class="ab" data-h="btn" data-primary data-cut="3" :disabled="!picked.length || saving" @click="add"><Spinner v-if="saving" :size="10" />{{ t("gchat.info.addNow") }}</button></div></div>
          <div data-h="list" class="rows">
            <div v-for="member in info.members" :key="member.member" :class="['r', 'pp', { near: over === member.member || held === member.member }]" data-h="row" @contextmenu.prevent="memberMenu($event, member)" @mouseenter="over = member.member" @mouseleave="over = ''" @focusin="held = member.member" @focusout="held = ''">
              <GAva v-if="!member.group" :user="member.person.user" :size="24" dot /><Icon v-else name="users" :size="16" class="gi" />
              <span :title="member.person.email">{{ member.group ? t("gchat.info.group") : member.person.user === me ? t("gchat.you", { name: member.person.name }) : member.person.name || t("gchat.someone") }}</span><small>{{ memberNote(member) }}</small>
              <button v-if="member.person.email || (can && member.person.user !== me)" type="button" class="ib s mo" data-h="btn" data-quiet :title="t('gchat.more')" :aria-label="t('gchat.more')" @click="memberMenu($event, member)"><Icon name="more" :size="13" /></button>
            </div>
          </div>
        </template>
        <div v-else-if="tabProblem" class="none why"><span>{{ problemText(tabProblem) }}</span><button type="button" class="ab" data-h="btn" data-cut="3" @click="readTab()">{{ t("gchat.again") }}</button></div>
        <template v-else-if="tab === 'pins'">
          <p v-if="!pins && reading" class="none"><Spinner :size="13" /></p>
          <p v-else-if="!pins?.length" class="none">{{ t("gchat.info.noPins") }}</p>
          <div data-h="list" class="rows"><div v-for="msg in pins ?? []" :key="msg.name" class="r two" data-h="row" data-press @click="emit('jump', msg.name)"><Icon name="pin" :size="13" /><span class="t2"><b>{{ lineOf(msg) }}</b><small>{{ nameOf(msg.user) }} · {{ shortWhen(msg.at, now) }}</small></span><button type="button" class="ib s" data-h="btn" data-quiet :title="t('gchat.info.unpin')" :aria-label="t('gchat.info.unpin')" @click.stop="unpin(msg)"><Icon name="close" :size="10" /></button></div></div>
        </template>
        <template v-else>
          <p v-if="shared?.of !== tab && reading" class="none"><Spinner :size="13" /></p>
          <p v-else-if="!things.length" class="none">{{ t(tab === "files" ? "gchat.info.noFiles" : "gchat.info.noLinks") }}</p>
          <div data-h="list" class="rows"><div v-for="thing in things" :key="thing.key" class="r two" data-h="row" data-press @click="emit('jump', thing.msg.name)"><Icon :name="thing.icon" :size="14" /><span class="t2"><b :title="thing.name">{{ thing.name }}</b><small>{{ thing.note }}</small></span><button type="button" class="ib s" data-h="btn" data-quiet :title="t(thing.url ? 'gchat.file.open' : 'gchat.file.save')" :aria-label="t(thing.url ? 'gchat.file.open' : 'gchat.file.save')" @click.stop="openThing(thing)"><Icon :name="thing.url ? 'external' : 'download'" :size="12" /></button></div></div>
          <button v-if="shared?.next" type="button" class="ab mr" data-h="btn" data-cut="3" :disabled="reading" @click="readTab(true)">{{ t("gchat.older") }}</button>
        </template>
        <div class="foot"><button type="button" class="ab" data-h="btn" data-quiet data-cut="3" @click="openInGoogle(space)"><Icon name="external" :size="11" />{{ t("gchat.msg.open") }}</button><button v-if="isSpace && row" type="button" class="ab" data-h="btn" data-quiet data-tone="bad" data-cut="3" @click="askLeave(row)">{{ t("gchat.leave.menu") }}</button></div>
      </template>
    </div></div>
    <GAsked :space="space" />
    <GPop v-if="facing" :anchor="face" :w="372" :label="t('gchat.info.emoji')" @close="facing = false">
      <GEmoji plain @pick="(emoji) => ((facing = false), change(() => api.gchatSpaceEdit(space, 'emoji', emoji)))" />
      <button v-if="info?.emoji" type="button" class="ab cl" data-h="btn" data-quiet data-cut="3" @click="((facing = false), change(() => api.gchatSpaceEdit(space, 'emoji', '')))">{{ t("gchat.info.emojiOff") }}</button>
    </GPop>
    <ContextMenu ref="menu" />
  </section>
</template>

<style scoped src="../mail/reset.css"></style>
<style scoped>
.scol {
  min-width: 0;
  min-height: 0;
  display: flex;
  flex-direction: column;
  overflow: clip;
}
/* Laid out at the pane's full width while it opens and shuts (GChatView). */
.sh {
  min-width: var(--held, 0);
}
.in {
  min-width: calc(var(--held, 0px) - 24px);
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
.g {
  flex: 1;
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
.ib.s {
  width: 22px;
  height: 22px;
  color: var(--text-faint);
}
.sl {
  flex: 1;
  min-height: 0;
  overflow: hidden auto;
  padding: 10px 12px 14px;
}
.hero {
  display: flex;
  align-items: center;
  gap: 14px;
  padding: 4px 6px 10px;
}
.fc {
  width: 48px;
  height: 48px;
  display: grid;
  place-items: center;
  padding: 0;
}
.ht {
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
}
.ht small {
  font-size: 11.5px;
  color: var(--text-subtle);
  overflow-wrap: anywhere;
}
.hn {
  display: flex;
  align-items: center;
  gap: 4px;
  font-size: 14px;
  color: var(--text-strong);
}
.wd {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 5px;
  padding: 0 6px 8px;
}
.wd p {
  max-height: 160px;
  overflow: auto;
  margin: 0;
  font-size: 12.5px;
  line-height: 1.5;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
  color: var(--text-soft);
  -webkit-user-select: text;
  user-select: text;
}
.wd p small {
  display: block;
  font-size: 11px;
  color: var(--text-faint);
}
.wd textarea {
  width: 100%;
  padding: 8px 11px;
  font: inherit;
  font-size: 12.5px;
  line-height: 1.5;
  color: var(--text);
  outline: none;
  resize: none;
  -webkit-user-select: text;
  user-select: text;
}
.lk {
  padding: 0;
  border: 0;
  background: none;
  font: inherit;
  font-size: 12px;
  color: var(--text-link);
}
.end {
  align-self: flex-end;
  display: flex;
  justify-content: flex-end;
  gap: 6px;
}
.rows {
  display: flex;
  flex-direction: column;
  gap: 1px;
}
.r {
  display: flex;
  align-items: center;
  gap: 10px;
  min-height: 34px;
  padding: 0 6px;
  font-size: 12.5px;
  color: var(--text);
}
.r > span:not(.ava) {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.r small {
  flex-shrink: 0;
  font-size: 11.5px;
  color: var(--text-faint);
}
.r .mo {
  visibility: hidden;
}
.r.near .mo {
  visibility: visible;
}
.gi {
  width: 24px;
  color: var(--text-faint);
}
.r.two {
  min-height: 42px;
  cursor: pointer;
  color: var(--text-muted);
}
.t2 {
  display: flex;
  flex-direction: column;
  gap: 1px;
}
.t2 b {
  overflow: hidden;
  text-overflow: ellipsis;
  font-weight: 500;
  color: var(--text);
}
.ks {
  width: 156px;
}
.gl {
  display: flex;
  align-items: center;
  justify-content: space-between;
  min-height: 40px;
  padding: 12px 6px 6px 6px;
}
.bd {
  display: flex;
  flex-direction: column;
  gap: 5px;
  margin: 0 6px 8px;
  padding: 7px 8px 10px 12px;
}
.bd small {
  font-size: 11.5px;
  line-height: 1.45;
  color: var(--text-subtle);
}
.bh {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 12.5px;
  color: var(--text-strong);
}
.bh b {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-family: var(--font-mono);
  font-size: 12px;
  font-weight: 500;
}
.bh b.all {
  font-family: inherit;
  font-size: 12.5px;
}
.ba {
  margin-left: 6px;
}
.tabs {
  display: flex;
  height: 28px;
  margin: 16px 6px 4px;
}
.tabs button {
  flex: 1;
  justify-content: center;
  text-align: center;
  padding: 0 4px;
  font-size: 11.5px;
  color: var(--text-muted);
}
.tabs button.on {
  color: var(--text-strong);
}
.ab {
  width: auto;
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 24px;
  padding: 0 10px;
  font-size: 12px;
  letter-spacing: 0;
  text-transform: none;
  white-space: nowrap;
  color: var(--text-soft);
}
.ad {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 0 4px 10px;
}
.none {
  display: flex;
  justify-content: center;
  margin: 0;
  padding: 18px 8px;
  font-size: 12px;
  line-height: 1.5;
  text-align: center;
  color: var(--text-subtle);
}
.none.why {
  flex-direction: column;
  align-items: center;
  gap: 10px;
}
.none.l {
  justify-content: flex-start;
  padding: 6px 8px 0;
  text-align: left;
}
.mr {
  margin: 8px auto 0;
}
.foot {
  display: flex;
  justify-content: space-between;
  gap: 8px;
  padding: 16px 0 0;
}
.cl {
  margin: 0 6px 6px;
}
</style>
