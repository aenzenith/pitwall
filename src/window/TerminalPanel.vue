<script setup lang="ts">
import { chatAgent } from "../lib/chat/agent";
import { emitTo } from "@tauri-apps/api/event";
import { computed, defineAsyncComponent, nextTick, onBeforeUnmount, onMounted, provide, ref, shallowRef, watch } from "vue";

import PhoneTabMark from "./PhoneTabMark.vue";
import AgentMark from "../components/AgentMark.vue";
import ClaudeDot from "../components/ClaudeDot.vue";
import RestStrip from "./RestStrip.vue";
import ContextMenu, { type ContextEntry, type ContextSubEntry } from "../components/ContextMenu.vue";
import HoverTip from "../components/HoverTip.vue";
import Icon from "../components/Icon.vue";
import ProjectPicker from "../components/ProjectPicker.vue";
import { moveChoice } from "../lib/accountMove";
import { agentCan, agentOn, agentsFor } from "../lib/agents";
import { handOff } from "../lib/chat/draft";
import { chatSettings, startChat } from "../lib/chat/open";
import type { ChatAgent } from "../lib/chat/wire";
import { peekChat } from "../lib/chat/store";
import type { ChatOutgoing } from "../lib/chat/wire";
import { depJobName, depJobs } from "../lib/deps";
import { showFiles } from "../lib/explorer";
import { agentKey, commandFaded } from "../lib/format";
import { shellRequest } from "../lib/flag";
import { holding, moving as movingCard } from "../lib/holding";
import { t } from "../lib/i18n";
import { plainText, shownLines } from "../lib/outputLines";
import { useOutputSearch } from "../lib/outputSearch";
import { useOutputStream, type OutputLine } from "../lib/outputStream";
import { useNativeMenu, type MenuEntry } from "../lib/nativeMenu";
import { listRequest } from "../lib/open";
import { openOrAtWork } from "../lib/pages";
import {
  cardGrown,
  cardRect,
  chooseTab,
  chosenTab,
  foldPanel,
  followedTab,
  COLLAPSED_HEIGHT,
  COLLAPSE_MS,
  HISTORY_MIN,
  HISTORY_WIDTH,
  historyWidth,
  keyboardAsks,
  lookedAt,
  lookedUntil,
  openRequest,
  outputErrorsOnly,
  panelAsks,
  plusRequest,
  outputFrom,
  panelFocus,
  panelMeasure,
  panelOpening,
  panelOver,
  panelAway,
  panelPath,
  panelPicked,
  panelStand,
  panelTyping,
  PROJECTS_MAX,
  PROJECTS_MIN,
  PROJECTS_WIDTH,
  projectsWidth,
  revealTab,
  TAB_CHROME,
  TAB_ROOM,
  tabsInOrder,
  terminalCollapsed,
  terminalHeight,
  terminalHistoryShown,
  terminalOrder,
  terminalRequest,
  useResizer,
  PANEL_FOLDED,
  PANEL_HELD,
  PANEL_MIN,
  PANEL_OPEN,
  type PanelStand,
  type PlusKind,
} from "../lib/panel";
import { keepCard, standPanel } from "../lib/panelStand";
import {
  canAddPane,
  canPlace,
  canSplit,
  evenAll,
  findLeaf,
  kindOfTerminal,
  leaf,
  leafOf,
  leaves,
  minSize,
  movePane,
  paneAction,
  PANE_ACCELERATORS,
  paneLayouts,
  PANES_CHROME,
  PANES_HEIGHT,
  panesHeight,
  paneKinds,
  place,
  preset,
  presetOf,
  PRESETS,
  removePane,
  setPanes,
  setTerminal,
  splitPane,
  swapPanes,
  takeCoreLayouts,
  type PaneAction,
  type PaneKind,
  type PaneLeaf,
  type PaneNode,
  type Place,
  type Placed,
  type PlacedPane,
  type PresetId,
  type Side,
  type SplitDir,
} from "../lib/panes";
import { enterKey, keys, primary } from "../lib/platform";
import type { ProjectAct } from "../lib/projectMenu";
import { sessionWaits } from "../lib/sessions";
import { lapNewIn } from "../lib/laps";
import { NO_SHELLS, shellIcon } from "../lib/shells";
import { settingsAsked } from "../lib/projectSettings";
import { partOf } from "../lib/agentParts";
import { choiceAgent, projectChoiceOf } from "../lib/start";
import { api, now, panelPlace, panelPlaces, rootPlace, sessions, snapshot, visible } from "../lib/store";
import { useHoverTip } from "../lib/hoverTip";
import { distinctNames } from "../lib/tabs";
import { tabStates } from "../lib/tabStates";
import { useTabReorder } from "../lib/tabReorder";
import { useTabScroll, type Reveal } from "../lib/tabScroll";
import { firstPick, SEND_KEY, sendBox, sendCounts, sendKey, sendLocks, type Skipped } from "../lib/terminalSend";
import { doubleClickAgent, terminalSettings } from "../lib/terminalSettings";
import { attach, findKey, finds, findStep, fitView, focusView, lent, measure, openFind, paneKeys, showTabs, tabAccountLabel, terminalTip } from "../lib/terminals";
import type { EmptyStart } from "../lib/terminalEmpty";
import { agentOf, isAgent } from "../lib/types";
import type { Agent, AgentStartChoice, AnyChatStart, Project, SessionRow, ShellChoice, TerminalShells, TerminalView } from "../lib/types";
import { foldInto, growFrom, letKitGo, swapBox } from "../lib/winMotion";
import AddMenu from "./AddMenu.vue";
import CanvasButton from "./CanvasButton.vue";
import ChatView from "./chat/ChatView.vue";
import OutputLog from "./detail/OutputLog.vue";
import OutputSearch from "./detail/OutputSearch.vue";
import LayoutMenu from "./LayoutMenu.vue";
import MruSwitcher from "./MruSwitcher.vue";
import OutputsMenu, { type OutputItem } from "./OutputsMenu.vue";
import ProjectMenu from "./ProjectMenu.vue";
import RenameDialog from "./RenameDialog.vue";
import TerminalFind from "./TerminalFind.vue";
import TerminalEmpty from "./TerminalEmpty.vue";
import TerminalHistory from "./TerminalHistory.vue";
import TerminalPanes from "./TerminalPanes.vue";
import TerminalProjects from "./TerminalProjects.vue";
import TerminalSend from "./TerminalSend.vue";

/** A card made from an output's error: the card dialog loads apart, as on the board. */
const CardDialog = defineAsyncComponent(() => import("./board/CardDialog.vue"));

/** How long a `reveal-terminal` request waits for its project and tab to show up. */
const REQUEST_MS = 5_000;

/**
 * The panel along the window's bottom, under every page (WindowApp): one project's outputs (the
 * dev server, the commands that ran, the Garage page's jobs) and its terminals, as tabs in one
 * row. Its project is the one the page shown follows (lib/panel: `followProject`), or the one
 * picked at the row's start. One height and one collapsed state for every page (lib/panel).
 */
const props = withDefaults(defineProps<{ project: Project; stand?: PanelStand }>(), { stand: "dock" });
/** `empty`: in its own window, ⌘W with nothing left to close: the window goes (TerminalsApp).
 * `openSettings`: a chat asked for Settings › Terminal, where its settings are (`/config`); with
 * `projects`, the projects folder's row asked for Settings › Projects, the folder being gone. */
const emit = defineEmits<{ empty: []; openSettings: [tab?: "projects"] }>();

/** Along the window's bottom, as a card over the page, or in a window of its own (lib/panel:
 * `panelStand`). */
const docked = computed(() => props.stand === "dock");
const floating = computed(() => props.stand === "float");
const windowed = computed(() => props.stand === "window");
/** The margins around the terminal: the docked panel's are the page's, the card's and the window's
 * narrower. */
const edge = computed(() => (docked.value ? 20 : 12));

/* ---------- the floating card ---------- */

/** The page's room the card stands in (the panel's parent), as last measured: its size, where it
 * is in the window (the card is drawn there, over the sidebar too), and how far the sidebar left of
 * it reaches, which the card may go over as a Files window does (the user's word). */
const area = ref({ w: 0, h: 0, x: 0, y: 0, side: 0 });
/** Where the card stands until it is moved: the page's bottom right corner, this far in. */
const CARD_INSET = 16;
const CARD_DEFAULT = { width: 820, height: PANEL_OPEN };
const CARD_LEAST = { width: 420, height: 160 };
/** A card let go this near a line 12 px in from the page's edges, or the window's left edge over
 * the sidebar, goes onto it. */
const SNAP = 8;
const SNAP_INSET = 12;
/** Folded, the card keeps its row alone, where it stands. */
const CARD_ROW = 36;
/** Of a card taken past the window's edges, what stays in sight: this much of its width. */
const CARD_SHOWS = 120;
/** Of the row's empty part, what stays in sight past the window's left edge, to take it back by. */
const CARD_GRAB = 40;
/** How far in from the card's left the row's empty part ends, as last measured; 0 when it is too
 * narrow to take the card by. */
const grabEnd = ref(0);

/** The least the card can be: with panes, what they need. */
function cardLeast(): { w: number; h: number } {
  const tree = layout.value?.tree;
  return { w: CARD_LEAST.width, h: tree ? Math.max(CARD_LEAST.height, minSize(tree).h + PANES_CHROME) : CARD_LEAST.height };
}

function clamp(value: number, least: number, most: number): number {
  return Math.min(Math.max(value, least), Math.max(least, most));
}

/**
 * Where a card `width` wide may stand, as a Files window may: past the window's left, right and
 * bottom edges too (the user's word), as long as `CARD_SHOWS` of it and its row stay in sight, and
 * something to take it back by: past the right, its handle on the left; past the left, the end of
 * the row's empty part (`grabEnd`), or nothing past it when that is too narrow. Never above the
 * page.
 */
function cardRoom(width: number): { left: [number, number]; top: [number, number] } {
  const { w, h, side } = area.value;
  const pastLeft = grabEnd.value > 0 ? Math.min(grabEnd.value - CARD_GRAB, width - CARD_SHOWS) : 0;
  return { left: [-side - Math.max(0, pastLeft), w - Math.min(CARD_SHOWS, width)], top: [0, h - CARD_ROW - 8] };
}

/** Where the row's empty part ends in the card (`grabEnd`), measured as the row is laid out. */
function measureGrab(): void {
  const grow = tabsRow.value?.querySelector<HTMLElement>(":scope > .grow")?.getBoundingClientRect();
  const card = panel.value?.getBoundingClientRect();
  grabEnd.value = grow && card && grow.width >= CARD_GRAB ? Math.round(grow.right - card.left) : 0;
}

/** The card's box in the page's room, from its place (lib/panel: `cardRect`) kept where it may
 * stand (`cardRoom`; a left below 0 is over the sidebar). */
const cardBox = computed(() => {
  const { w, h, side } = area.value;
  const kept = cardRect.value;
  const least = cardLeast();
  const width = clamp(kept?.width ?? CARD_DEFAULT.width, least.w, w + side);
  const height = clamp(kept?.height ?? CARD_DEFAULT.height, least.h, h);
  const room = cardRoom(width);
  const left = clamp(w - (kept?.right ?? CARD_INSET) - width, ...room.left);
  const top = clamp(h - (kept?.bottom ?? CARD_INSET) - height, ...room.top);
  return { left, top, width, height };
});

/** The card to `box`, kept by its distance from the page's right and bottom edges, so that it keeps
 * its corner as the window is resized; below 0 past those edges (the core keeps 0 for the next
 * start, which shows it whole). */
function setCard(box: { left: number; top: number; width: number; height: number }): void {
  const { w, h } = area.value;
  cardRect.value = { right: w - box.left - box.width, bottom: h - box.top - box.height, width: box.width, height: box.height };
}

/** How wide a card may open: the page, 12 px in from its edges; over the sidebar too only where the
 * page is narrower than the least card. */
function cardOpenRoom(): { start: number; end: number } {
  const { w, side } = area.value;
  const start = w - 2 * SNAP_INSET >= cardLeast().w ? SNAP_INSET : SNAP_INSET - side;
  return { start, end: w - SNAP_INSET };
}

/**
 * A card opened (the panel set floating, or Pitwall's page coming up with it) stands whole in the
 * page, never cut by the window's edges: no wider or taller than the page, moved in where it would
 * go past it (the user's word, 14 Nov: "kesilmiş açılmasını istemiyorum"). Only a drag takes it
 * past the edges (`cardRoom`). Its place is kept as it ends.
 */
function fitCard(): void {
  const { w, h } = area.value;
  if (w <= 0 || h <= 0) return;
  const box = cardBox.value;
  const least = cardLeast();
  const { start, end } = cardOpenRoom();
  const width = Math.max(least.w, Math.min(box.width, end - start));
  const tall = Math.max(least.h, Math.min(box.height, h - 2 * SNAP_INSET));
  const left = clamp(box.left, start, end - width);
  const top = clamp(box.top, SNAP_INSET, h - SNAP_INSET - tall);
  if (left === box.left && top === box.top && width === box.width && tall === box.height) return;
  setCard({ left, top, width, height: tall });
  keepCard();
}

/** The panel's own height in its window, as last measured. */
const ownHeight = ref(0);

/** One height for one terminal at a time, another for panes (lib/panes), along the window's bottom;
 * the card's own, or the window's. */
const height = computed({
  get: () => {
    if (floating.value) return cardBox.value.height;
    if (windowed.value) return ownHeight.value;
    return paneLayouts.value[props.project.path] ? panesHeight.value : terminalHeight.value;
  },
  set: (value: number) => {
    if (floating.value) {
      // A card grows up from its bottom edge, which stays where it stands, and down only past the
      // page's top.
      const box = cardBox.value;
      const { h } = area.value;
      const tall = Math.min(value, h);
      setCard({ ...box, top: clamp(box.top + box.height - tall, 0, h - tall), height: tall });
    } else if (windowed.value) return;
    else if (paneLayouts.value[props.project.path]) panesHeight.value = value;
    else terminalHeight.value = value;
  },
});
/** In its own window the panel never folds. */
const collapsed = computed({
  get: () => !windowed.value && terminalCollapsed.value,
  set: (folded: boolean) => (terminalCollapsed.value = folded),
});
// Unfolded, the panel opens at least `PANEL_OPEN` tall where there is room, along the bottom or as
// a card: one left low by a drag opens tall enough again. Synchronous, so that it opens at that
// height rather than growing to it.
watch(
  collapsed,
  (folded) => {
    if (folded) return;
    const want = Math.min(PANEL_OPEN, tallest());
    if (want > 0 && height.value < want) height.value = want;
  },
  { flush: "sync" },
);

const panel = ref<HTMLElement | null>(null);
const body = ref<HTMLElement | null>(null);
const viewport = ref<HTMLElement | null>(null);
const opening = panelOpening;
/** The tab being renamed: double-click opens the rename dialog for it. */
const renaming = ref<{ id: number; name: string } | null>(null);

/** The project's terminals, in the order their tabs were dragged into (lib/panel), new ones last;
 * the pinned ones before the others, each in that order. */
const terminals = computed(() => tabsInOrder(props.project.terminals, terminalOrder.value[props.project.path]));

/** The project's panes (lib/panes), or none: one terminal at a time. */
const layout = computed(() => paneLayouts.value[props.project.path] ?? null);
const panesOn = computed(() => layout.value !== null);
/** The panes' room, as they last measured it. */
const paneRoom = ref({ w: 0, h: 0 });
/** The panel's height for its panes: the docked panel keeps one of its own for them, the card and
 * the window theirs. */
const panesTall = computed({
  get: () => (docked.value ? panesHeight.value : height.value),
  set: (value: number) => {
    if (docked.value) panesHeight.value = value;
    else height.value = value;
  },
});
/** How tall panes would have it: as tall as the window is; elsewhere at least their default, the
 * panel growing for them. */
function panesWant(): number {
  return windowed.value ? height.value : Math.max(panesTall.value, PANES_HEIGHT);
}

/** The tabs the row shows: every terminal, or with panes those in none of them, waiting there to
 * be clicked or dragged into one. */
const rowTabs = computed(() => {
  const now = layout.value;
  if (!now) return terminals.value;
  const held = new Set(leaves(now.tree).map((pane) => pane.terminal));
  return terminals.value.filter((term) => !held.has(term.id));
});

/** The names the row and the panes show: two of the same name told apart ("zsh", "zsh 2"). */
const names = computed(() => distinctNames(terminals.value));

// A chat's pane and an agent's session's are larger at least (lib/panes): which of these
// terminals are chats, and which an agent's (Claude's or Codex's).
watch(
  terminals,
  (list) => {
    paneKinds.value = new Map(list.filter((term) => term.kind !== "shell").map((term) => [term.id, term.kind === "chat" ? "chat" : "claude"]));
  },
  { immediate: true },
);

// The panel's height for panes as it was last left: taken once at the start, and kept for the next
// one a moment after it changes (dragged, or grown to hold its panes).
let heightTaken = false;
let heightKept: ReturnType<typeof setTimeout> | undefined;
watch(
  () => snapshot.value?.settings.panesHeight,
  (kept) => {
    if (heightTaken || !snapshot.value) return;
    heightTaken = true;
    if (kept) panesHeight.value = kept;
  },
  { immediate: true },
);
watch(panesHeight, (tall) => {
  if (!heightTaken) return;
  clearTimeout(heightKept);
  heightKept = setTimeout(() => void api.setPanesHeight(Math.round(tall)).catch(() => undefined), 600);
});

// Panes the core laid itself (put back after a quit or an update) are taken as they come.
watch(
  () => (snapshot.value ? panelPlaces.value : undefined),
  (projects) => {
    if (projects) takeCoreLayouts(projects);
  },
  { immediate: true },
);

/** Claude in a tab's terminal, by the terminal's id: at work, or waiting on you (a turn finished
 * and not looked at yet, a question, a permission prompt). Nothing for a tab with neither. */
const live = computed(() => tabStates(props.project.terminals));
/** The tab chosen in this project (lib/panel), if any. */
const chosen = computed(() => chosenTab.value[props.project.path]);
/** The terminal shown: the one chosen, else (one chosen that closed, or nothing chosen) the last;
 * with panes, the focused pane's. None while an output is chosen. */
const active = computed(() => {
  const choice = chosen.value;
  if (choice?.kind === "output") return null;
  const now = layout.value;
  if (now) {
    const id = findLeaf(now.tree, now.focus)?.terminal;
    return terminals.value.find((t) => t.id === id) ?? null;
  }
  return terminals.value.find((t) => t.id === choice?.id) ?? terminals.value[terminals.value.length - 1] ?? null;
});

const resizer = useResizer(
  height,
  // Along the bottom, up to the page's top, over its bar too (the user's word, 3 Dec).
  () => panel.value?.parentElement?.clientHeight ?? 0,
  // With panes, never lower than they can be.
  () => (layout.value ? minSize(layout.value.tree).h + PANES_CHROME : PANEL_MIN),
);
const dragging = resizer.dragging;

/** Collapsed, only the tab row shows; the chosen height comes back on expanding. A card minimised
 * keeps its size: it is in the sidebar (`tucked`). */
const shownHeight = computed(() => (collapsed.value && !floating.value ? COLLAPSED_HEIGHT : height.value));
/** Where the panel is drawn: along the bottom at its height, the card in its box, the window whole. */
const panelStyle = computed(() => {
  if (windowed.value) return {};
  if (!floating.value) return { height: `${shownHeight.value}px` };
  const box = cardBox.value;
  const { x, y } = area.value;
  return { left: `${x + box.left}px`, top: `${y + box.top}px`, width: `${box.width}px`, height: `${shownHeight.value}px` };
});
/** While the panel animates, the shell keeps its size: no resize per frame, no squeeze. */
const animating = ref(false);
let settle: ReturnType<typeof setTimeout> | undefined;
provide(
  PANEL_HELD,
  computed(() => collapsed.value || animating.value),
);
provide(PANEL_FOLDED, collapsed);

function toggleCollapsed(): void {
  if (windowed.value) return;
  collapsed.value = !collapsed.value;
}

/* ---------- one message to several tabs (TerminalSend) ---------- */

/** This project's send window (lib/terminalSend): open or not, its list, the tabs picked, what is
 * typed, what came of the last send. */
const sending = computed(() => sendBox(props.project.path));
/** With one tab in all the projects there is nobody else to send to. */
const canSend = computed(() => sendCounts(props.project.path).all > 1);

/** ⇧⌘I, or the row's button: the window opens over the terminals with the project's tabs of the
 * kind in front picked (the list the last one showed; every project's when this one has a single
 * tab), and takes the keyboard; again, it closes. */
function toggleSend(): void {
  const box = sending.value;
  if (box.on) return closeSend();
  if (!canSend.value) return;
  box.picked = firstPick(terminals.value, active.value, sendLocks(terminals.value));
  if (terminals.value.length < 2) box.scope = "all";
  box.outcome = null;
  box.on = true;
  if (collapsed.value) toggleCollapsed();
}

/** ×, Esc, a click beside it, a send or the key again: the window goes, the keyboard back to the
 * terminal in front. */
function closeSend(): void {
  sending.value.on = false;
  if (active.value && active.value.kind !== "chat") focusView(active.value.id);
}

/** A tab left out, from the panel's line: this project's comes up here, another's in its project. */
function showSkipped(skip: Skipped): void {
  if (skip.path === props.project.path) open(skip.id);
  else revealTab(skip.path, skip.id);
}

/** What the last send came to stays on the panel's line while a tab was left out, until it is
 * closed; when every tab took it, a few seconds. */
let sentTimer: ReturnType<typeof setTimeout> | undefined;
watch(
  () => sending.value.outcome,
  (outcome) => {
    clearTimeout(sentTimer);
    if (outcome && !outcome.skipped.length) sentTimer = setTimeout(() => (outcome === sending.value.outcome ? (sending.value.outcome = null) : undefined), 4000);
  },
);
onBeforeUnmount(() => clearTimeout(sentTimer));

// The panel turning to another project leaves the window it had open: it doesn't come back with it.
watch(
  () => props.project.path,
  (_, before) => {
    if (before) sendBox(before).on = false;
  },
);

// A tab that closed is picked no more; with no tab left anywhere, the window goes.
watch(
  () => (snapshot.value ? panelPlaces.value : undefined),
  (projects) => {
    const box = sending.value;
    const open = new Set((projects ?? []).flatMap((project) => project.terminals.map((term) => term.id)));
    if ([...box.picked].some((id) => !open.has(id))) box.picked = new Set([...box.picked].filter((id) => open.has(id)));
    if (box.on && open.size === 0) closeSend();
  },
);

/* ---------- a card minimised into the sidebar ---------- */

/** A card minimised goes into its entry in the sidebar, as a Files window does, and grows back out
 * of it (the user's word, 14 Nov: "dosya pencerelerindeki gibi sidebara küçültsün"); its place and
 * size stay as they were. Meanwhile it is hidden, not taken down: its terminals stay attached. It
 * fades where it stands while its line flies into the entry (lib/winMotion, the user's pick H1). */
const cardMotion = ref<"in" | "out" | null>(null);
let cardAnimation: Animation | null = null;
const tucked = computed(() => floating.value && collapsed.value && cardMotion.value !== "in");

/** The card's entry in the sidebar (WindowApp: `data-terminal-card`), where it folds into. */
function cardEntry(): { el: HTMLElement | null; box: DOMRect } {
  const drawn = document.querySelector<HTMLElement>("[data-terminal-card]");
  return drawn?.offsetWidth ? { el: drawn, box: drawn.getBoundingClientRect() } : { el: null, box: new DOMRect(16, innerHeight / 2, 200, 32) };
}

function foldCard(into: boolean): void {
  const el = panel.value;
  cardAnimation?.cancel();
  cardAnimation = null;
  if (!el || stillMotion()) {
    cardMotion.value = null;
    if (el) letKitGo(el);
    return;
  }
  cardMotion.value = into ? "in" : "out";
  const run = (): void => {
    const entry = cardEntry();
    const motion = into ? foldInto(el, entry.el, entry.box) : growFrom(el, entry.el, entry.box);
    cardAnimation = motion;
    const end = (): void => {
      if (cardAnimation !== motion) return;
      cardAnimation = null;
      cardMotion.value = null;
      // Hidden first (the next render), then the animation's last frame let go, and the kit's
      // alpha with it: the card comes back whole.
      void nextTick(() => {
        motion.cancel();
        if (into) letKitGo(el);
      });
    };
    motion.onfinish = end;
  };
  // Folding, from where it stands now; growing, once it is drawn again.
  if (into) run();
  else void nextTick(run);
}

