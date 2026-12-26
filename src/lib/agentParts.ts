// What tells one coding agent from another in the window, each agent's in one row of a table:
// the window's side of `agent/claude.rs` and `agent/codex.rs`. Where its part of a start is kept
// (a card's, a project's), how its models and modes are named, where its fuel and its tokens are
// in the payloads, which of the core's commands are its own, and what only some agents do. What
// the core says of an agent (its lists, its capabilities, whether it is on) comes in the
// snapshot's agents (lib/agents). The table is a `Record` of every agent: one with no row here
// doesn't compile, and nothing else in the window tells two agents apart by their names.

import { t, type Key } from "./i18n";
import { api } from "./store";
import type { AgentFuel, AgentsFuel, AssistantSettings, ClaudeStart, DayProject, DaySpend, DaySummary, Fuel, PastSession, ProjectSettings, ProjectSpend, RadioState, Resumed, Settings, UsageState, ClaudeAccount } from "./types";
import type { Agent } from "./types";
import { askedModelName } from "./agentModels";
import type { ChatSettings } from "./chat/wire";
import { ACP_MODES, CODEX_MODES as CODEX_CHAT_MODES } from "./chat/agent";

/** An agent's part of a start, as a file keeps it: none of either is the agent's own. */
export type StartPart = { model?: string; mode?: string };

/** The icon a mode is drawn with, by the chat's chip's own (`MODE_ICONS` in lib/chat/ui): a mode
 * that writes nothing takes the one of a mode that asks nothing (`dontAsk`, a ban). */
export type ModeIcon = "default" | "plan" | "acceptEdits" | "dontAsk" | "asks";

/** Its fuel as the Fuel payload carries it: Claude's is the payload itself, another's its part. */
export type FuelPart = AgentFuel;

/** The sentences its fuel's pace strip says (Fuel page), each kind's key. */
export type PaceSentences = Record<"idle" | "empty" | "early" | "out" | "lasts", Key>;

/** The head of a session's card while its agent works or waits (Sessions page). */
export type CardWords = { permissionTool: Key; permission: Key; asking: Key; finished: Key; working: Key };

