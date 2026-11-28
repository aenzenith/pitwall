<script lang="ts">
import { ref } from "vue";

import type { Filter } from "../lib/sessions";
import type { Agent } from "../lib/types";

/** The filter tab, the project picked (null: every project, as the app opens on) and the agent
 * picked (null: every agent): kept while the app runs, never stored. */
const filter = ref<Filter>("all");
const scope = ref<string | null>(null);
const agentScope = ref<Agent | null>(null);

/** Which of the user's shelves the list shows (O10): every session but the archived ones, the
 * unread, the archived, or one group's. Kept while the app runs, never stored. */
type Shelf = "all" | "unread" | "archived" | `group:${string}`;
const shelf = ref<Shelf>("all");
</script>

<script setup lang="ts">
import { computed, onMounted, watch } from "vue";

import AgentMark from "../components/AgentMark.vue";
import Icon from "../components/Icon.vue";
import PeriodPicker from "../components/PeriodPicker.vue";
import ProjectPicker from "../components/ProjectPicker.vue";
import Spinner from "../components/Spinner.vue";
import { agentName, agentOn, agentsOn, multiAgent } from "../lib/agents";
import { opensChat, startChat } from "../lib/chat/open";
import { agentsTab } from "../lib/format";
import { t, type Key } from "../lib/i18n";
import { useNativeMenu, type MenuEntry } from "../lib/nativeMenu";
import { openInPanel, panelTyping, usePanelFollow } from "../lib/panel";
import { dragRegion } from "../lib/platform";
import { messageState, useLastMessage } from "../lib/lastMessage";
import { ALL, dayLong, type Period } from "../lib/period";
import { bringKeys, FILTERS, finishedWaits, keepOrder, layout, matches, othersWaiting, resumeCommand, sectionOf, sessionTerminal, sessionWaits, type Layout } from "../lib/sessions";
import { addGroup, archivedIds, groupOf, loadSessionsMeta, markOpened, patchSessionsMeta, sessionGroups, sessionsMeta, unreadIds } from "../lib/sessionsMeta";
import { api, loadSessions, now, sessions, snapshot, today, visible } from "../lib/store";
import { tabKey } from "../lib/tabs";
import { sessionsOpenInChat } from "../lib/terminalSettings";
import type { SessionRow, SessionsView } from "../lib/types";
import GroupNameDialog from "./sessions/GroupNameDialog.vue";
import SessionDetail from "./sessions/SessionDetail.vue";
import SessionList from "./sessions/SessionList.vue";
import SessionNotice from "./sessions/SessionNotice.vue";

/** Every Claude Code session today, live (and every Codex session, while Codex is on: counts and
 * sections hold both, an agent picked beside the project narrows them); or, looking back, those of
 * an earlier day or of every day there is something kept of. `claudeProject`: where "Open a Claude terminal" would open one
 * (the project list's selection), if anywhere. */
defineProps<{ claudeProject: string | null }>();
const emit = defineEmits<{ openProject: [path: string]; openSettings: []; openClaude: [] }>();

/** The least an action's spinner shows, so one the core answers at once still shows. */
const MIN_SPIN_MS = 400;

/* ---------- which days ---------- */

/** The days shown: today (null), an earlier day, or every day. Today again each time the page
 * opens. */
const period = ref<Period>(null);

/** The shown days' sessions as the core last told them (`claude_history`), each an ended row;
 * null until it has. The last answer stays while the next is on its way. */
const history = ref<SessionsView | null>(null);
let asked = 0;

async function loadHistory(): Promise<void> {
  const wanted = period.value;
  if (wanted === null) return;
  const ask = ++asked;
  let found: SessionsView;
  try {
    found = await api.claudeHistory(wanted);
  } catch {
    // A core that can't tell them shows none.
    found = { now: Date.now(), hook: true, sessions: [], unlisted: 0 };
  }
  if (ask === asked) history.value = found;
}

watch(period, () => void loadHistory());
// Past midnight the earlier days are one more.
watch(today, () => void loadHistory());

// Back on screen, a fresh look: a day's sessions grow while Claude Code writes its logs.
watch(visible, (on) => {
  if (on) void loadHistory();
});

/** A session's time in the days before today and its time today, added up. The hours they were made
 * of are left out, as several days don't share a day's axis. */
function summed(before: SessionRow["today"], day: SessionRow["today"]): SessionRow["today"] {
  if (!before && !day) return null;
  return { work: (before?.work ?? 0) + (day?.work ?? 0), wait: (before?.wait ?? 0) + (day?.wait ?? 0), turns: (before?.turns ?? 0) + (day?.turns ?? 0), spans: [] };
}

/**
 * What the page shows. Today: the live sessions. Looking back: the shown days' sessions, each as
 * it stands now when it is still among the live ones (its hours stay the shown day's). With every
 * day's, a session's time is the earlier days' as the core summed them and today's from its live
 * row, which goes on counting; the live ones the core has nothing kept of yet come too. Tokens are
 * today's alone, so they are left out looking back.
 */
