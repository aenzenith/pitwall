// ClickUp (core/clickup.rs) as the windows use it: Settings › Integrations (the token, and the
// teams and projects bound to a list: a project's own list, else its team's), the board's "From
// ClickUp" and a card's ClickUp row. The token never comes back here:
// Settings sees its head only. Nothing of ClickUp is asked from here but through these commands.

import { invoke } from "@tauri-apps/api/core";
import { ref, shallowReactive } from "vue";

import { t, type Key } from "./i18n";
import { projectSettings } from "./projectSettings";
import { snapshot } from "./store";
import type { BoardColumn, Card, ColumnStatuses, NewImage, Project, ProjectClickUp, Snapshot, Team } from "./types";

/** Settings › Integrations › ClickUp as the core shows it. */
export type ClickUpView = {
  connected: boolean;
  /** The token's head, the rest hidden (`pk_84120377_••••`). */
  token: string | null;
  user: string | null;
  teams: string[];
  on: boolean;
  refused: boolean;
};

/** A list a project can be bound to, where it is by name; `folderId` its folder's, `start` when it
 * begins (ms) where it has a start date, as a sprint's list does. */
export type ListPlace = { id: string; name: string; space: string; folder?: string | null; folderId?: string | null; start?: number | null; team: string; teamName: string };

/** A list's statuses in its own order (`kind`: ClickUp's `open`, `custom`, `done`, `closed`), and
 * the one offered for each column. */
export type ListStatuses = { statuses: Array<{ name: string; kind: string }>; suggested: ColumnStatuses };

/** A task of the project's list: `mine` assigned to the token's account, `board` a card holds it. */
export type TaskRow = { id: string; name: string; status: string; mine: boolean; board: boolean };

/** A task picked for a card: its name and description fill the card. */
export type TaskPicked = { id: string; name: string; note: string; status: string; listName: string; board: boolean };

/** Why a ClickUp command failed: `kind` is the core's fixed reason (`clickup.error.<kind>`), `until`
 * a rate limit's end (ms), `text` the board's own words when the card itself was refused. */
export type ClickUpFailure = { kind: string; until?: number; text?: string };

export const clickup = {
  view: () => invoke<ClickUpView>("clickup_view"),
  connect: (token: string) => invoke<ClickUpView>("clickup_connect", { token }),
  disconnect: () => invoke<ClickUpView>("clickup_disconnect"),
  setOn: (on: boolean) => invoke("clickup_set_on", { on }),
  lists: () => invoke<ListPlace[]>("clickup_lists"),
  statuses: (list: string) => invoke<ListStatuses>("clickup_statuses", { list }),
  tasks: (path: string) => invoke<TaskRow[]>("clickup_tasks", { path }),
  task: (task: string) => invoke<TaskPicked>("clickup_task", { task }),
  take: (path: string, ids: string[]) => invoke<Card[]>("clickup_take", { path, ids }),
  add: (path: string, title: string, note: string, images: NewImage[], task: string) => invoke<Card>("clickup_add", { path, title, note, images, task }),
  link: (card: string, task: string) => invoke("clickup_link", { card, task }),
  unlink: (card: string) => invoke("clickup_unlink", { card }),
  retry: (card: string) => invoke("clickup_retry", { card }),
  open: (task: string) => invoke("clickup_open", { task }),
  /** The list a team's projects that have none of their own work with, or none (`updateTeamClickUp`). */
  team: (id: string, bound: ProjectClickUp | null) => invoke("team_clickup", { id, clickup: bound }),
};

/** The team project `path` is in, as the snapshot has it. */
export function teamOf(snap: Snapshot | null | undefined, path: string): Team | undefined {
  return snap?.settings.teams?.find((team) => team.projects.includes(path));
}

/** Per team: its list as this window last wrote it, until the core has answered and a snapshot
 * had time to show it, so a second pick lands on the first. */
const teamPending = shallowReactive(new Map<string, ProjectClickUp | null>());
let teamWrites: Promise<unknown> = Promise.resolve();

/** A team's list as this window last wrote it: the snapshot's, or a newer change on top. */
export function teamClickUp(team: Team): ProjectClickUp | undefined {
  return teamPending.has(team.id) ? (teamPending.get(team.id) ?? undefined) : team.clickup;
}

/** A team's list changed (`change` given the newest one, none for unbound), written in order. */
export function updateTeamClickUp(id: string, change: (now: ProjectClickUp | undefined) => ProjectClickUp | undefined): void {
  const team = snapshot.value?.settings.teams?.find((known) => known.id === id);
  if (!team) return;
  const next = change(teamClickUp(team)) ?? null;
  teamPending.set(id, next);
  teamWrites = teamWrites
    .then(() => clickup.team(id, next))
    .catch(() => undefined)
    .then(() => {
      setTimeout(() => {
        if (teamPending.get(id) === next) teamPending.delete(id);
      }, 1500);
    });
}

/** The ClickUp list a project works with: its own, else its team's (core: `Settings::clickup_of`). */
export function clickupOf(snap: Snapshot | null | undefined, project: Project): ProjectClickUp | undefined {
  const own = projectSettings(project).clickup;
  if (own) return own;
  const team = teamOf(snap, project.path);
  return team ? teamClickUp(team) : undefined;
}

