<script setup lang="ts">
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch, type Component } from "vue";

import AgentMark from "../components/AgentMark.vue";
import Icon from "../components/Icon.vue";
import Marquee from "../components/Marquee.vue";
import MutedMark from "../components/MutedMark.vue";
import Spinner from "../components/Spinner.vue";
import PitwallGlyph from "../components/PitwallGlyph.vue";
import ServerDot from "../components/ServerDot.vue";
import { connectAccounts } from "../lib/accounts";
import { agentOf } from "../lib/agents";
import { partOf } from "../lib/agentParts";
import { fuelPicked, fuelShown } from "../lib/codexFuel";
import { claudeState, gitLine, homePath, meta, namesAgent, rowAgent } from "../lib/format";
import { isLow, isStale, leadOf, left, percentText } from "../lib/fuel";
import { searchProjects } from "../lib/fuzzy";
import { language, t } from "../lib/i18n";
import { filters, isFilter, openOrAtWork, type Filter, type Page, type View } from "../lib/pages";
import { onBoard } from "../lib/board";
import { headKey, hintKey, parseKey, rowKey, useGroupReorder } from "../lib/groupReorder";
import { useNativeMenu, type MenuPoint } from "../lib/nativeMenu";
import { askAway, cardRequest, COLLAPSED_HEIGHT, focusPanel, foldPanel, followProject, openAsPlus, openInPanel, panelAway, panelPath, panelStand, panelTyping, revealTab, showOutput, terminalCollapsed } from "../lib/panel";
import { followStand, listenPanelState, standPanel } from "../lib/panelStand";
import { shellRequest } from "../lib/flag";
import { closeChord, dragRegion, enterKey, isMac, isWindows, keys, reloadChord, terminalChord } from "../lib/platform";
import { closeFiles, closeShownTab, filesKey, filesWindows, frontFiles, minimizeFiles, openFile, openLine, projectFiles, raiseFiles, revealInTree, showFiles, type FilesWin } from "../lib/explorer";
import { dirtyFiles } from "../lib/fileEdit";
import { canvasCame, canvasesOpen, canvasesUp, canvasesWaiting, canvasKey, showCanvas, toggleCanvases } from "../lib/canvas";
import { focusTerminal, listRequest, openInWindow, openTarget, pickOnPage, pickRequest } from "../lib/open";
import { settingsAsked } from "../lib/projectSettings";
import { menuSep, registerProjectMenu, type ProjectAct, type ProjectMenuActs, type ProjectMenuEntry, type ProjectMenuSubEntry } from "../lib/projectMenu";
import { rowKeys } from "../lib/rows";
import { needsAttention } from "../lib/deps";
import { canvasHost } from "../lib/invoke";
import { cardOf, connectNight, going, nightOpen, over, reviewing, reviewNext, summaryAsked } from "../lib/nightShift";
import { connectCaptures } from "../lib/beforeAfter";
import { api, board, connectBoard, connectDeps, connectFuel, connectLaps, connectSessions, connectUpdate, deps, fuel, laps, loadBoard, loadSessions, now, panelPlace, sessions, snapshot, update, visible } from "../lib/store";
import { lapAsked, lapNewIn } from "../lib/laps";
import { applyDrop, createTeam, deleteTeam, leaveTeam, looseProjects, membersOf, moveToTeam, nudgeTeam, renameTeam, startTeam, stopTeam, teamAsk, teamOf, teams, teamState } from "../lib/teams";
import type { Agent, Card, Project, Team } from "../lib/types";
import NightGround from "./night/NightGround.vue";
import OverviewView from "./overview/OverviewView.vue";
import AssistantBar from "./assistant/AssistantBar.vue";
import { askDeltaAbout, callDelta, closeDelta, deltaAsked, deltaOn } from "../lib/assistant";
import { DELTA_ASKED, type DeltaAsked } from "../lib/deltaAsk";
import { openFirst } from "./overview/walk";
import { listenTask, taskAsked } from "../lib/clickupTask";
import { listenMail, mailFailed, mailFresh, mailOn } from "../lib/mail";
import { floatOpen as chatFloatOpen, floatTabs as chatFloatTabs, gchatFresh, gchatOn, gchatSettingsAsked, listenGchat, openChat, asks as chatAsksOpen } from "../lib/gchat/store";
import { checkpointCount, checkpointPick, hostsOn, pageAsked, runCall } from "../lib/checkpoint";
import { lazy, warm } from "../lib/lazy";
import ProjectDetail from "./ProjectDetail.vue";
import ProjectMenu from "./ProjectMenu.vue";
import ProjectSuggestions from "./ProjectSuggestions.vue";
import SetupView from "./SetupView.vue";
import TeamDetail from "./TeamDetail.vue";
import TerminalPanel from "./TerminalPanel.vue";
import FlagDialog from "./FlagDialog.vue";
import UnsavedDialog from "./files/UnsavedDialog.vue";
import MailQuitAsk from "./mail/MailQuitAsk.vue";
import FilesWindows from "./files/FilesWindows.vue";
import GOver from "./gchat/GOver.vue";
import { KIT } from "../lib/hud/kit";
import { projectTick } from "../lib/hud/tick";
import TeamHead from "./team/TeamHead.vue";
import TitleBar from "./TitleBar.vue";
import AgentFound from "./settings/AgentFound.vue";
import { chatAsks } from "../lib/chat/open";

// The pages but the Overview (where the window opens) and the dialogs: each a chunk of its own, read
// when it first shows, the sidebar's pages ahead once the window is up (`warm`, below).
const DayView = lazy(() => import("./DayView.vue"));
const FuelView = lazy(() => import("./FuelView.vue"));
const SessionsView = lazy(() => import("./SessionsView.vue"));
const BoardView = lazy(() => import("./BoardView.vue"));
const CheckpointView = lazy(() => import("./CheckpointView.vue"));
const MailView = lazy(() => import("./mail/MailView.vue"));
const GChatView = lazy(() => import("./gchat/GChatView.vue"));
const GChatFloat = lazy(() => import("./gchat/GChatFloat.vue"));
const LapsView = lazy(() => import("./LapsView.vue"));
const DepsView = lazy(() => import("./DepsView.vue"));
const SettingsView = lazy(() => import("./SettingsView.vue"));
const UpdateDialog = lazy(() => import("./UpdateDialog.vue"));
const ResumeDialog = lazy(() => import("./ResumeDialog.vue"));
const WhatsNewDialog = lazy(() => import("./WhatsNewDialog.vue"));
const TeamsDialog = lazy(() => import("./team/TeamsDialog.vue"));
const TeamNameDialog = lazy(() => import("./team/TeamNameDialog.vue"));
const TeamDeleteDialog = lazy(() => import("./team/TeamDeleteDialog.vue"));
const StartChatDialog = lazy(() => import("./chat/StartChatDialog.vue"));
const NightSummary = lazy(() => import("./NightSummary.vue"));
const TaskWindow = lazy(() => import("./board/task/TaskWindow.vue"));
const RunCall = lazy(() => import("./checkpoint/RunCall.vue"));

const filter = ref<Filter>("all");
/** The Overview (where the window opens), the project list, the day's timeline, Claude's sessions,
 * the board of cards, the laps, Claude's fuel, or the projects' dependencies. */
const view = ref<"projects" | View>("overview");

/** The sidebar's "26% left" beside Fuel: the session's share left (the week's on a reading without
 * one), red when low, grey when stale; of the agent the Fuel page shows (`fuelShown`). */
const fuelBadge = computed(() => {
  const limits = partOf(fuelShown.value).fuel(fuel.value)?.limits;
  const lead = leadOf(limits, now.value);
  if (!limits || !lead) return null;
  return { text: t("fuel.left", { value: percentText(left(lead.used), language.value) }), low: isLow(lead.used), stale: isStale(limits) };
});

let unlistenFuel: (() => void) | null = null;
/** Each feed is connected once, on first need (kept as the promise, so a quick second opening
 * never listens twice), and let go with the window. */
let sessionsLink: Promise<UnlistenFn> | null = null;
let boardLink: Promise<UnlistenFn> | null = null;

// Fuel's data comes to this window from the start: the sidebar shows it on every page.
onMounted(async () => {
  unlistenFuel = await connectFuel();
});

/** The accounts' syncs (lib/accounts), from the start too: a switch made in Settings is told on
 * the Fuel page. */
let accountsLink: Promise<UnlistenFn> | null = null;
onMounted(() => {
  accountsLink = connectAccounts();
});
onBeforeUnmount(() => {
  void accountsLink?.then((unlisten) => unlisten(), () => undefined);
});

/** The laps' feed: from the start too, for the sidebar's count of jobs that failed. */
let lapsLink: Promise<UnlistenFn> | null = null;
onMounted(() => {
  lapsLink = connectLaps();
});
onBeforeUnmount(() => {
  void lapsLink?.then((unlisten) => unlisten(), () => undefined);
});

/** Posta's events (lib/mail): a list that changed, the outbox, a banner's mail. Heard for the
 * window's life. */
onMounted(() => {
  void listenMail();
  void listenTask();
});

/** Google Chat's (lib/gchat): its chats, what an agent asks to write, a banner's chat. */
let stopGchat: (() => void) | null = null;
onMounted(() => (stopGchat = listenGchat()));
onBeforeUnmount(() => stopGchat?.());

/** The sidebar's pages and Settings, read ahead a few seconds after the window came up (its first
 * frames, the road's fly-in and the first state are its own), so a page's first showing is as quick
 * as any other. Posta and the checkpoint only while the sidebar offers them. */
let warmAt = 0;
onMounted(() => {
  warmAt = window.setTimeout(() => {
    const pages: Component[] = [BoardView, SessionsView, DayView, FuelView, LapsView, DepsView];
    if (hostsOn.value) pages.push(CheckpointView);
    if (mailOn.value) pages.push(MailView);
    if (gchatOn.value) pages.push(GChatView, GChatFloat);
    warm([...pages, SettingsView]);
  }, 3000);
});
onBeforeUnmount(() => window.clearTimeout(warmAt));

/** Beside Turlar: the jobs whose last run failed or that paused themselves. */
const lapsBadge = computed(() => laps.value?.failing ?? 0);
/** The runs whose result wasn't opened yet: an orange dot beside Turlar. */
const lapsUnread = computed(() => laps.value?.unread ?? 0);
/** The jobs with a run going (waiting on you or on the refill too): the same dot, blinking. */
const lapsGoing = computed(() => laps.value?.laps.filter((lap) => lap.running).length ?? 0);
/** What the dot says: the runs going first, then the results not read. */
const lapsDot = computed(() =>
  [lapsGoing.value ? t("laps.going", { count: lapsGoing.value }) : "", lapsUnread.value ? t("laps.unread", { count: lapsUnread.value }) : ""].filter(Boolean).join(" · "),
);

/** The dependencies' feed: from the start too, for the sidebar's count. */
let depsLink: Promise<UnlistenFn> | null = null;
onMounted(() => {
  depsLink = connectDeps();
});
onBeforeUnmount(() => {
  void depsLink?.then((unlisten) => unlisten(), () => undefined);
});

/** The app's own update: from the start too, for the brand row's version and button. */
let updateLink: Promise<UnlistenFn> | null = null;
onMounted(() => {
  updateLink = connectUpdate();
});
onBeforeUnmount(() => {
  void updateLink?.then((unlisten) => unlisten(), () => undefined);
});

/** The brand row's button: a new version to install (`ready`), to fetch by hand (`available`), or
 * going in right now (`installing`, its spinner). */
const updateButton = computed(() => update.value?.status === "ready" || update.value?.status === "available" || update.value?.status === "installing");
const installing = computed(() => update.value?.status === "installing");
/** The update dialog: opened from the brand row's button and from Settings › About. */
const updateOpen = ref(false);
/** Asked for from outside the window (a notification, the popover's line, the tray's menu): the
 * dialog, once the update's state is known, while a new version still waits. */
const updateAsked = ref(false);
watch([updateAsked, update], ([asked, state]) => {
  if (!asked || !state) return;
  updateAsked.value = false;
  if (state.status === "ready" || state.status === "available") updateOpen.value = true;
});

/** Beside Garage: how many listed projects need you (lib/deps: needsAttention). */
const depsBadge = computed(() => {
  const listed = new Set((snapshot.value?.projects ?? []).map((project) => project.path));
  return (deps.value ?? []).filter((report) => listed.has(report.path) && needsAttention(report)).length;
});

// The sessions' only once a page showing them (Overview, Sessions, Board) first opens: until
// then the core doesn't work them out. The Sessions page asks for a fresh look itself on each
// opening; the board's cards follow their sessions, so the Board page's opening asks for both here;
// the Overview names a lane's sessions and lays the board's cards on its road. The terminal panel
// needs them for its tabs alone (`panelTabs`). The window opens on the Overview: at once.
watch(
  view,
  (shown) => {
    if (shown === "sessions" || shown === "board" || shown === "overview") {
      if (!sessionsLink) sessionsLink = connectSessions();
      else if (shown !== "sessions") void loadSessions();
    }
    if (shown === "board" || shown === "overview") {
      connectCaptures();
      if (!boardLink) boardLink = connectBoard();
      else void loadBoard();
    }
  },
  { immediate: true },
);

onBeforeUnmount(() => {
  unlistenFuel?.();
  void sessionsLink?.then((unlisten) => unlisten(), () => undefined);
  void boardLink?.then((unlisten) => unlisten(), () => undefined);
});

// The core sends `sessions` only while this window is on screen: back on screen, the page catches
// up if it is shown.
watch(visible, (on) => {
  if (!on) return;
  if (view.value === "sessions" || view.value === "board" || view.value === "overview" || panelTabs.value) void loadSessions();
  if (view.value === "board" || view.value === "overview") void loadBoard();
});
const settingsOpen = ref(false);
/** Settings opens on this tab: the Sessions page's "Add hook" opens it on Claude's, the popover's
 * "Quiet hours…" on Notifications'. The first run's phone row opens it on Notifications' too, at
 * the phone's part (`settingsPart`); the Fuel page's account panel on Claude's, at its accounts
 * (with the add dialog open for "Add account"); a chat's `/config` on Terminal's, where its own
 * settings are. */
type SettingsTab = "phone" | "claude" | "assistant" | "notifications" | "terminal" | "integrations" | "projects";
const settingsTab = ref<SettingsTab | undefined>(undefined);
type SettingsPart = "phone" | "accounts" | "addAccount";
const settingsPart = ref<SettingsPart | undefined>(undefined);
/** With the tab Agents, whose part it opens on: the Fuel page asks for Codex's with Codex picked. */
const settingsAgent = ref<Agent | undefined>(undefined);