const view = computed<SessionsView | null>(() => {
  const live = sessions.value;
  if (period.value === null) return live;
  const past = history.value;
  if (!past) return null;

  const every = period.value === ALL;
  const current = new Map((live?.sessions ?? []).map((row) => [row.id, row]));
  const rows = past.sessions.map((row) => {
    const open = current.get(row.id);
    return open ? { ...open, today: every ? summed(row.today, open.today) : row.today, spend: null } : row;
  });
  if (every) {
    const known = new Set(rows.map((row) => row.id));
    rows.push(...(live?.sessions ?? []).filter((row) => !known.has(row.id)).map((row) => ({ ...row, today: summed(null, row.today), spend: null })));
  }
  return { now: past.now, hook: live?.hook ?? past.hook, sessions: rows, unlisted: rows.filter((row) => row.path === null).length };
});
const all = computed(() => view.value?.sessions ?? []);
const byId = computed(() => new Map(all.value.map((row) => [row.id, row])));

/* ---------- what the list shows ---------- */

const projects = computed(() => snapshot.value?.projects ?? []);

// A project taken off the list leaves every project's sessions.
watch(
  projects,
  (list) => {
    if (snapshot.value && scope.value && !list.some((p) => p.path === scope.value)) scope.value = null;
  },
  { immediate: true },
);

/** What Claude waits on you with in each project (a finished turn not seen yet, a question, a
 * permission prompt): the picker marks those projects with Claude's dot. Picking one marks nothing
 * seen: that stays the row's to do. */
const waits = computed(() => sessionWaits(all.value));

/** The agent picked, while there are agents to pick from (more than one on, the one picked among
 * them). */
const agentShown = computed<Agent | null>(() => (multiAgent.value && agentScope.value && agentsOn.value.includes(agentScope.value) ? agentScope.value : null));

/** The agent filter's menu, under its button: every agent, then each one that is on. */
function agentMenu(event: MouseEvent): void {
  const box = (event.currentTarget as HTMLElement).getBoundingClientRect();
  void menu.popup({ clientX: box.left, clientY: box.bottom + 4 }, [
    { text: t("sessions.filter.allAgents"), checked: agentShown.value === null, action: () => (agentScope.value = null) },
    "separator",
    ...agentsOn.value.map((agent) => ({ text: agentName(agent), checked: agentShown.value === agent, action: () => (agentScope.value = agent) })),
  ]);
}

const query = ref("");
const q = computed(() => query.value.trim().toLowerCase());
/** The sessions the project and the agent picked and the search leave, the listed projects' alone
 * (a folder outside them has none here); the shelves pick from these. */
const scoped = computed(() =>
  all.value.filter((row) => (scope.value ? row.path === scope.value : row.path !== null) && (!agentShown.value || row.agent === agentShown.value) && matches(row, q.value)),
);

/** The group the shelf shows, while it is there. */
const shelfGroup = computed(() => (shelf.value.startsWith("group:") ? (sessionGroups.value.find((group) => `group:${group.id}` === shelf.value) ?? null) : null));

// A group deleted (here or from another page) leaves its shelf for every session.
watch(
  [sessionsMeta, shelf],
  () => {
    if (sessionsMeta.value && shelf.value.startsWith("group:") && !shelfGroup.value) shelf.value = "all";
  },
  { immediate: true },
);

/** On `on`'s shelf: an archived session only on the archive's. */
function onShelf(row: SessionRow, on: Shelf): boolean {
  const archived = archivedIds.value.has(row.id);
  if (on === "archived") return archived;
  if (archived) return false;
  if (on === "unread") return unreadIds.value.has(row.id);
  if (on === "all") return true;
  return sessionGroups.value.some((group) => `group:${group.id}` === on && group.sessions.includes(row.id));
}

/** The sessions of the shelf shown; the tabs pick from these. */
const pool = computed(() => scoped.value.filter((row) => onShelf(row, shelf.value)));

const counts = computed(() => {
  const found: Record<Filter, number> = { all: pool.value.length, waiting: 0, working: 0, ended: 0 };
  for (const row of pool.value) {
    const section = sectionOf(row);
    if (section === "waiting" || section === "working" || section === "ended") found[section]++;
  }
  return found;
});

const current = computed(() => FILTERS.find((f) => f.id === filter.value) ?? FILTERS[0]);
/** A tab's name; looking back, the ended ones didn't end today. */
const filterLabel = (f: (typeof FILTERS)[number]): string => t(f.id === "ended" && period.value !== null ? "sessions.filter.endedPast" : f.label);
/** The user's groups are sections of their own, before the states, but on a group's own shelf. */
const fresh = computed(() => layout(pool.value, current.value.sections, shelf.value === "all" || shelf.value === "unread" ? sessionGroups.value : []));

/**
 * While the pointer or the keyboard is on the list, rows keep their places (lib/sessions:
 * keepOrder): a session that changes state stays put until the list is let go. So it is while the
 * keyboard is in the terminal panel: answered there, the session stays selected even when it
 * leaves the filter.
 */
const holding = ref(false);
const frozen = ref<Layout | null>(null);
const shown = computed<Layout>(() => (holding.value && frozen.value ? keepOrder(frozen.value, fresh.value, new Set(pool.value.map((row) => row.id))) : fresh.value));

const held = { list: false, terminal: false };