export type AgentPart = {
  /** Its name, a brand, the same in every language, as the core names it too; and its CLI's. */
  name: string;
  cliName: string;
  /** Its mark: Claude's, the OpenAI mark, or Antigravity's (components/AgentMark). */
  mark: "claude" | "openai" | "antigravity";
  /** Its light on the road (lib/night/paint): the night's and the light theme's dusk's, how white
   * its hot core turns, and its refill's arch: how high it stands, and the side its words take when
   * they step aside (left -1, right 1). */
  light: { night: string; day: string; core: number; arch: { height: number; side: -1 | 1 } };
  /** The sentences that name it, where a sentence's key isn't one `agentKey` makes. */
  words: {
    /** The quick switcher's "Add and give". */
    addGive: Key;
    /** The checkpoint's "Give to …" of a red run. */
    giveRun: Key;
    /** The road's refill arch and the moment its fuel runs dry. */
    refill: Key;
    dry: Key;
    /** The terminal panel's empty box, with its tab picked. */
    placeholder: Key;
    pace: { session: PaceSentences; week: PaceSentences };
    card: CardWords;
  };
  /** The cards its chat asks of its own, by their tool's name (Codex's shim's): Claude's are its
   * tools', named as tools. */
  ownCards: Partial<Record<string, Key>>;
  /** Where it keeps an "always" its chat sends as the user's settings, when it keeps it itself
   * (Codex: a command in its own rules, an MCP tool's approval in its settings). */
  ownPlaces: { mcp: Key; rule: Key } | null;
  /** Why Delta's bar takes no PDF while Delta runs on it; none: it takes them. */
  pdfRefused: Key | null;
  /** The word its sentences' keys take after a dot (`core.notify.finished.codex`, lib/format
   * `agentKey`). None for Claude: its keys were there before there were agents. */
  toldBy: string | null;
  /** A start of it goes to the core without its agent: none is Claude. So do its commands (its
   * accounts', its radio's): the core's older ones, which name no agent. */
  bare: boolean;
  /** Its part of a start as the core keeps it (a card's, a lap's), and that start with its model
   * (none: the agent's own) or its mode (normal: none) set. */
  kept(start: ClaudeStart | null | undefined): StartPart;
  withModel(start: ClaudeStart, model: string | null): ClaudeStart;
  withMode(start: ClaudeStart, mode: string): ClaudeStart;
  /** Its start as a project's settings keep it, and those settings with it set (a model none
   * and the normal mode are left out). */
  projectStart(settings: ProjectSettings | null | undefined): StartPart;
  withProjectStart(settings: ProjectSettings, part: StartPart): ProjectSettings;
  /** The model and the mode picked for it in a card's give panel stay its project's for the next
   * give (the agent always does). */
  pickKept: boolean;
  /** The field Delta's settings keep its model in; none for an agent Delta never runs on. */
  assistantModel: "model" | "codexModel" | null;
  /** A model's name as offered; none is the agent's own choice. `mono`: the names are ids. */
  modelName(model: string | null): string;
  monoModels: boolean;
  /** Its limits name a week of each model's own (`seven_day_opus`): a model is offered with what
   * is left of it. */
  modelWeeks: boolean;
  /** A mode's name, and the icon it is drawn with. */
  modeKey(mode: string): Key;
  modeIcon(mode: string): ModeIcon;
  /** Its fuel in the Fuel payload; none while the core sends none of it. */
  fuel(fuel: Fuel | null): FuelPart | null;
  /** It has a part on the Fuel page (while it is on): Claude's always, another's once the core
   * sends its fuel. */
  onFuelPage(fuel: Fuel | null): boolean;
  /** The moment the limit a card can wait for refills, while the reading knows one still ahead. */
  refill(fuel: Fuel | null, now: number): number | null;
  /** Its refill can be days away (a week's): the moment is told with its day. */
  refillsByDay: boolean;
  /** Its tokens in a day's project, and in the whole day. */
  projectSpend(project: DayProject): ProjectSpend | null;
  daySpend(summary: DaySummary | null): DaySpend | null;
  /** A day tells how long it worked even when it never did (`Profile::empty_day`). */
  emptyDay: boolean;
  /** The events its accounts are told on (`account-sync`, `codex-account-sync`). */
  accountEvent(name: "account-sync" | "account-login"): string;
  /** Its accounts as the Fuel payload lists them. */
  accounts(fuel: Fuel | null): ClaudeAccount[];
  /** Whether its team radio is on, as the settings say (Claude's `radio`, another's its part of
   * `agents`). */
  radioOn(settings: Settings | null | undefined): boolean;
  /** Whether "Claude açılınca" (its own "… açılınca") says Sohbet. */
  opensChat(chat: ChatSettings): boolean;
  /** The line that goes on with a session of it in a terminal. */
  resumeLine(id: string): string;
  /** Where a session of it runs is known outside Pitwall's own tabs and chats too (Claude Code's
   * running sessions file): another agent's seen elsewhere is "elsewhere". */
  seenElsewhere: boolean;
  /** Nothing but Pitwall's hook tells where a session of it stands (`told_by_hook_alone`). */
  toldByHookAlone: boolean;
  /** It says where it stands before its first turn, so a first job typed into its tab is sent by
   * itself (Windows; `Profile::tells_early`). */
  tellsEarly: boolean;
  /** What only some agents do, in the window. */
  /** A chat of it rewinds a turn (Claude Code's `/rewind`). */
  rewinds: boolean;
  /** Its chat is the agent behind Pitwall's shim (Codex's app server, `chat/codex.rs`): its modes,
   * its cards' words and the answers they take are the shim's, not Claude Code's. */
  shimChat: boolean;
  /** The modes a chat of it can be in, as its menu lists them and Shift+Tab goes through them;
   * none: Claude Code's own (`nextMode`'s cycle). */
  chatModes: readonly string[] | null;
  /** A mode of its chat as the composer's chip names it; none: Claude Code's word for it. */
  chatModeKey(mode: string): Key | null;
  /** A card of its chat may be allowed with its change edited first ("Edit first"). */
  cardEdits: boolean;
  /** A No to its card may carry the user's words; none: it answers at once. */
  tellsNo: boolean;
  /** A message of the user's keeps its id when its chat is opened again: it can be bookmarked. */
  bookmarks: boolean;
  /** Why its chat runs no `!` line (it would skip the steps the agent asks about); none: it runs one. */
  noShell: Key | null;
  /** What a message of its chat carries beside pictures and PDFs: text files too, as their words in
   * it, and the base64 a file and all of them together may take; none: the composer's own limits. */
  files: { each: number; all: number } | null;
  /** Its auto mode draws an offer over its input once it blocked a command (lib/blockedOffer). */
  blockedOffer: boolean;
  /** Its accounts' claude.ai sign-in ends, as its CLI says (accounts' `login_end`). */
  signInEnds: boolean;
  /** Its limits are what it last heard of them itself (its own requests, written in its logs),
   * never asked of its maker: no request of Pitwall's fails or goes stale, a reading's age is told,
   * and there is none before its first request. */
  heard: boolean;
  /** A tab of it asked for anywhere but its own buttons (a pane's split menu, a page's request, a
   * double click on the tab row) opens as a chat while its "… açılınca" says Sohbet (Claude's;
   * Codex's only from its buttons). */
  tabsAsChat: boolean;
  /** A chat of it starts with what its tab would start with: the model and the mode. */
  chatTakesStart: boolean;
  /** A new chat's id is the agent's to give (its thread's, once it answers), not Pitwall's. */
  chatIdTold: boolean;
  /** Its names in the start menus: a new tab of it, a chat of it. */
  newTab: Key;
  newChat: Key;
  /** A pane split's menu: its tab, the submenu of its models, and the one mode offered beside
   * them (Claude's plan, Codex's read-only). */
  pane: { tab: Key; with: Key; mode: string; modeKey: Key };
  /** The core's commands that are its own. */
  calls: {
    past(path: string): Promise<PastSession[]>;
    resume(path: string, session: string): Promise<Resumed>;
    radioState(): Promise<RadioState>;
    radioSet(on: boolean): Promise<RadioState>;
    accountUse(id: string): Promise<unknown>;
    accountSync(id: string): Promise<import("./types").AgentSyncReport>;
    accountRemove(id: string): Promise<unknown>;
    accountSyncPlan(id: string): Promise<import("./types").AgentSyncReport>;
    /** Its hook installed (the first run's agents step). */
    hookInstall(): Promise<unknown>;
  };
};

