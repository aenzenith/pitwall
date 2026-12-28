<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, ref } from "vue";

import AgentMark from "../components/AgentMark.vue";
import Icon from "../components/Icon.vue";
import { t } from "../lib/i18n";
import type { MenuPoint } from "../lib/nativeMenu";
import { projectMenuEntries, type ProjectMenuActs, type ProjectMenuEntry, type ProjectMenuItem, type ProjectMenuSubEntry, type ProjectMenuTarget } from "../lib/projectMenu";
import { updateProjectSettings } from "../lib/projectSettings";
import { snapshot } from "../lib/store";
import type { CustomCommand, Project } from "../lib/types";
import CommandDialog from "./CommandDialog.vue";

/**
 * A project's right click, wherever its row is (lib/projectMenu): Pitwall's own menu, since its
 * rows carry the states the list's own do (the dev server's, each command's). Its rows are made in
 * lib/projectMenu, the same everywhere: for a listed project its dev server under a head that says
 * how it is, its commands (a running one's click stops it; one marked "ask first" asks on the row,
 * a second click runs it) and its links, each in a list to the right, a new tab of the terminal,
 * its files, its editor and Finder, its star, its notifications, its settings, the page's own rows
 * and, when it was added, its removal. For a folder of the projects folder that isn't listed: added
 * and shown, added with a star, its editor and Finder. For the projects folder itself
 * (core/root.rs), no project: a new tab of each kind, a new job of the laps' in it, and Finder.
 * "New command…" opens its dialog here; what else a row does beyond the core is the window's
 * (`acts`: the terminal panel's, or the main window's for its pages).
 */
const props = defineProps<{ acts: Omit<ProjectMenuActs, "newCommand"> }>();
/** "Show files" shows its keys: only where they act on this very project (`show`). */
const keysHere = ref(false);

type Entry = ProjectMenuEntry;
type Item = ProjectMenuItem;
type SubEntry = ProjectMenuSubEntry;

const target = ref<ProjectMenuTarget | null>(null);
/** The page's own rows, under the list. */
const extra = ref<Entry[]>([]);
const open = computed(() => target.value !== null);
const active = ref(-1);
const subOf = ref<number | null>(null);
const subActive = ref(-1);
const inSub = ref(false);
/** The "ask first" command its row asks about; a second click runs it. */
const asking = ref<string | null>(null);
const list = ref<HTMLElement | null>(null);
const subList = ref<HTMLElement | null>(null);
const place = ref<Record<string, string>>({});
const subPlace = ref<Record<string, string>>({});
let leaving: ReturnType<typeof setTimeout> | undefined;

const WIDTH = 248;
const SUB_WIDTH = 240;

/** The project as the snapshot has it now: the menu follows its changes while it is open. */
const project = computed<Project | null>(() => {
  const at = target.value;
  if (at?.kind !== "project") return null;
  return snapshot.value?.projects.find((p) => p.path === at.path) ?? null;
});

/* ---------- "New command…" ---------- */

/** The dialog the details' Commands open, its command added to the project's. */
const commandFor = ref<{ path: string; name: string } | null>(null);

function newCommand(path: string): void {
  const name = snapshot.value?.projects.find((p) => p.path === path)?.name ?? "";
  commandFor.value = { path, name };
}

function saveCommand(command: CustomCommand): void {
  const to = commandFor.value;
  commandFor.value = null;
  if (!to) return;
  const added = { ...command, id: `${Date.now().toString(36)}${Math.random().toString(36).slice(2, 6)}` };
  void updateProjectSettings(to.path, (settings) => ({ ...settings, commands: [...(settings.commands ?? []), added] }));
}

const acts = computed<ProjectMenuActs>(() => ({ ...props.acts, newCommand }));

const entries = computed<Entry[]>(() => {
  const at = target.value;
  if (!at) return [];
  return projectMenuEntries(at, project.value, acts.value, extra.value, keysHere.value);
});

/** The rows the keyboard moves over: the items that can be picked, by their place. */
const items = computed(() => entries.value.flatMap((entry, at) => (entry.kind === "item" && entry.enabled ? [at] : [])));
const subEntries = computed<SubEntry[]>(() => {
  const entry = subOf.value === null ? null : entries.value[subOf.value];
  return entry?.kind === "item" ? (entry.sub ?? []) : [];
});
const subItems = computed(() => subEntries.value.flatMap((entry, at) => (entry.kind === "item" && entry.enabled ? [at] : [])));