/** Delta's bar asks for Settings: its own tab, the projects folder's, or the agents'. */
function deltaSettings(part: "assistant" | "projects" | "agents"): void {
  closeDelta();
  openSettings(part === "agents" ? "claude" : part);
}

function openSettings(tab?: SettingsTab, part?: SettingsPart, agent?: Agent): void {
  settingsTab.value = tab;
  settingsPart.value = part;
  settingsAgent.value = agent;
  settingsOpen.value = true;
}

/** The first run's steps (SetupView), over the whole window, their welcome first: once by
 * themselves, there at once, when the app starts with no project and they were never finished or
 * put off, and again, fading in, when Settings asks for them. */
const setupOpen = ref(false);

/* ---------- the night shift (lib/nightShift) ---------- */

const nightLink = connectNight();
onBeforeUnmount(() => void nightLink.then((unlisten) => unlisten(), () => undefined));

/** Its summary comes up by itself once: with the window in sight, after a shift ended. */
const nightShown = ref(false);
watch(
  () => [visible.value && !setupOpen.value && !!over.value && !over.value.seen, summaryAsked.value] as const,
  ([due, asked], before) => {
    // Only as it falls due or is asked for: closed, it stays closed while the core notes that it was seen.
    if (!(due && !before?.[0]) && !(asked && !before?.[1])) return;
    // It reads the board's cards, which the page shown may not have asked for.
    if (!boardLink) boardLink = connectBoard();
    void boardLink.finally(() => (nightShown.value = !!over.value));
  },
  { immediate: true },
);

/** Its notice was clicked: the summary, or the shift itself while it still runs. */
function showNight(): void {
  if (over.value) summaryAsked.value = true;
  else showNightBoard();
}

function showNightBoard(): void {
  settingsOpen.value = false;
  if (going.value) nightOpen.value = true;
  else nightOpen.value = false;
  view.value = "board";
}

function closeNight(): void {
  [nightShown.value, summaryAsked.value] = [false, false];
  void api.nightSeen().catch(() => undefined);
}

// "Review one by one": the next card is picked as the one before it leaves review.
watch(board, () => {
  if (reviewing.value.length && view.value === "board" && cardOf(reviewing.value[0])?.column !== "review") reviewNext();
});

/** Whether the first run shows its welcome or a step: the road's camera stands on the road for the
 * welcome and rises to the horizon for the steps. */
const setupStage = ref<"welcome" | "steps">("welcome");
watch(setupOpen, (open) => {
  if (!open) setupStage.value = "welcome";
});
const setupFade = ref(false);
let setupOffered = false;
watch(
  snapshot,
  (state) => {
    if (!state || setupOffered) return;
    setupOffered = true;
    if (!state.projects.length && state.settings.onboarded === false) setupOpen.value = true;
  },
  { immediate: true },
);

/** From Settings: the steps again, the list's page under them. */
function openSetup(): void {
  settingsOpen.value = false;
  view.value = "projects";
  setupFade.value = true;
  setupOpen.value = true;
}

/** What was open at the last quit, while that is still to be answered and wasn't closed in this
 * window; never over the first run's steps. */
const resumeClosed = ref(false);
const resumeOffer = computed(() => (resumeClosed.value || setupOpen.value ? null : (snapshot.value?.resume ?? null)));

/** This version's notes: once by themselves after an update (when the offer above is out of the
 * way), and whenever Settings asks for them. */
const whatsNewOpen = ref(false);
let whatsNewOffered = false;
watch(
  () => snapshot.value?.whatsNew === true && !resumeOffer.value && !setupOpen.value,
  (due) => {
    if (!due || whatsNewOffered) return;
    whatsNewOffered = true;
    whatsNewOpen.value = true;
  },
  { immediate: true },
);

const query = ref("");
const selectedPath = ref<string | null>(null);
/** The teams' dialog (team/TeamsDialog), opened from the page's top right. */
const teamsOpen = ref(false);
/** The team selected in the list: its details show in place of a project's. */
const selectedTeamId = ref<string | null>(null);
const tbody = ref<HTMLElement | null>(null);
/** Drag to reorder: a row in its group or into another, a team's head among the teams. */
const drag = useGroupReorder(tbody, applyDrop);
// A dragged row moves by a transform the kit can't hear: it measures each frame while the drag goes,
// and for the slide into place after it.
const dragFrames = () => KIT.touch(250);
watch(drag.dragging, (key) => {
  if (key !== null) addEventListener("pointermove", dragFrames, { passive: true });
  else {
    removeEventListener("pointermove", dragFrames);
    KIT.touch(400);
  }
});
onBeforeUnmount(() => removeEventListener("pointermove", dragFrames));
/** The team the pointer is on, on its head or one of its rows: its lines light up and its head
 * shows the team's start or stop. */
const litTeam = ref<string | null>(null);

function onListPointer(event: PointerEvent): void {
  const line = (event.target as HTMLElement).closest<HTMLElement>("[data-team], [data-group]");
  litTeam.value = line?.dataset.team || line?.dataset.group || null;
}

/** A team's row (or its empty line) while a drag is on: the row moves as the drag says, the
 * team's line drawn beside it only as its head does (`--tie-shift`). The line stands still while
 * the team's rows trade places, and goes with the team when the team is carried. */
function teamLineStyle(key: string, team: Team): Record<string, string> {
  return { ...drag.lineStyle(key), "--tie-shift": `${drag.offset(headKey(team.id)) - drag.offset(key)}px` };
}

/** A row away from its piece of the line while a project is dragged: the one in hand, or one
 * slid aside to make room. Its branch draws back as a selected row's does, so it doesn't reach
 * into whatever row is passing its place. */
function offLine(key: string, team: Team): boolean {
  const dragged = drag.dragging.value;
  if (!dragged || parseKey(dragged).kind !== "row") return false;
  return key === dragged || drag.offset(key) !== drag.offset(headKey(team.id));
}

/** The project the user just picked, until the panel followed it: its terminal takes the keyboard.
 * A selection that changed by itself (its row left the list) never moves the keyboard. */
let pickedNow: string | null = null;

function selectProject(path: string, byUser = true): void {
  selectedPath.value = path;
  selectedTeamId.value = null;
  pickedNow = byUser ? path : null;
  void nextTick(() => (pickedNow = null));
}

function select(path: string): void {
  if (drag.isClick()) selectProject(path);
}

/** A click on a team's head selects the team: its details show. */
function pressHead(section: Section): void {
  if (drag.isClick() && section.team) selectedTeamId.value = section.team.id;
}

const projects = computed(() => snapshot.value?.projects ?? []);
const current = computed(() => filters.find((f) => f.id === filter.value) ?? filters[0]);
/** The toolbar's heading and the list's name: the filter's. */
const heading = computed(() => t(current.value.label));
/** What the list draws from before a search and "Only favourites and open": the filter's. */
const pool = computed(() => projects.value.filter((p) => current.value.test(p)));

/** "Only favourites and open" (the toolbar's switch, kept in the settings): the favourites, and
 * another project only while it is open or at work. */
const favouritesOnly = computed(() => snapshot.value?.settings.favouritesOnly === true);

function drawn(project: Project): boolean {
  return !favouritesOnly.value || project.favourite || openOrAtWork(project);
}

/** The switch turned: drawn at once, kept by the core. */
function setFavouritesOnly(on: boolean): void {
  if (snapshot.value) snapshot.value.settings.favouritesOnly = on;
  void api.setFavouritesOnly(on);
}

/** The list is drawn in groups, each under its head, while every project is shown and there are
 * teams. The other filters and a search stay flat, as with no team at all. */
const grouped = computed(() => query.value.trim() === "" && filter.value === "all" && teams.value.length > 0);

/** A stretch of the list: a group under its head (`team` null: the projects in no team, whose
 * head draws nothing), or the whole flat list (`head` false). Groups never fold. */
type Section = { key: string; head: boolean; team: Team | null; rows: Project[]; total: number; running: number; busy: boolean };

const sections = computed<Section[]>(() => {
  if (!grouped.value) {
    const q = query.value.trim().toLowerCase();
    const listed = pool.value.filter(drawn);
    // Searching: the quick switcher's fuzzy match and order (lib/fuzzy); else the list's own order.
    const found = q ? searchProjects(listed, q).map((match) => match.project) : listed;
    return [{ key: "flat", head: false, team: null, rows: found, total: found.length, running: 0, busy: false }];
  }

  const ofTeam = (team: Team): Section => {
    const state = teamState(team);
    return { key: `team:${team.id}`, head: true, team, rows: membersOf(team).filter(drawn), total: state.total, running: state.running, busy: state.busy };
  };
  // A team none of whose rows the switch leaves is left out whole; one with no project yet stays.
  const list = teams.value.map(ofTeam).filter((section) => section.rows.length || !section.total);
  const loose = looseProjects.value.filter(drawn);
  if (loose.length) list.push({ key: "loose", head: true, team: null, rows: loose, total: loose.length, running: 0, busy: false });
  return list;
});

/** The rows drawn, top to bottom. */
const rows = computed(() => sections.value.flatMap((section) => section.rows));
/** Something to draw: a flat list with a row, the groups while a project is listed and one of them
 * is drawn. */
const listShown = computed(() => (grouped.value ? projects.value.length > 0 && sections.value.length > 0 : rows.value.length > 0));
/** The projects "Only favourites and open" leaves out of what the filter or the team shows. */
const hiddenCount = computed(() => {
  if (!favouritesOnly.value) return 0;
  return pool.value.filter((p) => !drawn(p)).length;
});
const selected = computed(() => projects.value.find((p) => p.path === selectedPath.value) ?? null);
/** The selected team, while its head is drawn. */
const selectedTeam = computed(() => sections.value.find((section) => section.head && section.team !== null && section.team.id === selectedTeamId.value)?.team ?? null);
/** The project whose details and terminals show: none while a team is selected. */
const shown = computed(() => (selectedTeam.value ? null : selected.value));

/** In a flat list drawn while there are teams, a row is dragged among its own team's rows only
 * (lib/groupReorder: `data-zone`); with the heads drawn, or with no team, it goes anywhere. */
function zone(project: Project): string | undefined {
  return grouped.value || !teams.value.length ? undefined : (teamOf(project.path)?.id ?? "");
}

/**
 * The terminal panel's project (TerminalPanel, under every page): the one the pages followed last
 * or the panel picked (lib/panel: `panelPath`), while it is listed or is the projects folder (its
 * own row in the panel's column, lib/store: `panelPlace`); else the list's selection, else the
 * first project. None before there is a project, and none for the first run's steps.
 */
const panelProject = computed(() => panelPlace(panelPath.value) ?? selected.value ?? projects.value[0] ?? null);
/** There is a panel to show: a project, and no first run's steps over the pages. */
const panelHere = computed(() => panelProject.value !== null && !setupOpen.value);
/** Where the panel stands, as the core says (lib/panelStand); in its own window, this one shows
 * nothing in its place. */
followStand();
const panelElsewhere = computed(() => panelAway());
/** The panel is drawn in this window, along the bottom or as a card. */
const panelShown = computed(() => panelHere.value && !panelElsewhere.value);
/** Along the bottom, the page keeps the panel's tab row's height free for it, and no more. */
const panelDocked = computed(() => panelShown.value && panelStand.value === "dock");

// The list's selection is the panel's project, on the Projects page: picked there, its terminal
// takes the keyboard (the panel open), as it always did; coming back to the page, or as the list
// lets go of the row that was selected, the panel shows it without.
watch(
  () => shown.value?.path,
  (path) => {
    if (path && view.value === "projects") followProject(path, pickedNow === path);
  },
  { immediate: true },
);
watch(view, (page) => {
  if (page === "projects" && shown.value) followProject(shown.value.path);
});

/** The panel shows a project with a terminal open: its tabs tell Claude's state in them
 * (TerminalPanel), which the sessions hold. */
const panelTabs = computed(() => (panelProject.value?.terminals.length ?? 0) > 0);
watch(
  panelTabs,
  (tabs) => {
    if (tabs && !sessionsLink) sessionsLink = connectSessions();
  },
  { immediate: true },
);

// Keep a selection while there is something to show: only a project the list holds no more gives way.
watch(
  rows,
  (list) => {
    if (!list.some((p) => p.path === selectedPath.value)) selectedPath.value = list[0]?.path ?? null;
  },
  { immediate: true },
);

/** A filter's count: its projects, but what waits on the user is counted in sessions, as everywhere
 * (`Snapshot.waiting`), so it may be more than the rows it lists. */
function count(id: Filter): number {
  if (id === "waiting") return snapshot.value?.waiting ?? 0;
  const f = filters.find((x) => x.id === id);
  return f ? projects.value.filter(f.test).length : 0;
}

/**
 * A page taken from the sidebar or the switcher, the one shown too, and each of the list's filters
 * and teams: the open terminal panel folds to its tab row (a card into its sidebar entry), as a
 * press on the page does (TerminalPanel), so the page comes up whole (the user's word, 2026-11-02;
 * the page shown and the filters too since 2026-12-08); not while Settings › Terminal keeps the
 * panel open on a press outside it.
 */
function turnTo(page: "projects" | View): void {
  // A card folds into its sidebar entry as well; a window of its own stays as it is (the user's
  // word, 2026-11-14).
  if (panelStand.value !== "window" && snapshot.value?.settings.panelFoldOutside !== false) foldPanel();
  view.value = page;
}

function pick(id: Filter): void {
  filter.value = id;
  turnTo("projects");
  // The list itself, not the setup steps over it.
  setupOpen.value = false;
}

function toggle(project: Project): void {
  void api.act(project.path, project.status === "running" ? "stop" : "start");
}

/** Pressed from the keyboard, the button turns busy (disabled) and would drop the focus: the row keeps it. */
function toggleFrom(event: MouseEvent, project: Project): void {
  toggle(project);
  if (event.detail === 0) ((event.currentTarget as HTMLElement).closest("[data-path]") as HTMLElement | null)?.focus();
}

/** The line the keyboard is on, while it is in the list. */
const keyLine = ref<string | null>(null);
/** The list's one Tab stop: the line the keyboard is on; coming in, the selected team's head or
 * the selected row, and the first line while neither is drawn. */
const tabStop = computed(() => {
  const drawn = sections.value.flatMap((section) => [...(section.team ? [headKey(section.team.id)] : []), ...section.rows.map((p) => rowKey(p.path))]);
  const wanted = [keyLine.value, selectedTeam.value && headKey(selectedTeam.value.id), selectedPath.value && rowKey(selectedPath.value)];
  return wanted.find((key) => key && drawn.includes(key)) ?? drawn[0] ?? null;
});

