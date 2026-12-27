<script setup lang="ts">
// The page's left column: where to start (what is unread, what names the user), then every chat in
// Google Chat's own sections, as the user has them there. A right click has what can be done with
// a chat or a section.
import { computed, ref } from "vue";

import Collapse from "../../components/Collapse.vue";
import ContextMenu from "../../components/ContextMenu.vue";
import Icon from "../../components/Icon.vue";
import Spinner from "../../components/Spinner.vue";
import { openChat, picked, place, problemText, sheet, side } from "../../lib/gchat/store";
import { defaultSection, rowMenu, sectionMenu, sectionTitle } from "../../lib/gchat/rows";
import { t } from "../../lib/i18n";
import { shortWhen } from "../../lib/mail";
import { now } from "../../lib/store";
import type { GChatRow, GChatSection } from "../../lib/types";
import GAva from "./GAva.vue";

const emit = defineEmits<{ info: [space: string] }>();

const DEFAULTS: GChatSection[] = ["DEFAULT_DIRECT_MESSAGES", "DEFAULT_SPACES", "DEFAULT_APPS"].map((kind) => ({ name: kind, title: "", kind }));
const sections = computed(() => {
  const own = side.value.sections;
  // Chat's own sections stand even when they weren't read (a permission not given).
  return [...own, ...DEFAULTS.filter((section) => !own.some((each) => each.kind === section.kind))];
});
const groups = computed(() =>
  sections.value
    .map((section) => ({ section, rows: side.value.rows.filter((row) => (row.section && sections.value.some((each) => each.name === row.section) ? row.section === section.name : section.kind === defaultSection(row))) }))
    .filter((group) => group.rows.length || group.section.kind === "CUSTOM_SECTION" || group.section.kind === "DEFAULT_SPACES" || group.section.kind === "DEFAULT_DIRECT_MESSAGES"),
);
const folded = ref(new Set<string>());
function fold(name: string): void {
  const next = new Set(folded.value);
  if (!next.delete(name)) next.add(name);
  folded.value = next;
}
/** A folded section keeps what is unread in sight and the chat being read. */
const shown = (name: string, rows: GChatRow[]): GChatRow[] => (folded.value.has(name) ? rows.filter((row) => (row.unread && !row.muted) || row.space === picked.value) : rows);

/** How many direct messages stand in the list until the user asks for all of them. */
const FEW = 10;
const all = ref(false);
type Group = { section: GChatSection; rows: GChatRow[] };
/** Direct messages past the first few wait under "Show all"; what is unread and the chat being read
 *  never do. */
const long = (group: Group): boolean => group.section.kind === "DEFAULT_DIRECT_MESSAGES" && !folded.value.has(group.section.name) && group.rows.length > FEW;
function parts(group: Group): { key: string; rows: GChatRow[]; show: boolean }[] {
  const rows = shown(group.section.name, group.rows);
  if (!long(group)) return [{ key: "first", rows, show: true }];
  const stays = (row: GChatRow, at: number): boolean => at < FEW || (!all.value && ((!!row.unread && !row.muted) || row.namesMe || row.space === picked.value));
  return [
    { key: "first", rows: rows.filter(stays), show: true },
    { key: "rest", rows: rows.filter((row, at) => !stays(row, at)), show: all.value },
  ];
}

const unread = computed(() => side.value.rows.reduce((sum, row) => sum + (row.muted ? 0 : row.unread), 0));
const naming = computed(() => side.value.rows.filter((row) => row.namesMe).length);

const menu = ref<InstanceType<typeof ContextMenu> | null>(null);
function rowClick(event: MouseEvent, row: GChatRow): void {
  menu.value?.show(event, rowMenu(row, { info: () => (openChat(row.space), emit("info", row.space)) }));
}
function sectionClick(event: MouseEvent, section: GChatSection): void {
  const own = side.value.sections;
  const at = own.findIndex((each) => each.name === section.name);
  if (at >= 0) menu.value?.show(event, sectionMenu(section, at, own));
}

/** The arrows go over the rows, as in every list of the app's. */
const root = ref<HTMLElement | null>(null);
function onKey(event: KeyboardEvent): void {
  if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
  const all = [...(root.value?.querySelectorAll<HTMLElement>("[data-nav]") ?? [])];
  const at = all.indexOf(document.activeElement as HTMLElement);
  const next = all[at + (event.key === "ArrowDown" ? 1 : -1)];
  if (!next) return;
  event.preventDefault();
  next.focus();
}
</script>

