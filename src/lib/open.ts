// Where a project opens from each place (Settings › Projects, a project's settings): its terminal
// in the terminal panel, its Files window, its editor, or the project in Pitwall's list. Pitwall's
// choice is in its settings, a project's own in its settings; both are read leniently here, a
// value not known being the default.

import { emitTo } from "@tauri-apps/api/event";
import { ref } from "vue";

import { chosenTab, openPanelOn, revealTab } from "./panel";
import { projectSettings } from "./projectSettings";
import { api, panelPlace, snapshot } from "./store";
import type { OpenSettings, OpenTarget } from "./types";

/** A double click or ↵ on its row in the list (`list`), a double click on it on the window's
 * other pages (`pages`: the Overview, the Today page), and from outside the window (`outside`:
 * the menu bar's popover, the quick switcher, the mini tower). */
export type OpenFrom = keyof OpenSettings;

/** What each place can open, its default first: its terminal, everywhere (the user's word,
 * 2026-10-22). The list doesn't open a project in itself. */
export const OPEN_TARGETS: Record<OpenFrom, readonly OpenTarget[]> = {
  list: ["terminal", "files", "editor"],
  pages: ["terminal", "list", "editor", "files"],
  outside: ["terminal", "list", "editor", "files"],
};

export const OPEN_LABELS = { terminal: "open.terminal", files: "open.files", editor: "open.editor", list: "open.list" } as const;

/** A page asks the window for the project in the list (WindowApp takes it). */
export const listRequest = ref<{ path: string; at: number } | null>(null);

/**
 * A project brought up on its terminal from outside the window (the popover, the quick switcher,
 * the mini tower, a Claude session brought up): the page shown selects it too, where it lists it
 * (the Projects page's list, the Overview's lanes, the Today page's lanes, the Garage's list),
 * so its details show beside the terminal. The page stays the one it is; only the page shown at
 * that moment takes it. The Projects page's list, filtered away from it, goes to every project.
 */
export const pickRequest = ref<{ path: string; at: number } | null>(null);

export function pickOnPage(path: string): void {
  pickRequest.value = { path, at: Date.now() };
}

function known(from: OpenFrom, value: unknown): OpenTarget | undefined {
  return OPEN_TARGETS[from].find((target) => target === value);
}

/** Pitwall's choice for `from`. */
export function generalOpen(from: OpenFrom): OpenTarget {
  return known(from, snapshot.value?.settings.open?.[from]) ?? OPEN_TARGETS[from][0];
}

/** Where the project at `path` opens from `from`: its own choice, else Pitwall's. One that isn't
 * listed has no Files window and no row: its editor. */
export function openTarget(path: string, from: OpenFrom): OpenTarget {
  const project = snapshot.value?.projects.find((p) => p.path === path);
  if (!project) return "editor";
  return known(from, projectSettings(project).open?.[from]) ?? generalOpen(from);
}

/**
 * The project's terminal in the terminal panel, the panel open and the keyboard in it, on the page
 * shown: the tab picked last in it, else its last. With none, the panel only opens on the project:
 * no tab is opened for it (the user's word, 2026-10-22).
 */
export function focusTerminal(path: string): void {
  const terminals = panelPlace(path)?.terminals ?? [];
  const chosen = chosenTab.value[path];
  const picked = chosen?.kind === "terminal" && terminals.some((term) => term.id === chosen.id) ? chosen.id : undefined;
  const id = picked ?? terminals[terminals.length - 1]?.id;
  if (id !== undefined) revealTab(path, id);
  else openPanelOn(path);
}

/** Opened in Pitwall's window: from its row in the list, or from another page. */
export function openInWindow(path: string, from: "list" | "pages"): void {
  const target = openTarget(path, from);
  if (target === "editor") void api.openEditor(path);
  // The Files window's code (its editor among it) is the main window's own, there already; the
  // popover, the switcher and the tower read this module without carrying it.
  else if (target === "files") void import("./explorer").then(({ showFiles }) => showFiles(path));
  else if (target === "terminal") focusTerminal(path);
  else listRequest.value = { path, at: Date.now() };
}

/** Opened from outside the window: its editor, or Pitwall's window on its terminal, its Files
 * window or the project in the list. */
export function openFromOutside(path: string): void {
  const target = openTarget(path, "outside");
  if (target === "editor") void api.openEditor(path);
  else revealOutside(path, target);
}

/** A folder of the projects folder that isn't listed, opened from the quick switcher: as Pitwall's
 * choice for outside the window says. Its editor; else it is added to Pitwall first, as the window
 * shows a listed project only. */
export async function openFolderFromOutside(path: string): Promise<void> {
  const target = generalOpen("outside");
  if (target === "editor") {
    void api.openEditor(path);
    return;
  }
  await api.addProject(path);
  revealOutside(path, target);
}

function revealOutside(path: string, target: "list" | "files" | "terminal"): void {
  void emitTo("main", target === "files" ? "reveal-files" : target === "terminal" ? "focus-terminal" : "reveal-project", { path });
  void api.openWindow();
}