function hold(by: keyof typeof held, on: boolean): void {
  held[by] = on;
  holding.value = held.list || held.terminal;
  frozen.value = holding.value ? (frozen.value ?? fresh.value) : null;
}

// A new filter, project, agent, shelf or search is a new list: its order is taken as it stands. So
// is a session archived, marked or moved into a group: what the user did shows at once.
watch([filter, q, scope, agentShown, shelf, sessionsMeta], () => {
  if (holding.value) frozen.value = fresh.value;
});

/* ---------- selection ---------- */

const selectedId = ref<string | null>(null);
const shownIds = computed(() => shown.value.flatMap((group) => group.ids));

watch(
  shownIds,
  (ids) => {
    if (!selectedId.value || !ids.includes(selectedId.value)) selectedId.value = ids[0] ?? null;
  },
  { immediate: true },
);

const selected = computed(() => (selectedId.value ? (byId.value.get(selectedId.value) ?? null) : null));

/** The selected session's project's other sessions waiting on you: marking it seen clears them too. */
const others = computed(() => (selected.value ? othersWaiting(selected.value, all.value) : 0));

/** What Claude last said in the selected session: its details show it. */
const lastMessage = useLastMessage(
  () => selected.value?.id ?? null,
  () => messageState(selected.value, now.value),
);

/** ↓ in the search box goes on to the selected row. */
function focusSelected(): void {
  document.querySelector<HTMLElement>('.sessions [data-path][tabindex="0"]')?.focus();
}

/** The tabs are one Tab stop: ←/→ (Home, End) pick and focus the next. */
function onTabKey(event: KeyboardEvent, at: number): void {
  const next = tabKey(event, FILTERS.length, at);
  if (next !== null) filter.value = FILTERS[next].id;
}

/* ---------- actions ---------- */

/** The session on its way up: nothing else is brought up meanwhile. */
const pending = ref<string | null>(null);

/** Where it runs: its tab or window comes up; one that has ended or just stopped opens again in a
 * Pitwall terminal, which shows in the terminal panel. */
async function bringUp(id: string): Promise<void> {
  const row = byId.value.get(id);
  if (!row || pending.value) return;
  pending.value = id;
  const started = Date.now();
  const opened = await api.revealClaude(row.path ?? row.folder, row.id).then(
    () => true,
    () => false,
  );
  if (opened) void markOpened(id);
  const rest = MIN_SPIN_MS - (Date.now() - started);
  if (rest > 0) await new Promise((resolve) => window.setTimeout(resolve, rest));
  pending.value = null;
}

/** A Claude session of a listed project that runs nowhere can go on in a chat: ended, or its process
 * gone while its row isn't ended yet (`running` not true; the core opens it again, `liveness`). */
function chattable(row: SessionRow): boolean {
  return row.agent === "claude" && row.path !== null && agentOn("claude") && (row.phase === "ended" || row.running !== true);
}

/** The session whose chat is on its way. */
const chatting = ref<string | null>(null);

/** "Sohbette aç": the session goes on in a chat in Pitwall's terminal panel (lib/chat/open asks
 * what it must first: the project's trust, where it runs when it runs after all). */
async function openInChat(id: string): Promise<void> {
  const row = byId.value.get(id);
  if (!row?.path || !chattable(row) || chatting.value) return;
  chatting.value = id;
  const started = Date.now();
  try {
    if (await startChat(row.path, { session: row.id })) void markOpened(id);
  } finally {
    const rest = MIN_SPIN_MS - (Date.now() - started);
    if (rest > 0) await new Promise((resolve) => window.setTimeout(resolve, rest));
    chatting.value = null;
  }
}

/** A double click or ↵ on a row: an ended Claude session goes on in a chat while Settings ›
 * Terminal says so; any other is brought up where it runs, or opened again in the terminal. */
function openRow(id: string): void {
  const row = byId.value.get(id);
  if (row && chattable(row) && sessionsOpenInChat()) void openInChat(id);
  else void bringUp(id);
}

/** Seen is kept per project: what Claude finished there counts as seen; an open question or
 * permission prompt keeps waiting. */
function markSeen(id: string): void {
  const row = byId.value.get(id);
  if (row && finishedWaits(row, all.value)) void api.markSeen(row.path ?? row.folder).catch(() => undefined);
}

function openProject(id: string): void {
  const path = byId.value.get(id)?.path;
  if (path) emit("openProject", path);
}

function copyResume(id: string): void {
  const row = byId.value.get(id);
  if (row) void api.copyText(resumeCommand(row));
}

const menu = useNativeMenu();

