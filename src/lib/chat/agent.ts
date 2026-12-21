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

/** A Codex chat's modes in the order its menu lists them and Shift+Tab goes through them. */
export const CODEX_MODES = ["default", "auto", "plan", "readOnly"] as const;
