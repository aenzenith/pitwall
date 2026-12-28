<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";

import AgentMark from "../components/AgentMark.vue";
import ClaudeDot from "../components/ClaudeDot.vue";
import Highlight from "../components/Highlight.vue";
import Icon from "../components/Icon.vue";
import Spinner from "../components/Spinner.vue";
import { agentCan, agentOn, agentsOn, multiAgent } from "../lib/agents";
import { startChat } from "../lib/chat/open";
import { clock, dayName } from "../lib/day";
import { fuzzy } from "../lib/fuzzy";
import { follow } from "../lib/hud/follow";
import { lift, liftAttr } from "../lib/hud/lift";
import { t } from "../lib/i18n";
import { useNativeMenu } from "../lib/nativeMenu";
import { periodLabel } from "../lib/period";
import { composing, keys } from "../lib/platform";
import { originView, statusLine } from "../lib/sessions";
import { markOpened } from "../lib/sessionsMeta";
import { sessionsOpenInChat } from "../lib/terminalSettings";
import { api, now, sessions, snapshot, today } from "../lib/store";
import { partOf } from "../lib/agentParts";
import { agentOf as agentWord, type Agent, type PastSession, type Project, type Resumed, type SessionRow } from "../lib/types";
import { agentKey } from "../lib/format";

/**
 * The terminals' history (window/TerminalPanel): the project's sessions of each agent that is on
 * that open again in its terminals, the last heard of first, by day, each with its agent's mark.
 * A click brings one up where it runs, or opens it again in a new tab once it has ended
 * (`resume_claude`, `resume_codex`). Codex's are read from Codex's own files as the column opens
 * and dropped with it: Pitwall keeps no history of its own. Dragged onto the terminal, it opens where
 * it is let go (the panel works out where: `drag`, `drop`). `overlay`: a narrow panel's, over the
 * terminal's right side, gone once a session is picked. A past Claude session can go on in a chat
 * instead (its row's chat button, its menu, ⌥↵: `startChat` with the session), or at a click while
 * Settings › Terminal says so, its button and ⌥↵ then opening it again in the terminal.
 */
const props = defineProps<{ project: Project; overlay?: boolean }>();
const emit = defineEmits<{
  close: [];
  leave: [];
  /** A row dragged: its session, the tab it runs in, whether it opens in a chat and where the
   * pointer is; none once the drag is called off. */
  drag: [drag: { id: string; name: string; agent: Agent; terminal: number | null; chat: boolean; x: number; y: number } | null];
  /** A dragged row let go: the panel opens its session where it was let go. */
  drop: [id: string];
}>();

/** The last list read per project, shown at once when the column comes back to it. */
const kept = new Map<string, PastSession[]>();

const list = ref<PastSession[] | null>(kept.get(props.project.path) ?? null);
const query = ref("");
/** The row the keyboard is on, by session id. */
const picked = ref<string | null>(null);
/** The session being brought up, while its tab opens. */
const opening = ref<string | null>(null);
/** What went wrong bringing a session up, by id, until the list is read again. */
const failed = ref<Record<string, Resumed>>({});
const field = ref<HTMLInputElement | null>(null);
const listbox = ref<HTMLElement | null>(null);

/** The project's sessions that are open now, by id: where they run and what Claude is at. A Claude
 * session whose process is gone is not, though its row isn't ended yet (`running` null while its
 * log was written in the last minutes: a chat Pitwall's restart cut, with no SessionEnd): the core
 * takes it for stopped and opens it again (`liveness`), so a click opens it as Settings › Terminal
 * says and it can be dragged, as one that ended. */
const live = computed(() => {
  const open = new Map<string, SessionRow>();
  for (const row of sessions.value?.sessions ?? []) {
    if (row.phase === "ended" || row.path !== props.project.path) continue;
    // An agent whose running sessions are seen outside Pitwall too (Claude's) says which run.
    if (partOf(agentWord(row.agent)).seenElsewhere && row.running !== true) continue;
    open.set(row.id, row);
  }
  return open;
});

