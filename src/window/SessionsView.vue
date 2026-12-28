<script lang="ts">
import { ref } from "vue";

import type { Filter } from "../lib/sessions";
import { agentOf, type Agent } from "../lib/types";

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
import { computed, onBeforeUnmount, onMounted, shallowRef, watch } from "vue";

import AgentMark from "../components/AgentMark.vue";
import Icon from "../components/Icon.vue";
import PeriodPicker from "../components/PeriodPicker.vue";
import ProjectPicker from "../components/ProjectPicker.vue";
import Spinner from "../components/Spinner.vue";
import { agentCan, agentInfo, agentName, agentOn, agentsOn, multiAgent } from "../lib/agents";
import { opensChat, startChat } from "../lib/chat/open";
import { clock } from "../lib/day";
import { agentKey, agentsTab, agoDays } from "../lib/format";
import { partOf } from "../lib/agentParts";
import { KIT } from "../lib/hud/kit";
import { t, type Key } from "../lib/i18n";
import { useNativeMenu, type MenuEntry } from "../lib/nativeMenu";
import { openInPanel, panelPath, panelTyping, usePanelFollow } from "../lib/panel";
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

/** The days picked: today (null), an earlier day, or every day. Today again each time the page
 * opens. */
const period = ref<Period>(null);

/** The days the page's sheets show, and their sessions as the core last told them
 * (`claude_history`, each an ended row; null for today, whose are the live ones). Another pick
 * keeps them on screen until its sessions are in; then the sheets turn over to them (`turnTo`). */
const shownPeriod = ref<Period>(null);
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
  if (ask !== asked || period.value !== wanted) return;
  // A fresh look at the days shown goes straight in; other days turn the sheets over.
  if (wanted === shownPeriod.value && !turn.running) history.value = found;
  else turnTo(wanted, found);
}

/* ---------- the sheets turning over to other days (the canvas's goDay) ---------- */

/** The list's sheet and the details' (the session's, else the empty one shown before any was). */
const column = ref<HTMLElement | null>(null);
const detail = ref<InstanceType<typeof SessionDetail> | null>(null);
const emptySheet = ref<HTMLElement | null>(null);

/** The turn under way: the days it puts in at its half (the latest asked for, until then), whether
 * it got there, and the days asked for after it, which turn the sheets again once it ends. */
const turn: { running: boolean; half: boolean; to: { period: Period; found: SessionsView | null } | null; then: { period: Period; found: SessionsView | null } | null } = {
  running: false,
  half: false,
  to: null,
  then: null,
};

/** Waiting longer than a second for the days picked: the heading says the sessions are being read,
 * while the sheets keep the days they show. */
const slow = ref(false);
let slowTimer = 0;

function stopWaiting(): void {
  window.clearTimeout(slowTimer);
  slow.value = false;
}

/** The days picked are in: the list's sheet turns over its middle (KIT.fold, 0.36 s) and the
 * details' with it (0.42 s), the new days put in at the list's half, as the canvas's goDay does.
 * Without the kit, or with reduced motion, they go straight in. */
function turnTo(days: Period, found: SessionsView | null): void {
  stopWaiting();
  const to = { period: days, found };
  if (turn.running) {
    if (turn.half) turn.then = to;
    else turn.to = to;
    return;
  }
  const put = (): void => {
    turn.half = true;
    const next = turn.to ?? to;
    if (next.period !== null) history.value = next.found;
    shownPeriod.value = next.period;
  };
  const el = column.value;
  if (!el || !KIT.started) {
    turn.to = to;
    put();
    turn.to = null;
    turn.half = false;
    return;
  }
  turn.running = true;
  turn.half = false;
  turn.to = to;
  if (detail.value) detail.value.turnDays(0.42);
  else if (emptySheet.value) KIT.fold(emptySheet.value, () => undefined, { dur: 0.42 });
  KIT.fold(el, put, {
    dur: 0.36,
    done: () => {
      turn.running = false;
      turn.half = false;
      turn.to = null;
      const then = turn.then;
      turn.then = null;
      if (!then) return;
      // A fresh look at the days it turned to goes straight in; other days turn the sheets again.
      if (then.period !== shownPeriod.value) turnTo(then.period, then.found);
      else if (then.period !== null) history.value = then.found;
    },
  });
}

watch(period, (days) => {
  stopWaiting();
  if (days === null) {
    // Today's are the live ones, here already.
    asked++;
    if (shownPeriod.value !== null || turn.running) turnTo(null, null);
    return;
  }
  if (days === shownPeriod.value && !turn.running) {
    // Back to the days shown before the others came: nothing turns.
    asked++;
    return;
  }
  slowTimer = window.setTimeout(() => {
    if (period.value !== shownPeriod.value && !turn.running) slow.value = true;
  }, 1000);
  void loadHistory();
});
// Past midnight the earlier days are one more.
watch(today, () => void loadHistory());

