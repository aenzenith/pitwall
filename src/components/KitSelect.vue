<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, ref, watch } from "vue";

import { composing } from "../lib/platform";
import Icon from "./Icon.vue";
import Spinner from "./Spinner.vue";
import { fold } from "../lib/fuzzy";
import { lift, liftAttr } from "../lib/hud/lift";

/** A choice: its words, a fainter `detail` after them, the `group` it is listed under (a heading
 * over each run of choices of one group), a mark before it, `quiet` for one that changes
 * nothing ("Don't change"), in fainter words, and `disabled` for one that can't be picked now. */
export type KitOption = { value: string; label: string; detail?: string; group?: string; icon?: "calendar" | "list" | "users"; quiet?: boolean; disabled?: boolean };

/**
 * A pick drawn as the kit draws its fields rather than as the system's menu: a plate with the
 * choice made and a chevron, and under it, lifted over everything (lib/hud/lift), the kit's menu
 * pane with the choices. What the menu lists follows its `options` while it is open: choices that
 * come in while it shows (`loading` until then, a spinner and its words) are in it at once, never
 * behind a menu that was built before them, as the system's is.
 *
 * With `search` (its placeholder), a field heads the menu and has the keyboard while it is open:
 * what is typed leaves the choices whose words (with their group's and their detail's) hold every
 * word typed, accents and letter case aside (lib/fuzzy's `fold`). ↑/↓ move, ↵ picks, Esc empties
 * the search and then closes, Tab closes. Picking emits `pick`; opening emits `open`, for a part
 * that reads its choices only once they are asked for. Without a search, a letter typed goes to the
 * next choice that begins with it, as it does in the system's menu.
 *
 * With `action` it is a button that does something with the choice ("Link a project"): the kit's
 * button plate with its mark and words in place of the field, no choice made, and the menu under
 * it from its left edge, or its right one with `align` "end" (a button at a row's end). One of a
 * mark alone (its words empty) is read out as `label`.
 */
const props = withDefaults(
  defineProps<{
    options: KitOption[];
    /** The choice made; none: `placeholder` in its place. */
    value: string | null;
    /** What the plate shows for the choice made, in place of its choice's words (its whole place,
     * or a choice not read yet). */
    shown?: { label: string; detail?: string } | null;
    placeholder?: string;
    /** What it is read out as. */
    label: string;
    /** The search's placeholder; none: no search. */
    search?: string;
    /** The words under a spinner while the choices are on their way. */
    loading?: string | null;
    /** Said when there are no choices and none on their way. */
    empty?: string;
    /** Said when the search leaves none; `{query}` is what was typed. */
    noMatch?: (query: string) => string;
    title?: string;
    /** A button's words and mark in place of the field's plate. */
    action?: { label: string; icon?: "plus" } | null;
    /** The menu's edge level with the plate's: its left ("start") or its right ("end"). */
    align?: "start" | "end";
    /** Nothing can be picked now: the plate is faint and doesn't open. */
    disabled?: boolean;
  }>(),
  { shown: null, placeholder: "", search: undefined, loading: null, empty: "", noMatch: undefined, title: undefined, action: null, align: "start" },
);
const emit = defineEmits<{ pick: [value: string]; open: [] }>();

const root = ref<HTMLElement | null>(null);
const button = ref<HTMLButtonElement | null>(null);
const pop = ref<HTMLElement | null>(null);
const list = ref<HTMLElement | null>(null);
const field = ref<HTMLInputElement | null>(null);

const open = ref(false);
watch(
  () => props.disabled,
  (off) => off && hide(),
);
const query = ref("");
const typed = computed(() => fold(query.value.trim()));

/** The choice made, as the plate shows it. */
const current = computed(() => {
  if (props.value === null) return null;
  if (props.shown) return { ...props.shown, quiet: false };
  const option = props.options.find((each) => each.value === props.value);
  return option ? { label: option.label, detail: option.detail, quiet: option.quiet } : null;
});

/** The choices the search leaves, in their order. */
const listed = computed<KitOption[]>(() => {
  const words = typed.value.split(/\s+/).filter(Boolean);
  if (!words.length) return props.options;
  return props.options.filter((option) => {
    const text = fold([option.group, option.label, option.detail].filter(Boolean).join(" "));
    return words.every((word) => text.includes(word));
  });
});

/** The rows: a heading over each run of one group, then its choices (`at`: the choice's place in
 * `listed`, which the keyboard walks). */
const rows = computed(() => {
  const out: Array<{ kind: "group"; name: string; key: string } | { kind: "option"; option: KitOption; at: number; key: string }> = [];
  let group: string | undefined;
  listed.value.forEach((option, at) => {
    if (option.group && option.group !== group) out.push({ kind: "group", name: option.group, key: `g:${option.group}:${at}` });
    group = option.group;
    out.push({ kind: "option", option, at, key: `o:${option.value}` });
  });
  return out;
});