const CLAUDE_MODES: Record<string, Key> = { normal: "start.mode.normal", plan: "start.mode.plan", acceptEdits: "start.mode.acceptEdits" };
const CLAUDE_MODELS: Record<string, Key> = { fable: "start.model.fable", opus: "start.model.opus", sonnet: "start.model.sonnet", haiku: "start.model.haiku" };
const CODEX_MODES: Record<string, Key> = { normal: "start.mode.normal", readOnly: "start.codexMode.readOnly" };

const PACE = { idle: "fuel.pace.idle", empty: "fuel.pace.empty", early: "fuel.pace.early", out: "fuel.pace.out", lasts: "fuel.pace.lasts" } as const;
/** The week's, where the window is named a week and its moments have their day. */
const WEEK_PACE = { idle: "fuel.pace.week.idle", empty: "fuel.pace.week.empty", early: "fuel.pace.week.early", out: "fuel.pace.week.out", lasts: "fuel.pace.week.lasts" } as const;

function five(limits: UsageState | undefined, ids: string[], now: number): number | null {
  const windows = limits?.usage?.windows ?? [];
  const lead = ids.map((id) => windows.find((window) => window.id === id)).find((window) => !!window);
  const at = lead?.resetsAt ?? null;
  return at !== null && at > now ? at : null;
}

const AGY_MODES: Record<string, Key> = { normal: "start.mode.normal", edits: "start.mode.acceptEdits", asks: "start.agyMode.asks", plan: "start.mode.plan" };
/** A Codex chat's modes in its own words: it asks before each write and command by default, and
 * auto writes in the project, asking to go outside it. */