<template>
  <section ref="root" class="ncol" data-h="sheet" data-bend="left" data-cut="4 14 4 14" data-grid="0 0 0 0" @keydown="onKey">
    <div class="list" data-h="list">
      <button type="button" data-nav :class="['row', { on: place === 'home' }]" data-h="row" :data-on="place === 'home' ? '1' : undefined" @click="place = 'home'"><Icon name="inbox" :size="14" /><span class="n">{{ t("gchat.home.title") }}</span><span v-if="unread" class="c">{{ unread > 99 ? "99+" : unread }}</span></button>
      <button type="button" data-nav :class="['row', { on: place === 'mentions' }]" data-h="row" :data-on="place === 'mentions' ? '1' : undefined" @click="place = 'mentions'"><Icon name="at" :size="14" /><span class="n">{{ t("gchat.mentions.title") }}</span><span v-if="naming" class="c hot">{{ naming }}</span></button>
      <p v-if="!side.listed && !side.rows.length" class="wait"><template v-if="side.problem">{{ problemText(side.problem) }}</template><Spinner v-else :size="14" /></p>
      <template v-for="group in groups" v-else :key="group.section.name">
        <div class="gl section-label" @contextmenu.prevent="sectionClick($event, group.section)">
          <button type="button" class="gt" :aria-expanded="!folded.has(group.section.name)" @click="fold(group.section.name)"><span>{{ sectionTitle(group.section) }}</span><Icon v-if="folded.has(group.section.name)" name="chevron" :size="9" /></button>
          <button v-if="group.section.kind === 'DEFAULT_SPACES' || group.section.kind === 'DEFAULT_DIRECT_MESSAGES'" type="button" class="pl" data-h="btn" data-quiet :title="t(group.section.kind === 'DEFAULT_SPACES' ? 'gchat.new.space' : 'gchat.new.chat')" :aria-label="t(group.section.kind === 'DEFAULT_SPACES' ? 'gchat.new.space' : 'gchat.new.chat')" @click="sheet = { kind: 'new', tab: group.section.kind === 'DEFAULT_SPACES' ? 'space' : 'chat' }"><Icon name="plus" :size="11" /></button>
        </div>
        <Collapse v-for="part in parts(group)" :key="part.key" :show="part.show">
          <div class="rows">
            <button
              v-for="row in part.rows"
              :key="row.space"
              type="button"
              data-nav
              :class="['row', { on: place === 'talk' && picked === row.space, un: row.unread && !row.muted, mu: row.muted }]"
              data-h="row"
              :data-on="place === 'talk' && picked === row.space ? '1' : undefined"
              :title="row.title"
              @click="openChat(row.space)"
              @contextmenu.prevent="rowClick($event, row)"
            >
              <GAva :row="row" :size="22" />
              <span class="n">{{ row.title }}</span>
              <span v-if="row.namesMe" class="atm" :title="t('gchat.namesYou')">@</span>
              <Icon v-if="row.muted" name="bell-off" :size="12" class="fa" />
              <span v-if="row.unread && !row.muted" class="c hot">{{ row.unread > 99 ? "99+" : row.unread }}</span>
              <span v-else-if="row.at" class="tm">{{ shortWhen(row.at, now) }}</span>
            </button>
          </div>
        </Collapse>
        <button v-if="long(group)" type="button" data-nav class="row more" data-h="row" :aria-expanded="all" @click="all = !all">
          <Icon name="chevron-down" :size="12" :class="{ up: all }" /><span class="n">{{ t(all ? "common.collapse" : "chat.showAll") }}</span><span v-if="!all" class="tm">{{ group.rows.length }}</span>
        </button>
        <p v-if="!group.rows.length" class="none">{{ t("gchat.section.empty") }}</p>
      </template>
    </div>
    <ContextMenu ref="menu" />
  </section>
</template>

<style scoped src="../mail/reset.css"></style>
<style scoped>
.ncol {
  min-height: 0;
  padding: 12px 10px;
  overflow: auto;
}
.list,
.rows {
  display: flex;
  flex-direction: column;
  gap: 2px;
}
.row {
  flex-shrink: 0;
  display: flex;
  align-items: center;
  gap: 10px;
  height: 32px;
  padding: 0 10px 0 12px;
  text-align: left;
  font: inherit;
  font-size: 13px;
  color: var(--text-nav);
}
.row.on,
.row.un {
  color: var(--text-strong);
}
.row.un .n {
  font-weight: 600;
}
.row.mu {
  color: var(--text-faint);
}
/* Its arrow stands under the faces, its words under the names. */
.more {
  color: var(--text-muted);
}
.more svg {
  width: 22px;
  flex-shrink: 0;
  transition: transform 0.2s cubic-bezier(0.2, 0, 0, 1);
}
.more .up {
  transform: rotate(180deg);
}
@media (prefers-reduced-motion: reduce) {
  .more svg {
    transition: none;
  }
}
.n {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.c,
.tm {
  flex-shrink: 0;
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--text-muted);
}
.c.hot {
  font-weight: 600;
  color: var(--run-text);
}
.tm,
.fa {
  color: var(--text-faint);
}
.atm {
  font-family: var(--font-mono);
  font-size: 12px;
  font-weight: 600;
  color: var(--claude-text);
}
.gl {
  display: flex;
  align-items: center;
  justify-content: space-between;
  min-height: 38px;
  padding: 14px 6px 5px 12px;
}
.gt {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
  padding: 0;
  border: 0;
  background: none;
  font: inherit;
  letter-spacing: inherit;
  text-transform: inherit;
  color: inherit;
}
.gt span {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.pl {
  width: 20px;
  height: 18px;
  flex-shrink: 0;
  display: grid;
  place-items: center;
  padding: 0;
  color: var(--text-faint);
}
.wait {
  display: flex;
  justify-content: center;
  margin: 0;
  padding: 28px 14px;
  font-size: 12px;
  line-height: 1.5;
  text-align: center;
  color: var(--text-faint);
}
.none {
  margin: 0;
  padding: 4px 12px 6px;
  font-size: 12px;
  color: var(--text-faint);
}
</style>