/** The choice under the pointer or the keyboard. */
const active = ref(0);
const place = ref<Record<string, string>>({});

const uid = `kit-select-${Math.random().toString(36).slice(2, 8)}`;
const optionId = (at: number): string => `${uid}-${at}`;

function move(at: number): void {
  active.value = at;
  void nextTick(() => list.value?.querySelector(".on")?.scrollIntoView({ block: "nearest" }));
}

/** The choice made, else the first: where the keyboard starts. */
function home(): void {
  move(
    Math.max(
      0,
      listed.value.findIndex((option) => option.value === props.value),
    ),
  );
}

const EDGE = 8;
const MIN_WIDTH = 200;

function show(): void {
  const box = button.value?.getBoundingClientRect();
  if (!box || open.value) return;
  const above = box.top > window.innerHeight * 0.62;
  place.value = {
    ...(above ? { bottom: `${window.innerHeight - box.top + 4}px` } : { top: `${box.bottom + 4}px` }),
    ...(props.align === "end" ? { right: `${window.innerWidth - box.right}px` } : { left: `${box.left}px` }),
    minWidth: `${Math.max(box.width, MIN_WIDTH)}px`,
    maxHeight: `${Math.max(160, Math.min(420, above ? box.top - 16 : window.innerHeight - box.bottom - 16))}px`,
  };
  query.value = "";
  open.value = true;
  emit("open");
  home();
  window.addEventListener("pointerdown", onOutside, true);
  window.addEventListener("scroll", onScroll, true);
  window.addEventListener("blur", hide);
  window.addEventListener("resize", hide);
  void nextTick(() => {
    lift(pop.value);
    fit();
    (field.value ?? list.value)?.focus({ preventScroll: true });
  });
}

/** A menu that would run past the window's left or right edge comes in, whole. */
function fit(): void {
  const at = pop.value?.getBoundingClientRect();
  if (!at || (at.left >= EDGE && at.right <= window.innerWidth - EDGE)) return;
  const next: Record<string, string> = { ...place.value, left: `${Math.max(EDGE, Math.min(at.left, window.innerWidth - EDGE - at.width))}px` };
  delete next.right;
  place.value = next;
}

function hide(): void {
  open.value = false;
  query.value = "";
  window.removeEventListener("pointerdown", onOutside, true);
  window.removeEventListener("scroll", onScroll, true);
  window.removeEventListener("blur", hide);
  window.removeEventListener("resize", hide);
}

/** Closed with the keyboard: it goes back to the plate. */
function close(): void {
  hide();
  button.value?.focus({ preventScroll: true });
}

function onOutside(event: PointerEvent): void {
  if (!(event.target instanceof Node && root.value?.contains(event.target))) hide();
}

/** What it stands over scrolled: it would be left behind, so it closes; its own list scrolls on. */
function onScroll(event: Event): void {
  if (!(event.target instanceof Node && pop.value?.contains(event.target))) hide();
}

/** A press in the menu leaves the keyboard where it is (the search); one in the search places its caret. */
function keep(event: MouseEvent): void {
  if (event.target !== field.value) event.preventDefault();
}

function pick(option: KitOption, keyed = false): void {
  if (option.disabled) return;
  if (keyed) close();
  else hide();
  if (option.value !== props.value) emit("pick", option.value);
}

function onKey(event: KeyboardEvent): void {
  if (composing(event)) return;
  const last = listed.value.length - 1;
  switch (event.key) {
    case "ArrowDown":
      move(Math.min(last, active.value + 1));
      break;
    case "ArrowUp":
      move(Math.max(0, active.value - 1));
      break;
    case "Home":
      if (field.value) return;
      move(0);
      break;
    case "End":
      if (field.value) return;
      move(Math.max(0, last));
      break;
    case "Enter": {
      const option = listed.value[active.value];
      if (option) pick(option, true);
      break;
    }
    case "Escape":
      // Held here, so that the dialog it stands in stays open.
      if (query.value) query.value = "";
      else close();
      break;
    case "Tab":
      close();
      break;
    default: {
      if (field.value || event.metaKey || event.ctrlKey || event.altKey || event.key.length !== 1) return;
      if (event.key === " ") {
        const option = listed.value[active.value];
        if (option) pick(option, true);
        break;
      }
      const letter = fold(event.key);
      const starts = listed.value.map((option, at) => (fold(option.label).startsWith(letter) ? at : -1)).filter((at) => at >= 0);
      if (starts.length) move(starts.find((at) => at > active.value) ?? starts[0]);
    }
  }
  event.preventDefault();
  event.stopPropagation();
}