let asked = 0;
async function load(): Promise<void> {
  const path = props.project.path;
  const ask = ++asked;
  try {
    // Each agent that is on, Codex's never failing Claude's; the last heard of first.
    const [claude, codex] = await Promise.all([
      agentOn("claude") ? api.claudePast(path) : Promise.resolve([]),
      agentOn("codex") ? api.codexPast(path).catch(() => [] as PastSession[]) : Promise.resolve([]),
    ]);
    const found = codex.length ? [...claude, ...codex].sort((a, b) => (b.at ?? 0) - (a.at ?? 0)) : claude;
    if (ask !== asked) return;
    kept.set(path, found);
    list.value = found;
    failed.value = {};
  } catch {
    if (ask === asked) list.value ??= [];
  }
}

watch(
  () => props.project.path,
  (path) => {
    list.value = kept.get(path) ?? null;
    query.value = "";
    picked.value = null;
    failed.value = {};
    void load();
  },
  { immediate: true },
);

// A session that starts or ends is read again with the rest: one that ended has its log by then.
// So is an agent turned on or off.
watch(
  () => [...live.value.keys()].sort().join(" ") + "|" + agentsOn.value.join(" "),
  (ids, was) => {
    if (ids !== was) void load();
  },
);

/**
 * The list as read, under the project's open sessions it doesn't have yet (Claude Code writes a
 * session's log with its first message), the last heard of first: those that run in the
 * project's own folder, the one `claude --resume` finds them from.
 */
const shown = computed<PastSession[] | null>(() => {
  if (list.value === null) return null;
  const read = new Set(list.value.map((session) => session.id));
  const fresh = [...live.value.values()]
    .filter((row) => !read.has(row.id) && row.folder === props.project.path)
    .map((row) => ({ id: row.id, agent: row.agent, title: row.title, at: row.since ?? now.value }))
    .sort((a, b) => b.at - a.at);
  return [...fresh, ...list.value];
});

type Item = { session: PastSession; name: string; hits: Set<number> | null };

/** The sessions the search keeps, in the list's order, each with its name's matched letters; an
 * open one by the name it has now. */
const items = computed<Item[]>(() => {
  const q = query.value.trim();
  const out: Item[] = [];
  for (const session of shown.value ?? []) {
    const name = live.value.get(session.id)?.title ?? session.title ?? t("terminal.historyUntitled");
    if (!q) {
      out.push({ session, name, hits: null });
      continue;
    }
    const match = fuzzy(name, q);
    if (match) out.push({ session, name, hits: new Set(match.hits) });
  }
  return out;
});

/** The items by the day they were last heard of: today, yesterday, then dates. */
const days = computed(() => {
  const groups: Array<{ day: string; label: string; items: Item[] }> = [];
  for (const item of items.value) {
    const day = item.session.at === null ? "" : dayName(item.session.at);
    const last = groups[groups.length - 1];
    if (last?.day === day) last.items.push(item);
    else groups.push({ day, label: day ? periodLabel(day === today.value ? null : day, today.value) : "", items: [item] });
  }
  return groups;
});

// A search picks its best place to start: the first it keeps.
watch(query, (q) => {
  picked.value = q.trim() ? (items.value[0]?.session.id ?? null) : null;
});

function liveDot(row: SessionRow): { phase: "waiting" | "working"; text: string } | null {
  return row.phase === "waiting" || row.phase === "working" ? { phase: row.phase, text: statusLine(row, now.value).text } : null;
}

/** Where an open session runs, as the row says it: in a tab here, or its place elsewhere. */
function where(row: SessionRow): string {
  return row.origin.kind === "pitwall" ? t("terminal.historyInTab") : originView(row.origin, props.project.name, snapshot.value?.settings.editor).short;
}

/** Whose a session of the list is. */
function agentOf(id: string): Agent {
  return shown.value?.find((session) => session.id === id)?.agent ?? live.value.get(id)?.agent ?? "claude";
}

async function open(id: string): Promise<Resumed | null> {
  if (opening.value) return null;
  picked.value = id;
  opening.value = id;
  try {
    const result = await partOf(agentOf(id)).calls.resume(props.project.path, id);
    if (result === "missing" || result === "unsure") failed.value = { ...failed.value, [id]: result };
    else {
      void markOpened(id);
      if (props.overlay) emit("close");
    }
    return result;
  } catch {
    failed.value = { ...failed.value, [id]: "unsure" };
    return "unsure";
  } finally {
    opening.value = null;
  }
}

