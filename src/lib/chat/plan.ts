/**
 * An agent's plan (ExitPlanMode) on its own screen (PL5, the user's pick of 18 Nov): what the screen,
 * its bar over the composer and its split button share, each chat's in its agent's words and modes.
 */
import type { Key } from "../i18n";
import type { Agent } from "../types";
import { ACP_MODES, infoAgent, offeredModes } from "./agent";
import { modelOf } from "./commands";
import { peekChat } from "./store";
import { MODE_ICONS, PLAN_MODES, type PlanMode } from "./ui";

/** The agent whose plan the chat shows. */
export function planAgent(id: number): Agent {
  return infoAgent(peekChat(id)?.info ?? null);
}

/** The modes a Codex plan can start in: the shim takes auto as Codex's Auto, anything else as its
 * Default (asking before every write and command). */
const CODEX_PLAN_MODES = ["auto", "default"] as const satisfies readonly PlanMode[];

/** An Antigravity plan's: the shim takes auto as its Normal, accepting edits as its Edits, the
 * default as its Asks. */
const ANTIGRAVITY_PLAN_MODES = ["auto", "acceptEdits", "default"] as const satisfies readonly PlanMode[];
const ANTIGRAVITY_WORDS: Record<PlanMode, (typeof ACP_MODES)[number]> = { auto: "normal", acceptEdits: "edits", default: "asks" };

/** The modes the chat's plan can start in, in the menu's order; an Antigravity chat's only those
 * its process offers. */
export function planModes(id: number): readonly PlanMode[] {
  const agent = planAgent(id);
  if (agent === "codex") return CODEX_PLAN_MODES;
  if (agent !== "antigravity") return PLAN_MODES;
  const offered = offeredModes(ACP_MODES, peekChat(id)?.info ?? null);
  return ANTIGRAVITY_PLAN_MODES.filter((mode) => offered.includes(ANTIGRAVITY_WORDS[mode]));
}

/** Whether the chat's model is known to have auto mode: before the models are listed, it isn't,
 * rather than a plan starting in a mode the CLI might refuse. Codex's Auto and Antigravity's
 * Normal are every model's. */
export function planAutoOn(id: number): boolean {
  if (planAgent(id) !== "claude") return true;
  const chat = peekChat(id);
  const info = chat?.info ?? null;
  return modelOf(info, chat?.model ?? info?.model ?? null)?.supportsAutoMode === true;
}

/** The mode a plan starts in: a picked auto that the model hasn't goes back to accepting edits;
 * a mode the chat's agent hasn't, to its first (in a Codex chat, accepting edits is its Auto). */
export function planModeOf(id: number, mode: PlanMode): PlanMode {
  if (planAgent(id) !== "claude") {
    const modes = planModes(id);
    return modes.includes(mode) ? mode : (modes[0] ?? "auto");
  }
  return mode === "auto" && !planAutoOn(id) ? "acceptEdits" : mode;
}

/** The icon a plan's mode is drawn with: Antigravity's Normal and Ask first as its own modes' chips
 * are. */
export function planIcon(agent: Agent, mode: PlanMode) {
  if (agent === "antigravity") return MODE_ICONS[mode === "auto" ? "default" : mode === "default" ? "asks" : mode];
  return MODE_ICONS[mode];
}

/** What starting in each mode is called under the screen's question, in each agent's words. */
const STARTS_IN: Record<Agent, Record<PlanMode, Key>> = {
  claude: {
    acceptEdits: "chatInput.plan.startsIn.acceptEdits",
    auto: "chatInput.plan.startsIn.auto",
    default: "chatInput.plan.startsIn.default",
  },
  codex: {
    acceptEdits: "chatInput.plan.startsIn.auto.codex",
    auto: "chatInput.plan.startsIn.auto.codex",
    default: "chatInput.plan.startsIn.default.codex",
  },
  antigravity: {
    acceptEdits: "chatInput.plan.startsIn.acceptEdits.antigravity",
    auto: "chatInput.plan.startsIn.auto.antigravity",
    default: "chatInput.plan.startsIn.default.antigravity",
  },
};

/** What starting in `mode` is called, in the words of the chat's agent. */
export function startsIn(id: number, mode: PlanMode): Key {
  return STARTS_IN[planAgent(id)][planModeOf(id, mode)];
}

/** The plan's own title: its first line when that is a top heading (`# …`). */
export function planTitle(plan: string): string {
  const first = plan.split("\n").find((line) => line.trim().length > 0) ?? "";
  const match = /^#\s+(.+?)\s*#*\s*$/.exec(first.trim());
  return match ? match[1] : "";
}
