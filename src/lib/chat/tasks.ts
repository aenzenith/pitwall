import type { Key } from "../i18n";
import { t } from "../i18n";
import type { TaskEntry, TaskStep, ToolEntry } from "./store";
import { toolLook, VERBS } from "./tools";

/**
 * Görevler as Y4 draws it (the user's pick of 8 Dec): the strip over the status line, the card's
 * list in two groups with each task's children under it, and the watch of one task beside it.
 */

/** A task's name in its row: a Codex job as Codex's, a subagent by what it was given. */
export function taskTitle(task: TaskEntry): string {
  if (task.kind === "codex") return task.description ? `Codex · ${task.description}` : "Codex";
  if (task.description) return task.description;
  if (task.kind === "agent") return task.agentType ?? t("chat.task.agent");
  if (task.kind === "shell") return t("chat.task.shell");
  return t("chat.task.other");
}

/** Its tag beside the name: the subagent's type (a plugin's without its plugin) and model, a
 * shell's word, where it runs. */
export function taskTag(task: TaskEntry): string | null {
  if (task.kind === "agent") {
    const type = task.agentType?.replace(/^[^:]+:/, "") ?? null;
    return [type, task.model].filter(Boolean).join(" · ") || null;
  }
  if (task.kind === "shell") return task.background ? `${t("chat.task.shellTag")} · ${t("chat.task.background")}` : t("chat.task.shellTag");
  if (task.background) return t("chat.task.background");
  return null;
}

/** A shell's name is its command line: drawn as code. */
export function titleMono(task: TaskEntry): boolean {
  return task.kind === "shell" && !!task.description;
}

/** "3 dk 40 sn" */
export function duration(ms: number): string {
  const seconds = Math.max(0, Math.round(ms / 1000));
  if (seconds < 60) return t("chat.time.seconds", { count: seconds });
  return t("chat.time.minutes", { minutes: Math.floor(seconds / 60), seconds: seconds % 60 });
}

/** "3:40", "1:02:03": the strip's clock. */
export function clock(ms: number): string {
  const seconds = Math.max(0, Math.floor(ms / 1000));
  const h = Math.floor(seconds / 3600);
  const m = Math.floor((seconds % 3600) / 60);
  const s = String(seconds % 60).padStart(2, "0");
  return h ? `${h}:${String(m).padStart(2, "0")}:${s}` : `${m}:${s}`;
}

export type Placed = { task: TaskEntry; child: boolean; /** another child of its parent comes after it */ more: boolean };

/** The tasks in the order the list and the strip draw them: each with its children right under
 * it, in the order they came. A child whose parent isn't among `tasks` stands on its own. */
export function placed(tasks: TaskEntry[]): Placed[] {
  const keys = new Set(tasks.map((task) => task.key));
  const children = new Map<string, TaskEntry[]>();
  for (const task of tasks) {
    if (!task.parent || !keys.has(task.parent)) continue;
    const list = children.get(task.parent);
    if (list) list.push(task);
    else children.set(task.parent, [task]);
  }
  const out: Placed[] = [];
  for (const task of tasks) {
    if (task.parent && keys.has(task.parent)) continue;
    out.push({ task, child: false, more: false });
    const own = children.get(task.key) ?? [];
    own.forEach((child, i) => out.push({ task: child, child: true, more: i < own.length - 1 }));
  }
  return out;
}

/** A task is at work while it runs or one of its children does. */
export function atWork(task: TaskEntry, tasks: TaskEntry[]): boolean {
  return task.state === "running" || tasks.some((each) => each.parent === task.key && each.state === "running");
}

/** The list's two groups: what is at work, what is over, each a family. */
export function grouped(tasks: TaskEntry[]): { running: Placed[]; over: Placed[] } {
  const all = placed(tasks);
  const running: Placed[] = [];
  const over: Placed[] = [];
  let top: TaskEntry | null = null;
  let busy = false;
  for (const row of all) {
    if (!row.child) {
      top = row.task;
      busy = atWork(top, tasks);
    }
    (busy ? running : over).push(row);
  }
  return { running, over };
}

