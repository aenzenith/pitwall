/**
 * Claude's plan (ExitPlanMode) on its own screen (PL5, the user's pick of 18 Nov): what the screen,
 * its bar over the composer and its split button share.
 */
import type { Key } from "../i18n";
import { isCodexInfo } from "./agent";
import { modelOf } from "./commands";
import { peekChat } from "./store";
import type { PlanMode } from "./ui";

/** Whether the chat is Codex's: its plan starts in Codex's own two modes (Otomatik, Sorarak). */
export function planIsCodex(id: number): boolean {
  return isCodexInfo(peekChat(id)?.info ?? null);
}

/** The modes a Codex plan can start in: the shim takes auto as Codex's Auto, anything else as its
 * Default (asking before every write and command). */
export const CODEX_PLAN_MODES = ["auto", "default"] as const satisfies readonly PlanMode[];

/** Whether the chat's model is known to have auto mode: before the models are listed, it isn't,
 * rather than a plan starting in a mode the CLI might refuse. Codex's Auto is every model's. */
export function planAutoOn(id: number): boolean {
  if (planIsCodex(id)) return true;
  const chat = peekChat(id);
  const info = chat?.info ?? null;
  return modelOf(info, chat?.model ?? info?.model ?? null)?.supportsAutoMode === true;
}

/** The mode a plan starts in: a picked auto that the model hasn't goes back to accepting edits;
 * in a Codex chat, accepting edits is its Auto. */
export function planModeOf(id: number, mode: PlanMode): PlanMode {
  if (planIsCodex(id)) return mode === "default" ? "default" : "auto";
  return mode === "auto" && !planAutoOn(id) ? "acceptEdits" : mode;
}

/** What starting in each mode is called under the screen's question. */
export const STARTS_IN: Record<PlanMode, Key> = {
  acceptEdits: "chatInput.plan.startsIn.acceptEdits",
  auto: "chatInput.plan.startsIn.auto",
  default: "chatInput.plan.startsIn.default",
};

/** What starting in `mode` is called, in the words of the chat's agent. */
export function startsIn(id: number, mode: PlanMode): Key {
  const picked = planModeOf(id, mode);
  if (!planIsCodex(id)) return STARTS_IN[picked];
  return picked === "default" ? "chatInput.plan.startsIn.default.codex" : "chatInput.plan.startsIn.auto.codex";
}

/** The plan's own title: its first line when that is a top heading (`# …`). */
export function planTitle(plan: string): string {
  const first = plan.split("\n").find((line) => line.trim().length > 0) ?? "";
  const match = /^#\s+(.+?)\s*#*\s*$/.exec(first.trim());
  return match ? match[1] : "";
}