// What is typed puts the first choice left under the keyboard; emptied, the choice made again.
watch(typed, (text) => (text ? move(0) : home()));
// Choices that came in while it shows: the keyboard on the choice made among them.
watch(
  () => props.options,
  (now, before) => {
    if (open.value && !before?.length && now.length) home();
  },
);

onBeforeUnmount(hide);
defineExpose({ open });
</script>

<template>
  <div ref="root" class="ksel">
    <button
      v-if="action"
      ref="button"
      type="button"
      class="ksel-action"
      data-h="btn"
      aria-haspopup="listbox"
      :aria-label="action.label ? undefined : label"
      :aria-expanded="open"
      :title="open ? undefined : title"
      :disabled="disabled"
      @click="open ? hide() : show()"
      @keydown.down.prevent="show"
      @keydown.up.prevent="show"
    >
      <Icon v-if="action.icon" :name="action.icon" :size="11" />{{ action.label }}
    </button>
    <button
      v-else
      ref="button"
      type="button"
      class="ksel-button"
      data-h="field"
      aria-haspopup="listbox"
      :aria-expanded="open"
      :aria-label="current ? `${label}: ${current.label}` : label"
      :title="open ? undefined : title"
      :disabled="disabled"
      @click="open ? hide() : show()"
      @keydown.down.prevent="show"
      @keydown.up.prevent="show"
    >
      <span v-if="current" :class="['ksel-text', { quiet: current.quiet }]">
        {{ current.label }}<span v-if="current.detail" class="ksel-detail">{{ current.detail }}</span>
      </span>
      <span v-else class="ksel-text quiet">{{ placeholder }}</span>
      <Icon name="chevron-down" :size="11" class="ksel-more" />
    </button>

    <!-- A step over a menu's own layer (90): opened inside a menu (a popover's project pick), the
         menu's words are masked under it rather than showing through. -->
    <div v-if="open" ref="pop" class="ksel-pop" :popover="liftAttr" data-hroot="menu" data-z="92" data-h="pane" data-cut="6 6 6 6" :style="place" @mousedown="keep">
      <label v-if="search" class="ksel-search">
        <Icon name="search" :size="13" />
        <input
          ref="field"
          v-model="query"
          type="text"
          role="combobox"
          spellcheck="false"
          autocomplete="off"
          aria-autocomplete="list"
          aria-expanded="true"
          :aria-controls="uid"
          :aria-activedescendant="listed.length ? optionId(active) : undefined"
          :aria-label="search"
          :placeholder="search"
          @keydown="onKey"
        />
      </label>
      <ul
        :id="uid"
        ref="list"
        class="ksel-list"
        role="listbox"
        :aria-label="label"
        :tabindex="search ? undefined : -1"
        :aria-activedescendant="!search && listed.length ? optionId(active) : undefined"
        @keydown="onKey"
      >
        <li v-if="loading && !options.length" class="ksel-note" role="presentation"><Spinner :size="12" />{{ loading }}</li>
        <li v-else-if="!options.length" class="ksel-note" role="presentation">{{ empty }}</li>
        <li v-else-if="!listed.length" class="ksel-note" role="presentation">{{ noMatch ? noMatch(query.trim()) : "" }}</li>
        <template v-for="row in rows" :key="row.key">
          <li v-if="row.kind === 'group'" class="ksel-group" role="presentation">{{ row.name }}</li>
          <li
            v-else
            :id="optionId(row.at)"
            :class="['ksel-option', { on: row.at === active, grouped: !!row.option.group, off: row.option.disabled }]"
            data-h="row"
            role="option"
            :aria-selected="row.option.value === value"
            :aria-disabled="row.option.disabled || undefined"
            @mousemove="active = row.at"
            @click="pick(row.option)"
          >
            <span v-if="!action" class="ksel-check"><Icon v-if="row.option.value === value" name="check" :size="12" /></span>
            <Icon v-if="row.option.icon" :name="row.option.icon" :size="12" class="ksel-icon" />
            <span :class="['ksel-name', { quiet: row.option.quiet }]">
              {{ row.option.label }}<span v-if="row.option.detail" class="ksel-detail">{{ row.option.detail }}</span>
            </span>
          </li>
        </template>
      </ul>
    </div>
  </div>
</template>

<style scoped>
.ksel {
  display: flex;
  min-width: 0;
}

