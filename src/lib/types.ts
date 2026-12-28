import type { VoiceModel } from "./chat/voice";
import type { ChatSettings, ChatView } from "./chat/wire";
// Mirrors the Rust `Snapshot` (src-tauri/src/core.rs).

import type { Language } from "./i18n";

export type Issue = { kind: "crashed" | "error" | "unresponsive"; text: string };

export type Turn = { kind: "finished" | "asking" | "permission"; at: number };

export type GitInfo = { branch: string; changes: number; ahead: number; behind: number };

export type CustomCommand = {
  id: string;
  name: string;
  command: string;
  /** A worker or watcher: restarted if it crashes. */
  keepRunning: boolean;
  /** Ask before running. */
  confirm: boolean;
  /** Started and stopped with the dev server. */
  withServer: boolean;
};

/** One of a project's other addresses: staging, production, the admin panel, the issue tracker… */
export type ProjectLink = { name: string; url: string };

/** Pitwall for VS Code in the chosen editor: its version when installed; where it installs from. */
export type ExtensionStatus = { version: string | null; marketplace: boolean };

/** The editors Settings offers (`settings.editor`). */
export type Editor = "vscode" | "vscode-insiders" | "cursor" | "windsurf";

/** Whether the system lets Pitwall post notifications (notify.rs: `access`): `notAsked` while its
 * question has no answer; `borrowed` from a dev build, which posts as another app whose
 * permission it is; `unknown` where the system isn't asked. */
export type NotifyAccess = "allowed" | "off" | "notAsked" | "borrowed" | "unknown";

/** An address the project names itself, offered as a link; `source`: `git`, `.env`, `package.json`. */
export type LinkSuggestion = { name: string; url: string; source: string };

export type ProjectSettings = {
  /** The user allowed the project's first chat (its hooks and MCP servers run in it). */
  chatTrusted?: boolean;
  /** The folder inside the project its dev server and commands run in, written from the
   * project's folder (`apps/web`); unset: the project's own. */
  folder?: string;
  script?: string;
  /** The command line its dev server runs in place of the script, as written; `{port}` in it is
   * given a free port. */
  serverCommand?: string;
  port?: number;
  url?: string;
  commands?: CustomCommand[];
  links?: ProjectLink[];
  /** The model a Claude session started here takes; unset: the one Claude Code picks itself. */
  claudeModel?: string;
  /** The mode such a session starts in; unset: normal. */
  claudeMode?: string;
  /** The agent a session started here goes to when none is picked; unset: Claude. A word that is
   * none of the agents is a newer Pitwall's, kept as it came: nothing starts by it here. */
  agent?: Agent | (string & {});
  /** The model a Codex session started here takes; unset: the one Codex picks itself. */
  codexModel?: string;
  /** The mode such a session starts in; unset: normal. */
  codexMode?: string;
  /** The later agents' starts (Antigravity's model and mode), by agent; an agent this version
   * doesn't know keeps its part as it came. */
  agentStarts?: Record<string, { model?: string; mode?: string }>;
  /** Another agent reads what a card changed once it reached review; unset: only at a click. */
  secondEye?: boolean;
  /** The three letters the mini tower writes for it; unset: told from its name. */
  code?: string;
  /** Where it opens from each place, in place of Pitwall's choice (`Settings.open`); a place
   * left out takes Pitwall's. Read leniently (lib/open). */
  open?: Partial<OpenSettings>;
  /** The ClickUp list it is bound to (Settings › Integrations › ClickUp, lib/clickup); unset: none. */
  clickup?: ProjectClickUp;
  /** The rules that bind a mail to it (Settings › Integrations › Posta, lib/mail); unset: none. */
  mail?: MailRule[];
  /** The Google Chat chats bound to it, and what its agents may do there (core/gchat/bonds.rs). */
  gchat?: GChatBinding[];
  /** The pages taken as a card is given and once it is done (lib/beforeAfter); unset: none. */
  capture?: ProjectCapture;
};

/** What a project's captures take (`ProjectCapture` in `settings.rs`). */
export type ProjectCapture = {
  on: boolean;
  /** Paths of the project's address. */
  pages: string[];
  /** 1280, 390 or both. */
  widths: number[];
  /** The seconds a page is left to settle: 1 or 3. */
  wait: number;
};

/** A project's ClickUp list: where it is by the names it had when picked, the status each column
 * writes (unset: "Değiştirme", the task's status is left alone) and whether a move writes it. */
export type ProjectClickUp = {
  list: string;
  name: string;
  space: string;
  folder?: string;
  team: string;
  teamName: string;
  /** The folder whose current sprint it follows ("Güncel sprint"): `list` and `name` are the sprint
   * the core last found there. Unset: the one list picked. */
  sprint?: string;
  statuses: ColumnStatuses;
  /** A card's move writes its column's status. */
  write: boolean;
};

export type ColumnStatuses = Partial<Record<BoardColumn, string>>;

/** What opening a project opens: its Files window, its editor, or the project in Pitwall's list. */
export type OpenTarget = "terminal" | "files" | "editor" | "list";

/** Where a project opens from each place (Settings › Projects, lib/open): a double click or ↵ on
 * its row in the list (`files` or `editor`), a double click on it on the window's other pages, and
 * the menu bar's popover, the quick switcher and the mini tower. */
export type OpenSettings = { list: OpenTarget; pages: OpenTarget; outside: OpenTarget };

export type JobResult = { ok: boolean; code: number | null; stopped: boolean; finishedAt: number };

/** Who started a server whose command marked "ask first" didn't run with it: `user` (a click)
 * waits for the go-ahead; the others skipped it, each saying when. */
export type HeldBy = "user" | "launch" | "restore" | "link" | Agent | "crash" | "noTerminal" | "phone";

export type CommandView = CustomCommand & {
  status: "running" | "busy" | "ok" | "failed" | "idle";
  startedAt: number | null;
  result: JobResult | null;
  /** Marked "ask first", it started with the server and wasn't run: it waits for the user. */
  held: HeldBy | null;
};

export type Status = "running" | "stopped" | "crashed" | "busy";

/** A team: projects listed together, started and stopped together. A project is in one at most. */
export type Team = {
  id: string;
  name: string;
  /** Its projects' paths, in the order they are listed and started. */
  projects: string[];
  /** Folded in the list: its head alone. */
  collapsed: boolean;
  /** Its servers start when Pitwall does. */
  startAtLaunch: boolean;
  /** The ClickUp list each of its projects that has none of its own works with (core/clickup.rs);
   * changed through `team_clickup` only. */
  clickup?: ProjectClickUp;
};

/** How the app is drawn: as the system is, dark, or light. */
export type Theme = "system" | "dark" | "light";

/** What the main window stands on in the dark theme (lib/theme: `ground`): the road in motion, the
 * road as a still frame, or a plain night. */
export type Ground = "scene" | "frozen" | "plain";

/** How the windows are drawn (lib/theme: `look`): the full picture, or the same one drawn lighter
 * (the road still, flat panes, menus and dialogs only fading in). This Mac's own. */
export type Look = "quality" | "performance";

/** When the main window's road moves (lib/night/rest), each read leniently. This Mac's own. */
export type RoadMotion = {
  /** While the window isn't the one in front: still, 15 frames a second, or as in front. */
  behind?: "stop" | "slow" | "flow";
  /** On the Overview: 60 frames a second while it is calm, or always the screen's own rate. */
  overview?: "adaptive" | "full";
  /** Under every other page's glass. */
  pages?: "stop" | "flow";
  /** Stops after so many seconds without the pointer or a key: 30, 60, or 0 for never. */
  idle?: number;
};

/** What a quit does to the terminal tabs and chats (`Settings.sessionsAtQuit`). */
export type SessionsAtQuit = "end" | "keep";

export type Project = {
  path: string;
  name: string;
  favourite: boolean;
  /** Among the projects added to Pitwall: listed while no window has it open and nothing of it
   * runs; "Remove from Pitwall" takes it out. */
  added: boolean;
  status: Status;
  /** While busy: what is happening. */
  phase: "starting…" | "stopping…" | "restarting…" | null;
  port: number | null;
  url: string | null;
  startedAt: number | null;
  issue: Issue | null;
  /** The VS Code window that runs it, when it isn't this app. */
  owner: { id: string; title: string } | null;
  /** The editor window that has it open as a root folder. */
  openIn: string | null;
  claude: Turn | null;
  /** Claude is mid-turn here right now. */
  claudeWorking: boolean;
  /** Its Claude sessions that are working, or wait on you (notifications not read yet). `since`:
   * when a working one began, as the hook told it; `tool`: the tool a permission wait is for;
   * `helpers`: a working one's subagents at work, as the hook told it; `background`: its turn is
   * over and work it left runs on. */
  claudeSessions: Array<{ id: string; agent: Agent; phase: "working" | "waiting"; turn: Turn | null; since?: number; tool?: string; helpers?: number; background?: Background }>;
  git: GitInfo | null;
  script: string;
  /** The package manager its script runs with: `npm`, `pnpm`, `yarn`, `bun`. */
  manager?: string;
  /** The exact command the dev server runs: `npm run dev`, `pnpm dev`, `bun run dev`, or its own
   * command line. */
  runCommand: string;
  settings: ProjectSettings;
  commands: CommandView[];
  /** Open terminals in this project. */
  terminals: TerminalView[];
  /** How the terminal panel lays them out, as the core holds it; none: one at a time (lib/panes). */
  layout: TerminalLayout | null;
  /** Nothing is told about it: no notification, no sound (Settings › Notifications). */
  muted: boolean;
};

/** A sound the user added for events: its id and the picked file's name (`core/custom_sounds.rs`). */
export type CustomSound = { id: string; name: string };

export type PhoneLevel = "watch" | "answer" | "manage";
export type PhoneTerminal = "off" | "watch" | "write";
export type PhoneDoor = {
  on: boolean; lan: boolean; tailscale: boolean; port: number; shells: boolean;
  grantIdle: number | null; grantMax: number | null;
};
export type PhoneStatus = {
  on: boolean; listening: boolean; port: number; problem: "port" | "listen" | "files" | null;
  hosts: Array<{ address: string; path: "lan" | "tailscale" }>;
  pairing: null | { qr: string | null; until: number; stage: "waiting" | "confirm" | "paired" | "refused" | "expired" | "failed"; sas: string | null; name: string | null };
  devices: Array<{
    id: string;
    name: string;
    level: PhoneLevel;
    terminal: PhoneTerminal;
    voice: boolean;
    pairedAt: number;
    seen: number | null;
    connected: boolean;
    watching: number[];
    key: string;
    /** It gave an address to be woken at, and for which of the phone channel's boxes. */
    wake: boolean;
    wakeEvents: string[];
    /** It gave a news key; Settings lets it name projects on its lock screen. */
    news: boolean;
    names: boolean;
  }>;
  key: string;
};

