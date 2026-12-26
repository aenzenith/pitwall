/**
 * Which agent a chat talks to: Claude Code's CLI, or Codex's app server behind the core's shim
 * (`src-tauri/src/chat/codex.rs`). The view says it from the start (`ChatView.agent`); the
 * process's own words say it too, as a `codex` capability in its `initialize` reply, which is what
 * a dialog of the chat reads (it is given the chat's `info`, not its view).
 */
import { agentOf, isAgent } from "../types";
import type { Agent, TerminalView } from "../types";
import type { ChatAgent, ChatInfo, ChatView } from "./wire";

/** The agent of a chat tab's view; Claude's for a view that names none. */
export function chatAgent(view: { chat?: ChatView | null } | null | undefined): ChatAgent {
  return agentOf(view?.chat?.agent);
}

/** The agent a tab is one of: the one its own terminal was opened for, or the one its chat talks
 * to; none for a shell (`TerminalView::agent` in the core). */
export function tabAgent(view: Pick<TerminalView, "kind" | "chat"> | null | undefined): Agent | null {
  if (view?.kind === "chat") return chatAgent(view);
  return isAgent(view?.kind) ? view.kind : null;
}

/** Whether the process that said `info` is a Codex chat's. */
export function isCodexInfo(info: ChatInfo | null | undefined): boolean {
  return !!info?.capabilities?.includes("codex");
}

/** Whether the process that said `info` is an ACP agent's behind the core's shim
 * (`src-tauri/src/chat/acp.rs`: Antigravity's), which names its agent beside `acp`. */
export function isAcpInfo(info: ChatInfo | null | undefined): boolean {
  return !!info?.capabilities?.includes("acp");
}

/** The agent whose process said `info`: Codex's, an ACP agent's by the name it gives, else
 * Claude's. */
export function infoAgent(info: ChatInfo | null | undefined): Agent {
  if (isCodexInfo(info)) return "codex";
  const named = isAcpInfo(info) ? info?.capabilities?.find((word) => word !== "acp" && isAgent(word)) : undefined;
  return named && isAgent(named) ? named : "claude";
}

/** Whether the process that said `info` is an agent's behind one of the core's shims (Codex's,
 * an ACP agent's): what is Claude Code's alone is no chat of its. */
export function isShimInfo(info: ChatInfo | null | undefined): boolean {
  return isCodexInfo(info) || isAcpInfo(info);
}

/** An ACP chat's modes, the words of its terminal's start: its agent's own, editing files unasked,
 * asking before each step, planning first. */
export const ACP_MODES = ["normal", "edits", "asks", "plan"] as const;

/** The modes the chat that said `info` can be in, in its menu's and Shift+Tab's order: those of
 * `own` (its agent's, `AgentPart::chatModes`) its process offered; all of them when it named none. */
export function offeredModes(own: readonly string[], info: ChatInfo | null | undefined): readonly string[] {
  const offered = own.filter((mode) => info?.modes?.includes(mode));
  return offered.length ? offered : own;
}

/** A Codex chat's modes in the order its menu lists them and Shift+Tab goes through them. */
export const CODEX_MODES = ["default", "auto", "plan", "readOnly"] as const;
