import { emitTo } from "@tauri-apps/api/event";

import type Icon from "../components/Icon.vue";
import { partOf } from "./agentParts";
import { agentsFor } from "./agents";
import { deltaIsOn } from "./deltaAsk";
import { phase } from "./format";
import { t } from "./i18n";
import type { MenuEntry, MenuPoint } from "./nativeMenu";
import { isMac, isWindows } from "./platform";
import { api } from "./store";
import type { Agent, Folder, Project } from "./types";

/**
 * A project's menu, wherever its row is right-clicked: the terminals' project column, the Projects
 * list, the Overview's tower, the checkpoint, the Garage (each drawn by window/ProjectMenu in the
 * kit's look), and the popover and the mini tower (the system's menu, `nativeProjectMenu`, since
 * the kit's would not fit in their windows). Its rows are made here, the same everywhere; what a
 * row does beyond the core (a tab, an output, the Files window, the settings, a new command, a
 * job of the laps') is the window's (`ProjectMenuActs`). A page adds its own rows under the list,
 * above the removal (`extra`).
 */

type IconName = InstanceType<typeof Icon>["$props"]["name"];

export type ProjectMenuTarget = { kind: "project"; path: string } | { kind: "folder"; folder: Folder } | { kind: "root"; path: string };
export type MenuDot = "on" | "bad" | "busy" | "idle";

export type ProjectMenuSubItem = {
  kind: "item";
  key: string;
  label: string;
  dot?: MenuDot;
  /** A running command's: its click stops it. */
  stop?: boolean;
  /** A command marked "ask first": its row asks before it runs. */
  confirm?: boolean;
  icon?: IconName;
  agent?: Agent;
  enabled: boolean;
  run: () => void;
};
export type ProjectMenuSubEntry = { kind: "sep"; key: string } | ProjectMenuSubItem;

export type ProjectMenuItem = {
  kind: "item";
  key: string;
  label: string;
  icon?: IconName;
  agent?: Agent;
  keys?: string;
  /** Its list to the right. */
  sub?: ProjectMenuSubEntry[];
  enabled: boolean;
  danger?: boolean;
  run?: () => void;
};
export type ProjectMenuEntry = { kind: "head"; key: string; label: string; dot: MenuDot; meta?: string } | { kind: "sep"; key: string } | ProjectMenuItem;

/** A new tab's kind: a shell, a chat with the agent named, or an agent's terminal. */
export type OpenKind = "shell" | `chat:${Agent}` | Agent;

/** What a row does that the window it is in does its own way. */
export type ProjectMenuActs = {
  /** The dev server's output, in the panel. */
  output: (path: string) => void;
  /** A new tab of the project's: a shell, a chat or an agent's session, as "+" opens them. */
  open: (path: string, kind: OpenKind) => void;
  files: (path: string) => void;
  settings: (path: string) => void;
  newCommand: (path: string) => void;
  /** The Turlar page's new job, to run in the projects folder. */
  lap: (path: string) => void;
  /** A folder of the projects folder just added: shown. */
  pick: (path: string) => void;
  /** Delta's bar, the project's name in its field for the question to follow. */
  delta: (path: string) => void;
};

export function menuSep(key: string): { kind: "sep"; key: string } {
  return { kind: "sep", key };
}

function revealLabel(): string {
  return t(isMac ? "files.reveal.mac" : isWindows ? "files.reveal.windows" : "files.reveal.linux");
}

function commandDot(status: Project["commands"][number]["status"]): MenuDot {
  if (status === "running") return "on";
  if (status === "failed") return "bad";
  if (status === "busy") return "busy";
  return "idle";
}

