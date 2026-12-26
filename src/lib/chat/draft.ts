/**
 * The empty terminal panel's chat box (window/TerminalEmpty.vue): the chat's own composer
 * (Composer.vue) before there is a chat, every one of its ways as in a chat (the user's word,
 * 25 Nov: "sohbet modu sohbet ile birebir özellikte başlayacak").
 *
 * A box is a draft chat with a negative id of its own (`draftId`, one per box), so what is typed
 * in it is the composer's draft (lib/chat/composer) and a voice take is its own. Its chips' menus
 * (dialogs/ModelDialog, ModeDialog) ask and set the box here instead of a chat's Claude Code
 * (dialogs/shared: `draftAsk`, `draftTake`): what they pick is how the chat it opens starts,
 * `open_chat`'s start, of `start.rs`'s lists alone. What a box can't do before there is a chat (a
 * dialog of the chat's, a `!` line, a command Claude Code answers) opens the chat and is done
 * there once it is ready (`handOff`, taken by ChatView). The chat is one of any agent that has one
 * (lib/terminalEmpty: `emptyChat`), its box offering that agent's models and modes. Everything here
 * is the page's memory.
 */
import { partOf } from "../agentParts";
import { modelLabel, modelsOf } from "../start";
import type { Agent } from "../types";
import { infoAgent, offeredModes } from "./agent";
import type { Route } from "./commands";
import type { ChatControl, ChatEffort, ChatInfo, ChatModelInfo, ChatPermissionMode } from "./wire";

/** How a box's chat starts, as its chips show it: the model (none: the agent's own), the mode,
 * the effort (none: the agent's own). */
export type DraftStart = { model: string | null; mode: ChatPermissionMode; effort: ChatEffort | null };

/** The modes a Claude chat starts in (`ChatMode::at_start`): never `dontAsk`, its menu's alone. */
export const START_MODES: ChatPermissionMode[] = ["default", "acceptEdits", "plan", "auto"];

/** Whether a chat of `agent` starts in `mode`: another agent's in any of its own. */
function startsInMode(agent: Agent, mode: string): boolean {
  return (partOf(agent).chatModes ?? START_MODES).includes(mode);
}

/* ---------- a box's id ---------- */

const ids = new Map<string, number>();
let lastId = 0;

/** The draft chat of the box keyed `key` (a project's path, an empty pane's with its key). */
export function draftId(key: string): number {
  let id = ids.get(key);
  if (id === undefined) {
    id = --lastId;
    ids.set(key, id);
  }
  return id;
}

export function isDraft(id: number): boolean {
  return id < 0;
}

/* ---------- its start, for the chips' menus ---------- */

/** A box as its menus reach it: its start as shown, and a pick of theirs. */
export type DraftBox = { agent: () => Agent; start: () => DraftStart; models: () => ChatModelInfo[]; set: (next: Partial<DraftStart>) => void };
const boxes = new Map<number, DraftBox>();

export function registerDraft(id: number, box: DraftBox | null): void {
  if (box) boxes.set(id, box);
  else boxes.delete(id);
}

/** Of a model's value, the word a start of `agent` takes: null for the agent's own (`default`),
 * undefined for one no start takes. */
export function startModel(agent: Agent, value: string): string | null | undefined {
  if (value === "default") return null;
  if (modelsOf(agent).includes(value)) return value;
  // An agent behind a shim takes any model its last chat listed.
  return partOf(agent).shimChat && infos.get(agent)?.any.models?.some((row) => row.value === value) ? value : undefined;
}

/** A chip menu's question, answered from the box: the models it offers, its model and effort. */
export function draftAsk(id: number, control: ChatControl): unknown {
  const box = boxes.get(id);
  if (!box) return null;
  if (control.kind === "listModels") return { models: box.models() };
  if (control.kind === "settings") {
    const start = box.start();
    return { applied: { model: start.model ?? "default", effort: start.effort } };
  }
  return null;
}