const CODEX_CHAT_KEYS: Record<string, Key> = {
  readOnly: "chatInput.mode.readOnly",
  default: "chatInput.mode.default.codex",
  auto: "chatInput.mode.auto.codex",
  plan: "chatInput.mode.plan",
};

/** A start kept in two fields of a project's settings (Claude's, Codex's). */
function fieldsStart(model: "claudeModel" | "codexModel", mode: "claudeMode" | "codexMode"): Pick<AgentPart, "projectStart" | "withProjectStart"> {
  return {
    projectStart: (settings) => ({ model: settings?.[model], mode: settings?.[mode] }),
    withProjectStart: (settings, part) => {
      const next = { ...settings };
      delete next[model];
      delete next[mode];
      if (part.model) next[model] = part.model;
      if (part.mode && part.mode !== "normal") next[mode] = part.mode;
      return next;
    },
  };
}

/** A later agent's part of a start under `agentStarts`, beside the parts of agents this version
 * doesn't know, which stay as they came. */
function laterStart(id: string): Pick<AgentPart, "kept" | "withModel" | "withMode" | "projectStart" | "withProjectStart"> {
  const part = (starts: Record<string, StartPart> | undefined): StartPart => ({ model: starts?.[id]?.model, mode: starts?.[id]?.mode });
  const put = (starts: Record<string, StartPart> | undefined, next: StartPart): Record<string, StartPart> | undefined => {
    const all = { ...starts };
    const own: StartPart = {};
    if (next.model) own.model = next.model;
    if (next.mode && next.mode !== "normal") own.mode = next.mode;
    if (own.model || own.mode) all[id] = own;
    else delete all[id];
    return Object.keys(all).length ? all : undefined;
  };
  const withStarts = <T extends { agentStarts?: Record<string, StartPart> }>(value: T, starts: Record<string, StartPart> | undefined): T => {
    const next = { ...value };
    if (starts) next.agentStarts = starts;
    else delete next.agentStarts;
    return next;
  };
  return {
    kept: (start) => part(start?.agentStarts),
    withModel: (start, model) => withStarts(start, put(start.agentStarts, { ...part(start.agentStarts), model: model ?? undefined })),
    withMode: (start, mode) => withStarts(start, put(start.agentStarts, { ...part(start.agentStarts), mode })),
    projectStart: (settings) => part(settings?.agentStarts),
    withProjectStart: (settings, next) => withStarts(settings, put(settings.agentStarts, next)),
  };
}

function codexFuelOf(fuel: Fuel | null): AgentFuel | null {
  return (fuel as AgentsFuel | null)?.codex ?? null;
}

function antigravityFuelOf(fuel: Fuel | null): AgentFuel | null {
  return (fuel as AgentsFuel | null)?.antigravity ?? null;
}