export type Settings = {
  phoneDoor: PhoneDoor;
  /** `system` or a language code. */
  language: "system" | Language;
  script: string;
  packageManager: string;
  editor: string;
  openUrlOnStart: boolean;
  notify: boolean;
  /** Notify when the session or weekly limit passes 90 %. */
  fuelAlert: boolean;
  /** The session's fuel left in the menu bar, after the counts. */
  fuelInBar: boolean;
  /** The limits' dials in the popover, in its foot. */
  fuelInPopover: boolean;
  /** Claude's fuel in the Overview's fuel panel; its refill stays on the road either way. */
  fuelInOverview: boolean;
  /** Which projects the menu bar's window lists: `all`, or `working` (the favourites and the
   * projects at work), the default; read leniently. */
  barProjects?: string;
  /** Which projects the terminal panel's picker lists: `all`, or `open` (the favourites and the
   * projects open or at work), the default; read leniently. */
  terminalProjects?: string;
  /** Minutes between asking Anthropic for the limits: 1, 5 or 15. */
  fuelEvery: number;
  /** The count of running dev servers in the menu bar, in green. */
  serversInBar: boolean;
  /** The count of Claude sessions at work in the menu bar, in orange. */
  claudesInBar: boolean;
  /** Which of Pitwall's sounds each event plays (src-tauri/sounds); "" for none. */
  sounds: { claudeFinished: string; claudeAsking: string; serverCrashed: string; serverReady: string; commandDone: string; mailNew?: string; chatMessage?: string };
  /** The sounds the user added (`custom:<hex>` ids), this Mac's own. */
  customSounds?: CustomSound[];
  launchAtLogin: boolean;
  shortcut: boolean;
  /** Global-hotkey form: `Ctrl+Alt+KeyP`, `Alt+Space`. */
  shortcutKeys: string;
  /** The shortcut that brings up the first thing that waits on you, on the Overview: off until the
   * user turns it on, this Mac's own. */
  waitingShortcut?: boolean;
  waitingShortcutKeys?: string;
  /** Ask for new versions and download them without being asked (Settings › About still can). */
  autoUpdate: boolean;
  projects: Record<string, ProjectSettings>;
  /** The list order the user dragged into place. */
  order: string[];
  /** Searched by the quick switcher when no project matches. */
  projectsDir?: string;
  /** The board the Board page showed last: `all`, or a project's path. */
  boardScope?: string;
  /** How a project's board is drawn: `columns` (side by side) or `list` (one under the other). */
  boardView?: string;
  /** The Files window shows a Markdown or SVG file as its preview, until its eye is pressed again. */
  filesPreview?: boolean;
  /** The terminal panel's project column beside its terminal; on until the user hides it. */
  projectsColumn?: boolean;
  /** What the empty terminal panel's box picked last (`shell`, `chat`, `claude`, `codex`); this
   * Mac's own. Unset before the first pick. */
  terminalStart?: string;
  /** How much memory, in GB, the idle Claude and Codex sessions of the panel's tabs may hold
   * before the one idle longest rests (Settings › Terminal): 0 (no bound), 2, 3 or 6; 3 until
   * changed. This Mac's own. */
  restAbove?: number;
  /** The list shows the favourites and the projects at work only ("Only favourites and open"). */
  favouritesOnly?: boolean;
  /** A press on the page folds the open terminal panel (Settings › Terminal); on unless turned off. */
  panelFoldOutside?: boolean;
  /** A press anywhere else in Pitwall folds the Files windows into their sidebar entries
   * (Settings › Files and canvases); on unless turned off. */
  filesFoldOutside?: boolean;
  /** The same press puts the canvases' window away; on unless turned off. */
  canvasFoldOutside?: boolean;
  /** A canvas an agent puts up opens by itself (Settings › Files and canvases); on unless turned off. */
  canvasAutoOpen?: boolean;
  /** Settings › Terminal's own choices (lib/terminalSettings), read leniently. */
  terminal?: { doubleClick?: string; unfold?: string; finished?: string };
  /** The terminal panel's height while it shows panes, as last left (lib/panes). */
  panesHeight?: number;
  /** Where the terminal panel stands and the places it was left at; this Mac's own, changed
   * through its own commands only (lib/panelStand). */
  terminalPlace?: TerminalPlace;
  /** How the app is drawn (lib/theme). */
  theme: Theme;
  /** What the main window stands on in the dark theme (lib/theme); none from an older core. */
  ground?: Ground;
  /** How the windows are drawn (lib/theme); none from an older core. */
  look?: Look;
  /** When the main window's road moves (lib/night/rest); none from an older core. */
  motion?: RoadMotion;
  /** What a quit does to the terminal tabs and chats (Settings › General › Quitting): `end`, they
   * end with Pitwall; `keep`, they run on and the next start takes them back. The chequered flag's
   * buttons answer a quit it holds whatever this says. None from an older core: `end`. This Mac's
   * own. */
  sessionsAtQuit?: SessionsAtQuit;
  /** The list's teams, in the order they are drawn; changed through the `team*` commands only. */
  teams?: Team[];
  /** Settings › Integrations' switches (lib/clickup); changed through their own commands only. */
  integrations?: { clickup?: { on?: boolean; news?: boolean }; calendar?: CalendarSettings; bitbucket?: HostSettings; github?: HostSettings; mail?: MailSettings; gchat?: GChatSettings };
  /** Delta, the assistant (Settings › Asistan, core/assistant.rs); changed through `assistant_set`
   * alone. This Mac's own. None from an older core. */
  assistant?: AssistantSettings;
  /** What was open at the last quit, at the next start: asked for, put back, or left. */
  resume: "ask" | "always" | "never";
  /** The newest version whose notes were shown. */
  seenVersion?: string;
  /** The first run's steps were finished or put off. */
  onboarded: boolean;
  /** A project that appears in the projects folder is offered under the list. */
  suggestProjects: boolean;
  /** Each listed project's branch is fetched from its remote every few minutes, for the commits
   * coming in (the project column's Git line). On unless turned off. */
  gitFetch?: boolean;
  /** The projects folder's subfolders known so far; the core's own. */
  seenFolders?: string[];
  /** What is told, the quiet hours and the muted projects; changed through their own commands
   * only (lib/quiet). */
  notifications?: NotificationSettings;
  /** The team radio; changed through the `radio*` commands only. */
  radio?: RadioSettings;
  /** The chequered flag; changed through its own command only. */
  flag?: FlagSettings;
  /** The mini tower; changed through its own commands only. */
  tower?: TowerSettings;
  /** The command line and `pitwall://` links; changed through their own commands only. */
  cli?: CliSettings;
  /** Where a project opens from each place, unless it chose its own. Read leniently (lib/open). */
  open?: Partial<OpenSettings>;
  /** The chat's preferences (Settings › Claude › Sohbet); read leniently (CHAT_DEFAULTS). */
  chat?: Partial<ChatSettings> & {
    /** The mode last picked in a Codex chat, which a new one starts in; the core writes it. */
    codexMode?: string;
  };
  /** The coding agents, this Mac's own; changed through their own commands only. */
  agents?: AgentsSettings;
};

/** Where the terminal panel stands: along the window's bottom (`dock`), as a card over the page
 * (`float`) or in a window of its own (`window`); where it goes back to when that window closes
 * (`back`); the card's place (right and bottom from the page's edges, width, height, in CSS px) and
 * the window's frame (the core's own), and whether that window stays above the others. */
export type TerminalPlace = {
  mode: "dock" | "float" | "window";
  back: "dock" | "float";
  card?: [number, number, number, number];
  window?: [number, number, number, number];
  onTop: boolean;
};

/** The chequered flag: a quit from Pitwall's own menus shows what is still open first. */
export type FlagSettings = { atQuit: boolean };

/** What a Linux desktop lets Pitwall do (desk.rs). `workspaces`: a window can stay on every
 * workspace (X11). `shortcuts`: how the global ones go under Wayland, null on X11: through the
 * desktop's portal or not, whether the desktop asks the user right now, and the keys it gave each. */
export interface DeskView {
  workspaces: boolean;
  shortcuts: { portal: boolean; asking: boolean; keys: Record<string, string> } | null;
}

/** The mini tower: shown or not, a row per project or one row of codes, without the projects
 * that neither run nor wait, on every desktop; its own global shortcut and that shortcut's keys;
 * and where it was left (the core's own). */
export type TowerSettings = {
  on: boolean;
  form: "list" | "strip";
  hideStopped: boolean;
  allSpaces: boolean;
  shortcut: boolean;
  /** Global-hotkey form: `Ctrl+Alt+KeyK`. */
  shortcutKeys: string;
  place?: [number, number, number, number];
};

/** The command line: its line is open (the `pitwall` command is installed), and `pitwall://`
 * links are answered. */
export type CliSettings = { on: boolean; links: boolean };

/** An open project terminal. */
export type TerminalView = {
  id: number;
  path: string;
  name: string;
  /** `chat`: a Claude chat over stream-json (docs/SOHBET.md), drawn by ChatView instead of xterm. */
  kind: "shell" | Agent | "chat";
  /** A chat tab's own state; absent for every other tab. */
  chat?: ChatView;
  /** The shell of the list a shell tab runs; null for the user's own (macOS, Linux) and for an
   * agent's tab. */
  shell: Shell | null;
  /** An administrator's shell (Windows, through sudo): no record puts it back. */
  elevated: boolean;
  /** Opened by a board card's moment, not by the user: it takes neither the view nor the keyboard. */
  unasked: boolean;
  /** The id of the Claude account the tab runs with (its `claude` uses it, a shell tab's too);
   * null for the main one. Another account's tab shows its name beside the tab's. */
  account: string | null;
  /** Pinned by the user: first in the row, its mark alone, closed from its menu only. */
  pinned: boolean;
  /** Its agent's session rests (core/rest.rs): its process was ended to free memory while it
   * idled unseen, and the first key starts it again; `waking` while it does. Absent otherwise. */
  rest?: "resting" | "waking";
  /** Opened over the team radio, by this agent's session (`tab_open`): the tab shows the radio's
   * mark in that agent's colour in place of its own. Absent for every other tab; in no record. */
  by?: Agent;
  /** What the program in it last said of itself over OSC 7501 (core `ProgramView`): shown, never
   * acted on (`tabReports.ts`). Absent when it said nothing, took it back or gave the terminal back
   * to the shell. */
  program?: ProgramReport;
  /** Windows: its agent's first job, held until the agent can take it (`held`: longer than a start
   * takes, or beside what the user typed), or in its input for the user's Return
   * (core/first_job.rs). */
  first?: "waiting" | "held" | "pasted";
};

/** A program's word of itself in a tab (OSC 7501): `kind` with `blocked` alone; `agent` the one
 * whose name it gave itself; `at` when Pitwall heard it (ms). */
export type ProgramReport = { state: "idle" | "working" | "blocked" | "done"; kind?: "permission" | "question"; agent: Agent; at: number };

/** A shell a new terminal can start, by the core's word for it (core/shells.rs): Windows' three,
 * then macOS' and Linux'. */
export type Shell = "cmd" | "powershell" | "pwsh" | "zsh" | "bash" | "fish" | "sh";

/** A shell picked from "+" (or a split's menu): which, and whether an administrator's. */
export type ShellChoice = { shell: Shell; elevated: boolean };

/** The shells "+" offers and, on Windows, where an administrator's opens: in a tab (sudo runs
 * inline) or in a window of its own. Elsewhere `own` is the user's login shell by its program's
 * name, which a new tab opens, and `shells` the others. */
export type TerminalShells = { shells: Shell[]; elevate: "inline" | "window" | null; own: string | null };

/** What came of opening a terminal: its tab; an administrator's shell in a window of its own; or
 * nothing, Windows' permission not given. */
export type TerminalOpened = { kind: "tab"; view: TerminalView } | { kind: "window" } | { kind: "denied" };

/** A pane of the terminal panel (a terminal, or empty), or panes side by side (`row`) or one under
 * the other (`col`), each taking its share of the room (core/layout.rs). */
export type PaneNodeCore = { kind: "pane"; terminal: number | null } | { kind: "split"; dir: "row" | "col"; sizes: number[]; kids: PaneNodeCore[] };

/** A project's panes as the core keeps them: `focus` and `zoom` name terminals; `rev` moves when
 * the core lays them itself (put back after a quit or an update). */
export type TerminalLayout = { tree: PaneNodeCore; focus: number | null; zoom: number | null; rev: number };

/** The projects folder in the snapshot: a project's view of it, and whether it is there. */
export type RootPlace = Project & { missing: boolean };

/** A subfolder of the projects folder. */
export type Folder = { name: string; path: string };

/** A session its usage limit cut: when, when the limit refills as its log says, and when it was
 * told to go on (ms). */
export type CutView = {
  agent: Agent;
  session: string;
  tab: number;
  path: string;
  at: number;
  resets?: number;
  /** Its agent goes on by itself at the refill: only another account is offered. */
  own?: boolean;
  due?: number;
};