/** A past session of an agent that is on and has a chat, not open now: it can go on in one. */
function chattable(session: PastSession): boolean {
  return agentOn(session.agent) && agentCan(session.agent, "chat") && !live.value.has(session.id);
}

/** "Sohbette aç": the session in a chat in a new tab (lib/chat/open asks what it must first);
 * whether its tab opened. */
async function chat(id: string): Promise<boolean> {
  const session = shown.value?.find((each) => each.id === id);
  if (!session || !chattable(session) || opening.value) return false;
  picked.value = id;
  opening.value = id;
  try {
    if (!(await startChat(props.project.path, { agent: session.agent, session: id }))) return false;
    void markOpened(id);
    if (props.overlay) emit("close");
    return true;
  } finally {
    opening.value = null;
  }
}

const menu = useNativeMenu();

/** Right-click on a row: what a click does, and the chat beside it for a past Claude session. */
function rowMenu(event: MouseEvent, item: Item): void {
  event.preventDefault();
  const id = item.session.id;
  picked.value = id;
  const openLabel = live.value.has(id) ? "sessions.action.bringUp" : "sessions.action.reopenTerminal";
  void menu.popup(event, [
    { text: t(openLabel), enabled: !opening.value, action: () => void open(id) },
    ...(chattable(item.session) ? [{ text: t("chatSurface.openInChat"), enabled: !opening.value, action: () => void chat(id) }] : []),
  ]);
}

/* A row dragged onto the terminal: the session opens where it is let go. One that runs somewhere
   else is never opened a second time, so it has nowhere to go here: it is only clicked. */

/** How far the pointer goes before a press on a row becomes a drag. */
const DRAG_FROM = 5;
let press: { id: string; name: string; agent: Agent; terminal: number | null; chat: boolean; x: number; y: number; started: boolean } | null = null;
/** A drag just ended: the click that may follow it opens nothing. */
let dragged = false;

function startDrag(event: PointerEvent, item: Item): void {
  if (event.button !== 0 || opening.value) return;
  const row = live.value.get(item.session.id);
  if (row && row.origin.kind !== "pitwall") return;
  const terminal = row?.origin.kind === "pitwall" ? row.origin.terminal : null;
  const chat = chattable(item.session) && sessionsOpenInChat(item.session.agent);
  press = { id: item.session.id, name: item.name, agent: item.session.agent, terminal, chat, x: event.clientX, y: event.clientY, started: false };
  window.addEventListener("pointermove", dragMove);
  window.addEventListener("pointerup", dragEnd);
  window.addEventListener("pointercancel", dragCancel);
  window.addEventListener("keydown", dragKey, true);
}

function dragMove(event: PointerEvent): void {
  if (!press) return;
  if (!press.started) {
    if (Math.hypot(event.clientX - press.x, event.clientY - press.y) < DRAG_FROM) return;
    press.started = true;
    document.body.classList.add("grabbing");
  }
  emit("drag", { id: press.id, name: press.name, agent: press.agent, terminal: press.terminal, chat: press.chat, x: event.clientX, y: event.clientY });
}

function dragEnd(): void {
  const was = press;
  stopDrag();
  if (!was?.started) return;
  dragged = true;
  window.setTimeout(() => (dragged = false));
  emit("drop", was.id);
}

function dragCancel(): void {
  const started = press?.started;
  stopDrag();
  if (started) emit("drag", null);
}

function dragKey(event: KeyboardEvent): void {
  if (event.key !== "Escape" || !press?.started) return;
  event.preventDefault();
  event.stopPropagation();
  dragCancel();
}

function stopDrag(): void {
  press = null;
  document.body.classList.remove("grabbing");
  window.removeEventListener("pointermove", dragMove);
  window.removeEventListener("pointerup", dragEnd);
  window.removeEventListener("pointercancel", dragCancel);
  window.removeEventListener("keydown", dragKey, true);
}

onBeforeUnmount(stopDrag);

// A narrow panel's, over the terminal: in the top layer (lib/hud/lift), the kit's window pane, so
// nothing of the terminal shows through it; its CSS places it in the panel's body it stands in,
// whose box it follows (lib/hud/follow).
const root = ref<HTMLElement | null>(null);
let unfollow = (): void => {};
onMounted(() => {
  if (!props.overlay || !root.value) return;
  const el = root.value;
  lift(el);
  unfollow = follow(el, () => el.parentElement);
});
onBeforeUnmount(() => unfollow());

