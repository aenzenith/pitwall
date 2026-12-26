// The terminal panel's empty box (window/TerminalEmpty.vue): the four things it opens, which one is
// picked, and what is typed in it. The pick is the last one the user made, kept by the core in the
// settings (`terminalStart`, this Mac's own) so it comes back after a restart; before any, "Claude
// açılınca" decides (Settings › Terminal). What is typed, and the pictures pasted for Claude or
// Codex, stay in the page's memory only, per project (and per empty pane), until it opens something
// or the app quits: never written down here (the core writes the pictures for the agent as it
// starts, `prompt_images.rs`). A chat's box is the chat's own composer, its draft that one's
// (lib/chat/draft).

import { computed, ref, watch } from "vue";

import { agentOn, agentsFor } from "./agents";
import { opensChat } from "./chat/open";
import { api, snapshot } from "./store";
import type { ChatOutgoing } from "./chat/wire";
import { AGENT_IDS, type Agent, type AgentStartChoice, type AntigravityChatStartChoice, type ChatStartChoice, type CodexChatStartChoice, type PastSession, type ShellChoice } from "./types";

export type EmptyKind = "shell" | "chat" | Agent;

/** In the order the box offers them, the "+" menu's order (the user's word, 2026-11-14): a shell, a
 * chat, then each agent's tab. */
export const EMPTY_KINDS: EmptyKind[] = ["shell", "chat", ...AGENT_IDS];

/** The word the settings keep the box's chat by: `chat`, Claude's; another agent's with its id
 * before it (`codex-chat`), as the radio names a chat to open. */
const chatWord = (agent: Agent): string => (agent === "claude" ? "chat" : `${agent}-chat`);
function chatWordAgent(word: unknown): Agent | null {
  return AGENT_IDS.find((agent) => chatWord(agent) === word) ?? null;
}

/** A kind that is an agent's tab. */
export function isAgentKind(kind: EmptyKind): kind is Agent {
  return (AGENT_IDS as readonly string[]).includes(kind);
}

/** The agent a kind starts: its tab's, the one picked for the chat; none for a shell. */
export function kindAgent(kind: EmptyKind): Agent | null {
  return kind === "shell" ? null : kind === "chat" ? emptyChat.value : kind;
}

/** What the box asks the panel to open: the kind, the text typed (blank: it opens empty), the
 * start its chip picked for this one start (null: the project's own) and, on Windows, the shell
 * (null: a new tab's own). Claude's or Codex's: the pictures pasted (`data:` URLs). A chat's: its
 * first message as its composer made it, or a line it runs once ready (`later`), and its start
 * (`exact`: its mode was picked). */
export type EmptyStart = {
  kind: EmptyKind;
  text: string;
  start: AgentStartChoice | null;
  shell: ShellChoice | null;
  images?: string[];
  chat?: { agent: Agent; message: ChatOutgoing | null; later: string | null; start: ChatStartChoice | CodexChatStartChoice | AntigravityChatStartChoice | null; exact: boolean };
};

function isKind(value: unknown): value is EmptyKind {
  return typeof value === "string" && (EMPTY_KINDS as string[]).includes(value);
}

/** An agent's tab needs it on, a chat any agent that has one; a shell is always there. */
export function kindOn(kind: EmptyKind): boolean {
  if (kind === "chat") return agentsFor("chat").length > 0;
  const agent = kindAgent(kind);
  return agent === null || agentOn(agent);
}

/** Picked here and not yet heard back from the core (or never, where it can't keep it). */
const pickedNow = ref<string | null>(null);
/** The agent last picked for the chat here, while another kind is picked. */
const pickedChat = ref<Agent | null>(null);

watch(
  () => snapshot.value?.settings.terminalStart,
  (kept) => {
    if (kept === pickedNow.value) pickedNow.value = null;
  },
);

const keptWord = computed(() => pickedNow.value ?? snapshot.value?.settings.terminalStart ?? null);

/** The agent the box's Sohbet starts a chat of: the last one picked while it is on, else the first
 * that has a chat (Claude, while it is on). */
export const emptyChat = computed<Agent>(() => {
  const able = agentsFor("chat");
  const wanted = chatWordAgent(keptWord.value) ?? pickedChat.value;
  return wanted && able.includes(wanted) ? wanted : (able[0] ?? "claude");
});

/** The kind the box shows picked: the last one picked while it is on, a shell when that one's
 * agent is off; before any pick, Claude's tab or a chat as "Claude açılınca" says, a shell while
 * Claude is off. */
export const emptyPick = computed<EmptyKind>(() => {
  const kept = chatWordAgent(keptWord.value) ? "chat" : keptWord.value;
  if (isKind(kept)) return kindOn(kept) ? kept : "shell";
  if (agentOn("claude")) return opensChat() ? "chat" : "claude";
  return "shell";
});

export function pickEmpty(kind: EmptyKind): void {
  if (kind === emptyPick.value) return;
  if (emptyPick.value === "chat") pickedChat.value = emptyChat.value;
  keepPick(kind === "chat" ? chatWord(emptyChat.value) : kind);
}

/** The chat's agent picked: the box's chat is one of `agent`'s from now on. */
export function pickEmptyChat(agent: Agent): void {
  pickedChat.value = agent;
  keepPick(chatWord(agent));
}

function keepPick(word: string): void {
  pickedNow.value = word;
  void api.setTerminalStart(word).catch(() => undefined);
}

/** What is typed in each box, by its key (the project's path; an empty pane's adds its key). */
const drafts = new Map<string, string>();

export function draftOf(key: string): string {
  return drafts.get(key) ?? "";
}

export function keepDraft(key: string, text: string): void {
  if (text) drafts.set(key, text);
  else drafts.delete(key);
}

/** A picture pasted for Claude or Codex: as the chat's composer reads one (scaled when too large). */
export type BoxImage = { key: string; mediaType: string; data: string; name: string; scaled: boolean };

/** The pictures pasted into each box, by the same key. */
const pictures = new Map<string, BoxImage[]>();

export function imagesOf(key: string): BoxImage[] {
  return pictures.get(key) ?? [];
}

export function keepImages(key: string, images: BoxImage[]): void {
  if (images.length) pictures.set(key, images);
  else pictures.delete(key);
}

/** The latest past session last found per agent and project ("claude\n/path"; null: none), shown
 * at once while the history is read again (Codex's takes a moment). In the page's memory only. */
export const lastSeen = new Map<string, PastSession | null>();