function onListFocus(event: FocusEvent): void {
  const line = (event.target as HTMLElement).closest<HTMLElement>("[data-path], [data-group]");
  keyLine.value = line ? (line.dataset.path !== undefined ? rowKey(line.dataset.path) : headKey(line.dataset.group ?? "")) : null;
}

function onListBlur(event: FocusEvent): void {
  if (!tbody.value?.contains(event.relatedTarget as Node | null)) keyLine.value = null;
}

/** The list's rows and teams' heads, top to bottom (where the projects in no team begin, nothing
 * takes the keyboard). */
function lines(): HTMLElement[] {
  return Array.from(tbody.value?.querySelectorAll<HTMLElement>(':scope > [data-path], :scope > [data-group]:not([data-group=""])') ?? []);
}

/**
 * On a group's head: ←/→ reach its buttons, ↑/↓ go to the line above or below (a row is selected,
 * as the rows' own arrows do), and ⌥↑/⌥↓ move the team among the teams. True when the key was
 * the head's.
 */
function onHeadKey(event: KeyboardEvent): boolean {
  const target = event.target as HTMLElement;
  const head = target.closest<HTMLElement>("[data-group]");
  if (!head || event.metaKey || event.ctrlKey) return false;
  const id = head.dataset.group ?? "";

  if (event.key === "ArrowLeft" || event.key === "ArrowRight") {
    if (event.altKey) return false;
    event.preventDefault();
    // The head, then its enabled buttons left to right, as a row's.
    const stops = [head, ...Array.from(head.querySelectorAll<HTMLElement>("button:not(:disabled)"))];
    stops[Math.min(stops.length - 1, Math.max(0, stops.indexOf(target) + (event.key === "ArrowRight" ? 1 : -1)))]?.focus();
    return true;
  }
  if (event.key !== "ArrowUp" && event.key !== "ArrowDown") return false;

  event.preventDefault();
  const by = event.key === "ArrowDown" ? 1 : -1;
  if (event.altKey) {
    if (!id) return true;
    nudgeTeam(id, by);
    // The head moved in the page: the keyboard stays on it.
    void nextTick(() => lines().find((line) => line.dataset.group === id)?.focus());
    return true;
  }

  const all = lines();
  const next = all[all.indexOf(head) + by];
  if (!next) return true;
  if (next.dataset.path !== undefined) selectProject(next.dataset.path);
  next.focus();
  next.scrollIntoView({ block: "nearest" });
  return true;
}

/** A double click or ↵ on a row: the project's Files window or its editor, as its settings or
 * Pitwall's say (lib/open). */
function openRow(path: string): void {
  openInWindow(path, "list");
}

/** The list is one Tab stop: arrows go along its rows and heads (a row is selected), ↵ opens the
 * project as a double click does, Space starts or stops. */
function onTableKey(event: KeyboardEvent): void {
  if (onHeadKey(event)) return;
  rowKeys(event, {
    move: selectProject,
    enter: openRow,
    space: (path) => {
      const project = rows.value.find((p) => p.path === path);
      if (project && project.status !== "busy") toggle(project);
    },
  });
}

/** ↓ in the search box goes on to the list's Tab stop. */
function focusSelected(): void {
  tbody.value?.querySelector<HTMLElement>('[tabindex="0"]')?.focus();
}

/* ---------- teams: menus and the small dialogs ---------- */

const menu = useNativeMenu();

/** Right-click on a row: the project's menu (window/ProjectMenu), and under it what the list does
 * with it: its team (another, a new one, or out of its own) and, while `pitwall://` links are
 * answered, its links to copy. */
function rowMenu(event: MouseEvent, project: Project): void {
  event.preventDefault();
  selectProject(project.path);
  const own = teamOf(project.path);
  const team: ProjectMenuSubEntry[] = teams.value
    .filter((each) => each.id !== own?.id)
    .map((each): ProjectMenuSubEntry => ({ kind: "item", key: `team-${each.id}`, label: t("team.moveTo", { team: each.name }), icon: "users", enabled: true, run: () => moveToTeam(project.path, each.id) }));
  team.push({ kind: "item", key: "team-new", label: t("team.newMenu"), icon: "plus", enabled: true, run: () => (teamAsk.value = { kind: "create", projects: [project.path] }) });
  if (own) team.push(menuSep("team-s"), { kind: "item", key: "team-leave", label: t("team.leave"), icon: "minus", enabled: true, run: () => void leaveTeam(project.path) });
  const extra: ProjectMenuEntry[] = [{ kind: "item", key: "team", label: t("team.kind"), icon: "users", sub: team, enabled: true }];
  // While `pitwall://` links are answered: the project's own, to copy (Raycast, Shortcuts, scripts).
  // Not for a name another listed project shares: a link on it does nothing.
  const named = projects.value.filter((other) => other.name === project.name).length;
  if (snapshot.value?.settings.cli?.links && named === 1) extra.push({ kind: "item", key: "copy-link", label: t("cli.copyLink"), icon: "copy", sub: linkEntries(project.path), enabled: true });
  // The row was just selected: ⇧⌘E opens this project's files.
  projectMenuView.value?.show(event, { kind: "project", path: project.path }, extra, true);
}

/** A project's `pitwall://` links, each copied by its line of the row's menu. */
function linkEntries(path: string): ProjectMenuSubEntry[] {
  const copy = (action: import("../lib/types").LinkAction) => () => void api.cliCopyLink(path, action);
  return [
    { kind: "item", key: "link-start", label: t("common.start"), icon: "play", enabled: true, run: copy("start") },
    { kind: "item", key: "link-restart", label: t("common.restart"), icon: "restart", enabled: true, run: copy("restart") },
    { kind: "item", key: "link-stop", label: t("common.stop"), icon: "stop", enabled: true, run: copy("stop") },
    menuSep("link-s"),
    { kind: "item", key: "link-show", label: t("cli.link.show"), icon: "window", enabled: true, run: copy("show") },
  ];
}

/* ---------- a project's menu, on every page ---------- */

const projectMenuView = ref<InstanceType<typeof ProjectMenu> | null>(null);

/** What the menu's rows do beyond the core, from a page: in the terminal panel (wherever it
 * stands, lib/panel), the Files window, the project's details, the Turlar page. */
const pageActs: Omit<ProjectMenuActs, "newCommand"> = {
  output: (path) => {
    settingsOpen.value = false;
    showOutput(path, null);
  },
  open: (path, kind) => {
    settingsOpen.value = false;
    if (kind === "shell") openInPanel(path, false);
    else openAsPlus(path, kind);
  },
  files: (path) => revealFiles(path),
  settings: (path) => {
    settingsAsked.value = path;
    revealProject(path);
  },
  lap: (path) => {
    settingsOpen.value = false;
    lapNewIn.value = path;
  },
  // A folder's rows are the terminal column's alone.
  pick: () => undefined,
  delta: (path) => {
    const project = snapshot.value?.projects.find((p) => p.path === path);
    if (!project) return;
    settingsOpen.value = false;
    askDeltaAbout(project.name, view.value === "overview");
  },
};

/** A row of the popover's or the mini tower's menu, done here (lib/projectMenu: `actsInMain`). */
function projectAct({ path, act }: ProjectAct): void {
  if (act === "output" || act === "files" || act === "settings" || act === "lap" || act === "delta") pageActs[act](path);
  else if (act === "newCommand") projectMenuView.value?.newCommand(path);
  else pageActs.open(path, act);
}

/** The Files windows open, as the sidebar lists them under Garage: each by its project's name. */
const openFiles = computed(() =>
  filesWindows
    .filter((win) => win.open)
    .map((win) => ({
      win,
      name: snapshot.value?.projects.find((p) => p.path === win.path)?.name ?? win.path.slice(win.path.lastIndexOf("/") + 1),
      // Its files with changes not saved: a dot beside its entry, folded away or not.
      unsaved: dirtyFiles(win.path).length,
    })),
);

/** The floating terminal card's entry in the sidebar, while the panel floats: its project's name; a
 * click brings the minimised card back, or minimises it (TerminalPanel: `foldCard`). */
const cardEntry = computed(() => (panelShown.value && panelStand.value === "float" && panelProject.value ? { name: panelProject.value.name } : null));

/** Right-click on the card's entry: minimise it, or put the panel along the bottom or in its window. */
function cardEntryMenu(at: MenuPoint): void {
  void menu.popup(at, [
    { text: t("terminal.minimize"), enabled: !terminalCollapsed.value, action: () => (terminalCollapsed.value = true) },
    "separator",
    { text: t("terminal.standDock"), action: () => standPanel("dock") },
    { text: t("terminal.standWindow"), action: () => standPanel("window") },
  ]);
}

/** A Files window's sidebar entry pressed: a folded window comes up, the one in front folds back,
 * one that is up behind another comes in front. */
function pressEntry(win: FilesWin): void {
  if (win.minimized) showFiles(win.path);
  else if (frontFiles() === win) minimizeFiles(win);
  else raiseFiles(win);
}

/** Right-click on a Files window's sidebar entry: fold it there, or close it. */
function filesMenu(at: MenuPoint, win: FilesWin): void {
  void menu.popup(at, [
    { text: t("files.minimize"), enabled: !win.minimized, action: () => minimizeFiles(win) },
    { text: t("common.close"), action: () => closeFiles(win.path) },
  ]);
}

/** Right-click on a team, on its head in the list or its entry in the sidebar. */
function teamMenu(at: MenuPoint, team: Team): void {
  const state = teamState(team);
  void menu.popup(at, [
    state.running
      ? { text: t("team.stop"), enabled: !state.busy, action: () => stopTeam(team.id) }
      : { text: t("team.start"), enabled: !state.busy && state.total > 0, action: () => startTeam(team.id) },
    "separator",
    { text: t("team.renameMenu"), action: () => (teamAsk.value = { kind: "rename", team }) },
    { text: t("team.delete"), action: () => (teamAsk.value = { kind: "delete", team }) },
  ]);
}

/** What a new team can take in: the listed projects in no team, in the list's order, with the
 * ones it was asked for (a row's "New team…") first and ticked, whatever team those are in. */
const teamChoices = computed(() => {
  const asked = teamAsk.value?.kind === "create" ? teamAsk.value.projects : [];
  const loose = looseProjects.value.filter((project) => !asked.includes(project.path));
  return [...projects.value.filter((project) => asked.includes(project.path)), ...loose].map((project) => ({ path: project.path, name: project.name }));
});

/** A name was given: a team is renamed, or made with the projects ticked and selected where the
 * list stands (its head, while the list draws it, shows its details). */
async function saveTeamName(name: string, projects: string[]): Promise<void> {
  const ask = teamAsk.value;
  if (ask?.kind === "rename") renameTeam(ask.team.id, name);
  if (ask?.kind !== "create") return;
  const team = await createTeam(name, projects);
  if (team) selectedTeamId.value = team.id;
}

function removeAskedTeam(): void {
  if (teamAsk.value?.kind === "delete") deleteTeam(teamAsk.value.team.id);
}

/** In full screen the traffic lights are gone, and so is the room kept for them. */
const fullscreen = ref(false);
let unlistenResize: UnlistenFn | null = null;

const terminalPanel = ref<InstanceType<typeof TerminalPanel> | null>(null);

/** A row's title: what a double click on it opens (lib/open; the list never opens a project in itself). */
const ROW_TITLES = { terminal: "window.rowTitleTerminal", files: "window.rowTitleFiles", editor: "window.rowTitle", list: "window.rowTitle" } as const;

/** ⌘T (Ctrl+Shift+T on Windows and Linux, lib/platform: terminalChord) puts the keyboard in the
 * terminal panel, on whatever page, wherever the panel stands, and pressed again folds it (lib/panel:
 * `focusPanel`); ⌘W closes what is in front (`closeFront`). */
function onKey(event: KeyboardEvent): void {
  // Under the first run's steps nothing of the window takes a key.
  if (setupOpen.value) return;
  if (terminalChord(event) && event.code === "KeyT" && (terminalPanel.value || (panelElsewhere.value && panelProject.value))) {
    event.preventDefault();
    // Held down, once; under a dialog (the panel's own too), not at all.
    if (!event.repeat && !document.querySelector("dialog[open]")) focusPanel();
  } else if (terminalChord(event) && event.code === "KeyJ" && !event.altKey && deltaOn.value) {
    // ⌘J (Ctrl+Shift+J off the Mac): Delta's bar takes the keyboard, on whatever page; never
    // under a dialog.
    event.preventDefault();
    if (!event.repeat && !document.querySelector("dialog[open]")) callDelta(view.value === "overview");
  } else if (closeChord(event)) {
    closeFront(event);
  } else if (reloadChord(event)) {
    reloadCanvas(event);
  } else if ((isMac ? event.metaKey : event.ctrlKey) && event.shiftKey && !event.altKey && event.code === "KeyE") {
    // ⇧⌘E: the selected project's files, in their floating window (files/FilesWindow); in such a
    // window, that one.
    event.preventDefault();
    if (!event.repeat && !document.querySelector("dialog[open]")) filesKey(event.target, shown.value?.path ?? null);
  } else canvasKey(event, isMac);
}

/**
 * ⌘W (lib/platform: closeChord) closes one thing at a time, what is in front: in a Files window the
 * tab shown, with none left the window (one with the keyboard in it takes the key itself,
 * files/FilesWindow); in the terminal panel, open, the tab shown, with none left the panel, folded.
 * The panel goes first when the keyboard is in it, else the Files window or the canvases, whichever
 * is in front. With neither up
 * the key is left to the Window menu's Close Window (macOS): the window closes, Pitwall stays in the
 * menu bar. So it is while a dialog is up, as before. A held key closes nothing more.
 */
function closeFront(event: KeyboardEvent): void {
  if (event.defaultPrevented || document.querySelector("dialog[open]")) return;
  const terminals = terminalPanel.value;
  const panel = terminals && !terminalCollapsed.value ? terminals : null;
  const files = frontFiles();
  const canvases = canvasesUp();
  if (!event.repeat && !panel && !files && !canvases) return;
  event.preventDefault();
  if (event.repeat) return;
  if (panel && (panelTyping.value || !(files || canvases))) panel.closeShown();
  else if (canvases && canvases.place()! > (files?.z ?? 0)) canvases.close();
  else if (files) closeShownTab(files);
}

/** ⌘R with the keyboard outside the canvases, as when one opened by itself: the canvas in front is
 * read again. Ctrl+R in a terminal is the shell's own. */
function reloadCanvas(event: KeyboardEvent): void {
  const canvases = canvasesUp();
  if (event.defaultPrevented || !canvases || (!isMac && panelTyping.value) || canvases.place()! < (frontFiles()?.z ?? 0) || document.querySelector("dialog[open]")) return;
  event.preventDefault();
  if (!event.repeat) canvases.reload();
}