export const AGENT_PARTS: Record<Agent, AgentPart> = {
  claude: {
    name: "Claude",
    cliName: "Claude Code",
    mark: "claude",
    light: { night: "#f0883e", day: "#f0883e", core: 0.62, arch: { height: 2.6, side: -1 } },
    words: {
      addGive: "capture.addGive",
      giveRun: "checkpoint.give.claude",
      refill: "overview.road.refill",
      dry: "overview.road.dry",
      placeholder: "terminal.empty.placeholder",
      pace: { session: PACE, week: WEEK_PACE },
      card: { permissionTool: "sessions.card.permissionTool", permission: "detail.claudePermission", asking: "detail.claudeAsking", finished: "detail.claudeFinished", working: "detail.claudeWorking" },
    },
    ownCards: {},
    ownPlaces: null,
    pdfRefused: null,
    toldBy: null,
    bare: true,
    kept: (start) => ({ model: start?.model, mode: start?.mode }),
    withModel: (start, model) => {
      const next = { ...start };
      if (model) next.model = model;
      else delete next.model;
      return next;
    },
    withMode: (start, mode) => {
      const next = { ...start };
      if (mode !== "normal") next.mode = mode;
      else delete next.mode;
      return next;
    },
    ...fieldsStart("claudeModel", "claudeMode"),
    pickKept: false,
    assistantModel: "model",
    // A model the window has no name for (one the core added since) is shown by its alias.
    modelName: (model) => (model ? (CLAUDE_MODELS[model] ? t(CLAUDE_MODELS[model]) : model) : t("start.model.auto")),
    monoModels: false,
    modelWeeks: true,
    modeKey: (mode) => CLAUDE_MODES[mode] ?? "start.mode.normal",
    modeIcon: (mode) => (mode === "plan" ? "plan" : mode === "acceptEdits" ? "acceptEdits" : "default"),
    fuel: (fuel) => fuel,
    onFuelPage: () => true,
    refill: (fuel, now) => five(fuel?.limits, ["five_hour"], now),
    refillsByDay: false,
    projectSpend: (project) => project.spend,
    daySpend: (summary) => summary?.spend ?? null,
    emptyDay: true,
    accountEvent: (name) => name,
    accounts: (fuel) => fuel?.accounts ?? [],
    radioOn: (settings) => !!settings?.radio?.on,
    opensChat: (chat) => chat.open === "chat",
    resumeLine: (id) => `claude --resume ${id}`,
    seenElsewhere: true,
    toldByHookAlone: false,
    tellsEarly: true,
    rewinds: true,
    shimChat: false,
    chatModes: null,
    chatModeKey: () => null,
    cardEdits: true,
    tellsNo: true,
    bookmarks: true,
    noShell: null,
    files: null,
    blockedOffer: true,
    signInEnds: true,
    heard: false,
    tabsAsChat: true,
    chatTakesStart: true,
    chatIdTold: false,
    newTab: "terminal.newClaude",
    newChat: "chat.agent.claude",
    pane: { tab: "panes.claude", with: "terminal.claudeWith", mode: "plan", modeKey: "start.newClaudePlan" },
    calls: {
      past: (path) => api.claudePast(path),
      resume: (path, session) => api.resumeClaude(path, session),
      radioState: () => api.radioState(),
      radioSet: (on) => api.radioSet(on),
      accountUse: (id) => api.accountUse(id),
      accountSync: (id) => api.accountSync(id),
      accountRemove: (id) => api.accountRemove(id),
      accountSyncPlan: (id) => api.accountSyncPlan(id),
      hookInstall: () => api.installClaudeHook(),
    },
  },
  codex: {
    name: "Codex",
    cliName: "Codex CLI",
    mark: "openai",
    // A shade deeper at dusk, and its core whitened less, so it doesn't burn white.
    light: { night: "#c7ccd3", day: "#a9b1bd", core: 0.55, arch: { height: 2.1, side: 1 } },
    words: {
      addGive: "board.addGive.codex",
      giveRun: "checkpoint.give.codex",
      refill: "overview.road.refill.codex",
      dry: "overview.road.dry.codex",
      placeholder: "terminal.empty.placeholder.codex",
      pace: {
        session: { ...PACE, idle: "fuel.pace.idle.codex", empty: "fuel.pace.empty.codex", out: "fuel.pace.out.codex" },
        week: { ...WEEK_PACE, idle: "fuel.pace.week.idle.codex", empty: "fuel.pace.week.empty.codex", out: "fuel.pace.week.out.codex" },
      },
      card: {
        permissionTool: "sessions.card.permissionTool.codex",
        permission: "sessions.card.permission.codex",
        asking: "sessions.card.asking.codex",
        finished: "sessions.card.finished.codex",
        working: "sessions.card.working.codex",
      },
    },
    // What its chat's shim asks of its own (`chat/codex.rs`): a command, a patch, more access.
    ownCards: { Bash: "chatInput.card.command.codex", ApplyPatch: "chatInput.card.patch.codex", Permissions: "chatInput.card.access.codex" },
    ownPlaces: { mcp: "chatInput.perm.place.codexSettings", rule: "chatInput.perm.place.codexRules" },
    pdfRefused: "assistant.attach.codexPdf",
    toldBy: "codex",
    bare: false,
    kept: (start) => ({ model: start?.codex?.model, mode: start?.codex?.mode }),
    withModel: (start, model) => {
      const codex = { ...start.codex };
      if (model) codex.model = model;
      else delete codex.model;
      return { ...start, codex };
    },
    withMode: (start, mode) => {
      const codex = { ...start.codex };
      if (mode !== "normal") codex.mode = mode;
      else delete codex.mode;
      return { ...start, codex };
    },
    ...fieldsStart("codexModel", "codexMode"),
    pickKept: true,
    assistantModel: "codexModel",
    modelName: (model) => model ?? t("start.codexModel.auto"),
    monoModels: true,
    modelWeeks: false,
    modeKey: (mode) => CODEX_MODES[mode] ?? "start.mode.normal",
    modeIcon: (mode) => (mode === "readOnly" ? "dontAsk" : "default"),
    fuel: (fuel) => codexFuelOf(fuel),
    onFuelPage: (fuel) => !!codexFuelOf(fuel),
    // Its 5-hour window, else its week.
    refill: (fuel, now) => five(codexFuelOf(fuel)?.limits, ["five_hour", "seven_day"], now),
    refillsByDay: true,
    projectSpend: (project) => project.codexSpend ?? null,
    daySpend: (summary) => summary?.codexSpend ?? null,
    emptyDay: false,
    accountEvent: (name) => `codex-${name}`,
    accounts: (fuel) => codexFuelOf(fuel)?.accounts ?? [],
    radioOn: (settings) => !!settings?.agents?.codex?.radio,
    opensChat: (chat) => chat.codexOpen === "chat",
    resumeLine: (id) => `codex resume ${id}`,
    seenElsewhere: false,
    toldByHookAlone: false,
    tellsEarly: false,
    rewinds: false,
    shimChat: true,
    chatModes: CODEX_CHAT_MODES,
    chatModeKey: (mode) => CODEX_CHAT_KEYS[mode] ?? null,
    cardEdits: true,
    tellsNo: false,
    bookmarks: true,
    noShell: null,
    files: null,
    blockedOffer: false,
    signInEnds: false,
    heard: true,
    tabsAsChat: false,
    chatTakesStart: false,
    chatIdTold: true,
    newTab: "terminal.newCodex",
    newChat: "chat.agent.codex",
    pane: { tab: "panes.codex", with: "terminal.codexWith", mode: "readOnly", modeKey: "start.codexMode.readOnly" },
    calls: {
      past: (path) => api.codexPast(path),
      resume: (path, session) => api.resumeCodex(path, session),
      radioState: () => api.codexRadioState(),
      radioSet: (on) => api.codexRadioSet(on),
      accountUse: (id) => api.agentAccountUse("codex", id),
      accountSync: (id) => api.agentAccountSync("codex", id),
      accountRemove: (id) => api.agentAccountRemove("codex", id),
      accountSyncPlan: (id) => api.agentAccountSyncPlan("codex", id),
      hookInstall: () => api.installCodexHook(),
    },
  },
  antigravity: {
    name: "Antigravity",
    cliName: "Antigravity CLI",
    mark: "antigravity",
    // One blue, the night's and the light theme's dusk's.
    light: { night: "#5b9dff", day: "#1f6fe5", core: 0.55, arch: { height: 2.35, side: 1 } },
    words: {
      addGive: "board.addGive.antigravity",
      giveRun: "checkpoint.give.antigravity",
      refill: "overview.road.refill.antigravity",
      dry: "overview.road.dry.antigravity",
      placeholder: "terminal.empty.placeholder.antigravity",
      pace: {
        session: { ...PACE, idle: "fuel.pace.idle.antigravity", empty: "fuel.pace.empty.antigravity", out: "fuel.pace.out.antigravity" },
        week: { ...WEEK_PACE, idle: "fuel.pace.week.idle.antigravity", empty: "fuel.pace.week.empty.antigravity", out: "fuel.pace.week.out.antigravity" },
      },
      card: {
        permissionTool: "sessions.card.permissionTool.antigravity",
        permission: "sessions.card.permission.antigravity",
        asking: "sessions.card.asking.antigravity",
        finished: "sessions.card.finished.antigravity",
        working: "sessions.card.working.antigravity",
      },
    },
    // What its chat asks before (`chat/acp.rs`): a command, a change of a file.
    ownCards: { Bash: "chatInput.card.command.antigravity", Edit: "chatInput.card.patch.antigravity", Write: "chatInput.card.patch.antigravity" },
    ownPlaces: null,
    pdfRefused: null,
    toldBy: "antigravity",
    bare: false,
    ...laterStart("antigravity"),
    pickKept: true,
    assistantModel: null,
    modelName: (model) => (model ? askedModelName("antigravity", model) : t("start.agyModel.auto")),
    monoModels: false,
    modelWeeks: false,
    modeKey: (mode) => AGY_MODES[mode] ?? "start.mode.normal",
    modeIcon: (mode) => (mode === "plan" ? "plan" : mode === "edits" ? "acceptEdits" : mode === "asks" ? "asks" : "default"),
    // Its limits are what `agy usage` says (the core's antigravity_usage.rs); no tokens are counted
    // and no accounts kept.
    fuel: (fuel) => antigravityFuelOf(fuel),
    onFuelPage: (fuel) => !!antigravityFuelOf(fuel),
    refill: (fuel, now) => five(antigravityFuelOf(fuel)?.limits, ["five_hour", "seven_day"], now),
    refillsByDay: true,
    projectSpend: () => null,
    daySpend: () => null,
    emptyDay: false,
    accountEvent: (name) => `antigravity-${name}`,
    accounts: () => [],
    radioOn: (settings) => !!settings?.agents?.antigravity?.radio,
    opensChat: (chat) => chat.antigravityOpen === "chat",
    // Its mode is given again at every reopening (the core's), so the line names none.
    resumeLine: (id) => `agy --conversation ${id}`,
    seenElsewhere: false,
    toldByHookAlone: true,
    tellsEarly: false,
    rewinds: false,
    // Its ACP server, behind the core's shim (`chat/acp.rs`), in the modes of its terminal.
    shimChat: true,
    chatModes: ACP_MODES,
    chatModeKey: (mode) => AGY_MODES[mode] ?? null,
    // ACP allows a change only as the agent proposed it.
    cardEdits: false,
    // ACP's No has no room for words: the core sends them as the next message.
    tellsNo: true,
    // `agy` gives its messages of the user's no id.
    bookmarks: false,
    noShell: "chatInput.notice.antigravityShell",
    // Under what the core takes in one message (`acp::MESSAGE_BYTES`), its words beside them.
    files: { each: 20 * 1024 * 1024, all: 22 * 1024 * 1024 },
    blockedOffer: false,
    signInEnds: false,
    heard: false,
    tabsAsChat: false,
    chatTakesStart: false,
    chatIdTold: true,
    newTab: "terminal.newAntigravity",
    newChat: "chat.agent.antigravity",
    pane: { tab: "panes.antigravity", with: "terminal.antigravityWith", mode: "plan", modeKey: "start.mode.plan" },
    calls: {
      // Its history isn't listed yet: `agy` names no folder of its conversations.
      past: () => Promise.resolve([]),
      resume: (path, session) => api.resumeAntigravity(path, session),
      radioState: () => api.agentRadioState("antigravity"),
      radioSet: (on) => api.agentRadioSet("antigravity", on),
      accountUse: () => Promise.reject(new Error("Antigravity has no accounts")),
      accountSync: () => Promise.reject(new Error("Antigravity has no accounts")),
      accountRemove: () => Promise.reject(new Error("Antigravity has no accounts")),
      accountSyncPlan: () => Promise.reject(new Error("Antigravity has no accounts")),
      hookInstall: () => api.installAntigravityHook(),
    },
  },
};

/** `agent`'s row. */
export function partOf(agent: Agent): AgentPart {
  return AGENT_PARTS[agent];
}

/** A project's settings' start for `agent`. */
export function projectPart(settings: ProjectSettings | null | undefined, agent: Agent): StartPart {
  return AGENT_PARTS[agent].projectStart(settings);
}

/** Delta's model for `agent`, as its settings keep it. */
export function assistantModelOf(settings: AssistantSettings | null | undefined, agent: Agent): string | null {
  const field = AGENT_PARTS[agent].assistantModel;
  return field ? (settings?.[field] ?? null) : null;
}