/** An ended Claude or Codex session goes on in a chat at a click (↵) while Settings › Terminal says
 * so for its agent; the row's button and ⌥↵ take it the other way. */
async function inChat(id: string): Promise<boolean> {
  const session = shown.value?.find((each) => each.id === id);
  if (!session || !chattable(session) || !sessionsOpenInChat(session.agent)) return false;
  if (sessions.value) return true;
  // No page holds the sessions yet: whether it runs somewhere is asked of the core for this click.
  const view = await api.claudeSessions().catch(() => null);
  return !view?.sessions.some((row) => row.id === id && row.phase !== "ended");
}

/** A click or ↵: where Settings › Terminal says. */
async function openFirst(id: string): Promise<void> {
  void ((await inChat(id)) ? chat(id) : open(id));
}

/** A row let go on the terminals: where a click would open it (Settings › Terminal's "Claude
 * açılınca"); whether its tab came up there. */
async function openDropped(id: string): Promise<boolean> {
  if (await inChat(id)) return chat(id);
  const result = await open(id);
  return result === "shown" || result === "opened";
}

/** The row's button or ⌥↵: the other way. */
async function openOther(id: string): Promise<void> {
  void ((await inChat(id)) ? open(id) : chat(id));
}

function clickRow(id: string): void {
  if (!dragged) void openFirst(id);
}

function rowId(id: string): string {
  return `past-${id}`;
}

function showPicked(): void {
  void nextTick(() => {
    if (picked.value) listbox.value?.querySelector(`#${CSS.escape(rowId(picked.value))}`)?.scrollIntoView({ block: "nearest" });
  });
}

/** ↑/↓ move over the rows, ↵ brings the one picked (the first, with none) up; Esc empties the
 * search, then leaves: the overlay closes, the column hands the keyboard back to the terminal. */
function onKey(event: KeyboardEvent): void {
  // ↵ and Esc of an input method's own choices are its.
  if (composing(event)) return;
  const list = items.value;
  const at = list.findIndex((item) => item.session.id === picked.value);
  switch (event.key) {
    case "ArrowDown":
      event.preventDefault();
      picked.value = list[Math.min(at + 1, list.length - 1)]?.session.id ?? null;
      showPicked();
      return;
    case "ArrowUp":
      event.preventDefault();
      picked.value = list[Math.max(at - 1, 0)]?.session.id ?? null;
      showPicked();
      return;
    case "Enter": {
      event.preventDefault();
      const id = picked.value ?? list[0]?.session.id;
      // ⌥↵: the other way, when it can go on in a chat.
      if (id) void (event.altKey ? openOther : openFirst)(id);
      return;
    }
    case "Escape":
      event.preventDefault();
      if (query.value) query.value = "";
      else if (props.overlay) emit("close");
      else emit("leave");
      return;
  }
}

/** Without scrolling anything: beside the terminal, its room is still opening. */
function focus(): void {
  field.value?.focus({ preventScroll: true });
}

/** What a session that can't be brought up says: Codex's in its own words. */
function failure(session: PastSession): string {
  if (failed.value[session.id] !== "missing") return t("terminal.historyUnsure");
  return t(agentKey("terminal.historyMissing", session.agent));
}

/** The column's name: Claude's as today with Claude alone, else for every agent's (or Codex's
 * alone). */
const title = computed(() => (multiAgent.value ? t("terminal.historyTitle.all") : agentOn("codex") && !agentOn("claude") ? t("terminal.historyTitle.codex") : t("terminal.historyTitle")));

/** ⌥↵, as this keyboard writes it. */
const chatKeys = keys("alt+Enter");

defineExpose({ focus, openDropped });
</script>