/** Right-click on a session: the native menu with what the row can do. */
function rowMenu(event: MouseEvent, id: string): void {
  const row = byId.value.get(id);
  if (!row) return;
  const unread = unreadIds.value.has(id);
  const archived = archivedIds.value.has(id);
  const inGroup = groupOf(id);
  const chat: MenuEntry[] = chattable(row) ? [{ text: t("chatSurface.openInChat"), enabled: !chatting.value, action: () => void openInChat(id) }] : [];
  void menu.popup(event, [
    { text: t(bringKeys(row).label), action: () => void bringUp(id) },
    ...chat,
    { text: t("sessions.menu.markSeen", { project: row.project }), enabled: finishedWaits(row, all.value), action: () => markSeen(id) },
    { text: t("sessions.copyResume"), action: () => copyResume(id) },
    "separator",
    { text: t(unread ? "chatSurface.sessions.markRead" : "chatSurface.sessions.markUnread"), action: () => void patchSessionsMeta({ unread: [id], on: !unread }) },
    { text: t(archived ? "chatSurface.sessions.unarchive" : "chatSurface.sessions.archive"), action: () => void patchSessionsMeta({ archive: [id], on: !archived }) },
    {
      text: t("chatSurface.groups.moveTo"),
      items: [
        ...sessionGroups.value.map((group) => ({ text: group.name, checked: inGroup?.id === group.id, action: () => void patchSessionsMeta({ move: [id], to: group.id }) })),
        ...(sessionGroups.value.length ? ["separator" as const] : []),
        { text: t("chatSurface.groups.new"), action: () => (naming.value = { group: null, take: [id] }) },
        { text: t("chatSurface.groups.takeOut"), enabled: !!inGroup, action: () => void patchSessionsMeta({ move: [id], to: null }) },
      ],
    },
    "separator",
    { text: t("sessions.openProject"), action: () => openProject(id) },
  ]);
}

/* ---------- the user's shelves and groups ---------- */

/** A shelf's name, as its button and menu say it. */
function shelfName(on: Shelf): string {
  if (on === "all") return t("chatSurface.shelf.all");
  if (on === "unread") return t("chatSurface.shelf.unread");
  if (on === "archived") return t("chatSurface.shelf.archived");
  return sessionGroups.value.find((group) => `group:${group.id}` === on)?.name ?? "";
}

/** The shelf's menu, under its button: every shelf with how many sessions it holds of the project,
 * agent and search picked; then a new group, and the group shown's own. */
function shelfMenu(event: MouseEvent): void {
  const box = (event.currentTarget as HTMLElement).getBoundingClientRect();
  const entry = (on: Shelf): MenuEntry => {
    const count = on === "all" ? 0 : scoped.value.filter((row) => onShelf(row, on)).length;
    const name = shelfName(on);
    return { text: count ? t("chatSurface.shelf.counted", { name, count }) : name, checked: shelf.value === on, action: () => (shelf.value = on) };
  };
  const group = shelfGroup.value;
  void menu.popup({ clientX: box.left, clientY: box.bottom + 4 }, [
    entry("all"),
    entry("unread"),
    entry("archived"),
    ...(sessionGroups.value.length ? ["separator" as const, ...sessionGroups.value.map((each) => entry(`group:${each.id}`))] : []),
    "separator",
    { text: t("chatSurface.groups.new"), action: () => (naming.value = { group: null, take: [] }) },
    ...(group
      ? [
          { text: t("chatSurface.groups.rename", { name: group.name }), action: () => (naming.value = { group: { id: group.id, name: group.name }, take: [] }) },
          { text: t("chatSurface.groups.delete", { name: group.name }), action: () => void patchSessionsMeta({ ungroup: group.id }) },
        ]
      : []),
  ]);
}

/** A right-click on a group's name in the list: its shelf, its name, its end (the sessions stay). */
function groupMenu(event: MouseEvent, id: string): void {
  const group = sessionGroups.value.find((each) => each.id === id);
  if (!group) return;
  void menu.popup(event, [
    { text: t("chatSurface.groups.showOnly"), action: () => (shelf.value = `group:${id}`) },
    "separator",
    { text: t("chatSurface.groups.rename", { name: group.name }), action: () => (naming.value = { group: { id, name: group.name }, take: [] }) },
    { text: t("chatSurface.groups.delete", { name: group.name }), action: () => void patchSessionsMeta({ ungroup: id }) },
  ]);
}

/** The group being named: a new one (`group` null, `take` the sessions it takes in at once) or one
 * renamed. */
const naming = ref<{ group: { id: string; name: string } | null; take: string[] } | null>(null);

async function saveGroup(name: string): Promise<void> {
  const asked = naming.value;
  if (!asked) return;
  if (asked.group) {
    await patchSessionsMeta({ group: { id: asked.group.id, name } });
    return;
  }
  const id = await addGroup(name);
  if (!id) return;
  if (asked.take.length) await patchSessionsMeta({ move: asked.take, to: id });
  // Made from the shelf's menu, it is the shelf shown: an empty one says how it fills.
  else shelf.value = `group:${id}`;
}

/* ---------- text ---------- */

/** The project picked, while it is listed. */
const project = computed(() => (scope.value ? (projects.value.find((p) => p.path === scope.value) ?? null) : null));

/** Whose sessions the page holds: Claude's alone, as it always did; Codex's alone; or more than
 * one agent's. */
const whose = computed<"claude" | "codex" | "agents">(() => {
  const on = agentsOn.value;
  return on.length > 1 ? "agents" : on[0] === "codex" ? "codex" : "claude";
});

/** A text of the page in the words for whose sessions it holds: `key` for Claude's, its `.codex`
 * and `.agents` variants for the others. */
function whoseKey(key: "sessions.loading" | "sessions.empty.title" | "sessions.empty.titlePast" | "sessions.empty.titleAll" | "sessions.empty.body" | "sessions.empty.bodyPast"): Key {
  return whose.value === "claude" ? key : `${key}.${whose.value}`;
}