/** The project's commands, then "New command…". */
function commandsSub(p: Project, acts: ProjectMenuActs): ProjectMenuSubEntry[] {
  const made: ProjectMenuSubEntry[] = p.commands.map((command): ProjectMenuSubItem => {
    const running = command.status === "running";
    return {
      kind: "item",
      key: `command-${command.id}`,
      label: command.name,
      dot: commandDot(command.status),
      stop: running,
      confirm: command.confirm && !running,
      enabled: command.status !== "busy",
      run: () => void (running ? api.stopCommand(p.path, command.id) : api.runCommand(p.path, command.id)),
    };
  });
  if (made.length) made.push(menuSep("cs"));
  made.push({ kind: "item", key: "new-command", label: t("projectMenu.newCommand"), icon: "plus", enabled: true, run: () => acts.newCommand(p.path) });
  return made;
}

/** The project's links, each opened in the browser. */
function linksSub(p: Project): ProjectMenuSubEntry[] {
  return (p.settings.links ?? []).map((link, at): ProjectMenuSubItem => ({
    kind: "item",
    key: `link-${at}`,
    label: link.name || link.url,
    icon: "link",
    enabled: true,
    run: () => void api.openUrl(link.url),
  }));
}

/** A new tab: a shell, then a chat with each agent that has one and each agent's terminal, as "+"
 * lists them. */
function terminalSub(path: string, acts: ProjectMenuActs): ProjectMenuSubItem[] {
  const made: ProjectMenuSubItem[] = [{ kind: "item", key: "shell", label: t("terminal.newTab"), icon: "terminal", enabled: true, run: () => acts.open(path, "shell") }];
  const chats = agentsFor("chat");
  for (const agent of chats) {
    const label = chats.length > 1 ? `${t("chat.new")} · ${t(partOf(agent).newChat)}` : t("chat.new");
    made.push({ kind: "item", key: `chat-${agent}`, label, icon: "chat", enabled: true, run: () => acts.open(path, `chat:${agent}`) });
  }
  for (const agent of agentsFor("tab")) made.push({ kind: "item", key: agent, label: t(partOf(agent).newTab), agent, enabled: true, run: () => acts.open(path, agent) });
  return made;
}

function serverDot(p: Project): MenuDot {
  if (p.status === "running") return "on";
  if (p.status === "crashed") return "bad";
  if (p.status === "busy") return "busy";
  return "idle";
}

/** A listed project: its dev server under a head that says how it is, its commands (a running one's
 * click stops it) and its links, each in a list to the right, a new tab of the terminal, its files,
 * its editor and Finder, its star, its notifications, its settings, the page's own rows and, when
 * it was added, its removal. */