/** A command's row: the question while it asks. */
function subLabel(entry: SubEntry & { kind: "item" }): string {
  return entry.confirm && asking.value === entry.key ? t("projectMenu.runAgain", { name: entry.label }) : entry.label;
}

/** Opens the menu where the pointer is, kept inside the window; `rows`: the page's own; `itsKeys`:
 * the project is the selected one, whose files ⇧⌘E opens. */
function show(event: MenuPoint, what: ProjectMenuTarget, rows: Entry[] = [], itsKeys = false): void {
  hide();
  keysHere.value = itsKeys;
  target.value = what;
  extra.value = rows;
  asking.value = null;
  active.value = -1;
  const left = Math.max(8, Math.min(event.clientX, window.innerWidth - WIDTH - 8));
  place.value = { left: `${left}px`, top: `${event.clientY}px` };
  window.addEventListener("pointerdown", onOutside, true);
  window.addEventListener("blur", hide);
  window.addEventListener("resize", hide);
  void nextTick(() => {
    const tall = list.value?.offsetHeight ?? 0;
    const top = Math.max(8, Math.min(event.clientY, window.innerHeight - tall - 8));
    place.value = { ...place.value, top: `${top}px` };
    list.value?.focus();
  });
}

function hide(): void {
  target.value = null;
  closeSub();
  clearTimeout(leaving);
  window.removeEventListener("pointerdown", onOutside, true);
  window.removeEventListener("blur", hide);
  window.removeEventListener("resize", hide);
}

function onOutside(event: PointerEvent): void {
  const at = event.target;
  if (at instanceof Node && (list.value?.contains(at) || subList.value?.contains(at))) return;
  hide();
}

/** Row `at`'s list beside it, kept inside the window. */
function openSub(at: number, keyed = false): void {
  clearTimeout(leaving);
  const entry = entries.value[at];
  if (entry?.kind !== "item" || !entry.sub) return closeSub();
  if (subOf.value !== at) {
    subOf.value = at;
    subActive.value = -1;
    asking.value = null;
    const row = list.value?.querySelector<HTMLElement>(`[data-at="${at}"]`)?.getBoundingClientRect();
    const main = list.value?.getBoundingClientRect();
    if (row && main) {
      const right = main.right - 4 + SUB_WIDTH <= window.innerWidth - 8;
      const left = right ? main.right - 4 : Math.max(8, main.left - SUB_WIDTH + 4);
      subPlace.value = { left: `${left}px`, top: `${row.top - 6}px`, width: `${SUB_WIDTH}px` };
      void nextTick(() => {
        const tall = subList.value?.offsetHeight ?? 0;
        const top = Math.max(8, Math.min(row.top - 6, window.innerHeight - tall - 8));
        subPlace.value = { ...subPlace.value, top: `${top}px` };
      });
    }
  }
  inSub.value = keyed;
  if (keyed) {
    subActive.value = subItems.value[0] ?? -1;
    void nextTick(() => subList.value?.focus());
  }
}

function closeSub(): void {
  subOf.value = null;
  subActive.value = -1;
  inSub.value = false;
  asking.value = null;
}

/** The pointer on another row: its list opens (a row with one), another's goes a moment later,
 * unless the pointer reaches it first. */
function hoverRow(at: number): void {
  active.value = at;
  const entry = entries.value[at];
  if (entry?.kind === "item" && entry.sub) return openSub(at);
  if (subOf.value === null) return;
  clearTimeout(leaving);
  leaving = setTimeout(closeSub, 220);
}

function keepSub(): void {
  clearTimeout(leaving);
}

function pick(at: number): void {
  const entry = entries.value[at];
  if (entry?.kind !== "item" || !entry.enabled) return;
  if (entry.sub) return openSub(at, true);
  hide();
  entry.run?.();
}

function pickSub(at: number): void {
  const entry = subEntries.value[at];
  if (entry?.kind !== "item" || !entry.enabled) return;
  // An "ask first" command's first click asks on its row; the menu stays.
  if (entry.confirm && asking.value !== entry.key) {
    asking.value = entry.key;
    return;
  }
  hide();
  entry.run();
}