const subtitle = computed(() => {
  const where = project.value?.name ?? t("sessions.everyProject");
  const on = period.value === null ? null : period.value === ALL ? t("period.all") : dayLong(period.value);
  // Read from the logs: Claude's state, without its hook.
  const logs = view.value && !view.value.hook && agentOn("claude");
  if (whose.value === "claude") {
    if (on !== null) return t("sessions.subtitleOn", { scope: where, when: on });
    return t(logs ? "sessions.subtitleLogs" : "sessions.subtitle", { scope: where });
  }
  // The agents by their names, the one picked alone.
  const agents = (agentShown.value ? [agentShown.value] : agentsOn.value).map(agentName).join(", ");
  if (on !== null) return t("sessions.subtitleOnAgents", { agents, scope: where, when: on });
  return t(logs ? "sessions.subtitleLogsAgents" : "sessions.subtitleAgents", { agents, scope: where });
});

/** No session at all in the days shown. */
const emptyTitle = computed<Key>(() => whoseKey(period.value === null ? "sessions.empty.title" : period.value === ALL ? "sessions.empty.titleAll" : "sessions.empty.titlePast"));

const noneText = computed(() => {
  if (q.value) return t("sessions.none.search");
  if (shelf.value !== "all" && filter.value === "all") {
    if (shelf.value === "unread") return t("chatSurface.shelf.noneUnread");
    if (shelf.value === "archived") return t("chatSurface.shelf.noneArchived");
    return t("chatSurface.shelf.noneGroup");
  }
  switch (filter.value) {
    case "waiting":
      return t("sessions.none.waiting");
    case "working":
      return t("sessions.none.working");
    case "ended":
      return t(period.value === null ? "sessions.none.ended" : "sessions.none.endedPast");
    default:
      if (project.value) return t(period.value === null ? "sessions.none.project" : "sessions.none.projectPast", { project: project.value.name });
      return t(period.value === null ? "sessions.none.listed" : "sessions.none.listedPast");
  }
});

/** The sessions in folders outside the listed projects are left out: how many, under every
 * project's (a project picked says whose are shown). */
const hiddenText = computed(() => {
  const count = scope.value ? 0 : all.value.filter((row) => row.path === null).length;
  return count ? t("sessions.hiddenCount", { count }) : "";
});

/* ---------- the terminals ---------- */

/**
 * The terminal panel under the page (TerminalPanel) follows it: the project picked, else the
 * selected session's; a session running in one of its tabs, that tab, without the keyboard. While
 * the keyboard is in the panel it keeps its project and tab, and the list keeps its order (`hold`):
 * nothing moves under what is typed.
 */
const panelOf = computed(() => scope.value ?? selected.value?.path ?? null);
const panelName = computed(() => projects.value.find((p) => p.path === panelOf.value)?.name ?? null);

watch(panelTyping, (on) => hold("terminal", on));

/** The tab the selected session runs in, when it is one of that project's. */
const sessionTab = computed(() => {
  const row = selected.value;
  const project = projects.value.find((p) => p.path === panelOf.value);
  return row && project ? (sessionTerminal(row, [project])?.id ?? null) : null;
});

// Another session selected, another project picked, or the session's tab opened (reopened): that
// project and tab. Not each time the project's state comes again: a tab picked by hand stays while
// the selection does.
usePanelFollow(() => (panelOf.value ? { path: panelOf.value, tab: sessionTab.value } : null));

/** The empty page's "Open a Claude terminal": in the page's project when there is one, else in
 * the project selected in the list (WindowApp). */
function openClaude(): void {
  const path = panelOf.value;
  if (path) openInPanel(path, true);
  else emit("openClaude");
}

/* ---------- life ---------- */

// The core pushes every change (`sessions`) once asked, while the window is on screen; on
// opening, a fresh look (back on screen, the window asks: WindowApp).
onMounted(() => {
  void loadSessions();
  void loadSessionsMeta();
});
</script>