// Back on screen, a fresh look: a day's sessions grow while Claude Code writes its logs.
watch(visible, (on) => {
  if (on) void loadHistory();
});
onBeforeUnmount(() => window.clearTimeout(slowTimer));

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
  if (shownPeriod.value === null) return live;
  const past = history.value;
  if (!past) return null;

  const every = shownPeriod.value === ALL;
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

/** The hooks' last events under the filters (Settings' "The last event came…"): Claude while its
 * hook is in, Codex while it is found and its hook in; an agent never heard shows nothing. */
const hookLine = computed(() => {
  const shot = snapshot.value;
  if (!shot) return [];
  const line: { agent: Agent; at: number; quiet: number | null }[] = [];
  if (agentOn("claude") && shot.claudeHook && shot.claudeHeard) line.push({ agent: "claude", at: shot.claudeHeard, quiet: shot.claudeQuiet ?? null });
  const codex = agentInfo("codex");
  if (agentOn("codex") && codex?.found && codex.hook !== "missing" && shot.codexHeard) line.push({ agent: "codex", at: shot.codexHeard, quiet: null });
  return line;
});
/** How long a Silent turn has gone on, in minutes, as Settings counts it. */
function quietMinutes(since: number): number {
  return Math.max(1, Math.floor((now.value - since) / 60_000));
}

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
/** A listed project's session, or one of the projects folder's own (`Snapshot.root`), which is
 * followed and counted as a project's is; another folder's has none here. */
const listed = (row: SessionRow): boolean => row.path !== null || (!!snapshot.value?.root && row.folder === snapshot.value.root.path);
/** The sessions the project and the agent picked and the search leave; the shelves pick from
 * these. */