const STEP_VERBS: Record<string, Key> = {
  "chat.tool.read": "chat.step.read",
  "chat.tool.bash": "chat.step.bash",
  "chat.tool.edit": "chat.step.edit",
  "chat.tool.write": "chat.step.write",
  "chat.tool.grep": "chat.step.grep",
  "chat.tool.glob": "chat.step.glob",
  "chat.tool.fetch": "chat.step.fetch",
  "chat.tool.webSearch": "chat.step.webSearch",
  "chat.tool.skill": "chat.step.skill",
  "chat.tool.agent": "chat.step.agent",
  "chat.tool.todos": "chat.step.todos",
};

export type StepLook = { verb: string; arg: string; mono: boolean; icon: ReturnType<typeof toolLook>["icon"] };

/** A step's row as the conversation's row of the same call reads (`toolLook`); `now`: while it
 * runs, its verb says so ("Okuyor"). */
export function stepLook(step: TaskStep, project: string, now = false): StepLook {
  const look = toolLook({ name: step.name, input: step.input, partial: "", result: null, unchecked: null, denied: false } as unknown as ToolEntry, project);
  if (step.name.startsWith("mcp__")) return { verb: now ? t("chat.step.used") : t("chat.tool.used"), arg: `${look.verb} · ${look.arg}`, mono: false, icon: look.icon };
  const past = VERBS[step.name] ?? "chat.tool.used";
  return { verb: now ? t(STEP_VERBS[past] ?? "chat.step.used") : look.verb, arg: look.arg, mono: look.mono, icon: look.icon };
}

/** What a task at work is at, for its row's second line and the strip: its step under way, else
 * the Codex job it waits on, else thinking. Null for one that isn't at work, or has no steps to
 * tell of (a shell, a Codex job). */
export function doing(task: TaskEntry, tasks: TaskEntry[], project: string): { verb: string; arg: string; mono: boolean } | null {
  if (task.state !== "running" || task.kind !== "agent") return null;
  const codex = tasks.filter((each) => each.parent === task.key && each.state === "running" && each.kind === "codex");
  const waits = { verb: t("chat.task.waitsCodex"), arg: "", mono: false };
  for (let i = task.steps.length - 1; i >= 0; i--) {
    const step = task.steps[i];
    if (step.id === null) continue;
    // The call that gave Codex its job is the wait for Codex.
    if (step.state === "running") return codex.some((each) => each.tool === step.id) ? waits : stepLook(step, project, true);
    break;
  }
  return codex.length ? waits : { verb: t("chat.task.thinking"), arg: "", mono: false };
}

/** The time the traces under the list's rows are drawn on: from the first task's start to now
 * while any runs, else to the last one's end. Null when no task has a time (read from the log). */
export function timeSpan(tasks: TaskEntry[], now: number): { from: number; to: number } | null {
  let from = Infinity;
  let to = -Infinity;
  for (const task of tasks) {
    if (task.started === null) continue;
    from = Math.min(from, task.started);
    to = Math.max(to, task.state === "running" ? now : (task.ended ?? now));
  }
  if (!Number.isFinite(from) || to <= from) return null;
  return { from, to };
}

/** A task's trace on that time, in parts of its width. */
export function trace(task: TaskEntry, span: { from: number; to: number }, now: number): { left: number; width: number } | null {
  if (task.started === null) return null;
  const whole = span.to - span.from;
  const end = task.state === "running" ? now : (task.ended ?? now);
  const left = Math.min(1, Math.max(0, (task.started - span.from) / whole));
  return { left, width: Math.max(0, Math.min(1 - left, (end - task.started) / whole)) };
}

/** The axis over the traces: five marks, the last "now" while something runs. */
export function axis(span: { from: number; to: number }, live: boolean): string[] {
  const whole = span.to - span.from;
  const marks = [0, 0.25, 0.5, 0.75, 1].map((part) => {
    const seconds = Math.round((whole * part) / 1000);
    return seconds >= 120 ? t("chat.task.axisMinutes", { count: Math.round(seconds / 60) }) : t("chat.task.axisSeconds", { count: seconds });
  });
  if (live) marks[4] = t("chat.task.now");
  return marks;
}
