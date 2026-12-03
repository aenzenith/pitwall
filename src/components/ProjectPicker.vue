<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, ref, watch } from "vue";

import ClaudeDot from "./ClaudeDot.vue";
import Highlight from "./Highlight.vue";
import Icon from "./Icon.vue";
import { WAIT_LABELS } from "../lib/board";
import { agentKey, namesAgent, rowAgent } from "../lib/format";
import { fuzzy } from "../lib/fuzzy";
import { lift, liftAttr } from "../lib/hud/lift";
import { t, type Key } from "../lib/i18n";
import type { Agent, Project, Turn } from "../lib/types";

/**
 * The project picker of the Board and Sessions pages: the project shown (or every project) and,
 * under it, the list to pick another from. It follows the projects out of sight: one Claude waits
 * on you in (`waits`: a finished turn not seen yet, a question, a permission prompt) carries
 * Claude's dot in the list, and the picker itself on its corner. Never the project shown: that
 * one is in sight. What picking a project counts as seen is the page's to say (the Board page
 * marks it; the Sessions page leaves that to the row).
 *
 * The list is drawn here rather than as a native menu: a menu's line holds a check mark or an
 * image, never both, and none in Claude's colour. A search heads it, which has the keyboard while
 * it is open: what is typed narrows the list to the projects whose name it matches, as the quick
 * switcher matches a name (lib/fuzzy), best first, the matched letters stressed. Their paths and
 * branches count for nothing here: every path holds most letters.
 *
 * Where the page has no room for its name, the page's container query hides `ppick-text` and
 * `ppick-more` and shows `ppick-every` (every project's icon, out of sight otherwise): its icon
 * alone, its name still its tooltip and read out.
 *
 * The terminal panel's (window/TerminalPanel) is `plain`, its name alone on the panel's tab row,
 * and offers no "every project" (`every` false); its list also gives a project Claude works in
 * Claude's breathing ring (`working`), the one shown too, unless Claude waits on you there. A
 * picker in the window's lower half opens its list above it; the panel's always opens from its
 * name's left edge, and no list ever runs past the window's edges.
 */
const props = withDefaults(
  defineProps<{
    projects: Project[];
    /** The project shown; null for every project. */
    scope: string | null;
    /** What Claude waits on you with in each project, by the project's path. */
    waits: Map<string, Turn["kind"]>;
    /** What the picker is read out as; `{name}` is the project shown. */
    label: Key;
    every?: boolean;
    plain?: boolean;
    /** Claude's breathing ring on a project it works in. */
    working?: boolean;
  }>(),
  { every: true, plain: false, working: false },
);
const emit = defineEmits<{ pick: [path: string | null] }>();

type Option = { path: string | null; name: string; label: string; phase: "waiting" | "working" | null; hits?: Set<number> };

/** Whose state a project's line reads out: Claude's alone as it always was; once the places name
 * agents, the agent's whose state its row shows. */
const whoseIn = (p: Project): Agent => (namesAgent.value ? (rowAgent(p) ?? "claude") : "claude");

/** Every project, then each one: with Claude's dot, what it waits on you with too. The one shown
 * has none; with `working`, a ring where Claude works and doesn't wait. */
const options = computed<Option[]>(() => [
  ...(props.every ? [{ path: null, name: t("board.allProjects"), label: t("board.allProjects"), phase: null }] : []),
  ...props.projects.map((p) => {
    const wait = p.path === props.scope ? undefined : props.waits.get(p.path);
    if (wait) return { path: p.path, name: p.name, label: t(agentKey(WAIT_LABELS[wait], whoseIn(p)), { name: p.name }), phase: "waiting" as const };
    if (props.working && p.claudeWorking) return { path: p.path, name: p.name, label: t(agentKey("board.picker.working", whoseIn(p)), { name: p.name }), phase: "working" as const };
    return { path: p.path, name: p.name, label: p.name, phase: null };
  }),
]);

/** What the search holds, and the options it leaves: every option while it is empty; else the
 * projects whose name matches, best first, equals in the list's order (every project is none). */
const query = ref("");
const typed = computed(() => query.value.trim());
const listed = computed<Option[]>(() => {
  if (!typed.value) return options.value;
  return options.value
    .flatMap((option, at) => {
      const match = option.path === null ? null : fuzzy(option.name, typed.value);
      return match ? [{ option: { ...option, hits: new Set(match.hits) }, score: match.score, at }] : [];
    })
    .sort((a, b) => b.score - a.score || a.at - b.at)
    .map((each) => each.option);
});