function projectEntries(p: Project, acts: ProjectMenuActs, extra: ProjectMenuEntry[], keys: boolean): ProjectMenuEntry[] {
  const busy = p.status === "busy";
  // A server a VS Code window runs is that window's: it is shown, never started or stopped here.
  const own = !p.owner;
  const head: ProjectMenuEntry = {
    kind: "head",
    key: "server",
    label: busy ? phase(p) : t(`status.${p.status}`),
    dot: serverDot(p),
    meta: p.status === "running" && p.port ? `:${p.port}` : undefined,
  };
  const server: ProjectMenuEntry[] = [];
  if (p.status === "running") {
    server.push(
      { kind: "item", key: "browser", label: t("common.openInBrowser"), icon: "external", enabled: true, run: () => void api.openBrowser(p.path) },
      { kind: "item", key: "output", label: t("switcher.showOutput"), icon: "pulse", enabled: true, run: () => acts.output(p.path) },
      { kind: "item", key: "restart", label: t("common.restart"), icon: "restart", enabled: own, run: () => void api.act(p.path, "restart") },
      { kind: "item", key: "stop", label: t("common.stop"), icon: "stop", enabled: own, run: () => void api.act(p.path, "stop") },
    );
  } else {
    server.push({ kind: "item", key: "start", label: t("common.start"), icon: "play", enabled: own && !busy, run: () => void api.act(p.path, "start") });
    if (p.status === "crashed" || busy) server.push({ kind: "item", key: "output", label: t("switcher.showOutput"), icon: "pulse", enabled: true, run: () => acts.output(p.path) });
  }

  const made: ProjectMenuEntry[] = [head, ...server, menuSep("s1")];
  // While Delta is on: its bar, the question begun with the project's name (the user's pick, 14 Dec).
  if (deltaIsOn()) made.push({ kind: "item", key: "delta", label: t("assistant.ask.menu"), icon: "sparkles", enabled: true, run: () => acts.delta(p.path) });
  made.push({ kind: "item", key: "commands", label: t("common.commands"), icon: "terminal", sub: commandsSub(p, acts), enabled: true });
  const links = linksSub(p);
  if (links.length) made.push({ kind: "item", key: "links", label: t("common.links"), icon: "link", sub: links, enabled: true });
  made.push({ kind: "item", key: "new", label: t("projectMenu.newIn"), icon: "plus", sub: terminalSub(p.path, acts), enabled: true });
  made.push(
    menuSep("s2"),
    { kind: "item", key: "files", label: t("files.show"), icon: "files", keys: keys && isMac ? "⇧⌘E" : undefined, enabled: true, run: () => acts.files(p.path) },
    { kind: "item", key: "editor", label: t("common.openInEditor"), icon: "editor", enabled: true, run: () => void api.openEditor(p.path) },
    { kind: "item", key: "reveal", label: revealLabel(), icon: "folder-open", enabled: true, run: () => void api.revealFolder(p.path) },
    menuSep("s3"),
    {
      kind: "item",
      key: "star",
      label: t(p.favourite ? "projectMenu.unfavourite" : "window.addFavourite"),
      icon: p.favourite ? "star-filled" : "star",
      enabled: true,
      run: () => void api.setFavourite(p.path, !p.favourite),
    },
    { kind: "item", key: "mute", label: t(p.muted ? "notifications.unmute" : "notifications.mute"), icon: p.muted ? "bell" : "bell-off", enabled: true, run: () => void api.muteProject(p.path, !p.muted) },
    { kind: "item", key: "settings", label: t("detail.projectSettings"), icon: "settings", enabled: true, run: () => acts.settings(p.path) },
  );
  if (extra.length) made.push(menuSep("s-page"), ...extra);
  // Out of the list, star and all, as the list's own menu takes it.
  if (p.added || p.favourite) made.push(menuSep("s4"), { kind: "item", key: "remove", label: t("window.removeProject"), icon: "trash", danger: true, enabled: true, run: () => void api.removeProject(p.path) });
  return made;
}

/** Added to Pitwall without a star (as the quick switcher adds one), or with one; then shown. */
async function addFolder(path: string, star: boolean, acts: ProjectMenuActs): Promise<void> {
  try {
    await api.addProject(path);
    if (star) await api.setFavourite(path, true);
    acts.pick(path);
  } catch {
    // Not added: the column's row stays a folder's.
  }
}

/** A folder of the projects folder that isn't listed: added and shown, added with a star, its
 * editor and Finder. */
function folderEntries(folder: Folder, acts: ProjectMenuActs): ProjectMenuEntry[] {
  return [
    { kind: "item", key: "add", label: t("projectMenu.addAndOpen"), icon: "plus", enabled: true, run: () => void addFolder(folder.path, false, acts) },
    { kind: "item", key: "add-star", label: t("projectMenu.addAndStar"), icon: "star", enabled: true, run: () => void addFolder(folder.path, true, acts) },
    menuSep("f1"),
    { kind: "item", key: "editor", label: t("common.openInEditor"), icon: "editor", enabled: true, run: () => void api.openEditor(folder.path) },
    { kind: "item", key: "reveal", label: revealLabel(), icon: "folder-open", enabled: true, run: () => void api.revealFolder(folder.path) },
  ];
}

/** The projects folder (core/root.rs), no project: its new tabs as "+" lists them, a job of the
 * laps' in it, and Finder. */
