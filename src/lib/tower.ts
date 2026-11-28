// The mini tower's arithmetic: which projects it lists, in which order, and what each says at its
// right end. Pure: the tower's page (tower/Tower.vue) draws from it.

import { duration } from "./day";
import { phase } from "./format";
import { t } from "./i18n";
import type { Project, TowerSettings } from "./types";

/** The tower's settings before the core has sent any, and for what an older core doesn't send. */
export const TOWER_DEFAULTS: TowerSettings = { on: false, form: "list", hideStopped: true, allSpaces: true, shortcut: false, shortcutKeys: "Ctrl+Alt+KeyK" };

export function towerSettings(stored: Partial<TowerSettings> | undefined): TowerSettings {
  return { ...TOWER_DEFAULTS, ...stored, form: stored?.form === "strip" ? "strip" : "list" };
}

/** Neither runs nor has Claude in it: what "hide stopped" leaves out. A crash stays. */
export function isIdle(project: Project): boolean {
  return project.status === "stopped" && !project.claude && !project.claudeWorking;
}

/** The tower's order: who waits on you, then Claude at work, then what runs, crashed, and the rest;
 * within each, the list's own order. */
export function towerOrder(projects: Project[]): Project[] {
  const rank = (project: Project): number => {
    if (project.claude) return 0;
    if (project.claudeWorking) return 1;
    if (project.status === "running" || project.status === "busy") return 2;
    if (project.status === "crashed") return 3;
    return 4;
  };
  return projects.map((project, index) => ({ project, index })).sort((a, b) => rank(a.project) - rank(b.project) || a.index - b.index).map((entry) => entry.project);
}

/**
 * Three letters for each project, as a timing tower writes its drivers: the code set in the
 * project's settings, else the first three letters of the name, and for a name already taken, its
 * first letter with the next free pair, then with a number. A code set for two projects is the
 * first one's. By path.
 */
export function codes(projects: Project[]): Map<string, string> {
  const taken = new Set<string>();
  const result = new Map<string, string>();
  for (const project of projects) {
    const own = project.settings.code;
    if (!own || taken.has(own)) continue;
    taken.add(own);
    result.set(project.path, own);
  }
  for (const project of projects) {
    if (result.has(project.path)) continue;
    const letters = project.name.toLocaleUpperCase("en").replace(/[^\p{L}\p{N}]/gu, "");
    const chars = [...letters];
    const candidates = [chars.slice(0, 3).join("")];
    // The first letter of each part: `pitlane-docs` is `PD` and one more letter.
    const parts = project.name.split(/[^\p{L}\p{N}]+/u).filter(Boolean);
    if (parts.length > 1) {
      const initials = parts.map((part) => [...part.toLocaleUpperCase("en")][0]).join("");
      candidates.push([...(initials + chars.slice(1).join(""))].slice(0, 3).join(""));
    }
    for (let i = 2; i < chars.length - 1; i++) candidates.push(chars[0] + chars[i] + chars[i + 1]);
    for (let n = 2; n < 100; n++) candidates.push(`${chars.slice(0, 2).join("") || "P"}${n}`);
    const code = candidates.find((candidate) => candidate.length > 0 && !taken.has(candidate)) ?? "?";
    taken.add(code);
    result.set(project.path, code);
  }
  return result;
}

/**
 * The projects in the tower's order (who waits on you, Claude at work, what runs, the rest),
 * split in two: `shown`, and the `idle` ones left out while `hideStopped`.
 */
export function towerRows(projects: Project[], hideStopped: boolean): { shown: Project[]; idle: Project[] } {
  const ordered = towerOrder(projects);
  if (!hideStopped) return { shown: ordered, idle: [] };
  return { shown: ordered.filter((project) => !isIdle(project)), idle: ordered.filter(isIdle) };
}

/** What a row says at its right end, and in which ink: Claude's, a crash's, the plain one, or a
 * faint one for what stands still. */
export type TowerState = { text: string; tone: "claude" | "crash" | "plain" | "faint" };

/** How long since `at`, as short as the day's timeline writes it: `< 1 min`, `14 min`, `1 h 05 min`. */
function since(at: number, now: number): string {
  return duration(Math.max(1, now - at));
}

/** The session the project's waiting turn is of. */
function asker(project: Project): Project["claudeSessions"][number] | undefined {
  const waiting = project.claudeSessions.filter((session) => session.phase === "waiting");
  return waiting.find((session) => session.turn?.at === project.claude?.at) ?? waiting[0];
}

/**
 * What matters most about a project, in a few letters: what Claude waits on you with (a
 * permission's tool, else for how long), how long Claude has been at work (the hook tells; without
 * it the server speaks), a crash, a start or stop under way, the port, or that it stands still.
 */
export function towerState(project: Project, now: number): TowerState {
  const turn = project.claude;
  if (turn) {
    const what = t(({ permission: "tower.permission", asking: "tower.asking", finished: "tower.finished" } as const)[turn.kind]);
    const tool = turn.kind === "permission" ? asker(project)?.tool : undefined;
    return { text: `${what} · ${tool ?? since(turn.at, now)}`, tone: "claude" };
  }

  const began = project.claudeSessions.filter((session) => session.phase === "working" && session.since).map((session) => session.since as number);
  if (project.claudeWorking && began.length) return { text: since(Math.min(...began), now), tone: "claude" };

  if (project.status === "crashed") return { text: t("tower.crashed"), tone: "crash" };
  if (project.status === "busy") return { text: phase(project), tone: "plain" };
  if (project.status === "running") return { text: project.port ? `:${project.port}` : t("phase.starting"), tone: "plain" };
  return { text: t("server.stopped"), tone: "faint" };
}

/** The Claude session a row's button brings up: the one that waits on you, else the first at
 * work; null when Claude waits with a turn no session is listed for (the core finds it then). */
export function towerSession(project: Project): string | null {
  return (asker(project) ?? project.claudeSessions.find((session) => session.phase === "working"))?.id ?? null;
}