const shown = computed(() => props.projects.find((p) => p.path === props.scope) ?? null);
const name = computed(() => shown.value?.name ?? t("board.allProjects"));

/** The projects Claude waits in other than the one shown: those out of sight. With every project
 * shown they all are in sight. */
const elsewhere = computed(() => (shown.value ? props.projects.filter((p) => p.path !== props.scope && props.waits.has(p.path)) : []));

const label = computed(() => {
  const text = t(props.label, { name: name.value });
  const names = elsewhere.value.map((p) => p.name).join(", ");
  // One agent waits in them all: that one's words; several: the agents'.
  const whose = new Set(elsewhere.value.map(whoseIn));
  const waiting: Key = whose.size > 1 ? "board.picker.waiting.agents" : agentKey("board.picker.waiting", [...whose][0] ?? "claude");
  return names ? `${text} · ${t(waiting, { projects: names })}` : text;
});

/* ---------- the list ---------- */

const root = ref<HTMLElement | null>(null);
const button = ref<HTMLButtonElement | null>(null);
const pop = ref<HTMLElement | null>(null);
const list = ref<HTMLElement | null>(null);
const field = ref<HTMLInputElement | null>(null);

const open = ref(false);
/** Opened from the terminal panel: the kit's plain menu (no slant), as the canvas's are there. */
const inPanel = ref(false);
/** The option under the pointer or the keyboard. */
const active = ref(0);
/** Above or under the picker; no taller than the window leaves. */
const place = ref<Record<string, string>>({});

function optionId(index: number): string {
  return `project-picker-${index}`;
}

/** The list's id, which the search names as what it controls. */
const LIST_ID = "project-picker-list";

function move(index: number): void {
  active.value = index;
  void nextTick(() => list.value?.querySelector(".on")?.scrollIntoView({ block: "nearest" }));
}

/** How far in from the window's edges a list stays, and how narrow it may be (room for its search). */
const EDGE = 8;
const MIN_WIDTH = 240;

function show(): void {
  const box = button.value?.getBoundingClientRect();
  if (!box || open.value) return;
  const above = box.top > window.innerHeight / 2;
  // The terminal panel's opens from its name's left edge, rightward, wherever the panel stands
  // (the user's word); a page's under its picker, their right edges level.
  const side: Record<string, string> = above || props.plain ? { left: `${box.left}px` } : { right: `${window.innerWidth - box.right}px` };
  place.value = {
    ...(above ? { bottom: `${window.innerHeight - box.top + 4}px` } : { top: `${box.bottom + 4}px` }),
    ...side,
    minWidth: `${Math.max(box.width, MIN_WIDTH)}px`,
    maxHeight: `${Math.max(160, above ? box.top - 16 : window.innerHeight - box.bottom - 16)}px`,
  };
  query.value = "";
  open.value = true;
  move(Math.max(0, options.value.findIndex((option) => option.path === props.scope)));
  window.addEventListener("pointerdown", onOutside, true);
  window.addEventListener("blur", hide);
  window.addEventListener("resize", hide);
  inPanel.value = !!button.value?.closest('[data-hroot="panel"]');
  void nextTick(() => {
    lift(pop.value);
    fit();
    // Opened above, it keeps the height it opened with: a list cut short by what is typed never
    // pulls the search field down under the pointer.
    const height = above ? pop.value?.getBoundingClientRect().height : undefined;
    if (height) place.value = { ...place.value, height: `${height}px` };
    field.value?.focus();
  });
}

// What is typed puts the best match under the keyboard; emptied, the project shown again.
watch(typed, (text) => move(text ? 0 : Math.max(0, options.value.findIndex((option) => option.path === props.scope))));

/** A list that would run past the window's left or right edge comes in, whole, never cut. */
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
  window.removeEventListener("blur", hide);
  window.removeEventListener("resize", hide);
}

/** Closed with the keyboard: it goes back to the picker. */
function close(): void {
  hide();
  button.value?.focus();
}

/** A press anywhere else closes it; one on the picker is the picker's own to answer. */
function onOutside(event: PointerEvent): void {
  if (!(event.target instanceof Node && root.value?.contains(event.target))) hide();
}

/** A press in the list (an option, the search's edge) leaves the keyboard in the search; one in the
 * search places its caret. */
function keepField(event: MouseEvent): void {
  if (event.target !== field.value) event.preventDefault();
}

/** `keyed`: picked with the keyboard, which then goes back to the picker; a click leaves it
 * nowhere, as a click on the picker does. */
