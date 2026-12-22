<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, ref } from "vue";

import type { MenuPoint } from "../lib/nativeMenu";
import { useTeleportTarget } from "../lib/teleport";
import type { Agent } from "../lib/types";
import AgentMark from "./AgentMark.vue";
import Icon from "./Icon.vue";

type IconName = InstanceType<typeof Icon>["$props"]["name"];

/** A row of the menu: what it says, its mark (an icon, or an agent's), and its click. */
export type ContextItem = {
  kind: "item";
  key: string;
  label: string;
  icon?: IconName;
  agent?: Agent;
  /** Its keys, as this platform writes them (lib/platform: `keys`), at the row's end. */
  keys?: string;
  /** A short word at the row's end in the monospaced face: a session id's first digits. */
  meta?: string;
  /** A few words at the row's end in the text's face: what it is set to now, why it is greyed. */
  note?: string;
  /** A second line under the label, in fainter small letters: what picking it brings about. */
  hint?: string;
  /** A tick of a list picked from: the menu stays, and `run` hands it its rows anew (`update`). */
  keep?: boolean;
  /** Greyed and passed over when false. */
  enabled?: boolean;
  danger?: boolean;
  /** Its own list of choices, beside it: the row opens it rather than run. */
  sub?: ContextSubEntry[];
  run: () => void;
};

/** A choice of a row's list: one of a kind, the one in force checked. */
export type ContextSubItem = {
  kind: "item";
  key: string;
  label: string;
  checked?: boolean;
  /** At its end in the monospaced face (a share used), or in the text's (why it is greyed). */
  meta?: string;
  note?: string;
  enabled?: boolean;
  run: () => void;
};

/** A choice, a rule, or a head over the choices that follow it. */
export type ContextSubEntry = ContextSubItem | { kind: "sep"; key: string } | { kind: "head"; key: string; label: string };

/** A row, a rule between rows, a head over the rows that follow it, or a note in faint letters. */
export type ContextEntry = ContextItem | { kind: "sep"; key: string } | { kind: "head"; key: string; label: string } | { kind: "note"; key: string; label: string };

/**
 * A right click's menu drawn by Pitwall in the kit's look (a pane of the HUD's, as ProjectMenu's
 * and "+"'s are), for a row whose menu is plain choices: `show` opens it at the click with the
 * rows given. A row may hold a list of choices of its own (`sub`), shown beside it in a pane of
 * its own as "+"'s are: the pointer over the row opens it, → or Return from the keyboard, ← or
 * Escape goes back. The keyboard moves over the rows that can be picked; Escape gives the
 * keyboard back to where it was, as the system's menu does.
 */
const popups = useTeleportTarget();
const entries = ref<ContextEntry[]>([]);
const open = ref(false);
/** The row under the pointer or the keyboard, by its place among `entries`. */
const active = ref(-1);
const list = ref<HTMLElement | null>(null);
const place = ref<Record<string, string>>({});
/** The row whose list shows, its choice under the pointer or the keyboard, and whether the
 * keyboard is in it. */
const subOf = ref<number | null>(null);
const subActive = ref(-1);
const inSub = ref(false);
const subList = ref<HTMLElement | null>(null);
const subPlace = ref<Record<string, string>>({});
/** Where the keyboard was when it opened. */
let back: HTMLElement | null = null;
let leaving: ReturnType<typeof setTimeout> | undefined;

const MARGIN = 8;

const items = computed(() => entries.value.flatMap((entry, at) => (entry.kind === "item" && entry.enabled !== false ? [at] : [])));
/** A row has a mark: the others keep its room, so every label starts at one line. */
const marked = computed(() => entries.value.some((entry) => entry.kind === "item" && (entry.icon || entry.agent)));
const subEntries = computed<ContextSubEntry[]>(() => {
  const entry = subOf.value === null ? null : entries.value[subOf.value];
  return entry?.kind === "item" ? (entry.sub ?? []) : [];
});
/** The choices of the list the keyboard moves over, by their place among its entries. */
const subItems = computed(() => subEntries.value.flatMap((entry, at) => (entry.kind === "item" && entry.enabled !== false ? [at] : [])));

/** Opens the menu at `at` (a click's point), kept inside the window; `above`, it ends there
 * instead (a button at a window's foot, the menu over it). */