export type Snapshot = {
  phoneTabs: Array<{ tab: number; writing: boolean; device: string }>;
  /** The canvases agents put up (core/canvas.rs), the oldest first; past ones stay 30 days. */
  canvases: CanvasView[];
  /** The canvases' window is there on this system. */
  canvasWindow: boolean;
  /** Tabs and chats can run on after Pitwall here; false: a quit ends them, and nothing offers more. */
  sessionsApart?: boolean;
  /** The sessions of the panel's tabs their usage limit cut (core/continues.rs). */
  cuts?: CutView[];
  /** Its place among the snapshots the core took: a window keeps the latest it has seen. */
  seq: number;
  projects: Project[];
  /** The projects folder as a place of the terminals' own (`core/root.rs`): no server, commands,
   * Git line or board, but its tabs and the agents that run in that very folder; null while it
   * isn't set or is a listed project. Never one of `projects`. */
  root?: RootPlace | null;
  running: number;
  waiting: number;
  crashed: number;
  crashUnseen: boolean;
  /** The Claude Code Notification hook is installed. */
  claudeHook: boolean;
  /** Installed, but older than the current hook set (which reports Claude's state instantly). */
  claudeHookOutdated: boolean;
  /** The board's file couldn't be written: changes to its cards last only while the app runs. */
  boardUnsaved: boolean;
  settings: Settings;
  /** The language to speak: Settings' choice, else the system's. */
  language: Language;
  /** The system's language, for the "System" choice in Settings. */
  systemLanguage: Language;
  /** What was open when Pitwall last quit, while it is still to be answered (Settings' `resume`
   * is `ask`); null otherwise. */
  resume: ResumeOffer | null;
  /** This version's notes haven't been shown yet (after an update). */
  whatsNew: boolean;
  /** Administrator's tabs the last quit or update had open, which nothing puts back, until the
   * terminal panel has said so (`admin_not_restored_seen`). */
  adminNotRestored?: number;
  /** Projects that appeared in the projects folder, offered under the list. */
  suggestions: Candidate[];
  /** It is quiet now (a period the user started, or the quiet hours); null otherwise. */
  quiet: Quiet | null;
  /** The calendar's meetings coming up or under way, while the Overview shows them; none from an
   * older core. */
  meetings?: Meeting[];
  /** What the user wasn't told meanwhile, newest first. */
  missed: Missed[];
  /** How many calls came over the team radio: when it moves, a session's calls are asked for again. */
  radioCalls?: number;
  /** Every agent, whether on or not, in the core's order (lib/agents). */
  agents: AgentInfo[];
  /** When the latest event of Codex's hook came, to the minute: Settings' "Last event". */
  codexHeard?: number;
  /** When the latest event of Claude's hook came, to the minute: Settings' "Last event". */
  claudeHeard?: number;
  /** Since when a turn Claude Code calls under way has gone on with nothing of it from the hook,
   * once that is ten minutes: the hook may not run. */
  claudeQuiet?: number;
  /** ClickUp's token is kept, and whether ClickUp turned it down (lib/clickup); nothing else of it. */
  clickup?: { connected: boolean; refused: boolean };
  /** Whether Bitbucket and GitHub are there to be read (core/hosts.rs); none from an older core. */
  /** `reading`: a host is there and its first full round isn't over (core/hosts.rs). */
  hosts?: { bitbucket: boolean; github: boolean; reading?: boolean };
  /** What they said of each project read: its pull request, its newest run, the reviews asked. */
  code?: CodeView[];
  /** Posta's counts (core/mail): null while it is off; none from an older core. */
  mail?: MailSummary | null;
  /** Google Chat's counts (core/gchat): null while it is off; none from an older core. */
  gchat?: GChatSummary | null;
  /** Delta: its chat, the card waiting on the user, why it can't run and what changed for it (told
   * once); the default while it is off. None from an older core. */
  assistant?: AssistantView;
};

/* ---------- Delta, the assistant (core/assistant.rs, core/radio/pilot_tools.rs) ---------- */

/** What each kind of Delta's acts may do: ask first (its card), do it by itself, or nothing. */
export type AssistantAllowWord = "ask" | "self" | "off";
export type AssistantGroup = "tabs" | "servers" | "board" | "laps" | "app";

export type AssistantSettings = {
  on: boolean;
  /** One of the agents; a newer Pitwall's word for one this version doesn't know is kept as it
   * is, and Delta waits for an agent to be picked (`AssistantSettings::agent` in the core). */
  agent: Agent | (string & {});
  /** The account it runs with, by id; none, the main one. */
  account?: string | null;
  /** Claude's model alias / Codex's model id; none, the agent's own default. */
  model?: string | null;
  codexModel?: string | null;
  allow: Record<AssistantGroup, AssistantAllowWord>;
  /** What of the integrations it may read (Settings › Asistan › Entegrasyonlar), each off until
   * the user turns it on and read only while the integration itself is on too. */
  reads: AssistantReads;
  /** The user's own words under Pitwall's instructions (4,000 characters at most). */
  prompt: string;
  voice: boolean;
  /** A conversation lasts the day, or until the user starts a new one. */
  keep: "day" | "always";
  /** The bar's voice messages, kept apart from the chat's (Settings › Asistan › Sesli mesaj; as
   * `ChatSettings`' four): Pitwall's model, whether the text goes by itself, the wait and the language. */
  voiceModel: VoiceModel;
  voiceSend: boolean;
  voiceDelay: number;
  voiceLanguage: string;
  /** The morning brief: whether it goes, and its time of day ("HH:MM", this Mac's clock). */
  brief: { on: boolean; at: string };
};

export type AssistantReads = { clickup: boolean; calendar: boolean; mail: boolean; gchat: boolean };
/** Delta's own spend (Settings › Asistan › Harcama, `core::AssistantCost`): today's and the last
 * seven days' tokens and API-equivalent cost, in USD. */
export type AssistantCost = { today: { tokens: number; cost: number }; week: { tokens: number; cost: number } };

/** One act of Delta's card: the radio tool, its kind, the project (name and path) and its line. */
/** One act of Delta's card; `detail`, what it runs as Pitwall reads it from the act. */
/** An argument of an act the user may correct on Delta's card (core/assistant/edit.rs): its words
 * now, whether it takes lines, and its room. */
export type EditField = { key: string; value: string; long: boolean; max: number };
export type ProposalItem = { tool: string; group: AssistantGroup; project: string; path: string; label: string; detail: string; edits: EditField[] };
export type Proposal = { id: number; title: string; items: ProposalItem[]; at: number };
/** The user's words for one argument of the act at `at` on Delta's card. */
export type CardEdit = { at: number; key: string; value: string };

/** Where a tab Delta follows stands (core/assistant/watch.rs). */
export type WatchStand = "starting" | "working" | "permission" | "asking" | "idle" | "ended";
/** A tab Delta opened and follows until its agent is done or asks: the bar's "Takipte" box. */
export type WatchView = { tab: number; name: string; project: string; agent: Agent; stand: WatchStand; tool: string | null; since: number };
/** The last card's undo, while it lasts (core/assistant/undo.rs). */
export type UndoView = { card: number; until: number };

export type AssistantView = {
  tab: number | null;
  proposal: Proposal | null;
  /** `folder`: no projects folder; `agent`: its agent is off. */
  problem: "folder" | "agent" | null;
  /** Told once: its account was removed (`account`), its agent turned off (`agent`). */
  notice: "account" | "agent" | null;
  /** The tabs Delta follows, each as it stands. */
  watch: WatchView[];
  /** The last card's undo, while it lasts. */
  undo: UndoView | null;
};

/** One of Delta's conversations in the bar's list (`core::AssistantPast`): its session, its name as
 * its agent keeps it, when its last message was (ms), the day it began on (the local midnight, ms)
 * and whether it is the one open. */
export type AssistantPast = { session: string; title: string | null; at: number | null; day: number; open: boolean };

/** What runs with an account, for the dialog that removes it: Delta, and the laps' jobs by name. */
export type AccountUses = { assistant: boolean; laps: string[] };

/* ---------- First run and the projects folder (discover_projects, add_projects) ---------- */

/** A folder of the projects folder that could be a project: it has the dev script. `kind`: what
 * it is built with, a proper name ("Laravel + Vite", "Next", "Vite"…); `changedAt`: when it was
 * last worked on (ms), null when that can't be told; `listed`: already in Pitwall. */
export type Candidate = { path: string; name: string; kind: string; changedAt: number | null; listed: boolean };

/** The projects folder looked through. `dir` null: none is set; `folders`: how many subfolders
 * it has in all. */
export type Discovery = { dir: string | null; folders: number; candidates: Candidate[] };

/* ---------- What's new (whats_new) ---------- */

/** One thing this version brought, in the language shown: something new, or a fix. */
export type ReleaseNote = { kind: "new" | "fix"; title: string; body: string | null };

/** This version's notes, written for each release in every language (src/whats-new.json).
 * `pending`: they haven't been shown yet; `date`: the release's day (`YYYY-MM-DD`), when it has
 * one. No `notes`: there are none for this build, and nothing is to be shown or offered. */
export type WhatsNew = { current: string; date: string | null; pending: boolean; notes: ReleaseNote[] };

/* ---------- Resume: what was open at the last quit (snapshot.resume) ---------- */

/** One project of the last quit: its dev server ran, the commands that ran (their names), and
 * how many terminal tabs it had. */
export type ResumeProject = { path: string; name: string; server: boolean; commands: string[]; terminals: number };

/** What was open when Pitwall last quit (`quitAt`, ms). */
export type ResumeOffer = { quitAt: number; projects: ResumeProject[] };

/* ---------- Backup and moved folders (backup_*, missing_projects, rehome_project) ---------- */

/** What a backup takes, or an import puts back. */
export type BackupParts = { settings: boolean; projects: boolean; board: boolean; activity: boolean; laps: boolean };

/** A backup file just picked: what it holds. `app`: the version that wrote it. A part that is
 * missing from the file is 0 or false. */
export type BackupInfo = {
  file: string;
  createdAt: number;
  app: string;
  settings: boolean;
  /** Listed projects, starred or not. */
  projects: number;
  commands: number;
  links: number;
  teams: number;
  /** The projects part holds something to put back: listed projects, their order, a project's
   * settings or a team. */
  hasProjects: boolean;
  cards: number;
  images: number;
  /** Days of the timeline. */
  days: number;
  /** The laps' jobs (Turlar) it holds. */
  laps: number;
};

/** What an import put back. `laps`: the laps' jobs it wrote, each paused. */
export type ImportReport = { projects: number; cards: number; days: number; settings: boolean; laps: number };

/** A project whose folder is gone, and what Pitwall still keeps for it. */
export type MissingProject = { path: string; name: string; commands: number; links: number; cards: number; listed: boolean };

/** A stretch of the day; Claude's name their session. */
export type DaySpan = { start: number; end: number; session?: string };

/** A Claude session's part in the day: when, how long it worked and waited on you, its turns. */
export type DaySession = { id: string; agent: Agent; title: string | null; start: number; end: number; work: number; wait: number; turns: number };

export type DayCommit = { at: number; subject: string };

export type DayCommand = { name: string; runs: number; failed: number };

/** An agent's tokens in a day, and the share of its week's limit the day took, in percent: null when
 * it isn't known (the limit wasn't read that day, or only after most of its use). `estimated`: the
 * limit was first read after some of that use, which was worked out from the tokens or, on an
 * `undivided` day, left out. `undivided`: another account of the agent is known to have worked that
 * day too, so the share isn't split by project; a day an older Pitwall wrote doesn't say. */
export type DaySpend = {
  tokens: number;
  week: number | null;
  estimated: boolean;
  undivided?: boolean;
  /** The day's count as it stood through the day, `[t, tokens]` (ms, the day's tokens until then),
   * oldest first: each time it was written down and today's last look. What was used while Pitwall
   * was closed is in the first count after it. Absent from an older core. */
  samples?: Array<[number, number]>;
};