// Collapsed or expanded, from here or from a page (lib/panel: `foldPanel`, an output asked for):
// the panel slides with its shell at the size it had, and a terminal or an output going out of
// sight lets the keyboard go.
watch(
  collapsed,
  (folded) => {
    if (folded && body.value?.contains(document.activeElement)) (document.activeElement as HTMLElement).blur();
    slide();
    if (floating.value) foldCard(folded);
  },
  { flush: "sync" },
);

/** The panel's height animates (folding, a double click on the handle), or its box (going to another
 * stand): the shell is told the size it ends at. */
function slide(ms = COLLAPSE_MS): void {
  animating.value = true;
  clearTimeout(settle);
  settle = setTimeout(() => {
    animating.value = false;
    if (!collapsed.value && active.value && !panesOn.value) fitView(active.value.id);
  }, ms + 40);
}

/* ---------- from the bottom to a card and back ---------- */

/** How long the panel takes to come in at its new box (lib/winMotion `swapBox`). */
const SWAP_MS = 280;
/** While it is pulled up off the bottom: its box on the window, frame by frame (`liftGlide`). While it
 * comes in at a new box: no transition of its height, so it is laid out once, at the end's size. */
const morph = ref<Record<string, string> | null>(null);
let morphTimer: ReturnType<typeof setTimeout> | undefined;

function onWindow(box: DOMRect): Record<string, string> {
  return { position: "fixed", left: `${box.left}px`, top: `${box.top}px`, right: "auto", bottom: "auto", width: `${box.width}px`, height: `${box.height}px`, maxHeight: "none" };
}

/** How long a card pulled up off the bottom takes to come from the panel's box to its own. */
const LIFT_MS = 260;
let morphFrame = 0;

function stillMotion(): boolean {
  return window.matchMedia("(prefers-reduced-motion: reduce)").matches;
}

/**
 * The panel at a new box at once (another stand, a card filling the page): laid out there once with
 * no transition of its height, hidden, and coming in as the line of its old box arrives (the user's
 * pick H1, 2026-12-11: the glide laid the whole panel out each frame, 20 to 40 ms a frame in WebKit).
 * Called before the new box renders; where it ends is measured once it rendered.
 */
function swapTo(from: DOMRect, cut: string): void {
  cancelAnimationFrame(morphFrame);
  clearTimeout(morphTimer);
  clearTimeout(settle);
  animating.value = false;
  morph.value = { transition: "none" };
  void nextTick(() => {
    const el = panel.value;
    if (el) swapBox(el, from, el.getBoundingClientRect(), { cut });
    // The terminal takes its new size in this same frame, while the panel is hidden: fitted later,
    // it would hold up a frame of the line's flight.
    if (!collapsed.value && active.value && !panesOn.value) fitView(active.value.id);
    morphTimer = setTimeout(() => (morph.value = null), SWAP_MS);
  });
}

// Docked, then a card (its button, Settings, the right-click menu), or a card back along the
// bottom (those, or let go in the band): the panel stands at its new box, and a line flies there
// from the box it had (the user's pick H1). Pulled up by the pointer, it glides as `liftGlide` says.
watch(
  () => props.stand,
  (to, from) => {
    // A card opened stands whole in the page (`fitCard`), not one pulled up by the pointer.
    if (to === "float" && !move) fitCard();
    const el = panel.value;
    if (!el || !settled.value || to === "window" || from === "window" || move?.moving || sizing) return;
    if (stillMotion()) return;
    swapTo(el.getBoundingClientRect(), from === "dock" ? "0 0 0 0" : "8 8 8 8");
  },
  { flush: "pre" },
);

/**
 * Pulled up off the bottom: the panel comes from its box along the bottom (`from`) to the card's
 * under the pointer frame by frame, rather than being a card at once (the user's word). Each frame
 * goes toward where the card is then, so a pointer that goes on moving takes it along, and it ends
 * exactly under the pointer.
 */
function liftGlide(from: DOMRect): void {
  cancelAnimationFrame(morphFrame);
  clearTimeout(morphTimer);
  slide(LIFT_MS);
  const start = performance.now();
  const step = (): void => {
    const done = Math.min(1, (performance.now() - start) / LIFT_MS);
    if (done >= 1 || props.stand === "window") {
      morph.value = null;
      return;
    }
    const eased = 1 - (1 - done) ** 3;
    const mix = (a: number, b: number): number => a + (b - a) * eased;
    const box = cardBox.value;
    const { x, y } = area.value;
    const at = new DOMRect(mix(from.left, x + box.left), mix(from.top, y + box.top), mix(from.width, box.width), mix(from.height, shownHeight.value));
    morph.value = { ...onWindow(at), transition: "none" };
    morphFrame = requestAnimationFrame(step);
  };
  step();
}

/* ---------- the outputs ---------- */

/** The outputs (OutputsMenu): the dev server while it is at work, then every command that ran in this
 * session, then the Garage page's installs and migrations that did (lib/deps) and the core doesn't
 * list as commands. Each with its state: running, or failed (a crashed server). */
const outputs = computed<OutputItem[]>(() => {
  const project = props.project;
  // A run that ended well a while ago leaves the row, unless its output is the one picked here.
  const picked = chosen.value?.kind === "output" ? chosen.value.job : undefined;
  const commands = (project.commands ?? [])
    .filter((c) => (c.status !== "idle" || c.result) && (!commandFaded(c, now.value) || c.id === picked))
    .map((c): OutputItem => ({ id: c.id, name: c.name, state: c.status === "running" ? "on" : c.status === "failed" ? "bad" : null }));
  const listed = new Set((project.commands ?? []).map((c) => c.id));
  const jobs = (depJobs.value[project.path] ?? [])
    .filter((job) => !listed.has(job))
    .map((job): OutputItem => ({ id: job, name: depJobName(project.path, job) ?? job, state: null }));
  const others = [...commands, ...jobs];
  // The server's tab only while it runs, starts, stops or crashed (the user's word): a stopped one
  // leaves the row unless its output is the one shown, or the one picked has left it.
  const shown = picked !== undefined && !others.some((item) => item.id === picked);
  if (project.status === "stopped" && !shown) return others;
  const server: OutputItem = { id: null, name: t("common.devServer"), state: project.status === "running" ? "on" : project.status === "crashed" ? "bad" : null };
  return [server, ...others];
});
/** The output picked: the one chosen while it is still a tab, else the dev server's. */
const job = computed<string | null>(() => {
  const choice = chosen.value;
  return choice?.kind === "output" && outputs.value.some((item) => item.id === choice.job) ? choice.job : null;
});
/**
 * An output shows in the place of the terminal only once it was picked (its tab, an output asked
 * for); never by itself, a command run included (2026-11-02), nor a project with no terminal: that
 * one shows the empty terminal (the user's word, 2026-10-22).
 */
const showsOutput = computed(() => chosen.value?.kind === "output");

// Nothing of an output is read or followed while none shows: its lines are asked for when it does.
const { lines, runStart, load: loadOutput } = useOutputStream(
  () => (showsOutput.value ? props.project.path : ""),
  job,
);
watch(
  [() => props.project.path, job, showsOutput],
  ([, , shows]) => {
    if (shows) void loadOutput();
  },
  { immediate: true },
);

/**
 * An output's tab asked for: shown, and a collapsed panel comes up with it. The one shown, picked
 * again, gives its place back: to the terminal it took it from (lib/panel: `outputFrom`), else the
 * project's last terminal, the keyboard in it; with no terminal, to the empty terminal.
 */
function openOutput(id: string | null): void {
  if (showsOutput.value && job.value === id && !collapsed.value) return closeOutput();
  // From a terminal (one picked, or the last shown for want of one): that is where it goes back to.
  if (active.value) outputFrom[props.project.path] = active.value.id;
  chooseTab(props.project.path, { kind: "output", job: id });
  if (collapsed.value) toggleCollapsed();
}

function closeOutput(): void {
  const list = terminals.value;
  if (!list.length) {
    chooseTab(props.project.path, { kind: "terminal", id: -1 });
    return;
  }
  const from = outputFrom[props.project.path];
  const back = list.find((term) => term.id === from) ?? list[list.length - 1];
  show(back.id);
}

/** The output shown: a project's server, or one of its commands. Each has its own filter. */
const pane = computed(() => `${props.project.path}\u001f${job.value ?? ""}`);
const errorsOnly = computed({
  get: () => outputErrorsOnly.value[pane.value] ?? false,
  set: (on) => (outputErrorsOnly.value = { ...outputErrorsOnly.value, [pane.value]: on }),
});
/** The errors of the run that is on: those of a run before are no longer the server's state. */
const errorCount = computed(() => lines.value.reduce((count, line) => count + (line.level === "error" && line.id >= runStart.value ? 1 : 0), 0));
const shownOutput = computed(() => shownLines(lines.value, errorsOnly.value));
/** The output picked can be seen: the panel open, the window on screen. */
const outputSeen = computed(() => showsOutput.value && !collapsed.value && visible.value);
/** The lines its pane draws: while it can't be seen, they are followed and not drawn (no rows made,
 * no layout), and what came meanwhile is drawn at once when it can. */
const drawnOutput = shallowRef<OutputLine[]>([]);
watch(
  [shownOutput, outputSeen],
  ([shown, seen]) => {
    if (seen) drawnOutput.value = shown;
  },
  { immediate: true },
);
const emptyOutput = computed(() => {
  if (lines.value.length) return t("output.noErrors");
  if (job.value !== null) return t("detail.noOutput");
  return t(props.project.owner ? "detail.noServerOutput" : "detail.notRunning");
});

const log = ref<InstanceType<typeof OutputLog> | null>(null);
const { open: searching, query, ranges, count: matches, position, current, step, close: closeFind } = useOutputSearch(shownOutput);
const field = ref<InstanceType<typeof OutputSearch> | null>(null);
/** What had the keyboard when the search opened: closing gives it back. */
let before: HTMLElement | null = null;

async function openSearch(): Promise<void> {
  if (!searching.value) before = document.activeElement instanceof HTMLElement && document.activeElement !== document.body ? document.activeElement : null;
  if (collapsed.value) toggleCollapsed();
  searching.value = true;
  await nextTick();
  field.value?.focus();
}

/** The marks go with the query; the keyboard goes back where it was, else to the lines. */
function closeSearch(): void {
  closeFind();
  const back = before;
  before = null;
  if (back?.isConnected) back.focus({ preventScroll: true });
  else log.value?.focus();
}

/** ⌘F while the keyboard is in the output (its lines take it with a click), and Esc there closes
 * the search: from its own buttons as from its field, else the keyboard stays. */
function onOutputKeys(event: KeyboardEvent): void {
  if (event.key === "Escape" && searching.value) {
    event.preventDefault();
    event.stopPropagation();
    if (event.target instanceof Node && field.value?.$el.contains(event.target)) return closeSearch();
    closeFind();
    before = null;
    return;
  }
  if (!primary(event) || event.shiftKey || event.altKey || event.key.toLowerCase() !== "f") return;
  event.preventDefault();
  void openSearch();
}

// Collapsed, or on another output or a terminal, there is no line to search in.
watch([collapsed, pane, showsOutput], () => closeFind());

const copied = ref(false);
let copiedTimer = 0;

/** What the output shows, as text. */
function copyAll(): void {
  void api.copyText(plainText(shownOutput.value));
  copied.value = true;
  window.clearTimeout(copiedTimer);
  copiedTimer = window.setTimeout(() => (copied.value = false), 1200);
}

/** An error of the output on its way to the board: the card dialog, filled in with it. */
const errorCard = ref<{ title: string; note: string; path: string } | null>(null);
const cardProjects = computed(() => [{ path: props.project.path, name: props.project.name }]);

/* ---------- the project ---------- */

/** What the picker lists, as Settings › Projects says: every project, or the favourites and the
 * projects open or at work (lib/pages), the default; the panel's own always. */
const projects = computed(() => {
  const all = snapshot.value?.projects ?? [];
  if (snapshot.value?.settings.terminalProjects === "all") return all;
  return all.filter((p) => p.path === props.project.path || p.favourite || openOrAtWork(p));
});
/** The head's picker (with the column shut): those, then the projects folder, last as in the column. */
const pickerProjects = computed(() => (rootPlace.value ? [...projects.value, rootPlace.value] : projects.value));
/** What Claude waits on you with in each project: the picker marks the others with Claude's dot. */
const waits = computed(() => sessionWaits(sessions.value?.sessions ?? []));

function pickProject(path: string | null): void {
  if (!path) return;
  panelPath.value = path;
  panelPicked.value = { path, at: Date.now() };
}

/** The handle doesn't drag a collapsed panel; the button brings it back. */
function startDrag(event: PointerEvent): void {
  if (!collapsed.value) resizer.start(event);
}

/* ---------- the projects column ---------- */

const panelWidth = ref(0);
/** What the terminal keeps beside the columns, however wide they are dragged; and the margins
 * around it with one column (the edge left, 12 between, the edge right). */
const TERMINAL_ROOM = 320;
const margins = computed(() => edge.value * 2 + 12);
/** The column's width as the panel allows it: what it was dragged to (`projectsWidth`), giving way
 * first to the history the user keeps beside the terminal, never so wide that it would have to lie
 * over the terminal (though never below the default for it, nor below what was dragged), then to
 * the terminal's room. */
const projectsShown = computed(() => {
  const least = Math.min(PROJECTS_WIDTH, projectsWidth.value);
  const forHistory = terminalHistoryShown.value ? Math.max(least, panelWidth.value - HISTORY_ROOM - 12) : PROJECTS_MAX;
  const most = Math.min(PROJECTS_MAX, forHistory, panelWidth.value - TERMINAL_ROOM - margins.value);
  return Math.max(PROJECTS_MIN, Math.min(projectsWidth.value, most));
});
/** What the column takes beside the terminal: its width and the gap after it. */
const leadRoom = computed(() => projectsShown.value + 12);
/** Below this width the panel has no room for the column beside the terminal: asked for, it lies
 * over the terminal's left side instead, and goes once a project is picked. */
const PROJECTS_ROOM = 600;
/** Shown beside the terminal as the user last left it (`projectsColumn` in the settings, on until
 * they hide it); their click is taken at once, before the snapshot shows it. */
const columnPicked = ref<boolean | null>(null);
const columnOn = computed(() => columnPicked.value ?? snapshot.value?.settings.projectsColumn ?? true);
watch(
  () => snapshot.value?.settings.projectsColumn,
  () => (columnPicked.value = null),
);
const columnNarrow = computed(() => panelWidth.value < PROJECTS_ROOM);
/** The narrow panel's column, over the terminal. */
const columnOverlay = ref(false);
/** The column beside the terminal: never while the panel is collapsed, where the picker is. */
const lead = computed(() => columnOn.value && !columnNarrow.value && !collapsed.value);
/** Shown, as its button says it. */
const columnShown = computed(() => !collapsed.value && (columnNarrow.value ? columnOverlay.value : columnOn.value));
const columnSide = ref<InstanceType<typeof TerminalProjects> | null>(null);
const columnOver = ref<InstanceType<typeof TerminalProjects> | null>(null);

/** The row's head, which reaches over the column while it is beside the terminal. */
const head = ref<HTMLElement | null>(null);
let headSlide: Animation | null = null;

// The head widens with the column's room and narrows back with it (`.lead`'s 220 ms, after its
// 120 ms on the way back), from the width it had to the one it takes now, its picker or its name
// clipped meanwhile.
watch(lead, async (open) => {
  const el = head.value;
  if (!el || !settled.value || stillMotion()) return;
  const from = el.getBoundingClientRect().width;
  headSlide?.cancel();
  await nextTick();
  const to = el.getBoundingClientRect().width;
  if (head.value !== el || Math.abs(to - from) < 1) return;
  el.style.overflow = "clip";
  const slide = el.animate({ width: [`${from}px`, `${to}px`] }, { duration: 220, delay: open ? 0 : 120, easing: "cubic-bezier(0.2, 0.8, 0.2, 1)", fill: "backwards" });
  headSlide = slide;
  const done = () => {
    if (headSlide !== slide) return;
    headSlide = null;
    el.style.overflow = "";
  };
  slide.onfinish = done;
  slide.oncancel = done;
});

/** The column's button: beside the terminal, kept for the next start; a narrow panel's over it,
 * for now. Shown, the keyboard goes to its search, and a collapsed panel comes up with it. */
async function toggleColumn(): Promise<void> {
  const open = !columnShown.value;
  if (open && collapsed.value) {
    toggleCollapsed();
    await nextTick();
  }
  if (columnNarrow.value) {
    columnOverlay.value = open;
    // Over the terminal, one at a time: the history's would lie under it.
    if (open) overlayOpen.value = false;
  } else if (columnOn.value !== open) {
    columnPicked.value = open;
    void api.setProjectsColumn(open).catch(() => (columnPicked.value = null));
  }
  if (!open) return backToTerminal();
  await nextTick();
  (columnNarrow.value ? columnOver : columnSide).value?.focus();
}

function closeColumnOverlay(): void {
  columnOverlay.value = false;
  backToTerminal();
}

/* The column's width, as the history's: its handle, the gap between it and the terminal, drags it
   (the pointer moving right widens it); ←/→ step it; a double click puts the default back. */
let columnDrag: { x: number; width: number } | null = null;
const columnResizing = ref(false);

/** Kept as the panel allows it, so a drag back moves the column at once. */
function setColumnWidth(width: number): void {
  projectsWidth.value = Math.round(Math.max(PROJECTS_MIN, Math.min(PROJECTS_MAX, width)));
  projectsWidth.value = projectsShown.value;
}