function show(at: MenuPoint, made: ContextEntry[], above = false): void {
  if (open.value) hide();
  if (!made.some((entry) => entry.kind === "item")) return;
  back = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  entries.value = made;
  active.value = -1;
  place.value = { left: `${at.clientX}px`, top: `${at.clientY}px` };
  open.value = true;
  window.addEventListener("pointerdown", onOutside, true);
  window.addEventListener("blur", onBlur);
  window.addEventListener("resize", onBlur);
  void nextTick(() => {
    const box = list.value;
    if (!box) return;
    const left = Math.max(MARGIN, Math.min(at.clientX, window.innerWidth - box.offsetWidth - MARGIN));
    const top = Math.max(MARGIN, Math.min(above ? at.clientY - box.offsetHeight : at.clientY, window.innerHeight - box.offsetHeight - MARGIN));
    place.value = { left: `${left}px`, top: `${top}px` };
    box.focus();
  });
}

/** Closes it; `restore` gives the keyboard back to where it was before it opened. */
function hide(restore = false): void {
  if (!open.value) return;
  const had = (list.value?.contains(document.activeElement) || subList.value?.contains(document.activeElement)) ?? false;
  closeSub();
  clearTimeout(leaving);
  open.value = false;
  window.removeEventListener("pointerdown", onOutside, true);
  window.removeEventListener("blur", onBlur);
  window.removeEventListener("resize", onBlur);
  if (restore && had && back?.isConnected) back.focus();
  back = null;
}

function onBlur(): void {
  hide();
}

/** A press outside closes it and goes on to what it pressed. */
function onOutside(event: PointerEvent): void {
  const target = event.target;
  if (!(target instanceof Node && (list.value?.contains(target) || subList.value?.contains(target)))) hide();
}

function pick(at: number, keyed = false): void {
  const entry = entries.value[at];
  if (entry?.kind !== "item" || entry.enabled === false) return;
  if (entry.sub) return subOf.value === at && !keyed ? closeSub() : openSub(at, keyed);
  if (entry.keep) return entry.run();
  hide(true);
  entry.run();
}

/** Its rows anew while it is open, where it stands (a `keep` row's run). */
function update(made: ContextEntry[]): void {
  if (!open.value) return;
  entries.value = made;
  if (active.value >= made.length) active.value = -1;
  // Wider or taller now, it may reach past the window's edge.
  void nextTick(() => {
    const box = list.value;
    if (!box) return;
    const left = Math.max(MARGIN, Math.min(parseFloat(place.value.left), window.innerWidth - box.offsetWidth - MARGIN));
    const top = Math.max(MARGIN, Math.min(parseFloat(place.value.top), window.innerHeight - box.offsetHeight - MARGIN));
    place.value = { left: `${left}px`, top: `${top}px` };
  });
}

/** Shows row `at`'s list beside it (on its left when there is no room on its right), kept inside
 * the window; `keyed`: the keyboard goes into it, on the choice in force. */
function openSub(at: number, keyed = false): void {
  clearTimeout(leaving);
  const entry = entries.value[at];
  if (entry?.kind !== "item" || !entry.sub || entry.enabled === false) return closeSub();
  if (subOf.value !== at) {
    subOf.value = at;
    subActive.value = -1;
    const row = list.value?.querySelector<HTMLElement>(`[data-at="${at}"]`)?.getBoundingClientRect();
    const main = list.value?.getBoundingClientRect();
    if (row && main) {
      subPlace.value = { left: `${main.right - 4}px`, top: `${row.top - 6}px` };
      void nextTick(() => {
        const box = subList.value;
        if (!box) return;
        const width = box.offsetWidth;
        const left = main.right - 4 + width <= window.innerWidth - MARGIN ? main.right - 4 : Math.max(MARGIN, main.left - width + 4);
        const top = Math.max(MARGIN, Math.min(row.top - 6, window.innerHeight - box.offsetHeight - MARGIN));
        subPlace.value = { left: `${left}px`, top: `${top}px` };
      });
    }
  }
  inSub.value = keyed;
  if (keyed) {
    const checked = subItems.value.find((index) => (subEntries.value[index] as ContextSubItem).checked);
    subActive.value = checked ?? subItems.value[0] ?? -1;
    void nextTick(() => subList.value?.focus());
  }
}

function closeSub(): void {
  const had = inSub.value;
  subOf.value = null;
  subActive.value = -1;
  inSub.value = false;
  if (had) void nextTick(() => list.value?.focus());
}