/** A project's part of them; `week` null on a day another account of the agent was at work too,
 * whose tokens can't be told apart, though the day has its share. `cost`: its API-equivalent cost in USD, absent when no model it used
 * has a price, for a day written down before it was kept, and from an older core. */
export type ProjectSpend = { tokens: number; week: number | null; cost?: number };

export type DayProject = {
  path: string;
  name: string;
  work: DaySpan[];
  wait: DaySpan[];
  server: DaySpan[];
  crashes: number[];
  sessions: DaySession[];
  commits: DayCommit[];
  commands: DayCommand[];
  /** Null when nothing is known of its tokens that day. */
  spend: ProjectSpend | null;
  /** Codex's, the same way; absent for a day Codex wasn't counted. */
  codexSpend?: ProjectSpend;
};

/** One day: what Pitwall wrote down while it ran, and the commits made; its tokens, null for a day
 * before they were written down. */
export type DaySummary = { date: string; start: number; end: number; today: boolean; now: number; projects: DayProject[]; spend: DaySpend | null; codexSpend?: DaySpend };

/** What a CSV export of a stretch of days would hold (core/export.rs): the days asked for, cut to
 * those there can be records of (`oldest` the earliest), and the file's column heads. */
export type ExportPreview = { from: string; to: string; oldest: string; projects: number; rows: number; columns: string[] };

/* ---------- Fuel: Claude's plan limits (src-tauri/src/usage.rs) and today's spend (spend.rs) ---------- */

/** One limit. `five_hour` is the session, `seven_day` the week across models; then each model's
 * week (`seven_day_opus`, `seven_day_sonnet`…) and others the API adds. */
export type UsageWindow = {
  id: string;
  /** The model's name as the API writes it ("Fable 5"), for limits from its `limits` list. */
  name: string | null;
  /** Percent used, 0–100; above 100 when over the limit. */
  used: number;
  /** In ms; null while the window hasn't started. */
  resetsAt: number | null;
};

/** Extra Usage, the pay-as-you-go spend past the plan's limits; amounts in the currency's main unit. */
export type UsageExtra = {
  enabled: boolean;
  /** Spent this month. */
  usedCredits: number;
  /** The monthly cap; null without one. */
  monthlyLimit: number | null;
  /** Percent of the cap spent; null without a cap. */
  used: number | null;
  /** ISO 4217, e.g. `USD`. */
  currency: string | null;
};

export type UsageError = "network" | "timeout" | "forbidden" | "server" | "http" | "badResponse" | "credentials" | "keychain" | "agy" | "agyAnswer";

export type UsageState = {
  status: "ready" | "loading" | "signedOut" | "expired" | "rateLimited" | "error";
  /** The last good reading, kept through later failures. */
  usage: { windows: UsageWindow[]; extra: UsageExtra | null } | null;
  /** The plan Claude Code signed in with: `Pro`, `Max 5x`, `Team`… */
  plan: string | null;
  /** When `usage` was read, in ms. */
  fetchedAt: number | null;
  /** While rate limited: when the core asks again, in ms. */
  retryAt: number | null;
  /** With `error`: what went wrong. */
  error: UsageError | null;
};

export type TokenCounts = { input: number; output: number; cacheWrite: number; cacheRead: number; total: number };

/** Today's tokens from Claude Code's logs, priced as the API would charge them. */
export type SpendToday = {
  /** `YYYY-MM-DD`, local. */
  date: string;
  tokens: TokenCounts;
  /** Priced models only. */
  costUsd: number;
  /** The costliest first. */
  models: Array<{ model: string; tokens: TokenCounts; costUsd: number; priced: boolean }>;
  /** Used today without a known price: their tokens count, their cost doesn't. */
  unpricedModels: string[];
};

/** A Claude account (Settings › Claude › Accounts, the Fuel page's account panel). */
export type ClaudeAccount = {
  /** "main" for the main account. */
  id: string;
  /** The name the user gave it; null for the main account while it has none: shown as
   * t("accounts.main"). */
  name: string | null;
  main: boolean;
  /** Its folder as the user reads it: "~/.claude", "~/.claude-kisisel". */
  dir: string;
  /** Uses the main account's settings (CLAUDE.md, settings and hooks, skills, agents, commands,
   * plugins) through links in its folder. Always false for the main one. */
  shared: boolean;
  /** Its MCP servers are brought level with the main account's when it is switched to. Always
   * false for the main one. */
  sync: boolean;
  /** New Claude sessions Pitwall starts use it. Exactly one account is in use. */
  inUse: boolean;
  /** Its folder is gone: it can't be picked (shown disabled, "folder not found"). */
  missing: boolean;
  /** Its plan limits as last read, the same shape as Fuel's `limits` (status, usage, plan...). */
  limits: UsageState;
  /** Claude sessions running with it now. */
  running: number;
  /** Its sessions' logs are kept apart from the main account's (its folder has a `projects` of its
   * own): no session moves to it or from it. Claude's alone; absent otherwise. */
  apart?: boolean;
  /** Where Pitwall's hook stands in its home: a Codex account's other than the main one alone
   * (the main home's is the hook card). `waiting`: Codex runs it once the user trusts it there
   * (`/hooks`). */
  hook?: "missing" | "waiting" | "working";
};

/** One MCP server of a sync between the main account and another, by its name only. */
export type SyncServer = {
  name: string;
  /** synced: brought over now; same: already the same; missing: the main account has it and
   * this one doesn't, or differently (a plan, before syncing); login: brought over or the same,
   * but a remote server that may ask for its sign-in in Claude (`/mcp`); onlyHere: only this
   * account has it (left alone); failed: couldn't be brought over. */
  state: "synced" | "same" | "missing" | "login" | "onlyHere" | "failed";
};
export type SyncReport = { servers: SyncServer[] };

/** An account being added, as its sign-in goes (event `account-login`, one at a time). */
export type AccountLogin =
  /** The browser was asked to open; `url`: the sign-in page, for "Open in browser" when it didn't
   * (null until Claude printed it). */
  | { state: "waiting"; url: string | null }
  /** Added: the account's id, and what Pitwall set up for it. `hooks` shared: through the main
   * account's settings; none: the main account has no Pitwall hooks either. `mcp`: null when its
   * sync is off. */
  | { state: "done"; id: string; hooks: "shared" | "installed" | "failed" | "none"; radio: "added" | "failed" | "off"; mcp: SyncReport | null }
  /** closed: the sign-in ended before it was done; cli: Claude Code wasn't found. */
  | { state: "failed"; reason: "closed" | "cli" | "error"; error: string | null };

/** An account's MCP servers brought level with the main account's (event `account-sync`). */
export type AccountSync =
  | { id: string; state: "syncing" }
  | { id: string; state: "done"; report: SyncReport }
  /** Some server failed. */
  | { id: string; state: "failed"; report: SyncReport }
  /** Its sync is off and the main account has servers it hasn't. */
  | { id: string; state: "differs"; report: SyncReport };

/** When a Claude account's claude.ai sign-in ends, as Claude Code says it (`claude_login_ends`).
 * `loggedIn`: null when it didn't say; `endsAt` (ms): null for another kind of sign-in. */
export type LoginEnd = { id: string; loggedIn: boolean | null; endsAt: number | null };

/** An account's sign-in renewed (event `account-renew`, one at a time). */
export type AccountRenew =
  /** The browser was asked to open; `url`: the sign-in page, once Claude printed it. */
  | { state: "waiting"; url: string | null }
  | { state: "done"; id: string }
  /** closed: the sign-in ended before it was done; cli: Claude Code wasn't found. */
  | { state: "failed"; reason: "closed" | "cli"; error: string | null };

/** The Fuel page's data, pushed to the main window and the popover as `fuel`. `limits`: the
 * account in use's; `accounts`: the main one first, then the added ones in the order added. */
export type Fuel = { limits: UsageState; today: SpendToday | null; accounts: ClaudeAccount[] };

/* ---------- The Garage's Disk tab (disk_state, event `disk`) ---------- */

/** How a folder comes back: with the next build, by its packages' `command` (`garage`: the Garage
 * runs that one for the project), by itself, or from the project's build script. */
export type DiskWay = { kind: "build" } | { kind: "install"; command: string; ecosystem: string; garage: boolean } | { kind: "itself" } | { kind: "script" };

/** Why a folder isn't deleted. `name`: another project's, or a program's. */
export type DiskLock =
  | { why: "link" | "noLockFile" | "notCargo" | "tracked" | "notIgnored" | "gitUnknown" | "repository" | "mounted" | "unreadable" | "gone" }
  | { why: "linkedFrom" | "holds" | "process"; name: string }
  | { why: "server" | "command" | "editor" | "processUnknown"; name: string | null };

/** One folder that can be made again. `id`: what tells this very folder and its
 * `path`, what a clean-up is asked with; `folder`:
 * where it is in the project; `size` null until measured; `leftover`: what an interrupted clean-up
 * left. */
export type DiskFolder = {
  id: string;
  path: string;
  project: string;
  name: string;
  folder: string;
  kind: "target" | "nodeModules" | "vendor" | "cache" | "output";
  way: DiskWay;
  size: number | null;
  changed: number;
  leftover: boolean;
  lock: DiskLock | null;
};

/** What is only shown; `recent`: how much of an agent's session logs is from the last 28 days. */
export type DiskShown = { kind: "claude" | "codex" | "logs" | "venv" | "shared"; name: string | null; path: string; size: number | null; recent: number };

export type DiskEnd = DiskFolder & { end: "cleaned" | "partly" | "failed" | "kept" };

/** `cleaning`: the folders still to go while a clean-up runs; `done`: the last one, `freed` what
 * the disk really gained. */
export type DiskState = {
  measuring: boolean;
  cleaning: string[] | null;
  measuredAt: number | null;
  volume: { free: number; total: number } | null;
  folders: DiskFolder[];
  shown: DiskShown[];
  done: { ends: DiskEnd[]; before: number; freed: number; at: number } | null;
};

/* ---------- Dependencies: lock files against what is installed (deps_state, event `deps`) ---------- */

/** A package whose installed version isn't the locked one; `installed` null: missing, `locked`
 * null: installed but no longer locked. */
export type DepPackage = { name: string; locked: string | null; installed: string | null };

/** One package manager's check. `ecosystem`: the language it belongs to (`npm`, `composer`,
 * `python`, `ruby`, `dotnet`, …); `manager`: the tool (`pnpm`, `uv`, `bundler`, …). `unknown`: no
 * lock file to compare with (not watched); `differing`: how many packages differ (`packages` may
 * list fewer). `installCommand`: what an install runs, null for a manager that resolves at build
 * time (nothing to install); `canScan`: it has an `outdated`/`audit` to run; `tool`: whether the
 * manager itself was found on this machine. */
export type DepCheck = {
  ecosystem: string;
  manager: string;
  state: "ok" | "install" | "unknown";
  packages: DepPackage[];
  differing: number;
  installCommand: string | null;
  canScan: boolean;
  tool: "ok" | "missing";
};

/** What the project asks of a runtime (`node`, `php`, `python`, …), what is active, and whether
 * it satisfies it (null: can't tell). */
export type DepRuntime = { name: string; required: string | null; active: string | null; ok: boolean | null };

/** The last `outdated`/`audit` run (network, on request only); counts null when it didn't get them. */
export type DepScan = { at: number; outdated: number | null; vulnerable: number | null; error: "offline" | "timeout" | "failed" | null; running: boolean };

/** A package an outdated report lists: the version installed, the newest the project's
 * constraint allows (where the manager tells) and the newest there is. */
export type DepOutdated = { name: string; installed: string | null; wanted: string | null; latest: string | null };

/** One advisory against a package, as far as the manager's audit tells. `direct`: the project
 * asks for the package itself; `affected`: the versions it is in, as the advisory writes them;
 * `via`: the vulnerable packages it comes with, for one with no advisory of its own; `fix`: what
 * fixes it, as the audit writes it (the patched versions, or the package to install);
 * `fixable`: the manager can fix it itself, null where the audit doesn't say. */