/** A chip menu's pick, kept by the box; false for one a start can't take. */
export function draftTake(id: number, control: ChatControl): boolean {
  const box = boxes.get(id);
  if (!box) return false;
  switch (control.kind) {
    case "setModel": {
      const model = startModel(box.agent(), control.model);
      if (model === undefined) return false;
      box.set({ model });
      return true;
    }
    case "setMode":
      if (!startsInMode(box.agent(), control.mode)) return false;
      box.set({ mode: control.mode });
      return true;
    case "setEffort":
      box.set({ effort: control.level === "auto" ? null : control.level });
      return true;
    default:
      return false;
  }
}

/** Whether a box does `route` itself (its chips' menus and what they set, Settings, a refusal);
 * anything else opens the chat and is done there. */
export function draftTakes(id: number, route: Exclude<Route, { kind: "send" }>): boolean {
  const agent = boxes.get(id)?.agent() ?? "claude";
  switch (route.kind) {
    case "dialog":
      return route.open.kind === "model" || route.open.kind === "mode";
    case "control": {
      const control = route.control;
      if (control.kind === "setModel") return startModel(agent, control.model) !== undefined;
      if (control.kind === "setMode") return startsInMode(agent, control.mode);
      return control.kind === "setEffort";
    }
    case "settings":
    case "refused":
      return true;
    default:
      return false;
  }
}

/* ---------- what the CLI said, for a box ---------- */

/** By agent, the latest of each project's chats, and the latest of any: what a box offers before
 * its chat is there (the project's commands, skills and agents; the account's models). */
const infos = new Map<Agent, { byPath: Map<string, ChatInfo>; any: ChatInfo }>();

export function noteInfo(path: string, info: ChatInfo): void {
  const agent = infoAgent(info);
  const byPath = infos.get(agent)?.byPath ?? new Map<string, ChatInfo>();
  byPath.set(path, info);
  infos.set(agent, { byPath, any: info });
}

const infoOf = (agent: Agent, path: string): ChatInfo | null => infos.get(agent)?.byPath.get(path) ?? null;

const NO_INFO: ChatInfo = { commands: [], agents: [], models: [], outputStyles: [], capabilities: [] };
/** How each agent's process names itself (`infoAgent`), for a box none of whose chats has yet. */
const NAMED: Record<Agent, string[]> = { claude: [], codex: ["codex"], antigravity: ["acp", "antigravity"] };

/** `mode` as a chat of `agent` starts in: one of the agent's own as it is, offered by its last
 * process or not (the chat asks its own, and starts in no other), another agent's word the first
 * offered. */
export function draftMode(agent: Agent, mode: string): ChatPermissionMode {
  const own = partOf(agent).chatModes;
  if (!own) return mode as ChatPermissionMode;
  const offered = offeredModes(own, infos.get(agent)?.any ?? null);
  return (own.includes(mode) ? mode : offered[0]) as ChatPermissionMode;
}

/** The models a box offers: the CLI's of those a start takes, else the start's own list; the
 * agent's own choice always among them. */
export function draftModels(agent: Agent, path: string): ChatModelInfo[] {
  const own: ChatModelInfo = { value: "default", displayName: modelLabel(agent, null) };
  const told = (infoOf(agent, path) ?? infos.get(agent)?.any)?.models ?? [];
  const taken = told.filter((row) => startModel(agent, row.value) !== undefined);
  if (taken.length) return taken.some((row) => row.value === "default") ? taken : [own, ...taken];
  return [own, ...modelsOf(agent).map((model) => ({ value: model, displayName: modelLabel(agent, model) }))];
}

/** What a box's composer is told of its chat to be: the project's last chat's commands, skills and
 * agents, the models it offers, and its start's model and mode. */
export function draftInfo(agent: Agent, path: string, start: DraftStart): ChatInfo {
  const own = infoOf(agent, path) ?? { ...NO_INFO, modes: infos.get(agent)?.any.modes, capabilities: NAMED[agent] };
  return { ...own, models: draftModels(agent, path), model: start.model ?? undefined, permissionMode: start.mode };
}

/* ---------- what goes on in the chat ---------- */

const handed = new Map<number, string>();

/** A line the box couldn't run, for the chat `chat` it opened to run once ready. */
export function handOff(chat: number, line: string): void {
  handed.set(chat, line);
}

export function takeHandOff(chat: number): string | null {
  const line = handed.get(chat) ?? null;
  handed.delete(chat);
  return line;
}