/** The pointer over row `at`: its list opens; another's goes a moment later, unless the pointer
 * reaches it first (it may cross a row on its way). */
function hoverRow(at: number): void {
  const entry = entries.value[at];
  active.value = entry?.kind === "item" && entry.enabled !== false ? at : -1;
  if (entry?.kind === "item" && entry.sub && entry.enabled !== false) return openSub(at);
  if (subOf.value === null) return;
  clearTimeout(leaving);
  leaving = setTimeout(closeSub, 220);
}

/** The pointer reached the list: it stays. */
function keepSub(): void {
  clearTimeout(leaving);
}

function pickSub(at: number): void {
  const entry = subEntries.value[at];
  if (entry?.kind !== "item" || entry.enabled === false) return;
  hide(true);
  entry.run();
}

function onKey(event: KeyboardEvent): void {
  if (event.metaKey || event.ctrlKey || event.altKey) return hide(true);
  const own = items.value;
  const here = own.indexOf(active.value);
  const subs = subItems.value;
  const there = subs.indexOf(subActive.value);
  const entry = entries.value[active.value];
  switch (event.key) {
    case "ArrowDown":
      if (inSub.value) subActive.value = subs[there < 0 ? 0 : Math.min(subs.length - 1, there + 1)] ?? -1;
      else active.value = own[here < 0 ? 0 : (here + 1) % own.length] ?? -1;
      break;
    case "ArrowUp":
      if (inSub.value) subActive.value = subs[there < 0 ? subs.length - 1 : Math.max(0, there - 1)] ?? -1;
      else active.value = own[here < 0 ? own.length - 1 : (here - 1 + own.length) % own.length] ?? -1;
      break;
    case "Home":
      if (inSub.value) subActive.value = subs[0] ?? -1;
      else active.value = own[0] ?? -1;
      break;
    case "End":
      if (inSub.value) subActive.value = subs[subs.length - 1] ?? -1;
      else active.value = own[own.length - 1] ?? -1;
      break;
    case "ArrowRight":
      if (!inSub.value && entry?.kind === "item" && entry.sub) openSub(active.value, true);
      break;
    case "ArrowLeft":
      if (inSub.value) closeSub();
      break;
    case "Enter":
    case " ":
      if (inSub.value) pickSub(subActive.value);
      else pick(active.value, true);
      break;
    case "Escape":
      if (inSub.value) closeSub();
      else hide(true);
      break;
    case "Tab":
      hide(true);
      break;
    default:
      return;
  }
  event.preventDefault();
  event.stopPropagation();
}

defineExpose({ show, update, hide, open });

onBeforeUnmount(() => hide());
</script>