export type DepAdvisory = {
  package: string;
  installed: string | null;
  severity: "critical" | "high" | "moderate" | "low" | "info" | null;
  direct: boolean | null;
  title: string | null;
  url: string | null;
  affected: string | null;
  via: string | null;
  fix: string | null;
  fixable: boolean | null;
};

/** What a scan's counts are of (`deps_scan_details`, asked for when shown): the lists the scan
 * kept, at most 300 of each. A part is null when its command didn't run or gave no list. */
export type DepScanDetails = { outdated: DepOutdated[] | null; advisories: DepAdvisory[] | null };

/** One migration tool's (`laravel`, `django`, `rails`, `prisma`, …) migrations as the project's
 * database reports them (read-only; the tool connects, Pitwall never reads credentials).
 * `command`: what a migrate runs; `pending`: the names still to run, kept from the last good read
 * when a later one fails; `error`: why the last read got no list; `at`: when it was read;
 * `running`: a read is in flight; `database`: where the migrations would go, when known. */
export type DepMigrations = {
  tool: string;
  command: string;
  pending: string[];
  error: "unreachable" | "noTable" | "timeout" | "failed" | "toolMissing" | "noEnvironment" | null;
  at: number;
  running: boolean;
  database: { connection: string | null; name: string | null } | null;
};

/** One listed project's dependencies. `migrations`: one per migration tool found, usually none or
 * one; `scans`: by ecosystem. */
export type DepReport = {
  path: string;
  checks: DepCheck[];
  runtimes: DepRuntime[];
  migrations: DepMigrations[];
  framework: { name: string; version: string } | null;
  scans: Record<string, DepScan>;
  checkedAt: number;
  /** The ecosystem whose install runs now, if any. */
  installing: string | null;
};

/* ---------- Sessions: every Claude Code session today, live (claude_sessions, event `sessions`) ---------- */

/**
 * Where a session runs: one of Pitwall's own terminals (its id), a VS Code window's Claude Code
 * tab or terminal (the window's name), a terminal app (`iTerm2`, `Ghostty`… from an allowlist;
 * null when not named), something else (`entrypoint`: `sdk-ts`, `claude-desktop`…), or unknown
 * (no sessions folder, no process table: Windows).
 */
export type SessionOrigin =
  | { kind: "pitwall"; terminal: number }
  | { kind: "vscodeTab"; window: string }
  | { kind: "vscodeTerminal"; window: string }
  | { kind: "terminal"; app: string | null }
  /** `claude-vscode`: a Claude Code tab in an editor window without the extension. */
  | { kind: "other"; entrypoint: string | null }
  /** A Codex chat of Pitwall's that holds it no more: where it ran. */
  | { kind: "chat" }
  | { kind: "unknown" };

/** A stretch of a session's day: Claude working, or waiting on you. */
export type SessionSpan = { start: number; end: number; kind: "work" | "wait" };

export type SessionRow = {
  /** The session id (its log's name, a UUID). */
  id: string;
  /** The agent it is a session of. */
  agent: Agent;
  /** The listed project it runs in; null for a folder outside the listed projects. */
  path: string | null;
  /** The folder it runs in. */
  folder: string;
  /** The project's name, or the folder's. */
  project: string;
  /** Its name (`custom-title`, else `ai-title`); never message text. */
  title: string | null;
  /** `idle`: open, nothing going on and nothing unseen; `ended`: its process is gone. */
  phase: "working" | "waiting" | "idle" | "ended";
  /** While waiting: on what, since when (a permission wait the hook didn't name has no `tool`). */
  turn: Turn | null;
  /** A permission wait: the tool's name (`Bash`); never its input. */
  tool: string | null;
  /** In this phase since (an ended one: when it ended); null when not known. */
  since: number | null;
  /** Its process runs; null when that can't be told. */
  running: boolean | null;
  origin: SessionOrigin;
  /** Its part in today: time worked and waited on you, turns, and when; listed projects only. */
  today: { work: number; wait: number; turns: number; spans: SessionSpan[] } | null;
  /** Today's tokens (subagents' included), priced as the API would; `priced`: every model had a price. */
  spend: { tokens: TokenCounts; costUsd: number; priced: boolean; models: string[] } | null;
  /** Subagents it ran today. */
  subagents: number;
  /** Its process was ended to free memory while it idled in a Pitwall tab, which starts it again
   * (core/rest.rs); it counts as running and idle. Absent otherwise. */
  resting?: boolean;
  /** Its turn is over and work it left runs on (core `claude::Background`). Absent otherwise. */
  background?: Background;
};

/** Work a session left running once its turn was over (core `claude::Background`), since when:
 * a background command of its (`shell`: Claude Code doesn't say how many), subagents it left at
 * work (as many as the hook heard), or the tasks a chat's CLI lists. */
export type Background = { kind: "shell"; since: number } | { kind: "agents" | "tasks"; since: number; count: number };

/**
 * The Sessions page, its rows in the core's order (waiting, working oldest first, idle, ended
 * newest first). `hook`: Claude Code's hook is installed (live state, permission waits);
 * `unlisted`: the rows in folders outside the listed projects (`path` null). Sent as `sessions`
 * to the main window once the page has asked for it, while the window is on screen; times that
 * only grow (today's) come again at most every 30 s.
 */
export type SessionsView = { now: number; hook: boolean; sessions: SessionRow[]; unlisted: number };

/** A session in the terminal's history (`claude_past`): its name and when it was last heard of. */
export type PastSession = { id: string; agent: Agent; title: string | null; at: number | null };

/** What a click on a session in the terminal's history did (`resume_claude`): its tab shown, brought
 * up where it runs, opened again in a new tab; no log of it in the project's folder, or no telling
 * whether it still runs (left alone). */
export type Resumed = "shown" | "elsewhere" | "opened" | "missing" | "unsure";

/* ---------- Board: cards of work per project, given to Claude (board_state, event `board`) ---------- */

/** Up next, with Claude, to review, done. */
export type BoardColumn = "queued" | "claude" | "review" | "done";

/**
 * A card: a piece of work written for a project. Its place in its column is its place among the
 * project's cards there, in the board's order. `session` and `terminal`: the Claude session it was
 * given to (the core links it), and the Pitwall terminal that runs it; times in ms. `images`: those
 * pasted into its note, `[Image #n]` in its text.
 */
export type Card = {
  id: string;
  path: string;
  title: string;
  note: string;
  column: BoardColumn;
  createdAt: number;
  movedAt: number;
  session: string | null;
  terminal: number | null;
  givenAt: number | null;
  images: CardImage[];
  /** The model and the mode its last new session was started with; unset before the first. */
  start?: ClaudeStart | null;
  /** Up next and told to wait: the core gives it at its moment. */
  schedule?: CardSchedule | null;
  /** Given to Codex, its session not found yet while Codex still runs in its tab (up to ten
   * minutes): starting, however long past the minute a session is otherwise looked for. */
  starting?: boolean;
  /** The agent whose session added it over the team radio; unset for a card the user wrote, or
   * changed and saved since. */
  by?: Agent | null;
  /** A session took it for itself over the radio: in review it stays there while that session works on. */
  taken?: boolean;
  /** The ClickUp task it is bound to (lib/clickup); unset: none. */
  clickup?: CardClickUp | null;
  /** A new ClickUp task being opened from it ("ClickUp'ta görev aç"): waiting its turn, on its
   * way, sent without a clear answer, or not there (lib/clickup); gone once it is bound. */
  clickupOpening?: ClickUpOpening | null;
  /** The mail it was made from (Posta's "Karta çevir", lib/mail): its account and Message-ID. */
  mail?: { account: string; messageId: string } | null;
  /** The word of the agent a newer Pitwall gave it to, which this one doesn't know: it isn't
   * given until an agent is picked for it (the arrow beside Give), and waits for no refill. */
  foreignAgent?: string | null;
};

/** A card's ClickUp task: its id, its list, its status as last read or written, when Pitwall last
 * wrote it, and the write that failed (`why`: a `ClickUpFailure` kind) until one goes through. */
export type CardClickUp = {
  id: string;
  list: string;
  listName: string;
  status: string;
  writtenAt?: number | null;
  failed?: { status: string; why: string } | null;
  /** Its due moment (ms) and priority (1 urgent, 2 high, 3 normal, 4 low), as last read. */
  due?: number | null;
  priority?: number | null;
  /** The card's images (by number) the task opened from it didn't take yet. */
  attachLeft?: number[];
  /** The fingerprint of the task's words as the card took them. */
  words?: string | null;
};

/** A task being opened from a card: the list it goes to, the name and status it went with, when,
 * and where it stands (`why`: a `ClickUpFailure` kind, `stopped` or `absent`, once failed). */
export type ClickUpOpening = {
  list: string;
  listName: string;
  name: string;
  status: string;
  at: number;
  state: "waiting" | "sending" | "unsure" | "failed";
  why?: string | null;
  note: boolean;
  images: boolean;
  assign: boolean;
  /** ClickUp's id of the account that sent it, once sent. */
  by?: number;
};

/** An image a card holds: its number in the note, and what its file is. */
export type CardImage = { n: number; kind: "png" | "jpeg" | "gif" | "webp" };

/** An image pasted into a card's note, handed to the core with the card's text: its bytes as a
 * `data:` URL. */
export type NewImage = { n: number; data: string };

/* ---------- Update: the app's own new version (update_state, event `update`) ---------- */

/** The app's own update: what Settings › About and the sidebar's brand row show. */
export type UpdateView = {
  /** The installed version. */
  current: string;
  /** `off`: this build never asks (a dev run, no signing key). `available`: a new version exists
   *  but this install can't replace itself (a package manager's, a read-only place). */
  status: "off" | "idle" | "checking" | "downloading" | "ready" | "available" | "installing" | "failed";
  /** The new version: from `downloading` on, and with `available` and `failed`. */
  version: string | null;
  /** While `downloading`: bytes so far, and in all when the server said. */
  downloaded: number;
  total: number | null;
  /** When it last got an answer (ms since epoch). */
  checkedAt: number | null;
  /** The last ask got no answer (offline, GitHub down). Never a failure state of its own. */
  offline: boolean;
  /** With `failed`: `download` | `signature` | `install`. */
  error: string | null;
  /** A ready update is also installed when the app quits (not on Windows). */
  onQuit: boolean;
};

/** What a restart for the update would do to what is open; for the dialog. The terminal tabs and
 * chats whose holders are processes of their own run on through it, a turn at work or a command in
 * a shell too; any other tab (every one on Windows) is closed and opened again (`reopened`). */
export type RestartPlan = {
  /** Cut off for good. `admin`: an administrator's tab (Windows), which never comes back.
   *  `command`: a running one-off custom command. `claude`, `codex`: an agent's turn at work in a
   *  tab that is opened again; `shell`: a command running in one. `name` is the tab's or the
   *  command's name. */
  cut: Array<{ kind: "admin" | "command" | Agent | "shell"; project: string; name: string }>;
  /** Project names whose dev server is started again. */
  servers: string[];
  /** Project names of the Claude sessions in tabs and chats, which run on, one entry per session. */
  claude: string[];
  /** The same of Codex's sessions; absent with Claude alone. */
  codex?: string[];
  /** The projects of the Antigravity conversations, the same way. */
  antigravity?: string[];
  /** Tabs and chats, which run on, and in how many projects. */
  terminals: number;
  terminalProjects: number;
  /** The tabs closed and opened again, the same way; absent with none. */
  reopened?: { claude: string[]; codex?: string[]; antigravity?: string[]; terminals: number; terminalProjects: number };
};

/* ---------- The phone's channel (core/relay.rs: phone_config, phone_set) ---------- */

export type PhoneChannel = "ntfy" | "telegram" | "webhook";

/** The moment something may go to the phone: while the screen is locked, after five minutes
 *  without input (or locked), or whenever. */
