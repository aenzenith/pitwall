import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { computed, ref, watch } from "vue";

import { invoke } from "./invoke";

import type * as GC from "./types";
import type {
  BackupInfo,
  BackupParts,
  BoardColumn,
  Card,
  CustomSound,
  DeskView,
  DaySummary,
  ExportPreview,
  Discovery,
  ImportReport,
  MissingProject,
  Team,
  WhatsNew,
  DepReport,
  DepScanDetails,
  DiskState,
  ExtensionStatus,
  Folder,
  Fuel,
  LinkSuggestion,
  NewImage,
  Project,
  ProjectCapture,
  ProjectSettings,
  RadioCall,
  RootPlace,
  RadioState,
  RadioTool,
  RestartPlan,
  SessionsView,
  Settings,
  ShellChoice,
  SignalKind,
  Snapshot,
  Agent,
  AccountUses,
  AssistantCost,
  AssistantPast,
  AssistantGroup,
  AssistantSettings,
  AgentStartChoice,
  CardEdit,
  AnyChatStart,
  SyncReport,
  TerminalLayout,
  TerminalOpened,
  TerminalShells,
  TerminalView,
  UpdateView,
} from "./types";
import { dayName } from "./day";
import type { PhoneConfig, PhoneView } from "./types";
import type {
  MailAccountView,
  MailBody,
  CanvasDecision,
  CanvasOpened,
  CanvasView,
  MailContact,
  MailDigest,
  MailMoveDone,
  MailMoveTarget,
  MailDraft,
  MailFolder,
  MailItem,
  MailList,
  MailOutbox,
  MailParkFailure,
  MailPreset,
  MailRule,
  MailScope,
  MailServer,
  MailView,
} from "./types";
import type { CalendarDay, DayRow, Lap, LapKind, LapResult, LapRun, LapsState, LapTerminal, LapWhen } from "./laps";
import type { CaptureMeans, CaptureSent, CaptureTry, CaptureView, CaptureWhy } from "./beforeAfter";
import type { Found } from "./explorer";
import type { ChatAnswer, ChatBuffer, ChatControl, ChatInterruptReceipt, ChatOlder, ChatOutgoing, ChatPictures, ChatSettings, SessionsMeta, SessionsMetaPatch } from "./chat/wire";
import type { VoiceModel, VoiceStatus } from "./chat/voice";
import type { SendResult } from "./terminalSend";

/** The whole app state, pushed by the core on every change. */
export const snapshot = ref<Snapshot | null>(null);

/** The projects folder as a place of the terminals' own (`Snapshot.root`, core/root.rs), while it
 * is there: the terminal panel shows it as it shows a project. */
export const rootPlace = computed<RootPlace | null>(() => {
  const root = snapshot.value?.root;
  return root && !root.missing ? root : null;
});

/** Every place whose tabs the terminal panel holds: the listed projects, then the projects folder. */
export const panelPlaces = computed<Project[]>(() => {
  const listed = snapshot.value?.projects ?? [];
  return rootPlace.value ? [...listed, rootPlace.value] : listed;
});

/** The project the terminal panel shows for `path`: a listed one, else the projects folder. */
export function panelPlace(path: string | null): Project | null {
  if (!path) return null;
  return snapshot.value?.projects.find((p) => p.path === path) ?? (rootPlace.value?.path === path ? rootPlace.value : null);
}

/** Ticks so uptimes and "2 min ago" stay current; stands still while the window is hidden. */
export const now = ref(Date.now());

/** The day it is (`YYYY-MM-DD`, local), by that clock: a page left open over midnight follows it. */
export const today = computed(() => dayName(now.value));

/**
 * This window is on screen. It starts as the window says (`isVisible`, as windows start hidden
 * and the core's first `visibility` event comes with the first show); after that, whichever says
 * so last wins: the core's `visibility` event (sent as it shows or hides the window) or the
 * page's own `visibilitychange`.
 */
export const visible = ref(true);

let ticker: number | undefined;

function runClock(on: boolean): void {
  window.clearInterval(ticker);
  ticker = undefined;
  if (!on) return;
  now.value = Date.now();
  ticker = window.setInterval(() => (now.value = Date.now()), 10_000);
}

watch(visible, runClock);

/** Snapshots sent from different threads of the core may come in either order: one taken before
 * the one shown is dropped, or the page would go back to an older state (`seq`, snapshot.rs). */
function take(next: Snapshot): void {
  if (snapshot.value && next.seq < snapshot.value.seq) return;
  snapshot.value = next;
}

export async function connect(): Promise<void> {
  await listen<Snapshot>("state", (event) => take(event.payload));
  // This window's own: a plain listen() would also hear what the core sends the other windows.
  const win = getCurrentWindow();
  let told = 0;
  const tell = (on: boolean): void => {
    told++;
    visible.value = on;
  };
  await win.listen<{ visible: boolean }>("visibility", (event) => tell(event.payload.visible));
  document.addEventListener("visibilitychange", () => tell(!document.hidden));
  // The starting state, unless an event already said otherwise while it was asked for.
  const before = told;
  try {
    const shown = await win.isVisible();
    if (told === before) visible.value = shown;
  } catch {
    // Kept as shown: better a clock that ticks unseen than one that stands still on screen.
  }
  take(await invoke<Snapshot>("get_state"));
  runClock(visible.value);
}

/** The user's home folder, as the core told it when the window came up (`windowReady`): for
 * showing a folder under it as `~/…` (`homePath` in format.ts). Null until then. */
export const home = ref<string | null>(null);

/** Claude's plan limits and today's tokens: the Fuel page's, its sidebar badge's, the popover's
 * strip's and the mini tower's share. */
export const fuel = ref<Fuel | null>(null);

/**
 * The main window's, the popover's and the mini tower's: hears `fuel` (sent to those only) and
 * asks for the current state. A core that doesn't answer leaves it null, which shows as loading (in the
 * popover: no strip).
 */
export async function connectFuel(): Promise<UnlistenFn> {
  let heard = 0;
  const unlisten = await getCurrentWindow().listen<Fuel>("fuel", (event) => {
    heard++;
    fuel.value = event.payload;
  });
  const before = heard;
  try {
    const state = await invoke<Fuel>("fuel_state");
    // An event that came in meanwhile is newer.
    if (heard === before) fuel.value = state;
  } catch {
    // Kept as loading; the next `fuel` event fills it.
  }
  return unlisten;
}

/** Every listed project's dependencies: the Garage page's, and its sidebar count's. Null
 * until the core answers. */
export const deps = ref<DepReport[] | null>(null);

/** Asks the core for the dependencies; one that doesn't answer (yet) leaves them as they were. */
export async function loadDeps(): Promise<void> {
  try {
    deps.value = await api.depsState();
  } catch {
    // Kept as it was (null shows as loading); the next `deps` event fills it.
  }
}

/**
 * The main window's: hears `deps` (sent to this window only, every project's report after each
 * change) and asks for the current state.
 */
export async function connectDeps(): Promise<UnlistenFn> {
  let heard = 0;
  const unlisten = await getCurrentWindow().listen<DepReport[]>("deps", (event) => {
    heard++;
    deps.value = event.payload;
  });
  const before = heard;
  try {
    const reports = await api.depsState();
    // An event that came in meanwhile is newer.
    if (heard === before) deps.value = reports;
  } catch {
    // Kept as loading; the next `deps` event fills it.
  }
  return unlisten;
}

/** Every Claude Code session today: the Sessions page's, and its sidebar count's. */
export const sessions = ref<SessionsView | null>(null);

/** Asks the core for the sessions; one that doesn't answer (yet) leaves them as they were. */
export async function loadSessions(): Promise<void> {
  try {
    sessions.value = await api.claudeSessions();
  } catch {
    // Kept as it was (null shows as loading); the next `sessions` event fills it.
  }
}

/**
 * The main window's: hears `sessions` (sent to this window only, on every change) and asks for
 * the current state.
 */
export async function connectSessions(): Promise<UnlistenFn> {
  let heard = 0;
  const unlisten = await getCurrentWindow().listen<SessionsView>("sessions", (event) => {
    heard++;
    sessions.value = event.payload;
  });
  const before = heard;
  try {
    const view = await api.claudeSessions();
    // An event that came in meanwhile is newer.
    if (heard === before) sessions.value = view;
  } catch {
    // Kept as loading; the next `sessions` event fills it.
  }
  return unlisten;
}

/** Every card on the board, all projects': the Board page's. Null until the core answers. */
export const board = ref<Card[] | null>(null);

/** `board` events heard so far: an answer asked for before the latest one is older than it. */
let boardHeard = 0;

/** Asks the core for the cards; one that doesn't answer (yet) leaves them as they were. */
export async function loadBoard(): Promise<void> {
  const before = boardHeard;
  try {
    const cards = await api.boardState();
    // An event that came in meanwhile is newer.
    if (boardHeard === before) board.value = cards;
  } catch {
    // Kept as it was (null shows as loading); the next `board` event fills it.
  }
}

/**
 * The main window's: hears `board` (sent to this window only, with every card after each change)
 * and asks for the current state.
 */
export async function connectBoard(): Promise<UnlistenFn> {
  const unlisten = await getCurrentWindow().listen<Card[]>("board", (event) => {
    boardHeard++;
    board.value = event.payload;
  });
  await loadBoard();
  return unlisten;
}

/** The laps (Turlar): every job with its last runs, and the sidebar's count. Null until the core
 * answers. */
export const laps = ref<LapsState | null>(null);

/** `laps` events heard so far: an answer asked for before the latest one is older than it. */
let lapsHeard = 0;

/** Asks the core for the laps; one that doesn't answer (yet) leaves them as they were. */
export async function loadLaps(): Promise<void> {
  const before = lapsHeard;
  try {
    const state = await api.lapsState();
    // An event that came in meanwhile is newer.
    if (lapsHeard === before) laps.value = state;
  } catch {
    // Kept as it was (null shows as loading); the next `laps` event fills it.
  }
}

/**
 * The main window's, from the start (the sidebar counts the jobs that failed): hears `laps` (sent
 * to this window only, after each change of what the page shows) and asks for the current state.
 */
export async function connectLaps(): Promise<UnlistenFn> {
  const unlisten = await getCurrentWindow().listen<LapsState>("laps", (event) => {
    lapsHeard++;
    laps.value = event.payload;
  });
  await loadLaps();
  return unlisten;
}