<template>
  <Teleport :to="popups()">
    <div
      v-if="open"
      ref="list"
      class="cmenu"
      data-hroot="menu"
      data-h="pane"
      data-cut="6 6 6 6"
      role="menu"
      tabindex="-1"
      :style="place"
      @keydown="onKey"
      @mousedown.prevent
      @contextmenu.prevent
      @mouseleave="subOf === null && (active = -1)"
    >
      <template v-for="(entry, i) in entries" :key="entry.key">
        <div v-if="entry.kind === 'head'" class="mh" aria-hidden="true">{{ entry.label }}</div>
        <div v-else-if="entry.kind === 'note'" class="mnote">{{ entry.label }}</div>
        <div v-else-if="entry.kind === 'sep'" class="msep" data-h="rule" role="separator"></div>
        <div
          v-else
          role="menuitem"
          :aria-disabled="entry.enabled === false || undefined"
          :aria-haspopup="entry.sub ? 'menu' : undefined"
          :aria-expanded="entry.sub ? subOf === i : undefined"
          data-h="row"
          :data-at="i"
          :data-on="active === i || subOf === i ? '1' : undefined"
          :class="['mi', { hv: active === i || subOf === i, two: entry.hint, off: entry.enabled === false, danger: entry.danger }]"
          @mouseenter="hoverRow(i)"
          @click="pick(i)"
        >
          <AgentMark v-if="entry.agent" :agent="entry.agent" :size="14" />
          <Icon v-else-if="entry.icon" :name="entry.icon" :size="14" class="mark" />
          <span v-else-if="marked" class="mark-room" aria-hidden="true"></span>
          <span class="lb">{{ entry.label }}<small v-if="entry.hint">{{ entry.hint }}</small></span>
          <span v-if="entry.note" class="note">{{ entry.note }}</span>
          <span v-if="entry.meta" class="meta">{{ entry.meta }}</span>
          <span v-if="entry.keys" class="kb">{{ entry.keys }}</span>
          <Icon v-if="entry.sub" name="chevron" :size="13" class="ch" />
        </div>
      </template>
    </div>
    <div
      v-if="open && subOf !== null"
      ref="subList"
      class="cmenu"
      data-hroot="menu"
      data-h="pane"
      data-cut="6 6 6 6"
      role="menu"
      tabindex="-1"
      :style="subPlace"
      @keydown="onKey"
      @mousedown.prevent
      @contextmenu.prevent
      @mouseenter="keepSub"
    >
      <template v-for="(entry, j) in subEntries" :key="entry.key">
        <div v-if="entry.kind === 'head'" class="mh" aria-hidden="true">{{ entry.label }}</div>
        <div v-else-if="entry.kind === 'sep'" class="msep" data-h="rule" role="separator"></div>
        <div
          v-else
          role="menuitemradio"
          :aria-checked="!!entry.checked"
          :aria-disabled="entry.enabled === false || undefined"
          data-h="row"
          :data-on="subActive === j ? '1' : undefined"
          :class="['mi', 'si', { hv: subActive === j, off: entry.enabled === false }]"
          @mouseenter="subActive = entry.enabled === false ? -1 : j"
          @mouseleave="subActive === j && (subActive = -1)"
          @click="pickSub(j)"
        >
          <span class="ck"><Icon v-if="entry.checked" name="check" :size="13" /></span>
          <span class="lb">{{ entry.label }}</span>
          <span v-if="entry.note" class="note">{{ entry.note }}</span>
          <span v-if="entry.meta" class="meta">{{ entry.meta }}</span>
        </div>
      </template>
    </div>
  </Teleport>
</template>

<style scoped>
.cmenu {
  position: fixed;
  z-index: 70;
  box-sizing: border-box;
  min-width: 200px;
  max-width: 340px;
  width: max-content;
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
  -webkit-user-select: none;
}

.cmenu:focus-visible {
  outline: none;
}

.mi {
  display: flex;
  align-items: center;
  gap: 9px;
  height: 30px;
  flex-shrink: 0;
  padding: 0 10px;
  border-radius: 6px;
  white-space: nowrap;
  cursor: default;
}

.mi.two {
  height: 42px;
}

.mi.two .lb small {
  display: block;
  margin-top: 1px;
  font-size: 11px;
  color: var(--text-subtle);
  overflow: hidden;
  text-overflow: ellipsis;
}

.mnote {
  padding: 5px 10px 4px;
  font-size: 11px;
  color: var(--text-subtle);
}

.mi.hv {
  background: var(--bg-lit);
}

.mi.off {
  opacity: 0.45;
}

.mark {
  flex-shrink: 0;
  color: var(--text-muted);
}

.mark-room {
  width: 14px;
  flex-shrink: 0;
}

.danger,
.danger .mark {
  color: var(--crash-text);
}

.lb {
  flex-grow: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
}

.meta,
.kb {
  flex-shrink: 0;
  margin-left: 12px;
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--text-subtle);
}

.meta + .kb {
  margin-left: 0;
}

.note {
  flex-shrink: 0;
  margin-left: 12px;
  font-size: 12px;
  color: var(--text-subtle);
}

.note + .meta {
  margin-left: 8px;
}

/* The row's list beside it: its arrow, last. */
.ch {
  flex-shrink: 0;
  margin-right: -4px;
  color: var(--text-muted);
}

.mh {
  padding: 8px 10px 4px;
  font-size: 10.5px;
  font-weight: 600;
  letter-spacing: 0.07em;
  text-transform: uppercase;
  color: var(--text-faint);
}

.si {
  padding-left: 8px;
}

.ck {
  width: 14px;
  flex-shrink: 0;
  display: inline-flex;
  justify-content: center;
  color: var(--run);
}

.ck :deep(svg) {
  stroke-width: 2.4;
}

.msep {
  height: 1px;
  flex-shrink: 0;
  margin: 5px 6px;
  background: var(--line-strong);
}

/* The kit's menu (a root of its own over every other): its pane, the lit row and the rules are
   drawn while it draws; without WebGL, the CSS glass. Its own ground steps back then. */
:root.h-gl .cmenu {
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