<template>
  <div
    ref="root"
    :data-hroot="overlay ? 'window' : undefined"
    :data-hwhole="overlay ? '' : undefined"
    :data-z="overlay ? 50 : undefined"
    :data-h="overlay ? 'pane' : 'sheet'"
    data-plain
    :data-bend="overlay ? undefined : 'right'"
    :data-cut="overlay ? '6 6 6 6' : '10 2 2 10'"
    :popover="overlay ? liftAttr : undefined"
    :class="['history', { overlay }]"
    :role="overlay ? 'dialog' : undefined"
    :aria-label="title"
  >
    <!-- Beside the terminal the box fills the sheet's top: its top corners take the sheet's cuts, so
         its frame never stands out past them; its own bottom-right one stays. -->
    <label data-h="field" class="search" :data-cut="overlay ? undefined : '10 2 5 0'">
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
        :aria-controls="`past-${project.path}`"
        :aria-activedescendant="picked ? rowId(picked) : undefined"
        :aria-label="t('terminal.historySearch')"
        :placeholder="t('terminal.historySearch')"
        @keydown="onKey"
      />
    </label>
    <div :id="`past-${project.path}`" ref="listbox" data-h="list" data-hclip class="rows" role="listbox" :aria-label="title">
      <div v-if="shown === null" class="note"><Spinner :size="13" /></div>
      <div v-else-if="!shown.length" class="note">{{ t("terminal.historyEmpty") }}</div>
      <div v-else-if="!items.length" class="note">{{ t("terminal.historyNoMatch", { query: query.trim() }) }}</div>
      <template v-for="group in days" :key="group.day">
        <div v-if="group.label" class="day" role="presentation">{{ group.label }}</div>
        <div
          v-for="item in group.items"
          :id="rowId(item.session.id)"
          :key="item.session.id"
          data-h="row" :class="['row', { picked: picked === item.session.id, failed: failed[item.session.id] }]"
          role="option"
          :aria-selected="picked === item.session.id"
          :title="item.name"
          @pointerdown="startDrag($event, item)"
          @click="clickRow(item.session.id)"
          @contextmenu="rowMenu($event, item)"
        >
          <AgentMark :agent="item.session.agent" :size="11" :class="{ dim: !live.has(item.session.id) }" />
          <span class="name"><Highlight v-if="item.hits" :text="item.name" :hits="item.hits" /><template v-else>{{ item.name }}</template></span>
          <Spinner v-if="opening === item.session.id" :size="12" />
          <span v-else-if="failed[item.session.id]" class="error">{{ failure(item.session) }}</span>
          <span v-else-if="live.get(item.session.id)" class="where">
            <span class="where-text">{{ where(live.get(item.session.id)!) }}</span>
            <ClaudeDot :live="liveDot(live.get(item.session.id)!)" />
          </span>
          <template v-else>
            <span v-if="item.session.at !== null" :class="['time', { swaps: chattable(item.session) }]">{{ clock(item.session.at) }}</span>
            <!-- Under the pointer or the keyboard, the chat takes the time's place. -->
            <button
              v-if="chattable(item.session)"
              type="button"
              class="to-chat"
              tabindex="-1"
              :aria-label="t(sessionsOpenInChat(item.session.agent) ? 'sessions.action.reopenTerminal' : 'chatSurface.openInChat')"
              :title="t(sessionsOpenInChat(item.session.agent) ? 'terminal.history.terminalTitle' : 'chatSurface.history.chatTitle', { keys: chatKeys })"
              @pointerdown.stop
              @click.stop="openOther(item.session.id)"
            >
              <Icon :name="sessionsOpenInChat(item.session.agent) ? 'terminal' : 'chat'" :size="13" />
            </button>
          </template>
        </div>
      </template>
    </div>
  </div>
</template>

<style scoped>
/* Beside the terminal, its height, on the panel's own ground in the room the panel makes for it
   (its left edge going with that room's as it grows); a narrow panel's lies over the terminal's
   right side, on a ground of its own. */