/** Settings › Integrations › ClickUp as last asked (`loadClickUpView`), shared by its row and its part. */
export const clickupView = ref<ClickUpView | null>(null);
/** "Connect" waits for ClickUp's answer: the row says it is checking. */
export const clickupConnecting = ref(false);
/** A project to bind, asked for from outside Settings (the picker of a board whose project is bound
 * to no list): Settings › Integrations › ClickUp opens on it, and this goes back to null. */
export const clickupBindAsked = ref<string | null>(null);

export async function loadClickUpView(): Promise<void> {
  try {
    clickupView.value = await clickup.view();
  } catch {
    // Kept as it was: the next look asks again.
  }
}

/** The token's lists as read, for every project's list pick in Settings (ClickUpProject): the page's
 * memory only, kept until Settings closes and dropped with the token (`forgetClickUpLists`). */
export const clickupLists = ref<ListPlace[] | null>(null);
let listsAsking: Promise<ListPlace[]> | null = null;

/** The lists, read once while Settings is open: Settings › Integrations › ClickUp asks for them as
 * it shows, and every project's pick takes the same, never asking again. A failure leaves nothing
 * kept, so the next ask reads them again. */
export function readClickUpLists(): Promise<ListPlace[]> {
  if (clickupLists.value) return Promise.resolve(clickupLists.value);
  if (!listsAsking) {
    const asking: Promise<ListPlace[]> = clickup
      .lists()
      .then((lists) => {
        if (listsAsking === asking) clickupLists.value = lists;
        return lists;
      })
      .finally(() => {
        if (listsAsking === asking) listsAsking = null;
      });
    listsAsking = asking;
  }
  return listsAsking;
}

/** Settings closed, or the token changed, went or was turned down: the lists read are no one's now. */
export function forgetClickUpLists(): void {
  clickupLists.value = null;
  listsAsking = null;
}

/** ClickUp's own site, for "Open in ClickUp" before a token is given. */
export const CLICKUP_SITE = "https://app.clickup.com/settings/apps";

/** Settings › Integrations has ClickUp on (it is, until the user turns it off). */
export function clickupOn(snap: Snapshot | null | undefined): boolean {
  return snap?.settings.integrations?.clickup?.on !== false;
}

/** ClickUp can be asked: on, and a token kept. */
export function clickupReady(snap: Snapshot | null | undefined): boolean {
  return clickupOn(snap) && !!snap?.clickup?.connected;
}

/** A failure as the core sent it, or anything else thrown, as a `ClickUpFailure`. */
export function failureOf(reason: unknown): ClickUpFailure {
  if (reason && typeof reason === "object" && typeof (reason as ClickUpFailure).kind === "string") return reason as ClickUpFailure;
  return { kind: "network", text: typeof reason === "string" ? reason : undefined };
}

const KINDS = new Set(["off", "token", "team", "limit", "notFound", "status", "refused", "server", "timeout", "network", "answer", "noList", "onBoard", "link", "save"]);

/** A failure's words: the board's own when the card was refused, else the reason's fixed text. */
export function failureText(reason: unknown): string {
  const failure = failureOf(reason);
  if (failure.text) return failure.text;
  return t((KINDS.has(failure.kind) ? `clickup.error.${failure.kind}` : "clickup.error.network") as Key);
}

/** Where a list is, by name: its space, its folder when it has one, and itself. */
export function listPath(list: { space: string; folder?: string | null; name: string }): string {
  return [list.space, list.folder, list.name].filter(Boolean).join(" › ");
}

/** A folder's current sprint among its lists, as the core finds it (core/clickup.rs,
 * `current_sprint`): the latest that has begun by `now`, else the first to begin after it, else the
 * folder's last list. */
export function currentSprint(lists: ListPlace[], now: number): ListPlace | undefined {
  const dated = lists.filter((list) => typeof list.start === "number");
  const begun = dated.filter((list) => list.start! <= now).sort((a, b) => b.start! - a.start!)[0];
  const next = dated.sort((a, b) => a.start! - b.start!)[0];
  return begun ?? next ?? lists[lists.length - 1];
}

/** A project's ClickUp list made from a list picked (or a folder's current sprint, `sprint` its
 * folder), with the statuses offered for its columns. */
export function bindTo(list: ListPlace, statuses: ColumnStatuses, before?: ProjectClickUp, sprint?: string): ProjectClickUp {
  return {
    list: list.id,
    name: list.name,
    space: list.space,
    ...(list.folder ? { folder: list.folder } : {}),
    team: list.team,
    teamName: list.teamName,
    ...(sprint ? { sprint } : {}),
    statuses,
    write: before?.write ?? true,
  };
}

/** Pasted text that is a task's link, as ClickUp's app copies it: the core takes the id out of it. */
export function isTaskLink(text: string): boolean {
  return /^(https:\/\/)?app\.clickup\.com\/t\//.test(text.trim());
}

/** Task names that hold every word of `query`, in any letter case. */
export function matches(name: string, query: string): boolean {
  const words = query.toLocaleLowerCase().split(/\s+/).filter(Boolean);
  const text = name.toLocaleLowerCase();
  return words.every((word) => text.includes(word));
}

/** The columns in the board's order, for the status each writes. */
export const CLICKUP_COLUMNS: BoardColumn[] = ["queued", "claude", "review", "done"];