<template>
  <div class="sessions">
    <main class="column">
      <!-- Its heading and free space drag the window; the days and the search box stay clickable. -->
      <header class="bar" :data-tauri-drag-region="dragRegion">
        <div class="heading">
          <span class="title">{{ t("sessions.title") }}</span>
          <span class="subtitle">{{ subtitle }}</span>
        </div>
        <PeriodPicker v-model="period" />
        <label class="sr-only" for="session-search">{{ t("sessions.search") }}</label>
        <input id="session-search" v-model="query" type="search" :placeholder="t('sessions.search')" @keydown.down.prevent="focusSelected" />
      </header>

      <!-- The list's filters, level with the details' header line (56 + 44 = 100px). -->
      <div :class="['filters', { paired: multiAgent }]">
        <div role="tablist" class="tabs" :aria-label="t('sessions.filters')">
          <button
            v-for="(f, i) in FILTERS"
            :key="f.id"
            type="button"
            role="tab"
            :aria-selected="filter === f.id"
            :tabindex="filter === f.id ? 0 : -1"
            :class="{ on: filter === f.id }"
            :title="filterLabel(f)"
            @click="filter = f.id"
            @keydown="onTabKey($event, i)"
          >
            <span v-if="f.id !== 'all'" :class="['tab-mark', f.id]" aria-hidden="true"></span>
            <span :class="['tab-label', { markable: f.id !== 'all' }]">{{ filterLabel(f) }}</span>
            <span v-if="view" :class="['tab-count', { hot: f.id === 'waiting' && counts.waiting > 0, total: f.id === 'all' }]">{{ counts[f.id] }}</span>
          </button>
        </div>
        <!-- The user's shelves beside the states: the archive, the unread, a group. Its mark alone
             while every session shows. -->
        <button
          type="button"
          :class="['shelf-pick', { on: shelf !== 'all' }]"
          aria-haspopup="menu"
          :aria-label="t('chatSurface.shelf.label')"
          :title="shelf === 'all' ? t('chatSurface.shelf.label') : shelfName(shelf)"
          @click="shelfMenu"
        >
          <Icon name="filter" :size="12" />
          <span v-if="shelf !== 'all'" class="shelf-text">{{ shelfName(shelf) }}</span>
        </button>
        <!-- Beside the projects: whose sessions, while more than one agent is on. -->
        <button v-if="multiAgent" type="button" class="agent-pick" aria-haspopup="menu" :aria-label="t('sessions.filter.agentLabel')" :title="t('sessions.filter.agentLabel')" @click="agentMenu">
          <AgentMark v-if="agentShown" :agent="agentShown" :size="12" />
          <span v-else class="agent-pick-every"><AgentMark v-for="each in agentsOn" :key="each" :agent="each" :size="12" /></span>
          <span class="agent-pick-text">{{ agentShown ? agentName(agentShown) : t("sessions.filter.allAgents") }}</span>
          <Icon name="chevron-down" :size="11" class="agent-pick-more" />
        </button>
        <ProjectPicker :class="['picker', { paired: multiAgent }]" :projects="projects" :scope="scope" :waits="waits" label="sessions.pickerLabel" @pick="scope = $event" />
      </div>

      <!-- Only the list scrolls, never the window. -->
      <div class="scroll">
        <div class="content">
          <SessionNotice v-if="view && !view.hook && agentOn('claude')" :tag="t('sessions.noHook.tag')" :title="t('sessions.noHook.title')">
            {{ t(agentsTab ? "sessions.noHook.body.agents" : "sessions.noHook.body") }}
            <template #action>
              <button type="button" class="control" @click="emit('openSettings')">{{ t("settings.addHook") }}</button>
            </template>
          </SessionNotice>

          <div v-if="!view" class="loading" role="status">
            <Spinner />
            <span>{{ t(whoseKey("sessions.loading")) }}</span>
          </div>

          <SessionNotice v-else-if="!all.length" :tag="t('sessions.empty.tag')" :title="t(emptyTitle)">
            {{ t(whoseKey(period === null ? "sessions.empty.body" : "sessions.empty.bodyPast")) }}
            <template v-if="(panelName || claudeProject) && period === null" #action>
              <!-- A chat while Settings › Claude says Claude opens in one (TerminalPanel: openAgent). -->
              <button
                type="button"
                class="control"
                :title="t(opensChat() ? 'chatSurface.sessions.openChatTitle' : 'sessions.empty.openClaudeTitle', { project: panelName ?? claudeProject ?? '' })"
                @click="openClaude"
              >
                {{ t(opensChat() ? "chatSurface.sessions.openChat" : "sessions.empty.openClaude") }}
              </button>
            </template>
          </SessionNotice>

          <template v-else>
            <SessionList
              v-if="shown.length"
              :layout="shown"
              :rows="byId"
              :selected="selectedId"
              :now="now"
              :label="filterLabel(current)"
              :plain="period !== null"
              :unread="unreadIds"
              @select="selectedId = $event"
              @bring-up="openRow"
              @mark-seen="markSeen"
              @open-project="openProject"
              @copy="copyResume"
              @menu="rowMenu"
              @group-menu="groupMenu"
              @hold="hold('list', $event)"
            />
            <p v-else class="none">{{ noneText }}</p>
          </template>

          <p v-if="hiddenText" class="hidden-note">{{ hiddenText }}</p>
        </div>
      </div>

    </main>

    <SessionDetail
      v-if="selected"
      :row="selected"
      :rows="all"
      :now="now"
      :others="others"
      :last-message="lastMessage"
      :period="period"
      :chat="chattable(selected)"
      :chat-busy="chatting === selected.id"
      @mark-seen="markSeen(selected.id)"
      @chat="openInChat(selected.id)"
    />
    <!-- Nothing to show: the panel stays blank but keeps its place, so the layout never jumps. -->
    <section v-else class="detail-empty" :aria-label="t('sessions.details')"></section>

    <GroupNameDialog v-if="naming" :name="naming.group?.name ?? null" :count="naming.take.length" @save="saveGroup" @close="naming = null" />
  </div>
</template>

<style scoped>
.sessions {
  flex-grow: 1;
  min-width: 0;
  display: flex;
  overflow: clip;
}

.column {
  flex-grow: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  overflow: clip;
}

/* As tall as the projects toolbar, so switching never moves the title; no line under it: the
   filters below belong to the same head. */
