<script setup lang="ts">
import { LogicalSize } from "@tauri-apps/api/dpi";
import { emitTo, listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";

import Highlight from "../components/Highlight.vue";
import Icon from "../components/Icon.vue";
import PitwallGlyph from "../components/PitwallGlyph.vue";
import Marquee from "../components/Marquee.vue";
import Spinner from "../components/Spinner.vue";
import ServerDot from "../components/ServerDot.vue";
import { draft } from "../lib/capture";
import { deltaIsOn, sendToDelta, tellDeltaAsked } from "../lib/deltaAsk";
import { bareUrl, claudeState, commandStatus, gitLine, meta, uptime } from "../lib/format";
import { byRank, fuzzy, searchProjects, type ProjectMatch } from "../lib/fuzzy";
import { useHudWindow } from "../lib/hud/bare";
import { projectTick, type ProjectTick } from "../lib/hud/tick";
import { t } from "../lib/i18n";
import { generalOpen, openFolderFromOutside, openFromOutside, openTarget } from "../lib/open";
import { pages, type Page, type PageEntry } from "../lib/pages";
import { glass } from "../lib/glass";
import { composing, isLinux, keys, primary } from "../lib/platform";
import { GROW, stillMotion } from "../lib/slide";
import { projectAgent } from "../lib/start";
import { api, now, snapshot } from "../lib/store";
import type { CommandView, Folder, Project, ProjectLink } from "../lib/types";
import { agentOf } from "../lib/types";
import { partOf } from "../lib/agentParts";

/** A card's add-and-give button, in its project's agent's words. */
import DeltaMark from "../window/assistant/DeltaMark.vue";
import { useCapture } from "./capture";
import CaptureNote from "./CaptureNote.vue";

const WIDTH = 640;
const MAX_HEIGHT = 540;
/** How much of the kit's pane the desktop shows through (`data-alpha`): a dark veil at night, a pale
 * one at dusk, never a blur (WebGL can't read the desktop). Not on Linux, whose window is opaque. */
const VEIL = "0.94";

type FolderMatch = { folder: Folder; score: number; hits: Set<number> };
type CommandMatch = { project: Project; command: CommandView; score: number; hits: Set<number> };
type LinkMatch = { project: Project; link: ProjectLink; score: number; hits: Set<number> };
type PageMatch = { page: PageEntry; score: number; hits: Set<number> };

/** One row of the list: a project, a project's command or link, a page of the window, a folder
 * from the projects folder, (while a card is written, `+`) a project the card can go to, or (`?`)
 * the question to Delta, answered quietly or on the Overview (`show`). */
type Item =
  | { kind: "ask"; key: string; show: boolean; hits: Set<number> }
  | { kind: "project"; key: string; project: Project; hits: Set<number> }
  | { kind: "card"; key: string; project: Project; hits: Set<number> }
  | { kind: "command"; key: string; project: Project; command: CommandView; hits: Set<number> }
  | { kind: "link"; key: string; project: Project; link: ProjectLink; hits: Set<number> }
  | { kind: "page"; key: string; page: PageEntry; hits: Set<number> }
  | { kind: "folder"; key: string; folder: Folder; hits: Set<number> };

/** A row's state tick on its left, as every list has it (lib/hud/tick): a project's agent alone; none
 * for a command (its run is its mark's, as a server's is its dot's), a link, a page or a folder. */
function rowTick(item: Item): ProjectTick | null {
  if (item.kind === "project" || item.kind === "card") return projectTick(item.project);
  return null;
}

/** The rows' light comes in one after another as the window opens (`data-delay`, seconds), a step
 * apart; the eighth row on comes with the eighth. */
const rowDelay = (i: number): string => (Math.min(i, 8) * 0.025).toFixed(3);

/** A row whose name isn't searched has no letters to mark. */
const NO_HITS = new Set<number>();

/** Commands shown under the projects while typing; `>` lists them all. */
const MIXED_COMMANDS = 6;
/** Links shown under them; `@` lists them all. */
const MIXED_LINKS = 4;

const query = ref("");
/** The highlighted row, by its key: a re-sort (Claude, a server starting) moves the row, not the
 * highlight. */
const selectedKey = ref<string | null>(null);
/** Where the highlighted row last was, for when it leaves the list. */
let lastIndex = 0;
const input = ref<HTMLInputElement | null>(null);
const panel = ref<HTMLElement | null>(null);
const list = ref<HTMLElement | null>(null);
/** The panel is up: its height glides (fitWindow). Off while hidden, on a frame after the window
 * appears. */
const shown = ref(false);

// The panel comes in at every show as the main window's menus do, the kit's own entrance (its glass
// whole from the first frame, the rim drawn round, the frontier sweeping, the rows after their
// `data-delay`, glass and words fading in over POP_IN), and is left unseen at every hide, so a show
// never starts from the last one's frame (lib/hud/bare).
useHudWindow(panel);

function reveal(): void {
  shown.value = false;
  requestAnimationFrame(() => requestAnimationFrame(() => (shown.value = true)));
}

/** The window went away (blur, Esc, a pick): its height changes at once until the next opening,
 * and a card's open project list (in the top layer, out of the panel's fade) goes with it. */
function conceal(): void {
  shown.value = false;
  noteView.value?.closeList();
}

/** The note under the field, while a card's is open. */
const noteView = ref<InstanceType<typeof CaptureNote> | null>(null);

/** `+`: a board card written here (./capture). The field holds its title then, and the list the
 * projects it can go to; the highlight is the project chosen. */
const capture = useCapture({
  query,
  field: () => input.value,
  note: () => noteView.value,
  chosen: () => (current.value?.kind === "card" ? current.value.project.path : null),
  choose: chooseProject,
});
const { on: capturing, noteOpen, looked, counts, error: captureError, busy: captureBusy, waiting: cardWaiting, shots } = capture;
/** The note shows under the field (its project still among those listed). */
const noting = computed(() => capturing.value && noteOpen.value && current.value?.kind === "card");

/** The highlight on the row of the project at `path`, among those a card can go to. */
function chooseProject(path: string | null): void {
  const at = items.value.findIndex((item) => item.kind === "card" && item.project.path === path);
  if (at >= 0) select(at);
}

/** What the field holds: the search, or the title of the card being written. */
const field = computed({
  get: () => (capturing.value ? draft.title : query.value),
  set: (text: string) => {
    if (capturing.value) draft.title = text;
    else query.value = text;
  },
});

const matches = computed<ProjectMatch[]>(() => {
  const projects = snapshot.value?.projects ?? [];
  const q = query.value.trim().toLowerCase();
  if (!q) return byRank(projects).map((project) => ({ project, score: 0, hits: new Set<number>() }));
  return searchProjects(projects, q);
});

/** Subfolders of the projects folder (Settings), read each time the switcher opens. */
const folders = ref<Folder[]>([]);
const projectsDir = computed(() => snapshot.value?.settings.projectsDir ?? null);
const dirName = computed(() => projectsDir.value?.split(/[\\/]/).filter(Boolean).pop() ?? "");

/** When no project matches, the folders in the projects folder that aren't projects yet. */
const folderMatches = computed<FolderMatch[]>(() => {
  const q = query.value.trim().toLowerCase();
  if (!q || matches.value.length) return [];

  const listed = new Set((snapshot.value?.projects ?? []).map((p) => p.path));
  const found: FolderMatch[] = [];

  for (const folder of folders.value) {
    if (listed.has(folder.path)) continue;
    const hit = fuzzy(folder.name, q);
    if (hit) found.push({ folder, score: hit.score, hits: new Set(hit.hits) });
  }

  return found.sort((a, b) => b.score - a.score).slice(0, 50);
});

/** `>` at the start lists only commands, as in VS Code's command palette; `@` only links; `/` the
 * window's pages. */
const commandMode = computed(() => query.value.trimStart().startsWith(">"));
const linkMode = computed(() => query.value.trimStart().startsWith("@"));
const pageMode = computed(() => query.value.trimStart().startsWith("/"));
/** `?` while Delta is on: what follows is a question to it (lib/deltaAsk); while it is off, `?` is
 * searched as any other character. */
const deltaOn = computed(() => deltaIsOn());
const askMode = computed(() => deltaOn.value && query.value.trimStart().startsWith("?"));
const question = computed(() => (askMode.value ? query.value.trimStart().slice(1).trim() : ""));
const needle = computed(() => (commandMode.value || linkMode.value || pageMode.value ? query.value.trimStart().slice(1) : query.value).trim().toLowerCase());
const anyCommands = computed(() => (snapshot.value?.projects ?? []).some((p) => p.commands.length));
const anyLinks = computed(() => (snapshot.value?.projects ?? []).some((p) => p.settings.links?.length));
const anyProjects = computed(() => (snapshot.value?.projects ?? []).length > 0);

/**
 * Every project's commands that match: by the command's name, by project and name together
 * ("cog mig"), or by the command line. Running ones first among equals; with `>` and nothing
 * typed, all of them in list order.
 */
const commandMatches = computed<CommandMatch[]>(() => {
  const q = needle.value;
  if (linkMode.value || (!commandMode.value && !q)) return [];

  const found: CommandMatch[] = [];

  (snapshot.value?.projects ?? []).forEach((project, order) => {
    project.commands.forEach((command, at) => {
      if (!q) {
        found.push({ project, command, score: -(order * 1000 + at), hits: new Set() });
        return;
      }

      const byName = fuzzy(command.name, q);
      const byBoth = fuzzy(`${project.name} ${command.name}`, q);
      const byLine = fuzzy(command.command, q);
      const best = Math.max(byName?.score ?? -Infinity, (byBoth?.score ?? -Infinity) * 0.8, (byLine?.score ?? -Infinity) * 0.5);

      if (best > -Infinity) {
        found.push({ project, command, score: best + (command.status === "running" ? 0.5 : 0), hits: new Set(byName?.hits ?? []) });
      }
    });
  });

  found.sort((a, b) => b.score - a.score);
  return commandMode.value ? found : found.slice(0, MIXED_COMMANDS);
});

/**
 * Every project's links that match: by the link's name, by project and name together
 * ("tel stag"), or by the address. With `@` and nothing typed, all of them in list order.
 */
const linkMatches = computed<LinkMatch[]>(() => {
  const q = needle.value;
  if (commandMode.value || (!linkMode.value && !q)) return [];

  const found: LinkMatch[] = [];

  (snapshot.value?.projects ?? []).forEach((project, order) => {
    (project.settings.links ?? []).forEach((link, at) => {
      if (!q) {
        found.push({ project, link, score: -(order * 1000 + at), hits: new Set() });
        return;
      }

      const byName = fuzzy(link.name, q);
      const byBoth = fuzzy(`${project.name} ${link.name}`, q);
      const byUrl = fuzzy(bareUrl(link.url), q);
      const best = Math.max(byName?.score ?? -Infinity, (byBoth?.score ?? -Infinity) * 0.8, (byUrl?.score ?? -Infinity) * 0.5);

      if (best > -Infinity) found.push({ project, link, score: best, hits: new Set(byName?.hits ?? []) });
    });
  });

  found.sort((a, b) => b.score - a.score);
  return linkMode.value ? found : found.slice(0, MIXED_LINKS);
});

/**
 * The window's pages that match, by their names in the language shown; with `/` and nothing
 * typed, all of them as the sidebar lists them.
 */
const pageMatches = computed<PageMatch[]>(() => {
  const q = needle.value;
  // Kontrol noktası is there while Bitbucket or GitHub is, and Posta while it is on, as in the sidebar.
  const hosts = snapshot.value?.hosts;
  const mail = !!snapshot.value?.settings.integrations?.mail?.on;
  const shown = pages.filter((page) => (page.id !== "checkpoint" || !!(hosts?.bitbucket || hosts?.github)) && (page.id !== "mail" || mail) && (page.id !== "gchat" || !!snapshot.value?.settings.integrations?.gchat?.on) && (page.id !== "canvases" || !!snapshot.value?.canvasWindow));
  if (!q) return shown.map((page) => ({ page, score: 0, hits: new Set<number>() }));

  const found: PageMatch[] = [];

  for (const page of shown) {
    const hit = fuzzy(t(page.label), q);
    if (hit) found.push({ page, score: hit.score, hits: new Set(hit.hits) });
  }

  return found.sort((a, b) => b.score - a.score);
});

/** What the list shows: with `/` pages only, with `>` commands only, with `@` links only; else
 * projects, then matching commands and links; else folders. */
const items = computed<Item[]>(() => {
  if (capturing.value) return capture.projects.value.map((project) => ({ kind: "card", key: `k:${project.path}`, project, hits: NO_HITS }));
  if (askMode.value)
    return [
      { kind: "ask", key: "a:here", show: false, hits: NO_HITS },
      { kind: "ask", key: "a:show", show: true, hits: NO_HITS },
    ];
  if (pageMode.value) return pageMatches.value.map(({ page, hits }) => ({ kind: "page", key: `g:${page.id}`, page, hits }));

  const commands: Item[] = commandMatches.value.map(({ project, command, hits }) => ({ kind: "command", key: `c:${project.path}:${command.id}`, project, command, hits }));
  if (commandMode.value) return commands;

  const links: Item[] = linkMatches.value.map(({ project, link, hits }, at) => ({ kind: "link", key: `l:${project.path}:${at}:${link.url}`, project, link, hits }));
  if (linkMode.value) return links;

  const projects: Item[] = matches.value.map(({ project, hits }) => ({ kind: "project", key: `p:${project.path}`, project, hits }));
  if (projects.length || commands.length || links.length) return [...projects, ...commands, ...links];

  return folderMatches.value.map(({ folder, hits }) => ({ kind: "folder", key: `f:${folder.path}`, folder, hits }));
});

const count = computed(() => items.value.length);
/** The highlighted row's place: where its key is now; if it left the list, the row that took its
 * place (the last one when the list got shorter). */
const index = computed(() => {
  const at = items.value.findIndex((item) => item.key === selectedKey.value);
  return at >= 0 ? at : Math.max(0, Math.min(lastIndex, count.value - 1));
});
const current = computed<Item | null>(() => items.value[index.value] ?? null);
/** "Add and give" names the agent the card's project gives its cards to. */
const addGive = computed(() => t(current.value?.kind === "card" ? partOf(projectAgent(current.value.project)).words.addGive : "capture.addGive"));

/** Highlights the row at `at` (↑/↓, the pointer, a new query). */
function select(at: number): void {
  lastIndex = at;
  selectedKey.value = items.value[at]?.key ?? null;
}

// The list changed (a state event, a query): the highlight stays on its row, or takes the row
// that fell into its place.
watch(items, () => select(index.value));

// The project a card would go to is another one: the card's note closes when its project left
// the list (./capture: chosenChanged), so the row that took its place is seen before any Return.
watch(() => (current.value?.kind === "card" ? current.value.project.path : null), capture.chosenChanged);

/** The id the input's `aria-activedescendant` points at. */
function optionId(item: Item): string {
  return `option-${encodeURIComponent(item.key)}`;
}
const selected = computed(() => (current.value?.kind === "project" ? current.value.project : null));
/** A command marked "ask first" waits here for a second ↵. */
const confirming = ref<string | null>(null);

async function loadFolders(): Promise<void> {
  folders.value = await api.projectFolders();
}

function detail(p: Project): string {
  return [meta(p, now.value), gitLine(p.git)].filter(Boolean).join("  ·  ");
}

/** ↵ on a project: with Claude waiting on you there, its waiting session; else the project as
 * Settings › Projects says for the switcher (lib/open). */
function open(p: Project | null): void {
  if (!p) return;
  conceal();
  if (p.claude) void api.openClaude(p.path);
  else openFromOutside(p.path);
}

/** What ↵ on the selected project does, for the foot. */
const OPEN_HINTS = { terminal: "open.terminal", list: "sessions.openProject", editor: "common.openInEditor", files: "files.show" } as const;

function toggle(p: Project | null): void {
  if (!p || p.status === "busy") return;
  void api.act(p.path, p.status === "running" ? "stop" : "start");
}

/** A folder from the projects folder: ↵ opens it as Settings › Projects says for the switcher (in
 * Pitwall's window it is added first, lib/open), ⌘↵ (Ctrl+Enter) only adds it to Pitwall. */
function openFolder(folder: Folder | null, add: boolean): void {
  if (!folder) return;
  if (add) {
    void api.addProject(folder.path);
    return;
  }
  conceal();
  void openFolderFromOutside(folder.path);
}

/** What ↵ on a folder does, for the foot. */
const FOLDER_HINTS = { terminal: "switcher.addAndFocusTerminal", list: "switcher.addAndGo", editor: "common.openInEditor", files: "switcher.addAndShowFiles" } as const;

function mark(command: CommandView): string {
  return { running: "●", busy: "", ok: "✓", failed: "✕", idle: "·" }[commandStatus(command, now.value)];
}

/** Pitwall's window, its terminal panel showing this command's output, on the page shown. */
function showOutput(path: string, job: string): void {
  void emitTo("main", "reveal-output", { path, job });
  void api.openWindow();
}

/**
 * A command: ↵ runs it (stops it while it runs) and the switcher goes away; ⌘↵ also shows its
 * output in Pitwall's window. One marked "ask first" wants a second ↵.
 */
function runCommand(item: Extract<Item, { kind: "command" }>, show: boolean): void {
  const { project, command } = item;
  if (command.status === "busy") return;

  if (command.status === "running") {
    if (show) showOutput(project.path, command.id);
    else {
      void api.stopCommand(project.path, command.id);
      void api.hideSwitcher();
    }
    return;
  }

  if (command.confirm && confirming.value !== item.key) {
    confirming.value = item.key;
    return;
  }

  confirming.value = null;
  void api.runCommand(project.path, command.id);
  if (show) showOutput(project.path, command.id);
  else void api.hideSwitcher();
}

/** Pitwall's window, on the project. */
function showProject(path: string): void {
  void emitTo("main", "reveal-project", { path });
  void api.openWindow();
}

/** A link: ↵ opens it (its tab comes forward if open) and the switcher goes; ⌘↵ shows its project in Pitwall's window. */
function openLink(item: Extract<Item, { kind: "link" }>, show: boolean): void {
  if (show) showProject(item.project.path);
  else {
    conceal();
    void api.openUrl(item.link.url);
  }
}

/** `?`: the question goes to Delta's chat as its bar sends one, and Pitwall's window is told, so its
 * bar opens on the answer; with `show`, the window comes up on the Overview, else it stays where it
 * is and only the switcher goes. A refusal (Delta's agent off, no projects folder) stays here. */
const asking = ref(false);
const askError = ref<string | null>(null);

async function askDelta(show: boolean): Promise<void> {
  const words = question.value;
  if (!words || asking.value) return;
  asking.value = true;
  askError.value = null;
  try {
    await sendToDelta(words);
    tellDeltaAsked(show);
    if (!show) void api.hideSwitcher();
  } catch (error) {
    askError.value = typeof error === "string" ? error : t("assistant.bar.failed");
  } finally {
    asking.value = false;
  }
}

/** A page: Pitwall's window, on it. */
function openPage(page: Page): void {
  // The canvases have no page: their window comes up where it is shown (canvas.rs, `open`).
  if (page === "canvases") return void api.canvasWindow();
  void emitTo("main", "reveal-page", { page });
  void api.openWindow();
}

/** A filter's count, as the sidebar shows it. */
function pageCount(page: PageEntry): number {
  if (page.id === "waiting") return snapshot.value?.waiting ?? 0;
  return (snapshot.value?.projects ?? []).filter(page.test ?? (() => true)).length;
}

/** A click does what ↵ does; on a project a card can go to, with ⌘ (Ctrl) what ⌘↵ does. */
function pick(item: Item, event: MouseEvent): void {
  if (item.kind === "card") capture.addTo(item.project.path, primary(event));
  else if (item.kind === "ask") void askDelta(item.show || primary(event));
  else if (item.kind === "project") open(item.project);
  else if (item.kind === "command") runCommand(item, false);
  else if (item.kind === "link") openLink(item, false);
  else if (item.kind === "page") openPage(item.page.id);
  else openFolder(item.folder, false);
}

function onKey(event: KeyboardEvent): void {
  // A key of an input method's (the Return that ends a composition) is none of the switcher's.
  if (composing(event)) return;
  // While a card is written, its own keys.
  if (capture.onKey(event)) return;

  const total = count.value;

  if (event.key === "Escape") {
    event.preventDefault();
    // Esc first takes back a pending "run?", then closes.
    if (confirming.value) confirming.value = null;
    else void api.hideSwitcher();
  } else if (event.key === "ArrowDown") {
    event.preventDefault();
    if (total) select((index.value + 1) % total);
  } else if (event.key === "ArrowUp") {
    event.preventDefault();
    if (total) select((index.value - 1 + total) % total);
  } else if (event.key === "Enter") {
    event.preventDefault();
    // A Return held down is one Return: its repeats would answer a command's "run?" by themselves.
    if (event.repeat) return;
    const item = current.value;
    if (!item) return;
    const mod = primary(event);
    if (item.kind === "folder") openFolder(item.folder, mod);
    else if (item.kind === "ask") void askDelta(item.show || mod);
    else if (item.kind === "command") runCommand(item, mod);
    else if (item.kind === "link") openLink(item, mod);
    else if (item.kind === "page") openPage(item.page.id);
    else if (item.kind === "card") return;
    else if (mod) toggle(item.project);
    else open(item.project);
  } else if (primary(event) && event.code === "KeyC" && current.value?.kind === "link" && !hasSelection()) {
    // ⌘C (Ctrl+C) on a link copies its address (text selected in the search box copies as usual).
    event.preventDefault();
    void api.copyText(current.value.link.url);
    void api.hideSwitcher();
  } else if (primary(event) && event.key.toLowerCase() === "b" && selected.value) {
    // The browser takes focus; the switcher goes as it opens.
    event.preventDefault();
    conceal();
    void api.openBrowser(selected.value.path);
  } else if (primary(event) && event.code === "KeyP") {
    // ⌘P (Ctrl+P): open Pitwall's window; the switcher closes as the window takes focus.
    event.preventDefault();
    void api.openWindow();
  }
}

function hasSelection(): boolean {
  const el = input.value;
  return !!el && el.selectionStart !== el.selectionEnd;
}

/** How tall the panel is drawn (px); null until first measured, when it fills the window. */
const panelHeight = ref<number | null>(null);
/** How tall the window was last made: the panel never stands taller than it. */
let windowHeight = window.innerHeight;
/** The latest fitting, so an earlier one still under way leaves the sizes to it. */
let fitting = 0;
let shrinking: ReturnType<typeof setTimeout> | undefined;

/**
 * The window as tall as what it shows. While the panel is up, its height glides to the new one
 * (`GROW`, as a box's does in the window): a taller window comes first and the panel grows into
 * it; a shorter one comes once the panel has shrunk, so it never cuts the panel short. The rest
 * of the window meanwhile is see-through. Hidden, the system asking for less motion, or on Linux
 * (whose window may not be see-through, and whose window managers resize it in their own time),
 * both change at once.
 */
async function fitWindow(glide = true): Promise<void> {
  const mine = ++fitting;
  await nextTick();
  const el = panel.value;
  if (!el || mine !== fitting) return;
  const parts = Array.from(el.children) as HTMLElement[];
  // What scrolls inside (the list, a card's note) counts with all it holds.
  const natural = Math.ceil(parts.reduce((sum, part) => sum + (part === list.value || part.dataset.scrolls !== undefined ? part.scrollHeight : part.offsetHeight), 2));
  // The note's open project list hangs over what is under it, and may need more.
  const wanted = Math.max(natural, noteView.value?.reach() ?? 0);
  const height = Math.min(wanted, MAX_HEIGHT);
  const win = getCurrentWindow();
  clearTimeout(shrinking);

  if (!glide || !shown.value || isLinux || stillMotion()) {
    panelHeight.value = height;
    windowHeight = height;
    await (isLinux ? api.fitSwitcher(WIDTH, height) : win.setSize(new LogicalSize(WIDTH, height)));
    return;
  }

  if (height > windowHeight) {
    windowHeight = height;
    await win.setSize(new LogicalSize(WIDTH, height));
    if (mine === fitting) panelHeight.value = height;
    return;
  }

  panelHeight.value = height;
  if (height < windowHeight) {
    shrinking = setTimeout(() => {
      if (mine !== fitting) return;
      windowHeight = height;
      void win.setSize(new LogicalSize(WIDTH, height));
    }, GROW.duration + 20);
  }
}

watch(query, (text) => {
  askError.value = null;
  // `+` first: what follows is a card's title, not a search.
  if (capture.take(text)) return;
  select(0);
  confirming.value = null;
});
// Another row: a pending "run?" is taken back.
watch(selectedKey, () => (confirming.value = null));
watch(index, async () => {
  await nextTick();
  list.value?.querySelector(".row.on")?.scrollIntoView({ block: "nearest" });
  // A card's first project: the label over it comes into sight with it.
  if (capturing.value && index.value === 0 && list.value) list.value.scrollTop = 0;
});
watch(count, () => void fitWindow());
// A card's parts come and go under the field: its projects, its note, an image, a refusal.
watch([capturing, noting, () => shots.value.length, captureError, askError], () => void fitWindow());
// The `+` was deleted: the search starts at its first row again.
watch(capturing, (on) => {
  if (!on) select(0);
});

/** While a card is written, a press on anything but a field leaves the keyboard where it is. */
function onPress(event: MouseEvent): void {
  if (capturing.value && !(event.target instanceof Element && event.target.closest("input, textarea"))) event.preventDefault();
}

/** How many cards wait in a project's "Up next"; a space until the board has answered, so the row
 * keeps its two lines. */
function queuedLine(path: string): string {
  const known = counts.value;
  if (!known) return "\u00a0";
  const waiting = known.get(path) ?? 0;
  return waiting ? t("capture.queued", { count: waiting }) : t("capture.queuedNone");
}

let unlisten: UnlistenFn | null = null;

onMounted(async () => {
  window.addEventListener("keydown", onKey);
  window.addEventListener("blur", conceal);
  unlisten = await listen("switcher-opened", async () => {
    capture.reset();
    query.value = "";
    select(0);
    void loadFolders();
    await fitWindow(false);
    reveal();
    input.value?.focus();
  });
  void fitWindow(false);
  void loadFolders();
  input.value?.focus();
  // Listening for `switcher-opened` now: on its first opening the window comes up with this.
  void api.windowReady();
});

onBeforeUnmount(() => {
  window.removeEventListener("keydown", onKey);
  window.removeEventListener("blur", conceal);
  unlisten?.();
});
</script>

<template>
  <!-- The kit's light sheet (lib/hud): a popup's pane, its glass whole from the first frame and its
       light coming in as the main window's menus' does, again at every opening. -->
  <div
    ref="panel"
    :class="['panel', { shown }]"
    :style="panelHeight === null ? undefined : { height: `${panelHeight}px` }"
    data-hroot="menu"
    data-h="pane"
    :data-cut="glass ? '10 10 10 10' : '0 0 0 0'"
    :data-alpha="glass ? VEIL : undefined"
    @mousedown="onPress"
  >
    <div class="search">
      <div class="field">
        <PitwallGlyph :size="20" class="glyph" />
        <!-- A card is written: the `+` that began it, before its title. -->
        <span v-if="capturing" class="plus" aria-hidden="true">+</span>
        <label class="sr" for="q">{{ t(capturing ? "board.dialog.title" : "switcher.label") }}</label>
        <input
          id="q"
          ref="input"
          v-model="field"
          :placeholder="t(capturing ? 'board.dialog.titlePlaceholder' : 'switcher.placeholder')"
          :maxlength="capturing ? 200 : undefined"
          autocomplete="off"
          spellcheck="false"
          role="combobox"
          aria-controls="results"
          aria-autocomplete="list"
          :aria-expanded="count > 0 && !noting"
          :aria-activedescendant="current && !noting ? optionId(current) : undefined"
          @focus="capture.titleFocused"
        />
        <!-- Nothing typed: what a first character narrows the list to, here where it is typed. A
             click types it; the keyboard stays in the field. -->
        <div v-if="!query && !capturing" class="modes">
          <button v-if="anyCommands" type="button" tabindex="-1" data-h="btn" data-quiet @mousedown.prevent @click="query = '>'"><kbd>&gt;</kbd> {{ t("common.commands") }}</button>
          <button v-if="anyLinks" type="button" tabindex="-1" data-h="btn" data-quiet @mousedown.prevent @click="query = '@'"><kbd>@</kbd> {{ t("common.links") }}</button>
          <button type="button" tabindex="-1" data-h="btn" data-quiet @mousedown.prevent @click="query = '/'"><kbd>/</kbd> {{ t("switcher.pages") }}</button>
          <!-- `?` asks Delta, while it is on. -->
          <button v-if="deltaOn" type="button" tabindex="-1" data-h="btn" data-quiet @mousedown.prevent @click="query = '?'"><kbd>?</kbd> {{ t("assistant.ask.chip") }}</button>
          <!-- `+` writes a board card; lit while one was begun and left. -->
          <button v-if="anyProjects" type="button" tabindex="-1" :class="{ kept: cardWaiting }" data-h="btn" data-quiet @mousedown.prevent @click="query = '+'"><kbd>+</kbd> {{ t("capture.chip") }}</button>
        </div>
        <span v-if="capturing" class="card-tag" data-h="btn" data-tone="run">
          <span class="card-mark"><Spinner v-if="captureBusy" :size="10" /><template v-else>+</template></span>
          {{ t("capture.chip") }}
        </span>
        <kbd v-else class="esc">{{ keys("Escape") }}</kbd>
      </div>
    </div>

    <CaptureNote
      v-if="noting && current?.kind === 'card'"
      ref="noteView"
      v-model:note="draft.note"
      :projects="capture.projects.value"
      :path="current.project.path"
      :shots="shots"
      :room="MAX_HEIGHT"
      @pick="chooseProject"
      @paste="capture.onPaste"
      @remove="capture.removeImage"
      @resized="fitWindow"
    />

    <ul
      v-else-if="items.length"
      id="results"
      ref="list"
      class="list"
      data-h="list"
      data-hclip
      role="listbox"
      :aria-label="t(capturing ? 'capture.where' : askMode ? 'assistant.ask.chip' : commandMode ? 'common.commands' : linkMode ? 'common.links' : pageMode ? 'switcher.pages' : 'common.projects')"
    >
      <template v-for="(item, i) in items" :key="item.key">
        <!-- Under the projects, the commands that match get their own heading. -->
        <li v-if="item.kind === 'command' && !commandMode && i > 0 && items[i - 1].kind !== 'command'" class="group" role="presentation">
          {{ t("common.commands") }}
        </li>
        <li v-if="item.kind === 'link' && !linkMode && i > 0 && items[i - 1].kind !== 'link'" class="group" role="presentation">
          {{ t("common.links") }}
        </li>
        <li v-if="item.kind === 'card' && i === 0" class="group" role="presentation">{{ t("capture.where") }}</li>
        <li
          :id="optionId(item)"
          :class="['row', { on: i === index, compact: item.kind === 'page' }]"
          role="option"
          :aria-selected="i === index"
          data-h="row"
          :data-state="rowTick(item)?.state"
          :data-agent="rowTick(item)?.agent"
          :data-delay="rowDelay(i)"
          @mousemove="i !== index && select(i)"
          @click="pick(item, $event)"
        >
          <template v-if="item.kind === 'project'">
            <ServerDot class="server" :project="item.project" />
            <div class="text">
              <div class="name">
                <Highlight :text="item.project.name" :hits="item.hits" />
              </div>
              <div :class="['meta', { bad: item.project.status === 'crashed' }]"><Marquee :text="detail(item.project)" /></div>
            </div>
            <span v-if="item.project.claude || item.project.claudeWorking" :class="['claude', { quiet: !item.project.claude }]">
              {{ claudeState(item.project, now) }}
            </span>
            <span v-if="item.project.status === 'busy'" class="busy"><Spinner :size="12" /></span>
          </template>

          <!-- A project a card can go to: how full its "Up next" is, and which one was looked at last. -->
          <template v-else-if="item.kind === 'card'">
            <ServerDot class="server" :project="item.project" />
            <div class="text">
              <div class="name">{{ item.project.name }}</div>
              <div class="meta">{{ queuedLine(item.project.path) }}</div>
            </div>
            <span v-if="item.project.path === looked" class="looked">{{ t("capture.lastLooked") }}</span>
          </template>

          <template v-else-if="item.kind === 'command'">
            <span :class="['cmd-mark', commandStatus(item.command, now)]">
              <Spinner v-if="item.command.status === 'busy'" :size="12" />
              <template v-else>{{ mark(item.command) }}</template>
            </span>
            <div class="text">
              <div class="name">
                <Highlight :text="item.command.name" :hits="item.hits" />
              </div>
              <div v-if="confirming === item.key" class="meta confirm">{{ t("switcher.confirmAgain", { name: item.command.name, key: keys("Enter") }) }}</div>
              <div v-else class="meta"><Marquee :text="`${item.project.name}  ·  ${item.command.command}`" /></div>
            </div>
            <span v-if="item.command.status === 'running'" class="uptime">{{ uptime(item.command.startedAt, now) }}</span>
          </template>

          <template v-else-if="item.kind === 'link'">
            <span class="folder-icon"><Icon name="link" :size="16" /></span>
            <div class="text">
              <div class="name">
                <span class="link-project">{{ item.project.name }} › </span>
                <Highlight :text="item.link.name" :hits="item.hits" />
              </div>
              <div class="meta"><Marquee :text="bareUrl(item.link.url)" /></div>
            </div>
          </template>

          <template v-else-if="item.kind === 'page'">
            <span class="folder-icon"><Icon :name="item.page.icon" :size="16" /></span>
            <div class="text">
              <div class="name">
                <Highlight :text="t(item.page.label)" :hits="item.hits" />
              </div>
            </div>
            <span v-if="item.page.test" :class="['count', { hot: item.page.id === 'waiting' && pageCount(item.page) > 0 }]">{{ pageCount(item.page) }}</span>
          </template>

          <!-- `?`: where Delta's answer opens; the question itself is the field's. -->
          <template v-else-if="item.kind === 'ask'">
            <span class="folder-icon">
              <Spinner v-if="asking && i === index" :size="12" />
              <DeltaMark v-else :agent="agentOf(snapshot?.settings.assistant?.agent)" :size="16" />
            </span>
            <div class="text">
              <div class="name">{{ t(item.show ? "assistant.ask.show" : "assistant.ask.here") }}</div>
              <div class="meta">{{ t(item.show ? "assistant.ask.showMeta" : "assistant.ask.hereMeta") }}</div>
            </div>
          </template>

          <template v-else>
            <span class="folder-icon"><Icon name="folder" :size="16" /></span>
            <div class="text">
              <div class="name">
                <Highlight :text="item.folder.name" :hits="item.hits" />
              </div>
              <div class="meta">{{ item.folder.path }}</div>
            </div>
          </template>

          <span v-if="i === index" class="enter">↵</span>
        </li>
      </template>
    </ul>

    <div v-else class="empty">
      <template v-if="commandMode && needle">{{ t("switcher.noCommandMatch", { query: needle }) }}</template>
      <template v-else-if="commandMode">{{ t("switcher.noCommands") }}</template>
      <template v-else-if="linkMode && needle">{{ t("switcher.noLinkMatch", { query: needle }) }}</template>
      <template v-else-if="linkMode">{{ t("switcher.noLinks") }}</template>
      <template v-else-if="pageMode">{{ t("switcher.noPageMatch", { query: needle }) }}</template>
      <template v-else-if="query.trim() && projectsDir">{{ t("switcher.noMatchAnywhere", { folder: dirName, query }) }}</template>
      <template v-else-if="query.trim()">
        {{ t("switcher.noMatch", { query }) }}
        <span class="hint">{{ t("switcher.chooseFolderHint") }}</span>
      </template>
      <template v-else>{{ t("switcher.noProjects") }}</template>
    </div>

    <p v-if="capturing && captureError" class="refusal" role="alert">{{ captureError }}</p>
    <p v-else-if="askMode && askError" class="refusal" role="alert">{{ askError }}</p>

    <!-- A card's keys: in its note, and in its title over the projects. -->
    <!-- The foot's rule, the kit's (its line drawn in GL, or the CSS glass's). -->
    <div class="foot-rule" data-h="rule"></div>
    <footer v-if="noting" class="foot">
      <span><kbd>{{ keys("Shift+Enter") }}</kbd> {{ t("capture.add") }}</span>
      <span><kbd>{{ keys("mod+Enter") }}</kbd> {{ addGive }}</span>
      <span><kbd>{{ keys("mod+V") }}</kbd> {{ t("capture.pasteImage") }}</span>
      <span class="grow"></span>
      <span><kbd>{{ keys("Escape") }}</kbd> {{ t("common.back") }}</span>
    </footer>
    <footer v-else-if="capturing" class="foot">
      <template v-if="current">
        <span><kbd>{{ keys("Enter") }}</kbd> {{ t("capture.add") }}</span>
        <span><kbd>{{ keys("mod+Enter") }}</kbd> {{ addGive }}</span>
        <span><kbd>{{ keys("Tab") }}</kbd> {{ t("capture.note") }}</span>
      </template>
      <span class="grow"></span>
      <span><kbd>{{ keys("Escape") }}</kbd> {{ t("common.close") }}</span>
    </footer>
    <footer v-else-if="current?.kind === 'folder'" class="foot">
      <span><kbd>{{ keys("Enter") }}</kbd> {{ t(FOLDER_HINTS[generalOpen("outside")]) }}</span>
      <span><kbd>{{ keys("mod+Enter") }}</kbd> {{ t("switcher.addToPitwall") }}</span>
      <span class="grow"></span>
      <span><kbd>{{ keys("mod+P") }}</kbd> {{ t("switcher.openPitwall") }}</span>
    </footer>
    <footer v-else-if="current?.kind === 'command'" class="foot">
      <span><kbd>{{ keys("Enter") }}</kbd> {{ t(current.command.status === "running" ? "common.stop" : "common.run") }}</span>
      <span><kbd>{{ keys("mod+Enter") }}</kbd> {{ t(current.command.status === "running" ? "switcher.showOutput" : "switcher.runAndShow") }}</span>
      <span class="grow"></span>
      <span><kbd>{{ keys("mod+P") }}</kbd> {{ t("switcher.openPitwall") }}</span>
    </footer>
    <footer v-else-if="current?.kind === 'link'" class="foot">
      <span><kbd>{{ keys("Enter") }}</kbd> {{ t("common.openInBrowser") }}</span>
      <span><kbd>{{ keys("mod+C") }}</kbd> {{ t("link.copyAddress") }}</span>
      <span><kbd>{{ keys("mod+Enter") }}</kbd> {{ t("sessions.openProject") }}</span>
      <span class="grow"></span>
      <span><kbd>{{ keys("mod+P") }}</kbd> {{ t("switcher.openPitwall") }}</span>
    </footer>
    <footer v-else-if="current?.kind === 'ask'" class="foot">
      <span><kbd>{{ keys("Enter") }}</kbd> {{ t(current.show ? "assistant.ask.show" : "assistant.ask.here") }}</span>
      <span v-if="!current.show"><kbd>{{ keys("mod+Enter") }}</kbd> {{ t("assistant.ask.show") }}</span>
      <span class="grow"></span>
      <span><kbd>{{ keys("mod+P") }}</kbd> {{ t("switcher.openPitwall") }}</span>
    </footer>
    <footer v-else-if="current?.kind === 'page'" class="foot">
      <span><kbd>{{ keys("Enter") }}</kbd> {{ t("common.open") }}</span>
      <span class="grow"></span>
      <span><kbd>{{ keys("mod+P") }}</kbd> {{ t("switcher.openPitwall") }}</span>
    </footer>
    <footer v-else class="foot">
      <!-- What the keys do to the project picked: nothing found, they do nothing. -->
      <template v-if="selected">
        <span><kbd>{{ keys("Enter") }}</kbd> {{ t(selected.claude ? "switcher.openMarkSeen" : OPEN_HINTS[openTarget(selected.path, "outside")]) }}</span>
        <span><kbd>{{ keys("mod+Enter") }}</kbd> {{ t(selected.status === "running" ? "common.stop" : "common.start") }}</span>
        <span><kbd>{{ keys("mod+B") }}</kbd> {{ t("switcher.browser") }}</span>
      </template>
      <span class="grow"></span>
      <span><kbd>{{ keys("mod+P") }}</kbd> {{ t("switcher.openPitwall") }}</span>
    </footer>
  </div>
</template>

<style>
/* The quick switcher stands over the desktop, which shows through the panel (a veil, never blurred):
   while the kit draws, its pane is that veil (data-alpha), so the host's opaque ground under the
   canvas goes (the canvas is cut at the window's corners as every bare window's is, styles/hud.css).
   Without the kit, the panel's own veil (`--sw-veil`). An opaque window (Linux without compositing,
   lib/glass) keeps the host's ground and its opaque panel. */
:root[data-hud][data-surface="switcher"]:not([data-opaque]) {
  --hud-ground: transparent;
  --sw-veil: rgba(9, 11, 16, 0.92);
}

:root[data-hud][data-surface="switcher"][data-theme="light"]:not([data-opaque]) {
  --sw-veil: rgba(244, 245, 248, 0.9);
}
</style>

<style scoped>
.panel {
  /* The kit's pane (lib/hud), the window whole: while it draws (`h-gl`) its glass, rim and cuts are
     light. Without it, the CSS glass: a HUD pane drawn in CSS alone, its corners cut, its edge a
     hairline along every side and every cut (`.panel::before`). The kit fades it in and out. */
  --cut: 10px;
  --edge: var(--line-panel);
  position: relative;
  height: 100vh;
  display: flex;
  flex-direction: column;
  background: var(--sw-veil, var(--bg-panel));
  clip-path: polygon(var(--cut) 0, calc(100% - var(--cut)) 0, 100% var(--cut), 100% calc(100% - var(--cut)), calc(100% - var(--cut)) 100%, var(--cut) 100%, 0 calc(100% - var(--cut)), 0 var(--cut));
  border-radius: 0;
  box-shadow: none;
  overflow: hidden;
}

/* While the kit draws, the pane is its light: no CSS ground, cuts or hairline. */
:root.h-gl .panel {
  background: none;
  clip-path: none;
}

:root.h-gl .panel::before {
  content: none;
}

/* A cut pane's hairline: four sides and four cuts, over what it holds and never in its way. */
.panel::before {
  content: "";
  position: absolute;
  inset: 0;
  z-index: 2;
  pointer-events: none;
  background:
    linear-gradient(var(--edge), var(--edge)) var(--cut) 0 / calc(100% - 2 * var(--cut)) 1px no-repeat,
    linear-gradient(var(--edge), var(--edge)) var(--cut) 100% / calc(100% - 2 * var(--cut)) 1px no-repeat,
    linear-gradient(var(--edge), var(--edge)) 0 var(--cut) / 1px calc(100% - 2 * var(--cut)) no-repeat,
    linear-gradient(var(--edge), var(--edge)) 100% var(--cut) / 1px calc(100% - 2 * var(--cut)) no-repeat,
    linear-gradient(to bottom right, transparent calc(50% - 0.75px), var(--edge) 50%, transparent calc(50% + 0.75px)) 0 0 / var(--cut) var(--cut) no-repeat,
    linear-gradient(to bottom left, transparent calc(50% - 0.75px), var(--edge) 50%, transparent calc(50% + 0.75px)) 100% 0 / var(--cut) var(--cut) no-repeat,
    linear-gradient(to bottom right, transparent calc(50% - 0.75px), var(--edge) 50%, transparent calc(50% + 0.75px)) 100% 100% / var(--cut) var(--cut) no-repeat,
    linear-gradient(to bottom left, transparent calc(50% - 0.75px), var(--edge) 50%, transparent calc(50% + 0.75px)) 0 100% / var(--cut) var(--cut) no-repeat;
}

/* The kit's CSS glass blurs under a pane on a layer of its own; here that layer is the hairline,
   over what the panel holds. */
.panel::before {
  border-radius: 0;
  -webkit-backdrop-filter: none;
  backdrop-filter: none;
}

/* An opaque window: square corners on the solid ground the page paints there (tokens.css). */
:root[data-opaque] .panel {
  --cut: 0px;
}

/* Its height glides as slide.ts's GROW does (fitWindow), but where the window changes at once. */
.panel.shown {
  transition: height var(--glide, 240ms) cubic-bezier(0.2, 0, 0, 1);
}

:root[data-platform="linux"] .panel {
  --glide: 0s;
}

@media (prefers-reduced-motion: reduce) {
  .panel {
    --glide: 0s;
  }
}

/* The search: the bar's own height counted whole by fitWindow (offsetHeight: no margins). */
.search {
  flex-shrink: 0;
  display: flex;
  height: 64px;
}

/* The field is the bar, its whole width and height, with no plate or frame of its own: the glyph
   over the rows' state icons, the `esc` over their right edge. */
.field {
  flex-grow: 1;
  min-width: 0;
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 0 18px 0 24px;
}

.glyph {
  color: var(--text-brand);
  flex-shrink: 0;
}

.sr {
  position: absolute;
  left: -9999px;
}

input {
  flex-grow: 1;
  min-width: 0;
  height: 100%;
  border: 0;
  outline: none;
  background: transparent;
  color: var(--text-strong);
  font: inherit;
  font-size: 18px;
  caret-color: var(--run);
}

input::placeholder {
  color: var(--text-faint);
}

kbd {
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--text-muted);
  padding: 1px 5px;
  border: 1px solid var(--line-strong);
  border-radius: 2px;
  background: var(--bg-key);
}

.esc {
  flex-shrink: 0;
}

/* The `+` a card began with, before its title: the field's own size, close to its text. */
.plus {
  flex-shrink: 0;
  margin-right: -5px;
  font-family: var(--font-mono);
  font-size: 18px;
  color: var(--run);
}

/* What the field holds while a card is written, where the prefixes were. */
.card-tag {
  flex-shrink: 0;
  box-shadow: none;
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 22px;
  padding: 0 7px;
  border-radius: 6px;
  background: var(--run-bg);
  font-size: 12px;
  color: var(--run-text);
  white-space: nowrap;
}

/* Its `+`, and the spinner in its place while the card is added. */
.card-mark {
  width: 10px;
  display: inline-flex;
  justify-content: center;
  font-family: var(--font-mono);
  color: var(--run);
}

.modes {
  flex-shrink: 0;
  display: flex;
  align-items: center;
  gap: 2px;
}

/* The kit's quiet buttons: no frame at rest, its plate lit under the pointer alone. */
.modes button {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  width: auto;
  height: 24px;
  padding: 0 6px;
  border: 0;
  background: transparent;
  font: inherit;
  font-size: 12px;
  color: var(--text-subtle);
}

.modes button:hover {
  color: var(--text);
}

/* Russian's names for the four are the longest: a little closer, so the field keeps its
   placeholder whole beside them. */
:lang(ru) .modes {
  gap: 0;
}

:lang(ru) .modes button {
  padding: 0 5px;
}

/* A card was begun and left: its prefix says so. */
.modes button.kept {
  color: var(--run-text);
}

.modes button.kept kbd {
  border-color: var(--run-line);
  background: var(--run-bg);
  color: var(--run);
}

.list {
  flex: 0 1 auto;
  min-height: 0;
  margin: 0;
  padding: 6px;
  list-style: none;
  overflow-y: auto;
  overscroll-behavior: contain;
}

/* The kit's rows: its state tick at the left, its light under the pointer, and the list's lock
   gliding to the picked one. */
.row {
  display: flex;
  align-items: center;
  gap: 12px;
  min-height: 50px;
  padding: 0 12px 0 18px;
  border-radius: 0;
  background: none;
  box-shadow: none;
}

/* The dev server's dot (ServerDot) beside the agent's bar, close to the name as in every list. */
.row > .server {
  margin: 0 -5px 0 -4px;
}

/* The CSS glass: a soft fill held in the lock's four corner brackets, as the HUD marks a pick. */
.row.on {
  --lock: var(--text-strong);
  background:
    linear-gradient(var(--lock), var(--lock)) 0 0 / 9px 1.5px no-repeat,
    linear-gradient(var(--lock), var(--lock)) 0 0 / 1.5px 9px no-repeat,
    linear-gradient(var(--lock), var(--lock)) 100% 0 / 9px 1.5px no-repeat,
    linear-gradient(var(--lock), var(--lock)) 100% 0 / 1.5px 9px no-repeat,
    linear-gradient(var(--lock), var(--lock)) 100% 100% / 9px 1.5px no-repeat,
    linear-gradient(var(--lock), var(--lock)) 100% 100% / 1.5px 9px no-repeat,
    linear-gradient(var(--lock), var(--lock)) 0 100% / 9px 1.5px no-repeat,
    linear-gradient(var(--lock), var(--lock)) 0 100% / 1.5px 9px no-repeat,
    var(--bg-lit);
}

/* While the kit draws, its lock and the card's tag plate are its light. */
:root.h-gl .row.on,
:root.h-gl .card-tag {
  background: none;
}

/* A page: one line, so all of them show at once. */
.row.compact {
  min-height: 38px;
}

.text {
  flex-grow: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.name {
  font-size: 14px;
  font-weight: 500;
  color: var(--text-name);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.meta {
  font-family: var(--font-mono);
  font-size: 12px;
  color: var(--text-subtle);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.meta.bad {
  color: var(--crash-text);
}

.claude {
  flex-shrink: 0;
  padding: 2px 8px;
  border-radius: 10px;
  background: var(--claude-bg);
  border: 1px solid var(--claude-line);
  font-size: 12px;
  color: var(--claude-text);
  white-space: nowrap;
}

.claude.quiet {
  background: transparent;
  border-color: var(--line-strong);
  color: var(--text-muted);
}

/* While the kit draws, the row's tick carries the state: the words alone, in its colour. */
:root.h-gl .claude {
  padding: 2px 0;
  border-color: transparent;
  background: none;
}

.busy {
  color: var(--text-muted);
  display: inline-flex;
}

/* The project looked at last, said quietly at its row's end. */
.looked {
  flex-shrink: 0;
  font-family: var(--font-mono);
  font-size: 11.5px;
  color: var(--text-subtle);
  white-space: nowrap;
}

/* Why a card wasn't added or given, or an image not taken. */
.refusal {
  flex-shrink: 0;
  margin: 0;
  padding: 0 16px 10px;
  font-size: 12px;
  color: var(--crash-text);
  overflow-wrap: anywhere;
}

.enter {
  flex-shrink: 0;
  width: 18px;
  text-align: center;
  font-size: 14px;
  color: var(--text-muted);
}

.empty {
  flex-shrink: 0;
  padding: 26px 20px;
  text-align: center;
  color: var(--text-muted);
}

.empty .hint {
  display: block;
  margin-top: 6px;
  font-size: 12px;
  color: var(--text-subtle);
}

.folder-icon {
  width: 16px;
  display: inline-flex;
  justify-content: center;
  flex-shrink: 0;
  color: var(--text-muted);
}

/* A link's project before its name, quieter. */
.link-project {
  font-weight: 400;
  color: var(--text-muted);
}

/* Commands: the heading under the projects, a state mark where projects have their dot. */
.group {
  padding: 8px 12px 4px;
  font-size: 11px;
  font-weight: 600;
  letter-spacing: 0.06em;
  text-transform: uppercase;
  color: var(--text-subtle);
}

.cmd-mark {
  width: 16px;
  display: inline-flex;
  justify-content: center;
  flex-shrink: 0;
  font-size: 12px;
  font-weight: 600;
  color: var(--text-faint);
}

.cmd-mark.running {
  color: var(--run);
  font-size: 10px;
}

.cmd-mark.ok {
  color: var(--run);
}

.cmd-mark.failed {
  color: var(--crash-text);
}

.cmd-mark.busy {
  color: var(--text-muted);
}

/* "Press ↵ again": the command asks before it runs. */
.meta.confirm {
  font-family: inherit;
  color: var(--claude-soft);
}

.uptime {
  flex-shrink: 0;
  font-family: var(--font-mono);
  font-size: 12px;
  color: var(--text-muted);
}

/* A filter's count, as in the window's sidebar. */
.count {
  flex-shrink: 0;
  font-size: 12px;
  color: var(--text-subtle);
  font-variant-numeric: tabular-nums;
}

.count.hot {
  color: var(--claude);
  font-weight: 700;
}

/* At the panel's foot under its rule, also while the panel is taller than what it shows: as it
   shrinks to fit, or while a card's open project list makes it taller than the note. */
.foot-rule {
  flex-shrink: 0;
  height: 1px;
  margin-top: auto;
}

.foot {
  flex-shrink: 0;
  display: flex;
  align-items: center;
  gap: 16px;
  height: 38px;
  padding: 0 16px;
  font-size: 12px;
  color: var(--text-subtle);
}

.foot span {
  display: inline-flex;
  align-items: center;
  gap: 6px;
}

/* Windows and Linux spell the keys out (Ctrl+Enter), which takes room: each hint stays on one
   line, and those that don't fit drop off the end (they wrap onto a line out of sight). */
:root:not([data-platform="mac"]) .foot {
  flex-wrap: wrap;
  gap: 0 12px;
  overflow: hidden;
}

:root:not([data-platform="mac"]) .foot .grow {
  order: 1;
}

:root:not([data-platform="mac"]) .foot span {
  height: 100%;
  white-space: nowrap;
}

.grow {
  flex-grow: 1;
}
</style>