let unlistenReveal: UnlistenFn | null = null;
let unlistenProject: UnlistenFn | null = null;
let unlistenFiles: UnlistenFn | null = null;
let unlistenFuelReveal: UnlistenFn | null = null;
let unlistenTerminal: UnlistenFn | null = null;
let unlistenFocus: UnlistenFn | null = null;
let unlistenWaiting: UnlistenFn | null = null;
let unlistenPage: UnlistenFn | null = null;
let unlistenCanvas: UnlistenFn | null = null;
let unlistenCanvasUp: UnlistenFn | null = null;
let unlistenProjectAct: UnlistenFn | null = null;
let unlistenDeltaAsked: UnlistenFn | null = null;

/** From the switcher (`/`): that page of the window. Settings opens over the page shown and "Add
 * project" asks for the folder; any other page closes Settings, which would cover it. */
function revealPage(page: Page, tab?: SettingsTab): void {
  if (page === "settings") openSettings(tab);
  else if (page === "canvases") showCanvas();
  else if (page === "add") void api.pickFolder();
  else {
    settingsOpen.value = false;
    // The first run's steps would cover it too: they are put off, not ended, and come up again.
    setupOpen.value = false;
    if (isFilter(page)) pick(page);
    else turnTo(page);
  }
}

// A page asked for from inside another (lib/checkpoint: the board for a run's card, the checkpoint).
watch(pageAsked, (page) => {
  if (!page) return;
  pageAsked.value = null;
  revealPage(page);
});

// Kontrol noktası goes with its sidebar row: with neither Bitbucket nor GitHub on, the page shown
// (or asked for by a notification that came before it went off) gives way to the Overview.
watch(
  [view, hostsOn, () => !!snapshot.value],
  ([page, on, ready]) => {
    if (page === "checkpoint" && ready && !on) view.value = "overview";
  },
  { immediate: true },
);

// Posta goes with its sidebar row too: turned off, its page gives way to the Overview.
watch(
  [view, mailOn, () => !!snapshot.value],
  ([page, on, ready]) => {
    if (page === "mail" && ready && !on) view.value = "overview";
  },
  { immediate: true },
);

// Google Chat's as Posta's.
watch(
  [view, gchatOn, () => !!snapshot.value],
  ([page, on, ready]) => {
    if (page === "gchat" && ready && !on) view.value = "overview";
  },
  { immediate: true },
);

// The projects folder's "Add a job to laps…" (lib/laps: `lapNewIn`): the Turlar page, whose new
// job's dialog opens there.
watch(lapNewIn, (path) => {
  if (path) revealPage("laps");
});

/** From the switcher (⌘↵ on a link) or a notification: select the project, even if a filter,
 * search or "Only favourites and open" hid it. Settings, which would cover it, closes. */
function revealProject(path: string): void {
  settingsOpen.value = false;
  setupOpen.value = false;
  view.value = "projects";
  showInList(path);
  selectProject(path);
}

/** A project the list doesn't draw (a filter, a search or "Only favourites and open" hid it): the
 * list goes to every project, where its row is. */
function showInList(path: string): void {
  if (rows.value.some((p) => p.path === path)) return;
  filter.value = "all";
  query.value = "";
  const project = projects.value.find((p) => p.path === path);
  if (project && !drawn(project)) setFavouritesOnly(false);
}

/** From outside the window: the project's Files window, over the page shown, with `file` (a path
 * of the project's) open in it when one is named; Settings, which would cover it, closes. */
function revealFiles(path: string, file?: string, line?: number): void {
  settingsOpen.value = false;
  showFiles(path);
  if (typeof file !== "string" || !file) return;
  const files = projectFiles(path);
  revealInTree(files, file);
  if (typeof line === "number" && line > 0) openLine(files, file, line);
  else openFile(files, file, true);
}

// A page's double click where its project opens in the list (lib/open).
watch(listRequest, (asked) => {
  if (asked) revealProject(asked.path);
});

// A project brought up on its terminal from outside the window (lib/open: pickRequest): selected
// in the list too, its row in sight; the keyboard stays in the terminal. A list that doesn't draw
// it (a filter, a search, "Only favourites and open") goes to every project for it.
watch(pickRequest, (asked) => {
  const path = asked?.path;
  if (!path || view.value !== "projects" || !projects.value.some((p) => p.path === path)) return;
  showInList(path);
  selectProject(path);
  void nextTick(() => lines().find((line) => line.dataset.path === path)?.scrollIntoView({ block: "nearest" }));
});

// Needs attention emptied while it was the list shown (the last project there no longer waits):
// the list goes to every project and selects the one the terminal panel shows, its row in sight;
// the keyboard stays where it is (the user's word, 2026-11-05). Picked while empty, it stays.
watch(
  () => (view.value === "projects" && filter.value === "waiting" ? pool.value.length : null),
  (left, was) => {
    if (left !== 0 || !was) return;
    filter.value = "all";
    const path = panelPath.value;
    if (!path || !projects.value.some((p) => p.path === path)) return;
    showInList(path);
    selectProject(path, false);
    void nextTick(() => lines().find((line) => line.dataset.path === path)?.scrollIntoView({ block: "nearest" }));
  },
);

/** From the switcher (⌘↵ on a command) or the Garage page: that command's output in the terminal
 * panel, open, on the page shown. */
function revealOutput(path: string, job: string): void {
  settingsOpen.value = false;
  showOutput(path, job);
}

/**
 * A Claude session in one of Pitwall's terminals brought up, from whatever page (or the popover,
 * the switcher, a notification): the terminal panel shows its project and tab, open, the keyboard
 * in it (TerminalPanel takes the request), on the page shown. On the Board page, given to Claude
 * from a card, that card is selected too (BoardView takes the request).
 */
async function revealTerminal(path: string, id: number): Promise<void> {
  settingsOpen.value = false;
  // In its own window, the panel hears it itself; the core brought that window up.
  if (!panelElsewhere.value) revealTab(path, id);
  pickOnPage(path);
  if (view.value !== "board") return;
  // The board's cards, to know whether one runs in that terminal.
  if (!boardLink) boardLink = connectBoard();
  await boardLink.then(
    () => undefined,
    () => undefined,
  );
  const cards = (board.value ?? []).filter((entry) => onBoard(entry, null, now.value));
  // The session that runs there: as the sessions' list tells it, else as the card started in that
  // terminal holds it (the list comes only once a page that shows it has opened).
  const session = sessions.value?.sessions.find((row) => row.origin.kind === "pitwall" && row.origin.terminal === id)?.id ?? cards.find((entry) => entry.terminal === id)?.session ?? null;
  // A session several cards hold works for the one given last (core/board.rs: `follow_board`).
  const card = cards
    .filter((entry) => entry.terminal === id || (session !== null && entry.session === session))
    .reduce<Card | null>((last, entry) => (!last || (entry.givenAt ?? 0) >= (last.givenAt ?? 0) ? entry : last), null);
  if (card) cardRequest.value = { id: card.id, path: card.path };
}

/** The Sessions page's "Open a Claude terminal" with no project of its own: one, in the terminal
 * panel, for the project selected in the list. */
/** Whenever the window comes back, the agents' home folders are looked for again (one look at a
 * folder each): Codex may have been installed meanwhile, and the found notice tells of it. */
function lookForAgents(): void {
  void api.lookForAgents().catch(() => undefined);
}

function openClaudeTerminal(): void {
  const project = selected.value ?? panelProject.value;
  if (project) openInPanel(project.path, true);
}

onMounted(async () => {
  window.addEventListener("keydown", onKey);
  window.addEventListener("focus", lookForAgents);
  registerProjectMenu((at, target, extra) => projectMenuView.value?.show(at, target, extra));
  // A row of the popover's or the mini tower's project menu that is done here.
  unlistenProjectAct = await listen<ProjectAct>("project-act", (event) => projectAct(event.payload));
  unlistenReveal = await listen<{ path: string; job: string }>("reveal-output", (event) => revealOutput(event.payload.path, event.payload.job));
  // `settings`: the project's settings asked for (the terminals' own window's project menu).
  unlistenProject = await listen<{ path: string; settings?: boolean }>("reveal-project", (event) => {
    if (event.payload.settings) settingsAsked.value = event.payload.path;
    revealProject(event.payload.path);
  });
  // Opened from the popover, the switcher or the mini tower where Settings › Projects says Files;
  // a chat's "Show in Files" in the terminals' own window, on its file.
  unlistenFiles = await listen<{ path: string; file?: string; line?: number }>("reveal-files", (event) => revealFiles(event.payload.path, event.payload.file, event.payload.line));
  // A click on the 90 % notification: the Fuel page.
  // Codex's alert opens it on Codex.
  unlistenFuelReveal = await listen<{ agent?: Agent } | null>("reveal-fuel", (event) => {
    fuelPicked.value = agentOf(event.payload?.agent);
    revealPage("fuel");
  });
  // Bringing up a Claude session that runs in one of Pitwall's terminals: that terminal.
  unlistenTerminal = await listen<{ path: string; id: number }>("reveal-terminal", (event) => void revealTerminal(event.payload.path, event.payload.id));
  // Opened from outside the window where Settings › Projects says its terminal (lib/open).
  // Its shortcut, from anywhere: the first thing that waits on the user, in the Overview's call.
  unlistenWaiting = await listen("reveal-waiting", () => {
    settingsOpen.value = false;
    view.value = "overview";
    void nextTick(openFirst);
  });
  // A canvas's notification, or its button in the terminals' own window (canvas.rs, `open`).
  unlistenCanvas = await listen<{ id: string | null }>("show-canvas", (event) => {
    settingsOpen.value = false;
    setupOpen.value = false;
    showCanvas(event.payload.id);
  });
  // An agent put a canvas up: it opens over what is shown, which stays as it is.
  unlistenCanvasUp = await listen<{ id: string }>("canvas-up", (event) => canvasCame(event.payload.id));
  unlistenFocus = await listen<{ path: string }>("focus-terminal", (event) => {
    settingsOpen.value = false;
    focusTerminal(event.payload.path);
    pickOnPage(event.payload.path);
  });
  // `/` in the switcher: one of the sidebar's pages.
  // A fuel alert's line in the list of what was missed opens the Fuel page on its agent; what a
  // lap's session waits on, the Turlar page with that run's dialog open (lib/laps: `lapAsked`).
  // A new version that waits (its notification, the popover's line, the tray's menu): its dialog.
  // A chat's settings button in the terminals' own window: Settings › Claude.
  unlistenPage = await listen<{ page: Page | "update" | "phone" | "night" | "gchat-asks"; tab?: SettingsTab; agent?: Agent; run?: string; lap?: string; path?: string }>("reveal-page", (event) => {
    if (event.payload.page === "phone") return openSettings("phone");
    if (event.payload.page === "update") return void (updateAsked.value = true);
    if (event.payload.page === "night") return showNight();
    // An agent's message that waits for a yes: its chat, where it stands over the box.
    if (event.payload.page === "gchat-asks") return void (gchatOn.value && (chatAsksOpen.value[0] ? openChat(chatAsksOpen.value[0].space) : revealPage("gchat")));
    if (event.payload.page === "checkpoint" && event.payload.path) checkpointPick.value = event.payload.path;
    if (event.payload.agent) fuelPicked.value = agentOf(event.payload.agent);
    if (event.payload.run) lapAsked.value = event.payload.run;
    if (event.payload.lap) lapNewIn.value = event.payload.lap;
    revealPage(event.payload.page, event.payload.tab);
  });
  // A question to Delta from the quick switcher's `?` (lib/deltaAsk): the bar's talk opens on its
  // answer on the Overview, the window brought up when asked to; a window the user has in sight
  // keeps its page, the talk opening over it.
  unlistenDeltaAsked = await listen<DeltaAsked>(DELTA_ASKED, (event) => {
    if (event.payload.show || !visible.value) revealPage("overview");
    deltaAsked(view.value === "overview");
  });
  // The panel back from its own window: as that window left it, open.
  unlistenPanelState = await listenPanelState(() => (terminalCollapsed.value = false));
  // Listening now: on its first opening the window comes up, with what the switcher sent meanwhile.
  void api.windowReady();
  const win = getCurrentWindow();
  const check = async (): Promise<void> => {
    fullscreen.value = await win.isFullscreen();
  };
  await check();
  unlistenResize = await win.onResized(() => void check());
});

onBeforeUnmount(() => {
  window.removeEventListener("keydown", onKey);
  window.removeEventListener("focus", lookForAgents);
  unlistenReveal?.();
  unlistenProject?.();
  unlistenFiles?.();
  unlistenFuelReveal?.();
  unlistenTerminal?.();
  unlistenFocus?.();
  unlistenWaiting?.();
  unlistenPage?.();
  unlistenCanvas?.();
  unlistenCanvasUp?.();
  unlistenProjectAct?.();
  unlistenDeltaAsked?.();
  registerProjectMenu(null);
  unlistenResize?.();
  unlistenPanelState?.();
});

let unlistenPanelState: (() => void) | null = null;

// The chequered flag's "Open in terminal" while the panel is in its own window: the new tab opens
// there (lib/flag: shellRequest).
watch(shellRequest, (request) => {
  if (!request || !panelElsewhere.value) return;
  shellRequest.value = null;
  askAway({ kind: "shell", path: request.path }, true);
});

/** How many of the project's commands started with its server and wait for the user. */
function heldCount(project: Project): number {
  return project.commands.filter((command) => command.held).length;
}

function server(project: Project): string {
  return meta(project, now.value);
}
</script>