/** The app's own update: the brand row's version and button, and Settings › About. Null until the
 * core answers. */
export const update = ref<UpdateView | null>(null);

/**
 * The main window's and the popover's: hears `update` (the window's on every change and the
 * download's progress, the popover's on every change of state) and asks for the current state. A
 * core that doesn't answer leaves it null: no version, no button.
 */
export async function connectUpdate(): Promise<UnlistenFn> {
  let heard = 0;
  const unlisten = await getCurrentWindow().listen<UpdateView>("update", (event) => {
    heard++;
    update.value = event.payload;
  });
  const before = heard;
  try {
    const state = await api.updateState();
    // An event that came in meanwhile is newer.
    if (heard === before) update.value = state;
  } catch {
    // Kept as it was; the next `update` event fills it.
  }
  return unlisten;
}

export type Action = "start" | "stop" | "restart";

export const api = {
  act: (path: string, action: Action) => invoke("act", { path, action }),
  pickFolder: () => invoke("pick_folder"),
  /** A folder added from the quick switcher: listed, with no star. */
  addProject: (path: string) => invoke("add_project", { path }),
  pickProjectsDir: () => invoke("pick_projects_dir"),
  clearProjectsDir: () => invoke("clear_projects_dir"),
  projectFolders: () => invoke<Folder[]>("project_folders"),
  daySummary: (date: string | null = null) => invoke<DaySummary>("day_summary", { date }),
  /** The Today page's CSV export of the days `from`..`to` (`YYYY-MM-DD`): what it would hold; the
   *  core's save dialog and the file's path once written (null: cancelled); that file in Finder. */
  dayExportPreview: (from: string, to: string) => invoke<ExportPreview>("day_export_preview", { from, to }),
  dayExport: (from: string, to: string) => invoke<string | null>("day_export", { from, to }),
  dayExportReveal: () => invoke<boolean>("day_export_reveal"),
  playSound: (id: string) => invoke("play_sound", { id }),
  /** The system's dialog for a sound file, which the core adds to the user's own; null: cancelled. */
  pickCustomSound: () => invoke<CustomSound | null>("custom_sound_pick"),
  removeCustomSound: (id: string) => invoke("custom_sound_remove", { id }),
  openUrl: (url: string) => invoke("open_url", { url }),
  copyText: (text: string) => invoke("copy_text", { text }),
  linkSuggestions: (path: string) => invoke<LinkSuggestion[]>("link_suggestions", { path }),
  extensionStatus: (editor: string) => invoke<ExtensionStatus>("extension_status", { editor }),
  openExtensionPage: (editor: string) => invoke("open_extension_page", { editor }),
  /** Which of the editors Settings offers are on this machine, in Settings' order. */
  installedEditors: () => invoke<import("./types").Editor[]>("installed_editors"),
  /** Whether the system lets Pitwall post notifications, asked of it now. */
  notificationAccess: () => invoke<import("./types").NotifyAccess>("notification_access"),
  /** One test banner, once the system lets Pitwall post (macOS asks first when it never had an
   * answer, and this waits for it); what it allows then. */
  notificationTest: () => invoke<import("./types").NotifyAccess>("notification_test"),
  /** The system's notification settings, at the entry whose permission it is. */
  notificationSettings: () => invoke("notification_settings"),
  /** `start`: for a Claude tab, the model and the mode picked from "New Claude"'s list; without
   * it, the project's own. `shell`: on Windows, the shell of the list a shell tab runs, and
   * whether an administrator's; without it, Command Prompt there and the user's own shell
   * elsewhere. `account`: the Claude account it runs with ("Start with account"); without it, the
   * one in use. `prompt`: an agent's tab's first job (the empty panel's box), which the core hands
   * the agent as a board card's text, never on its command line. */
  openTerminal: (
    path: string,
    claude = false,
    size: { cols: number; rows: number } | null = null,
    start: AgentStartChoice | null = null,
    shell: ShellChoice | null = null,
    account: string | null = null,
    prompt: string | null = null,
    /** Pictures pasted into the empty panel's box, as `data:` URLs: the core writes them for the agent. */
    images: string[] = [],
  ) =>
    invoke<TerminalOpened>("open_terminal", {
      path,
      claude,
      cols: size?.cols,
      rows: size?.rows,
      start: start ?? undefined,
      shell: shell?.shell,
      elevated: shell?.elevated,
      account: account ?? undefined,
      prompt: prompt ?? undefined,
      images: images.length ? images : undefined,
    }),
  /** The shells "+" offers, asked of the system now. */
  terminalShells: () => invoke<TerminalShells>("terminal_shells"),
  /** The first job a tab's agent couldn't be given yet, taken for the clipboard (Windows). */
  takeFirstJob: (id: number) => invoke<string | null>("take_first_job", { id }),
  /** Windows' settings for sudo (System › For developers). */
  openSudoSettings: () => invoke("open_sudo_settings"),
  /** The panel said that the last quit's or update's administrator's tabs weren't put back. */
  adminNotRestoredSeen: () => invoke("admin_not_restored_seen"),
  renameTerminal: (id: number, name: string) => invoke("rename_terminal", { id, name }),
  pinTerminal: (id: number, pinned: boolean) => invoke("pin_terminal", { id, pinned }),
  /** The session that rests in tab `id` (core/rest.rs) starts again there. */
  wakeRest: (id: number) => invoke<boolean>("wake_rest", { id }),
  writeTerminal: (id: number, data: string) => invoke("write_terminal", { id, data }),
  /** One message to several tabs (the panel's send box, lib/terminalSend): what came of each. */
  sendToTabs: (ids: number[], text: string) => invoke<SendResult[]>("send_to_tabs", { ids, text }),
  resizeTerminal: (id: number, cols: number, rows: number) => invoke("resize_terminal", { id, cols, rows }),
  /** The panel's tabs on screen in this page (lib/terminals: `showTabs`): the core sends the others' output in rarer batches. */
  setTabsShown: (ids: number[]) => invoke("set_tabs_shown", { ids }),
  closeTerminal: (id: number) => invoke("close_terminal", { id }),
  /** The terminal panel's height for its panes, kept for the next start. */
  setPanesHeight: (height: number) => invoke("set_panes_height", { height }),
  /** How the panel lays a project's terminals out; null: one at a time. */
  setTerminalLayout: (path: string, layout: TerminalLayout | null) => invoke("set_terminal_layout", { path, layout }),
  terminalBuffer: (id: number) => invoke<{ data: string; seq: number; answers: boolean }>("terminal_buffer", { id }),
  /** Windows: the terminals run on the ConPTY bundled beside the app, not Windows' own (lib/terminals: `windowsPty`). */
  conptyBundled: () => invoke<boolean>("conpty_bundled"),
  /** The panel to `mode` (lib/panelStand): the core opens or closes the terminals' window. `panel`,
   * the panel's state handed to the page that shows it next; `at`, where on the screen the card
   * was let go (the window's place). */
  setTerminalPlace: (mode: "dock" | "float" | "window", panel: string | null, at: [number, number] | null) => invoke("set_terminal_place", { mode, panel, at }),
  /** The floating card's place, kept for the next start: right, bottom, width, height. */
  setTerminalCard: (card: [number, number, number, number] | null) => invoke("set_terminal_card", { card }),
  /** The panel's state the main window handed over, for the terminals' window as it opens. */
  panelState: () => invoke<string | null>("panel_state"),
  /** The terminals' window's panel as it is now, for the main window when it goes back there. */
  keepPanelState: (panel: string) => invoke("keep_panel_state", { panel }),
  /** Something the main window's pages ask of the panel while it is in its own window. */
  panelAsk: (ask: string, show: boolean) => invoke("panel_ask", { ask, show }),
  setTerminalsOnTop: (on: boolean) => invoke("set_terminals_on_top", { on }),
  // ---- chat (docs/SOHBET.md)
  openChat: (
    path: string,
    opts: {
      /** None for an agent whose start goes without its name (Claude's, lib/agentParts `bare`). */
      agent?: Agent;
      start?: AnyChatStart | null;
      account?: string | null;
      session?: string | null;
      fork?: { session: string; at?: string } | null;
      like?: string | null;
      prompt?: ChatOutgoing | null;
      worktree?: boolean;
      /** `start`'s mode was picked: Normal stays Normal (the empty panel's chat box). */
      exact?: boolean;
    } = {},
  ) =>
    invoke<TerminalOpened>("open_chat", {
      path,
      agent: opts.agent ?? undefined,
      start: opts.start ?? undefined,
      account: opts.account ?? undefined,
      session: opts.session ?? undefined,
      fork: opts.fork ?? undefined,
      like: opts.like ?? undefined,
      prompt: opts.prompt ?? undefined,
      worktree: opts.worktree ?? undefined,
      exact: opts.exact || undefined,
    }),
  chatSend: (id: number, message: ChatOutgoing) => invoke<string>("chat_send", { id, message }),
  chatAnswer: (id: number, requestId: string, answer: ChatAnswer) => invoke("chat_answer", { id, requestId, answer }),
  /** Delta (core/assistant.rs): its chat opened when it has none, its id. Rejects with why it can't. */
  assistantOpen: () => invoke<number>("assistant_open"),
  /** A message to Delta, its chat opened first; the chat's id. */
  assistantSend: (message: ChatOutgoing) => invoke<number>("assistant_send", { message }),
  /** A new conversation: its chat closes; the next message opens another. */
  assistantClear: () => invoke("assistant_clear"),
  assistantSet: (settings: AssistantSettings) => invoke("assistant_set", { settings }),
  /** Delta's card answered: the places of the acts ticked (none turns it down). */
  assistantAnswer: (id: number, picked: number[], edits: CardEdit[] = []) => invoke("assistant_answer", { id, picked, edits }),
  /** What each act of Delta's card `id` shows beside its detail: a mail's sender, time and subject,
   * which are in no snapshot. */
  assistantCardDetails: (id: number) => invoke<(string | null)[]>("assistant_card_details", { id }),
  /** The bar taken (focused, ⌘J): Delta's chat opened in the background when there is none. */
  assistantWarm: () => invoke<number | null>("assistant_warm"),
  /** A tab Delta follows, followed no more. */
  assistantUnwatch: (tab: number) => invoke("assistant_unwatch", { tab }),
  /** The bar's Undo under the answer of Delta's card `card`. */
  assistantUndo: (card: number) => invoke("assistant_undo", { card }),
  /** "… hep kendin yap" on Delta's card: the kind of act goes from "ask" to "self". */
  assistantAlways: (group: AssistantGroup) => invoke("assistant_always", { group }),
  assistantNoticeSeen: () => invoke("assistant_notice_seen"),
  /** Delta's conversations for the bar's list: the one open and the earlier ones it can go on with. */
  assistantPast: () => invoke<AssistantPast[]>("assistant_past"),
  /** Delta goes on with its earlier conversation `session`: its chat closes, the bar opens it again. */
  assistantResume: (session: string) => invoke("assistant_resume", { session }),
  assistantCost: () => invoke<AssistantCost>("assistant_cost"),
  /** What runs with an account (Delta, the laps' jobs), told before it is removed. */
  accountUses: (id: string, agent: Agent) => invoke<AccountUses>("account_uses", { id, agent }),
  chatInterrupt: (id: number, cancelQueued = false) => invoke<ChatInterruptReceipt>("chat_interrupt", { id, cancelQueued }),
  chatControl: <T = unknown>(id: number, control: ChatControl) => invoke<T>("chat_control", { id, control }),
  chatBuffer: (id: number, since = 0) => invoke<ChatBuffer>("chat_buffer", { id, since }),
  chatPictures: (id: number, uuids: string[]) => invoke<ChatPictures>("chat_pictures", { id, uuids }),
  chatOlder: (id: number, cursor: string | number) => invoke<ChatOlder>("chat_older", { id, cursor }),
  chatToTerminal: (id: number) => invoke<TerminalOpened>("chat_to_terminal", { id }),
  chatRestart: (id: number) => invoke("chat_restart", { id }),
  /** A Claude chat's or Claude Code terminal's session goes on with another of Claude's accounts
   * (`accounts::MAIN` for the main one): a chat in its place (null back), a terminal by the new tab
   * that takes its place. */
  tabMoveAccount: (id: number, account: string) => invoke<TerminalView | null>("tab_move_account", { id, account }),
  chatShell: (id: number, line: string) => invoke<string>("chat_shell", { id, line }),
  chatShellStop: (id: number, run: string) => invoke("chat_shell_stop", { id, run }),
  chatExport: (id: number, text: string, name: string) => invoke<string | null>("chat_export", { id, text, name }),
  chatPickDir: (id: number) => invoke<string | null>("chat_pick_dir", { id }),
  chatTrust: (path: string) => invoke("chat_trust", { path }),
  chatBookmarks: (session: string) => invoke<string[]>("chat_bookmarks", { session }),
  chatBookmark: (session: string, message: string, on: boolean) => invoke("chat_bookmark", { session, message, on }),
  chatTerminalText: (id: number) => invoke<string>("chat_terminal_text", { id }),
  setChatSettings: (patch: Partial<ChatSettings>) => invoke("set_chat_settings", { patch }),
  setChatExamples: (examples: string[]) => invoke("set_chat_examples", { examples }),
  // Voice messages (src-tauri/src/voice; lib/chat/voice.ts).
  voiceStatus: () => invoke<VoiceStatus>("voice_status"),
  voiceDownload: (model: VoiceModel) => invoke("voice_download", { model }),
  voiceDownloadCancel: () => invoke("voice_download_cancel"),
  voiceDelete: (model: VoiceModel) => invoke("voice_delete", { model }),
  voiceStart: (id: string, language: string, prompt: string, assistant: boolean) => invoke("voice_start", { id, language, prompt, assistant }),
  voiceByItself: (id: string) => invoke("voice_by_itself", { id }),
  voiceStop: (id: string) => invoke("voice_stop", { id }),
  voiceCancel: (id: string) => invoke("voice_cancel", { id }),
  voicePrivacy: () => invoke("voice_privacy"),
  sessionsMeta: () => invoke<SessionsMeta>("sessions_meta"),
  setSessionsMeta: (patch: SessionsMetaPatch) => invoke<SessionsMeta>("set_sessions_meta", { patch }),
  setFavourite: (path: string, on: boolean) => invoke("set_favourite", { path, on }),
  /** "Remove from Pitwall": no added project and no favourite any more. */
  removeProject: (path: string) => invoke("remove_project", { path }),
  openBrowser: (path: string) => invoke("open_browser", { path }),
  openEditor: (path: string) => invoke("open_editor", { path }),
  openClaude: (path: string) => invoke("open_claude", { path }),
  revealClaude: (path: string, session: string) => invoke("reveal_claude", { path, session }),
  /** Every Claude Code session today (the Sessions page). */
  claudeSessions: () => invoke<SessionsView>("claude_sessions"),
  /** The sessions of an earlier day (`YYYY-MM-DD`) or of every day kept (`all`), each as an ended
   * row: the Sessions page looking back. With `all`, a row's time is the days before today's; the
   * page adds today's from the live row. */
  claudeHistory: (period: string) => invoke<SessionsView>("claude_history", { period }),
  /** The terminal's history: the project's sessions that open again in its terminals, the last
   * heard of first. */
  claudePast: (path: string) => invoke<import("./types").PastSession[]>("claude_past", { path }),
  /** A session of the terminal's history: brought up where it runs, or opened again in a new tab
   * once it has ended (`reveal-terminal` shows it). */
  resumeClaude: (path: string, session: string) => invoke<import("./types").Resumed>("resume_claude", { path, session }),
  /** What Claude last said in a session (Markdown): read when asked, never kept. */
  lastMessage: (session: string) => invoke<string | null>("claude_last_message", { session }),
  /** What the user last asked in a session: read when asked, never kept. */
  lastRequest: (session: string) => invoke<string | null>("last_request", { session }),
  /** The sessions their usage limit cut (`Snapshot.cuts`): told to go on once it refills, now (with
   * another account of theirs when one is named), or not any more. */
  continueAtRefill: (sessions: string[]) => invoke("continue_at_refill", { sessions }),
  continueNow: (sessions: string[], account: string | null = null) => invoke("continue_now", { sessions, account }),
  continueLetGo: (sessions: string[]) => invoke("continue_let_go", { sessions }),
  /** Every listed project's dependencies (the Garage page). */
  depsState: () => invoke<DepReport[]>("deps_state"),
  /** Reads lock files and installed packages again: one project's, or every one's (`null`). */
  depsCheck: (path: string | null) => invoke("deps_check", { path }),
  depsInstall: (path: string, ecosystem: string) => invoke("deps_install", { path, ecosystem }),
  /** One migration tool's migrate (`laravel`, `django`, …). */
  depsMigrate: (path: string, tool: string) => invoke("deps_migrate", { path, tool }),
  /** `outdated` and `audit` for one ecosystem: needs the network. */
  depsScan: (path: string, ecosystem: string) => invoke("deps_scan", { path, ecosystem }),
  /** What the last scan of one ecosystem listed; null for one kept from before it was listed. */
  depsScanDetails: (path: string, ecosystem: string) => invoke<DepScanDetails | null>("deps_scan_details", { path, ecosystem }),
  /** The Garage's Disk tab: the folders that can be made again and what they take. */
  diskState: () => invoke<DiskState>("disk_state"),
  diskMeasure: () => invoke("disk_measure"),
  /** Deletes the folders for good, each once every check passed again; ends with the last one. */
  diskClean: (ids: string[]) => invoke("disk_clean", { ids }),
  markSeen: (path: string) => invoke("mark_seen", { path }),
  /** One session's tab looked at: its finished turn is seen, though a prompt elsewhere in its project holds the project's look back. */
  markSessionSeen: (id: string) => invoke("mark_session_seen", { id }),
  setSettings: (settings: Settings) => invoke("set_settings", { settings }),
  setProjectSettings: (path: string, settings: ProjectSettings) => invoke("set_project_settings", { path, settings }),
  /** The folder typed for a project to run in as its settings keep it (`""`: its own); rejects with why it can't be. */
  workFolder: (path: string, folder: string) => invoke<string>("work_folder", { path, folder }),
  /** The same, picked in a dialog; null when it was cancelled. */
  pickWorkFolder: (path: string) => invoke<string | null>("pick_work_folder", { path }),
  reorder: (paths: string[]) => invoke("reorder", { paths }),
  /** The board picked on the Board page: `all`, or a project's path. */
  setBoardScope: (scope: string) => invoke("set_board_scope", { scope }),
  /** How a project's board is drawn: `columns` or `list`. */
  setBoardView: (view: string) => invoke("set_board_view", { view }),
  setFilesPreview: (on: boolean) => invoke("set_files_preview", { on }),
  /** The terminal panel's project column shown or hidden, kept for the next start. */
  setProjectsColumn: (on: boolean) => invoke("set_projects_column", { on }),
  /** What the empty terminal panel's box has picked last, kept for the next start. */
  setTerminalStart: (kind: string) => invoke("set_terminal_start", { kind }),
  /** The list's "Only favourites and open". */
  setFavouritesOnly: (on: boolean) => invoke("set_favourites_only", { on }),
  setShortcut: (keys: string) => invoke("set_shortcut", { keys }),
  waitingShortcut: (keys: string) => invoke("waiting_shortcut", { keys }),
  waitingShortcutOn: (on: boolean) => invoke("waiting_shortcut_on", { on }),
  suspendShortcut: () => invoke("suspend_shortcut"),
  resumeShortcut: () => invoke("resume_shortcut"),
  deskView: () => invoke<DeskView>("desk_view"),
  fitSwitcher: (width: number, height: number) => invoke("switcher_fit", { width, height }),
  showSwitcher: () => invoke("show_switcher"),
  output: (path: string, job: string | null = null) => invoke<string[]>("get_output", { path, job }),
  runCommand: (path: string, id: string) => invoke("run_command", { path, id }),
  stopCommand: (path: string, id: string) => invoke("stop_command", { path, id }),
  /** A command that started with its server and waits for the user, skipped: nothing runs. */
  skipHeld: (path: string, id: string) => invoke("skip_held", { path, id }),
  resolveAddress: (path: string) => invoke<string | null>("resolve_address", { path }),
  openWindow: () => invoke("open_window"),
  hidePopover: () => invoke("hide_popover"),
  hideSwitcher: () => invoke("hide_switcher"),
  /** The page is listening: a window made on first use comes up. The core tells the home folder
   * then (`home`); an older one tells nothing, and folders show whole. */
  windowReady: () =>
    invoke<{ home?: string | null } | null>("window_ready").then((start) => {
      if (start?.home) home.value = start.home;
    }),
  installClaudeHook: () => invoke("install_claude_hook"),
  uninstallClaudeHook: () => invoke("uninstall_claude_hook"),
  /** `releases`: the release notes, and where a new version is downloaded by hand. */
  openLink: (link: "site" | "coffee" | "releases") => invoke("open_link", { link }),
  updateState: () => invoke<UpdateView>("update_state"),
  /** Asks for a new version now; the answer comes as an `update` event. */
  updateCheck: () => invoke("update_check"),
  /** What a restart for the update would cut off and bring back, as things stand now. */
  updatePlan: () => invoke<RestartPlan>("update_plan"),
  /** Installs the ready update and restarts: never answers when it works, rejects with a short
   * error id (`download`, `signature`, `install`) when it doesn't. */
  updateInstall: () => invoke("update_install"),
  /** Asks the core to read the limits again (`force`: past the background pace; it still throttles). */
  refreshFuel: (force: boolean) => invoke("refresh_fuel", { force }),

  /* Claude accounts (`fuel.accounts`; events `account-login`, `account-sync`: lib/accounts). */
  /** New Claude sessions Pitwall starts use it from now on; with its sync on a sync starts, with it
   * off what differs is told (`account-sync`). Rejects with a message. */
  accountUse: (id: string) => invoke("account_use", { id }),
  /** Any account's, the main one's too (an empty name gives it back its default). */
  accountRename: (id: string, name: string) => invoke("account_rename", { id, name }),
  /** Not the main one: Pitwall takes back what it added to the folder; the folder and its
   * sign-in stay. */
  accountRemove: (id: string) => invoke("account_remove", { id }),
  /** "Sync when switching". */
  accountSetSync: (id: string, on: boolean) => invoke("account_set_sync", { id, on }),
  /** Its folder in Finder. */
  accountReveal: (id: string) => invoke("account_reveal", { id }),
  /** The folder a new account of this name gets; `exists`: one is there already, used as it is. */
  accountFolder: (name: string) => invoke<{ shown: string; exists: boolean }>("account_folder", { name }),
  /** The system's folder dialog: null when cancelled; rejects with a message for a folder that
   * can't be an account's. */
  accountPickFolder: () => invoke<{ path: string; shown: string } | null>("account_pick_folder"),
  /** Starts adding one: validates (rejects with a message), then Claude Code's own sign-in opens
   * in the browser and goes on as `account-login` events. `dir`: a `path` from
   * `accountPickFolder`, null for the new folder by its name. */
  accountLogin: (name: string, dir: string | null, shared: boolean, sync: boolean) => invoke("account_login", { name, dir, shared, sync }),
  /** Stops the sign-in under way: nothing is added. */
  accountLoginCancel: () => invoke("account_login_cancel"),
  /** Brings its MCP servers level with the main account's now ("Sync", "Try again"). */
  accountSync: (id: string) => invoke<SyncReport>("account_sync", { id }),
  /** What differs, writing nothing ("Details"). */
  accountSyncPlan: (id: string) => invoke<SyncReport>("account_sync_plan", { id }),
  /** When each account's sign-in ends, as Claude Code says it (from 2.1.318; none before): only
   * the accounts it answered for, kept by the core for 10 minutes. */
  claudeLoginEnds: () => invoke<import("./types").LoginEnd[]>("claude_login_ends"),
  /** Claude Code's own sign-in again for the account (the main one too), in the browser; it goes
   * on as `account-renew` events and is stopped by `accountLoginCancel`. Rejects with a message. */
  accountRenew: (id: string) => invoke("account_renew", { id }),
  /** The board: every project's cards (the Board page). */
  boardState: () => invoke<Card[]>("board_state"),
  /** `images`: those pasted into the note; the card takes the ones its note names (`[Image #n]`). */
  boardAdd: (path: string, title: string, note: string, images: NewImage[] = []) => invoke<Card>("board_add", { path, title, note, images }),
  /** `images`: those pasted since the card was saved; one its note no longer names is dropped. */
  boardEdit: (id: string, title: string, note: string, images: NewImage[] = []) => invoke("board_edit", { id, title, note, images }),
  /** One of a card's images, as a `data:` URL. */
  boardImage: (id: string, n: number) => invoke<string>("board_image", { id, n }),
  /** `index`: its place among the project's cards in `column`, counted without it. */
  boardMove: (id: string, column: BoardColumn, index: number) => invoke("board_move", { id, column, index }),
  boardDelete: (id: string) => invoke("board_delete", { id }),
  /** The cards' pages from before and after their work (lib/beforeAfter). */
  captures: () => invoke<CaptureView[]>("captures"),
  /** One of a card's pictures, as a `data:` URL; null: it isn't there. */
  capturePicture: (card: string, at: number, which: "before" | "after") => invoke<string | null>("capture_picture", { card, at, which }),
  captureAgain: (card: string) => invoke("capture_again", { card }),
  /** Opens the page in the browser; else why not. */
  captureOpen: (card: string, at: number) => invoke<CaptureWhy | null>("capture_open", { card, at }),
  captureSend: (card: string, at: number, image: string, note: string) => invoke<CaptureSent>("capture_send", { card, at, image, note }),
  captureMeans: (path: string) => invoke<CaptureMeans>("capture_means", { path }),
  /** Opens each of the pages once, keeping nothing. */
  captureTry: (path: string, wanted: ProjectCapture) => invoke<CaptureTry[]>("capture_try", { path, wanted }),
  /** Answers once the sign-in window is closed; else why it couldn't be opened. */
  captureSignIn: (path: string, page: string) => invoke<CaptureWhy | null>("capture_sign_in", { path, page }),
  captureForget: (path: string) => invoke<boolean>("capture_forget", { path }),
  /** Starts a Claude session in a new Pitwall terminal with the card's text (`plan`: in plan mode).
   * `continue`: the session the card holds goes on instead; one that still runs opens no terminal (null).
   * `start`: the model and the mode chosen for a new session; without it, the project's own. */
  boardGive: (id: string, mode: "new" | "plan" | "continue", size: { cols: number; rows: number } | null = null, start: AgentStartChoice | null = null) =>
    invoke<TerminalView | null>("board_give", { id, mode, cols: size?.cols, rows: size?.rows, start: start ?? undefined }),
  boardLink: (id: string, session: string) => invoke("board_link", { id, session }),
  /** Every card of the folder `from` goes to the project `to`, each in its column. */
  boardRehome: (from: string, to: string) => invoke("board_rehome", { from, to }),

  /* Teams (core/teams.rs). Every change comes back in the next snapshot's `settings.teams`. */
  /** A new team, last in the list, with these projects (each leaves the team it was in). */
  teamCreate: (name: string, projects: string[] = []) => invoke<Team>("team_create", { name, projects }),
  teamRename: (id: string, name: string) => invoke("team_rename", { id, name }),
  /** The team goes; its projects stay listed, in no team. */
  teamDelete: (id: string) => invoke("team_delete", { id }),
  /** The team's projects, in order: reorders them, adds one (it leaves the team it was in) or
   * drops one (it is in no team then). */
  teamProjects: (id: string, projects: string[]) => invoke("team_projects", { id, projects }),
  /** The teams' own order. */
  teamOrder: (ids: string[]) => invoke("team_order", { ids }),
  /** Whether its servers start when Pitwall does. */
  teamLaunch: (id: string, on: boolean) => invoke("team_launch", { id, on }),
  /** Starts its projects that don't run, one after the other in the team's order: the next
   * once the one before answers on its address. */
  teamStart: (id: string) => invoke("team_start", { id }),
  teamStop: (id: string) => invoke("team_stop", { id }),

  /* The first run and the projects folder (core/discover.rs). */
  /** The projects folder's subfolders that have the dev script. */
  discoverProjects: () => invoke<Discovery>("discover_projects"),
  addProjects: (paths: string[]) => invoke("add_projects", { paths }),
  /** A project offered under the list isn't offered again. */
  dismissSuggestion: (path: string) => invoke("dismiss_suggestion", { path }),
  /** The first run's steps are over (finished or put off). */
  setOnboarded: () => invoke("set_onboarded"),

  /* What's new (whatsnew.rs). */
  whatsNew: () => invoke<WhatsNew>("whats_new"),
  /** The notes were shown: they don't come up by themselves again. */
  whatsNewSeen: () => invoke("whats_new_seen"),

  /* What was open at the last quit (core/resume.rs): `snapshot.resume`. */
  /** Puts it back. `always`: from now on without asking (Settings' `resume`). */
  resumeRestore: (always = false) => invoke("resume_restore", { always }),
  /** Starts empty; the offer is gone. */
  resumeDismiss: () => invoke("resume_dismiss"),

  /* Backup and moved folders (core/backup.rs). Files are picked and written by the core. */
  /** Asks where to save and writes the backup there. Resolves with the file, or null when the
   * dialog was cancelled. */
  backupExport: (parts: BackupParts) => invoke<string | null>("backup_export", { parts }),
  /** Asks for a backup file and reads what it holds; null when the dialog was cancelled. The
   * core remembers the file for `backupImport`. */
  backupPick: () => invoke<BackupInfo | null>("backup_pick"),
  /** Puts the picked file's parts back (what is here is kept beside it first). */
  backupImport: (parts: BackupParts) => invoke<ImportReport>("backup_import", { parts }),
  /** Projects whose folder is gone, with what is still kept for them. */
  missingProjects: () => invoke<MissingProject[]>("missing_projects"),
  /** Asks for the folder's new place and moves everything kept for `from` there. Resolves
   * with the new path, or null when the dialog was cancelled. */
  rehomeProject: (from: string) => invoke<string | null>("rehome_project", { from }),
  /** Drops what is kept for a project whose folder is gone (its cards stay on the board). */
  forgetProject: (path: string) => invoke("forget_project", { path }),

  quit: () => invoke("quit"),

  /* The phone's channel (core/relay.rs). Its settings are no part of the snapshot. */
  /** The channel as it is set. */
  phoneConfig: () => invoke<PhoneView>("phone_config"),
  /** Keeps the form; resolves with the channel as stored. */
  phoneSet: (config: PhoneConfig) => invoke<PhoneView>("phone_set", { config }),
  /** Sends a test message and waits for the channel's answer; rejects with why it didn't arrive. */
  phoneStatus: () => invoke<import("./types").PhoneStatus>("phone_status"),
  phoneDoorSet: (door: import("./types").PhoneDoor) => invoke("phone_door_set", { door }),
  phonePairStart: (level: import("./types").PhoneLevel, terminal: import("./types").PhoneTerminal) => invoke<import("./types").PhoneStatus>("phone_pair_start", { level, terminal }),
  phonePairAnswer: (yes: boolean) => invoke("phone_pair_answer", { yes }),
  phonePairCancel: () => invoke("phone_pair_cancel"),
  phoneDeviceSet: (id: string, patch: { level?: import("./types").PhoneLevel; terminal?: import("./types").PhoneTerminal; name?: string }) => invoke("phone_device_set", { id, ...patch }),
  /** A paired phone's voice switch: whether its takes are written down by this Mac's whisper. */
  phoneDeviceVoice: (id: string, on: boolean) => invoke("phone_device_voice", { id, on }),
  /** Settings › Telefon's "Kilit ekranında proje adı" for a paired phone. */
  phoneDeviceNames: (id: string, on: boolean) => invoke("phone_device_names", { id, on }),
  phoneDeviceRemove: (id: string) => invoke("phone_device_remove", { id }),
  phoneCut: (device?: string) => invoke("phone_cut", device ? { device } : {}),
  phoneRekey: () => invoke("phone_rekey"),
  phoneTest: () => invoke("phone_test"),
  /** A fresh ntfy topic. */
  phoneTopic: () => invoke<string>("phone_topic"),

  /* Notifications (core/signals.rs): `snapshot.quiet`, `snapshot.missed`, a project's `muted`. */
  /** Quiet from now on: for an hour, until tomorrow morning, or until it is switched off. */
  quietStart: (span: "hour" | "morning" | "open") => invoke("quiet_start", { span }),
  quietEnd: () => invoke("quiet_end"),

  /* The checkpoint (core/hosts.rs): Bitbucket and GitHub, read only. */
  hostsView: () => invoke<import("./types").HostsView>("hosts_view"),
  /** "Bağlan": the token is asked of Bitbucket first; a failure is a reason's id (`token`, `scope`…). */
  bitbucketConnect: (email: string, token: string) => invoke<import("./types").HostsView>("bitbucket_connect", { email, token }),
  bitbucketDisconnect: () => invoke<import("./types").HostsView>("bitbucket_disconnect"),
  hostsOption: (host: import("./types").Host, option: string, on: boolean) => invoke("hosts_option", { host, option, on }),
  hostsProject: (host: import("./types").Host, path: string, on: boolean) => invoke("hosts_project", { host, path, on }),
  hostsHide: (path: string, hidden: boolean) => invoke("hosts_hide", { path, hidden }),
  hostsRefresh: () => invoke("hosts_refresh"),
  /** The red step's log tail, read now and kept by the caller alone. */
  hostsLog: (path: string, seen: import("./types").SeenStep) => invoke<import("./types").RunLog>("hosts_log", { path, seen }),
  /** A page of the host in the browser: the branch's pull request, its run, or a review asked (`id`). */
  hostsCopyPr: (path: string) => invoke("hosts_copy_pr", { path }),
  hostsOpen: (path: string, what: "pr" | "run" | "ask", id?: number) => invoke("hosts_open", { path, what, id }),
  /** The run's card, at the top of "Up next": the window gives it. */
  hostsCard: (path: string) => invoke<Card>("hosts_card", { path }),

  /* The calendar (core/calendar.rs): Settings › Integrations › Takvim and the Overview's meetings. */
  /** Where the system stands on the calendars, and the calendars there are. */
  calendarView: () => invoke<import("./types").CalendarView>("calendar_view"),
  /** The Takvim row's switch: on asks macOS first and waits for the user's answer. */
  calendarSetOn: (on: boolean) => invoke<import("./types").CalendarView>("calendar_set_on", { on }),
  /** The calendars read, by the system's ids; none: every one. */
  calendarPick: (ids: string[]) => invoke("calendar_pick", { ids }),
  calendarOption: (option: "overview" | "quiet", on: boolean) => invoke("calendar_option", { option, on }),
  /** "Katıl": the core opens the meeting's link in the browser. */
  calendarJoin: (id: string) => invoke("calendar_join", { id }),
  /** macOS's own page for the calendars' permission. */
  calendarPrivacy: () => invoke("calendar_privacy"),

  /* Posta (core/mail; docs/MAIL.md §5): the mail page, its composer and Settings › Integrations › Posta.
   * Every failure is one of the core's fixed reasons (`MailProblem`), never a server's words. */
  mailView: () => invoke<MailView>("mail_view"),
  /** Posta's row switch: off reads nothing and closes every connection. */
  mailSetOn: (on: boolean) => invoke<MailView>("mail_set_on", { on }),
  mailOption: (key: "overview" | "bar" | "remoteImages" | "notify", value: boolean | string) => invoke<MailView>("mail_option", { key, value }),
  /** The servers an address's domain is known to use; nothing is fetched. */
  mailPreset: (address: string) => invoke<MailPreset>("mail_preset", { address }),
  /** Tests the IMAP login and the SMTP sign-in first; nothing is kept when either fails. */
  mailAccountAddImap: (account: { name: string; sender: string; address: string; user: string; password: string; imap: MailServer; smtp: MailServer }) =>
    invoke<MailAccountView>("mail_account_add_imap", account),
  /** Opens the provider's sign-in in the browser and waits for it (5 minutes at most). */
  mailAccountAddOauth: (provider: "google" | "microsoft", name: string, sender: string) => invoke<MailAccountView>("mail_account_add_oauth", { provider, name, sender }),
  mailOauthCancel: () => invoke("mail_oauth_cancel"),
  mailAccountEdit: (id: string, patch: { name?: string; sender?: string; signature?: string; on?: boolean; imap?: MailServer; smtp?: MailServer; user?: string }) =>
    invoke<MailAccountView>("mail_account_edit", { id, ...patch }),
  /** An IMAP account's new password, tested before it is kept. */
  mailAccountPassword: (id: string, password: string) => invoke<MailAccountView>("mail_account_password", { id, password }),
  /** An OAuth account signs in again. */
  mailAccountRenew: (id: string) => invoke<MailAccountView>("mail_account_renew", { id }),
  mailAccountRetry: (id: string) => invoke<MailAccountView>("mail_account_retry", { id }),
  mailAccountRemove: (id: string) => invoke<MailView>("mail_account_remove", { id }),
  mailFolders: () => invoke<MailFolder[]>("mail_folders"),
  mailList: (scope: MailScope, query?: string) => invoke<MailList>("mail_list", { scope, query: query || undefined }),
  mailListMore: (scope: MailScope) => invoke<MailList>("mail_list_more", { scope }),
  /** The mail whole, marked seen. */
  mailOpen: (id: string) => invoke<MailBody>("mail_open", { id }),
  /** The remote images the mail's HTML names, as data URLs, by their addresses. */
  mailImages: (id: string, urls: string[]) => invoke<Record<string, string>>("mail_images", { id, urls }),
  /** The links of the mail on screen, none as it is let go: a click on one opens the browser. */
  mailLinks: (urls: string[]) => invoke("mail_links", { urls }),
  /** The system's save dialog for an attachment: the saved file's name, or null when cancelled. */
  mailAttachmentSave: (id: string, index: number) => invoke<string | null>("mail_attachment_save", { id, index }),
  mailAttachmentReveal: () => invoke("mail_attachment_reveal"),
  mailMark: (ids: string[], what: "seen" | "flagged", on: boolean) => invoke("mail_mark", { ids, what, on }),
  mailArchive: (ids: string[]) => invoke<MailMoveDone>("mail_archive", { ids }),
  mailTrash: (ids: string[]) => invoke<MailMoveDone>("mail_trash", { ids }),
  /** To a folder of the mail's own account, to Spam or back to the Inbox. */
  mailMove: (ids: string[], target: MailMoveTarget) => invoke<MailMoveDone>("mail_move", { ids, target }),
  /** "Geri al" on a move's strip: how many came back. */
  mailUndo: (token: string) => invoke<number>("mail_undo", { token }),
  /** Every unread mail of the folders, on their servers: how many. */
  mailMarkAll: (places: { account: string; path: string }[]) => invoke<number>("mail_mark_all", { places }),
  mailUnsubscribe: (id: string) => invoke<{ way: "post" | "mail" | "web"; done: boolean }>("mail_unsubscribe", { id }),
  /** Every attachment into a folder the system's dialog picks; null when cancelled. */
  mailAttachmentsSaveAll: (id: string) => invoke<{ count: number } | null>("mail_attachments_save_all", { id }),
  mailContacts: (query: string) => invoke<MailContact[]>("mail_contacts", { query }),
  mailAgentDigest: (ids: string[]) => invoke<MailDigest>("mail_agent_digest", { ids }),
  /** The system's open dialog: the files picked, held by the core until sent or let go, and the names
   * of those that didn't fit. */
  mailAttachPick: () => invoke<{ taken: { token: string; name: string; size: number }[]; left: string[] }>("mail_attach_pick"),
  /** Files no composer holds any more. */
  mailAttachDrop: (tokens: string[]) => invoke<void>("mail_attach_drop", { tokens }),
  /** Waits 10 seconds in the outbox before it goes. */
  mailSend: (draft: MailDraft) => invoke<MailOutbox>("mail_send", { draft }),
  mailSendNow: (nonce: string) => invoke<MailOutbox>("mail_send_now", { nonce }),
  /** The waiting mail back, for the composer. */
  mailSendUndo: (nonce: string) => invoke<MailDraft>("mail_send_undo", { nonce }),
  /** A forward's attachments held by the core while its composer is open. */
  mailForwardTake: (id: string) => invoke<void>("mail_forward_take", { id }),
  mailAttachKeep: (tokens: string[]) => invoke<void>("mail_attach_keep", { tokens }),
  mailOutbox: () => invoke<MailOutbox[]>("mail_outbox"),
  /** Every waiting mail put into its server's Drafts at once (a quit, an update's restart): those
   * that couldn't be come back, with why when the core knows (they still wait). */
  mailOutboxPark: () => invoke<MailParkFailure[]>("mail_outbox_park"),
  /** Every mail still waiting let go unsent (the user's "Quit anyway" after some couldn't be put in Drafts). */
  mailOutboxDrop: () => invoke("mail_outbox_drop"),
  /** Into the server's Drafts: the draft's id there. */
  mailDraftSave: (draft: MailDraft) => invoke<string>("mail_draft_save", { draft }),
  mailDraftOpen: (id: string) => invoke<MailDraft>("mail_draft_open", { id }),
  /** The server's copy deleted and the attachments picked dropped. */
  mailDraftDiscard: (draft: MailDraft) => invoke("mail_draft_discard", { draft }),
  mailBind: (id: string, scope: "thread" | "from" | "domain", path: string) => invoke<MailItem>("mail_bind", { id, scope, path }),
  mailUnbind: (id: string) => invoke<MailItem>("mail_unbind", { id }),
  mailRuleAdd: (path: string, rule: MailRule) => invoke<MailView>("mail_rule_add", { path, rule }),
  mailRuleRemove: (path: string, rule: MailRule) => invoke<MailView>("mail_rule_remove", { path, rule }),
  mailBondsForget: () => invoke<MailView>("mail_bonds_forget"),
  /** A card in the project's "Up next", its title the subject; the mail's text in its note when asked. */
  mailCard: (id: string, path: string, withText: boolean) => invoke<Card>("mail_card", { id, path, withText }),
  /** The project's agent writes a reply, read-only, in the background (3 minutes at most). */
  mailAgentDraft: (id: string, path: string | null, note: string) => invoke<string>("mail_agent_draft", { id, path, note }),
  mailAgentCancel: () => invoke("mail_agent_cancel"),
  /** The mail a card was made from, found again by its Message-ID. */
  mailCardOpen: (cardId: string) => invoke<string | null>("mail_card_open", { cardId }),

  /* Google Chat (core/gchat): the page, its box and Settings › Integrations › Google Chat. Every
   * failure is one of the core's fixed reasons (`GChatProblem`), never Google's words. */
  gchatView: () => invoke<GC.GChatView>("gchat_view"),
  gchatSetOn: (on: boolean) => invoke<GC.GChatView>("gchat_set_on", { on }),
  gchatOption: (key: "notify" | "notifyText" | "overview" | "bar", value: boolean | string) => invoke<GC.GChatView>("gchat_option", { key, value }),
  gchatClientSet: (id: string, secret: string) => invoke<GC.GChatView>("gchat_client_set", { id, secret }),
  gchatClientRemove: () => invoke<GC.GChatView>("gchat_client_remove"),
  /** Google's page in the browser, and its answer: minutes, as the user takes them. */
  gchatSignIn: () => invoke<GC.GChatView>("gchat_sign_in"),
  gchatSignInCancel: () => invoke("gchat_sign_in_cancel"),
  gchatSignOut: () => invoke<GC.GChatView>("gchat_sign_out"),
  gchatSide: () => invoke<GC.GChatSide>("gchat_side"),
  gchatWatch: (space: string | null, front: boolean) => invoke("gchat_watch", { space, front }),
  gchatOpen: (space: string) => invoke<GC.GChatTalk>("gchat_open", { space }),
  gchatTalk: (space: string) => invoke<GC.GChatTalk>("gchat_talk", { space }),
  gchatOlder: (space: string) => invoke<GC.GChatTalk>("gchat_older", { space }),
  gchatThread: (thread: string) => invoke<GC.GChatTalk>("gchat_thread", { thread }),
  /** Read up to now; with `from`, unread again from that message on. */
  gchatRead: (space: string, from: string | null = null) => invoke("gchat_read", { space, from }),
  gchatReadAll: () => invoke("gchat_read_all"),
  gchatReadThread: (thread: string) => invoke("gchat_read_thread", { thread }),
  gchatFeed: (which: "mentions" | "unread", token: string | null = null) => invoke<GC.GChatFound>("gchat_feed", { which, token }),
  gchatSearch: (ask: { query: string; space?: string; from?: string; has?: "file" | "link"; since?: number; until?: number; token?: string }) => invoke<GC.GChatFound>("gchat_search", ask),
  gchatEdit: (message: string, text: string) => invoke("gchat_edit", { message, text }),
  gchatDelete: (message: string) => invoke("gchat_delete", { message }),
  /** Put on, or taken off when it was the user's. */
  gchatReact: (message: string, emoji: string) => invoke("gchat_react", { message, emoji }),
  gchatReactors: (message: string) => invoke<[string, GC.GChatPerson][]>("gchat_reactors", { message }),
  gchatSend: (compose: GC.GChatCompose) => invoke("gchat_send", { compose }),
  gchatRetry: (id: string) => invoke("gchat_retry", { id }),
  /** Dropped; its words come back. */
  gchatDiscard: (id: string) => invoke<{ text: string; files: GC.GChatHeld[]; quote?: GC.GChatMsg | null; forward: boolean }>("gchat_discard", { id }),
  gchatOutbox: () => invoke<GC.GChatOut[]>("gchat_outbox"),
  gchatAttachPick: () => invoke<GC.GChatTaken>("gchat_attach_pick"),
  gchatAttachBytes: (name: string, data: string) => invoke<GC.GChatHeld>("gchat_attach_bytes", { name, data }),
  gchatAttachKeep: (tokens: string[]) => invoke("gchat_attach_keep", { tokens }),
  gchatAttachDrop: (token: string) => invoke("gchat_attach_drop", { token }),
  gchatAttachPicture: (token: string) => invoke<string | null>("gchat_attach_picture", { token }),
  gchatMedia: (message: string, index: number) => invoke<string>("gchat_media", { message, index }),
  gchatGif: (message: string, index: number) => invoke<string | null>("gchat_gif", { message, index }),
  gchatPhoto: (user: string) => invoke<string | null>("gchat_photo", { user }),
  gchatFileSave: (message: string, index: number) => invoke<string | null>("gchat_file_save", { message, index }),
  gchatFileReveal: () => invoke<boolean>("gchat_file_reveal"),
  gchatInfo: (space: string) => invoke<GC.GChatInfo>("gchat_info", { space }),
  gchatSpaceEdit: (space: string, what: "name" | "description" | "guidelines" | "emoji" | "history", to: string) => invoke<GC.GChatInfo>("gchat_space_edit", { space, what, to }),
  gchatMemberAdd: (space: string, people: string[]) => invoke<GC.GChatInfo>("gchat_member_add", { space, people }),
  gchatMemberRole: (member: string, role: GC.GChatMember["role"]) => invoke<GC.GChatInfo>("gchat_member_role", { member, role }),
  gchatMemberRemove: (member: string) => invoke<GC.GChatInfo>("gchat_member_remove", { member }),
  gchatLeave: (space: string) => invoke("gchat_leave", { space }),
  gchatSpaceTell: (space: string, change: { setting?: string; muted?: boolean }) => invoke("gchat_space_tell", { space, ...change }),
  gchatPins: (space: string) => invoke<GC.GChatMsg[]>("gchat_pins", { space }),
  gchatPin: (message: string, on: boolean) => invoke("gchat_pin", { message, on }),
  gchatShared: (space: string, links: boolean, token: string | null = null) => invoke<GC.GChatFound>("gchat_shared", { space, links, token }),
  gchatSpaceNew: (form: GC.GChatNewSpace) => invoke<string>("gchat_space_new", { form }),
  gchatTalkWith: (people: string[], id: string) => invoke<string>("gchat_talk_with", { people, id }),
  gchatPeople: (query: string) => invoke<GC.GChatPerson[]>("gchat_people", { query }),
  gchatNamesIn: (space: string) => invoke<GC.GChatPerson[]>("gchat_names_in", { space }),
  gchatSection: (what: "new" | "rename" | "remove" | "place" | "move", section: string, name = "", more: { order?: number; space?: string } = {}) => invoke("gchat_section", { what, section, name, ...more }),
  gchatStatus: (change: GC.GChatStatusChange) => invoke("gchat_status", { change }),
  gchatEmojis: () => invoke<GC.GChatEmoji[]>("gchat_emojis"),
  gchatEmojiNew: (name: string, token: string) => invoke("gchat_emoji_new", { name, token }),
  gchatEmojiRemove: (name: string) => invoke("gchat_emoji_remove", { name }),
  gchatMeet: (access: "OPEN" | "TRUSTED" | "RESTRICTED") => invoke<string>("gchat_meet", { access }),
  /** Google's own picker in the browser: the files picked there. */
  gchatDrive: () => invoke<GC.GChatDrive[]>("gchat_drive"),
  gchatPage: (name: string) => invoke<string>("gchat_page", { name }),
  gchatBind: (space: string, path: string, agents: GC.GChatRight) => invoke<GC.GChatView>("gchat_bind", { space, path, agents }),
  gchatUnbind: (space: string, path: string) => invoke<GC.GChatView>("gchat_unbind", { space, path }),
  gchatAsks: () => invoke<GC.GChatAsk[]>("gchat_asks"),
  gchatAskPicture: (id: string, index: number) => invoke<string | null>("gchat_ask_picture", { id, index }),
  gchatAnswer: (id: string, answer: GC.GChatAnswer) => invoke("gchat_answer", { id, answer }),
  gchatDraft: (space: string, thread: string | null, path: string | null, note: string) => invoke<string>("gchat_draft", { space, thread, path, note }),
  gchatDraftCancel: () => invoke("gchat_draft_cancel"),
  /** `questions`: questions and permissions still come through; `sounds`: the sounds are held too. */
  quietOption: (option: "questions" | "sounds", on: boolean) => invoke("quiet_option", { option, on }),
  /** The quiet hours: on or off, from when to when (`HH:MM`). */
  quietHours: (on: boolean, from: string, to: string) => invoke("quiet_hours", { on, from, to }),
  /** Whether an event brings a notification. */
  notifyEvent: (event: "claude" | "serverCrashed" | "command" | "longTurn" | "deps" | "fuel" | "canvas", on: boolean) => invoke("notify_event", { event, on }),
  /** After how many minutes one turn is told of. */
  notifyLongTurn: (minutes: number) => invoke("notify_long_turn", { minutes }),
  muteProject: (path: string, muted: boolean) => invoke("mute_project", { path, muted }),
  /** Opens what a missed notification was about; its line goes. `agent`: whose line it is;
   * `detail`: which one, where a project has several of a kind (two chats, two canvases). */
  missedOpen: (path: string, kind: SignalKind, agent: import("./types").Agent = "claude", detail: string | null = null) => invoke("missed_open", { path, kind, agent, detail }),
  missedClear: () => invoke("missed_clear"),

  /* The canvases (core/canvas.rs). The first two are the other windows'; the rest the canvases' own
     window's, which may ask the core for nothing else (canvas.rs: `COMMANDS`). */
  /** Brings the canvases' window up, on canvas `id` when there is one. */
  canvasWindow: (id: string | null = null) => invoke("canvas_window", { id }),
  canvasToggle: () => invoke("canvas_toggle"),
  /** The canvas's page and questions; null when it is no longer kept. */
  canvasOpen: (id: string) => invoke<CanvasOpened | null>("canvas_open", { id }),
  /** When each page's file was last written; 0: it is gone. */
  canvasStamps: (pages: string[]) => invoke<Record<string, number>>("canvas_stamps", { pages }),
  canvasPageClose: (page: string) => invoke("canvas_page_close", { page }),
  /** The answer goes to the session that asked, or is held: the snapshot says which. */
  canvasSend: (id: string, decision: CanvasDecision) => invoke<CanvasView["stand"]>("canvas_send", { id, decision }),
  /** A held answer back into the page's hands; false when it went meanwhile. */
  canvasLetGo: (id: string) => invoke<boolean>("canvas_let_go", { id }),
  /** The session that ended goes on, and takes the answer. */
  canvasResume: (id: string) => invoke("canvas_resume", { id }),
  canvasCopy: (id: string, decision: CanvasDecision) => invoke<boolean>("canvas_copy", { id, decision }),
  /** Its tab closed unanswered: it stays among the past ones. */
  canvasPutAway: (id: string) => invoke("canvas_put_away", { id }),
  /** The canvases whose file is no longer there. */
  canvasGone: () => invoke<string[]>("canvas_gone"),
  canvasDismiss: (id: string) => invoke("canvas_dismiss", { id }),
  canvasLink: (url: string) => invoke("canvas_link", { url }),
  canvasBrowser: (page: string) => invoke("canvas_browser", { page }),
  canvasHide: () => invoke("canvas_hide"),

  /* The team radio (core/radio): Claude Code asks Pitwall. */
  /** The tools there are, in the core's order: answered at once. */
  radioTools: () => invoke<RadioTool[]>("radio_tools"),
  /** The radio as Claude Code has it; the core asks its CLI, so it takes a moment. */
  radioState: () => invoke<RadioState>("radio_state"),
  /** Turns it on (Pitwall is added to Claude Code's MCP servers) or off (it is taken out). */
  radioSet: (on: boolean) => invoke<RadioState>("radio_set", { on }),
  radioTool: (name: string, on: boolean) => invoke("radio_tool", { name, on }),
  /** Every tool's switch at once. */
  radioToolsAll: (on: boolean) => invoke("radio_tools_all", { on }),
  /** Today's calls of a session, the newest first. */
  radioCalls: (session: string) => invoke<RadioCall[]>("radio_calls", { session }),

  /* The output pane (core/reference.rs). */
  /** Opens the file an output line names (`file`, as printed) in the editor, at its line. The
   * core finds it, in the project's folder only: false when the project has no such file.
   * `ownFolder`: the Files window's, a path from the project's own folder, never its working folder. */
  openReference: (path: string, file: string, line: number, column: number | null, ownFolder = false) =>
    invoke<boolean>("open_reference", { path, file, line, column, ownFolder }),
  /** The Files window (lib/explorer): a folder of the project (`""` its root), at most `limit` entries. */
  explorerList: (path: string, dir: string, limit: number) => invoke<import("./explorer").Listing | null>("explorer_list", { path, dir, limit }),
  /** A file of the project: its text, or why it isn't shown; null when it can't be read. */
  explorerRead: (path: string, file: string) => invoke<import("./explorer").FileView | null>("explorer_read", { path, file }),
  /** A picture a Markdown file names, as a `data:` URL; null when it isn't one of the project's. */
  explorerImage: (path: string, file: string) => invoke<string | null>("explorer_image", { path, file }),
  /** The Git state of the project's paths; null when it isn't a Git work tree. */
  explorerStatus: (path: string) => invoke<import("./explorer").GitMark[] | null>("explorer_status", { path }),
  /** What changed in a file since the last commit, as `git diff` writes it. */
  explorerDiff: (path: string, file: string) => invoke<string | null>("explorer_diff", { path, file }),
  /** The project's files, for the window's search. */
  explorerFiles: (path: string) => invoke<{ files: string[]; dirs: string[]; partial: boolean } | null>("explorer_files", { path }),
  explorerGrep: (path: string, query: { text: string; case: boolean; word: boolean; regex: boolean }) => invoke<Found | null>("explorer_grep", { path, query }),
  /** The history of the project's branch and its upstream, `limit` commits after `skip`. */
  explorerLog: (path: string, skip: number, limit: number) => invoke<import("./explorer").History | null>("explorer_log", { path, skip, limit }),
  /** The files a commit of the project changed. */
  explorerCommit: (path: string, id: string) => invoke<import("./explorer").CommitFile[] | null>("explorer_commit", { path, id }),
  /** What a commit changed in one file (`from`: where a renamed one was). */
  explorerCommitDiff: (path: string, id: string, file: string, from: string | null) => invoke<string | null>("explorer_commit_diff", { path, id, file, from }),
  /** A file or folder of the project shown in Finder. */
  explorerReveal: (path: string, file: string) => invoke<boolean>("explorer_reveal", { path, file }),
  /* What the Files window writes (core/explorer_write.rs), each on the user's word. */
  /** The open files' stamps (size and last change), null for one gone: a moved one is read again. */
  explorerStamps: (path: string, files: string[]) => invoke<Array<string | null>>("explorer_stamps", { path, files }),
  /** The editor's text saved, only over the version `base` it was read as unless `force`. */
  explorerSave: (path: string, file: string, text: string, bom: boolean, base: string | null, force: boolean) =>
    invoke<import("./fileEdit").Saved>("explorer_save", { path, file, text, bom, base, force }),
  /** A new empty file, or a folder, in `dir`: its path. Rejects with the reason (`Refusal`). */
  explorerCreate: (path: string, dir: string, name: string, folder: boolean) => invoke<string>("explorer_create", { path, dir, name, folder }),
  /** A file or folder renamed in its folder: its new path. Rejects with the reason. */
  explorerRename: (path: string, file: string, name: string) => invoke<string>("explorer_rename", { path, file, name }),
  /** A copy beside the file: its path. Rejects with the reason. */
  explorerDuplicate: (path: string, file: string) => invoke<string>("explorer_duplicate", { path, file }),
  /** A file or folder sent to the Trash. Rejects with the reason. */
  explorerTrash: (path: string, file: string) => invoke<void>("explorer_trash", { path, file }),
  /** How many files the editor holds changed and not saved: a quit asks about them first. */
  filesUnsaved: (count: number) => invoke("files_unsaved", { count }),
  /** The unsaved files' dialog is up for the quit that was held. */
  filesUnsavedShown: () => invoke("files_unsaved_shown"),
  /** The unsaved files' dialog answered a held quit: go on, or stay. */
  filesQuitAnswer: (go: boolean) => invoke("files_quit_answer", { go }),
  /** A listed project's folder, or one right inside the projects folder, in Finder; false when refused. */
  revealFolder: (path: string) => invoke<boolean>("reveal_folder", { path }),
  /* The chequered flag (core/flag.rs): what is still open, before a quit and from Today's bar. */
  /** What is open, and whether a quit waits on the dialog. `fresh`: the projects' Git state is
   * read again first, so the answer takes a moment. */
  flagState: (fresh = false) => invoke<import("./types").FlagState>("flag_state", { fresh }),
  /** Whether a quit from Pitwall's own menus shows what is still open first. */
  flagSet: (on: boolean) => invoke("flag_set", { on }),
  /** The dialog is up for the quit that was held. */
  flagShown: () => invoke("flag_shown"),
  /** The held quit is given up: Pitwall stays, and the next quit asks again. */
  flagKeep: () => invoke("flag_keep"),
  /** The held quit goes on, and the terminal tabs and chats end with Pitwall. */
  flagQuit: () => invoke("flag_quit"),
  /** The held quit goes on, and the terminal tabs and chats run on in their holders. */
  flagQuitKeep: () => invoke("flag_quit_keep"),
  /** Every server and every running command stops; each shows in the state until it is down. */
  flagStopAll: () => invoke("flag_stop_all"),
  /** The project shown in the list, for the new shell tab its terminal panel then opens. */
  flagTerminal: (path: string) => invoke("flag_terminal", { path }),
  /** The window's Board page. */
  flagBoard: () => invoke("flag_board"),

  /* The mini tower (tower.rs). Every change comes back in the next snapshot's `settings.tower`. */
  /** Shows or hides it. */
  towerShow: (on: boolean) => invoke("tower_show", { on }),
  /** `hideStopped`: without the projects that neither run nor have Claude in them; `allSpaces`:
   * on every desktop; `shortcut`: its global shortcut (rejects when its keys are taken). */
  towerOption: (option: "hideStopped" | "allSpaces" | "shortcut", on: boolean) => invoke("tower_option", { option, on }),
  towerForm: (form: "list" | "strip") => invoke("tower_form", { form }),
  /** New keys for its shortcut, which is on from then; rejects when they can't be registered. */
  towerShortcut: (keys: string) => invoke("tower_shortcut", { keys }),
  /** The tower's own page: how large its content is. Its window takes that size and comes up. */
  towerFit: (width: number, height: number) => invoke("tower_fit", { width, height }),
  /* The command line (core/cli): the `pitwall` command and pitwall:// links. */
  /** Where the `pitwall` command is; the core asks the shell for its PATH, so it takes a moment. */
  cliState: () => invoke<import("./types").CliState>("cli_state"),
  /** Puts the command on the shell's PATH, as a link to this app. */
  cliInstall: () => invoke<import("./types").CliState>("cli_install"),
  /** Takes it out again. */
  cliRemove: () => invoke<import("./types").CliState>("cli_remove"),
  /** Whether `pitwall://` links are answered. */
  cliLinks: (on: boolean) => invoke("cli_links", { on }),
  /** Puts the link that does `action` to the project at `path` on the clipboard. */
  cliCopyLink: (path: string, action: import("./types").LinkAction) => invoke("cli_copy_link", { path, action }),
  /** The listed project looked at last (the seen book's latest look), or null: where the quick
   * switcher's `+` offers a new card first. */
  lastLooked: () => invoke<string | null>("last_looked"),
  /** Tells a card up next to wait until the 5-hour session refills (the core's own reading of
   * that moment): the core gives it then, with `start`. */
  boardSchedule: (id: string, start: AgentStartChoice) => invoke("board_schedule", { id, start }),
  /** The card waits no longer; it stays up next. */
  boardUnschedule: (id: string) => invoke("board_unschedule", { id }),
  /** "Give now" on a card that waits: given at once with what was chosen for it; null when it
   * no longer waits (the core gave it a moment ago). */
  boardGiveNow: (id: string, size: { cols: number; rows: number } | null = null) => invoke<TerminalView | null>("board_give_now", { id, cols: size?.cols, rows: size?.rows }),
  /** The night shift (core/night.rs, lib/nightShift). */
  nightState: () => invoke<import("./nightShift").NightState>("night_state"),
  /** What a card of each project up next may take with each agent that is on. */
  nightEstimates: () => invoke<import("./nightShift").CardEstimate[]>("night_estimates"),
  nightStart: (rules: import("./nightShift").NightRules, cards: Array<{ card: string; start: AgentStartChoice; second: boolean }>) => invoke("night_start", { rules, cards }),
  nightStopping: (stopping: boolean) => invoke("night_stopping", { stopping }),
  nightEnd: () => invoke("night_end"),
  nightDrop: (card: string) => invoke("night_drop", { card }),
  /** Its summary was looked at: it doesn't come up again by itself. */
  nightSeen: () => invoke("night_seen"),
  /** Pitwall's hook in Codex's `hooks.json`; Codex runs it once the user trusted it in `/hooks`. */
  installCodexHook: () => invoke("install_codex_hook"),
  uninstallCodexHook: () => invoke("uninstall_codex_hook"),
  installAntigravityHook: () => invoke("install_antigravity_hook"),
  uninstallAntigravityHook: () => invoke("uninstall_antigravity_hook"),
  /** The models of an agent that is asked for them, `[id, name]`; refused with why there are none. */
  agentModels: (agent: import("./types").Agent) => invoke<[string, string][]>("agent_models", { agent }),
  resumeAntigravity: (path: string, session: string) => invoke<import("./types").Resumed>("resume_antigravity", { path, session }),
  agentRadioState: (agent: import("./types").Agent) => invoke<RadioState>("agent_radio_state", { agent }),
  agentRadioSet: (agent: import("./types").Agent, on: boolean) => invoke<RadioState>("agent_radio_set", { agent, on }),
  /** "Check": what Codex itself says of Pitwall's lines in `hooks.json`, trusted and on out of
   * all; once it runs them all, the hook reads On. */
  checkCodexHook: () => invoke<{ trusted: number; total: number }>("check_codex_hook"),
  /** The terminal's history of Codex: the project's sessions `codex resume` finds. */
  codexPast: (path: string) => invoke<import("./types").PastSession[]>("codex_past", { path }),
  /** A Codex session of the terminal's history brought up where it runs, or opened again in a new
   * tab (`codex resume`) once it has ended, as `resumeClaude` is Claude's. */
  resumeCodex: (path: string, session: string) => invoke<import("./types").Resumed>("resume_codex", { path, session }),
  /* An agent's accounts (Codex's: `fuel.codex.accounts`; events `codex-account-login`,
     `codex-account-sync`: lib/accounts). With "claude" these are the calls above. */
  agentAccountUse: (agent: import("./types").Agent, id: string) => invoke("account_use", { id, agent }),
  agentAccountRename: (agent: import("./types").Agent, id: string, name: string) => invoke("account_rename", { id, name, agent }),
  agentAccountRemove: (agent: import("./types").Agent, id: string) => invoke("account_remove", { id, agent }),
  agentAccountSetSync: (agent: import("./types").Agent, id: string, on: boolean) => invoke("account_set_sync", { id, on, agent }),
  agentAccountReveal: (agent: import("./types").Agent, id: string) => invoke("account_reveal", { id, agent }),
  agentAccountFolder: (agent: import("./types").Agent, name: string) => invoke<{ shown: string; exists: boolean }>("account_folder", { name, agent }),
  agentAccountPickFolder: (agent: import("./types").Agent) => invoke<{ path: string; shown: string } | null>("account_pick_folder", { agent }),
  /** Codex's sign-in is `codex login` with the account's own `CODEX_HOME`. */
  agentAccountLogin: (agent: import("./types").Agent, name: string, dir: string | null, shared: boolean, sync: boolean) => invoke("account_login", { name, dir, shared, sync, agent }),
  agentAccountSync: (agent: import("./types").Agent, id: string) => invoke<import("./types").AgentSyncReport>("account_sync", { id, agent }),
  agentAccountSyncPlan: (agent: import("./types").Agent, id: string) => invoke<import("./types").AgentSyncReport>("account_sync_plan", { id, agent }),
  /** Turns an agent on or off at the user's word; a look finds it again for nothing after. */
  agentSetOn: (agent: import("./types").Agent, on: boolean) => invoke("agent_set_on", { agent, on }),
  /** Where an agent's fuel shows (not Claude's: Settings' form has it); one left out stays. */
  agentSetFuel: (agent: import("./types").Agent, where: { bar?: boolean; popover?: boolean; overview?: boolean }) => invoke("agent_set_fuel", { agent, bar: where.bar ?? null, popover: where.popover ?? null, overview: where.overview ?? null }),
  /** The user was told that an agent was found and turned on: the notice closes for good. */
  agentTold: (agent: import("./types").Agent) => invoke("agent_told", { agent }),
  /** Looks for the agents' home folders again; true when that changed what is found. */
  lookForAgents: () => invoke<boolean>("look_for_agents"),
  /** Each agent's CLI version and home folder, for Settings › Agents. */
  agentDetails: () => invoke<import("./types").AgentDetail[]>("agent_details"),
  /** Codex's team radio, as `radioState` / `radioSet` are Claude's. */
  codexRadioState: () => invoke<RadioState>("codex_radio_state"),
  codexRadioSet: (on: boolean) => invoke<RadioState>("codex_radio_set", { on }),
  /* The laps (Turlar): the jobs, their runs and the calendar (core/laps; event `laps`). */
  lapsState: () => invoke<LapsState>("laps_state"),
  /** Saves a job (a new one when its id is empty), checked whole by the core: the job saved, or
   * why not. */
  lapSave: (lap: Lap) => invoke<Lap>("lap_save", { lap }),
  lapDelete: (id: string) => invoke("lap_delete", { id }),
  /** The job's switch (an ended job comes back on). */
  lapSwitch: (id: string, on: boolean) => invoke("lap_switch", { id, on }),
  /** Duraklat (true) / Sürdür (false). */
  lapPause: (id: string, paused: boolean) => invoke("lap_pause", { id, paused }),
  /** Şimdi çalıştır: a run now, off the schedule. */
  lapRunNow: (id: string) => invoke("lap_run_now", { id }),
  /** Bu seferi atla: the next moment becomes a skipped run. */
  lapSkipNext: (id: string) => invoke("lap_skip_next", { id }),
  lapStop: (id: string) => invoke("lap_stop", { id }),
  /** A day off: `date` alone, or (`every`) its weekday from now on. */
  lapDayOff: (id: string, date: string, every: boolean) => invoke("lap_day_off", { id, date, every }),
  /** "geri aç": `date`'s day off, or its weekday's, is taken back. */
  lapDayOn: (id: string, date: string) => invoke("lap_day_on", { id, date }),
  /** The next four moments of `when` for a job of `kind`, or why it is refused. */
  /** The next moments of `when`; a refill's as the reading of `account` (null: the one in use) has them. */
  lapPreview: (when: LapWhen, kind: LapKind, agent: Agent, account: string | null) => invoke<number[]>("lap_preview", { when, kind, agent, account }),
  lapCalendar: (year: number, month: number) => invoke<CalendarDay[]>("lap_calendar", { year, month }),
  lapDay: (date: string) => invoke<DayRow[]>("lap_day", { date }),
  /** A job's kept runs, newest first. */
  lapRuns: (id: string) => invoke<LapRun[]>("lap_runs", { id }),
  /** The first line of what the agent last said in each of `runs`, read now, by run. */
  lapSummaries: (runs: string[]) => invoke<Record<string, string>>("lap_summaries", { runs }),
  /** A run's kept script output and what its agent last said, read now. */
  lapResult: (run: string) => invoke<LapResult>("lap_result", { run }),
  /** A run's terminal for its dialog: the laps' own tab its agent runs in, its session opened
   * again in a new one once it has ended (Oturumu aç), or why there is none. */
  lapTerminal: (run: string, size: { cols: number; rows: number } | null = null) => invoke<LapTerminal>("lap_terminal", { run, cols: size?.cols, rows: size?.rows }),
  /** The run's dialog let go of its terminal: closed by the core once its agent has left. */
  lapTerminalLeft: (id: number) => invoke("lap_terminal_left", { id }),
  /** A run's result was opened: it is read from now on (one read already, or gone, is no error). */
  lapRead: (run: string) => invoke("lap_read", { run }),
  /** The jobs in the order the tower was dragged into: those named first, as named, the rest
   * after them as they stood. */
  lapReorder: (ids: string[]) => invoke("lap_reorder", { ids }),
  /** Çoğalt: a paused copy of the job right after it, held still when the job is held; the copy. */
  lapDuplicate: (id: string) => invoke<Lap>("lap_duplicate", { id }),
  /** Every kept run of the job read from now on. */
  lapReadAll: (id: string) => invoke("lap_read_all", { id }),
  /** The folder the job runs in, opened in Finder (Explorer, the file manager). */
  lapReveal: (id: string) => invoke("lap_reveal", { id }),
  /** "Klasör seç…" for a job in a folder: the folder picked (absolute, and as shown), or null. */
  lapPickFolder: () => invoke<{ path: string; shown: string } | null>("lap_pick_folder"),
};