function onKey(event: KeyboardEvent): void {
  if (event.metaKey || event.ctrlKey || event.altKey) return hide();
  const own = inSub.value ? subItems.value : items.value;
  const now = inSub.value ? subActive : active;
  const here = own.indexOf(now.value);
  switch (event.key) {
    case "ArrowDown":
      now.value = own[here < 0 ? 0 : Math.min(own.length - 1, here + 1)] ?? now.value;
      break;
    case "ArrowUp":
      now.value = own[here < 0 ? own.length - 1 : Math.max(0, here - 1)] ?? now.value;
      break;
    case "Home":
      now.value = own[0] ?? -1;
      break;
    case "End":
      now.value = own[own.length - 1] ?? -1;
      break;
    case "ArrowRight":
      if (!inSub.value && active.value >= 0) openSub(active.value, true);
      break;
    case "ArrowLeft":
    case "Escape":
      if (inSub.value || (event.key === "Escape" && subOf.value !== null)) {
        closeSub();
        void nextTick(() => list.value?.focus());
      } else if (event.key === "Escape") hide();
      break;
    case "Enter":
    case " ":
      if (inSub.value) pickSub(subActive.value);
      else pick(active.value);
      break;
    case "Tab":
      hide();
      break;
    default:
      return;
  }
  event.preventDefault();
  event.stopPropagation();
}

defineExpose({ show, hide, open, newCommand });

onBeforeUnmount(hide);
</script>

<template>
  <Teleport to="body">
    <template v-if="open && entries.length">
      <div
        ref="list"
        class="menu"
        data-hroot="menu"
        data-h="pane"
        data-cut="6 6 6 6"
        role="menu"
        tabindex="-1"
        :aria-label="target?.kind === 'folder' ? target.folder.name : (project?.name ?? undefined)"
        :style="{ ...place, width: `${WIDTH}px` }"
        @keydown="onKey"
        @mousedown.prevent
        @contextmenu.prevent
      >
        <template v-for="(entry, i) in entries" :key="entry.key">
          <div v-if="entry.kind === 'head'" class="mh" aria-hidden="true">
            <span :class="['dot', entry.dot]"></span>
            <span class="mh-label">{{ t("common.devServer") }} · {{ entry.label }}</span>
            <span v-if="entry.meta" class="meta">{{ entry.meta }}</span>
          </div>
          <div v-else-if="entry.kind === 'sep'" class="msep" data-h="rule" role="separator"></div>
          <div
            v-else
            role="menuitem"
            :data-at="i"
            :aria-haspopup="entry.sub ? 'menu' : undefined"
            :aria-expanded="entry.sub ? subOf === i : undefined"
            :aria-disabled="!entry.enabled || undefined"
            data-h="row"
            :data-on="active === i || subOf === i ? '1' : undefined"
            :class="['mi', { hv: active === i || subOf === i, off: !entry.enabled, danger: entry.danger }]"
            @mouseenter="hoverRow(i)"
            @click="pick(i)"
          >
            <AgentMark v-if="entry.agent" :agent="entry.agent" :size="14" />
            <Icon v-else-if="entry.icon" :name="entry.icon" :size="14" class="mark" />
            <span class="lb">{{ entry.label }}</span>
            <span v-if="entry.keys" class="kb">{{ entry.keys }}</span>
            <span v-if="entry.sub" class="ch"><Icon name="chevron" :size="13" /></span>
          </div>
        </template>
      </div>
      <div
        v-if="subOf !== null && subEntries.length"
        ref="subList"
        class="menu"
        data-hroot="menu"
        data-h="pane"
        data-cut="6 6 6 6"
        role="menu"
        tabindex="-1"
        :aria-label="(entries[subOf] as Item | undefined)?.label"
        :style="subPlace"
        @keydown="onKey"
        @mousedown.prevent
        @contextmenu.prevent
        @mouseenter="keepSub"
      >
        <template v-for="(entry, j) in subEntries" :key="entry.key">
          <div v-if="entry.kind === 'sep'" class="msep" data-h="rule" role="separator"></div>
          <div
            v-else
            role="menuitem"
            :aria-disabled="!entry.enabled || undefined"
            data-h="row"
            :data-on="subActive === j ? '1' : undefined"
            :class="['mi', 'si', { hv: subActive === j, off: !entry.enabled, asking: !!asking && entry.key === asking }]"
            @mouseenter="entry.enabled && (subActive = j)"
            @mouseleave="subActive === j && (subActive = -1)"
            @click="pickSub(j)"
          >
            <span v-if="entry.dot" :class="['dot', entry.dot]"></span>
            <AgentMark v-else-if="entry.agent" :agent="entry.agent" :size="14" />
            <Icon v-else-if="entry.icon" :name="entry.icon" :size="14" class="mark" />
            <span class="lb">{{ subLabel(entry) }}</span>
            <span v-if="entry.stop" class="stop" :title="t('common.stop')"><Icon name="stop" :size="11" /></span>
          </div>
        </template>
      </div>
    </template>
  </Teleport>
  <CommandDialog v-if="commandFor" :command="null" :project-name="commandFor.name" @save="saveCommand" @close="commandFor = null" />