function pick(option: Option, keyed = false): void {
  if (keyed) close();
  else hide();
  if (option.path !== props.scope) emit("pick", option.path);
}

/** In the search: ↑/↓ move along the list, ↵ picks, Esc empties the search and then closes, Tab
 * closes; anything else is typed (⌘A, ⌘V… included). */
function onKey(event: KeyboardEvent): void {
  if (event.isComposing) return;
  const last = listed.value.length - 1;

  switch (event.key) {
    case "ArrowDown":
      move(Math.min(last, active.value + 1));
      break;
    case "ArrowUp":
      move(Math.max(0, active.value - 1));
      break;
    case "Enter": {
      const option = listed.value[active.value];
      if (option) pick(option, true);
      break;
    }
    case "Escape":
      if (query.value) query.value = "";
      else close();
      break;
    case "Tab":
      close();
      break;
    default:
      return;
  }
  event.preventDefault();
  event.stopPropagation();
}

onBeforeUnmount(hide);
</script>

<template>
  <div ref="root" :class="['ppick', { plain }]">
    <button
      ref="button"
      type="button"
      class="ppick-button"
      data-h="btn"
      :data-quiet="plain ? '' : undefined"
      aria-haspopup="listbox"
      :aria-expanded="open"
      :aria-label="label"
      :title="open ? undefined : label"
      @click="open ? hide() : show()"
      @keydown.down.prevent="show"
      @keydown.up.prevent="show"
    >
      <template v-if="!plain">
        <Icon v-if="shown" name="folder" :size="13" />
        <Icon v-else name="grid" :size="13" class="ppick-every" />
      </template>
      <span class="ppick-text">{{ name }}</span>
      <Icon name="chevron-down" :size="11" class="ppick-more" />
      <span v-if="elsewhere.length" class="ppick-mark" aria-hidden="true"></span>
    </button>

    <!-- A press on an option leaves the keyboard in the search. -->
    <div
      v-if="open"
      ref="pop"
      class="ppick-pop"
      :popover="liftAttr"
      data-hroot="menu"
      data-h="pane"
      data-cut="6 6 6 6"
      :data-plain="inPanel ? '' : undefined"
      :style="place"
      @mousedown="keepField"
    >
      <label class="ppick-search">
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
          :aria-controls="LIST_ID"
          :aria-activedescendant="listed.length ? optionId(active) : undefined"
          :aria-label="t('common.searchProjects')"
          :placeholder="t('common.searchProjects')"
          @keydown="onKey"
        />
      </label>
      <ul :id="LIST_ID" ref="list" class="ppick-list" role="listbox" :aria-label="t('common.projects')">
        <li v-if="typed && !listed.length" class="ppick-none" role="presentation">{{ t("switcher.noMatch", { query: typed }) }}</li>
        <template v-for="(option, i) in listed" :key="option.path ?? ''">
          <!-- Every project, then a line, then the projects. -->
          <li v-if="every && !typed && i === 1" class="ppick-line" data-h="rule" role="presentation"></li>
          <li
            :id="optionId(i)"
            :class="['ppick-option', { on: i === active }]"
            data-h="row"
            role="option"
            :aria-selected="option.path === scope"
            :aria-label="option.label"
            :title="option.phase ? option.label : undefined"
            @mousemove="active = i"
            @click="pick(option)"
          >
            <span class="ppick-check"><Icon v-if="option.path === scope" name="check" :size="12" /></span>
            <span class="ppick-name"><Highlight v-if="option.hits" :text="option.name" :hits="option.hits" /><template v-else>{{ option.name }}</template></span>
            <ClaudeDot v-if="option.phase" :live="{ phase: option.phase, text: '' }" />
          </li>
        </template>
      </ul>
    </div>
  </div>
</template>

<style scoped>
/* A long project name gives way; the arrow never does. */
.ppick {
  flex-shrink: 1;
  display: flex;
  min-width: 90px;
  max-width: 220px;
}

.ppick-button {
  position: relative;
  flex: 1 1 auto;
  min-width: 0;
  display: inline-flex;
  align-items: center;
  gap: 7px;
  height: 30px;
  padding: 0 10px;
  border: 1px solid var(--line-strong);
  border-radius: var(--radius-control);
  background: var(--bg-control);
  font-size: 12px;
  color: var(--text-soft);
  white-space: nowrap;
}

.ppick-button:hover,
.ppick-button[aria-expanded="true"] {
  background: var(--bg-control-on);
}

.ppick-button svg {
  flex-shrink: 0;
}

.ppick-text {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
}