function rootEntries(path: string, acts: ProjectMenuActs): ProjectMenuEntry[] {
  const tabs = terminalSub(path, acts).map((entry): ProjectMenuItem => ({ kind: "item", key: entry.key, label: entry.label, icon: entry.icon, agent: entry.agent, enabled: entry.enabled, run: entry.run }));
  return [
    ...tabs,
    menuSep("r1"),
    { kind: "item", key: "lap", label: t("projectMenu.addLap"), icon: "laps", enabled: true, run: () => acts.lap(path) },
    menuSep("r2"),
    { kind: "item", key: "reveal", label: revealLabel(), icon: "folder-open", enabled: true, run: () => void api.revealFolder(path) },
  ];
}

/** The menu's rows for `target`, its project as the snapshot has it now (`project`; none: the page's
 * own rows alone). `keys`: "Show files" shows its keys (where the window takes them). */
export function projectMenuEntries(target: ProjectMenuTarget, project: Project | null, acts: ProjectMenuActs, extra: ProjectMenuEntry[] = [], keys = true): ProjectMenuEntry[] {
  if (target.kind === "folder") return folderEntries(target.folder, acts);
  if (target.kind === "root") return rootEntries(target.path, acts);
  return project ? projectEntries(project, acts, extra, keys) : extra;
}

/* ---------- the system's menu, in the windows the kit's has no room in ---------- */

/** What a window other than Pitwall's own asks of it from a project's menu (`project-act`): done
 * there (WindowApp), its window brought up. */
export type ProjectAct = { path: string; act: "output" | "files" | "settings" | "newCommand" | "lap" | "delta" | OpenKind };

function inMain(ask: ProjectAct): void {
  void emitTo("main", "project-act", ask);
  void api.openWindow();
}

/** The popover's and the mini tower's: each row that reaches beyond the core is done in Pitwall's
 * window. */
export const actsInMain: ProjectMenuActs = {
  output: (path) => inMain({ path, act: "output" }),
  open: (path, kind) => inMain({ path, act: kind }),
  files: (path) => inMain({ path, act: "files" }),
  settings: (path) => inMain({ path, act: "settings" }),
  newCommand: (path) => inMain({ path, act: "newCommand" }),
  lap: (path) => inMain({ path, act: "lap" }),
  pick: () => undefined,
  delta: (path) => inMain({ path, act: "delta" }),
};

/** A command's row in the system's menu: a running one checked (its click stops it); one marked
 * "ask first" a list of its own whose one row asks, as the kit's row does on its first click. */
function nativeSub(entry: ProjectMenuSubEntry): MenuEntry {
  if (entry.kind === "sep") return "separator";
  if (entry.confirm) return { text: entry.label, enabled: entry.enabled, items: [{ text: t("projectMenu.runAgain", { name: entry.label }), action: entry.run }] };
  if (entry.dot) return { text: entry.label, enabled: entry.enabled, checked: entry.dot === "on", action: entry.run };
  return { text: entry.label, enabled: entry.enabled, action: entry.run };
}

/** The same rows as the system's menu: the server's head a line that can't be picked. */
export function nativeProjectMenu(entries: ProjectMenuEntry[]): MenuEntry[] {
  return entries.map((entry): MenuEntry => {
    if (entry.kind === "sep") return "separator";
    if (entry.kind === "head") return { text: `${t("common.devServer")} · ${entry.label}${entry.meta ? ` ${entry.meta}` : ""}`, enabled: false };
    if (entry.sub) return { text: entry.label, enabled: entry.enabled, items: entry.sub.map(nativeSub) };
    return { text: entry.label, enabled: entry.enabled, action: entry.run };
  });
}

/* ---------- the main window's menu, for its pages ---------- */

type Opener = (at: MenuPoint, target: ProjectMenuTarget, extra: ProjectMenuEntry[]) => void;
let opener: Opener | null = null;

/** The main window's menu (WindowApp) takes the pages' right clicks. */
export function registerProjectMenu(open: Opener | null): void {
  opener = open;
}

/** A page's right click on a project's row: its menu at the pointer, with the page's own rows. */
export function showProjectMenu(at: MenuPoint, target: ProjectMenuTarget, extra: ProjectMenuEntry[] = []): void {
  opener?.(at, target, extra);
}