function startColumnWidth(event: PointerEvent): void {
  columnDrag = { x: event.clientX, width: projectsShown.value };
  columnResizing.value = true;
  (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
  event.preventDefault();
  holding(true);
}

function moveColumnWidth(event: PointerEvent): void {
  if (columnDrag) setColumnWidth(columnDrag.width + event.clientX - columnDrag.x);
}

function endColumnWidth(): void {
  columnDrag = null;
  columnResizing.value = false;
  holding(false);
}

function nudgeColumnWidth(event: KeyboardEvent): void {
  if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
  event.preventDefault();
  setColumnWidth(projectsShown.value + (event.key === "ArrowRight" ? 24 : -24));
}

function resetColumnWidth(): void {
  projectsWidth.value = PROJECTS_WIDTH;
}

/** A project picked in the column: the panel's; the one over the terminal goes, the keyboard back
 * in the project's terminal. */
function pickFromColumn(path: string): void {
  const over = columnOverlay.value;
  columnOverlay.value = false;
  void turnTo(path).then((turned) => {
    if (turned) panelPicked.value = { path, at: Date.now() };
    if (turned && over) backToTerminal();
  });
}

/** A folder the menu added: shown, and the search that found it emptied. */
function pickAdded(path: string): void {
  columnSide.value?.clear();
  columnOver.value?.clear();
  pickFromColumn(path);
}

// Wide again, the column is as the settings say; narrow again or collapsed, the one over the
// terminal waits for its button.
watch([columnNarrow, collapsed], () => {
  columnOverlay.value = false;
});

/* ---------- a project's menu (the column's right click) ---------- */

const projectMenuView = ref<InstanceType<typeof ProjectMenu> | null>(null);

function showProjectMenu(event: MouseEvent, target: Parameters<InstanceType<typeof ProjectMenu>["show"]>[1]): void {
  projectMenuView.value?.show(event, target);
}

/** The panel turned to `path`'s project, its view of it there before anything opens in it. */
async function turnTo(path: string): Promise<boolean> {
  if (props.project.path === path) return true;
  panelPath.value = path;
  // Half a second at the most, however fast the frames come.
  const until = performance.now() + 500;
  while (props.project.path !== path && performance.now() < until) await new Promise((done) => requestAnimationFrame(() => done(null)));
  return props.project.path === path;
}

/** The menu's "New tab", "New chat", "New Claude", "New Codex": opened as "+" opens them. */
async function openFromMenu(path: string, kind: "shell" | PlusKind): Promise<void> {
  if (!(await turnTo(path))) return;
  if (kind === "shell") void openTerminal(false);
  else if (kind === "chat") void openChat();
  else if (isAgent(kind)) void openTerminal(true, ownStart(kind));
  else void openChat(null, null, null, null, false, agentOf(kind.slice(5)));
}

/** The dev server's output, in the panel; shown already, it stays. */
async function outputFromMenu(path: string): Promise<void> {
  if (!(await turnTo(path))) return;
  if (showsOutput.value && job.value === null) {
    if (collapsed.value) toggleCollapsed();
    return;
  }
  openOutput(null);
}

/** Its Files window, which Pitwall's own window holds: from the panel's own window, that one comes
 * up with it. */
function filesFromMenu(path: string): void {
  if (windowed.value) {
    void emitTo("main", "reveal-files", { path });
    void api.openWindow();
  } else showFiles(path);
}

/** The projects folder's "Add a job to laps…": the Turlar page's new job, to run there (lib/laps:
 * `lapNewIn`); from the panel's own window, Pitwall's comes up with it. */
function lapFromMenu(path: string): void {
  if (windowed.value) {
    void emitTo("main", "reveal-page", { page: "laps", lap: path });
    void api.openWindow();
  } else lapNewIn.value = path;
}

/** Its settings, in its details on the Projects page (WindowApp: `revealProject`). */
function settingsFromMenu(path: string): void {
  if (windowed.value) {
    void emitTo("main", "reveal-project", { path, settings: true });
    void api.openWindow();
    return;
  }
  settingsAsked.value = path;
  listRequest.value = { path, at: Date.now() };
}

/** "Ask Delta…": its bar is Pitwall's window's, which knows the page it is on (WindowApp:
 * `projectAct`); from the panel's own window, that one comes up with it. */
function deltaFromMenu(path: string): void {
  void emitTo("main", "project-act", { path, act: "delta" } satisfies ProjectAct);
  if (windowed.value) void api.openWindow();
}

/** What the menu's rows do beyond the core, in the panel ("New command…" is the menu's own). */
const menuActs = { output: outputFromMenu, open: openFromMenu, files: filesFromMenu, settings: settingsFromMenu, lap: lapFromMenu, pick: pickAdded, delta: deltaFromMenu };

/* ---------- the history ---------- */

/** Below this width the panel has no room for the history beside the terminal: it lies over the
 * terminal's right side instead, and goes once a session is picked. */
const HISTORY_ROOM = 760;
const narrow = computed(() => panelWidth.value < HISTORY_ROOM + (lead.value ? leadRoom.value : 0));
/** The narrow panel's history, over the terminal. */
const overlayOpen = ref(false);
/** Shown, as "History" says it: never while the panel is collapsed. The column beside the terminal
 * is kept through a collapse and comes back with the panel; the narrow panel's goes with it. */
const historyOpen = computed(() => !collapsed.value && (narrow.value ? overlayOpen.value : terminalHistoryShown.value));
/** The history beside the terminal; `sliding`: its room is still opening, closing or being
 * resized. */
const beside = computed(() => terminalHistoryShown.value && !narrow.value && !collapsed.value);
const sliding = ref(false);
/** A few frames have passed since the panel came: until then the history takes its place (the
 * panel's width, measured) without moving, so coming to the page shows it as it was. */
const settled = ref(false);
/** The history's width as the panel allows it: what it was dragged to, the terminal's room (and
 * the project column's, beside it) kept. */
const widest = computed(() => Math.max(HISTORY_MIN, panelWidth.value - TERMINAL_ROOM - margins.value - (lead.value ? leadRoom.value : 0)));
const historyShown = computed(() => Math.min(historyWidth.value, widest.value));
/** The room opens in this long; closing, it waits as long again for the list to fade (CSS). */
const SLIDE_MS = COLLAPSE_MS + 120;
let slid: ReturnType<typeof setTimeout> | undefined;
const side = ref<InstanceType<typeof TerminalHistory> | null>(null);
const over = ref<InstanceType<typeof TerminalHistory> | null>(null);

// While the history's room (or the project column's) opens, closes or is dragged, the terminal
// follows its width frame by frame; the shell is told the size it ends at.
watch([beside, historyShown, lead, projectsShown], () => {
  if (!settled.value) return;
  sliding.value = true;
  clearTimeout(slid);
  slid = setTimeout(() => {
    sliding.value = false;
    if (!collapsed.value && !animating.value && active.value && !panesOn.value) fitView(active.value.id);
  }, SLIDE_MS + 40);
});

/** "History": the column beside the terminal, or a narrow panel's over it; shown, the keyboard
 * goes to its search, and a collapsed panel comes up with it. Hidden, back to the terminal. */
async function toggleHistory(): Promise<void> {
  const open = !historyOpen.value;
  // The panel comes up first: coming up, it would put away a history over the terminal.
  if (open && collapsed.value) {
    toggleCollapsed();
    await nextTick();
  }
  if (narrow.value) {
    overlayOpen.value = open;
    if (open) columnOverlay.value = false;
  } else terminalHistoryShown.value = open;
  if (!open) return backToTerminal();
  await nextTick();
  (narrow.value ? over : side).value?.focus();
}

function closeOverlay(): void {
  overlayOpen.value = false;
  backToTerminal();
}

function backToTerminal(): void {
  if (active.value) focusView(active.value.id);
}

/* The history's width: its handle, the gap between it and the terminal, drags it (the pointer
   moving left widens it); ←/→ step it; a double click puts the default back. */
let widthDrag: { x: number; width: number } | null = null;
const resizing = ref(false);

function setWidth(width: number): void {
  historyWidth.value = Math.round(Math.max(HISTORY_MIN, Math.min(widest.value, width)));
}

function startWidth(event: PointerEvent): void {
  widthDrag = { x: event.clientX, width: historyShown.value };
  resizing.value = true;
  (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
  event.preventDefault();
  holding(true);
}

function moveWidth(event: PointerEvent): void {
  if (widthDrag) setWidth(widthDrag.width + widthDrag.x - event.clientX);
}

function endWidth(): void {
  widthDrag = null;
  resizing.value = false;
  holding(false);
}

function nudgeWidth(event: KeyboardEvent): void {
  if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
  event.preventDefault();
  setWidth(historyShown.value + (event.key === "ArrowLeft" ? 24 : -24));
}

function resetWidth(): void {
  historyWidth.value = HISTORY_WIDTH;
}

/** A press on the terminal puts away the history lying over it. */
function pressScreen(): void {
  seeFinished(active.value?.id);
  overlayOpen.value = false;
  columnOverlay.value = false;
}

/**
 * What the panel says under its terminals after an administrator's shell was asked for (Windows):
 * it opened in a window of its own, sudo not running inline (with a link to Windows' setting), or
 * Windows refused it. It stays until it is closed, another takes its place or the panel turns to
 * another project.
 */
const notice = ref<"window" | "denied" | null>(null);
watch(
  () => props.project.path,
  () => (notice.value = null),
);
/** Administrator's tabs the last quit or update had open, which nothing put back: said once, after
 * the one above. */
const notRestored = computed(() => snapshot.value?.adminNotRestored ?? 0);
const shownNotice = computed(() => notice.value ?? (notRestored.value ? "restored" : null));

function closeNotice(): void {
  if (notice.value) notice.value = null;
  else void api.adminNotRestoredSeen().catch(() => undefined);
}

function openSudoSettings(): void {
  void api.openSudoSettings().catch(() => undefined);
}

/** A new tab: the shell, or with `claude` an agent's session (`start`: the agent, with the model
 * and in the mode picked from its list; without one, Claude as the project's settings say). With panes, or
 * `where` asked for, it goes into a pane (`placeTerminal`). `shell`: on Windows, the shell of the
 * list picked, an administrator's or not; an administrator's that opened in a window of its own,
 * or that Windows refused, opens no tab and the panel says so (`notice`). `account`: the agent's
 * account it runs with (picked in "+"'s details); without one, the account in use. `prompt`: what
 * the empty panel's box typed: an agent's first job, or a shell's line, typed into it as the user
 * would. True once a tab opened. */
async function openTerminal(
  claude = false,
  start: AgentStartChoice | null = null,
  where: Place | null = null,
  shell: ShellChoice | null = null,
  account: string | null = null,
  prompt: string | null = null,
  images: string[] = [],
): Promise<boolean> {
  if (opening.value) return false;
  opening.value = true;
  openError.value = null;
  // The project it was asked for in, whichever the panel shows by the time it opens.
  const path = props.project.path;
  try {
    // A new terminal is meant to be seen, and its shell starts at the open panel's size.
    if (collapsed.value) {
      toggleCollapsed();
      await new Promise((resolve) => setTimeout(resolve, COLLAPSE_MS + 60));
    }
    const size = viewport.value && !panesOn.value && !where ? measure(viewport.value) : null;
    const opened = await api.openTerminal(path, claude, size, start, shell, account, claude ? prompt : null, claude ? images : []);
    if (opened.kind !== "tab") {
      notice.value = opened.kind;
      return false;
    }
    const view = opened.view;
    placeOpened(path, view.id, where, claude ? "claude" : "shell");
    if (prompt && !claude) void api.writeTerminal(view.id, `${prompt.replace(/\r?\n/g, "\r")}\r`).catch(() => undefined);
    return true;
  } catch (error) {
    openError.value = String(error);
    return false;
  } finally {
    opening.value = false;
  }
}

/** A new chat tab (the "+" menu's Yeni sohbet, an empty pane's button, the empty panel's box):
 * opened as every chat is, through `startChat` (lib/chat/open: the trust question first), placed
 * as a new tab is; `start` (none: as the project's settings say) and `prompt`, the box's, the prompt sent once the chat is ready (the
 * chat box's message as its composer made it); `later`, a line of the box's the chat runs once
 * ready (lib/chat/draft); `exact`, the box's mode was picked. True once a tab opened. */
async function openChat(
  where: Place | null = null,
  start: AnyChatStart | null = null,
  prompt: string | ChatOutgoing | null = null,
  later: string | null = null,
  exact = false,
  agent: ChatAgent = "claude",
): Promise<boolean> {
  if (opening.value) return false;
  opening.value = true;
  const path = props.project.path;
  try {
    if (collapsed.value) {
      toggleCollapsed();
      await new Promise((resolve) => setTimeout(resolve, COLLAPSE_MS + 60));
    }
    const sent = typeof prompt === "string" ? { text: prompt, images: [], documents: [], priority: "next" as const, pasted: false } : prompt;
    const opened = await startChat(path, { agent, start, prompt: sent, exact });
    if (!opened) return false;
    if (opened.kind !== "tab") {
      notice.value = opened.kind;
      return false;
    }
    const view = opened.view;
    if (later) handOff(view.id, later);
    placeOpened(path, view.id, where, "chat");
    return true;
  } finally {
    opening.value = false;
  }
}

/** The empty panel's box, which takes the keyboard where "New tab" did. */
const emptyBox = ref<InstanceType<typeof TerminalEmpty> | null>(null);

/** What the empty panel's box (or an empty pane's, `where`) asked for: the kind it picked, opened
 * with what was typed. Claude's tab here is always the terminal: the box names the chat apart. */
function launchEmpty(request: EmptyStart, where: Place | null = null): Promise<boolean> {
  const prompt = request.text || null;
  // Sent from the panel's own box: its leave and the new view's arrival are drawn (`emptyGoing`).
  if (!where) {
    emptyGoing.value = true;
    window.clearTimeout(goingTimer);
    goingTimer = window.setTimeout(() => (emptyGoing.value = false), 4000);
  }
  const chat = request.chat;
  const opened =
    request.kind === "chat"
      ? openChat(where, chat ? chat.start : request.start, chat?.message ?? prompt, chat?.later ?? null, chat?.exact ?? false, chat?.agent ?? "claude")
      : request.kind === "shell"
        ? openTerminal(false, null, where, request.shell, null, prompt)
        : openTerminal(true, request.start ?? ownStart(request.kind), where, null, null, prompt, request.images ?? []);
  return opened
    .catch(() => false)
    .then((ok) => {
      if (!ok && !where) emptyGoing.value = false;
      return ok;
    });
}

/**
 * The empty box was just sent from: it goes up and fades as the tab it opened comes, and that tab
 * rises into its place. Only then; a project picked, a tab closed, change at once as before.
 */
const emptyGoing = ref(false);
const arriving = ref(false);
let goingTimer = 0;
let arrivingTimer = 0;

watch(
  () => !!active.value,
  (shown) => {
    if (!shown || !emptyGoing.value) return;
    arriving.value = true;
    window.clearTimeout(arrivingTimer);
    arrivingTimer = window.setTimeout(() => (arriving.value = false), 450);
  },
);

function emptyLeft(): void {
  emptyGoing.value = false;
  window.clearTimeout(goingTimer);
}

function show(id: number): void {
  asked = id;
  chooseTab(props.project.path, { kind: "terminal", id });
}

/**
 * What Claude or Codex finished in a tab counts as seen once the tab is looked at: picked (a
 * click, the keyboard) or pressed in, the panel open. That session's turn alone: the project's
 * other sessions keep waiting on you until they are looked at too.
 */
function seeFinished(id: number | undefined): void {
  if (id === undefined || collapsed.value) return;
  const rows = sessions.value?.sessions ?? [];
  const finished = rows.find((row) => row.origin.kind === "pitwall" && row.origin.terminal === id && row.phase === "waiting" && row.turn?.kind === "finished");
  if (!finished) return;
  void api.markSessionSeen(finished.id).catch(() => undefined);
}

/**
 * A tab that came by itself while this panel was up: one the core opened at a board card's
 * moment (`unasked`). The tab or the output in sight stays in sight and the keyboard stays where
 * it is: whoever is typing here goes on typing where they were. With only the empty terminal in
 * sight, the one that came shows, without the keyboard. A tab the user asked for (put back, a card
 * given by hand) is shown as any other.
 */
watch(
  () => [props.project.path, terminals.value] as const,
  ([path, list], [wasPath, was]) => {
    // With panes, one that came by itself waits in no pane.
    if (path !== wasPath || layout.value) return;
    const came = list.filter((term) => !was.some((old) => old.id === term.id));
    // One this panel is opening is asked for, and so is any the core doesn't call unasked.
    if (!came.length || opening.value || !came.every((term) => term.unasked)) return;
    const choice = chosenTab.value[path];
    if (choice?.kind === "output") return;
    if (came.some((term) => term.id === choice?.id)) return;
    const shown = was.find((term) => term.id === choice?.id) ?? was[was.length - 1];
    if (!shown) {
      const first = came[came.length - 1];
      followedTab.value = first.id;
      chooseTab(path, { kind: "terminal", id: first.id });
    } else if (shown.id !== choice?.id && list.some((term) => term.id === shown.id)) chooseTab(path, { kind: "terminal", id: shown.id });
  },
  // Before the shown tab is worked out again.
  { flush: "sync" },
);

/**
 * The tab asked for here, until it shows: clicked, picked, opened from "+" or brought up
 * (`terminalRequest`). Only that one takes the keyboard, and the one a project picked in the list
 * shows (lib/panel: `panelFocus`); a tab a page shows for its own selection (`followProject`,
 * `followTab`) comes up without it, so the page keeps its arrow keys.
 */
let asked: number | null = null;

/** A first job its agent couldn't be given yet, on the clipboard: the user pastes it themselves. */
async function copyFirstJob(id: number): Promise<void> {
  const text = await api.takeFirstJob(id).catch(() => null);
  if (text) void api.copyText(text);
}

/* ---------- "+": a new tab, or an agent's session ---------- */

/** The shells installed here: asked of the core as the panel comes up and again as "+" opens. */
const shells = ref<TerminalShells>(NO_SHELLS);
function findShells(): void {
  void api
    .terminalShells()
    .then((found) => (shells.value = found))
    .catch(() => undefined);
}
findShells();

/** "+"'s menu (AddMenu): a new tab, "New Claude", "New Codex" for the agents that are on, each
 * opening at a click as the project's settings say, its details beside it. */
const addMenuView = ref<InstanceType<typeof AddMenu> | null>(null);

function addMenu(event: Event): void {
  if (opening.value) return;
  findShells();
  addMenuView.value?.show(event.currentTarget as HTMLElement, event.type === "keydown");
}

/** What "+" says it opens: a tab or the agents that are on. */
const addLabel = computed(() => {
  const able = agentsFor("tab");
  return able.length > 1 ? t("terminal.add.all") : t(agentKey("terminal.add", able[0] ?? "claude"));
});

/** How a tab of `agent` starts as the project's settings say: Claude's as no start (the core
 * reads them), any other's with them said. */
function ownStart(agent: Agent): AgentStartChoice | null {
  return partOf(agent).bare ? null : projectChoiceOf(props.project, agent);
}

/** A new agent's tab as the project's settings say: Claude's, or the first one on while Claude is
 * off. While Settings › Terminal says "Sohbet" for it ("… açılınca"), a chat of it. */
function openAgent(agent: Agent | null = null, account: string | null = null): void {
  const which = agent ?? agentsFor("tab")[0] ?? "claude";
  if (partOf(which).opensChat(chatSettings.value) && agentCan(which, "chat")) return void openChatTab(which, null, null, account);
  void openTerminal(true, ownStart(which), null, null, account);
}

/**
 * A Claude tab asked for anywhere but "+"'s Yeni Claude row and the empty panel's box (a pane's
 * split menu, a page's request, a double click on the tab row): Claude Code's terminal, or while Settings ›
 * Claude says "Sohbet" (Claude açılınca), a chat (lib/chat/open) with the same start and account,
 * placed as the terminal would be. "+" keeps both, Yeni Claude and Yeni sohbet, as rows of their own.
 */
async function openAgentTab(agent: Agent, start: AgentStartChoice | null = null, where: Place | null = null, shell: ShellChoice | null = null): Promise<void> {
  const part = partOf(agent);
  if (!part.tabsAsChat || !part.opensChat(chatSettings.value)) return void (await openTerminal(true, start ?? ownStart(agent), where, shell));
  await openChatTab(agent, start, where, null);
}

/** A chat of `agent` placed as a terminal would be, with its start (Claude's) and account. */
async function openChatTab(agent: ChatAgent, start: AgentStartChoice | null, where: Place | null, account: string | null): Promise<void> {
  if (opening.value) return;
  opening.value = true;
  const path = props.project.path;
  try {
    // The trust question (once per project) may come first; the tab is shown once it opens.
    const opened = await startChat(path, { agent, start: partOf(agent).chatTakesStart ? start : null, account });
    if (opened?.kind !== "tab") return;
    placeOpened(path, opened.view.id, where, "chat");
  } finally {
    opening.value = false;
  }
}

/* ---------- the panes ---------- */

/** Terminals just opened that the core's list doesn't show yet: their panes wait for them. */
const fresh = new Set<number>();

/** A tab that just opened for `path`, shown there: in its panes when it has them or a place was
 * asked for. With another project in the panel by now (picked while it opened), it is that
 * project's own tab all the same, and takes nothing here. */
function placeOpened(path: string, id: number, where: Place | null, kind: PaneKind): void {
  if (path === props.project.path) asked = id;
  // The core lists a new terminal before it answers: one listed already is waited for no longer,
  // and its pane goes as soon as it closes.
  if (!panelPlace(path)?.terminals.some((term) => term.id === id)) fresh.add(id);
  if (where || paneLayouts.value[path]) placeTerminal(id, where ?? { kind: "auto" }, kind, path);
  chooseTab(path, { kind: "terminal", id });
}

/** The stage's width: the panel's, less its margins and the history beside it. */
const stageWidth = computed(() => Math.max(0, panelWidth.value - (lead.value ? edge.value + leadRoom.value : edge.value) - (beside.value ? historyShown.value + 12 + edge.value : edge.value)));

/** The room panes would have with the panel `tall` px high. */
function roomAt(tall: number): { w: number; h: number } {
  return { w: stageWidth.value, h: tall - PANES_CHROME };
}

/** How tall the panel can get: along the bottom, the page's whole height, over its bar too; the
 * card, the page's whole room; in its window, as tall as it is. */
function tallest(): number {
  if (floating.value) return area.value.h || window.innerHeight;
  if (windowed.value) return ownHeight.value || window.innerHeight;
  return panel.value?.parentElement?.clientHeight ?? window.innerHeight;
}

/** Where the panes are now, as shown. */
function placedNow(): Placed | null {
  const now = layout.value;
  if (!now) return null;
  return panesView.value?.placed ?? place(now.tree, paneRoom.value.w, paneRoom.value.h);
}

/** The panes show as they are (not dealt out or squeezed for want of room, none zoomed): only then
 * is a pane split by the keys or by a terminal coming. */
function panesAsIs(): boolean {
  return !layout.value?.zoom && (panesView.value?.shown.mode ?? "as-is") === "as-is";
}

/**
 * The panes changed: kept, the keyboard's pane `focus` and the maximized one `zoom` while it is
 * there; with fewer than two left, one terminal at a time again, the one left shown.
 */
function commitTree(tree: PaneNode | null, focus: string, zoom = layout.value?.zoom ?? null): void {
  const path = props.project.path;
  const panes = tree ? leaves(tree) : [];
  if (!tree || panes.length < 2) {
    setPanes(path, null);
    const left = panes[0]?.terminal ?? null;
    if (left !== null) chooseTab(path, { kind: "terminal", id: left });
    return;
  }
  const focused = panes.find((pane) => pane.key === focus) ?? panes[0];
  setPanes(path, { tree, focus: focused.key, zoom: panes.some((pane) => pane.key === zoom) ? zoom : null, rev: layout.value?.rev ?? 0 });
  if (focused.terminal !== null) chooseTab(path, { kind: "terminal", id: focused.terminal });
}

/** One of the last two panes left empty: the keyboard goes to the other's terminal, and it is
 * maximized no longer. The panes stay as they are for the next terminal. */
function emptied(tree: PaneNode, key: string, focus: string, zoom: string | null): { tree: PaneNode; focus: string; zoom: string | null } {
  const next = setTerminal(tree, key, null);
  return { tree: next, focus: focus === key ? (leaves(next).find((pane) => pane.terminal !== null)?.key ?? focus) : focus, zoom: zoom === key ? null : zoom };
}

/** A pane taken out of the panes: its terminal, if it has one, stays open and waits. Of the last
 * two, one with a terminal stays, empty, as a closed terminal's does; an empty one goes. */
function takeOut(key: string): void {
  const now = layout.value;
  if (!now) return;
  if (leaves(now.tree).length <= 2 && (findLeaf(now.tree, key)?.terminal ?? null) !== null) {
    const out = emptied(now.tree, key, now.focus, now.zoom);
    return commitTree(out.tree, out.focus, out.zoom);
  }
  const { tree, neighbour } = removePane(now.tree, key);
  commitTree(tree, now.focus === key ? (neighbour ?? "") : now.focus);
}

/** A pane picked (pressed, the keys); `keyboard`: its terminal takes the keyboard. */
function focusPane(key: string, keyboard: boolean): void {
  const now = layout.value;
  if (!now) return;
  if (now.focus !== key) setPanes(props.project.path, { ...now, focus: key });
  const id = findLeaf(now.tree, key)?.terminal ?? null;
  if (id === null) return;
  const same = active.value?.id === id;
  if (keyboard) asked = id;
  chooseTab(props.project.path, { kind: "terminal", id });
  seeFinished(id);
  if (keyboard && same) focusView(id);
}

/** The empty pane a terminal coming goes into: the focused one if it is empty, else the first. */
function emptyPane(tree: PaneNode, focus: string): PaneLeaf | undefined {
  const panes = leaves(tree).filter((pane) => pane.terminal === null);
  return panes.find((pane) => pane.key === focus) ?? panes[0];
}

/**
 * A new terminal into the panes: beside a pane, into an empty one, or where there is room (an
 * empty pane, else beside the focused one, to the right, then below, else in its place, the one
 * there waiting). With one terminal at a time, a split makes panes of the one shown and the new one.
 */
function placeTerminal(id: number, where: Place, kind: PaneKind = kindOfTerminal(id), path = props.project.path): void {
  const here = path === props.project.path;
  const now = paneLayouts.value[path] ?? null;
  const added = leaf(id);
  if (!now) {
    const shown = here ? active.value?.id : shownIn(path, id);
    if (where.kind !== "split" || shown === undefined) return;
    const first = leaf(shown);
    setPanes(path, { tree: splitPane(first, first.key, where.dir, added, where.before), focus: added.key, zoom: null, rev: 0 });
    return;
  }
  let tree: PaneNode;
  let focus = added.key;
  // With as many panes as there may be, a split asked for finds it a place as `auto` does.
  const more = canAddPane(now.tree);
  // The pane asked for went while the terminal opened: it finds a place as `auto` does.
  const there = where.kind !== "auto" && !!findLeaf(now.tree, where.key);
  if (where.kind === "split" && there && more) tree = splitPane(now.tree, where.key, where.dir, added, where.before);
  else if (where.kind === "cell" && there) {
    tree = setTerminal(now.tree, where.key, id);
    focus = where.key;
  } else {
    const empty = emptyPane(now.tree, now.focus);
    const beside = (side: Side): boolean => here && more && panesAsIs() && canPlace(now.tree, now.focus, side, paneRoom.value, kind);
    if (empty) {
      tree = setTerminal(now.tree, empty.key, id);
      focus = empty.key;
    } else if (beside("right")) tree = splitPane(now.tree, now.focus, "row", added);
    else if (beside("bottom")) tree = splitPane(now.tree, now.focus, "col", added);
    else {
      tree = setTerminal(now.tree, now.focus, id);
      focus = now.focus;
    }
  }
  setPanes(path, { ...now, tree, focus, zoom: null });
}

/** The terminal `path` shows one at a time, but for the new one `but`. */
function shownIn(path: string, but: number): number | undefined {
  const ids = (panelPlace(path)?.terminals ?? []).map((term) => term.id).filter((id) => id !== but);
  const choice = chosenTab.value[path];
  return choice?.kind === "terminal" && ids.includes(choice.id) ? choice.id : ids[ids.length - 1];
}

// One listed is waited for no longer, whichever project the panel shows: closed later, it is gone.
watch(panelPlaces, (places) => {
  if (fresh.size) for (const place of places) for (const term of place.terminals) fresh.delete(term.id);
});

/** An open terminal in no pane, brought into the pane `into` (its terminal, if it has one, then
 * waits). It takes the keyboard. */
function bring(id: number, into: string): void {
  const now = layout.value;
  if (!now) return;
  asked = id;
  setPanes(props.project.path, { ...now, tree: setTerminal(now.tree, into, id), focus: into, zoom: null });
  chooseTab(props.project.path, { kind: "terminal", id });
}

// A terminal that closed leaves its pane, the room going to its neighbour; so does one put into a
// pane once it had closed. Of the last two panes, its pane stays, empty: the panes are left as
// they are for the next terminal, never back to one terminal at a time.
watch(
  () => [props.project.path, terminals.value.map((term) => term.id).join(), layout.value ? leaves(layout.value.tree).map((pane) => pane.terminal).join() : ""] as const,
  () => {
    const now = layout.value;
    const alive = new Set(terminals.value.map((term) => term.id));
    for (const id of fresh) if (alive.has(id)) fresh.delete(id);
    if (!now) return;
    const gone = leaves(now.tree).filter((pane) => pane.terminal !== null && !alive.has(pane.terminal) && !fresh.has(pane.terminal));
    if (!gone.length) return;
    let tree: PaneNode | null = now.tree;
    let focus = now.focus;
    let zoom = now.zoom;
    for (const pane of gone) {
      if (!tree) break;
      if (leaves(tree).length <= 2) {
        ({ tree, focus, zoom } = emptied(tree, pane.key, focus, zoom));
        continue;
      }
      const out = removePane(tree, pane.key);
      tree = out.tree;
      if (focus === pane.key) focus = out.neighbour ?? "";
    }
    commitTree(tree, focus, zoom);
  },
  { immediate: true },
);

// A terminal chosen elsewhere (a page's selection, a request, the output given back): its pane
// takes the focus; one asked for that is in no pane comes in where there is room.
watch(chosen, (choice) => {
  const now = layout.value;
  if (!now || choice?.kind !== "terminal") return;
  const pane = leafOf(now.tree, choice.id);
  if (pane) {
    if (pane.key !== now.focus) setPanes(props.project.path, { ...now, focus: pane.key });
  } else if (asked === choice.id && terminals.value.some((term) => term.id === choice.id)) placeTerminal(choice.id, { kind: "auto" });
});

// Back to one terminal at a time: the one shown goes into the viewport again.
watch(panesOn, async (on) => {
  if (on) return;
  await nextTick();
  const id = active.value?.id;
  if (id !== undefined && viewport.value) attach(id, viewport.value, !collapsed.value && !animating.value, panelTyping.value && !collapsed.value, newTabSize);
});

// A tab the Overview's call held comes back: the one shown goes into the viewport again (a chat's
// ChatView mounts by itself). Back too when another is lent in the same moment.
watch(lent, async (now, was) => {
  if (was === null || was === now || panesOn.value) return;
  await nextTick();
  if (active.value?.id !== was || !viewport.value) return;
  attach(was, viewport.value, !collapsed.value && !animating.value, false);
});

// Panes that need more room than the panel has: it grows to hold them, as far as it can.
watch(
  () => (layout.value ? minSize(layout.value.tree).h : 0),
  (least) => {
    if (!least) return;
    const need = least + PANES_CHROME;
    if (panesTall.value < need) panesTall.value = Math.min(need, Math.max(PANEL_MIN, tallest()));
  },
  { immediate: true },
);

/* The Düzen menu. */

const presetNow = computed(() => presetOf(layout.value?.tree ?? null));
/** "Tek", the panes' count, or which of them is zoomed. */
const layoutCount = computed(() => {
  const now = layout.value;
  if (!now) return t("panes.single");
  const panes = leaves(now.tree);
  // Squeezed for want of room, the pane with the keyboard fills it as a zoomed one does.
  const filling = now.zoom ?? (panesView.value?.shown.mode === "squeezed" ? now.focus : null);
  const zoomed = filling ? panes.findIndex((pane) => pane.key === filling) : -1;
  return zoomed >= 0 ? `${zoomed + 1}/${panes.length}` : String(panes.length);
});
const menuRoom = computed(() => roomAt(panesWant()));

/** A layout fits the panel at its tallest, with the terminals it would hold. */
function fitsPreset(id: PresetId): boolean {
  return id === "1" || preset(id, presetOrder(PRESETS.find((each) => each.id === id)?.count ?? 2), stageWidth.value, tallest() - PANES_CHROME) !== null;
}

/** The terminals a layout of `count` panes holds, in their tabs' order: the one shown among them. */
function presetOrder(count: number): number[] {
  const shown = active.value?.id;
  const order = terminals.value.map((term) => term.id);
  const at = shown === undefined ? -1 : order.indexOf(shown);
  if (shown !== undefined && at >= count) {
    order.splice(at, 1);
    order.splice(count - 1, 0, shown);
  }
  return order;
}

/**
 * A layout picked: Tek, one terminal at a time, the focused one shown; else that many panes, the
 * project's terminals in them in their tabs' order (the one shown among them), empty past them;
 * the panel grows if it must. Terminals left over wait.
 */
function pickLayout(id: PresetId): void {
  const path = props.project.path;
  const shown = active.value?.id;
  if (id === "1") {
    setPanes(path, null);
    if (shown !== undefined) chooseTab(path, { kind: "terminal", id: shown });
    return;
  }
  const order = presetOrder(PRESETS.find((each) => each.id === id)?.count ?? 2);
  const top = tallest();
  const tall = Math.min(panesWant(), top);
  const tree = preset(id, order, stageWidth.value, tall - PANES_CHROME) ?? preset(id, order, stageWidth.value, top - PANES_CHROME);
  if (!tree) return;
  panesTall.value = Math.min(top, Math.max(tall, minSize(tree).h + PANES_CHROME));
  const panes = leaves(tree);
  const focus = panes.find((pane) => pane.terminal === shown) ?? panes[0];
  setPanes(path, { tree, focus: focus.key, zoom: null, rev: layout.value?.rev ?? 0 });
  if (focus.terminal !== null) chooseTab(path, { kind: "terminal", id: focus.terminal });
  if (collapsed.value) toggleCollapsed();
}

function evenPanes(): void {
  const now = layout.value;
  if (now) setPanes(props.project.path, { ...now, tree: evenAll(now.tree) });
}

function renameTerminal(id: number): void {
  const term = terminals.value.find((each) => each.id === id);
  if (term) renaming.value = { id, name: term.name };
}

function zoomFocused(): void {
  const now = layout.value;
  if (now) setPanes(props.project.path, { ...now, zoom: now.zoom ? null : now.focus });
}

/** ⌥⌘ and an arrow: the nearest pane that way, the keyboard in it. */
function moveFocus(act: PaneAction): void {
  const now = layout.value;
  const placed = placedNow();
  if (!now || !placed || now.zoom) return;
  const from = placed.panes.find((pane) => pane.leaf.key === now.focus);
  if (!from) return;
  const across = act === "left-pane" || act === "right-pane";
  const ahead = placed.panes.filter((pane) => {
    if (act === "left-pane") return pane.x + pane.w <= from.x;
    if (act === "right-pane") return pane.x >= from.x + from.w;
    if (act === "up-pane") return pane.y + pane.h <= from.y;
    return pane.y >= from.y + from.h;
  });
  const middle = (pane: PlacedPane) => ({ x: pane.x + pane.w / 2, y: pane.y + pane.h / 2 });
  const here = middle(from);
  const score = (pane: PlacedPane): number => {
    const there = middle(pane);
    const overlap = across ? Math.min(pane.y + pane.h, from.y + from.h) - Math.max(pane.y, from.y) : Math.min(pane.x + pane.w, from.x + from.w) - Math.max(pane.x, from.x);
    const along = across ? Math.abs(there.x - here.x) : Math.abs(there.y - here.y);
    const aside = across ? Math.abs(there.y - here.y) : Math.abs(there.x - here.x);
    return (overlap > 0 ? 0 : 100_000) + along + aside / 4;
  };
  const next = ahead.sort((a, b) => score(a) - score(b))[0];
  if (!next) return;
  focusPane(next.leaf.key, true);
  if (next.leaf.terminal === null) void nextTick(() => panel.value?.querySelector<HTMLElement>(".pane.on .cell button")?.focus());
}

/** The panes' keys, pressed anywhere in the panel (lib/panes: `paneAction`); and the search's
 * (lib/terminals: `findKey`) where the keyboard is in neither the terminal nor its search bar, which
 * answer them themselves: on the tabs, a pane's head. */
function onPanelKey(event: KeyboardEvent): void {
  if (sendKey(event) && !event.defaultPrevented && !renaming.value && !errorCard.value) {
    event.preventDefault();
    return toggleSend();
  }
  // The send window holds the keyboard: the panel's own keys wait until it is gone.
  if (sending.value.on) return;
  const find = findKey(event);
  const shown = active.value && !showsOutput.value ? active.value.id : null;
  if (find && shown !== null && !event.defaultPrevented && (find === "open" || finds.has(shown))) {
    event.preventDefault();
    if (find !== "open") return findStep(shown, find);
    if (collapsed.value) toggleCollapsed();
    return openFind(shown);
  }
  const act = paneAction(event);
  if (!act || renaming.value || errorCard.value) return;
  const now = layout.value;
  if (act === "right" || act === "down") {
    const dir: SplitDir = act === "right" ? "row" : "col";
    event.preventDefault();
    if (opening.value) return;
    if (now) {
      if (panesAsIs() && canAddPane(now.tree) && canPlace(now.tree, now.focus, dir === "row" ? "right" : "bottom", paneRoom.value, "shell")) void openTerminal(false, null, { kind: "split", key: now.focus, dir });
    } else if (active.value) {
      const room = roomAt(Math.min(panesWant(), tallest()));
      if (canSplit({ x: 0, y: 0, ...room }, dir, [kindOfTerminal(active.value.id), "shell"])) void openTerminal(false, null, { kind: "split", key: "", dir });
    }
    return;
  }
  if (!now) return;
  event.preventDefault();
  if (act === "zoom") zoomFocused();
  else if (act === "even") evenPanes();
  else moveFocus(act);
}

/* ---------- dropped onto the terminals ---------- */

/** Something dragged onto the terminals from elsewhere in the panel: a session from the history
 * (TerminalHistory) or, one terminal at a time, a tab from the row. */
/** Something dragged onto the terminals: a session from the history, or a tab off the row.
 * `terminal`: the tab it is (a session's, the one it runs in); `chat`: a session that opens in a
 * chat. */
type Incoming = { kind: "session" | "tab"; id: string | number; name: string; agent: Agent | null; terminal: number | null; chat: boolean; x: number; y: number };
const incoming = ref<Incoming | null>(null);
/** Where it would land: a pane (`pane`; none with one terminal at a time) and its side, or the
 * middle (`side` none: into that pane, or for a session with one terminal at a time, a tab). */
type Landing = { pane: string | null; side: Side | null };

const stageEl = ref<HTMLElement | null>(null);
const panesView = ref<InstanceType<typeof TerminalPanes> | null>(null);

/* ---------- the tabs on screen ---------- */

/**
 * The tabs whose content can be seen here right now, terminals and chats: the one shown, or with
 * panes each pane's (a pane that fills the room: its own alone); none while the panel is folded
 * (once it has slid shut), an output stands in the terminal's place or the window is off screen.
 */
const panelSeen = computed<number[]>(() => {
  if (!visible.value || showsOutput.value || (collapsed.value && !animating.value)) return [];
  const now = layout.value;
  // Panes not drawn yet: all of them, rather than one too few.
  if (now) return panesView.value?.seen ?? leaves(now.tree).flatMap((pane) => (pane.terminal === null ? [] : [pane.terminal]));
  return active.value ? [active.value.id] : [];
});
/** With the tab the Overview's call holds (lib/terminals: `lent`), which is on screen there: its
 * output comes at once, as the user types into it and as the call reads its dialog. */
const seenTabs = computed<number[]>(() => (lent.value !== null && visible.value ? [...panelSeen.value, lent.value] : panelSeen.value));
/** The panel is this page's to speak for: in its own window, while the core says it stands there
 * (that window's page lives a moment longer than its panel's stay); in Pitwall's window, always
 * (there this panel is only drawn while it stands in it). */
const hosting = computed(() => !windowed.value || panelStand.value === "window");
// The core hears which tabs are on screen from the one page that has the panel (lib/terminals:
// `showTabs`), and only when they change.
watch([hosting, seenTabs], ([hosts, ids]) => showTabs(hosts ? ids : null), { immediate: true });
// The panel goes from this page: to the other window (nothing more is said here: that page speaks
// from now on), or because there is nothing to show it for (no tab is on screen).
onBeforeUnmount(() => showTabs(panelAway() || !hosting.value ? null : []));

function overStage(x: number, y: number): boolean {
  const box = stageEl.value?.getBoundingClientRect();
  return !!box && x >= box.left && x <= box.right && y >= box.top && y <= box.bottom;
}

/** What a terminal dragged in needs a pane of: its tab's, else a chat's, an agent's or a shell's. */
function kindComing(drag: Incoming): PaneKind {
  if (drag.terminal !== null) return kindOfTerminal(drag.terminal);
  return drag.chat ? "chat" : drag.agent ? "claude" : "shell";
}

function landingAt(drag: Incoming): Landing | null {
  const box = stageEl.value?.getBoundingClientRect();
  if (!box || !overStage(drag.x, drag.y)) return null;
  if (layout.value) {
    // A tab in a pane already moves from it, as a pane dragged by its head does.
    const own = drag.terminal !== null ? leafOf(layout.value.tree, drag.terminal) : undefined;
    const at = panesView.value?.dropAt(drag.x, drag.y, own ? { from: own.key } : kindComing(drag));
    // With as many panes as there may be, it goes into a pane, never beside one.
    return at ? { pane: at.key, side: own || canAddPane(layout.value.tree) ? at.side : null } : null;
  }
  const shown = active.value;
  // A tab beside itself is no split; with nothing shown, a session opens as a tab.
  if (drag.kind === "tab" && (!shown || shown.id === drag.id)) return null;
  if (!shown) return { pane: null, side: null };
  const rx = (drag.x - box.left) / box.width;
  const ry = (drag.y - box.top) / box.height;
  const near: [Side, number][] = [
    ["left", rx],
    ["right", 1 - rx],
    ["top", ry],
    ["bottom", 1 - ry],
  ];
  const side = near.sort((a, b) => a[1] - b[1])[0][0];
  const middle = rx > 0.3 && rx < 0.7 && ry > 0.3 && ry < 0.7;
  const room = roomAt(Math.min(panesWant(), tallest()));
  if (!middle && canSplit({ x: 0, y: 0, ...room }, side === "left" || side === "right" ? "row" : "col", [kindOfTerminal(shown.id), kindComing(drag)])) return { pane: null, side };
  return drag.kind === "tab" ? null : { pane: null, side: null };
}

const landing = computed(() => (incoming.value ? landingAt(incoming.value) : null));
/** The panes show their own landing; one terminal at a time shows it here. */
const paneLanding = computed(() => (landing.value?.pane ? { key: landing.value.pane, side: landing.value.side } : null));
const OPEN_AT: Record<Side, "panes.openLeft" | "panes.openRight" | "panes.openAbove" | "panes.openBelow"> = { left: "panes.openLeft", right: "panes.openRight", top: "panes.openAbove", bottom: "panes.openBelow" };
const MOVE_AT: Record<Side, "panes.moveLeft" | "panes.moveRight" | "panes.moveUp" | "panes.moveDown"> = { left: "panes.moveLeft", right: "panes.moveRight", top: "panes.moveUp", bottom: "panes.moveDown" };
const landingLabel = computed(() => {
  const at = landing.value;
  if (!at || at.pane) return "";
  if (at.side) return t(incoming.value?.kind === "tab" ? MOVE_AT[at.side] : OPEN_AT[at.side]);
  return t("panes.openTab");
});

function placeOf(at: Landing): Place | null {
  if (!at.side) return at.pane === null ? null : { kind: "cell", key: at.pane };
  return { kind: "split", key: at.pane ?? "", dir: at.side === "left" || at.side === "right" ? "row" : "col", before: at.side === "left" || at.side === "top" };
}

/**
 * A terminal put where something was let go: beside a pane, into one (whose terminal then waits),
 * or with one terminal at a time beside the one shown. One that is in a pane already moves there.
 */
function placeDropped(id: number, place: Place): void {
  const now = layout.value;
  const own = now ? leafOf(now.tree, id) : undefined;
  if (now && own) {
    if (place.kind === "split" && own.key !== place.key) {
      const edge: Side = place.dir === "row" ? (place.before ? "left" : "right") : place.before ? "top" : "bottom";
      setPanes(props.project.path, { ...now, tree: movePane(now.tree, own.key, place.key, edge), focus: own.key, zoom: null });
    } else if (place.kind === "cell" && own.key !== place.key) setPanes(props.project.path, { ...now, tree: swapPanes(now.tree, own.key, place.key), focus: own.key, zoom: null });
    return;
  }
  if (!now && active.value?.id === id) return;
  placeTerminal(id, place);
}

/** Where a session let go on the terminals goes, while its tab opens (or comes up): the request
 * that brings its terminal takes it (`terminalRequest`). */
let dropPlace: { place: Place; at: number } | null = null;

function sessionDragged(drag: { id: string; name: string; agent: Agent; terminal: number | null; chat: boolean; x: number; y: number } | null): void {
  incoming.value = drag ? { kind: "session", ...drag } : null;
}

/** A session let go on the terminals: it opens there as a click on its row would (a chat while
 * Settings › Terminal's "Claude açılınca" says Sohbet, else `resume_claude`), a tab of Pitwall's it
 * runs in coming there. Let go elsewhere, nothing happens. */
function sessionDropped(id: string): void {
  const at = landing.value;
  incoming.value = null;
  if (!at) return;
  const place = placeOf(at);
  dropPlace = place ? { place, at: Date.now() } : null;
  const history = side.value ?? over.value;
  void history?.openDropped(id).then((opened) => {
    if (!opened) dropPlace = null;
  });
}

/* A pane dragged by its head back onto the tab row: out of the panes, a tab again where it is let
   go among the others (the line in the row says where). */

const tabsRow = ref<HTMLElement | null>(null);
/** Where along the row a pane dragged over it would go in, while one is. */
const rowMark = ref<number | null>(null);

function rowAt(x: number, y: number): boolean {
  const box = tabsRow.value?.getBoundingClientRect();
  return !!box && x >= box.left && x <= box.right && y >= box.top - 6 && y <= box.bottom + 4;
}

/** The row's tab a pane let go at `x` goes before (none: after the last), and where the line is. */
function rowSlot(x: number): { before: number | null; left: number } {
  const row = tabsRow.value?.getBoundingClientRect();
  const list = tablist.value;
  if (!row || !list) return { before: null, left: 0 };
  const tabs = [...list.querySelectorAll<HTMLElement>("[data-tab-id]")];
  for (const tab of tabs) {
    const box = tab.getBoundingClientRect();
    if (x < box.left + box.width / 2) return { before: Number(tab.dataset.tabId), left: box.left - row.left - 1 };
  }
  const last = tabs[tabs.length - 1]?.getBoundingClientRect();
  return { before: null, left: (last ? last.right : list.getBoundingClientRect().left) - row.left + 1 };
}

const rowMarkLeft = computed(() => (rowMark.value === null ? null : rowSlot(rowMark.value).left));

/** A pane let go on the row: its terminal is a tab there again (out of the panes, as "Take out of
 * the panes" does), in its place among the others. */
function toRow(key: string, x: number): void {
  rowMark.value = null;
  const now = layout.value;
  const id = now ? findLeaf(now.tree, key)?.terminal : null;
  if (!now || id === null || id === undefined) return;
  const { before } = rowSlot(x);
  const ids = terminals.value.map((term) => term.id).filter((each) => each !== id);
  const row = rowTabs.value.map((term) => term.id).filter((each) => each !== id);
  let at = before !== null ? ids.indexOf(before) : row.length ? ids.indexOf(row[row.length - 1]) + 1 : ids.length;
  if (at < 0) at = ids.length;
  ids.splice(at, 0, id);
  terminalOrder.value = { ...terminalOrder.value, [props.project.path]: ids };
  takeOut(key);
}

/** A tab dragged off the row onto the terminals: one at a time, it splits the one shown there;
 * with panes (the row holds the waiting tabs), it goes beside a pane or into it. */
const tabElsewhere = {
  over(id: number, x: number, y: number): boolean {
    if (!overStage(x, y)) {
      incoming.value = null;
      return false;
    }
    const term = terminals.value.find((each) => each.id === id);
    incoming.value = { kind: "tab", id, name: names.value.get(id) ?? term?.name ?? "", agent: term && term.kind !== "shell" ? (term.kind === "chat" ? chatAgent(term) : term.kind) : null, terminal: id, chat: term?.kind === "chat", x, y };
    return true;
  },
  drop(id: number): boolean {
    const at = landing.value;
    incoming.value = null;
    const place = at ? placeOf(at) : null;
    if (!place) return false;
    asked = id;
    placeDropped(id, place);
    chooseTab(props.project.path, { kind: "terminal", id });
    return true;
  },
  leave(): void {
    incoming.value = null;
  },
};

/** The tab row's empty part (between and after the tabs), not a tab, the picker or a button; the
 * card's handle and the head (the project's name over the column, which is no button) are part of
 * it. */
function emptyPart(event: MouseEvent): boolean {
  const target = event.target as HTMLElement;
  return target === event.currentTarget || target === tablist.value || target === head.value || target.classList.contains("grow") || target.classList.contains("head-name") || !!target.closest(".mover");
}

/* ---------- the panel's stand: the row's buttons and menu, the card moved and resized ---------- */

const STANDS: { id: PanelStand; icon: "panel-dock" | "panel-float" | "panel-window"; label: "terminal.standDock" | "terminal.standFloat" | "terminal.standWindow" }[] = [
  { id: "dock", icon: "panel-dock", label: "terminal.standDock" },
  { id: "float", icon: "panel-float", label: "terminal.standFloat" },
  { id: "window", icon: "panel-window", label: "terminal.standWindow" },
];

/** The panel to another stand (the row's buttons, its menu): a card comes up open. */
function standTo(stand: PanelStand): void {
  if (stand === props.stand) return;
  if (stand === "float") collapsed.value = false;
  standPanel(stand);
}

const { popup } = useNativeMenu();

/** A narrow row's one stand button: the three stands, as a menu under it. */
function standsMenu(event: MouseEvent): void {
  const box = (event.currentTarget as HTMLElement).getBoundingClientRect();
  void popup(
    { clientX: box.left, clientY: box.bottom + 4 },
    STANDS.map((each) => ({ text: t(each.label), checked: props.stand === each.id, action: () => standTo(each.id) })),
  );
}

const standIcon = computed(() => STANDS.find((each) => each.id === props.stand)?.icon ?? "panel-dock");

/** A right click on the row's empty part: the stands, folding, and the card's place put back. */
function rowMenu(event: MouseEvent): void {
  if (!emptyPart(event)) return;
  event.preventDefault();
  const entries: MenuEntry[] = STANDS.map((each) => ({ text: t(each.label), checked: props.stand === each.id, action: () => standTo(each.id) }));
  if (!windowed.value) entries.push("separator", { text: t(floating.value ? "terminal.minimize" : collapsed.value ? "common.expand" : "common.collapse"), action: toggleCollapsed });
  if (floating.value) entries.push({ text: t("terminal.cardReset"), action: resetCard });
  void popup(event, entries);
}

/** The card back to its default place and size, in the page's bottom right corner. */
function resetCard(): void {
  cardRect.value = null;
  keepCard();
}

/** A drag of the row's empty part or of the card's handle, under way, until it has gone far enough
 * to be one (`moving`). Along the bottom, the row pulled up lifts the panel off as a card. */
type Move = { id: number; x: number; y: number; left: number; top: number; moving: boolean; grab: { x: number; y: number }; before: typeof cardRect.value };
let move: Move | null = null;
/** The card follows the pointer (or its edge does), its height not sliding meanwhile. */
const moving = ref(false);
/** Where the card let go now would go: along the bottom (the band shows), or into a window of its
 * own (the pointer is out of Pitwall's window). */
const dropTo = ref<"dock" | "window" | null>(null);
/** The page's room on the screen while the card moves: the band is drawn there. */
const areaBox = ref<DOMRect | null>(null);
/** A drag just ended: the click that ends it is no click. */
let justMoved = false;

/** How far a press goes before it moves the card, and how far up the docked row is pulled to lift it. */
const MOVE_AFTER = 4;
const LIFT_AFTER = 40;
/** A card let go in this band along the page's bottom goes along the bottom again. */
const DOCK_BAND = 56;

function startMove(event: PointerEvent): void {
  if (event.button !== 0 || windowed.value || !emptyPart(event)) return;
  const row = tabsRow.value;
  if (!row) return;
  const at = row.getBoundingClientRect();
  const box = cardBox.value;
  move = { id: event.pointerId, x: event.clientX, y: event.clientY, left: box.left, top: box.top, moving: false, grab: { x: event.clientX - at.left, y: event.clientY - at.top }, before: cardRect.value };
  row.setPointerCapture(event.pointerId);
  // No text is selected on the way (a chat's would be).
  event.preventDefault();
  holding(true);
  measureGrab();
}

/** The row pulled up off the bottom: the panel becomes a card under the pointer, held where it was
 * taken, and the drag goes on moving it. */
function lift(event: PointerEvent, held: Move): void {
  const parent = panel.value?.parentElement?.getBoundingClientRect();
  if (!parent) return;
  const along = panel.value?.getBoundingClientRect();
  const { h } = area.value;
  // No wider or taller than the page holds it whole (`fitCard`).
  const { start, end } = cardOpenRoom();
  const width = clamp(cardRect.value?.width ?? CARD_DEFAULT.width, CARD_LEAST.width, end - start);
  const tall = clamp(cardRect.value?.height ?? CARD_DEFAULT.height, cardLeast().h, h - 2 * SNAP_INSET);
  // Where the card would be with its row under the pointer, where it may stand (`cardRoom`).
  const left = event.clientX - parent.left - Math.min(held.grab.x, width - 60);
  const top = event.clientY - parent.top - held.grab.y - 6;
  const room = cardRoom(width);
  setCard({ left: clamp(left, ...room.left), top: clamp(top, ...room.top), width, height: tall });
  collapsed.value = false;
  standPanel("float");
  Object.assign(held, { x: event.clientX, y: event.clientY, left, top });
  if (along && settled.value && !stillMotion()) liftGlide(along);
}

/** Where the card's start (`at`) goes when it, or its end, is near enough to one of the lines:
 * `starts` for its start, `end` for its end. */
function snapTo(at: number, size: number, starts: number[], end: number): number | null {
  const start = starts.find((line) => Math.abs(at - line) <= SNAP);
  if (start !== undefined) return start;
  if (Math.abs(end - (at + size)) <= SNAP) return end - size;
  return null;
}

/** The lines a card's left edge goes onto: 12 px in from the page's left and, with a sidebar
 * beside it, from the window's left. */
function leftLines(): number[] {
  const { side } = area.value;
  return side > 0 ? [SNAP_INSET, SNAP_INSET - side] : [SNAP_INSET];
}

function onMove(event: PointerEvent): void {
  const held = move;
  if (!held || event.pointerId !== held.id) return;
  const dx = event.clientX - held.x;
  const dy = event.clientY - held.y;
  if (!held.moving) {
    if (docked.value) {
      if (dy > -LIFT_AFTER) return;
      lift(event, held);
    } else if (Math.hypot(dx, dy) < MOVE_AFTER) return;
    held.moving = true;
    moving.value = true;
    movingCard(true);
    areaBox.value = panel.value?.parentElement?.getBoundingClientRect() ?? null;
    window.addEventListener("keydown", onMoveKey, true);
    return;
  }
  const { w, h } = area.value;
  const box = cardBox.value;
  const may = cardRoom(box.width);
  let left = clamp(held.left + dx, ...may.left);
  let top = clamp(held.top + dy, ...may.top);
  const sx = snapTo(left, box.width, leftLines(), w - SNAP_INSET);
  const sy = snapTo(top, box.height, [SNAP_INSET], h - SNAP_INSET);
  if (sx !== null) left = sx;
  if (sy !== null) top = sy;
  setCard({ left, top, width: box.width, height: box.height });
  const room = areaBox.value;
  const out = event.clientX < 0 || event.clientY < 0 || event.clientX >= window.innerWidth || event.clientY >= window.innerHeight;
  dropTo.value = out ? "window" : room && event.clientY >= room.bottom - DOCK_BAND ? "dock" : null;
}

function endMove(event: PointerEvent): void {
  const held = move;
  if (!held || event.pointerId !== held.id) return;
  const to = event.type === "pointercancel" ? null : dropTo.value;
  stopMove();
  if (!held.moving) return;
  justMoved = true;
  window.setTimeout(() => (justMoved = false), 0);
  // Let go along the bottom or out of the window: the card keeps the place it had before.
  if (to) {
    cardRect.value = held.before;
    keepCard();
    standPanel(to, to === "window" ? [Math.round(event.screenX), Math.round(event.screenY)] : null);
    return;
  }
  keepCard();
  if (active.value && !panesOn.value) fitView(active.value.id);
}

function stopMove(): void {
  move = null;
  moving.value = false;
  dropTo.value = null;
  holding(false);
  movingCard(false);
  window.removeEventListener("keydown", onMoveKey, true);
}

/** Esc while the card moves: it goes back where it was, and stays a card. */
function onMoveKey(event: KeyboardEvent): void {
  if (event.key !== "Escape" || !move) return;
  event.preventDefault();
  event.stopPropagation();
  const held = move;
  if (tabsRow.value?.hasPointerCapture(held.id)) tabsRow.value.releasePointerCapture(held.id);
  stopMove();
  cardRect.value = held.before;
}

/** The card's edges and corners resize it, each edge snapping to its line as the card's do. */
type Edge = "n" | "s" | "e" | "w" | "ne" | "nw" | "se" | "sw";
const EDGES: Edge[] = ["n", "s", "e", "w", "ne", "nw", "se", "sw"];
let sizing: { id: number; edge: Edge; x: number; y: number; box: { left: number; top: number; width: number; height: number } } | null = null;

function startResize(event: PointerEvent, side: Edge): void {
  if (event.button !== 0) return;
  sizing = { id: event.pointerId, edge: side, x: event.clientX, y: event.clientY, box: { ...cardBox.value } };
  moving.value = true;
  (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
  event.preventDefault();
  holding(true);
}

function onResize(event: PointerEvent): void {
  const held = sizing;
  if (!held || event.pointerId !== held.id) return;
  const { w, h, side } = area.value;
  const least = cardLeast();
  let { left, top, width, height: tall } = held.box;
  const dx = event.clientX - held.x;
  const dy = event.clientY - held.y;
  if (held.edge.includes("e")) {
    width = clamp(width + dx, least.w, w + side);
    if (Math.abs(w - SNAP_INSET - (left + width)) <= SNAP && w - SNAP_INSET - left >= least.w) width = w - SNAP_INSET - left;
  }
  if (held.edge.includes("w")) {
    const right = left + width;
    left = clamp(left + dx, right - (w + side), right - least.w);
    const line = leftLines().find((each) => Math.abs(left - each) <= SNAP && right - each >= least.w);
    if (line !== undefined) left = line;
    width = right - left;
  }
  if (held.edge.includes("s")) {
    tall = clamp(tall + dy, least.h, h);
    if (Math.abs(h - SNAP_INSET - (top + tall)) <= SNAP && h - SNAP_INSET - top >= least.h) tall = h - SNAP_INSET - top;
  }
  if (held.edge.includes("n")) {
    const bottom = top + tall;
    top = clamp(top + dy, 0, bottom - least.h);
    if (Math.abs(top - SNAP_INSET) <= SNAP && bottom - SNAP_INSET >= least.h) top = SNAP_INSET;
    tall = bottom - top;
  }
  setCard({ left, top, width, height: tall });
}

function endResize(event: PointerEvent): void {
  if (!sizing || event.pointerId !== sizing.id) return;
  sizing = null;
  moving.value = false;
  holding(false);
  keepCard();
  if (active.value && !panesOn.value) fitView(active.value.id);
}

/** Where the band is drawn: along the bottom of the page's room, on the screen. */
const bandStyle = computed(() => {
  const room = areaBox.value;
  return room ? { left: `${room.left}px`, top: `${room.bottom - DOCK_BAND}px`, width: `${room.width}px`, height: `${DOCK_BAND}px` } : {};
});

/* ---------- a narrow row ---------- */

/** The row's width, as last measured. */
const rowWidth = ref(0);
/** A card or a window narrower than the bottom's row (the card as it first comes too): "Layout" and
 * "History" are their marks alone, so the tabs keep their names. Along the bottom only once the row
 * is narrow (`compact`). */
const snug = computed(() => compact.value || (rowWidth.value > 0 && props.stand !== "dock" && rowWidth.value < 960));
/** A narrow row (a small card, a narrow window): what `snug` gives, and the three stands are one
 * button. Beside the project column its head, as wide as the column, never gives way: what is left
 * after it counts there. */
const compact = computed(() => rowWidth.value > 0 && (lead.value ? rowWidth.value - edge.value - leadRoom.value < 560 : rowWidth.value < 700));
/** The click that brought the folded panel up, until the next one begins. */
let unfoldedBy = false;

/**
 * The tab row's empty part, and the handle: a click on a collapsed panel brings it up at once (the
 * user's word: no need to find the button), or a double click while Settings › Terminal says so
 * (`unfold`). A double click on the row's empty part does what Settings › Terminal picked
 * (`doubleClick`, nothing by default), and one on the handle takes the panel up to the page's top
 * and back (the user's word), only on a panel open all the way: folded or still coming up, a double
 * click is no more than the click that opens it (the user's word). A tab's own double click renames
 * it, and the project's picker and the buttons keep theirs.
 */
function onRowClick(event: MouseEvent): void {
  // A double click begins with a click: one that brought the panel up is all its double click does,
  // however slow its second press (`unfoldedBy`).
  if (event.detail <= 1) unfoldedBy = false;
  if (justMoved) return;
  const empty = emptyPart(event);
  const grip = (event.currentTarget as HTMLElement).classList.contains("grip");
  const unfoldsOnDouble = terminalSettings.value.unfold === "double";
  if (event.detail >= 2) {
    if (animating.value || unfoldedBy) return;
    if (collapsed.value) {
      if (unfoldsOnDouble && event.detail === 2 && (empty || grip)) toggleCollapsed();
      return;
    }
    if (event.detail !== 2) return;
    if (grip) {
      resizer.fill();
      slide();
    } else if (empty) onRowDouble();
    return;
  }
  if (!collapsed.value || !(empty || grip) || unfoldsOnDouble) return;
  unfoldedBy = true;
  toggleCollapsed();
}

/** A double click on the open panel's row, as Settings › Terminal says: nothing while the agent its
 * choice needs is off. */
function onRowDouble(): void {
  const choice = terminalSettings.value.doubleClick;
  const agent = doubleClickAgent(choice);
  if (agent && !agentOn(agent)) return;
  if (isAgent(choice)) void openAgentTab(choice);
  else if (choice === "tab") void openTerminal();
  else if (choice === "newClaude") void openTerminal(true);
  else if (choice === "chat") void openChat();
  else if (choice === "fill") growPanel();
  else if (choice === "stand") standTo(props.stand === "dock" ? "float" : props.stand === "float" ? "dock" : (snapshot.value?.settings.terminalPlace?.back ?? "dock"));
}

/** The panel grown and back, as the handle's double click does along the bottom; the card to the
 * page's whole room, a margin in, and back; a window has the system's own zoom. */
function growPanel(): void {
  if (windowed.value) return;
  if (!floating.value) {
    resizer.fill();
    slide();
    return;
  }
  const { w, h } = area.value;
  const full = { left: SNAP_INSET, top: SNAP_INSET, width: Math.max(cardLeast().w, w - 2 * SNAP_INSET), height: Math.max(cardLeast().h, h - 2 * SNAP_INSET) };
  const box = cardBox.value;
  const kept = cardRect.value;
  // Grown by the last double click (the window resized since, too), or found at the page's size
  // with nothing to go back to (Pitwall started again): back to where it was, else its default.
  const ours = kept !== null && kept === cardGrown.to;
  const grown = ours || (Math.abs(box.left - full.left) <= 1 && Math.abs(box.top - full.top) <= 1 && Math.abs(box.width - full.width) <= 1 && Math.abs(box.height - full.height) <= 1);
  const from = panel.value?.getBoundingClientRect();
  if (grown) {
    cardRect.value = ours ? cardGrown.from : null;
    cardGrown.to = null;
  } else {
    cardGrown.from = kept;
    setCard(full);
    cardGrown.to = cardRect.value;
  }
  keepCard();
  // Animated, not there at once (the user's word, 2026-11-14: "animasyonlu olacak"): it comes in at
  // its new box as the line of its old one arrives (`swapTo`).
  if (from && !collapsed.value && !stillMotion()) swapTo(from, "8 8 8 8");
  else if (active.value && !panesOn.value) void nextTick(() => active.value && fitView(active.value.id));
}


/** A tab asked for by a click, Return or Space: shown, and a collapsed panel comes up with it. The
 * tab already shown takes the keyboard here, the watch on the shown tab not running for it: left
 * on the tab's label, a Backspace would close the tab. */
function open(id: number): void {
  // With panes, a tab waiting in the row comes into an empty pane, else into the pane with the
  // keyboard.
  const now = layout.value;
  if (now) {
    const pane = leafOf(now.tree, id);
    if (pane) focusPane(pane.key, true);
    else bring(id, emptyPane(now.tree, now.focus)?.key ?? now.focus);
    if (collapsed.value) toggleCollapsed();
    seeFinished(id);
    return;
  }
  const shown = active.value?.id === id;
  show(id);
  if (collapsed.value) toggleCollapsed();
  seeFinished(id);
  if (shown) focusView(id);
}

function close(id: number): void {
  void api.closeTerminal(id);
}

/** A tab closed with ⌘W: once it is gone, the one shown in its place takes the keyboard (the
 * watch on the shown tab gives it); with none left, the empty terminal's "New tab" does, so the
 * next ⌘W still finds the panel. */
let closing: number | null = null;

/**
 * ⌘W with the panel in front (WindowApp: `closeFront`): the send window goes, what is typed kept;
 * the output shown gives its place back, as its tab picked again does; else the terminal shown
 * closes; with no terminal left, the panel folds.
 */
function closeShown(): void {
  if (sending.value.on) return closeSend();
  if (showsOutput.value) return closeOutput();
  // An empty pane goes.
  const now = layout.value;
  const pane = now ? findLeaf(now.tree, now.focus) : undefined;
  if (pane && pane.terminal === null) return takeOut(pane.key);
  const id = active.value?.id;
  if (id === undefined) return windowed.value ? emit("empty") : foldPanel();
  // A pinned tab stays: the panel folds instead, and in a window of its own nothing closes.
  if (active.value?.pinned) return windowed.value ? undefined : foldPanel();
  closing = id;
  close(id);
}

function rename(name: string): void {
  if (renaming.value) void api.renameTerminal(renaming.value.id, name);
}

/** Saved or not, the keyboard goes back to the terminal. */
function endRename(): void {
  const id = renaming.value?.id;
  renaming.value = null;
  if (id !== undefined) focusView(id);
}

/* ---------- pinned tabs, and the tab's menu ---------- */

/** A tab pinned, or its pin taken off: either way it takes the place between the pinned tabs and
 * the others, last of the pinned or first of the others. */
function pin(id: number, pinned: boolean): void {
  const ids = terminals.value.map((term) => term.id).filter((each) => each !== id);
  ids.splice(terminals.value.filter((term) => term.pinned && term.id !== id).length, 0, id);
  terminalOrder.value = { ...terminalOrder.value, [props.project.path]: ids };
  void api.pinTerminal(id, pinned);
}

/** The agent's session in a tab: a chat's own, else one the sessions' list runs in it (its own
 * terminal, which an agent started in a shell tab has too): one still open before one that ended,
 * the tab's own agent's before another's, the latest. */
function tabSession(term: TerminalView): { agent: Agent; id: string } | null {
  if (term.kind === "chat") {
    const agent = chatAgent(term);
    const model = peekChat(term.id);
    // A new Codex chat's id is Codex's to give (its thread's): until the thread answers, the view
    // holds the one Pitwall made for the tab, which no Codex session has. The chat's own frames
    // name the thread once there is one.
    const id = partOf(agent).chatIdTold ? (model ? model.session : term.chat?.state === "starting" ? null : (term.chat?.session ?? null)) : (model?.session ?? term.chat?.session ?? null);
    return id ? { agent, id } : null;
  }
  const rank = (row: SessionRow): number[] => [row.phase === "ended" ? 0 : 1, row.agent === term.kind ? 1 : 0, row.since ?? 0];
  const better = (a: SessionRow, b: SessionRow): boolean => {
    const [x, y] = [rank(a), rank(b)];
    const at = x.findIndex((each, i) => each !== y[i]);
    return at >= 0 && x[at] > y[at];
  };
  const best = (sessions.value?.sessions ?? [])
    .filter((row) => row.origin.kind === "pitwall" && row.origin.terminal === term.id)
    .reduce<SessionRow | null>((kept, row) => (!kept || better(row, kept) ? row : kept), null);
  return best ? { agent: best.agent, id: best.id } : null;
}

/* ---------- a session moved to another account ---------- */

/** Why the last move of a tab's session to another account didn't go: under the terminals until
 * it is closed, the next move or the panel turning to another project. */
const moveError = ref<string | null>(null);
/** Why the last new tab didn't open (an agent turned off, a folder that is gone), the same way. */
const openError = ref<string | null>(null);
watch(
  () => props.project.path,
  () => (moveError.value = openError.value = null),
);

/** The tab's menu's "Account ›" row (lib/accountMove): the account it runs with beside it, greyed
 * while Claude works; its list each of Claude's accounts. */
function accountRow(term: TerminalView): ContextEntry[] {
  const choice = moveChoice(term);
  if (!choice) return [];
  const sub: ContextSubEntry[] = [
    { kind: "head", key: "head", label: choice.head },
    ...choice.targets.map(
      (target): ContextSubEntry => ({
        kind: "item",
        key: `account-${target.id}`,
        label: target.label,
        checked: target.checked,
        note: target.why ?? undefined,
        meta: target.share ?? undefined,
        enabled: target.enabled,
        run: () => {
          if (!target.checked) void moveAccount(term, target.id);
        },
      }),
    ),
  ];
  const note = choice.busy ? t("terminal.move.busy") : (choice.current ?? undefined);
  return [{ kind: "item", key: "account", label: t("terminal.account"), icon: "user", note, enabled: !choice.busy, sub, run: () => undefined }];
}

/** Tab `term`'s session goes on with `account`: a chat in its place, a terminal by the new tab
 * that takes its place, which then shows. */
async function moveAccount(term: TerminalView, account: string): Promise<void> {
  moveError.value = null;
  // Asked before the old tab goes: its closing may show another meanwhile.
  const shown = active.value?.id === term.id;
  try {
    const moved = await api.tabMoveAccount(term.id, account);
    if (moved && moved.id !== term.id && shown) show(moved.id);
  } catch (error) {
    moveError.value = String(error);
  }
}

/** The same, from a pane's head. */
function moveAccountOf(id: number, account: string): void {
  const term = terminals.value.find((each) => each.id === id);
  if (term) void moveAccount(term, account);
}

const tabMenuView = ref<InstanceType<typeof ContextMenu> | null>(null);

/** A tab's right click, Pitwall's own menu: rename it, pin it, copy its agent's session id, close
 * it or the others. What closes many leaves the pinned tabs; an agent at work in one closes as ⌘W
 * closes it, without a question. Left and right are the row's. The session's row shows in an
 * agent's tab and a chat's, greyed while there is none yet, and in a shell tab once an agent ran
 * in it. */
function tabMenu(event: MouseEvent, term: TerminalView): void {
  const row = rowTabs.value;
  const at = row.findIndex((each) => each.id === term.id);
  const loose = (list: TerminalView[]): TerminalView[] => list.filter((each) => !each.pinned && each.id !== term.id);
  const others = loose(terminals.value);
  const right = loose(row.slice(at + 1));
  const left = at > 0 ? loose(row.slice(0, at)) : [];
  const all = terminals.value.filter((each) => !each.pinned);
  const closeAll = (list: TerminalView[]) => () => list.forEach((each) => close(each.id));
  const session = tabSession(term);
  const copy: ContextEntry[] =
    session || term.kind !== "shell"
      ? [
          { kind: "sep", key: "s0" },
          {
            kind: "item",
            key: "session",
            label: t("terminal.copySessionId"),
            agent: session?.agent ?? (term.kind === "chat" ? chatAgent(term) : (term.kind as Agent)),
            meta: session?.id.slice(0, 8),
            enabled: !!session,
            run: () => {
              if (session) void api.copyText(session.id);
            },
          },
        ]
      : [];
  // A menu opened from the keyboard (its key, ⇧F10) has no point: it opens under the tab.
  const box = (event.currentTarget as HTMLElement | null)?.getBoundingClientRect();
  const point = event.clientX || event.clientY || !box ? event : { clientX: box.left, clientY: box.bottom + 4 };
  tabMenuView.value?.show(point, [
    { kind: "item", key: "rename", label: t("terminal.renameMenu"), icon: "pencil", keys: "F2", run: () => (renaming.value = { id: term.id, name: term.name }) },
    { kind: "item", key: "pin", label: t(term.pinned ? "terminal.unpin" : "terminal.pin"), icon: "pin", run: () => pin(term.id, !term.pinned) },
    ...accountRow(term),
    ...copy,
    { kind: "sep", key: "s1" },
    { kind: "item", key: "close", label: t("common.close"), icon: "close", keys: keys(PANE_ACCELERATORS.close), run: () => close(term.id) },
    { kind: "item", key: "others", label: t("terminal.closeOthers"), enabled: others.length > 0, run: closeAll(others) },
    { kind: "item", key: "right", label: t("terminal.closeRight"), enabled: right.length > 0, run: closeAll(right) },
    { kind: "item", key: "left", label: t("terminal.closeLeft"), enabled: left.length > 0, run: closeAll(left) },
    { kind: "item", key: "all", label: t("terminal.closeAll"), enabled: all.length > 0, run: closeAll(all) },
  ]);
}

/* ---------- the tabs last looked at (⌃⇥, MruSwitcher) ---------- */

/** A tab counts as looked at once it has been on screen this long. */
const LOOK_MS = 1_000;
/** The terminal on screen, the panel open: the tab shown, with panes the focused pane's. */
const looked = computed(() => (!visible.value || collapsed.value || showsOutput.value ? null : (active.value?.id ?? null)));
let lookTimer: ReturnType<typeof setTimeout> | undefined;
/** The one on screen a second and more: looked at until it goes. */
let looking: number | null = null;

function lookAway(): void {
  clearTimeout(lookTimer);
  if (looking !== null) lookedUntil(looking);
  looking = null;
}

watch(
  looked,
  (id) => {
    lookAway();
    if (id === null) return;
    lookTimer = setTimeout(() => {
      looking = id;
      lookedAt(id);
    }, LOOK_MS);
  },
  { immediate: true },
);

/** Picked from ⌃⇥'s list: the tab left was looked at last, the one picked comes up with its
 * project, open, the keyboard in it (as a session brought up does). */
function pickRecent(path: string, id: number): void {
  if (active.value) lookedAt(active.value.id);
  lookedAt(id);
  revealTab(path, id);
  // The tab shown already, out of sight: it comes into sight all the same.
  if (path === props.project.path) void nextTick(() => showTab(id));
}

const tablist = ref<HTMLElement | null>(null);

/** Tabs dragged into another order keep it, per project, for as long as Pitwall runs. */
const tabDrag = useTabReorder(
  tablist,
  (ids) => {
    // With panes the row holds only the waiting tabs: they take their new order in the places
    // they had among all of them.
    const moved = new Set(ids);
    let next = 0;
    const order = terminals.value.map((term) => (moved.has(term.id) ? ids[next++] : term.id));
    terminalOrder.value = { ...terminalOrder.value, [props.project.path]: order };
  },
  tabElsewhere,
  tabDragEnded,
);

/** More tabs than the row holds, narrowed to their floors: the row scrolls sideways, fading out
 * where tabs are out of sight (lib/tabScroll). A drag stops the row where it stands. */
const tabScroll = useTabScroll(tablist, () => tabDrag.dragging.value !== null);
watch(
  () => tabDrag.dragging.value,
  (id) => {
    if (id !== null) tabScroll.stop();
  },
);

/* ---------- a tab's tooltip ---------- */

/** A tab's tooltip, Pitwall's own (the system's `title` is slow and small): above the row, below it
 * where the window has no room above. */
const tabTip = useHoverTip<number>();

/** The tab under the pointer: its name and, pinned (its name isn't on it), what its agent is doing;
 * then its account, an administrator's and how to rename it. */
const tabTipShown = computed(() => {
  const at = tabTip.shown.value;
  const term = at ? terminals.value.find((each) => each.id === at.key) : undefined;
  if (!at || !term) return null;
  const state = term.pinned ? [t("terminal.pinnedTip"), live.value.get(term.id)?.text].filter(Boolean).join(" · ") : "";
  return { anchor: at.anchor, title: names.value.get(term.id) ?? term.name, lines: [state, ...terminalTip(term).split("\n")].filter(Boolean) };
});

/** The pointer onto a tab, or back onto it from its close button (whose own tooltip is the
 * system's, "Close"). */
function tabTipEnter(event: PointerEvent, id: number): void {
  // The tab's menu stands over the row: no tooltip comes up beside it.
  if (tabMenuView.value?.open) return;
  const tab = (event.currentTarget as Element).closest(".tab");
  if (tab && tabDrag.dragging.value === null && event.pointerType !== "touch") tabTip.enter(tab, id);
}

/** The keyboard on a tab (←/→): its tooltip too, as the pointer's. */
function tabTipFocus(event: FocusEvent, id: number): void {
  const label = event.currentTarget as HTMLElement;
  const tab = label.closest(".tab");
  if (tab && label.matches(":focus-visible")) tabTip.showAt(tab, id);
}

/** A tab's drag is over, taken off the row or not: the keyboard goes to the terminal shown, as
 * after a click on a tab, the panel open. Never to the tab itself (a press on one leaves the
 * keyboard where it is): left on its label, a Backspace would close that tab. */
function tabDragEnded(): void {
  if (!collapsed.value) backToTerminal();
}

/** A click on a tab opens it; not the one that ends its drag: a drag only moves a tab. */
function clickTab(id: number): void {
  if (!tabDrag.justDragged()) open(id);
}

/* A tab opens by growing to its width and closes by shrinking away, the gap beside it too; the
   tabs and the buttons after it follow it frame by frame. Not as the panel comes, nor for a
   project's tabs when another project is picked: those are there at once. */
const TAB_IN_MS = 260;
const TAB_OUT_MS = 200;
/** Even at both ends: a tab is seen growing from nothing, not appearing nearly whole. */
const EASE = "cubic-bezier(0.4, 0, 0.2, 1)";

function animateTab(tab: HTMLElement, opening: boolean, done: () => void): void {
  if (!settled.value || window.matchMedia("(prefers-reduced-motion: reduce)").matches) return done();
  const style = getComputedStyle(tab);
  const row = tab.parentElement;
  const gap = row && row.children.length > 1 ? parseFloat(getComputedStyle(row).columnGap) || 0 : 0;
  const full = { width: `${tab.getBoundingClientRect().width}px`, minWidth: "0px", paddingLeft: style.paddingLeft, paddingRight: style.paddingRight, marginRight: "0px", opacity: 1 };
  const none = { width: "0px", minWidth: "0px", paddingLeft: "0px", paddingRight: "0px", marginRight: `${-gap}px`, opacity: 0 };
  // The row's room for one tab at least would show at once: it waits for its first tab.
  if (opening && row?.children.length === 1) row.style.minWidth = "0px";
  tab.style.overflow = "hidden";
  if (!opening) tab.style.pointerEvents = "none";
  const motion = tab.animate(opening ? [none, full] : [full, none], { duration: opening ? TAB_IN_MS : TAB_OUT_MS, easing: EASE, fill: opening ? "none" : "forwards" });
  const end = (): void => {
    tab.style.overflow = "";
    if (row) row.style.minWidth = "";
    done();
  };
  motion.onfinish = end;
  motion.oncancel = end;
}

function tabEnter(el: Element, done: () => void): void {
  animateTab(el as HTMLElement, true, done);
}

function tabLeave(el: Element, done: () => void): void {
  animateTab(el as HTMLElement, false, done);
}
/** An arrow key picked the tab: the keyboard stays on the tabs instead of going to the shell. */
let stayOnTabs = false;
/** A tab closed from the keyboard: once it is gone, the focus goes to the tab shown next. */
let refocus: number | null = null;

/** The keyboard on a tab, which comes into sight as the row glides to it (not the browser's jump to
 * its edge, under the fade). */
function focusTab(id: number | undefined): void {
  if (id === undefined) return;
  const label = tablist.value?.querySelector<HTMLElement>(`[data-tab="${id}"]`);
  label?.focus({ preventScroll: true });
  if (label) tabScroll.reveal(label.closest<HTMLElement>(".tab"), "glide");
}

/** More tabs than the row holds even narrowed: the one shown comes whole into sight, clear of the
 * fades (lib/tabScroll); another project's tabs from their start. */
function showTab(id: number | undefined, how: Reveal = "glide"): void {
  const tab = id === undefined ? null : (tablist.value?.querySelector(`[data-tab="${id}"]`)?.closest<HTMLElement>(".tab") ?? null);
  tabScroll.reveal(tab, how);
}

/**
 * The tabs are one Tab stop: ←/→ (Home, End) pick the next tab and keep the focus on the tabs;
 * ↵ and Space go into the shown terminal; Delete closes the tab, F2 renames it.
 */
function onTabKey(event: KeyboardEvent, id: number): void {
  const list = rowTabs.value;
  const at = list.findIndex((term) => term.id === id);
  let to: number | undefined;
  switch (event.key) {
    case "ArrowRight":
      to = list[(at + 1) % list.length]?.id;
      break;
    case "ArrowLeft":
      to = list[(at - 1 + list.length) % list.length]?.id;
      break;
    case "Home":
      to = list[0]?.id;
      break;
    case "End":
      to = list[list.length - 1]?.id;
      break;
    case "Enter":
    case " ":
      event.preventDefault();
      open(id);
      focusView(id);
      return;
    case "Delete":
    case "Backspace":
      event.preventDefault();
      // A pinned tab closes from its menu alone.
      if (list[at]?.pinned) return;
      refocus = id;
      stayOnTabs = true;
      close(id);
      return;
    case "F2": {
      event.preventDefault();
      const term = list[at];
      if (term) renaming.value = { id: term.id, name: term.name };
      return;
    }
    default:
      return;
  }
  event.preventDefault();
  if (to === undefined) return;
  // With panes, the arrows only move between the waiting tabs: ↵ brings one in.
  if (panesOn.value) return focusTab(to);
  if (to !== active.value?.id) stayOnTabs = true;
  show(to);
  seeFinished(to);
  focusTab(to);
}

/** The project the shown terminal was last worked out for. */
let shownPath = "";

/** The keyboard is in a text box that isn't one of the panel's terminals. */
function typingElsewhere(): boolean {
  const at = document.activeElement;
  if (!at?.matches("input, textarea, select, [contenteditable='true']")) return false;
  return !(at.classList.contains("xterm-helper-textarea") && panel.value?.contains(at));
}

// The shown terminal goes into the viewport; the others keep running out of sight. It takes the
// keyboard, unless the arrows on the tabs are picking it, or the panel is collapsed: a terminal
// out of sight leaves the keyboard where it is.
watch(
  () => active.value?.id,
  async (id, was) => {
    const onTabs = stayOnTabs;
    stayOnTabs = false;
    const wanted = id !== undefined && asked === id;
    asked = null;
    const path = props.project.path;
    const moved = path !== shownPath;
    shownPath = path;
    const arrived = moved && panelFocus.value === path;
    if (moved) panelFocus.value = null;
    const followed = id !== undefined && followedTab.value === id;
    followedTab.value = null;
    await nextTick();
    // Another project's, or the tab a page follows to: without the keyboard, unless asked for (a
    // project picked in the list). One shown in the place of a tab that closed takes it, but not
    // from what is being typed in elsewhere: a tab closes by itself too.
    const closed = was !== undefined && !terminals.value.some((term) => term.id === was);
    const quiet = !wanted && (moved ? !arrived : followed || (closed && typingElsewhere()));
    showTab(id, moved ? "anew" : "glide");
    // With panes, every terminal stands in its own pane (TerminalPanes): only the keyboard moves.
    if (id !== undefined && panesOn.value) {
      if (!onTabs && !collapsed.value && !quiet) focusView(id);
    } else if (id !== undefined && viewport.value) attach(id, viewport.value, !collapsed.value && !animating.value, !onTabs && !collapsed.value && !quiet, newTabSize);
    if (onTabs) focusTab(id);
  },
  { immediate: true },
);

// A tab closed from the keyboard: the focus goes to the tab shown in its place (or, with none
// left, to "New tab").
watch(terminals, async (list) => {
  if (refocus === null || list.some((term) => term.id === refocus)) return;
  refocus = null;
  stayOnTabs = false;
  await nextTick();
  if (active.value) focusTab(active.value.id);
  else panel.value?.querySelector<HTMLElement>(".action")?.focus();
});

// ⌘T (lib/panel: `keyboardAsks`): the keyboard into the panel, opened if it was folded or
// minimised: the tab shown (with panes, the focused pane's; an output shown gives way to the
// terminal it was opened from), else the empty panel's box (the focused pane's). No tab is opened
// for it. Pressed with the keyboard in the open panel already, it folds it again, a card into its
// sidebar entry (the user's word, 2026-11-14: "toggle olsun, tekrar basışta küçültür"); the panel
// in its own window only takes it.
watch(keyboardAsks, async () => {
  const typing = panel.value?.contains(document.activeElement) ?? false;
  if (typing && !collapsed.value && !windowed.value) {
    (document.activeElement as HTMLElement | null)?.blur();
    toggleCollapsed();
    return;
  }
  if (collapsed.value) {
    toggleCollapsed();
    await new Promise((resolve) => setTimeout(resolve, COLLAPSE_MS + 60));
    // Folded again meanwhile (a press outside it): the keyboard stays where it is.
    if (collapsed.value) return;
  }
  // An output shown gives way to what it covers.
  if (showsOutput.value) closeOutput();
  await nextTick();
  focusShown();
});

// A tab closed with ⌘W (`closing`): with none left, the keyboard goes to the empty panel's box
// (with panes, the focused pane's).
watch(terminals, async (list) => {
  if (closing === null || list.some((term) => term.id === closing)) return;
  closing = null;
  await nextTick();
  if (!active.value && !collapsed.value) focusShown();
});

/** The keyboard into what the panel shows: its terminal (with panes, the focused pane's), else the
 * empty box there. */
function focusShown(): void {
  const id = active.value?.id;
  const now = layout.value;
  if (id !== undefined) focusView(id);
  else if (now) panesView.value?.focusEmpty(now.focus);
  else emptyBox.value?.focus();
}

// A Claude session in one of these terminals was brought up (`reveal-terminal`, lib/panel:
// terminalRequest): its tab, the panel open, the keyboard in the shell. A request waits a moment
// for its project and tab to arrive, then lapses.
watch(
  () => [terminalRequest.value, props.project.path, terminals.value] as const,
  async ([request, path, list]) => {
    if (!request) return;
    if (Date.now() - request.at > REQUEST_MS) {
      terminalRequest.value = null;
      return;
    }
    if (request.path !== path || !list.some((term) => term.id === request.id)) return;
    terminalRequest.value = null;
    // A session let go on the terminals a moment ago: its terminal goes where it was let go.
    const dropped = dropPlace && Date.now() - dropPlace.at < REQUEST_MS * 2 ? dropPlace.place : null;
    dropPlace = null;
    if (dropped) placeDropped(request.id, dropped);
    if (collapsed.value) toggleCollapsed();
    const shown = active.value?.id === request.id;
    show(request.id);
    // Already the shown tab: the watch on it won't run, so the keyboard goes there from here.
    if (shown) {
      await nextTick();
      focusView(request.id);
    }
  },
  { immediate: true },
);

// The chequered flag's "Open in terminal" (lib/flag: shellRequest): a new shell tab of this
// project, opened as "New tab" opens one. The list's panel only, once it is on the page (its
// size is the tab's); a request waits a moment for its project to be the one shown, then lapses.
watch(
  () => [shellRequest.value, props.project.path] as const,
  async ([request, path]) => {
    if (!request) return;
    if (Date.now() - request.at > REQUEST_MS) {
      shellRequest.value = null;
      return;
    }
    if (request.path !== path) {
      panelPath.value = request.path;
      return;
    }
    shellRequest.value = null;
    await nextTick();
    void openTerminal();
  },
  { immediate: true },
);

// A page's "Open a Claude terminal" (lib/panel: openRequest): a new tab of the project it names,
// once that is this panel's project.
watch(
  () => [openRequest.value, props.project.path] as const,
  async ([request, path]) => {
    if (!request) return;
    if (Date.now() - request.at > REQUEST_MS) {
      openRequest.value = null;
      return;
    }
    if (request.path !== path) return;
    openRequest.value = null;
    await nextTick();
    if (request.claude) openAgent(request.agent ?? "claude", request.account);
    else void openTerminal(false, null, null, null, request.account);
  },
  { immediate: true },
);

// A lane's "Yeni oturum" on the Overview (lib/panel: plusRequest): opened as "+" opens it, once the
// project it names is this panel's.
watch(
  () => [plusRequest.value, props.project.path] as const,
  ([request, path]) => {
    if (!request) return;
    if (Date.now() - request.at > REQUEST_MS) {
      plusRequest.value = null;
      return;
    }
    if (request.path !== path) return;
    plusRequest.value = null;
    void openFromMenu(path, request.what);
  },
  { immediate: true },
);

// No terminal opens on its own: a project starts with its dev server's output until you open one.

/* ---------- the keyboard in the panel ---------- */

/** The keyboard came into the panel (lib/panel: `panelTyping`). */
function onFocusIn(): void {
  panelTyping.value = true;
}

/** The keyboard left the panel, and not for another place in it. */
function onFocusOut(event: FocusEvent): void {
  const to = event.relatedTarget as Node | null;
  if (!to || !panel.value?.contains(to)) panelTyping.value = false;
}

/** The keyboard is somewhere else, though the panel never said it left (a terminal that closed
 * under it takes its focus along). */
function onFocusAnywhere(event: FocusEvent): void {
  if (panelTyping.value && !panel.value?.contains(event.target as Node)) panelTyping.value = false;
}

/* ---------- a press outside ---------- */

/**
 * A press anywhere on the page (its bar, its lists, the Overview's road), the panel open, folds
 * it to its tab row (a card into its sidebar entry) as soon as the press is over: on something a double click opens (`data-dblopen`:
 * a project in the Overview's tower and on the Today page, a session, a card's state) only once a
 * double click is out of the question (every page's rule since the user's word, 2026-10-22),
 * unless Settings › General turns it off. The sidebar, dialogs, floating
 * windows and what picks a project (`data-picks-project`: the list's rows, the Overview's tower;
 * the panel turns to it) don't. Nor does a press that asks
 * the panel for something of its own ("Show in terminal", a command's output: lib/panel
 * `panelAsks`): it stays open for that.
 */
function onPressAnywhere(event: PointerEvent): void {
  // A card folds into its sidebar entry, as a Files window does (the user's word, 2026-11-14); a
  // window of its own stays open.
  if (!(docked.value || floating.value) || collapsed.value || event.button !== 0 || snapshot.value?.settings.panelFoldOutside === false) return;
  const target = event.target instanceof Element ? event.target : null;
  if (!target?.closest(".page, .delta") || panel.value?.contains(target)) return;
  // A project picked (the list's row, the Overview's tower): the panel turns to it
  // and stays as it is (the user's word).
  if (target.closest("[data-picks-project]")) return;
  const asks = panelAsks.value;
  const wait = target.closest("[data-dblopen]") ? FOLD_AFTER_MS : 0;
  window.addEventListener(
    "pointerup",
    () =>
      window.setTimeout(() => {
        if (panelAsks.value === asks) foldPanel();
      }, wait),
    { once: true },
  );
}

/** On something a double click opens, a press folds the panel this long after it is over: a
 * double click that opens a project's terminal or a session (lib/open, `revealTab`) asks the panel
 * for it in the meantime, and the panel never bounces. */
const FOLD_AFTER_MS = 300;

/** The size a new tab gets here, measured as the open panel would hold it: the Board page gives a
 * card to Claude at it (lib/panel: `panelMeasure`). */
function newTabSize(): { cols: number; rows: number } | null {
  const room = viewport.value?.clientWidth || TAB_ROOM.width;
  // The card and the window have no handle (9) and narrower margins: 6 above the row, the edge under.
  const chrome = docked.value ? TAB_CHROME : TAB_CHROME - 9 + 6 - (20 - edge.value);
  const tall = Math.min(height.value, tallest()) - chrome;
  const host = document.createElement("div");
  host.style.cssText = `position: fixed; left: -10000px; top: 0; width: ${room}px; height: ${Math.max(tall, 40)}px; visibility: hidden`;
  document.body.appendChild(host);
  try {
    return measure(host);
  } catch {
    return null;
  } finally {
    host.remove();
  }
}

let observer: ResizeObserver | null = null;
/** How wide the panel is: room for the history beside the terminal or not. */
let panelObserver: ResizeObserver | null = null;
/** The page's room, for the card. */
let areaObserver: ResizeObserver | null = null;
/** The row's width: a narrow one gathers its outputs into one button. */
let rowObserver: ResizeObserver | null = null;
/** A row that narrows (the window, the panel) keeps the shown tab in sight too. */
let tabsObserver: ResizeObserver | null = null;
watch(tablist, (list, old) => {
  if (old) tabsObserver?.unobserve(old);
  if (list) tabsObserver?.observe(list);
});

onMounted(() => {
  observer = new ResizeObserver(() => {
    if (active.value && !collapsed.value && !animating.value && !panesOn.value) fitView(active.value.id, !sliding.value);
  });
  if (viewport.value) observer.observe(viewport.value);
  tabsObserver = new ResizeObserver(() => showTab(active.value?.id, "keep"));
  if (tablist.value) tabsObserver.observe(tablist.value);
  const measure = (): void => {
    panelWidth.value = panel.value?.clientWidth ?? 0;
    if (windowed.value) ownHeight.value = panel.value?.clientHeight ?? 0;
    // As it slides too, frame by frame: the page's room under its lists follows. A card and a
    // window take none of the page's.
    panelOver.value = docked.value ? Math.max(0, (panel.value?.offsetHeight ?? 0) - COLLAPSED_HEIGHT) : 0;
  };
  panelObserver = new ResizeObserver(measure);
  if (panel.value) panelObserver.observe(panel.value);
  measure();
  // The page's room, which the card stands in.
  const parent = panel.value?.parentElement;
  const measureArea = (): void => {
    const at = parent?.getBoundingClientRect();
    const x = (at?.left ?? 0) + (parent?.clientLeft ?? 0);
    const y = (at?.top ?? 0) + (parent?.clientTop ?? 0);
    // The sidebar is what lies between the window's left edge and the page's room.
    area.value = { w: parent?.clientWidth ?? 0, h: parent?.clientHeight ?? 0, x, y, side: Math.max(0, Math.round(x)) };
  };
  areaObserver = new ResizeObserver(measureArea);
  if (parent) areaObserver.observe(parent);
  measureArea();
  if (floating.value) fitCard();
  rowObserver = new ResizeObserver(() => {
    rowWidth.value = tabsRow.value?.clientWidth ?? 0;
    measureGrab();
  });
  if (tabsRow.value) rowObserver.observe(tabsRow.value);
  requestAnimationFrame(() => requestAnimationFrame(() => (settled.value = true)));
  panelMeasure.size = newTabSize;
  // The panes' keys are the panel's, not the shell's: splitting from one terminal at a time too.
  // A terminal outside the panel (a lap run's, in its dialog) keeps them as any other key.
  paneKeys.claim = (event) => {
    if (!(event.target instanceof Node && panel.value?.contains(event.target))) return false;
    // The send box's key too (TerminalSend).
    if (sendKey(event)) return true;
    const act = paneAction(event);
    return !!act && (panesOn.value || act === "right" || act === "down");
  };
  document.addEventListener("focusin", onFocusAnywhere);
  document.addEventListener("pointerdown", onPressAnywhere, true);
});

// Another stand: the page's room under its lists follows at once (a card takes none of it).
watch(
  () => props.stand,
  () => {
    if (!docked.value) panelOver.value = 0;
  },
);

// Wide again, the column is as it was; narrow again or collapsed, the history over the terminal
// waits for its button.
watch([narrow, collapsed], () => {
  overlayOpen.value = false;
});

onBeforeUnmount(() => {
  observer?.disconnect();
  tabsObserver?.disconnect();
  panelObserver?.disconnect();
  areaObserver?.disconnect();
  rowObserver?.disconnect();
  window.removeEventListener("keydown", onMoveKey, true);
  holding(false);
  movingCard(false);
  clearTimeout(settle);
  clearTimeout(slid);
  clearTimeout(morphTimer);
  cardAnimation?.cancel();
  cancelAnimationFrame(morphFrame);
  window.clearTimeout(copiedTimer);
  panelMeasure.size = () => null;
  paneKeys.claim = () => false;
  lookAway();
  panelTyping.value = false;
  panelOver.value = 0;
  document.removeEventListener("focusin", onFocusAnywhere);
  document.removeEventListener("pointerdown", onPressAnywhere, true);
});

defineExpose({ openTerminal, closeShown });
</script>

<template>
  <!-- data-hwhole: the panel's own surfaces (its root's: the tab row, the panes, a tab's terminal,
       chat or empty box, the columns) stand whole in the kit, with no entrance; a menu, popover,
       window or dialog it opens is a root of its own and still comes in (lib/hud/kit: wholeRoot). -->
  <section
    ref="panel"
    data-hwhole
    :class="['term-panel', 'night-glass', stand, { animated: !dragging && !moving, collapsed, leaving: dropTo === 'window', tucked }]"
    :style="{ ...panelStyle, ...morph, '--edge': `${edge}px`, '--projects-width': `${projectsShown}px` }"
    :aria-label="t('terminal.panel', { name: project.name })"
    @focusin="onFocusIn"
    @focusout="onFocusOut"
    @keydown="onPanelKey"
  >
    <div
      v-if="docked"
      class="grip"
      role="separator"
      aria-orientation="horizontal"
      :aria-label="t('terminal.resize')"
      tabindex="0"
      :aria-valuenow="Math.round(shownHeight)"
      @pointerdown="startDrag"
      @pointermove="resizer.move"
      @pointerup="resizer.end"
      @pointercancel="resizer.end"
      @keydown="resizer.nudge"
      @click="onRowClick"
    ></div>
    <div
      ref="tabsRow"
      :class="['tabs', { compact, snug }]"
      @click="onRowClick"
      @pointerdown="startMove"
      @pointermove="onMove"
      @pointerup="endMove"
      @pointercancel="endMove"
      @contextmenu="rowMenu"
    >
      <!-- The card's handle: it moves the card, as the row's empty part does. -->
      <span v-if="floating" class="mover" :title="t('terminal.move')" aria-hidden="true"><Icon name="grip" :size="12" /></span>
      <!-- The row's head: the project column's button (at the row's start as the history's is at
           its end) and the panel's project, set off from the tabs by a line. With the column beside
           the terminal the head reaches over it, with no line (the user's word), so the tabs begin
           where the terminal does. -->
      <div ref="head" :class="['head', { open: lead }]">
        <button
          type="button"
          data-h="btn" data-quiet :class="['icon', 'column-toggle', { on: columnShown }]"
          :aria-pressed="columnShown"
          :aria-label="t('terminal.projectsTitle')"
          :title="t('terminal.projectsTitle')"
          @click="toggleColumn"
        >
          <Icon name="sidebar" :size="13" />
        </button>
        <!-- The page's project, or another picked here; the column picks them in its place, and
             its name alone stays. -->
        <div v-if="!lead" class="where">
          <ProjectPicker :projects="pickerProjects" :scope="project.path" :waits="waits" label="terminal.projectLabel" :every="false" plain working @pick="pickProject" />
        </div>
        <span v-else class="head-name" :title="project.name">{{ project.name }}</span>
      </div>
      <span id="terminal-tab-keys" class="sr-only">{{ t("terminal.tabKeys", { enter: enterKey() }) }}</span>
      <!-- Each tab and its close button side by side, never one inside the other; the list holds
           tabs only, so the close button is the mouse's (the keyboard closes with Delete). One Tab
           stop: the shown tab; ←/→ move. Double-click (or F2) renames; a middle click closes; a drag
           moves it. A press leaves the keyboard where it is: Tab alone brings it to the tabs. -->
      <!-- With panes the names of the terminals in them are on the panes: the row lists the others,
           waiting to be clicked or dragged into one. -->
      <div
        ref="tablist"
        data-h="list" data-hclip :class="['tablist', { some: rowTabs.length }, tabDrag.listClass(), tabScroll.listClass()]"
        role="tablist"
        :aria-label="t('terminal.tabs')"
        @scroll="tabTip.hide(); tabScroll.onScroll()"
        @wheel="tabScroll.onWheel"
        @click="tabScroll.onClick"
      >
        <TransitionGroup :key="project.path" :css="false" @enter="tabEnter" @leave="tabLeave">
        <!-- A pinned tab: first in the row, its mark alone (its name in the tooltip), no close
             button; a middle click and Delete leave it, its menu closes it. -->
        <div
          v-for="term in rowTabs"
          :key="term.id"
          data-h="row"
          data-press
          :class="['tab', { on: active?.id === term.id, pinned: term.pinned }, tabDrag.tabClass(term.id)]"
          :style="tabDrag.tabStyle(term.id)"
          :data-tab-id="term.id"
          :data-tab-group="term.pinned ? 'pinned' : 'tabs'"
          role="none"
          @pointerenter="tabTipEnter($event, term.id)"
          @pointerleave="tabTip.leave()"
          @pointerdown="tabTip.hide(); tabDrag.down($event, term.id)"
          @click="clickTab(term.id)"
          @dblclick="renaming = { id: term.id, name: term.name }"
          @mousedown.prevent
          @mouseup.middle="!term.pinned && close(term.id)"
          @contextmenu.prevent.stop="tabTip.hide(); tabMenu($event, term)"
        >
          <div
            role="tab"
            class="tab-label"
            :data-tab="term.id"
            :tabindex="(panesOn ? rowTabs[0]?.id === term.id : active?.id === term.id) ? 0 : -1"
            :aria-selected="active?.id === term.id"
            :aria-label="term.pinned ? `${names.get(term.id) ?? term.name}, ${t('terminal.pinnedTip')}` : undefined"
            aria-keyshortcuts="Delete F2"
            aria-describedby="terminal-tab-keys"
            @keydown="onTabKey($event, term.id)"
            @focus="tabTipFocus($event, term.id)"
            @blur="tabTip.hide()"
          >
            <PhoneTabMark :tab="term.id">
              <Icon v-if="term.by" name="radio" :class="['radio-mark', term.by, { resting: term.rest }]" :size="12" />
              <!-- A chat's tab: a speech bubble in its agent's colour, Claude's orange, Codex's white. -->
              <Icon v-else-if="term.kind === 'chat'" name="chat" :class="['chat-mark', chatAgent(term), { resting: term.rest }]" :size="12" />
              <AgentMark v-else-if="term.kind !== 'shell'" :class="{ resting: term.rest }" :agent="term.kind" :size="11" />
              <Icon v-else :name="shellIcon(term.shell)" :size="11" />
            </PhoneTabMark>
            <span v-if="!term.pinned" class="tab-name">{{ names.get(term.id) ?? term.name }}</span>
            <span v-if="!term.pinned && tabAccountLabel(term)" class="tab-account">{{ tabAccountLabel(term) }}</span>
            <span v-if="term.elevated" class="admin" role="img" :aria-label="t('terminal.adminBadge')"><Icon name="shield" :size="10" /></span>
            <span v-if="term.chat?.remote" class="remote-mark" role="img" :aria-label="t('terminal.remoteBadge')" :title="t('terminal.remoteBadge')"><Icon name="phone" :size="10" /></span>
            <ClaudeDot v-if="live.has(term.id) && !term.rest" :live="live.get(term.id)" />
          </div>
          <button
            v-if="!term.pinned"
            type="button"
            class="x"
            tabindex="-1"
            aria-hidden="true"
            data-no-drag
            @click.stop="close(term.id)"
            @dblclick.stop
          >×</button>
        </div>
        </TransitionGroup>
      </div>
      <HoverTip v-if="tabTipShown" :anchor="tabTipShown.anchor" :title="tabTipShown.title" :lines="tabTipShown.lines" />
      <!-- The terminals' tabs and right after them the button that opens one; at the right end, the
           outputs' tabs, the history and collapse. -->
      <span :class="['divider', { shown: rowTabs.length }]" aria-hidden="true"></span>
      <!-- A shell tab, an agent's session, or one with a model or mode of its own: a menu under it. -->
      <button
        type="button"
        data-h="btn" data-quiet class="icon add"
        aria-haspopup="menu"
        aria-keyshortcuts="ArrowDown"
        :aria-label="addLabel"
        :title="addLabel"
        :disabled="opening"
        @click="addMenu"
        @contextmenu.prevent="addMenu"
        @keydown.down.prevent="addMenu"
      >
        <Icon name="plus" :size="13" />
      </button>
      <AddMenu
        ref="addMenuView"
        :project="project"
        :shells="shells"
        @shell="(choice) => openTerminal(false, null, null, choice)"
        @agent="(start, account) => openTerminal(true, start, null, null, account)"
        @chat="(agent) => openChat(null, null, null, null, false, agent)"
      />
      <!-- ⌃⇥: the tabs last looked at, every project's. -->
      <MruSwitcher v-if="hosting" :path="project.path" :current="active?.id ?? null" @pick="pickRecent" />
      <span class="grow"></span>
      <!-- With no panes the tab shown has no head of its own: its canvas's button is here. -->
      <CanvasButton v-if="!panesOn && !showsOutput && active" :tab="active.id" />
      <!-- The outputs, always at the right end, as one button with Pitwall's menu of them: the
           dev server's, then the commands' that ran. -->
      <OutputsMenu v-if="outputs.length" :items="outputs" :shown="showsOutput ? job : undefined" @pick="openOutput" />
      <!-- One message to several tabs: a window over the terminals, the tabs picked in its list. -->
      <button
        type="button"
        data-h="btn" data-quiet :class="['icon', 'send-toggle', { on: sending.on }]"
        :aria-pressed="sending.on"
        :aria-label="t('terminal.send.title')"
        :title="canSend || sending.on ? `${t('terminal.send.title')} (${SEND_KEY})` : t('terminal.send.single')"
        :disabled="!canSend && !sending.on"
        @click="toggleSend"
      >
        <Icon name="fan-out" :size="13" />
      </button>
      <LayoutMenu :current="presetNow" :count="layoutCount" :room="menuRoom" :fits="fitsPreset" :panes="panesOn" :compact="snug" @pick="pickLayout" @even="evenPanes" />
      <button
        type="button"
        data-h="btn" data-quiet :class="['action', 'history-toggle', { on: historyOpen }]"
        :aria-pressed="historyOpen"
        :title="t('terminal.historyTitle')"
        @click="toggleHistory"
      >
        <Icon name="clock" :size="13" /> <span class="action-text">{{ t("terminal.history") }}</span>
      </button>
      <!-- Where the panel stands: along the bottom, as a card, in a window of its own; a narrow row
           has one button for them, with a menu. -->
      <button
        v-if="compact"
        type="button"
        data-h="btn" data-quiet class="icon stand on"
        aria-haspopup="menu"
        :aria-label="t('terminal.stand')"
        :title="t('terminal.stand')"
        @click="standsMenu"
      >
        <Icon :name="standIcon" :size="13" />
      </button>
      <span v-else class="stands" role="group" :aria-label="t('terminal.stand')">
        <button
          v-for="each in STANDS"
          :key="each.id"
          type="button"
          data-h="btn" data-quiet :class="['icon', 'stand', { on: stand === each.id }]"
          :aria-pressed="stand === each.id"
          :aria-label="t(each.label)"
          :title="t(each.label)"
          @click="standTo(each.id)"
        >
          <Icon :name="each.icon" :size="13" />
        </button>
      </span>
      <button
        v-if="!windowed"
        type="button"
        data-h="btn" data-quiet :class="['icon', 'collapse', { up: collapsed, card: floating }]"
        :aria-expanded="!collapsed"
        :aria-label="t(floating ? 'terminal.minimize' : collapsed ? 'terminal.expand' : 'terminal.collapse')"
        :title="t(floating ? 'terminal.minimize' : collapsed ? 'common.expand' : 'common.collapse')"
        @click="toggleCollapsed"
      >
        <!-- The card's is a window's: minimise into the sidebar (the user's word); along the bottom,
             the arrow. -->
        <Icon v-if="floating" name="minus" :size="13" />
        <Icon v-else name="chevron" :size="13" />
      </button>
      <!-- A pane dragged over the row: where it goes in among the tabs. -->
      <span v-if="rowMarkLeft !== null" class="row-mark" :style="{ left: `${rowMarkLeft}px` }" aria-hidden="true"></span>
    </div>
    <div ref="body" class="body" :style="{ '--history-width': `${historyShown}px` }">
      <!-- The project column's room before the terminal: the panel's left margin alone while it is
           hidden; shown, it grows to the right and the terminal gives up that width as it goes. -->
      <div :class="['lead', { open: lead, resizing: columnResizing, still: !settled }]">
        <Transition name="fade">
          <TerminalProjects
            v-if="lead"
            ref="columnSide"
            :project="project"
            :projects="projects"
            :waits="waits"
            :menu-open="projectMenuView?.open"
            @pick="pickFromColumn"
            @menu="showProjectMenu"
            @missing="emit('openSettings', 'projects')"
            @leave="backToTerminal"
          />
        </Transition>
        <Transition name="fade">
          <div
            v-if="lead"
            class="width-grip column-grip"
            role="separator"
            aria-orientation="vertical"
            tabindex="0"
            :aria-label="t('terminal.projectsResize')"
            :aria-valuenow="projectsShown"
            @pointerdown="startColumnWidth"
            @pointermove="moveColumnWidth"
            @pointerup="endColumnWidth"
            @pointercancel="endColumnWidth"
            @keydown="nudgeColumnWidth"
            @dblclick="resetColumnWidth"
          ></div>
        </Transition>
      </div>
      <!-- The terminal, and over it the output shown in its place (one per output, each starting
           at its end, following); collapsed, out of the keyboard's way. With no tab, the empty
           box stands in the same pane, the terminal parked under it hidden (`vacant`). -->
      <div ref="stageEl" class="stage">
        <div v-show="!panesOn" data-h="pane" data-plain data-cut="6 6 6 6" :class="['screen', { away: showsOutput, arriving, vacant: !active }]">
          <div ref="viewport" :class="['viewport', { covered: active?.kind === 'chat' }]" @pointerdown="pressScreen"></div>
          <!-- A chat has no xterm: drawn over the viewport, which keeps its size to be measured. -->
          <ChatView v-if="active?.kind === 'chat' && !panesOn && active.id !== lent" :key="active.id" class="chat-host" :data-hfade="arriving ? '' : undefined" :view="active" @pointerdown="pressScreen" @settings="emit('openSettings')" />
          <TerminalFind v-if="active && !panesOn && active.kind !== 'chat'" :key="active.id" :id="active.id" />
          <RestStrip v-if="active?.rest && !panesOn" :view="active" />
          <Transition name="empty-go" :css="emptyGoing" @after-leave="emptyLeft">
            <div v-if="!active" class="empty" data-hfade @pointerdown="overlayOpen = false; columnOverlay = false">
              <!-- What opens and its first job, at hand where there is nothing yet. -->
              <TerminalEmpty ref="emptyBox" :project="project" :draft-key="project.path" :opening="opening" :shells="shells" :launch="(request) => launchEmpty(request)" @settings="emit('openSettings')" />
            </div>
          </Transition>
        </div>
        <TerminalPanes
          v-if="layout"
          ref="panesView"
          :class="{ away: showsOutput }"
          :incoming="paneLanding"
          :incoming-moves="incoming?.kind === 'tab'"
          :row-at="rowAt"
          :names="names"
          @over-row="(x) => (rowMark = x)"
          @to-row="toRow"
          :project="project"
          :layout="layout"
          :terminals="terminals"
          :live="live"
          :hold="collapsed || animating"
          :quiet="sliding"
          :opening="opening"
          :shells="shells"
          :launch="launchEmpty"
          @open="(where, claude, start, shell) => (claude ? openAgentTab(choiceAgent(start), start, where, shell) : openTerminal(claude, start, where, shell))"
          @open-chat="(where) => openChat(where)"
          @settings="emit('openSettings')"
          @close="close"
          @rename="renameTerminal"
          @pin="pin"
          @account="moveAccountOf"
          @focus="focusPane"
          @remove="takeOut"
          @room="(w, h) => (paneRoom = { w, h })"
        />
        <!-- One terminal at a time: where something dragged onto it would land. -->
        <div v-if="!panesOn && landing && !landing.pane" :class="['landing', landing.side ?? 'whole']" aria-hidden="true">
          <span>{{ landingLabel }}</span>
        </div>
        <div v-if="showsOutput" data-h="pane" data-plain data-cut="6 6 6 6" class="output" @keydown="onOutputKeys" @pointerdown="overlayOpen = false; columnOverlay = false">
          <OutputSearch v-if="searching" ref="field" v-model:query="query" :position="position" :count="matches" @step="step" @close="closeSearch" />
          <OutputLog
            ref="log"
            :key="pane"
            class="log"
            :inert="collapsed"
            :path="project.path"
            :lines="drawnOutput"
            :run-start="runStart"
            :ranges="ranges"
            :current="current"
            :empty="emptyOutput"
            @card="errorCard = { ...$event, path: project.path }"
          >
            <!-- The shown output's tools, in its box's top right corner (the user's word). -->
            <div class="tools">
              <button type="button" data-h="btn" data-quiet :class="['icon', 'tool', { on: searching }]" :aria-pressed="searching" :aria-label="t('output.search')" :title="t('output.search')" @click="searching ? closeSearch() : openSearch()">
                <Icon name="search" :size="13" />
              </button>
              <button
                type="button"
                data-h="btn" data-quiet :class="['icon', 'tool', { on: errorsOnly }]"
                :aria-pressed="errorsOnly"
                :aria-label="errorCount ? `${t('output.errorsOnly')} (${errorCount})` : t('output.errorsOnly')"
                :title="t('output.errorsOnly')"
                @click="errorsOnly = !errorsOnly"
              >
                <Icon name="filter" :size="13" />
                <span v-if="errorCount" class="errors">{{ errorCount }}</span>
              </button>
              <button type="button" data-h="btn" data-quiet class="icon tool" :disabled="!shownOutput.length" :aria-label="t('output.copyAll')" :title="t(copied ? 'output.copied' : 'output.copyAll')" @click="copyAll">
                <Icon :name="copied ? 'check' : 'copy'" :size="13" />
              </button>
            </div>
          </OutputLog>
        </div>
        <!-- The send window, over the terminals while it is open: the tabs to pick on its left,
             what goes to them on its right. -->
        <TerminalSend v-if="sending.on" :path="project.path" @done="closeSend" />
      </div>
      <!-- The history's room beside the terminal: the panel's right margin alone while it is
           hidden; shown, it grows to the left and the terminal gives up that width as it goes. -->
      <div :class="['side', { open: beside, resizing, still: !settled }]" :style="beside ? { width: `${historyShown + 12 + edge}px` } : undefined">
        <Transition name="fade">
          <div
            v-if="beside"
            class="width-grip"
            role="separator"
            aria-orientation="vertical"
            tabindex="0"
            :aria-label="t('terminal.historyResize')"
            :aria-valuenow="historyShown"
            @pointerdown="startWidth"
            @pointermove="moveWidth"
            @pointerup="endWidth"
            @pointercancel="endWidth"
            @keydown="nudgeWidth"
            @dblclick="resetWidth"
          ></div>
        </Transition>
        <Transition name="fade">
          <TerminalHistory v-if="beside" ref="side" :project="project" @leave="backToTerminal" @drag="sessionDragged" @drop="sessionDropped" />
        </Transition>
      </div>
      <Transition name="pop">
        <TerminalHistory v-if="narrow && overlayOpen" ref="over" :project="project" overlay @close="closeOverlay" @leave="backToTerminal" @drag="sessionDragged" @drop="sessionDropped" />
      </Transition>
      <Transition name="pop-left">
        <TerminalProjects
          v-if="columnNarrow && columnOverlay && !collapsed"
          ref="columnOver"
          :project="project"
          :projects="projects"
          :waits="waits"
          :menu-open="projectMenuView?.open"
          overlay
          @pick="pickFromColumn"
          @menu="showProjectMenu"
          @missing="emit('openSettings', 'projects')"
          @close="closeColumnOverlay"
          @leave="closeColumnOverlay"
        />
      </Transition>
    </div>
    <ContextMenu ref="tabMenuView" />
    <ProjectMenu ref="projectMenuView" :acts="menuActs" />
    <!-- After an administrator's shell was asked for, or a start that put none back: a line of its
         own under the terminals (they give up its height), until it is closed. -->
    <Transition name="fade">
      <div v-if="shownNotice && !collapsed" class="notice" role="status">
        <Icon name="shield" :size="13" />
        <span class="notice-text">
          <template v-if="shownNotice === 'window'">
            {{ t("terminal.adminOutside") }}
            <button type="button" class="notice-link" @click="openSudoSettings">{{ t("terminal.adminSettings") }}</button>
          </template>
          <template v-else-if="shownNotice === 'denied'">{{ t("terminal.adminDenied") }}</template>
          <template v-else>{{ t("terminal.adminNotRestored", { count: notRestored }) }}</template>
        </span>
        <button type="button" class="notice-x" :aria-label="t('common.close')" :title="t('common.close')" @click="closeNotice">×</button>
      </div>
    </Transition>
    <!-- Windows: the first job of the tab in sight waits in its agent's input for the user's Return,
         or is held still (core/first_job.rs), until it went. -->
    <Transition name="fade">
      <div v-if="(active?.first === 'pasted' || active?.first === 'held') && !collapsed" class="notice" role="status">
        <Icon name="terminal" :size="13" />
        <span class="notice-text">
          <template v-if="active.first === 'held'">
            {{ t("terminal.firstJob.held") }}
            <button type="button" class="notice-link" @click="copyFirstJob(active.id)">{{ t("terminal.firstJob.copy") }}</button>
          </template>
          <template v-else>{{ t("terminal.firstJob.pasted") }}</template>
        </span>
      </div>
    </Transition>
    <!-- Why a tab's session didn't move to another account, until it is closed. -->
    <Transition name="fade">
      <div v-if="moveError && !collapsed" class="notice" role="status">
        <Icon name="user" :size="13" />
        <span class="notice-text">{{ moveError }}</span>
        <button type="button" class="notice-x" :aria-label="t('common.close')" :title="t('common.close')" @click="moveError = null">×</button>
      </div>
    </Transition>
    <!-- Why a new tab didn't open, until it is closed. -->
    <Transition name="fade">
      <div v-if="openError && !collapsed" class="notice" role="status">
        <Icon name="terminal" :size="13" />
        <span class="notice-text">{{ openError }}</span>
        <button type="button" class="notice-x" :aria-label="t('common.close')" :title="t('common.close')" @click="openError = null">×</button>
      </div>
    </Transition>
    <!-- What the last send came to, once its window is gone: each tab left out by its name and
         why, with Show for the first; plain and brief when every tab took it. -->
    <Transition name="fade">
      <div v-if="sending.outcome && !sending.on && !collapsed" :class="['notice', 'sent', { calm: !sending.outcome.skipped.length }]" role="status">
        <Icon name="fan-out" :size="13" />
        <span class="notice-text">
          <strong>{{ sending.outcome.sent ? t("terminal.send.sent", { count: sending.outcome.sent }) : t("terminal.send.sentNone") }}</strong>
          <template v-for="skip in sending.outcome.skipped" :key="skip.id">
            <span class="notice-dot">·</span>{{ t("terminal.send.skipped", { name: skip.name }) }}<span class="notice-dot">·</span>{{ skip.why }}
          </template>
          <template v-if="sending.outcome.skipped.length">
            <span class="notice-dot">·</span><button type="button" class="notice-link" @click="showSkipped(sending.outcome.skipped[0])">{{ t("terminal.send.show") }}</button>
          </template>
        </span>
        <button type="button" class="notice-x" :aria-label="t('common.close')" :title="t('common.close')" @click="sending.outcome = null">×</button>
      </div>
    </Transition>

    <!-- The card's edges and corners, which resize it. -->
    <template v-if="floating && !collapsed">
      <div
        v-for="side in EDGES"
        :key="side"
        :class="['edge', side]"
        aria-hidden="true"
        @pointerdown="startResize($event, side)"
        @pointermove="onResize"
        @pointerup="endResize"
        @pointercancel="endResize"
      ></div>
    </template>
    <!-- The card moving: the band along the bottom it docks in, and what letting it go out of the
         window does. Near the page's edges it snaps to them, with no line drawn (the user's word). -->
    <div v-if="dropTo === 'dock'" class="drop-band" :style="bandStyle" aria-hidden="true">
      <span>{{ t("terminal.dropDock") }}</span>
    </div>
    <div v-if="dropTo === 'window'" class="drop-out" aria-hidden="true">
      <Icon name="panel-window" :size="13" /> {{ t("terminal.dropWindow") }}
    </div>

    <div v-if="incoming" class="ghost" :style="{ left: `${incoming.x + 12}px`, top: `${incoming.y + 10}px` }" aria-hidden="true">
      <AgentMark v-if="incoming.agent" :agent="incoming.agent" :size="11" />
      <Icon v-else name="terminal" :size="11" />
      {{ incoming.name }}
    </div>

    <RenameDialog v-if="renaming" :name="renaming.name" :project-name="project.name" @save="rename" @close="endRename" />
    <CardDialog v-if="errorCard" :card="null" :path="errorCard.path" :projects="cardProjects" :prefill="errorCard" @close="errorCard = null" />
  </section>
</template>

<style scoped>
/* Along the window's bottom, on its own ground, with its own height (lib/panel): up to the page's
   top, over its bar too. The page keeps only its tab row's height for it (WindowApp); open, it
   lies over the page, which is never laid out again or scrolls in less room. Over what the page
   draws, under its tooltips, pickers and the Files windows. */
.term-panel {
  position: absolute;
  left: 0;
  right: 0;
  bottom: 0;
  z-index: 10;
  min-height: 0;
  max-height: 100%;
  background: var(--bg-app);
  overflow: clip;
  display: flex;
  flex-direction: column;
  border-top: 1px solid var(--line);
  box-shadow: var(--shadow-rise);
}

/* On the night's road (styles/night.css) the panel is a dark glass (`night-glass`, blurred a little
   less than a dialog), darker while it is open over the page; its terminals keep their own ground. */
:root:is([data-surface="main"], [data-surface="terminals"])[data-theme="dark"] .term-panel {
  --night-glass-blur: var(--dock-blur);
  background: var(--bg-dock);
}

:root:is([data-surface="main"], [data-surface="terminals"])[data-theme="dark"] .term-panel:not(.collapsed) {
  background: var(--bg-dock-open);
}

/* A card over the page (lib/panel: `panelStand`): its own box, wherever it was left, over what the
   page draws and the sidebar beside it, placed on the window (so no page's clip cuts it); folded,
   its row alone. */
.term-panel.float {
  position: fixed;
  right: auto;
  bottom: auto;
  max-height: none;
  border: 1px solid var(--line-dialog);
  border-radius: 10px;
  box-shadow: var(--shadow-dialog);
}

/* Let go now, it would open in a window of its own. */
.term-panel.float.leaving {
  opacity: 0.6;
}

/* In a window of its own: the window's whole room under its bar (TerminalsApp). */
.term-panel.window {
  top: 0;
  max-height: none;
  border-top: 0;
  box-shadow: none;
}

.term-panel.float .tabs,
.term-panel.window .tabs {
  margin-top: 6px;
}

.term-panel.float .tabs {
  /* Its handle first: 16 px and 2 px of margin, then the row's 2 px gap. */
  --row-start: 26px;
  padding-left: 6px;
}

/* The card's handle, before its project. */
.mover {
  flex-shrink: 0;
  width: 16px;
  height: 22px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  margin-right: 2px;
  border-radius: 5px;
  color: var(--text-faint);
  cursor: grab;
}

.mover:hover {
  color: var(--text-muted);
}

/* A card's row moves it, as a Files window's bar does: the open hand where a press moves it (the
   row's empty part, `emptyPart`; its tabs and buttons keep their own), and everywhere while it
   moves (lib/holding: `moving`). */
.term-panel.float:not(.collapsed) .tabs {
  cursor: grab;
}

.term-panel.float:not(.collapsed) .tabs > :where(:not(.tablist, .grow, .mover, .head, button, [role="button"])),
.term-panel.float:not(.collapsed) .head > .where {
  cursor: default;
}

/* Collapsing and expanding slide (COLLAPSE_MS in lib/panel); a drag follows the pointer. */
.term-panel.animated {
  transition: height 220ms cubic-bezier(0.2, 0.8, 0.2, 1);
}

/* A card minimised into the sidebar: hidden where it stood, its terminals still attached. */
.term-panel.float.tucked {
  visibility: hidden;
  pointer-events: none;
}

/* Going into a window of its own, or coming back from it (WindowApp's Transition): the panel fades,
   a little smaller, rather than going or coming at once. */
.term-panel.stand-enter-active,
.term-panel.stand-leave-active {
  transition:
    opacity 220ms ease,
    transform 220ms cubic-bezier(0.2, 0.8, 0.2, 1);
}

.term-panel.stand-enter-from,
.term-panel.stand-leave-to {
  opacity: 0;
  transform: translateY(10px) scale(0.97);
}

@media (prefers-reduced-motion: reduce) {
  .term-panel.stand-enter-active,
  .term-panel.stand-leave-active {
    transition: none;
  }
}

/* Collapsed, the handle and the row's empty part bring it up with a click. */
.term-panel.collapsed .grip,
.term-panel.collapsed .tabs {
  cursor: pointer;
}

.term-panel.collapsed .grip::after {
  opacity: 0;
}

.grip {
  flex-shrink: 0;
  height: 9px;
  margin: 0 20px;
  cursor: row-resize;
  position: relative;
  outline: none;
}

.grip::after {
  content: "";
  position: absolute;
  left: 50%;
  top: 3px;
  width: 36px;
  height: 3px;
  margin-left: -18px;
  border-radius: 2px;
  background: var(--line-dialog);
}

.grip:hover::after {
  background: var(--line-heavy);
}

/* The handle's own focus: the bar in the focus ring's colour. */
.grip:focus-visible::after {
  background: var(--focus-ring);
}

/* A fixed height: renaming a tab (its input) never pushes the terminal down. */
.tabs {
  /* Where the head begins, from the panel's left edge: the row's padding (and a card's handle). */
  --row-start: 14px;
  position: relative;
  container-type: inline-size;
  flex-shrink: 0;
  height: 24px;
  display: flex;
  align-items: center;
  gap: 2px;
  padding: 0 12px 0 14px;
  min-width: 0;
}

/* More tabs than the row holds: they narrow first, their names cut (well before the project's is),
   each down to its own width or 100 px (lib/tabScroll); past that the tabs scroll sideways, their
   scrollbar hidden. The buttons on the right stay where they are; the one shown keeps in sight
   (one tab's room at least). */
.tablist {
  /* The fade at a side whose tabs are out of sight: lib/tabScroll has the same. */
  --tab-fade: min(24px, 18%);
  flex: 0 100000 auto;
  min-width: 0;
  display: flex;
  align-items: center;
  gap: 2px;
  overflow-x: auto;
  overflow-y: hidden;
  overscroll-behavior-x: contain;
  scrollbar-width: none;
}

.tablist::-webkit-scrollbar {
  display: none;
  width: 0;
  height: 0;
}

.tablist.some {
  min-width: 56px;
}

/* The side that hides tabs fades out, coming and going in a moment; the pinned tabs' line and the
   shown tab's box are cut by nothing while the row stands at its start. */
@property --tab-fade-start {
  syntax: "<length-percentage>";
  inherits: false;
  initial-value: 0px;
}

@property --tab-fade-end {
  syntax: "<length-percentage>";
  inherits: false;
  initial-value: 0px;
}

.tablist.overflows {
  -webkit-mask-image: linear-gradient(to right, transparent 0, #000 var(--tab-fade-start), #000 calc(100% - var(--tab-fade-end)), transparent 100%);
  mask-image: linear-gradient(to right, transparent 0, #000 var(--tab-fade-start), #000 calc(100% - var(--tab-fade-end)), transparent 100%);
  transition:
    --tab-fade-start 150ms ease,
    --tab-fade-end 150ms ease;
}

.tablist.fade-start {
  --tab-fade-start: var(--tab-fade);
}

.tablist.fade-end {
  --tab-fade-end: var(--tab-fade);
}

/* Each tab's own width, measured for its floor (lib/tabScroll), for no longer than a frame. */
.tablist.measuring > .tab:not(.pinned) {
  flex-shrink: 0 !important;
  min-width: 0 !important;
}

@media (prefers-reduced-motion: reduce) {
  .tablist.overflows {
    transition: none;
  }
}

/* Drag to reorder (lib/tabReorder): the tab lifts and follows the pointer, the others slide
   aside, and on release it slides into place. */
.tablist.reordering .tab {
  transition: translate 180ms cubic-bezier(0.2, 0.8, 0.2, 1);
}

.tablist.reordering .tab:hover:not(.on, .dragging) {
  color: var(--text-faint);
}

.tab.dragging {
  position: relative;
  z-index: 2;
  background: var(--bg-lit-solid);
  color: var(--text-strong);
  transition: none;
}

/* The dragged tab is under the pointer at every move: the others' slide (above) would make it trail
   the pointer and start over at each move, a stutter. Only its settling slides. */
.tablist.reordering .tab.dragging:not(.settling) {
  transition: none;
}

.tablist.reordering .tab.dragging.settling {
  transition: translate 160ms ease-out;
}

.tablist.frozen .tab {
  transition: none !important;
}

@media (prefers-reduced-motion: reduce) {
  .tablist.reordering .tab,
  .tablist.reordering .tab.dragging.settling {
    transition: none;
  }
}

/* The tab and its close button read as one: the hover, the colour and the hand are the pair's. */
.tab {
  min-width: 56px;
  height: 22px;
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding: 0 6px;
  border-radius: 6px;
  font-size: 12px;
  color: var(--text-faint);
  white-space: nowrap;
  cursor: pointer;
}

.tab-label {
  min-width: 0;
  display: inline-flex;
  align-items: center;
  gap: 5px;
}

/* A pinned tab never narrows: its mark (and its agent's dot) is all it shows. */
.tab.pinned {
  position: relative;
  min-width: 0;
  flex-shrink: 0;
  padding: 0 7px;
}

/* The pinned tabs set off from the others by a line, as the tabs are from the buttons after them
   (.divider). It goes with the last pinned tab, which a drag among the others never moves; while
   the pinned ones themselves are dragged, it is out of sight. */
.tab.pinned:has(+ .tab:not(.pinned)) {
  margin-right: 9px;
}

.tab.pinned:has(+ .tab:not(.pinned))::after {
  content: "";
  position: absolute;
  top: 4px;
  right: -6px;
  width: 1px;
  height: 14px;
  background: var(--line);
  pointer-events: none;
}

.tablist.reordering:has(.tab.pinned.dragging) .tab.pinned::after {
  visibility: hidden;
}

/* A tab holds its whole name; what passes this is cut, and the tooltip shows it all. */
.tab-name {
  max-width: 220px;
  overflow: hidden;
  text-overflow: ellipsis;
}

.tab-label > :not(.tab-name),
.x {
  flex-shrink: 0;
}

/* A tab whose agent's session rests (core/rest.rs): its mark fades, and it has no dot. */
.tab-label .resting {
  opacity: 0.35;
}

/* A tab the team radio opened: the radio's mark in its agent's own colour, in place of its mark. */
.tab-label .radio-mark {
  flex-shrink: 0;
  color: var(--claude-mark);
}

.tab-label .radio-mark.codex {
  color: var(--codex);
}
.tab-label .radio-mark.antigravity {
  color: var(--antigravity);
}

/* A chat's tab: the speech bubble in its agent's colour, Claude's orange and Codex's white (the
   user's word, 5 Dec). */
.tab-label .chat-mark {
  flex-shrink: 0;
  color: var(--claude-logo);
}

.tab-label .chat-mark.codex {
  color: var(--text-strong);
}
.tab-label .chat-mark.antigravity {
  color: var(--text-strong);
}

/* A chat under Remote Control: a small phone beside its name. */
.tab-label .remote-mark {
  flex-shrink: 0;
  display: inline-flex;
  color: var(--text-subtle);
}

/* Another Claude account's tab (its `claude` runs with it): the account's name, quietly. */
.tab-account {
  max-width: 64px;
  font-size: 11px;
  color: var(--text-faint);
  overflow: hidden;
  text-overflow: ellipsis;
}

.tab-account::before {
  content: "· ";
}

/* An administrator's shell: a shield in the warning's colour, the word in the tooltip. */
.admin {
  display: inline-flex;
  color: var(--warn);
}

/* The keyboard's tab: the ring goes round the pair, as the tab looks like one piece. */
.tab-label:focus-visible {
  outline: none;
}

.tab:has(> .tab-label:focus-visible) {
  outline: 2px solid var(--focus-ring);
  outline-offset: -1px;
}

.tab:hover {
  color: var(--text-muted);
}

.tab.on {
  color: var(--text-lit);
}

/* On the night's road the tab shown also stands on a faint fill in a hairline, as a selected row. */
:root:is([data-surface="main"], [data-surface="terminals"])[data-theme="dark"] .tab.on:not(.dragging) {
  background: var(--bg-selected);
  box-shadow: inset 0 0 0 1px var(--line-selected);
}

.x {
  width: 14px;
  padding: 0;
  border: 0;
  background: transparent;
  text-align: center;
  font-size: 13px;
  line-height: 1;
  color: transparent;
  border-radius: 4px;
}

.tab:hover .x,
.tab.on .x {
  color: var(--text-faint);
}

.x:hover {
  color: var(--text-strong) !important;
  background: var(--bg-icon-hover);
}

.icon {
  width: 24px;
  height: 24px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  flex-shrink: 0;
  border: 0;
  border-radius: 6px;
  background: transparent;
  color: var(--text-subtle);
}

.icon:hover:not(:disabled) {
  background: var(--bg-icon-hover);
  color: var(--text-strong);
}

.grow {
  flex-grow: 1;
}

/* The row's head, set off from the tabs by its line; its project's name is cut only once the tabs
   have no more room to give. */
.head {
  flex: 0 1 auto;
  /* The button, the gap, the picker's least and the line with its padding. */
  min-width: calc(24px + 6px + 64px + 7px);
  display: flex;
  align-items: center;
  gap: 6px;
  margin-right: 6px;
  padding-right: 6px;
  border-right: 1px solid var(--line);
  transition: border-color 160ms ease;
}

/* Beside the terminal, the column below it: the head reaches to the middle of the gap between them
   with no line there (the user's word: the gap sets them apart), and the tabs' names begin where
   the terminal's lines do (the screen's border and padding, less a tab's own). */
.head.open {
  flex: 0 0 auto;
  width: calc(var(--edge) + var(--projects-width) + 7px - var(--row-start));
  margin-right: 8px;
  border-right-color: transparent;
}

/* The project's name over the column, as the picker writes it, but with nothing to press. */
.head-name {
  flex: 0 1 auto;
  min-width: 0;
  padding: 0 6px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 12px;
  font-weight: 600;
  color: var(--text-muted);
}

/* The project column's button, first in the row: lit while the column shows. */
.column-toggle.on,
.column-toggle.on:hover:not(:disabled) {
  color: var(--text-lit);
}

/* The send box's button: lit while the box is open, faint with one tab and nobody to send to. */
.send-toggle.on,
.send-toggle.on:hover:not(:disabled) {
  background: var(--bg-icon-hover);
  color: var(--text-lit);
}

.send-toggle:disabled {
  opacity: 0.4;
  cursor: default;
}

/* "History", drawn as the outputs' tabs are: no ground, its colour alone says it is hovered or
   shown. */
.action {
  /* Its words' width, whatever the kit gives a quiet button (a mark's 26 px). */
  width: auto;
  height: 22px;
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding: 0 6px;
  border: 0;
  /* The keyboard's ring only: no ground is drawn. */
  border-radius: 6px;
  background: transparent;
  font-size: 12px;
  color: var(--text-faint);
  white-space: nowrap;
}

.action:hover:not(:disabled) {
  color: var(--text-muted);
}

/* "History" keeps its mark whatever the tabs take ("New tab" and "New Claude" are marks alone). */
.action.history-toggle {
  flex-shrink: 0;
}

/* "History" while its list shows: lit, as the tab shown is. */
.action.on,
.action.on:hover:not(:disabled) {
  color: var(--text-lit);
}

/* A narrow row: "History" is its clock alone (still its tooltip, and read out). */
@container (max-width: 455px) {
  .action.history-toggle {
    flex-shrink: 0;
    width: 24px;
    padding: 0;
    justify-content: center;
  }

  .history-toggle .action-text {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
}

/* The project's picker in the head. */
.where {
  flex: 0 1 auto;
  min-width: 64px;
  max-width: 200px;
  display: flex;
}

/* The shown output's tools, in its box's top right corner, clear of the scrollbar (10 px): on the
   box's own ground, so the lines that pass under them don't show through. */
.tools {
  position: absolute;
  top: 6px;
  right: 12px;
  z-index: 1;
  display: inline-flex;
  align-items: center;
  gap: 2px;
  padding: 2px;
  border-radius: 8px;
  background: var(--bg-log);
}

.tool {
  position: relative;
}

.tool:disabled {
  opacity: 0.45;
}

.tool.on {
  background: var(--bg-icon-hover);
  color: var(--text-strong);
}

/* How many errors the output holds, on the corner of the button that shows them alone: the
   button keeps its width. */
.errors {
  position: absolute;
  top: 0;
  right: -4px;
  min-width: 13px;
  height: 13px;
  padding: 0 3px;
  box-sizing: border-box;
  border-radius: 7px;
  background: var(--crash-bg);
  box-shadow: 0 0 0 1px var(--crash-line);
  font-size: 9px;
  font-weight: 600;
  line-height: 13px;
  font-variant-numeric: tabular-nums;
  text-align: center;
  color: var(--crash-text);
  pointer-events: none;
}

/* The tabs set off from the buttons after them, as the project is from its tabs (its right
   border); with no tabs there is nothing to set off, and it comes and goes with the first. The
   shown output's tools are set off from the outputs' tabs the same way. */
.divider {
  flex-shrink: 0;
  width: 0;
  height: 14px;
  margin: 0 -2px 0 0;
  background: var(--line);
  opacity: 0;
  transition:
    width 260ms cubic-bezier(0.4, 0, 0.2, 1),
    margin 260ms cubic-bezier(0.4, 0, 0.2, 1),
    opacity 200ms ease;
}

.divider.shown {
  width: 1px;
  margin: 0 6px 0 8px;
  opacity: 1;
}

@media (prefers-reduced-motion: reduce) {
  .divider,
  .head {
    transition: none;
  }
}

/* The three stands, set off from what is before them, the one in force lit. */
.stands {
  flex-shrink: 0;
  display: inline-flex;
  align-items: center;
  margin-left: 4px;
  padding-left: 4px;
  border-left: 1px solid var(--line);
}

.stand.on,
.stand.on:hover:not(:disabled) {
  color: var(--text-lit);
}

/* A narrow row: "History" is its clock alone. */
.tabs.snug .action.history-toggle {
  width: 24px;
  padding: 0;
  justify-content: center;
}

.tabs.snug .history-toggle .action-text {
  position: absolute;
  width: 1px;
  height: 1px;
  overflow: hidden;
  clip-path: inset(50%);
  white-space: nowrap;
}

/* The card's edges and corners: thin strips over its border, a resize cursor on each. */
.edge {
  position: absolute;
  z-index: 4;
}

.edge.n,
.edge.s {
  left: 10px;
  right: 10px;
  height: 6px;
  cursor: ns-resize;
}

.edge.e,
.edge.w {
  top: 10px;
  bottom: 10px;
  width: 6px;
  cursor: ew-resize;
}

.edge.n {
  top: -1px;
}

.edge.s {
  bottom: -1px;
}

.edge.e {
  right: -1px;
}

.edge.w {
  left: -1px;
}

.edge.ne,
.edge.nw,
.edge.se,
.edge.sw {
  width: 12px;
  height: 12px;
}

.edge.ne {
  top: -1px;
  right: -1px;
  cursor: nesw-resize;
}

.edge.sw {
  bottom: -1px;
  left: -1px;
  cursor: nesw-resize;
}

.edge.nw {
  top: -1px;
  left: -1px;
  cursor: nwse-resize;
}

.edge.se {
  bottom: -1px;
  right: -1px;
  cursor: nwse-resize;
}

/* Where a card let go docks: the page's bottom band, its top edge dashed as the docked panel's top
   line would be, saying so. */
.drop-band {
  position: fixed;
  z-index: 60;
  display: flex;
  align-items: center;
  justify-content: center;
  box-sizing: border-box;
  border-top: 1.5px dashed var(--line-heavy);
  background: color-mix(in srgb, var(--text-muted) 10%, transparent);
  pointer-events: none;
}

.drop-band span,
.drop-out {
  padding: 3px 9px;
  border-radius: 6px;
  background: var(--bg-lit-solid);
  font-size: 12px;
  color: var(--text-strong);
  white-space: nowrap;
}

/* Out of the window: what letting go does, over the card's middle. */
.drop-out {
  position: absolute;
  z-index: 5;
  top: 50%;
  left: 50%;
  translate: -50% -50%;
  display: inline-flex;
  align-items: center;
  gap: 6px;
  box-shadow: var(--shadow-menu);
  pointer-events: none;
}

/* Points down while open (collapse), up while collapsed (expand). */
.collapse :deep(svg) {
  transform: rotate(90deg);
  transition: transform 220ms cubic-bezier(0.2, 0.8, 0.2, 1);
}

.collapse.up :deep(svg) {
  transform: rotate(-90deg);
}

/* The card's minimise and restore marks stand as they are drawn. */
.collapse.card :deep(svg) {
  transform: none;
}

/* The terminal, and the history beside it or over it. */
.body {
  position: relative;
  flex: 1 1 auto;
  min-height: 0;
  display: flex;
}

/* The terminal's place, which the output shown takes over. */
.stage {
  position: relative;
  flex: 1 1 auto;
  min-width: 0;
  min-height: 0;
  margin: 6px 0 var(--edge) 0;
  display: flex;
  transition: opacity 160ms ease;
}

/* The project column's room, the history's twin on the left: closed, the panel's left margin. */
.lead {
  position: relative;
  flex-shrink: 0;
  width: var(--edge);
  overflow: hidden;
  transition: width 220ms cubic-bezier(0.2, 0.8, 0.2, 1) 120ms;
}

/* Open: the margin, the column and the gap before the terminal. */
.lead.open {
  width: calc(var(--edge) + var(--projects-width) + 12px);
  transition-delay: 0ms;
}

/* A drag follows the pointer, as the history's does. */
.lead.resizing,
.lead.still,
.lead.still .fade-enter-active,
.lead.still .fade-leave-active {
  transition: none;
}

.screen {
  position: relative;
  flex: 1 1 auto;
  min-width: 0;
  min-height: 0;
  padding: 8px 4px 8px 10px;
  border-radius: 8px;
  background: var(--bg-log);
  border: 1px solid var(--line-inset);
  display: flex;
  overflow: clip;
  transition: opacity 160ms ease;
}

/* Opening, the room comes first and the list fades in once it is there; closing, the list fades
   first and then the room goes. */
.side {
  position: relative;
  flex-shrink: 0;
  width: var(--edge);
  overflow: hidden;
  transition:
    width 220ms cubic-bezier(0.2, 0.8, 0.2, 1) 120ms,
    opacity 160ms ease;
}

/* Open, the gap, the history (`historyShown`) and the panel's right margin: set on the element. */
.side.open {
  transition-delay: 0ms;
}

/* A drag follows the pointer; coming to the page, an open history is there without moving. */
.side.resizing,
.side.still,
.side.still .fade-enter-active,
.side.still .fade-leave-active {
  transition: none;
}

/* The history's handle, and the project column's: the gap beside the terminal, with a bar like the
   panel's handle. */
.width-grip {
  position: absolute;
  top: 6px;
  bottom: var(--edge);
  left: 0;
  width: 12px;
  cursor: col-resize;
  outline: none;
}

.width-grip::after {
  content: "";
  position: absolute;
  top: 50%;
  left: 4px;
  width: 3px;
  height: 36px;
  margin-top: -18px;
  border-radius: 2px;
  background: var(--line-dialog);
}

/* The column's, the history's mirror: the gap after it, its bar as far from the terminal. */
.column-grip {
  left: auto;
  right: 0;
}

.column-grip::after {
  left: 5px;
}

.width-grip:hover::after,
.side.resizing .width-grip::after,
.lead.resizing .width-grip::after {
  background: var(--line-heavy);
}

.width-grip:focus-visible::after {
  background: var(--focus-ring);
}

.fade-enter-active {
  transition: opacity 160ms ease 220ms;
}

.fade-leave-active {
  transition: opacity 120ms ease;
}

.fade-enter-from,
.fade-leave-to {
  opacity: 0;
}

/* A narrow panel's history comes in over the terminal from its right edge. */
.pop-enter-active,
.pop-leave-active {
  transition:
    opacity 160ms ease,
    transform 220ms cubic-bezier(0.2, 0.8, 0.2, 1);
}

.pop-enter-from,
.pop-leave-to {
  opacity: 0;
  transform: translateX(12px);
}

/* A narrow panel's project column comes in over the terminal from its left edge. */
.pop-left-enter-active,
.pop-left-leave-active {
  transition:
    opacity 160ms ease,
    transform 220ms cubic-bezier(0.2, 0.8, 0.2, 1);
}

.pop-left-enter-from,
.pop-left-leave-to {
  opacity: 0;
  transform: translateX(-12px);
}

/* An output in its place: the terminal keeps its size (it is measured) out of sight. */
.screen.away,
.panes.away {
  visibility: hidden;
}

/* Where something dragged onto the one terminal shown would land: beside it, or into it. */
.landing {
  position: absolute;
  inset: 4px;
  z-index: 2;
  display: flex;
  align-items: center;
  justify-content: center;
  border-radius: 7px;
  border: 1.5px dashed var(--line-heavy);
  background: color-mix(in srgb, var(--text-muted) 10%, transparent);
  pointer-events: none;
}

.landing.left {
  right: 50%;
}

.landing.right {
  left: 50%;
}

.landing.top {
  bottom: 50%;
}

.landing.bottom {
  top: 50%;
}

.landing span {
  padding: 3px 9px;
  border-radius: 6px;
  background: var(--bg-lit-solid);
  font-size: 12px;
  color: var(--text-strong);
  white-space: nowrap;
}

/* Where a pane dragged over the tab row goes in among the tabs. */
.row-mark {
  position: absolute;
  top: 3px;
  bottom: 3px;
  width: 2px;
  border-radius: 1px;
  background: var(--text-muted);
  pointer-events: none;
}

/* What is being dragged, under the pointer. */
.ghost {
  position: fixed;
  z-index: 70;
  display: inline-flex;
  align-items: center;
  gap: 5px;
  max-width: 280px;
  height: 22px;
  padding: 0 8px;
  border-radius: 6px;
  background: var(--bg-lit-solid);
  box-shadow: var(--shadow-menu);
  font-size: 12px;
  color: var(--text-strong);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  pointer-events: none;
}

/* The output over the terminal's place: its search, then its lines (detail/OutputLog). */
.output {
  position: absolute;
  inset: 0;
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.output > .find {
  margin: 0;
}

.output > .log {
  flex: 1 1 auto;
  min-height: 0;
}

/* Collapsed, the tab row alone: nothing of the terminal or the history shows under it. */
.term-panel.collapsed .stage,
.term-panel.collapsed .side,
.term-panel.collapsed .history {
  opacity: 0;
}

@media (prefers-reduced-motion: reduce) {
  .term-panel.animated,
  .stage,
  .screen,
  .side,
  .lead,
  .fade-enter-active,
  .fade-leave-active,
  .pop-enter-active,
  .pop-leave-active,
  .pop-left-enter-active,
  .pop-left-leave-active,
  .collapse :deep(svg) {
    transition: none;
  }
}

/* Nothing inside the terminal can scroll it or anything around it. */
.viewport {
  position: relative;
  flex: 1 1 auto;
  min-width: 0;
  min-height: 0;
  overflow: clip;
}

.viewport :deep(.terminal-host),
.viewport :deep(.xterm) {
  height: 100%;
}

/* xterm paints its scroll area black; below the last row it would show as a strip. */
.viewport :deep(.xterm-viewport) {
  background-color: var(--bg-log) !important;
}

/* A chat shown: the terminal under it (the last one shown) is out of sight and out of reach. */
.viewport.covered {
  visibility: hidden;
}

.chat-host {
  position: absolute;
  inset: 0;
  border-radius: 8px;
  overflow: clip;
}

/* No terminal open: over the viewport, so the viewport always keeps its size and can be measured. */
.empty {
  position: absolute;
  inset: 0;
  border-radius: 8px;
  background: var(--bg-log);
}

/* Sent from the box: it lifts away and fades, quickly, and the tab it opened rises in under it once
   the box is mostly gone, so the two are never read over each other. Both are data-hfade: the kit's
   frames, chips and plates fade with their words (lib/hud/kit), never standing on alone. */
.empty-go-leave-active {
  pointer-events: none;
  transition: opacity 170ms cubic-bezier(0.4, 0, 1, 1);
}

.empty-go-leave-active :deep(.te) {
  transition: transform 170ms cubic-bezier(0.4, 0, 1, 1);
}

.empty-go-leave-to {
  opacity: 0;
}

.empty-go-leave-to :deep(.te) {
  transform: translateY(-14px);
}

.screen.arriving > .viewport,
.screen.arriving > .chat-host {
  animation: arrive 260ms 110ms cubic-bezier(0.2, 0, 0, 1) both;
}

@keyframes arrive {
  from {
    opacity: 0;
    transform: translateY(8px);
  }
}

@media (prefers-reduced-motion: reduce) {
  .empty-go-leave-active,
  .empty-go-leave-active :deep(.te) {
    transition-duration: 150ms;
  }

  .empty-go-leave-to :deep(.te) {
    transform: none;
  }

  .screen.arriving > .viewport,
  .screen.arriving > .chat-host {
    animation: none;
  }
}

/* What the panel says about an administrator's shell, on a row of its own under the terminals (the
   stage's foot margin above it, the panel's margins beside and under it): its own ground, in the
   warning's colours, a link to Windows' setting where there is one, and its close button. */
.notice {
  flex: none;
  display: flex;
  align-items: flex-start;
  gap: 9px;
  margin: -8px var(--edge) 12px;
  padding: 9px 8px 9px 12px;
  border-radius: 7px;
  border: 1px solid var(--warn-line);
  background: var(--warn-bg);
  font-size: 12px;
  line-height: 1.5;
  color: var(--text-soft);
}

.notice > :deep(svg) {
  flex-shrink: 0;
  margin-top: 2px;
  color: var(--warn);
}

.notice-text {
  flex: 1 1 auto;
  min-width: 0;
}

.notice-link {
  padding: 0;
  border: 0;
  background: transparent;
  font: inherit;
  color: var(--warn-text);
  text-decoration: underline;
  text-underline-offset: 2px;
  cursor: pointer;
}

.notice-link:hover {
  color: var(--text-strong);
}

.notice-x {
  flex-shrink: 0;
  width: 20px;
  height: 20px;
  padding: 0;
  border: 0;
  border-radius: 5px;
  background: transparent;
  font-size: 14px;
  line-height: 1;
  color: var(--text-faint);
}

.notice-x:hover {
  background: var(--bg-icon-hover);
  color: var(--text-strong);
}

/* What a send came to: a tab left out says so as the other notices do; when every tab took it,
   the line is plain. Two lines at once stand a little apart. */
.notice + .notice {
  margin-top: -4px;
}

.notice.calm {
  border-color: var(--line-strong);
  background: var(--bg-panel);
}

.notice.calm > :deep(svg) {
  color: var(--text-faint);
}

.notice.sent strong {
  font-weight: 500;
  color: var(--text-strong);
}

.notice-dot {
  margin: 0 5px;
  color: var(--text-faint);
}

/* While the HUD kit draws (lib/hud, `h-gl` on the root), the panel's glass and hairlines, the tab
   shown, a mark's hover and the screens' frames are its: their own grounds step back. The terminals
   keep their solid ground (`--bg-log`, lib/terminals), and so does the chat (styles/night.css). */
:root.h-gl[data-surface][data-theme] .term-panel,
:root.h-gl[data-surface][data-theme] .term-panel:not(.collapsed) {
  background: transparent;
  border-color: transparent;
  box-shadow: none;
}

:root.h-gl[data-surface][data-theme] .tab.on:not(.dragging) {
  background: transparent;
  box-shadow: none;
}

:root.h-gl .icon[data-h]:hover:not(:disabled),
:root.h-gl .x:hover {
  background: transparent;
}

:root.h-gl .screen,
:root.h-gl .empty {
  background: transparent;
  border-color: transparent;
}

/* With no tab the empty box stands on the screen's glass, so the terminal parked under it
   (another project's, kept in the viewport) is hidden; the viewport keeps its size to be measured. */
:root.h-gl .screen.vacant > .viewport {
  visibility: hidden;
}
</style>