/* On the terminal panel's tab row: the project's name, as bold as a heading, with no box. */
.ppick.plain {
  min-width: 0;
  max-width: none;
}

.ppick.plain .ppick-button {
  width: auto;
  gap: 5px;
  height: 22px;
  padding: 0 6px;
  border: 0;
  border-radius: 6px;
  background: transparent;
  font-weight: 600;
  color: var(--text-muted);
}

.ppick.plain .ppick-button:hover,
.ppick.plain .ppick-button[aria-expanded="true"] {
  background: var(--bg-icon-hover);
  color: var(--text-strong);
}

/* While the HUD kit draws (lib/hud/kit), a quiet button: no plate at rest, the kit's plate under the
   pointer or the keyboard's focus; its words lit while its menu is open. */
/* While the kit draws, its button is the picker's plate (a quiet one in the panel's head). */
:root.h-gl .ppick-button,
:root.h-gl .ppick-button:hover,
:root.h-gl .ppick-button[aria-expanded="true"] {
  border-color: transparent;
  background: transparent;
}

.ppick.plain .ppick-mark {
  top: 1px;
  right: 1px;
  box-shadow: 0 0 0 2px var(--bg-app);
}

/* Every project's icon: only where the page shows the picker without its name. */
.ppick-every {
  display: none;
}

/* Claude waits on you in another project: its dot on the picker's corner, as on a project's
   status. */
.ppick-mark {
  position: absolute;
  top: -3px;
  right: -3px;
  width: 8px;
  height: 8px;
  border-radius: 50%;
  background: var(--claude);
  box-shadow: 0 0 0 2px var(--bg-app);
}

/* Over the page, wherever the bar's edges are: the search stays, only the list scrolls. */
.ppick-pop {
  position: fixed;
  z-index: 60;
  max-width: min(320px, calc(100vw - 16px));
  box-sizing: border-box;
  display: flex;
  flex-direction: column;
  padding: 4px;
  border: 1px solid var(--line-strong);
  border-radius: var(--radius-card);
  background: var(--bg-control);
  box-shadow: var(--shadow-menu);
}

/* On the night's road (styles/night.css) a control's ground is see-through; floating, this one is
   glass that holds. */
:root:is([data-surface="main"], [data-surface="terminals"])[data-theme="dark"] .ppick-pop {
  background: var(--bg-dialog);
  -webkit-backdrop-filter: var(--glass-blur-strong);
  backdrop-filter: var(--glass-blur-strong);
}

/* The terminal column's search, a size smaller. */
.ppick-search {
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

/* No ring when it has the keyboard: the caret is enough. */
.ppick-search input {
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

.ppick-search input::placeholder {
  color: var(--text-faint);
}

.ppick-list {
  flex: 1 1 auto;
  min-height: 0;
  margin: 0;
  padding: 0;
  list-style: none;
  overflow-x: hidden;
  overflow-y: auto;
  overscroll-behavior: contain;
}

.ppick-none {
  padding: 14px 10px;
  text-align: center;
  font-size: 12.5px;
  line-height: 1.45;
  white-space: normal;
  color: var(--text-subtle);
}

.ppick-option {
  display: flex;
  align-items: center;
  gap: 8px;
  height: 28px;
  padding: 0 10px 0 8px;
  border-radius: 6px;
  font-size: 13px;
  color: var(--text-soft);
  white-space: nowrap;
}

.ppick-option.on {
  background: var(--bg-control-on);
  color: var(--text-strong);
}

/* The project shown: a check, in a place every option keeps so the names line up. */
.ppick-check {
  width: 12px;
  flex-shrink: 0;
  display: inline-flex;
  color: var(--text-muted);
}

.ppick-name {
  flex-grow: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
}

.ppick-option .claude-dot {
  margin-left: 8px;
}

.ppick-line {
  height: 1px;
  margin: 4px 6px;
  background: var(--line-strong);
}

/* In the top layer (lib/hud/lift): placed by its own left/top, not the UA's centring. */
.ppick-pop[popover] {
  inset: auto;
  margin: 0;
  color: inherit;
}

/* The kit's menu pane while it draws (lifted, the page under it is masked); its own glass else. */
:root.h-gl .ppick-pop[popover] .ppick-option.on,
:root.h-gl .ppick-pop[popover] .ppick-line {
  background: transparent;
}

:root.h-gl .ppick-pop[popover] {
  border-color: transparent;
  background: transparent;
  box-shadow: none;
  -webkit-backdrop-filter: none;
  backdrop-filter: none;
}
</style>