</template>

<style scoped>
.menu {
  position: fixed;
  z-index: 70;
  box-sizing: border-box;
  padding: 5px;
  display: flex;
  flex-direction: column;
  border: 1px solid var(--line-dialog);
  border-radius: 10px;
  background: var(--bg-dialog);
  -webkit-backdrop-filter: var(--glass-blur-strong);
  backdrop-filter: var(--glass-blur-strong);
  box-shadow: var(--shadow-menu);
  font-size: 13px;
  color: var(--text);
  user-select: none;
}

.menu:focus-visible {
  outline: none;
}

.mi {
  display: flex;
  align-items: center;
  gap: 9px;
  height: 30px;
  flex-shrink: 0;
  padding: 0 0 0 10px;
  border-radius: 6px;
  white-space: nowrap;
  cursor: default;
}

.mi.hv {
  background: var(--bg-lit);
}

.mi.off {
  opacity: 0.45;
}

.mi:not(:has(.ch)) {
  padding-right: 10px;
}

.mark {
  flex-shrink: 0;
  color: var(--text-muted);
}

.danger,
.danger .mark {
  color: var(--crash-text);
}

/* An "ask first" command whose row asks: its question in the warning's colour. */
.mi.asking .lb {
  color: var(--warn);
}

.lb {
  flex-grow: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
}

.kb {
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--text-subtle);
}

.ch {
  display: flex;
  align-items: center;
  justify-content: center;
  width: 28px;
  height: 30px;
  flex-shrink: 0;
  color: var(--text-muted);
}

/* The server's head: its state, then its port. */
.mh {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 6px 10px 4px;
  font-size: 11px;
  font-weight: 600;
  color: var(--text-faint);
  white-space: nowrap;
}

.mh-label {
  flex: 1 1 auto;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
}

.meta {
  flex-shrink: 0;
  font-family: var(--font-mono);
  font-weight: 400;
  color: var(--text-subtle);
}

.msep {
  height: 1px;
  flex-shrink: 0;
  margin: 5px 6px;
  background: var(--line-strong);
}

.si {
  padding-left: 10px;
}

/* The states the list draws: running green, failed red, at work a ring; idle a faint ring. */
.dot {
  width: 7px;
  height: 7px;
  margin: 0 3.5px;
  flex-shrink: 0;
  box-sizing: border-box;
  border-radius: 50%;
  border: 1.5px solid var(--idle-ring);
}

.dot.on {
  border: 0;
  background: var(--run);
}

.dot.bad {
  border: 0;
  background: var(--crash);
}

.dot.busy {
  border-color: var(--text-faint);
  border-top-color: transparent;
  animation: spin 0.8s linear infinite;
}

/* A running command's stop square, at its row's end. */
.stop {
  flex-shrink: 0;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 18px;
  height: 18px;
  border-radius: 4px;
  color: var(--text-muted);
}

.mi.hv .stop {
  color: var(--crash-text);
}

@keyframes spin {
  to {
    transform: rotate(360deg);
  }
}

@media (prefers-reduced-motion: reduce) {
  .dot.busy {
    animation: none;
  }
}

/* The kit's menu (a root of its own over every other): its pane, the lit row and the rules are drawn
   while it draws; without WebGL, the CSS glass. Its own ground steps back then. */
:root.h-gl .menu {
  border-color: transparent;
  background: transparent;
  box-shadow: none;
  -webkit-backdrop-filter: none;
  backdrop-filter: none;
}

:root.h-gl .mi.hv {
  background: transparent;
}

:root.h-gl .msep {
  background: transparent;
}
</style>