.history {
  position: absolute;
  top: 6px;
  bottom: 20px;
  left: 12px;
  width: var(--history-width, 296px);
  box-sizing: border-box;
  display: flex;
  flex-direction: column;
  gap: 2px;
  overflow: hidden;
}
.history.overlay {
  left: auto;
  right: 20px;
  z-index: 1;
  width: min(var(--history-width, 296px), calc(100% - 80px));
  padding: 10px 8px 8px;
  border-radius: 8px;
  background: var(--bg-dialog);
  -webkit-backdrop-filter: var(--glass-blur-strong);
  backdrop-filter: var(--glass-blur-strong);
  border: 1px solid var(--line-dialog);
  box-shadow: var(--shadow-menu);
}
.search {
  height: 30px;
  flex-shrink: 0;
  box-sizing: border-box;
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 0 10px;
  margin-bottom: 4px;
  border-radius: 7px;
  background: var(--bg-input);
  border: 1px solid var(--line-dialog);
  color: var(--text-faint);
  cursor: text;
}
/* No ring when it has the keyboard (the user's word, 2026-10-22): the caret is enough. */
.search input {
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
.search input::placeholder {
  color: var(--text-faint);
}
.rows {
  flex: 1 1 auto;
  min-height: 0;
  overflow-y: auto;
  overscroll-behavior: contain;
}
.note {
  padding: 28px 12px;
  display: flex;
  justify-content: center;
  text-align: center;
  font-size: 12.5px;
  color: var(--text-subtle);
}
.day {
  padding: 10px 8px 3px;
  font-size: 11px;
  font-weight: 600;
  letter-spacing: 0.06em;
  text-transform: uppercase;
  color: var(--text-faint);
  white-space: nowrap;
}
.day:first-child {
  padding-top: 4px;
}
:lang(zh) .day,
:lang(ja) .day {
  letter-spacing: 0;
}
.row {
  height: 28px;
  box-sizing: border-box;
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 0 10px 0 8px;
  border-radius: 6px;
  cursor: pointer;
}
.row:hover {
  background: var(--bg-row-hover);
}
.row.picked {
  background: var(--bg-seg-on);
}

/* The session picked, on the night's road (styles/night.css): a faint fill in a hairline, as a selected row. */
:root:is([data-surface="main"], [data-surface="terminals"])[data-theme="dark"] .row.picked {
  box-shadow: inset 0 0 0 1px var(--line-selected);
}
.row .dim {
  opacity: 0.55;
}
.name {
  flex: 1 1 auto;
  min-width: 0;
  font-size: 12.5px;
  color: var(--text-soft);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.row:hover .name,
.row.picked .name {
  color: var(--text-strong);
}
.time {
  flex-shrink: 0;
  font-family: var(--font-mono);
  font-size: 11.5px;
  color: var(--text-faint);
  white-space: nowrap;
}
/* A past Claude session's chat, in its time's place while the row is under the pointer or picked. */
.to-chat {
  display: none;
  flex-shrink: 0;
  width: 22px;
  height: 22px;
  margin-right: -6px;
  align-items: center;
  justify-content: center;
  padding: 0;
  border: 0;
  border-radius: 5px;
  background: transparent;
  color: var(--text-muted);
}
.to-chat:hover {
  background: var(--bg-control-hover);
  color: var(--text-strong);
}
.row:hover .to-chat,
.row.picked .to-chat {
  display: inline-flex;
}
.row:hover .time.swaps,
.row.picked .time.swaps {
  display: none;
}
.where {
  flex-shrink: 1;
  min-width: 0;
  max-width: 45%;
  display: inline-flex;
  align-items: center;
  gap: 6px;
  font-size: 11.5px;
  color: var(--text-faint);
}
.where-text {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.error {
  flex-shrink: 1;
  min-width: 0;
  max-width: 55%;
  font-size: 11.5px;
  color: var(--crash-text);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

/* A narrow panel's, in the top layer (lib/hud/lift): over the right side of the panel's body it
   stands in (its frame, lib/hud/follow), where it stood. */
.history.overlay[popover] {
  margin: 0;
  color: var(--text);
}

.history.overlay:popover-open {
  inset: auto;
  top: calc(var(--fy) + 6px);
  bottom: calc(var(--fb) + 20px);
  right: calc(var(--fr) + 20px);
  height: auto;
  width: min(var(--history-width, 296px), var(--fw) - 80px);
}

/* While the HUD kit draws (lib/hud, `h-gl` on the root), the column beside the terminal is its
   sheet and a narrow panel's its window pane: the overlay's ground, the search's ground and frame,
   a row's hover and the session picked are drawn by it. */
:root.h-gl .history.overlay {
  border-color: transparent;
  background: transparent;
  box-shadow: none;
  -webkit-backdrop-filter: none;
  backdrop-filter: none;
}

:root.h-gl .history .search {
  background: transparent;
  border-color: transparent;
}

:root.h-gl .history .row:hover,
:root.h-gl[data-surface][data-theme] .history .row.picked {
  background: transparent;
  box-shadow: none;
}
</style>