export type PhoneWhen = "locked" | "idle" | "always";

/** The events offered, each with its box. */
export type PhoneEvents = { asked: boolean; permission: boolean; finished: boolean; crashed: boolean; fuel: boolean; card: boolean; lapDone: boolean; lapFailed: boolean; code?: boolean; mail?: boolean; night?: boolean };

/** The channel as Settings sends it. Each channel keeps its address while another is picked. */
export type PhoneConfig = {
  on: boolean;
  channel: PhoneChannel;
  ntfyServer: string;
  ntfyTopic: string;
  /** A new token; empty keeps the one stored. */
  telegramToken: string;
  telegramChat: string;
  webhookUrl: string;
  when: PhoneWhen;
  events: PhoneEvents;
};

/** The channel as the core holds it. */
export type PhoneView = Omit<PhoneConfig, "telegramToken"> & {
  /** A Telegram token is stored. The token itself never comes. */
  telegramToken: boolean;
  /** The moments this system can tell, in the order they are offered. */
  moments: PhoneWhen[];
  /** What a permission wait in the first listed project would send, word for word. */
  sample: string;
  /** Why the last message didn't arrive; null once one did. */
  failure: string | null;
};

/* ---------- Notifications: quiet, what was missed, muted projects (core/signals.rs) ---------- */

/** What happened, as the core names it. */
export type SignalKind =
  | "claude-asking"
  | "claude-permission"
  | "claude-finished"
  | "claude-long-turn"
  | "server-crashed"
  | "command-done"
  | "command-failed"
  | "deps-waiting"
  | "fuel-high"
  | "card-review"
  | "lap-done"
  | "lap-failed"
  /** A night shift is over (core/night.rs). */
  | "night-done"
  | "lap-full"
  /** A new version of Pitwall waits for the user; `detail` is its version. */
  | "update"
  /** The checkpoint's (core/hosts.rs): a run red or that couldn't start, back to green (`detail`:
   * the run's label), a review asked, the user's pull request approved or merged (`#id`). */
  | "run-failed"
  | "run-green"
  | "review-asked"
  | "pr-done"
  /** Posta's (core/mail): a new mail Settings › Integrations › Posta says to tell of; `detail` is
   * its sender's name. */
  | "mail-new"
  /** A message of the user's that didn't go, or may not have; `detail` is its first recipient. */
  | "mail-failed"
  | "task-comment"
  /** An agent put a canvas up (core/canvas.rs); `detail` is its title. */
  | "chat-message"
  | "chat-asked"
  | "canvas-ready";

/** Something the user wasn't told while it was quiet. `path` and `name` are empty for what is
 * about no project (the fuel alert); a lap's may be a folder no listed project holds, named by
 * its last part; `detail`: a permission's tool, a command's or a lap's name, the fuel alert's
 * line. */
export type Missed = { kind: SignalKind; path: string; name: string; detail: string | null; at: number; agent: Agent };

/** Quiet now: until when (ms; null: until it is switched off), and whether the quiet hours or a
 * meeting under way made it so (`meeting`: none from an older core). */
export type Quiet = { until: number | null; hours: boolean; meeting?: boolean };

/** Settings › Integrations › Takvim (core/calendar.rs): off until the user turns it on; the
 * calendars read by the system's ids (none: every one); the meetings on the Overview (on until
 * turned off); quiet while one is under way (off until turned on). */
export type CalendarSettings = { on: boolean; calendars?: string[]; overview: boolean; quiet: boolean };

/** A meeting coming up or under way (core/calendar.rs), without its link: "Katıl" asks the core
 * to open it by `id`. */
export type Meeting = { id: string; title: string; start: number; end: number; service: "meet" | "zoom" | "teams" };

/** Settings › Integrations › Takvim, asked of the system as the part opens: whether there are
 * calendars to read here (macOS), where it stands on Pitwall reading them, and the calendars. */
export type CalendarView = {
  supported: boolean;
  access: "allowed" | "notAsked" | "writeOnly" | "denied";
  calendars: Array<{ id: string; title: string; account: string }>;
};

/* ---------- Google Chat (core/gchat, lib/gchat) ---------- */

export type GChatNotify = "mentions" | "all" | "off";
export type GChatKind = "space" | "group" | "direct" | "app";
/** What a project's agents may do in a chat bound to it. */
export type GChatRight = "none" | "read" | "ask" | "send";
export type GChatBinding = { space: string; name: string; kind: GChatKind; agents: GChatRight };
export type GChatAccount = { name: string; address: string; user: string; scopes: string[] };
/** Settings › Integrations › Google Chat, as the settings keep it: no secret among them. */
export type GChatSettings = { on: boolean; account?: GChatAccount; ownClient: boolean; notify: GChatNotify; notifyText: boolean; overview: boolean; bar: boolean; everywhere?: GChatBinding[] };
export type GChatStand = "out" | "connecting" | "ok" | "offline" | "expired" | "refused";
/** Why something failed, as the core names it: never Google's own words. */
export type GChatProblem =
  | "off" | "signedOut" | "expired" | "token" | "setup" | "notEnabled" | "scope" | "auth" | "denied" | "limited" | "notFound" | "offline" | "timeout" | "server"
  | "tooLong" | "tooBig" | "keyring" | "noClient" | "cancelled" | "busy" | "refused" | "unsure" | "agent";
export type GChatSummary = {
  stand: GChatStand;
  /** Chats with something unread, the muted ones left out; of those, the ones that want the user. */
  unread: number;
  fresh: number;
  /** Messages of agents that wait for a yes. */
  asks: number;
};
/** `path`: a project's folder, or `*` for every project, those added later too (bonds.rs). */
export type GChatBound = GChatBinding & { path: string; project: string; there: boolean };
export type GChatView = {
  on: boolean;
  stand: GChatStand;
  problem?: GChatProblem;
  account?: GChatAccount;
  /** This build carries Pitwall's own Google client. */
  built: boolean;
  ownClient: boolean;
  client?: string;
  missing: string[];
  notify: GChatNotify;
  notifyText: boolean;
  overview: boolean;
  bar: boolean;
  syncedAt?: number;
  bound: GChatBound[];
};
export type GChatPerson = { user: string; name: string; email?: string; photo: boolean; app: boolean };
export type GChatPeople = Record<string, GChatPerson>;
export type GChatRow = {
  space: string;
  title: string;
  kind: GChatKind;
  emoji?: string;
  user?: string;
  people?: number;
  outside: boolean;
  threaded: boolean;
  offRecord: boolean;
  unread: number;
  namesMe: boolean;
  muted: boolean;
  setting?: string;
  at: number;
  last?: { user: string; mine: boolean; text: string; files: number };
  section?: string;
  projects: string[];
  /** Bound to every project. */
  everywhere?: boolean;
};
export type GChatStatus = { state: "active" | "away" | "dnd" | "idle"; until?: number | null; emoji?: string | null; text: string; wordsUntil?: number | null };
export type GChatStatusChange = { kind: "state"; to: "active" | "away" | "dnd"; seconds?: number } | { kind: "words"; emoji: string; text: string; seconds?: number } | { kind: "clear" };
export type GChatSection = { name: string; title: string; kind: string };
export type GChatSide = {
  stand: GChatStand;
  problem?: GChatProblem | null;
  me?: GChatPerson | null;
  rows: GChatRow[];
  /** The first list came. */
  listed: boolean;
  sections: GChatSection[];
  status?: GChatStatus | null;
  people: GChatPeople;
};
export type GChatFile = { name: string; kind: string; link?: string };
export type GChatReaction = { emoji: string; custom: boolean; title?: string; count: number; mine: boolean };
export type GChatQuote = { name: string; user: string; text: string; from?: string; files: number };
export type GChatLink = { kind: "drive" | "meet" | "calendar" | "chat" | "mail" | "web" | "gif"; url: string; title: string };
export type GChatPart =
  | { kind: "title"; text: string; sub: string }
  | { kind: "text"; text: string }
  | { kind: "row"; label: string; text: string; note: string; link: string | null }
  | { kind: "link"; text: string; url: string }
  | { kind: "picture"; url: string; alt: string }
  | { kind: "rule" };
export type GChatMsg = {
  name: string;
  thread: string;
  reply: boolean;
  user: string;
  app: boolean;
  mine: boolean;
  at: number;
  edited: boolean;
  deleted: boolean;
  text: string;
  files: GChatFile[];
  reactions: GChatReaction[];
  quote?: GChatQuote;
  links: GChatLink[];
  cards: GChatPart[];
  /** An agent wrote it through Pitwall. */
  agent?: Agent;
  namesMe: boolean;
  named: Record<string, string>;
  private: boolean;
};
export type GChatTalk = { space: string; msgs: GChatMsg[]; end: boolean; readAt: number; people: GChatPeople };
export type GChatFoundOne = { space: string; title: string; msg: GChatMsg };
export type GChatFound = { found: GChatFoundOne[]; next?: string; people: GChatPeople };
export type GChatHeld = { token: string; name: string; kind: string; size: number };
/** What was taken of the files picked, and the names of those that weren't (too big, unreadable). */
export type GChatTaken = { held: GChatHeld[]; left: string[] };
export type GChatCompose = { id: string; space: string; thread?: string; text: string; files: string[]; quote?: string; forward?: boolean };
export type GChatOut = { id: string; space: string; thread?: string; text: string; files: string[]; /** What it quotes; of a forward, `from` too. */ quote?: GChatQuote; at: number; state: "waiting" | "sending" | "failed"; problem?: GChatProblem; agent?: Agent };
export type GChatMember = { member: string; person: GChatPerson; role: "owner" | "manager" | "member"; invited: boolean; group: boolean; outside: boolean };
export type GChatInfo = {
  space: string;
  title: string;
  kind: GChatKind;
  emoji?: string;
  description: string;
  guidelines: string;
  threaded: boolean;
  offRecord: boolean;
  outside: boolean;
  url: string;
  members: GChatMember[];
  manages: boolean;
  setting?: string;
  muted: boolean;
  bound: GChatBound[];
};
export type GChatNewSpace = { id: string; name: string; description: string; emoji?: string; outside: boolean; announcements: boolean; people: string[] };
export type GChatEmoji = { name: string; title: string; picture?: string | null };
export type GChatDrive = { name: string; url: string; kind: string };
/** A message an agent asks to send (core/gchat/ask.rs). */
export type GChatAsk = {
  id: string;
  agent: Agent;
  path: string;
  project: string;
  card?: string;
  space: string;
  title: string;
  kind: GChatKind;
  thread?: string;
  under?: string;
  text: string;
  named: string[];
  emoji?: string;
  files: { name: string; kind: string; size: number }[];
  everyone: boolean;
  outside: boolean;
  always: boolean;
  at: number;
  until: number;
};
export type GChatAnswer = { kind: "send"; text?: string; always: boolean } | { kind: "refuse"; words: string };

/* ---------- Posta: the mail client (core/mail, lib/mail; docs/MAIL.md §5) ---------- */

/** Settings › Integrations › Posta, as the settings keep it: off until the user turns it on; the
 * accounts (what of them isn't secret, the core's own); the Overview's chip and the menu bar's count
 * (on until turned off); remote images (off until turned on); which new mail is told. */
export type MailSettings = {
  on: boolean;
  accounts?: Array<{ id: string; name?: string; address?: string; provider?: MailProvider; on?: boolean }>;
  overview: boolean;
  bar: boolean;
  remoteImages: boolean;
  notify: "mine" | "all" | "off";
};
export type MailProvider = "google" | "microsoft" | "imap";
export type MailProblem = "auth" | "noMailbox" | "expired" | "offline" | "tls" | "server" | "notFound" | "tooBig" | "noOAuth" | "cancelled" | "timeout" | "refused" | "keyring" | "busy" | "agent" | "noFolder";
export type MailAccountState = "connecting" | "ok" | "expired" | "auth" | "noMailbox" | "offline" | "off";
/** A server of an IMAP account: where it is and how it is reached. */
export type MailServer = { host: string; port: number; security: "tls" | "starttls" };

