<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, ref } from "vue";

import type { MenuPoint } from "../lib/nativeMenu";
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
  /** Greyed and passed over when false. */
  enabled?: boolean;
  danger?: boolean;
  run: () => void;
};

/** A row, or a rule between rows. */
export type ContextEntry = ContextItem | { kind: "sep"; key: string };

/**
 * A right click's menu drawn by Pitwall in the kit's look (a pane of the HUD's, as ProjectMenu's
 * and "+"'s are), for a row whose menu is plain choices: `show` opens it at the click with the
 * rows given. Its rows have no lists to their right; a menu that needs them keeps its own
 * component. The keyboard moves over the rows that can be picked; Escape gives the keyboard back
 * to where it was, as the system's menu does.
 */
const entries = ref<ContextEntry[]>([]);
const open = ref(false);
/** The row under the pointer or the keyboard, by its place among `entries`. */
const active = ref(-1);
const list = ref<HTMLElement | null>(null);
const place = ref<Record<string, string>>({});
/** Where the keyboard was when it opened. */
let back: HTMLElement | null = null;

const MARGIN = 8;

const items = computed(() => entries.value.flatMap((entry, at) => (entry.kind === "item" && entry.enabled !== false ? [at] : [])));
/** A row has a mark: the others keep its room, so every label starts at one line. */
const marked = computed(() => entries.value.some((entry) => entry.kind === "item" && (entry.icon || entry.agent)));

/** Opens the menu at `at` (a click's point), kept inside the window. */
function show(at: MenuPoint, made: ContextEntry[]): void {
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
    const top = Math.max(MARGIN, Math.min(at.clientY, window.innerHeight - box.offsetHeight - MARGIN));
    place.value = { left: `${left}px`, top: `${top}px` };
    box.focus();
  });
}

/** Closes it; `restore` gives the keyboard back to where it was before it opened. */
function hide(restore = false): void {
  if (!open.value) return;
  const had = list.value?.contains(document.activeElement) ?? false;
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
  if (!(event.target instanceof Node && list.value?.contains(event.target))) hide();
}

function pick(at: number): void {
  const entry = entries.value[at];
  if (entry?.kind !== "item" || entry.enabled === false) return;
  hide(true);
  entry.run();
}

function onKey(event: KeyboardEvent): void {
  if (event.metaKey || event.ctrlKey || event.altKey) return hide(true);
  const own = items.value;
  const here = own.indexOf(active.value);
  switch (event.key) {
    case "ArrowDown":
      active.value = own[here < 0 ? 0 : (here + 1) % own.length] ?? -1;
      break;
    case "ArrowUp":
      active.value = own[here < 0 ? own.length - 1 : (here - 1 + own.length) % own.length] ?? -1;
      break;
    case "Home":
      active.value = own[0] ?? -1;
      break;
    case "End":
      active.value = own[own.length - 1] ?? -1;
      break;
    case "Enter":
    case " ":
      pick(active.value);
      break;
    case "Escape":
    case "Tab":
      hide(true);
      break;
    default:
      return;
  }
  event.preventDefault();
  event.stopPropagation();
}

defineExpose({ show, hide, open });

onBeforeUnmount(() => hide());
</script>

<template>
  <Teleport to="body">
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
      @mouseleave="active = -1"
    >
      <template v-for="(entry, i) in entries" :key="entry.key">
        <div v-if="entry.kind === 'sep'" class="msep" data-h="rule" role="separator"></div>
        <div
          v-else
          role="menuitem"
          :aria-disabled="entry.enabled === false || undefined"
          data-h="row"
          :data-on="active === i ? '1' : undefined"
          :class="['mi', { hv: active === i, off: entry.enabled === false, danger: entry.danger }]"
          @mouseenter="active = entry.enabled === false ? -1 : i"
          @click="pick(i)"
        >
          <AgentMark v-if="entry.agent" :agent="entry.agent" :size="14" />
          <Icon v-else-if="entry.icon" :name="entry.icon" :size="14" class="mark" />
          <span v-else-if="marked" class="mark-room" aria-hidden="true"></span>
          <span class="lb">{{ entry.label }}</span>
          <span v-if="entry.meta" class="meta">{{ entry.meta }}</span>
          <span v-if="entry.keys" class="kb">{{ entry.keys }}</span>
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