/* The plate: the choice made, its detail fainter, and the chevron, which never gives way. */
.ksel-button {
  flex: 1 1 auto;
  min-width: 0;
  display: inline-flex;
  align-items: center;
  gap: 8px;
  height: 28px;
  padding: 0 9px 0 10px;
  border: 1px solid var(--line-strong);
  border-radius: var(--radius-control);
  background: var(--bg-control);
  color: var(--text);
  font: inherit;
  font-size: 12.5px;
  text-align: left;
  white-space: nowrap;
  cursor: default;
}

:root.h-gl .ksel-button {
  border-color: transparent;
  background: transparent;
}

.ksel-button:disabled {
  opacity: 0.5;
}

/* A button that does something with the choice: the kit's button plate, its mark and words. */
.ksel-action {
  position: relative;
  flex-shrink: 0;
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 24px;
  padding: 0 9px;
  border: 0;
  background: none;
  font: inherit;
  font-size: 12px;
  color: var(--text);
  white-space: nowrap;
  cursor: default;
}

.ksel-text {
  flex: 1 1 auto;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
}

.ksel-text.quiet,
.ksel-name.quiet {
  color: var(--text-muted);
}

.ksel-detail {
  margin-left: 7px;
  color: var(--text-faint);
}

.ksel-more {
  flex-shrink: 0;
  color: var(--text-muted);
}

.ksel-button[aria-expanded="true"] .ksel-more {
  transform: rotate(180deg);
}

/* Over the dialog: the search stays, only the list scrolls. */
.ksel-pop {
  position: fixed;
  z-index: 60;
  max-width: min(440px, calc(100vw - 16px));
  box-sizing: border-box;
  display: flex;
  flex-direction: column;
  padding: 4px;
  border: 1px solid var(--line-strong);
  border-radius: var(--radius-card);
  background: var(--bg-control);
  box-shadow: var(--shadow-menu);
  font-size: 13px;
}

.ksel-pop[popover] {
  inset: auto;
  margin: 0;
  color: inherit;
}

:root:is([data-surface="main"], [data-surface="terminals"])[data-theme="dark"] .ksel-pop {
  background: var(--bg-dialog);
  -webkit-backdrop-filter: var(--glass-blur-strong);
  backdrop-filter: var(--glass-blur-strong);
}

:root.h-gl .ksel-pop[popover] {
  border-color: transparent;
  background: transparent;
  box-shadow: none;
  -webkit-backdrop-filter: none;
  backdrop-filter: none;
}

.ksel-search {
  height: 28px;
  flex-shrink: 0;
  box-sizing: border-box;
  display: flex;
  align-items: center;
  gap: 7px;
  padding: 0 9px;
  margin-bottom: 4px;
  border: 1px solid var(--line-dialog);
  border-radius: 6px;
  background: var(--bg-input);
  color: var(--text-faint);
  cursor: text;
}

.ksel-search input {
  flex: 1 1 auto;
  min-width: 0;
  padding: 0;
  border: 0;
  outline: none;
  background: transparent;
  font: inherit;
  font-size: 13px;
  color: var(--text);
}

.ksel-search input::placeholder {
  color: var(--text-faint);
}

.ksel-list {
  flex: 1 1 auto;
  min-height: 0;
  margin: 0;
  padding: 0;
  list-style: none;
  outline: none;
  overflow-x: hidden;
  overflow-y: auto;
  overscroll-behavior: contain;
}

.ksel-note {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 8px;
  padding: 14px 10px;
  font-size: 12.5px;
  line-height: 1.45;
  text-align: center;
  white-space: normal;
  color: var(--text-subtle);
}

/* Where the choices under it are: a quiet heading, as the board's columns are headed. */
.ksel-group {
  padding: 10px 10px 4px;
  font-size: 10px;
  font-weight: 600;
  letter-spacing: 0.1em;
  text-transform: uppercase;
  color: var(--text-faint);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.ksel-group:first-child {
  padding-top: 6px;
}

.ksel-option {
  display: flex;
  align-items: center;
  gap: 8px;
  height: 28px;
  padding: 0 10px 0 8px;
  border-radius: 6px;
  color: var(--text-soft);
  white-space: nowrap;
}

.ksel-option.on {
  background: var(--bg-control-on);
  color: var(--text-strong);
}

:root.h-gl .ksel-pop[popover] .ksel-option.on {
  background: transparent;
}

.ksel-option.off,
:root.h-gl .ksel-pop[popover] .ksel-option.off {
  color: var(--text-faint);
}

/* The choice made: a check, in a place every choice keeps so the words line up. */
.ksel-check {
  width: 12px;
  flex-shrink: 0;
  display: inline-flex;
  color: var(--text-muted);
}

.ksel-icon {
  flex-shrink: 0;
  color: var(--text-muted);
}

.ksel-name {
  flex: 1 1 auto;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
}
</style>