export type MailAccountView = {
  id: string;
  /** The user's own word for it: never sent. */
  name: string;
  /** The name recipients see beside the address; none sends the address alone. */
  sender?: string;
  address: string;
  provider: MailProvider;
  /** The account's own switch. */
  on: boolean;
  state: MailAccountState;
  problem?: MailProblem;
  /** INBOX UNSEEN (STATUS). */
  unread: number;
  /** ms */
  syncedAt?: number;
  imap?: MailServer;
  smtp?: MailServer;
  /** IMAP login name (imap provider only). */
  user?: string;
  signature: string;
  roles: { archive: boolean; sent: boolean; drafts: boolean; trash: boolean };
};
/** Snapshot.mail (null while off). */
export type MailSummary = {
  accounts: { id: string; name: string; state: MailAccountState; unread: number }[];
  /** "For you" unread (chip N, menu bar, popover). */
  fresh: number;
  /** Outbox items waiting/sending. */
  sending: number;
};
export type MailFolder = {
  account: string;
  path: string;
  name: string;
  role?: "inbox" | "sent" | "drafts" | "trash" | "archive" | "all" | "junk" | "flagged";
  depth: number;
  unread?: number;
  selectable: boolean;
};
export type MailScope =
  | { kind: "inbox" }
  | { kind: "sent" }
  | { kind: "drafts" }
  | { kind: "archive" }
  | { kind: "flagged" }
  | { kind: "folder"; account: string; path: string }
  | { kind: "project"; path: string };
export type MailAddr = { name: string; address: string };
export type MailItem = {
  /** Opaque: account + folder + uidvalidity + uid. */
  id: string;
  account: string;
  folder: string;
  from: MailAddr;
  to: MailAddr[];
  cc: MailAddr[];
  subject: string;
  snippet: string;
  /** ms */
  date: number;
  seen: boolean;
  flagged: boolean;
  answered: boolean;
  draft: boolean;
  attachments: boolean;
  bulk: boolean;
  /** A person's, a list's or newsletter's, or a machine's notice (the inbox's rows). */
  kind: "person" | "news" | "notice";
  /** How its list is left; the address stays in the core. */
  unsubscribe?: "post" | "mail" | "web";
  /** Its list was left in this run. */
  unsubscribed: boolean;
  toYou: boolean;
  /** Messages of its conversation among those loaded (1 = alone). */
  thread: number;
  /** The bound project's path. */
  project?: string;
  bind?: "thread" | "from" | "to" | "domain" | "subject";
  /** ≥2 projects tie. */
  clash?: string[];
};
export type MailList = { items: MailItem[]; partial: MailProblem[]; more: boolean };
export type MailAttachment = { index: number; name: string; mime: string; size: number };
export type MailBody = {
  item: MailItem;
  replyTo: MailAddr[];
  /** The thread a reply to it carries. */
  inReplyTo?: string;
  references?: string[];
  /** Raw HTML (lib/mailHtml cleans it); cid: parts already data URLs. */
  html?: string;
  text?: string;
  attachments: MailAttachment[];
  /** Others of the thread among loaded, oldest first. */
  conversation: MailItem[];
  /** Git-author suggestion. */
  suggest?: { path: string; name: string };
  /** Id of a board card bound to this mail. */
  card?: string;
};
export type MailDraft = {
  /** One per composer (crypto.randomUUID). */
  nonce: string;
  account: string;
  to: MailAddr[];
  cc: MailAddr[];
  bcc: MailAddr[];
  subject: string;
  markdown: string;
  /** The mail answered (threads In-Reply-To/References). */
  reply?: { id: string; all: boolean };
  /** The mail forwarded (its attachments go along). */
  forward?: string;
  /** From mail_attach_pick. */
  attachments: { token: string; name: string; size: number }[];
  /** The server draft it came from (replaced on save, deleted on send). */
  draftId?: string;
  /** The Message-ID the core gave it (a draft handed back from a failed send or an undo): sent back
   * unchanged, so a mail sent again is the same mail. */
  messageId?: string;
  /** The thread a server draft opened again answered, carried unchanged when the mail it answers
   * isn't held: a reply stays in its thread. */
  inReplyTo?: string;
  references?: string[];
  /** "Gönder ve arşivle": once it went, the conversation it answers is archived. */
  archive?: boolean;
};
/** A move (`mail_move`, `mail_archive`, `mail_trash`): how many went, and what takes them back;
 * `failed`, why an account's mail didn't move after another's did, and `kept`, the mail that stayed. */
export type MailMoveDone = { moved: number; undo?: string; failed?: MailProblem; kept?: string[] };
export type MailMoveTarget = { kind: "archive" } | { kind: "trash" } | { kind: "junk" } | { kind: "inbox" } | { kind: "folder"; path: string };
export type MailContact = { name: string; address: string; count: number; account: string };
export type MailDigest = { asks: { id: string; line: string }[]; info: { id: string; line: string }[] };
/** A waiting mail of the outbox that `mail_outbox_park` couldn't put into its server's Drafts (it
 * still waits), with why when the core knows. */
export type MailParkFailure = { nonce: string; problem?: MailProblem };
export type MailOutbox = {
  nonce: string;
  account: string;
  subject: string;
  /** The send moment, ms. */
  at: number;
  state: "waiting" | "sending" | "sent" | "failed";
  problem?: MailProblem;
  /** Sent and its conversation archived: what takes the archive back. */
  undo?: string;
};
export type MailRule = { kind: "from" | "domain" | "to" | "subject"; value: string };
/** Settings › Integrations › Posta (`mail_view`). */
export type MailView = {
  on: boolean;
  overview: boolean;
  bar: boolean;
  remoteImages: boolean;
  notify: "mine" | "all" | "off";
  /** Compiled in. */
  oauth: { google: boolean; microsoft: boolean };
  accounts: MailAccountView[];
  rules: { path: string; name: string; rules: MailRule[] }[];
  /** Conversation bonds kept. */
  bonds: number;
};
export type MailPreset = { provider: MailProvider; imap?: MailServer; smtp?: MailServer; note?: "appPassword" | "icloud" };

/** Settings › Notifications. Claude's own switch is `Settings.notify`. */
export type NotificationSettings = {
  serverCrashed: boolean;
  command: boolean;
  longTurn: boolean;
  /** After how many minutes one turn is told of; one of `LONG_TURN_MINUTES` (lib/quiet). */
  longTurnMinutes: number;
  deps: boolean;
  /** An agent put a canvas up; none from an older core. */
  canvas?: boolean;
  /** The muted projects' paths. */
  muted?: string[];
  /** Every day from `from` to `to` (`HH:MM`), when `on`. */
  quietHours: { on: boolean; from: string; to: string };
  /** While quiet, Claude's questions and permission prompts still come through. */
  questionsThrough: boolean;
  /** While quiet, the sounds are held too. */
  soundsToo: boolean;
};

/* ---------- The team radio: Claude Code asks Pitwall (radio_tools, radio_state, radio_set, radio_tool, radio_calls) ---------- */

/** The radio's own settings: on or off, and each tool's switch by the tool's name. */
export type RadioSettings = { on: boolean; tools: Record<string, boolean> };

/** One tool of the radio, as the core lists it: it `acts` or only reads. Its switch is the
 * settings' (`RadioSettings.tools`). */
export type RadioTool = { name: string; acts: boolean };

/** The radio as Claude Code has it. `missing`: Claude Code's CLI wasn't found. `sessions`: Claude
 * Code sessions with a line to Pitwall right now. */
export type RadioState = { status: "on" | "off"; missing: boolean; sessions: number };

/** What came of a call over the radio, for its session's list: the server as it was answered,
 * lines of output read, a card added, a note left on the session's card, a saved command run. */
export type RadioResult =
  | { kind: "status"; status: Status; port: number | null; issue: string | null }
  | { kind: "lines"; count: number }
  | { kind: "card"; title: string }
  | { kind: "noted" }
  | { kind: "ran"; name: string }
  // [seam A board results]
  | { kind: "listed"; count: number; title: string | null }
  | { kind: "edited"; title: string }
  | { kind: "moved"; title: string; column: BoardColumn }
  | { kind: "movedCards"; count: number; column: BoardColumn }
  | { kind: "deleted"; title: string }
  | { kind: "taken"; title: string; agent: Agent }
  // [seam B lap results]
  | { kind: "lapList"; count: number }
  | { kind: "lapRead"; name: string }
  | { kind: "lapAdded"; name: string; held: boolean }
  | { kind: "lapEdited"; name: string; held: boolean }
  | { kind: "lapPaused"; name: string; paused: boolean }
  | { kind: "lapDeleted"; name: string }
  // [seam C server and team results]
  | { kind: "stopped"; name: string; running: boolean }
  | { kind: "team"; count: number }
  | { kind: "fuel"; session: number | null; week: number | null }
  // [seam D tab results]
  | { kind: "tabs"; count: number }
  | { kind: "tabOpened"; name: string }
  | { kind: "tabsClosed"; count: number }
  | { kind: "tabsSent"; count: number }
  | { kind: "tabWoken"; name: string }
  | { kind: "tabWaited"; name: string }
  | { kind: "tabRead"; name: string }
  | { kind: "tabRenamed"; name: string }
  | { kind: "tabPinned"; name: string; pinned: boolean }
  | { kind: "tabAwake"; name: string; awake: boolean }
  | { kind: "pages"; count: number }
  | { kind: "chatList"; count: number }
  | { kind: "chatRead"; count: number; name: string }
  | { kind: "chatSent"; name: string }
  | { kind: "chatAsked"; name: string }
  | { kind: "canvasShown"; title: string }
  | { kind: "canvasAnswers"; count: number }
  | { kind: "chatList"; count: number }
  | { kind: "chatRead"; count: number; name: string }
  | { kind: "chatSent"; name: string }
  | { kind: "chatAsked"; name: string }
  | { kind: "refused" };

/** One call a session made over the radio. */
export type RadioCall = { at: number; tool: string; result: RadioResult };

/* ---------- The canvases: pages agents show, and the decisions they ask for (core/canvas.rs) ---------- */

/** Where a canvas's answer stands: for the user; held until a dialog closes or its session is up;
 * its session ended, or runs outside Pitwall; typed but not sent; not given; sent; put away
 * unanswered, still to be answered if the user comes back to it; a past one of an earlier run, its
 * page alone. */
export type CanvasStand = "waiting" | "dialog" | "starting" | "ended" | "away" | "unheard" | "typed" | "failed" | "sent" | "closed" | "past";

export type CanvasView = {
  id: string;
  title: string;
  project: string;
  projectName: string;
  agent: Agent;
  /** Its session's tab of the terminal panel, while there is one. */
  tab?: number;
  stand: CanvasStand;
  /** The user answered it. */
  answered: boolean;
  /** How many decisions it asks for. */
  questions: number;
  /** When it was last put up (ms). */
  at: number;
};

export type CanvasOption = { id: string; label: string; anchor?: string };
export type CanvasPick = string | string[] | boolean | number;
export type CanvasQuestion = {
  id: string;
  type: "single" | "yesno" | "multi" | "number" | "text";
  /** Its name in a few words; none from an agent that gave none. */
  title?: string;
  question: string;
  options?: CanvasOption[];
  recommended?: CanvasPick;
  unit?: string;
  min?: number;
  max?: number;
};

/** A canvas's page as its frame loads it, and when its file was last written (ms). */
export type CanvasPage = { id: string; url: string; stamp: number };
export type CanvasRefusal = "gone" | "notHtml" | "tooBig" | "unguarded";
export type CanvasOpened = { title: string; file: string; questions: CanvasQuestion[]; page: CanvasPage | null; refusal: CanvasRefusal | null };
export type CanvasDecision = { picks: Record<string, CanvasPick>; notes: Record<string, string>; free: string };

/* ---------- The chequered flag: what is still open (flag_state) ---------- */