<template>
  <div :class="['shell', { fullscreen, 'setup-on': setupOpen }]">
    <!-- What the window stands on (the night's road, in the dark theme): behind everything, the
         Overview's own page looks at it, every other page lays glass over it. -->
    <NightGround :page="setupOpen ? (setupStage === 'welcome' ? 'overview' : 'setup') : view" :panel="panelDocked ? COLLAPSED_HEIGHT : 0" :full="setupOpen" />
    <!-- Windows: Pitwall's own title bar across the top, the brand in it (the system's is off). -->
    <TitleBar
      v-if="isWindows"
      class="title-row"
      :version="update?.current ?? null"
      :next="update?.version ?? null"
      :update-button="updateButton"
      :installing="installing"
      @update="updateOpen = true"
    />
    <!-- The sidebar: one sheet of the HUD kit's glass (lib/hud/kit), flush to the window, its right
         line alone; under a modal its words dim and its glass stays (data-hglass). -->
    <aside class="sidebar" :inert="setupOpen" data-hroot="side" data-hglass data-h="sheet" data-bend="left" data-grid="0 0 0 0" data-cut="0 0 0 0" data-edge="r">
      <!-- Windows: the glass under Pitwall's own title bar, one with the sidebar's (its part over the
           sidebar, then the band on from its edge), and the pages' top line, which meets the
           sidebar's line in a cut corner (data-hframe: a line and no plate). Its cut, 8, is the
           sidebar's `--win-cut`. -->
      <template v-if="isWindows">
        <div class="win-cap" data-h="sheet" data-bend="left" data-edge="" data-grid="0 0 0 0" data-cut="0 0 0 0" aria-hidden="true"></div>
        <div class="win-band" data-h="sheet" data-edge="" data-grid="0 0 0 0" data-cut="0 0 0 0" aria-hidden="true"></div>
        <div class="win-frame" data-h="sheet" data-hframe data-bend="none" data-edge="tl" data-grid="0 0 0 0" data-cut="8 0 0 0" aria-hidden="true"></div>
      </template>
      <!-- "deep": the logo and name drag the window too; so does the strip under the traffic lights.
           macOS only (lib/platform: dragRegion): Linux has the system's title bar, Windows its own. -->
      <div v-if="!isWindows" class="brand" :data-tauri-drag-region="dragRegion">
        <PitwallGlyph :size="28" />
        <span>Pitwall</span>
        <!-- Across from the logo: the installed version, and in its place while a new one waits the
             way to it, a kit button in the run's tone that names the version coming. The version
             drags the window with the rest; the button takes its own click (Tauri leaves a button
             out of a drag region, as it does the toolbar's). -->
        <span v-if="update" class="brand-end">
          <button
            v-if="updateButton"
            type="button"
            class="update"
            data-h="btn"
            data-primary
            data-tone="run"
            data-cut="5"
            :disabled="installing"
            :aria-busy="installing"
            :aria-label="installing ? t('about.update.installing', { version: update.version ?? '' }) : t('update.button')"
            :title="installing ? undefined : t('update.button')"
            @click="updateOpen = true"
          >
            <!-- The label keeps its room under the spinner: the button never changes width. -->
            <span :class="['update-label', { 'update-hidden': installing }]">
              <Icon name="download" :size="13" />
              <span class="update-version">{{ update.version ?? update.current }}</span>
            </span>
            <Spinner v-if="installing" class="update-spin" :size="12" />
          </button>
          <span v-else class="version">{{ update.current }}</span>
        </span>
      </div>
      <!-- The filters, the teams and the pages: in a window too short for them all, they scroll
           between the brand and the foot. -->
      <div class="side-scroll" data-h="list">
        <!-- Where the window opens: the Overview, first of all. -->
        <nav :aria-label="t('overview.nav')" class="nav home">
          <button data-h="row" type="button" :class="{ on: view === 'overview' }" :aria-current="view === 'overview' ? 'page' : undefined" @click="turnTo('overview')">
            <Icon name="gauge" /> <span class="nav-label">{{ t("overview.nav") }}</span>
            <!-- The sessions that wait on you, as every surface counts them (`Snapshot.waiting`). -->
            <span v-if="snapshot?.waiting" class="count hot" :aria-label="t('popover.waiting', { count: snapshot.waiting })">{{ snapshot.waiting }}</span>
          </button>
        </nav>
        <nav :aria-label="t('window.filters')" class="nav filters">
          <button data-h="row"
            v-for="f in filters"
            :key="f.id"
            type="button"
            :class="{ on: view === 'projects' && filter === f.id }"
            :aria-current="view === 'projects' && filter === f.id ? 'page' : undefined"
            @click="pick(f.id)"
          >
            <Icon :name="f.icon" /> {{ t(f.label) }}
            <span :class="['count', { hot: f.id === 'waiting' && count(f.id) > 0 }]">{{ count(f.id) }}</span>
          </button>
        </nav>
        <div class="nav today">
          <button data-h="row" type="button" :class="{ on: view === 'day' }" :aria-current="view === 'day' ? 'page' : undefined" @click="turnTo('day')"><Icon name="calendar" /> {{ t("day.nav") }}</button>
          <button data-h="row" type="button" :class="{ on: view === 'sessions' }" :aria-current="view === 'sessions' ? 'page' : undefined" @click="turnTo('sessions')">
            <Icon name="sparkles" /> <span class="nav-label">{{ t("sessions.nav") }}</span>
          </button>
          <button data-h="row" type="button" :class="{ on: view === 'board' }" :aria-current="view === 'board' ? 'page' : undefined" @click="turnTo('board')">
            <Icon name="board" /> <span class="nav-label">{{ t("board.nav") }}</span>
          </button>
          <!-- The checkpoint: while Bitbucket or GitHub is there to read; its count is what waits on
               the user (red runs, runs that couldn't start, reviews asked). -->
          <button v-if="hostsOn" data-h="row" type="button" :class="{ on: view === 'checkpoint' }" :aria-current="view === 'checkpoint' ? 'page' : undefined" @click="turnTo('checkpoint')">
            <Icon name="pull-request" /> <span class="nav-label">{{ t("checkpoint.nav") }}</span>
            <span v-if="checkpointCount" class="deps-badge" :aria-label="t('checkpoint.waiting', { count: checkpointCount })">{{ checkpointCount }}</span>
          </button>
          <!-- Posta: while it is on; its count is the new mail written to the user, the red one what
               couldn't be sent. -->
          <button v-if="mailOn" data-h="row" type="button" :class="{ on: view === 'mail' }" :aria-current="view === 'mail' ? 'page' : undefined" @click="turnTo('mail')">
            <Icon name="mail" /> <span class="nav-label">{{ t("mail.nav") }}</span>
            <span v-if="mailFailed" class="laps-badge" :title="t('mail.failedCount', { count: mailFailed })" :aria-label="t('mail.failedCount', { count: mailFailed })">{{ mailFailed }}</span>
            <span v-if="mailFresh" class="deps-badge" :aria-label="t('mail.fresh', { count: mailFresh })">{{ mailFresh }}</span>
          </button>
          <!-- The chat page (Google Chat, the one service it has so far): while it is on; its count is what is written to the user. The floating
               window folds into this row. -->
          <button v-if="gchatOn" data-h="row" type="button" data-gchat class="gchat-row" :class="{ on: view === 'gchat' }" :aria-current="view === 'gchat' ? 'page' : undefined" @click="turnTo('gchat')">
            <Icon name="chat" /> <span class="nav-label">{{ t("gchat.page") }}</span>
            <span v-if="gchatFresh" class="deps-badge" :aria-label="t('gchat.fresh', { count: gchatFresh })">{{ gchatFresh }}</span>
          </button>
          <button data-h="row" type="button" :class="{ on: view === 'laps' }" :aria-current="view === 'laps' ? 'page' : undefined" @click="turnTo('laps')">
            <Icon name="laps" /> <span class="nav-label">{{ t("laps.nav") }}</span>
            <span v-if="lapsDot" class="nav-dot" data-h="dot" data-tone="lap" :data-pulse="lapsGoing > 0 ? '' : undefined" role="img" :aria-label="lapsDot" :title="lapsDot"></span>
            <span v-if="lapsBadge" class="laps-badge" :aria-label="t('laps.failing', { count: lapsBadge })">{{ lapsBadge }}</span>
          </button>
          <button data-h="row" type="button" :class="{ on: view === 'fuel' }" :aria-current="view === 'fuel' ? 'page' : undefined" @click="turnTo('fuel')">
            <Icon name="fuel" /> <span class="nav-label">{{ t("fuel.nav") }}</span>
            <span v-if="fuelBadge" :class="['fuel-badge', { low: fuelBadge.low, stale: fuelBadge.stale }]">{{ fuelBadge.text }}</span>
          </button>
          <button data-h="row" type="button" :class="{ on: view === 'deps' }" :aria-current="view === 'deps' ? 'page' : undefined" @click="turnTo('deps')">
            <Icon name="tools" /> <span class="nav-label">{{ t("deps.nav") }}</span>
            <span v-if="depsBadge" class="deps-badge" :aria-label="t('deps.group.attention', { count: depsBadge })">{{ depsBadge }}</span>
          </button>
          <!-- The canvases agents put up, all in one window that floats as a Files window does
               (src/canvas; Windows' own window tells nothing of whether it is up, so no arrow). -->
          <button v-if="snapshot?.canvasWindow" data-h="row" type="button" data-canvases class="canvases-row" @click="toggleCanvases">
            <Icon name="layout" /> <span class="nav-label">{{ t("canvas.title") }}</span>
            <span v-if="canvasesWaiting" class="deps-badge" :aria-label="t('canvas.waiting', { count: canvasesWaiting })">{{ canvasesWaiting }}</span>
            <Icon v-if="canvasHost() === 'main'" name="arrow-right" :size="13" :class="['files-go', { up: canvasesOpen }]" />
          </button>
        </div>
        <!-- The Files windows open, under Garage: a click brings a folded one up and in front, and
             folds one that is up back into its entry (files/FilesWindow); closed, it leaves the list. -->
        <!-- The floating terminal card, as a Files window: its entry while the panel floats, where a
             minimised card waits, by the terminal's mark and its project's name. -->
        <nav v-if="cardEntry" :aria-label="t('terminal.cardEntry', { name: cardEntry.name })" class="nav files-nav card-nav">
          <button data-h="row"
            type="button"
            data-terminal-card
            :aria-label="t('terminal.cardEntry', { name: cardEntry.name })"
            :title="t('terminal.cardEntry', { name: cardEntry.name })"
            @click="terminalCollapsed = !terminalCollapsed"
            @contextmenu.prevent="cardEntryMenu($event)"
          >
            <Icon name="terminal" /> <span class="nav-label">{{ cardEntry.name }}</span>
            <Icon name="arrow-right" :size="13" :class="['files-go', { up: !terminalCollapsed }]" />
          </button>
        </nav>
        <nav v-if="openFiles.length" :aria-label="t('files.openWindows')" class="nav files-nav">
          <button data-h="row"
            v-for="entry in openFiles"
            :key="entry.win.path"
            type="button"
            :data-files="entry.win.path"
            :aria-label="t('files.window', { name: entry.name })"
            :title="t('files.window', { name: entry.name })"
            @click="pressEntry(entry.win)"
            @contextmenu.prevent="filesMenu($event, entry.win)"
          >
            <Icon name="folder" /> <span class="nav-label">{{ entry.name }}</span>
            <span v-if="entry.unsaved" class="files-unsaved" :title="t('files.edit.unsavedCount', { count: entry.unsaved })" :aria-label="t('files.edit.unsavedCount', { count: entry.unsaved })"></span>
            <!-- → folded away (a click brings it up), ← up (a click folds it here). -->
            <Icon name="arrow-right" :size="13" :class="['files-go', { up: !entry.win.minimized }]" />
          </button>
        </nav>
      </div>
      <div class="nav foot">
        <button data-h="row" type="button" @click="api.pickFolder()"><Icon name="plus" /> {{ t("window.addProject") }}</button>
        <button data-h="row" type="button" :class="{ on: settingsOpen }" @click="openSettings()"><Icon name="settings" /> {{ t("common.settings") }}</button>
      </div>
    </aside>

    <!-- The page shown, and along its bottom the terminal panel, the same on every page: the page
         keeps the panel's tab row free (`COLLAPSED_HEIGHT`); open, the panel lies over it. -->
    <div class="pages" :inert="setupOpen">
    <div class="page" data-hroot="page" :style="{ marginBottom: panelDocked ? `${COLLAPSED_HEIGHT}px` : undefined }">
    <OverviewView v-if="view === 'overview'" @open-project="revealProject" @open-page="turnTo" />
    <DayView v-else-if="view === 'day'" />
    <FuelView v-else-if="view === 'fuel'" :terminal-project="panelHere ? (panelProject?.path ?? null) : null" @open-settings="(part, agent) => openSettings('claude', part, agent)" />
    <SessionsView
      v-else-if="view === 'sessions'"
      :claude-project="selected?.name ?? null"
      @open-project="revealProject"
      @open-settings="openSettings('claude')"
      @open-claude="openClaudeTerminal"
    />
    <BoardView v-else-if="view === 'board'" :project-path="selected?.path ?? null" @open-settings="openSettings('claude')" @open-integrations="openSettings('integrations')" />
    <CheckpointView v-else-if="view === 'checkpoint'" />
    <MailView v-else-if="view === 'mail'" @open-settings="openSettings('integrations')" />
    <GChatView v-else-if="view === 'gchat'" @open-settings="((gchatSettingsAsked = true), openSettings('integrations'))" />
    <LapsView v-else-if="view === 'laps'" @open-project="revealProject" />
    <DepsView v-else-if="view === 'deps'" @open-project="revealProject" @open-output="revealOutput" />

    <template v-else>
      <!-- Its heading and free space drag the window; the search box and buttons stay clickable.
           It spans the page, the details' room too: the heading on the left, the list's search,
           its choices and the teams on the right (the user's word, 2026-12-08). Out of the list's
           clip, which would cut the kit's plates of what lies over the details. -->
      <div class="toolbar" data-on-road :data-tauri-drag-region="dragRegion">
        <div class="heading">{{ heading }}</div>
        <label class="list-search" data-h="field">
          <Icon name="search" :size="13" />
          <input id="search" v-model="query" type="search" :placeholder="t('common.searchProjects')" :aria-label="t('common.searchProjects')" @keydown.down.prevent="focusSelected" />
        </label>
        <!-- Every project, or the favourites and those open or at work: the one shown is lit. -->
        <div class="list-scope" data-h="seg" role="group" :aria-label="t('window.favouritesOnly')">
          <button type="button" :class="{ on: !favouritesOnly }" :aria-pressed="!favouritesOnly" @click="setFavouritesOnly(false)">{{ t("window.scopeAll") }}</button>
          <button type="button" :class="{ on: favouritesOnly }" :aria-pressed="favouritesOnly" :title="t('window.favouritesOnly')" @click="setFavouritesOnly(true)">
            <Icon :name="favouritesOnly ? 'star-filled' : 'star'" :size="13" class="scope-icon" /><span class="scope-text">{{ t("window.scopeOpen") }}</span>
          </button>
        </div>
        <!-- The teams (team/TeamsDialog; no longer in the sidebar, the user's word, 2026-12-08). -->
        <button type="button" class="teams-open" data-h="btn" aria-haspopup="dialog" @click="teamsOpen = true">
          <Icon name="users" :size="13" />
          {{ t("team.section") }}
        </button>
      </div>
      <main class="main">

        <!-- An agent found on this Mac and on: told once, under the page's head (settings/AgentFound). -->
        <AgentFound :hidden="setupOpen" />

        <span id="rows-keys" class="sr-only">
          {{ t("common.rowKeys", { enter: enterKey() }) }}
          <template v-if="grouped">{{ t("team.headKeys", { up: keys("Alt+ArrowUp"), down: keys("Alt+ArrowDown") }) }}</template>
        </span>
        <!-- The list is one Tab stop: the selected row (or team's head) takes the focus; ↑/↓ move
             it along rows and heads, ←/→ reach a line's buttons. -->
        <div v-if="listShown" class="table" data-h="sheet" data-bend="left" data-cut="4 14 4 14" role="grid" :aria-label="heading" aria-describedby="rows-keys">
          <div :class="['thead', { grouped }]" role="row">
            <span role="columnheader">{{ t("window.col.project") }}</span>
            <span role="columnheader">{{ t("window.col.branch") }}</span>
            <span role="columnheader">{{ t("window.col.server") }}</span>
            <!-- Claude's column while it is the only agent on, as it always was; the agents' with more. -->
            <span role="columnheader">{{ t(namesAgent ? "window.col.agent" : "window.col.claude") }}</span>
            <span role="columnheader" :aria-label="t('window.col.actions')"></span>
          </div>
          <i class="thead-rule" data-h="rule" data-fade="right" aria-hidden="true"></i>
          <!-- Heads, rows and the line of an empty team are all the list's own children, one under
               the other: the keyboard (lib/rows) and the drag (lib/groupReorder) count on it. -->
          <div
            ref="tbody"
            data-h="list"
            :class="['tbody', { grouped }, drag.listClass()]"
            role="rowgroup"
            @keydown="onTableKey"
            @focusin="onListFocus"
            @focusout="onListBlur"
            @pointerover="onListPointer"
            @pointerleave="litTeam = null"
          >
            <template v-for="section in sections" :key="section.key">
              <TeamHead
                v-if="section.head"
                :team="section.team"
                :total="section.total"
                :running="section.running"
                :busy="section.busy"
                :selected="section.team !== null && section.team.id === selectedTeam?.id"
                :lit="section.team !== null && section.team.id === litTeam"
                :tab-stop="tabStop === headKey(section.team?.id ?? '')"
                :class="drag.lineClass(headKey(section.team?.id ?? ''))"
                :style="drag.lineStyle(headKey(section.team?.id ?? ''))"
                @pointerdown="section.team && drag.down($event, headKey(section.team.id))"
                @contextmenu="section.team && teamMenu($event, section.team)"
                @select="pressHead(section)"
              />
              <!-- A team's rows carry its line: the axis down their left and a branch to each dot,
                   the last one turning in round (`branch`, `last`); the projects in no team, none. -->
              <div
                v-for="(project, at) in section.rows"
                :key="project.path"
                role="row"
                :aria-selected="project.path === shown?.path"
                :tabindex="tabStop === rowKey(project.path) ? 0 : -1"
                :data-path="project.path"
                data-h="row"
                data-tick="5"
                :data-state="projectTick(project).state"
                :data-agent="projectTick(project).agent"
                data-picks-project
                :data-zone="zone(project)"
                :data-team="section.team?.id"
                :class="[
                  'trow',
                  {
                    selected: project.path === shown?.path,
                    branch: section.team !== null,
                    last: at === section.rows.length - 1,
                    lit: section.team !== null && section.team.id === litTeam,
                    chosen: section.team !== null && section.team.id === selectedTeam?.id,
                    'off-line': section.team !== null && offLine(rowKey(project.path), section.team),
                  },
                  drag.lineClass(rowKey(project.path)),
                ]"
                :style="section.team ? teamLineStyle(rowKey(project.path), section.team) : drag.lineStyle(rowKey(project.path))"
                :title="t(ROW_TITLES[openTarget(project.path, 'list')])"
                @pointerdown="drag.down($event, rowKey(project.path))"
                @click="select(project.path)"
                @dblclick="openRow(project.path)"
                @contextmenu="rowMenu($event, project)"
              >
                <span class="cell-project" role="gridcell">
                  <ServerDot class="server" :project="project" />
                  <span class="names">
                    <span class="name">
                      <span class="name-text">{{ project.name }}</span>
                      <MutedMark v-if="project.muted" />
                      <span v-if="heldCount(project)" class="held-badge" role="img" :aria-label="t('detail.held.count', { count: heldCount(project) })" :title="t('detail.held.count', { count: heldCount(project) })">
                        <Icon name="clock" :size="10" /><span class="badge-count">{{ heldCount(project) }}</span>
                      </span>
                      <span v-if="project.terminals.length" class="term-badge" role="img" :aria-label="t('window.openTerminals', { count: project.terminals.length })" :title="t('window.openTerminals', { count: project.terminals.length })">>_ <span class="badge-count">{{ project.terminals.length }}</span></span>
                    </span>
                    <span class="path" :title="project.path">{{ homePath(project.path) }}</span>
                  </span>
                </span>
                <span :class="['cell-git', { dirty: project.git?.changes }]" role="gridcell">{{ gitLine(project.git) || "—" }}</span>
                <span :class="['cell-server', { bad: project.status === 'crashed', on: project.status === 'running' }]" role="gridcell"><Marquee calm :text="server(project)" /></span>
                <!-- With more than one agent on, whose state it is: the mark of the session it speaks of. -->
                <span :class="['cell-claude', { hot: project.claude, live: !project.claude && project.claudeWorking, marked: namesAgent && rowAgent(project) }]" role="gridcell">
                  <AgentMark v-if="namesAgent && rowAgent(project)" :agent="rowAgent(project) ?? 'claude'" :size="12" />
                  <Marquee calm :text="claudeState(project, now) || '—'" />
                </span>
                <span class="cell-actions" role="gridcell" data-no-drag @click.stop @dblclick.stop>
                  <button
                    type="button"
                    class="icon"
                    data-h="btn"
                    data-quiet
                    tabindex="-1"
                    :aria-label="t(project.favourite ? 'window.unfavouriteName' : 'window.favouriteName', { name: project.name })"
                    :title="t(project.favourite ? 'window.favourite' : 'window.addFavourite')"
                    @click="api.setFavourite(project.path, !project.favourite)"
                  >
                    <Icon :name="project.favourite ? 'star-filled' : 'star'" :size="14" />
                  </button>
                  <button
                    type="button"
                    class="icon"
                    data-h="btn"
                    data-quiet
                    tabindex="-1"
                    :disabled="project.status === 'busy'"
                    :aria-label="t(project.status === 'running' ? 'common.stopName' : 'common.startName', { name: project.name })"
                    @click="toggleFrom($event, project)"
                  >
                    <Spinner v-if="project.status === 'busy'" />
                    <Icon v-else :name="project.status === 'running' ? 'stop' : 'play'" :size="14" />
                  </button>
                </span>
              </div>
              <!-- A team with no project yet: one line under its head says how one gets in. -->
              <div
                v-if="section.team && !section.rows.length"
                role="row"
                :data-hint="section.team.id"
                :data-team="section.team.id"
                :class="['ghint', { lit: section.team.id === litTeam, chosen: section.team.id === selectedTeam?.id }, drag.lineClass(hintKey(section.team.id))]"
                :style="teamLineStyle(hintKey(section.team.id), section.team)"
              >
                <span role="gridcell" aria-colspan="5">{{ t(section.total ? "window.favouritesHidden" : "team.empty") }}</span>
              </div>
            </template>
          </div>
        </div>

        <section v-else class="empty">
          <PitwallGlyph :size="44" />
          <template v-if="hiddenCount && !query.trim()">
            <p>{{ t("window.favouritesHidden") }}</p>
          </template>
          <!-- Only the projects folder's agents wait: it is no row of the list, so it is named here. -->
          <button v-else-if="filter === 'waiting' && !query.trim() && snapshot?.root?.claude" type="button" class="control" data-h="btn" @click="api.openClaude(snapshot.root.path)">{{ snapshot.root.name }} · {{ claudeState(snapshot.root, now) }}</button>
          <template v-else-if="projects.length">
            <p>{{ t("window.noMatch") }}</p>
          </template>
          <template v-else>
            <p>{{ t("window.emptyLine1") }}<br />{{ t("window.emptyLine2") }}</p>
            <button type="button" class="control" @click="api.pickFolder()">{{ t("common.addProject") }}</button>
          </template>
        </section>

        <!-- Projects that appeared in the projects folder, offered under the list. -->
        <ProjectSuggestions />
      </main>

      <!-- A selected team's details take the pane; else the selected project's. -->
      <TeamDetail v-if="selectedTeam" :team="selectedTeam" />
      <ProjectDetail v-else-if="selected" :project="selected" />
      <!-- Nothing to show: the panel stays blank but keeps its place, so the layout never jumps.
           The middle panel already shows the glyph and what to do. -->
      <section v-else class="detail-empty" :aria-label="t('window.projectDetails')"></section>
    </template>
    </div>

    <!-- Delta's bar (window/assistant): at the Overview's foot while Delta is on, over another page
         once ⌘J called it; above the panel's tab row, under the open panel. Beside the page, never
         in it: over another page its boxes are roots of the kit's own, and the kit masks no words
         of a root under one that stands in its own DOM. -->
    <AssistantBar :overview="view === 'overview'" :style="{ '--delta-floor': panelDocked ? `${COLLAPSED_HEIGHT}px` : '0px' }" @settings="deltaSettings" />

    <!-- The panel's project's outputs and terminals; not before there is a project, nor under the
         first run's steps. Going into a window of its own it fades away, and coming back it comes
         up where it stands, rather than going or coming at once (the user's word; TerminalPanel's
         `stand-*` styles). -->
    <Transition name="stand">
      <!-- The HUD kit's panel root: docked, one band flush to the sidebar and the window's foot and
           right edge, its top line alone; floating, a pane of its own with its cuts. -->
      <TerminalPanel
        v-if="panelShown && panelProject"
        ref="terminalPanel"
        data-hroot="panel"
        data-h="pane"
        :data-edge="panelDocked ? 't' : undefined"
        :data-cut="panelDocked ? '0 0 0 0' : '8 8 8 8'"
        :data-float="panelDocked ? undefined : '1'"
        :project="panelProject"
        :stand="panelStand"
        @open-settings="(tab) => openSettings(tab ?? 'terminal')"
      />
    </Transition>
    </div>

    <!-- The first run's steps, over the sidebar and the pages, which take nothing while they are up. -->
    <Transition name="setup">
      <SetupView
        v-if="setupOpen"
        class="setup-layer"
        :fade="setupFade"
        :covered="settingsOpen"
        @done="setupOpen = false"
        @stage="setupStage = $event"
        @open-phone="openSettings('notifications', 'phone')"
      />
    </Transition>

    <!-- The selected project's files, floating over whatever page is up (⇧⌘E, the details' button). -->
    <FilesWindows />
    <!-- Google Chat: its chats beside the work, and its dialogs over any page. -->
    <template v-if="gchatOn"><GChatFloat v-if="chatFloatOpen || chatFloatTabs.length" /><GOver /></template>

    <!-- A project's right click on a page (lib/projectMenu: `showProjectMenu`). -->
    <ProjectMenu ref="projectMenuView" :acts="pageActs" />

    <SettingsView v-if="settingsOpen" :start-tab="settingsTab" :start-part="settingsPart" :start-agent="settingsAgent" @close="settingsOpen = false" @open-update="updateOpen = true" @open-setup="openSetup" @open-whats-new="whatsNewOpen = true" />
    <!-- Opened from Settings › About too: the later dialog comes up over that one. -->
    <UpdateDialog v-if="updateOpen && update" :update="update" @close="updateOpen = false" />
    <!-- What was open at the last quit, asked once; then this version's notes, which Settings
         › About opens too. -->
    <ResumeDialog v-if="resumeOffer" :offer="resumeOffer" @close="resumeClosed = true" />
    <WhatsNewDialog v-if="whatsNewOpen" @close="whatsNewOpen = false" />
    <FlagDialog />
    <!-- Files with changes not saved, asked about before a tab, a Files window or Pitwall closes. -->
    <UnsavedDialog />
    <MailQuitAsk />
    <!-- The teams' dialog, from the projects page's top right; over it, or over the list or the
         team's details, naming a team (a new one, or a rename) and deleting one (lib/teams: teamAsk). -->
    <TeamsDialog v-if="teamsOpen" :covered="teamAsk !== null" @close="teamsOpen = false" />
    <TeamNameDialog v-if="teamAsk?.kind === 'create'" :name="null" :choices="teamChoices" :picked="teamAsk.projects" @save="saveTeamName" @close="teamAsk = null" />
    <TeamNameDialog v-else-if="teamAsk?.kind === 'rename'" :name="teamAsk.team.name" @save="saveTeamName" @close="teamAsk = null" />
    <TeamDeleteDialog v-else-if="teamAsk?.kind === 'delete'" :team="teamAsk.team" @remove="removeAskedTeam" @close="teamAsk = null" />
    <!-- A chat's start: the project's first chat asked once, a session open elsewhere, a failure
         (lib/chat/open: chatAsks), one at a time. -->
    <StartChatDialog v-if="chatAsks.length" :key="chatAsks[0].id" :ask="chatAsks[0]" />
    <!-- A CI run's details, over whichever page asked for it (the Overview, a project's details). -->
    <!-- What came of a night shift: once the window is up after it, and when it is asked for again. -->
    <NightSummary v-if="over && nightShown" :shift="over" @board="showNightBoard" @close="closeNight" />
    <RunCall v-if="runCall" :key="runCall" :path="runCall" @close="runCall = null" />
    <!-- A card's ClickUp task, over whichever page opened it (the board, a session's details). -->
    <TaskWindow v-if="taskAsked" :ask="taskAsked" @close="taskAsked = null" />
  </div>
</template>

<style scoped>
/* No clip of its own: the body clips the window (styles/tokens.css), and a clip here would be
   the HUD kit's scroller for the sidebar's and the docked panel's glass, faded along the window's
   edges. */
.shell {
  position: relative;
  height: 100%;
  display: flex;
}

/* Right of the sidebar: the page, and along its bottom the terminal panel (TerminalPanel). */
.pages {
  position: relative;
  flex: 1 1 auto;
  min-width: 0;
  display: flex;
  flex-direction: column;
}

/* The page, less the panel's tab row; its own parts lie side by side, as they did in the
   window. */
.page {
  flex: 1 1 auto;
  min-height: 0;
  display: flex;
  overflow: clip;
}

/* Windows: the title bar over the sidebar and the pages, on the kit's glass, one with the sidebar's,
   the night's road (or the day's) going under both as it goes under the pages. The pages' top line
   meets the sidebar's line in a cut corner. The sidebar's first row is level with a page's heading.
   The shell and the pages are see-through, as they are on macOS. */
:root[data-platform="windows"] .shell {
  display: grid;
  grid-template: auto minmax(0, 1fr) / auto minmax(0, 1fr);
  background: transparent;
}

/* The sidebar's glass under the title bar, down to where the sidebar's own line begins (the cut's
   height below the bar): its bend and its width the sidebar's, so the two are one glass. */
.win-cap {
  position: absolute;
  left: 0;
  top: calc(-36px - var(--win-cut));
  width: 100%;
  height: calc(36px + var(--win-cut));
  pointer-events: none;
}

.win-band {
  position: absolute;
  left: 100%;
  top: calc(-36px - var(--win-cut));
  width: calc(100vw - 100%);
  height: 36px;
  pointer-events: none;
}

/* The pages' top line and its cut corner alone, the cut's height: the sidebar's own line goes on
   below it, so everything under the title bar stands as it did. */
.win-frame {
  position: absolute;
  left: calc(100% - 1px);
  top: calc(-1 * var(--win-cut));
  width: calc(100vw - 100% + 1px);
  height: var(--win-cut);
  pointer-events: none;
}

:root[data-platform="windows"] .pages {
  /* The edge the pages had keeps its room, so nothing in them moves: its line is the kit's. */
  border-top: 1px solid transparent;
  border-left: 1px solid transparent;
  background: transparent;
}

/* A page keeps clear of that corner (`.page` clips already). */
:root[data-platform="windows"] .page {
  border-top-left-radius: 9px;
}

.title-row {
  grid-column: 1 / -1;
}

/* The first run's steps lie over the sidebar and the pages, under Windows' title bar. */
:root[data-platform="windows"] .setup-layer {
  grid-area: 2 / 1 / 3 / -1;
}

/* While the first run is up, the sidebar and the pages stand unseen (the terminal panel isn't there
   then): the night road alone is under it. */
.setup-on > .sidebar {
  visibility: hidden;
}

.setup-on > .pages {
  display: none;
}

.setup-leave-active {
  transition: opacity 0.3s ease;
}

.setup-leave-to {
  opacity: 0;
}

@media (prefers-reduced-motion: reduce) {
  .setup-leave-active {
    transition: none;
  }
}

:root[data-platform="windows"] .sidebar {
  --win-cut: 8px;
  position: relative;
  margin-top: var(--win-cut);
  padding-top: calc(11px - var(--win-cut));
  border-right: 0;
}

/* Glass over the night's road in the dark theme (styles/night.css: `--glass-blur`), a ground of its
   own in the light one. */
.sidebar {
  width: 232px;
  flex-shrink: 0;
  display: flex;
  flex-direction: column;
  padding: 0 10px 14px;
  background: var(--bg-sidebar);
  border-right: 1px solid var(--line);
  -webkit-backdrop-filter: var(--glass-blur);
  backdrop-filter: var(--glass-blur);
}

/* No traffic lights: the brand moves up, level with the toolbar heading. So it is on Windows and
   Linux, whose title bar sits above the window's content rather than over it. */
.shell.fullscreen .brand,
:root:not([data-platform="mac"]) .brand {
  padding-top: 13px;
}

/* Reaches the window's top edge, room for the traffic lights included, and the sidebar's full
   width, so the whole corner drags the window. */
.brand {
  display: flex;
  align-items: center;
  gap: 10px;
  margin: 0 -10px;
  padding: 44px 18px 18px;
  font-size: 15px;
  font-weight: 600;
  color: var(--text-brand);
}

/* A long version gives way; the button beside it never does. */
.brand-end {
  margin-left: auto;
  min-width: 0;
  display: inline-flex;
  align-items: center;
  gap: 8px;
}

.version {
  min-width: 0;
  font-family: var(--font-mono);
  font-size: 11px;
  font-weight: 400;
  color: var(--text-subtle);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

/* The kit's plate (data-h="btn") with the arrow and the version coming, or the spinner over them. */
.update {
  position: relative;
  height: 26px;
  flex-shrink: 0;
  padding: 0 9px 0 8px;
  border: 0;
  background: transparent;
}

.update-label {
  display: inline-flex;
  align-items: center;
  gap: 6px;
}

.update-hidden {
  visibility: hidden;
}

.update-version {
  font-family: var(--font-mono);
  font-size: 11.5px;
  font-weight: 500;
}

.update-spin {
  position: absolute;
  inset: 0;
  margin: auto;
}

.nav {
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.nav button {
  display: flex;
  align-items: center;
  gap: 8px;
  height: 34px;
  padding: 0 10px;
  border: 0;
  border-radius: var(--radius-control);
  background: transparent;
  font-size: 13px;
  color: var(--text-nav);
  text-align: left;
}

.nav button:hover {
  background: var(--bg-nav-hover);
}

.nav button.on {
  background: var(--bg-lit);
  color: var(--text-strong);
}

/* The page shown, on the night's road (styles/night.css): a faint fill in a hairline, as a selected row. */
:root[data-surface="main"][data-theme="dark"] .nav button.on:not(.dragging) {
  box-shadow: inset 0 0 0 1px var(--line-selected);
}

.count {
  margin-left: auto;
  font-size: 12px;
  color: var(--text-subtle);
  font-variant-numeric: tabular-nums;
}

.count.hot {
  color: var(--claude);
  font-weight: 700;
}

/* The filters stand apart from the Overview above them, as the pages do from the filters. */
.filters,
.today {
  margin-top: 12px;
}

/* The Files windows open, under the pages. */
.files-nav {
  margin-top: 12px;
}

/* The card's entry and the Files windows' read as one list. */
.files-nav + .files-nav {
  margin-top: 0;
}

.files-go {
  flex-shrink: 0;
  margin-left: auto;
  color: var(--text-subtle);
  transition: transform 200ms ease;
}

.files-go.up {
  transform: rotate(180deg);
}

@media (prefers-reduced-motion: reduce) {
  .files-go {
    transition: none;
  }
}

.canvases-row .deps-badge + .files-go {
  margin-left: 8px;
}

.files-nav button:hover .files-go,
.canvases-row:hover .files-go {
  color: var(--text-strong);
}

/* A Files window with changes not saved: the tab's dot, beside its entry. */
.files-unsaved {
  flex-shrink: 0;
  width: 7px;
  height: 7px;
  margin-left: auto;
  border-radius: 50%;
  background: var(--text-soft);
}

.files-unsaved + .files-go {
  margin-left: 8px;
}

/* A long name gives way; the badge beside it never does. */
.nav-label {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
}

/* Claude's: the session's share left, beside Fuel. */
.fuel-badge {
  flex-shrink: 0;
  margin-left: auto;
  font-family: var(--font-mono);
  font-size: 12px;
  color: var(--claude-text);
  white-space: nowrap;
}


.fuel-badge.low {
  color: var(--crash-text);
}

.fuel-badge.stale {
  color: var(--text-subtle);
}

/* The jobs whose last run failed, beside Turlar: the failure red. */
.laps-badge {
  flex-shrink: 0;
  margin-left: auto;
  font-size: 12px;
  font-weight: 600;
  font-variant-numeric: tabular-nums;
  color: var(--crash-text);
}

/* An entry's state light, as the canvas has it: the kit's dot (data-h="dot", drawn by the kit,
   the CSS glass's own without it), right before the entry's count. Turlar's: a run going
   (breathing) or a result not opened yet, before the failures' count when both show. */
.nav-dot {
  width: 7px;
  height: 7px;
  margin-left: auto;
}

.nav-dot + .laps-badge {
  margin-left: 0;
}

/* The projects whose dependencies need you, beside Garage: the attention yellow. */
.deps-badge {
  flex-shrink: 0;
  margin-left: auto;
  font-size: 12px;
  font-weight: 600;
  font-variant-numeric: tabular-nums;
  color: var(--warn);
}

/* Posta's: what couldn't be sent stands right before its new mail. */
.laps-badge + .deps-badge {
  margin-left: 0;
}

:root[data-theme="light"] .deps-badge {
  color: var(--warn-text);
}

/* All the room between the brand and the foot. Too short for what it holds (a small window,
   many teams), it scrolls: its bar takes the sidebar's own padding, and what it holds keeps its
   width (the sidebar's 232px less its padding and line), so nothing shifts when the bar comes.
   The room around is for the keyboard's ring, which the scrolling would cut. */
.side-scroll {
  flex: 1 1 auto;
  min-height: 0;
  margin: -3px -10px 0 -3px;
  padding: 3px 0 3px 3px;
  overflow-x: hidden;
  overflow-y: auto;
}

.side-scroll > .nav {
  width: 211px;
}

.foot {
  flex-shrink: 0;
  padding-top: 6px;
}

/* The shortest window (560px): the sidebar's parts close up, each entry as tall as ever, so that
   all of them show without scrolling. */
@media (max-height: 600px) {
  .sidebar {
    padding-bottom: 8px;
  }

  .brand {
    padding-bottom: 8px;
  }

  .filters,
  .today,
  .files-nav {
    margin-top: 6px;
  }

  .foot {
    padding-top: 2px;
  }
}

/* The page's head lies over it (`.toolbar`): the list begins under it. */
.main {
  flex-grow: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  padding-top: 56px;
  overflow: clip;
}

/* The page's head, over the list and the details' room alike (the pages' top), its right edge on
   the details' (their 12px). */
.toolbar {
  container-type: inline-size;
  position: absolute;
  top: 0;
  left: 0;
  right: 0;
  z-index: 3;
  height: 56px;
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 0 12px 0 20px;
}

/* A narrow page gives the heading's room and then the search box's to the list's two choices,
   whose names are never cut. */
.heading {
  font-size: 15px;
  font-weight: 600;
  flex-grow: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

/* The search box, as the Board page's: its glass, then the field. */
.list-search {
  display: flex;
  align-items: center;
  gap: 7px;
  width: 220px;
  min-width: 64px;
  height: 30px;
  padding: 0 10px;
  border: 1px solid var(--line-strong);
  border-radius: var(--radius-control);
  background: var(--bg-input);
  color: var(--text-subtle);
  cursor: text;
}

.list-search svg {
  flex-shrink: 0;
}

.list-search input {
  -webkit-appearance: none;
  appearance: none;
  flex-grow: 1;
  min-width: 0;
  padding: 0;
  border: 0;
  outline: none;
  background: transparent;
  color: var(--text);
  font: inherit;
  font-size: 13px;
}

.list-search:focus-within {
  outline: 2px solid var(--focus-ring);
  outline-offset: 1px;
}

.list-search input::placeholder {
  color: var(--text-faint);
}

.control {
  height: 30px;
  padding: 0 12px;
  border: 1px solid var(--line-strong);
  border-radius: var(--radius-control);
  background: var(--bg-control);
  font-size: 13px;
}

.control:hover:not(:disabled) {
  background: var(--bg-control-hover);
}


.control:disabled {
  opacity: 0.4;
  cursor: default;
}

/* All, or the favourites and those open: the Board page's columns-or-list trough, with words. */
.list-scope {
  flex-shrink: 0;
  display: inline-flex;
  align-items: center;
  gap: 2px;
  height: 30px;
  padding: 2px;
  border: 1px solid var(--line-strong);
  border-radius: var(--radius-control);
  background: var(--bg-input);
}

.list-scope button {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  height: 24px;
  padding: 0 10px;
  border: 0;
  border-radius: 5px;
  background: transparent;
  font-size: 12.5px;
  color: var(--text-subtle);
  white-space: nowrap;
}

.list-scope button:hover {
  color: var(--text);
}

.list-scope button.on {
  background: var(--bg-control-on);
  color: var(--text-strong);
}

/* In the light theme, the segmented control the settings have: a grey trough, the one chosen white. */
:root[data-theme="light"] .list-scope {
  background: var(--bg-seg);
}

:root[data-theme="light"] .list-scope button.on {
  background: var(--bg-seg-on);
  box-shadow: var(--shadow-seg-on);
}

.scope-icon {
  display: none;
}

/* Without room for its words once the heading and the search box have given theirs, the second
   choice is its star alone (still its tooltip, and read out). The head spans the details too: 800px
   of it is the list's 409px of old, beside the details' 392px. */
@container (max-width: 800px) {
  .list-scope button:last-child {
    width: 30px;
    padding: 0;
  }

  .scope-icon {
    display: block;
  }

  .scope-text {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
}

.table {
  container: project-table / inline-size;
  display: flex;
  flex-direction: column;
  min-height: 0;
  flex-grow: 1;
}

.thead,
.trow {
  display: grid;
  grid-template-columns: minmax(0, 1.3fr) minmax(0, 1fr) minmax(0, 1fr) minmax(0, 0.9fr) 76px;
  gap: 12px;
  align-items: center;
}

/* A list too narrow for five columns keeps the project's name readable: the branch goes first, then
   the agent, last the server's words, whose dot stands beside the name, and the open terminals'
   mark (the details, beside the list, say them all). The default window keeps every one. */
@container project-table (max-width: 600px) {
  .thead,
  .trow {
    grid-template-columns: minmax(0, 1.6fr) minmax(0, 1fr) minmax(0, 0.9fr) 76px;
  }

  .thead > :nth-child(2),
  .trow > .cell-git {
    display: none;
  }
}

@container project-table (max-width: 440px) {
  .thead,
  .trow {
    grid-template-columns: minmax(0, 1.7fr) minmax(0, 0.9fr) 76px;
  }

  .thead > :nth-child(4),
  .trow > .cell-claude.cell-claude {
    display: none;
  }
}

@container project-table (max-width: 340px) {
  .thead,
  .trow {
    grid-template-columns: minmax(0, 1fr) 76px;
    gap: 6px;
  }

  .thead > :nth-child(3),
  .trow > .cell-server,
  .trow .term-badge.term-badge {
    display: none;
  }
}

/* A head as narrow as its column cuts its name, as the rows do. */
.thead > span {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

/* Fixed height: the details header (toolbar 56 + 38 = 94px) lines up with this line. */
.thead {
  flex-shrink: 0;
  height: 38px;
  padding: 0 30px 0 20px;
  font-size: 11px;
  font-weight: 600;
  letter-spacing: 0.06em;
  text-transform: uppercase;
  color: var(--text-subtle);
  border-bottom: 1px solid var(--line-soft);
}

:lang(zh) .thead,
:lang(ja) .thead {
  letter-spacing: 0;
}

/* In groups the rows stand 20px further in, for their team's line (`.trow.branch`). */
.thead.grouped {
  padding-left: 40px;
}

/* Fills the panel down to the terminals, so a row can be dragged anywhere in it (dropped in the
   empty space it slides up to the last place) and its shadow is never cut. The same room on
   every side; a dragged row keeps it from the edges too (lib/groupReorder). */
.tbody {
  container: project-rows / inline-size;
  flex: 1 1 auto;
  min-height: 0;
  overflow-y: auto;
  padding: 10px;
}

/* In groups, each head brings its own room above it (team/TeamHead). */
.tbody.grouped {
  padding-top: 0;
}

.trow {
  padding: 7px 10px;
  border-radius: 8px;
  cursor: pointer;
}

/* In groups every row stands 20px in: room for its team's line, at x 8 of the list (the head
   draws its top), or for nothing (the projects in no team). */
.tbody.grouped > :is(.trow, .ghint) {
  margin-left: 20px;
}

/* A team's line through its rows: the axis down the row's left (-13..-11, the head's x 8) and a
   square branch to the dot, stopping 4px short of it (the dot's middle is at 18). The last row's
   axis turns into its branch round. Faint at rest, a step up while the pointer is on the team,
   bright while it is selected (the head's colours: team/TeamHead). */
.trow.branch,
.ghint {
  --tie: var(--team-line);
  position: relative;
}

:is(.trow.branch, .ghint).lit {
  --tie: var(--team-line-hover);
}

:is(.trow.branch, .ghint).chosen {
  --tie: var(--team-line-selected);
}

.trow.branch::before,
.trow.branch::after {
  content: "";
  position: absolute;
  pointer-events: none;
  transform: translateY(var(--tie-shift, 0px));
}

.trow.branch::before {
  left: -13px;
  top: 0;
  bottom: 0;
  width: 2px;
  background: var(--tie);
}

.trow.branch::after {
  left: -11px;
  top: calc(50% - 1px);
  width: 20px;
  height: 2px;
  background: var(--tie);
}

.trow.branch.last::before {
  bottom: auto;
  width: 22px;
  height: calc(50% + 1px);
  box-sizing: border-box;
  border-left: 2px solid var(--tie);
  border-bottom: 2px solid var(--tie);
  border-bottom-left-radius: 10px;
  background: none;
}

.trow.branch.last::after {
  content: none;
}

/* A row on its own ground (selected, or under the pointer while nothing is dragged), and a row
   away from its piece of the line while a project is dragged (`off-line`: the one in hand, one
   slid aside): its branch stops 4px short of the ground's edge (x -4) instead of running in to
   the dot, drawing back and out again as that comes and goes. */
.trow.branch::after,
.trow.branch.last::before {
  transition:
    width 140ms ease-out,
    border-bottom-left-radius 140ms ease-out;
}

@media (prefers-reduced-motion: reduce) {
  .trow.branch::after,
  .trow.branch.last::before {
    transition: none;
  }
}

.trow.branch.selected::after,
.trow.branch.off-line::after,
.tbody:not(.reordering) > .trow.branch:hover::after {
  width: 7px;
}

.trow.branch.last.selected::before,
.trow.branch.last.off-line::before,
.tbody:not(.reordering) > .trow.branch.last:hover::before {
  width: 9px;
  border-bottom-left-radius: 9px;
}

/* While a drag is on, a team's line stands still where its head is (`--tie-shift`:
   teamLineStyle): each piece takes back its row's move at the row's own pace, so the two cancel
   out, and the row in hand leaves its piece in its place. A carried row follows the pointer at
   once and settles at the pace it settles at. Only the branches' length moves. */
.tbody.reordering > .trow.branch::before,
.tbody.reordering > .trow.branch::after,
.tbody.reordering > .ghint::before {
  transition:
    transform 180ms cubic-bezier(0.2, 0.8, 0.2, 1),
    width 140ms ease-out,
    border-bottom-left-radius 140ms ease-out;
}

.tbody.reordering > .trow.branch.carried::before,
.tbody.reordering > .trow.branch.carried::after,
.tbody.reordering > .ghint.carried::before {
  transition:
    width 140ms ease-out,
    border-bottom-left-radius 140ms ease-out;
}

.tbody.reordering > .trow.branch.carried.settling::before,
.tbody.reordering > .trow.branch.carried.settling::after,
.tbody.reordering > .ghint.carried.settling::before {
  transition:
    transform 160ms ease-out,
    width 140ms ease-out,
    border-bottom-left-radius 140ms ease-out;
}

/* The new order takes over: nothing moves, the branches still reach out again. */
.tbody.frozen > .trow.branch::before,
.tbody.frozen > .trow.branch::after,
.tbody.frozen > .ghint::before {
  transition:
    width 140ms ease-out,
    border-bottom-left-radius 140ms ease-out !important;
}

@media (prefers-reduced-motion: reduce) {
  .tbody.reordering > .trow.branch::before,
  .tbody.reordering > .trow.branch::after,
  .tbody.reordering > .ghint::before,
  .tbody.frozen > .trow.branch::before,
  .tbody.frozen > .trow.branch::after,
  .tbody.frozen > .ghint::before {
    transition: none !important;
  }
}

/* The line of a team with no project yet: its head's line comes down dashed and turns toward
   the words, where a row's dot would be. The words, not the line, are cut short. */
.ghint {
  display: flex;
  align-items: center;
  height: 32px;
  padding: 0 10px 0 14px;
  font-size: 12px;
  color: var(--text-subtle);
  white-space: nowrap;
}

.ghint > span {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
}

.ghint::before {
  content: "";
  position: absolute;
  pointer-events: none;
  transform: translateY(var(--tie-shift, 0px));
  left: -13px;
  top: 0;
  width: 22px;
  height: calc(50% + 1px);
  box-sizing: border-box;
  border-left: 2px dashed var(--tie);
  border-bottom: 2px dashed var(--tie);
  border-bottom-left-radius: 10px;
}

/* The keyboard's row: the ring inside, so neighbours and the list's edge never cut it. */
.trow:focus-visible {
  outline-offset: -2px;
}

.trow:hover {
  background: var(--bg-row-hover);
}

.trow.selected {
  background: var(--bg-selected);
  box-shadow: inset 0 0 0 1px var(--line-selected);
}

/* Drag to reorder: the dragged row lifts and follows the pointer, the others slide aside to
   show where it lands, and on release it slides into place (lib/groupReorder). A team's head
   does the same among the heads, and carries its rows along. */
.tbody.reordering :is(.trow, .ghead, .ghint) {
  transition: transform 180ms cubic-bezier(0.2, 0.8, 0.2, 1);
}

.tbody.reordering .trow:hover:not(.selected, .dragging) {
  background: transparent;
}

/* The shadow falls below the row only: sideways it would be cut at the list's edges. */
.trow.dragging {
  position: relative;
  z-index: 2;
  /* Solid, so the rows it passes over don't show through. */
  background: var(--bg-selected-solid);
  box-shadow:
    0 14px 22px -14px var(--shade-drag),
    inset 0 0 0 1px var(--line-selected);
}

/* What a head carries, and the head itself: over the lines they pass, which don't show through. */
.tbody.reordering .carried:not(.trow.dragging) {
  position: relative;
  z-index: 2;
  background: var(--bg-solid);
}

.tbody.reordering .carried {
  transition: none;
}

.tbody.reordering .carried.settling {
  transition: transform 160ms ease-out;
}

.tbody.frozen :is(.trow, .ghead, .ghint) {
  transition: none !important;
}

@media (prefers-reduced-motion: reduce) {
  .tbody.reordering :is(.trow, .ghead, .ghint),
  .tbody.reordering .carried.settling {
    transition: none;
  }
}

.cell-project {
  display: flex;
  align-items: center;
  gap: 10px;
  min-width: 0;
  padding: 2px 0;
}

/* The dev server's dot (ServerDot), a step off the agent's bar (data-tick 5). */
.cell-project > .server {
  margin-left: 2px;
}

.names {
  display: flex;
  flex-direction: column;
  gap: 1px;
  min-width: 0;
}

/* Name and terminal badge on one line; a long name gives way, the badge never does. */
.name {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
  font-size: 13px;
  font-weight: 500;
}

.name-text {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.term-badge {
  flex-shrink: 0;
  padding: 1px 6px;
  border-radius: 6px;
  background: var(--bg-well);
  font-family: var(--font-mono);
  font-size: 11px;
  font-weight: 400;
  color: var(--text-muted);
}

/* Commands that started with the server and wait for the user: a clock and how many, in the
   colours of an "asks first" tag. */
.held-badge {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  flex-shrink: 0;
  padding: 1px 6px;
  border-radius: 6px;
  background: var(--btn-claude-bg);
  font-family: var(--font-mono);
  font-size: 11px;
  font-weight: 400;
  white-space: nowrap;
  color: var(--claude-soft);
}

/* A narrow list: the badges are their icons alone (their counts stay in their tooltips, and read
   out) before they leave a name beside both of them less than 48 px. */
@container project-rows (max-width: 651px) {
  .badge-count {
    display: none;
  }
}

.path {
  font-size: 12px;
  color: var(--text-subtle);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.cell-git,
.cell-server,
.cell-claude {
  font-size: 12px;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  color: var(--text-subtle);
}

.cell-server {
  font-family: var(--font-mono);
}

.cell-server.on {
  color: var(--text-soft);
}

.cell-server.bad {
  color: var(--crash-text);
}

.cell-claude.hot {
  color: var(--claude-text);
}

.cell-claude.live {
  color: var(--text-muted);
}

/* The agent's mark before its state, the words giving way. */
.cell-claude.marked {
  display: flex;
  align-items: center;
  gap: 7px;
}

.cell-git {
  font-family: var(--font-mono);
}

.cell-git.dirty {
  color: var(--text-soft);
}

.cell-actions {
  display: flex;
  justify-content: flex-end;
  gap: 2px;
}

.icon {
  width: 30px;
  height: 30px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border: 0;
  border-radius: var(--radius-control);
  background: transparent;
  color: var(--text-muted);
}

.icon:hover:not(:disabled) {
  background: var(--bg-icon-hover);
  color: var(--text-strong);
}

.icon:disabled {
  opacity: 0.6;
}

.empty {
  flex-grow: 1;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 16px;
  text-align: center;
  color: var(--text-muted);
}

.empty p {
  margin: 0;
  line-height: 1.6;
}

.detail-empty {
  width: 380px;
  flex-shrink: 0;
  background: var(--bg-detail);
  border-left: 1px solid var(--line);
}

/* The teams' button, last in the page's head, as tall as its search box. */
.teams-open {
  flex-shrink: 0;
  height: 30px;
  padding: 0 12px;
  gap: 7px;
  border: 0;
  background: transparent;
  font-size: 13px;
}

/* ---------- The HUD kit's look (lib/hud/kit, styles/hud.css; the approved canvas's shell) ----------
   The sidebar is one sheet of the kit's glass, flush to the window with its right line alone; its
   rows' light (a hover, the page shown) is the kit's. While the kit draws (the root's `h-gl`) the CSS
   here keeps places and words only; without it the CSS glass of hud.css stands in. */
.sidebar {
  padding: 0 16px 16px;
}

.brand {
  margin: 0 -16px;
  padding-left: 24px;
  padding-right: 24px;
  font-size: 14px;
  color: var(--strong);
}

.version {
  font: 11px var(--font-mono);
  color: var(--dim);
}

.side-scroll {
  margin-right: -16px;
  scrollbar-width: none;
}

.side-scroll::-webkit-scrollbar {
  display: none;
}

.side-scroll > .nav {
  width: 200px;
}

/* Under a modal the sidebar's words dim and its glass stays (the kit's fade sets --hw). */
.sidebar[data-hglass] > * {
  opacity: var(--hw, 1);
}

.nav button {
  height: 30px;
  gap: 9px;
  padding: 0 9px 0 10px;
  color: var(--soft);
}

.nav button :deep(svg) {
  flex-shrink: 0;
  color: var(--muted);
}

.nav button:hover,
.nav button.on {
  color: var(--strong);
}

.nav button:hover :deep(svg),
.nav button.on :deep(svg) {
  color: var(--soft);
}

.nav button.on :deep(svg) {
  color: var(--strong);
}

.count {
  font: 11.5px var(--font-mono);
  color: var(--dim);
}

.count.hot {
  color: var(--claude-text);
  font-weight: 600;
}

.foot {
  border-top: 1px solid var(--line);
}

:root.h-gl .sidebar {
  background: none;
  border-right-color: transparent;
  -webkit-backdrop-filter: none;
  backdrop-filter: none;
}

:root.h-gl .nav button,
:root.h-gl .nav button:hover,
:root.h-gl .nav button.on,
:root[data-surface="main"].h-gl .nav button.on:not(.dragging) {
  background: none;
  box-shadow: none;
}

:root.h-gl .foot {
  border-top-color: transparent;
}

/* The projects page as the canvas has it: the list a sheet under the page's head, its rows the kit's
   (their light, the selection's lock, the state's tick), the details a sheet beside it. */
.table {
  margin: 20px 16px 12px 12px;
}

.thead {
  border-bottom: 0;
  font-size: 10.5px;
  letter-spacing: 0.14em;
  color: var(--muted);
}

.thead-rule {
  display: block;
  flex-shrink: 0;
  height: 1px;
  margin: 0 8px;
}

/* The kit lights the row under the pointer and locks the selected one; the CSS glass keeps the
   list's own. */
:root.h-gl .trow:hover,
:root.h-gl .trow.selected:not(.dragging) {
  background: none;
  box-shadow: none;
}

.trow .cell-actions .icon {
  padding: 0;
}

.detail-empty {
  margin: 76px 12px 12px 0;
  background: none;
  border-left: 0;
}

/* The head's choices and search: the kit's seg and field (their trough and glass). */
:root.h-gl .list-scope,
:root.h-gl .list-search {
  border-color: transparent;
  background: transparent;
}

:root.h-gl .list-scope button.on {
  background: transparent;
  box-shadow: none;
}

/* Teams as the canvas has them: a bare head (team/TeamHead) and no tree line through the rows; each
   row carries its state's tick instead. The rows keep their place (the drag counts on it). */
.trow.branch::before,
.trow.branch::after,
.ghint::before {
  content: none;
}

/* A team's line for its missing projects: its words where a row's name stands. */
.ghint {
  padding-left: 36px;
  color: var(--faint);
}

/* A row's words as the canvas's: the name, its terminals as a faint ›_ count, the folder in mono. */
.trow .name-text {
  color: var(--ink);
}

.trow.selected .name-text,
.tbody:not(.reordering) > .trow:hover .name-text {
  color: var(--lit);
}

.trow .term-badge {
  padding: 0;
  background: none;
  color: var(--faint);
}

.trow .path {
  font-family: var(--font-mono);
  font-size: 11.5px;
  color: var(--faint);
}

/* The server's dot as small as the canvas's, its agent's mark beside it as before. */
.trow :deep(.status .dot) {
  width: 7px;
  height: 7px;
}
</style>