const scoped = computed(() =>
  all.value.filter((row) => (scope.value ? row.path === scope.value : listed(row)) && (!agentShown.value || row.agent === agentShown.value) && matches(row, q.value)),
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
const filterLabel = (f: (typeof FILTERS)[number]): string => t(f.id === "ended" && shownPeriod.value !== null ? "sessions.filter.endedPast" : f.label);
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

// A new filter, project, agent, shelf, search or days is a new list: its order is taken as it
// stands. So is a session archived, marked or moved into a group: what the user did shows at once.
watch([filter, q, scope, agentShown, shelf, sessionsMeta, shownPeriod], () => {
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

/** The session the details' sheet showed last: with none selected it stays, its face blank, so the
 * sheet turns over as one (the canvas's details) rather than giving way to another mid-turn. */
const lastShown = shallowRef<SessionRow | null>(null);
watch(
  selected,
  (row) => {
    if (row) lastShown.value = row;
  },
  { immediate: true },
);
const detailRow = computed(() => selected.value ?? lastShown.value);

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

/** A session of a listed project that runs nowhere can go on in a chat of its agent's: ended, or its process
 * gone while its row isn't ended yet (`running` not true; the core opens it again, `liveness`). */
function chattable(row: SessionRow): boolean {
  return row.path !== null && agentOn(row.agent) && agentCan(row.agent, "chat") && (row.phase === "ended" || row.running !== true);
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
    if (await startChat(row.path, { agent: row.agent, session: row.id })) void markOpened(id);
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
  if (row && chattable(row) && sessionsOpenInChat(row.agent)) void openInChat(id);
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
    { text: t("sessions.openProject"), enabled: row.path !== null, action: () => openProject(id) },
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
const whose = computed<Agent | "agents">(() => {
  const on = agentsOn.value;
  return on.length > 1 ? "agents" : agentOf(on[0]);
});

/** A text of the page in the words for whose sessions it holds: `key` for Claude's, its `.codex`
 * and `.agents` variants for the others. */
function whoseKey(key: "sessions.loading" | "sessions.empty.title" | "sessions.empty.titlePast" | "sessions.empty.titleAll" | "sessions.empty.body" | "sessions.empty.bodyPast"): Key {
  return whose.value === "agents" ? `${key}.agents` : agentKey(key, whose.value);
}

const subtitle = computed(() => {
  const where = project.value?.name ?? t("sessions.everyProject");
  const on = period.value === null ? null : period.value === ALL ? t("period.all") : dayLong(period.value);
  // Read from the logs: Claude's state, without its hook.
  const logs = view.value && !view.value.hook && agentOn("claude");
  // One agent's alone, Claude's: as it always was, naming no agent.
  if (whose.value !== "agents" && partOf(whose.value).bare) {
    if (on !== null) return t("sessions.subtitleOn", { scope: where, when: on });
    return t(logs ? "sessions.subtitleLogs" : "sessions.subtitle", { scope: where });
  }
  // The agents by their names, the one picked alone.
  const agents = (agentShown.value ? [agentShown.value] : agentsOn.value).map(agentName).join(", ");
  if (on !== null) return t("sessions.subtitleOnAgents", { agents, scope: where, when: on });
  return t(logs ? "sessions.subtitleLogsAgents" : "sessions.subtitleAgents", { agents, scope: where });
});

/** No session at all in the days shown. */
const emptyTitle = computed<Key>(() => whoseKey(shownPeriod.value === null ? "sessions.empty.title" : shownPeriod.value === ALL ? "sessions.empty.titleAll" : "sessions.empty.titlePast"));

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
      return t(shownPeriod.value === null ? "sessions.none.ended" : "sessions.none.endedPast");
    default:
      if (project.value) return t(shownPeriod.value === null ? "sessions.none.project" : "sessions.none.projectPast", { project: project.value.name });
      return t(shownPeriod.value === null ? "sessions.none.listed" : "sessions.none.listedPast");
  }
});

/** The sessions in folders outside the listed projects are left out: how many, under every
 * project's (a project picked says whose are shown). */
const hiddenText = computed(() => {
  const count = scope.value ? 0 : all.value.filter((row) => !listed(row)).length;
  return count ? t("sessions.hiddenCount", { count }) : "";
});

/* ---------- the terminals ---------- */

/**
 * The terminal panel under the page (TerminalPanel) follows the project picked in the page's
 * picker, never the session selected: a click on a session leaves the panel on the project it
 * shows. A session running in one of the tabs of the project the panel shows brings that tab up,
 * without the keyboard. While the keyboard is in the panel it keeps its project and tab, and the
 * list keeps its order (`hold`): nothing moves under what is typed.
 */
const panelOf = computed(() => scope.value);
const panelName = computed(() => projects.value.find((p) => p.path === panelOf.value)?.name ?? null);

watch(panelTyping, (on) => hold("terminal", on));

/** The project the panel shows (the page's pick, else where the panel already is) and the tab the
 * selected session runs in there, when it is one of that project's. */
const panelTarget = computed<{ path: string; tab: number | null } | null>(() => {
  const path = panelOf.value ?? panelPath.value;
  const project = path ? projects.value.find((p) => p.path === path) : undefined;
  const row = selected.value;
  const tab = row && project && row.path === project.path ? (sessionTerminal(row, [project])?.id ?? null) : null;
  if (panelOf.value) return { path: panelOf.value, tab };
  return path && tab !== null ? { path, tab } : null;
});

// Another project picked, another session selected that runs in a tab of the panel's project, or
// the session's tab opened (reopened): that project and tab. Not each time the project's state
// comes again: a tab picked by hand stays while the selection does.
usePanelFollow(() => panelTarget.value);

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
    <!-- Its heading and free space drag the window; the days and the search box stay clickable. -->
    <header class="bar" data-on-road :data-tauri-drag-region="dragRegion">
      <div class="heading">
        <span class="title">{{ t("sessions.title") }}</span>
        <!-- The days picked taking longer than a second to come: said here, while the sheets keep
             the days they show. -->
        <span v-if="slow" class="subtitle slow" role="status"><Spinner :size="11" />{{ t(whoseKey("sessions.loading")) }}</span>
        <span v-else class="subtitle">{{ subtitle }}</span>
      </div>
      <PeriodPicker v-model="period" />
      <label class="sr-only" for="session-search">{{ t("sessions.search") }}</label>
      <input id="session-search" v-model="query" data-h="field" type="search" :placeholder="t('sessions.search')" @keydown.down.prevent="focusSelected" />
    </header>

    <!-- The HUD's room (lib/hud): the list's sheet and the details' sheet; the terminal panel
         lies over them, open, and never makes them shorter. -->
    <div class="body">
    <main ref="column" class="column" data-h="sheet" data-bend="left" data-cut="4 14 4 14" data-grid="0 0 0 0">

      <!-- The list's filters, level with the details' header line (56 + 44 = 100px). -->
      <div :class="['filters', { paired: multiAgent }]">
        <div role="tablist" class="tabs" data-h="seg" :aria-label="t('sessions.filters')">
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
        <!-- The user's shelves beside the states: the archive, the unread, a group. Named as what it
             holds while every session shows, else as the shelf picked. -->
        <button
          type="button"
          :class="['shelf-pick', { on: shelf !== 'all' }]"
          data-h="btn"
          data-quiet
          aria-haspopup="menu"
          :aria-label="t('chatSurface.shelf.label')"
          :title="shelf === 'all' ? t('chatSurface.shelf.label') : shelfName(shelf)"
          @click="shelfMenu"
        >
          <Icon name="filter" :size="12" />
          <span class="shelf-text">{{ shelf === "all" ? t("chatSurface.shelf.name") : shelfName(shelf) }}</span>
        </button>
        <!-- Beside the projects: whose sessions, while more than one agent is on. -->
        <button v-if="multiAgent" type="button" class="agent-pick" data-h="btn" aria-haspopup="menu" :aria-label="t('sessions.filter.agentLabel')" :title="t('sessions.filter.agentLabel')" @click="agentMenu">
          <AgentMark v-if="agentShown" :agent="agentShown" :size="12" />
          <span v-else class="agent-pick-every"><AgentMark v-for="each in agentsOn" :key="each" :agent="each" :size="12" /></span>
          <span class="agent-pick-text">{{ agentShown ? agentName(agentShown) : t("sessions.filter.allAgents") }}</span>
          <Icon name="chevron-down" :size="11" class="agent-pick-more" />
        </button>
        <ProjectPicker :class="['picker', { paired: multiAgent }]" :projects="projects" :scope="scope" :waits="waits" label="sessions.pickerLabel" short @pick="scope = $event" />
      </div>

      <!-- When each agent's hook last spoke, in Settings' words: an agent that is on, its hook in and
           heard. The dot is the hook's state: at work, or Silent (a turn ten minutes without it). -->
      <div v-if="hookLine.length" class="hook-line">
        <span v-for="each in hookLine" :key="each.agent" class="hook-part" :title="each.quiet ? t('settings.agents.hook.quiet', { count: quietMinutes(each.quiet) }) : clock(each.at)">
          <AgentMark :agent="each.agent" :size="12" />
          <span class="hook-name">{{ agentName(each.agent) }}</span>
          <span :class="['hook-dot', { warn: each.quiet }]" aria-hidden="true"></span>
          <span class="hook-when">{{ t("settings.agents.hook.lastEvent", { time: agoDays(each.at, now) }) }}</span>
          <span v-if="each.quiet" class="hook-silent">{{ t("settings.agents.hook.silent") }}</span>
        </span>
      </div>

      <!-- Only the list scrolls, never the window. -->
      <div class="scroll">
        <div class="content">
          <SessionNotice v-if="view && !view.hook && agentOn('claude')" :tag="t('sessions.noHook.tag')" :title="t('sessions.noHook.title')">
            {{ t(agentsTab ? "sessions.noHook.body.agents" : "sessions.noHook.body") }}
            <template #action>
              <button type="button" class="control" data-h="btn" @click="emit('openSettings')">{{ t("settings.addHook") }}</button>
            </template>
          </SessionNotice>

          <div v-if="!view" class="loading" role="status">
            <Spinner />
            <span>{{ t(whoseKey("sessions.loading")) }}</span>
          </div>

          <SessionNotice v-else-if="!all.length" :tag="t('sessions.empty.tag')" :title="t(emptyTitle)">
            {{ t(whoseKey(shownPeriod === null ? "sessions.empty.body" : "sessions.empty.bodyPast")) }}
            <template v-if="(panelName || claudeProject) && shownPeriod === null" #action>
              <!-- A chat while Settings › Claude says Claude opens in one (TerminalPanel: openAgent). -->
              <button
                type="button"
                class="control"
                data-h="btn"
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
              :plain="shownPeriod !== null"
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

    <!-- Nothing selected: the sheet of the session shown last stays, blank. -->
    <SessionDetail
      v-if="detailRow"
      ref="detail"
      :row="detailRow"
      :blank="!selected"
      :rows="all"
      :now="now"
      :others="others"
      :last-message="lastMessage"
      :period="shownPeriod"
      :chat="!!selected && chattable(selected)"
      :chat-busy="chatting === detailRow.id"
      actions
      :bring-busy="pending === detailRow.id"
      @mark-seen="markSeen(detailRow.id)"
      @chat="openInChat(detailRow.id)"
      @bring="bringUp(detailRow.id)"
      @project="openProject(detailRow.id)"
    />
    <!-- Nothing shown yet: the panel stays blank but keeps its place, so the layout never jumps. -->
    <section v-else ref="emptySheet" class="detail-empty" data-h="sheet" data-bend="right" data-cut="14 4 14 4" data-grid="0 0 0 0" :aria-label="t('sessions.details')"></section>
    </div>

    <GroupNameDialog v-if="naming" :name="naming.group?.name ?? null" :count="naming.take.length" @save="saveGroup" @close="naming = null" />
  </div>
</template>

<style scoped>
.sessions {
  /* The details' sheet, as wide as the canvas's. */
  --detail-w: clamp(332px, calc((100vw - 232px) * 0.34), 440px);
  flex-grow: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  overflow: clip;
}

/* The sheets' room (the canvas's Sessions), down to the terminal panel's tab row; open, the panel
   lies over them and they keep their height (the user's word, 2026-12-11). */
.body {
  flex: 1 1 auto;
  min-height: 0;
  display: flex;
  gap: 12px;
  padding: 16px 14px 12px;
}

.column {
  position: relative;
  flex-grow: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  overflow: clip;
}

/* As tall as the projects toolbar, so switching never moves the title; no line under it: the
   filters below belong to the same head. */
.bar {
  height: 62px;
  flex-shrink: 0;
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 0 16px 0 22px;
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
  font-size: 16px;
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

.subtitle.slow {
  display: flex;
  align-items: center;
  gap: 6px;
}

input[type="search"] {
  width: 220px;
  min-width: 110px;
  flex-shrink: 1;
  height: 30px;
  padding: 0 10px;
  border: 0;
  color: var(--text);
  font: inherit;
  font-size: 13px;
}
:root.h-gl input[type="search"] {
  border-radius: 0;
  background: transparent;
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
  padding: 14px 18px 4px 22px;
  box-sizing: content-box;
  container-type: inline-size;
}

/* The hooks' line: each agent's mark and name, its hook's state as a dot, when it last spoke. */
.hook-line {
  flex-shrink: 0;
  min-width: 0;
  display: flex;
  align-items: center;
  gap: 22px;
  padding: 2px 18px 2px 24px;
  font-size: 12.5px;
  color: var(--text-muted);
  white-space: nowrap;
  overflow: hidden;
}
.hook-part {
  min-width: 0;
  display: inline-flex;
  align-items: center;
  gap: 7px;
}
.hook-part:last-child {
  flex-shrink: 1;
}
.hook-name {
  font-weight: 600;
  color: var(--text-strong);
}
.hook-dot {
  flex-shrink: 0;
  width: 6px;
  height: 6px;
  margin: 0 3px;
  border-radius: 50%;
  background: var(--run);
  box-shadow: 0 0 6px var(--run);
}
.hook-dot.warn {
  background: var(--warn);
  box-shadow: 0 0 6px var(--warn);
}
/* Silent, as Settings' badge says it: a warning's words in a warning's hairline. */
.hook-silent {
  flex-shrink: 0;
  margin-left: 3px;
  padding: 1px 6px;
  border: 1px solid color-mix(in srgb, var(--warn) 60%, transparent);
  border-radius: 4px;
  font-size: 11.5px;
  font-weight: 600;
  color: var(--warn-text);
}
.hook-when {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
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
  font-size: 13px;
  color: var(--text-subtle);
}
/* The browser's ground steps back; without the kit's WebGL its CSS glass plates the tab shown. */
.tabs button:not(.on),
:root.h-gl .tabs button {
  border-radius: 0;
  background: transparent;
}
/* The HUD draws the segment's plate and the tab shown (lib/hud: data-h="seg", aria-selected). */
.tabs button:hover:not(.on) {
  color: var(--text-muted);
}
.tabs button.on {
  color: var(--text-strong);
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
  /* Not the quiet button's square (hud.css): a name stands beside the mark. */
  width: auto;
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
  font-size: 13px;
  color: var(--text-subtle);
  white-space: nowrap;
}
.shelf-pick:not(:hover),
:root.h-gl .shelf-pick {
  background: transparent;
}

.shelf-pick svg {
  flex-shrink: 0;
}

.shelf-pick:hover:not(.on) {
  color: var(--text-muted);
}

.shelf-pick.on {
  max-width: 160px;
  padding: 0 10px 0 8px;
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

/* Narrower still, the shelf is its mark alone (lit while one is picked; its name in the tooltip). */
@container (max-width: 430px) {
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
  border: 0;
  font-size: 12px;
  color: var(--text-soft);
  white-space: nowrap;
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
  border: 0;
  font-size: 13px;
}

/* The HUD draws these buttons' plates (lib/hud: data-h="btn"); the browser's own ground steps back.
   Without the kit's WebGL its CSS glass draws them. */
:root.h-gl .control,
:root.h-gl .agent-pick {
  background: transparent;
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
  position: relative;
  width: var(--detail-w);
  flex-shrink: 0;
}
</style>