/** A project with something of Git's left: `count` changes to commit, or commits to push, and since
 * when the oldest of them waits (ms), once it was read. */
export type FlagGit = { path: string; name: string; branch: string; count: number; since: number | null };

/** A Claude session that waits on you: with what (`tool`: a permission prompt's tool, by name
 * alone), and since when (ms). */
export type FlagWait = { path: string; name: string; session: string; agent: Agent; kind: Turn["kind"]; tool: string | null; since: number };

/** A project's cards in "To review". */
export type FlagReview = { path: string; name: string; cards: number };

/** A project's cards that wait for their moment: how many, and the earliest moment (ms); null
 * while one of them waits its turn in the refill's line. */
export type FlagScheduled = { path: string; name: string; cards: number; at: number | null };

/** A project's sessions told to go on once their limit refills: how many, and the first moment. */
export type FlagContinue = { path: string; name: string; sessions: number; at: number };

/** What still runs: the projects whose dev server does, the commands (each with its `project`'s
 * name), and whether some of it is being stopped right now. */
export type FlagRunning = { servers: Array<{ path: string; name: string }>; commands: Array<{ path: string; project: string; id: string; name: string }>; stopping: boolean };

/** What is still open, part by part; a part with nothing in it is empty. */
export type Flag = { commit: FlagGit[]; push: FlagGit[]; claude: FlagWait[]; review: FlagReview[]; scheduled: FlagScheduled[]; continues?: FlagContinue[]; running: FlagRunning; night?: FlagNight | null };

/** A night shift set or under way: the cards not finished, and the hour it gives until. */
export type FlagNight = { cards: number; ends: number };

/** The core's answer: what is open, and whether a quit was held and waits on the dialog. */
export type FlagState = { open: Flag; asked: boolean };

/* ---------- The command line: the `pitwall` command and pitwall:// links (cli_state, cli_install, cli_remove, cli_links, cli_copy_link) ---------- */

/** The `pitwall` command as Settings › General shows it. `unsupported`: not on this system.
 * `path`: where the command is, none while it isn't installed. */
export type CliState = { status: "ready" | "unsupported"; path: string | null };

/** What a `pitwall://` link asks for. */
export type LinkAction = "start" | "stop" | "restart" | "show";

/** How a session starts, as the core keeps it: no agent is Claude, no model is the agent's own
 * choice, no mode is normal. `model`/`mode` are Claude's, `codex` Codex's (lib/agentParts `kept`).
 * A model and a mode are words of the agent's own lists (`AgentInfo.models`, `AgentInfo.modes`). */
export type ClaudeStart = { agent?: Agent; model?: string; mode?: string; codex?: { model?: string; mode?: string }; agentStarts?: Record<string, { model?: string; mode?: string }> };

/** How a session is to start, as the window says it to the core (the core keeps only words of
 * the agent's lists): `model` null is the agent's own choice. `agent` is left out for one whose
 * starts are said without it (lib/agentParts `bare`: Claude). */
export type AgentStartChoice = { agent?: Agent; model: string | null; mode: string };

/** How a chat is to start (the empty panel's chat box; `ChatStart` in src-tauri/src/start.rs): the
 * model (null: Claude Code's own), a mode a chat starts in, the effort (null: Claude Code's own). */
export type ChatStartChoice = { model: string | null; mode: "default" | "acceptEdits" | "plan" | "auto"; effort: "low" | "medium" | "high" | "xhigh" | "max" | null };
/** A Codex chat's start (`start::CodexChatStart`): a model of Codex's list, one of its four modes,
 * an effort. */
export type CodexChatStartChoice = { agent: "codex"; model: string | null; mode: "readOnly" | "default" | "auto" | "plan"; effort: "low" | "medium" | "high" | "xhigh" | "max" | null };
/** An Antigravity chat's start (`AntigravityStart`): a slug `agy models` lists, one of its modes;
 * its thinking level is the model's own. */
export type AntigravityChatStartChoice = { agent: "antigravity"; model: string | null; mode: "normal" | "edits" | "asks" | "plan" };
/** How a new chat starts, as its box or its agent's button says it. */
export type AnyChatStart = AgentStartChoice | ChatStartChoice | CodexChatStartChoice | AntigravityChatStartChoice;

/** A card told to wait: when it is given (ms), whether that moment is the 5-hour session's
 * refill (it then follows the reading), and what was chosen for it. `line`: its refill came while
 * a card before it was given or still with Claude, and it waits its turn (`at` is no moment then). */
export type CardSchedule = { at: number; refill: boolean; start: ClaudeStart; line?: boolean };

/* ---------- The coding agents (src-tauri/src/agent.rs) ---------- */

/** The coding agents, by the core's word for each, in its order (`Agent::ALL`). */
export const AGENT_IDS = ["claude", "codex", "antigravity"] as const;

/** A coding agent, by the core's word for it. Its name is a brand, never translated (lib/agents). */
export type Agent = (typeof AGENT_IDS)[number];

/** Whether `value` is one of the agents' words (a tab's kind, a choice that names an agent). */
export function isAgent(value: unknown): value is Agent {
  return (AGENT_IDS as readonly unknown[]).includes(value);
}

/** What a file or the core says of an agent: one of the words, else Claude. */
export function agentOf(value: unknown): Agent {
  return isAgent(value) ? value : "claude";
}

/** What Pitwall can do with an agent: a capability it lacks shows nothing for it. */
export type AgentCaps = {
  hook: boolean;
  permission: boolean;
  start: boolean;
  resume: boolean;
  models: boolean;
  modes: boolean;
  fuel: boolean;
  tokens: boolean;
  accounts: boolean;
  radio: boolean;
  vscode: boolean;
  /** It runs in a chat of Pitwall's. */
  chat: boolean;
  /** Delta runs on it. */
  assistant?: boolean;
  /** It answers in the background, read-only and with no tab (a lap's run there, a mail's draft). */
  background: boolean;
  /** Its models are asked of the agent itself (lib/agentModels); `AgentInfo.models` is what is offered until it answered. */
  asksModels: boolean;
  /** Its dialogs are read off its tab's screen, for the Overview's call and the phone to answer. */
  dialogs: boolean;
};

/** Pitwall's hook in an agent: not installed; installed but not run yet (Codex runs it once the
 * user trusted it in `/hooks`); at work. */
export type HookState = "missing" | "waiting" | "working";

/** One agent as the snapshot carries it. `found`: installed on this Mac, as far as its home folder
 * tells; `undecided`: on because it was found, the user not told yet. */
export type AgentInfo = {
  id: Agent;
  name: string;
  on: boolean;
  found: boolean;
  undecided: boolean;
  caps: AgentCaps;
  hook: HookState;
  hookOutdated: boolean;
  /** The words of its models and its modes, in the order they are offered, its own mode first. */
  models: string[];
  modes: string[];
  /** Its sessions go on with another of its accounts. */
  moves: boolean;
  /** On until the user turns it off, and never told of as found (Claude). */
  presumed: boolean;
};

/** One agent's settings: `on` unset is never said (Claude on, another on once found). */
export type AgentSettings = {
  on?: boolean;
  told?: boolean;
  /** Its team radio (Codex's: Pitwall among its MCP servers); Claude's is `Settings.radio`. */
  radio?: boolean;
  /** Its fuel in the menu bar, its dials in the popover's foot and its fuel on the Overview: on
   * unless false. Claude's are `Settings.fuelInBar`, `.fuelInPopover` and `.fuelInOverview`. */
  fuelInBar?: boolean;
  fuelInPopover?: boolean;
  fuelInOverview?: boolean;
};

/** Each agent's part, under its id (`settings.rs`'s `AgentsSettings`). */
export type AgentsSettings = Partial<Record<Agent, AgentSettings>>;

/** Another agent's part of the Fuel page, beside Claude's (`Fuel` with `codex` while Codex is
 * on): its account in use's limits (Codex's read from its own logs: `fetchedAt` is when Codex
 * last wrote them, at its last request), today's tokens, its accounts, the main one first. */
export type AgentFuel = { limits: UsageState; today: SpendToday | null; accounts: ClaudeAccount[] };

/** The Fuel payload with the other agents' parts: none while they are off. */
export type AgentsFuel = Fuel & { codex?: AgentFuel; antigravity?: AgentFuel };

/** One MCP server of a Codex account's sync: Claude's states, and `cantCopy` for one Codex's
 * `codex mcp add` can't say as it is set (headers, a working folder, tools picked…), named and
 * left alone. */
export type AgentSyncServer = { name: string; state: SyncServer["state"] | "cantCopy" };
export type AgentSyncReport = { servers: AgentSyncServer[] };

/** An account being added (`account-login`, Codex's `codex-account-login`): Codex's also sends
 * the lines its sign-in prints, for "Show the terminal". */
export type AgentAccountLogin =
  | Exclude<AccountLogin, { state: "done" }>
  | (Omit<Extract<AccountLogin, { state: "done" }>, "mcp"> & { mcp: AgentSyncReport | null })
  | { state: "line"; line: string };

/** A sync as `account-sync` (Codex's `codex-account-sync`) tells it. */
export type AgentAccountSync = { id: string; state: "syncing" } | { id: string; state: "done" | "failed" | "differs"; report: AgentSyncReport };

/** One agent's line under its name in Settings › Agents (`agent_details`): its CLI's version, as
 * `--version` said it (null while it is off, not found or silent), and its home folder, `~` for
 * the home folder. */
export type AgentDetail = { id: Agent; version: string | null; home: string };

/* ---------- The checkpoint: Bitbucket and GitHub (core/hosts.rs) ---------- */

export type Host = "bitbucket" | "github";

/** A host's switches (Settings › Integrations › Bitbucket or GitHub): this Mac's own. */
export type HostSettings = {
  on: boolean;
  /** The listed projects turned off, by path. */
  off?: string[];
  overview: boolean;
  reviews: boolean;
  notify: { failed: boolean; green: boolean; review: boolean; done: boolean };
};

export type StepState = "pending" | "running" | "ok" | "failed" | "skipped";
/** `waiting`: it stands until a person lets it go on (a manual step, an environment's approval). */
export type RunState = "running" | "waiting" | "ok" | "failed" | "nostart" | "stopped";

/** One job of a run: Bitbucket's step, GitHub's job. Times in ms. */
export type RunStep = { name: string; state: StepState; started: number | null; took: number | null; expected: number | null; part?: string };

/** A branch's newest run. `previous`: how long its last green run took (ms). */
export type CodeRun = { label: string; number: number; state: RunState; started: number; ended: number | null; previous: number | null; steps: RunStep[]; commit: string };

export type CodePr = { id: number; title: string; from: string; to: string; approvals: number; changes: number; draft: boolean };

/** A review asked of the user, not yet given. */
export type CodeAsk = { id: number; title: string; author: string; at: number };

/** What the host said of a project: never an address or a token. `problem`: why the last read
 * failed (what was read before stays). */
export type CodeView = { path: string; host: Host; branch: string; pr: CodePr | null; run: CodeRun | null; asks: CodeAsk[]; problem?: HostProblem; hidden?: boolean };

/** Why a read failed, one of the core's fixed reasons (`hosts::Problem`). */
export type HostProblem = "token" | "scope" | "notFound" | "limited" | "server" | "network" | "timeout" | "answer" | "off" | "noGh";

/** Settings › Integrations › Bitbucket and GitHub as the core shows them. */
export type HostsView = {
  bitbucket: { connected: boolean; email: string | null; token: string | null; name: string | null; refused: boolean };
  github: { found: boolean; version: string | null; login: string | null; repo: boolean };
  projects: { path: string; name: string; host: Host; repo: string }[];
};

/** A red step's end, read when its details open: its log's last lines and its failed tests. */
export type RunLog = { lines: string[]; tests: string[] };

/** The red step a log is asked for, as the page shows it: the core answers for no other. */
export type SeenStep = { number: number; commit: string; started: number; step: string; part?: string };