.bar {
  height: 56px;
  flex-shrink: 0;
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 0 20px;
  container-type: inline-size;
}

/* Without room for the days' tabs beside the search, one button holds them (PeriodPicker). */
@container (max-width: 760px) {
  .bar :deep(.period-full) {
    display: none;
  }

  .bar :deep(.period-compact) {
    display: inline-flex;
  }
}

.heading {
  flex-grow: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 1px;
}

.title {
  font-size: 15px;
  font-weight: 600;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.subtitle {
  height: 16px;
  font-size: 12px;
  line-height: 16px;
  color: var(--text-subtle);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

input[type="search"] {
  width: 220px;
  min-width: 110px;
  flex-shrink: 1;
  height: 30px;
  padding: 0 10px;
  border: 1px solid var(--line-strong);
  border-radius: var(--radius-control);
  background: var(--bg-input);
  color: var(--text);
  font: inherit;
  font-size: 13px;
}

input[type="search"]::placeholder {
  color: var(--text-faint);
}

/* With the bar above, as tall as the details' head (100px), so their lines meet. */
.filters {
  height: 44px;
  flex-shrink: 0;
  display: flex;
  align-items: center;
  gap: 12px;
  /* Room below, so the tabs sit closer to the title than to the list. */
  padding: 0 20px 8px;
  border-bottom: 1px solid var(--line-soft);
  container-type: inline-size;
}

.tabs {
  display: flex;
  min-width: 0;
  gap: 4px;
}

/* In a narrow list a tab's name gives way; a state's count never does. */
.tabs button {
  height: 28px;
  min-width: 0;
  display: inline-flex;
  align-items: center;
  gap: 8px;
  padding: 0 8px 0 12px;
  border: 0;
  border-radius: 7px;
  background: transparent;
  font-size: 13px;
  color: var(--text-subtle);
}

.tabs button:hover:not(.on) {
  background: var(--bg-row-hover);
  color: var(--text-muted);
}

.tabs button.on {
  background: var(--bg-lit);
  color: var(--text-strong);
}

/* The tab shown, on the night's road (styles/night.css): a faint fill in a hairline, as a selected row. */
:root[data-surface="main"][data-theme="dark"] .tabs button.on {
  box-shadow: inset 0 0 0 1px var(--line-selected);
}

.tab-label {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
}

/* In a list without room for them beside the project picker, the tabs but "All" show the rows'
   marks in place of their names (still their tooltips, and read out): a filled dot waits, a ring
   works, a grey ring ended. */
.tab-mark {
  display: none;
  width: 8px;
  height: 8px;
  flex-shrink: 0;
  box-sizing: border-box;
  border-radius: 50%;
}

.tab-mark.waiting {
  background: var(--claude);
}

.tab-mark.working {
  border: 1.5px solid var(--claude);
}

.tab-mark.ended {
  width: 7px;
  height: 7px;
  border: 1.5px solid var(--idle-ring);
}

@container (max-width: 584px) {
  .tab-mark {
    display: inline-block;
  }

  .tab-label.markable {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
}

.tab-count {
  flex-shrink: 0;
  min-width: 20px;
  height: 18px;
  box-sizing: border-box;
  padding: 0 6px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border-radius: 9px;
  background: var(--bg-well);
  font-size: 11px;
  font-variant-numeric: tabular-nums;
  color: var(--text-faint);
}

.tabs button.on .tab-count {
  background: var(--bg-control-on);
  color: var(--text-muted);
}

.tab-count.hot,
.tabs button.on .tab-count.hot {
  background: var(--claude-well);
  color: var(--claude-text);
  font-weight: 600;
}

/* The shelves' button, one more of the tabs (their size, their look), but a menu: closer to them
   than the pickers are. A shelf's name gives way before a tab's does. */
.shelf-pick {
  flex-shrink: 1000;
  min-width: 28px;
  height: 28px;
  margin-left: -8px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  padding: 0 8px;
  border: 0;
  border-radius: 7px;
  background: transparent;
  font-size: 13px;
  color: var(--text-subtle);
  white-space: nowrap;
}

.shelf-pick svg {
  flex-shrink: 0;
}

.shelf-pick:hover:not(.on) {
  background: var(--bg-row-hover);
  color: var(--text-muted);
}

.shelf-pick.on {
  max-width: 160px;
  padding: 0 10px 0 8px;
  background: var(--bg-lit);
  color: var(--text-strong);
}

/* The shelf picked, on the night's road (styles/night.css): a faint fill in a hairline, as a selected row. */
:root[data-surface="main"][data-theme="dark"] .shelf-pick.on {
  box-shadow: inset 0 0 0 1px var(--line-selected);
}

.shelf-text {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
}

/* Where the tabs are their marks, the shelf is its mark too (lit while one is picked; its name in
   the tooltip). */
@container (max-width: 584px) {
  .shelf-text {
    display: none;
  }

  .shelf-pick.on {
    padding: 0 8px;
  }
}

/* At the window's narrowest with the agent filter too, it closes up so that "All" keeps its name. */
@container (max-width: 300px) {
  .filters.paired .shelf-pick {
    min-width: 20px;
    margin: 0 -4px 0 -8px;
    padding: 0 4px;
  }
}

/* The project picker, at the row's end: a long project name gives way before a tab's does, so
   much sooner that the tabs lose no part of a pixel (which would already cut a name short). */
.filters > .picker {
  margin-left: auto;
  flex-shrink: 100000;
}

/* The agent filter, as the project picker's button looks, the two side by side; its name gives
   way as the picker's does. */
.agent-pick {
  flex-shrink: 100000;
  min-width: 60px;
  display: inline-flex;
  align-items: center;
  gap: 7px;
  height: 30px;
  margin-left: auto;
  padding: 0 10px;
  border: 1px solid var(--line-strong);
  border-radius: var(--radius-control);
  background: var(--bg-control);
  font-size: 12px;
  color: var(--text-soft);
  white-space: nowrap;
}

.agent-pick:hover {
  background: var(--bg-control-on);
}

.agent-pick svg {
  flex-shrink: 0;
}

.agent-pick-text {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
}

/* Every agent's mark: only where the filter shows without its name. */
.agent-pick-every {
  display: none;
  gap: 3px;
}

/* With the agent filter beside it the row runs out of room sooner: the agent filter is its mark
   alone first (every agent's while it shows them all), then the picker its icon, so that the tabs
   keep their names as long as they do with one agent. */
@container (max-width: 700px) {
  .agent-pick-text,
  .agent-pick-more {
    display: none;
  }

  .agent-pick-every {
    display: inline-flex;
  }

  .agent-pick {
    flex-shrink: 0;
    min-width: 0;
    padding: 0 8px;
  }
}

@container (max-width: 620px) {
  .filters > .picker.paired {
    min-width: 0;
    flex-shrink: 0;
  }

  .filters > .picker.paired :deep(.ppick-text),
  .filters > .picker.paired :deep(.ppick-more) {
    display: none;
  }

  .filters > .picker.paired :deep(.ppick-every) {
    display: block;
  }

  .filters > .picker.paired :deep(.ppick-button) {
    padding: 0 8px;
  }
}

.filters > .picker.paired {
  margin-left: -4px;
}

/* Narrower: the picker is its icon alone (its name stays as its tooltip, and read out), so the
   tabs keep their room. */
@container (max-width: 388px) {
  .filters > .picker {
    min-width: 0;
    flex-shrink: 0;
  }

  .filters :deep(.ppick-text),
  .filters :deep(.ppick-more) {
    display: none;
  }

  .filters :deep(.ppick-every) {
    display: block;
  }

  .filters :deep(.ppick-button) {
    padding: 0 8px;
  }
}

/* The window at its narrowest: the tabs close up, and "All" lets its count go so that its name
   stays whole (the list shows them all anyway); the states keep their marks and counts. */
@container (max-width: 350px) {
  .tabs {
    gap: 2px;
  }

  .tabs button {
    padding: 0 6px;
    gap: 4px;
  }

  .tab-count.total {
    display: none;
  }
}

/* The same, that much sooner, with the agent filter beside the tabs. */
@container (max-width: 410px) {
  .filters.paired .tabs {
    gap: 2px;
  }

  .filters.paired .tabs button {
    padding: 0 6px;
    gap: 4px;
  }

  .filters.paired .tab-count.total {
    display: none;
  }
}

/* At the window's narrowest, with the agent filter too: the row closes up a little more, so that
   "All" keeps its name as it does with one agent. */
@container (max-width: 300px) {
  .filters.paired .tabs {
    gap: 1px;
    margin-right: -6px;
  }

  .filters.paired .tabs button {
    padding: 0 4px;
  }

  .agent-pick {
    padding: 0 6px;
  }

  .agent-pick-every {
    gap: 2px;
  }

  .filters > .picker.paired {
    margin-left: -8px;
  }

  .filters > .picker.paired :deep(.ppick-button) {
    padding: 0 6px;
  }
}

.scroll {
  flex: 1 1 auto;
  min-height: 0;
  overflow-x: hidden;
  overflow-y: auto;
  /* Room under the end for the terminal panel lying over the page (WindowApp: `--panel-over`). */
  padding-bottom: var(--panel-over, 0px);
  scroll-padding-bottom: var(--panel-over, 0px);
}
/* Its scrollbar ends where the panel begins: the list keeps its size, only the bar's track is
   shorter (WindowApp: `--panel-over`). */
.scroll::-webkit-scrollbar-track {
  margin-bottom: var(--panel-over, 0px);
}


.content {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 10px;
}

.control {
  height: 30px;
  padding: 0 12px;
  border: 1px solid var(--line-strong);
  border-radius: var(--radius-control);
  background: var(--bg-control);
  font-size: 13px;
}

.control:hover {
  background: var(--bg-control-hover);
}

.loading {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 10px;
  padding: 48px 0;
  color: var(--text-muted);
}

.none {
  margin: 0;
  padding: 40px 12px;
  text-align: center;
  color: var(--text-muted);
}

.hidden-note {
  margin: 0;
  padding: 6px 12px;
  font-size: 12px;
  line-height: 1.5;
  color: var(--text-subtle);
}

.detail-empty {
  width: 380px;
  flex-shrink: 0;
  background: var(--bg-detail);
  border-left: 1px solid var(--line);
}
</style>
