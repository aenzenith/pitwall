import { getCurrentWindow } from "@tauri-apps/api/window";
import type { UnlistenFn } from "@tauri-apps/api/event";
import { computed, ref } from "vue";

import { ago, agoDays, homePath } from "./format";
import { language, t, type Key } from "./i18n";
import { api, now, snapshot } from "./store";
import type { DiskEnd, DiskFolder, DiskLock, DiskShown, DiskState, DiskWay } from "./types";

/** The Garage's Disk tab: null until the core answers. */
export const disk = ref<DiskState | null>(null);

/** The folders picked, by id. Kept while the app runs, never stored; one that locks meanwhile
 * counts for nothing (`picked`). */
const chosen = ref<ReadonlySet<string>>(new Set());

/** Sizes are read again on opening the tab once they are this old. */
const STALE_MS = 10 * 60_000;

let heard = 0;

/** Hears `disk` (sent to the main window as it changes) and asks for the state as it stands. */
export async function connectDisk(): Promise<UnlistenFn> {
  const unlisten = await getCurrentWindow().listen<DiskState>("disk", (event) => {
    heard++;
    disk.value = event.payload;
  });
  await loadDisk();
  return unlisten;
}

/** Asks for the state again: what runs is looked at anew, no size is. */
export async function loadDisk(): Promise<void> {
  const before = heard;
  try {
    const state = await api.diskState();
    // An event that came in meanwhile is newer.
    if (heard === before) disk.value = state;
  } catch {
    // Kept as it was; the next `disk` event fills it.
  }
}

export async function measure(): Promise<void> {
  await api.diskMeasure().catch(() => undefined);
}

/** The tab came up: measured when it never was, or a while ago. */
export async function openDisk(): Promise<void> {
  await loadDisk();
  const state = disk.value;
  if (!state || state.measuring || state.cleaning) return;
  if (state.measuredAt === null || Date.now() - state.measuredAt > STALE_MS) await measure();
}

/* ---------- picks ---------- */

/** One that can be picked: measured, nothing against it. */
const free = (folder: DiskFolder): boolean => !folder.lock && folder.size !== null;

export const picked = computed(() => (disk.value?.folders ?? []).filter((folder) => free(folder) && chosen.value.has(folder.id)));

export function toggle(row: DiskRow): void {
  if (!row.free || disk.value?.cleaning) return;
  const next = new Set(chosen.value);
  for (const { id } of row.folders) if (row.on) next.delete(id);
    else next.add(id);
  chosen.value = next;
}

/** Deletes `folders`, the ones the dialog showed; the picks are over with it. */
export async function clean(folders: readonly DiskFolder[]): Promise<string | null> {
  chosen.value = new Set();
  try {
    await api.diskClean(folders.map((folder) => folder.id));
    return null;
  } catch (error) {
    return String(error);
  }
}

/* ---------- rows ---------- */

/** A line of the list: a project's folders that come back the same way and stand the same, one
 * thing that is only shown, or what the last clean-up did (`end`). `text`: how it comes back, or
 * why it can't go; `note`: a word more. */
export type DiskRow = {
  key: string;
  title: string;
  what: string;
  where: string;
  size: number | null;
  text: string;
  note: string;
  mark: "check" | "lock" | "busy" | "done" | "none";
  free: boolean;
  on: boolean;
  folders: DiskFolder[];
  /** What the Garage installs back, and with which commands. */
  install: { project: string; ecosystems: string[]; commands: string } | null;
};

const sum = (sizes: ReadonlyArray<number | null>): number | null => (sizes.some((size) => size === null) ? null : sizes.reduce<number>((all, size) => all + (size ?? 0), 0));

function grouped<T extends DiskFolder>(folders: readonly T[], extra: (folder: T) => string): T[][] {
  const groups = new Map<string, T[]>();
  for (const folder of folders) {
    const { way } = folder;
    const key = JSON.stringify([folder.project, way.kind, way.kind === "install" && way.garage, folder.leftover, folder.lock, extra(folder)]);
    groups.set(key, [...(groups.get(key) ?? []), folder]);
  }
  return [...groups.values()];
}

const kindText = (folder: DiskFolder): string => t(folder.leftover ? "deps.disk.kind.leftover" : `deps.disk.kind.${folder.way.kind}`);

const commandsOf = (folders: readonly DiskFolder[]): string => [...new Set(folders.flatMap(({ way }) => (way.kind === "install" ? [way.command] : [])))].join(", ");

/** How folders come back, in a sentence. */
export function wayText(folders: readonly DiskFolder[]): string {
  const { way } = folders[0];
  return way.kind === "install" ? t(way.garage ? "deps.disk.way.garage" : "deps.disk.way.install", { command: commandsOf(folders) }) : t(WAYS[way.kind]);
}

const WAYS: Record<Exclude<DiskWay["kind"], "install">, Key> = { build: "deps.disk.way.build", itself: "deps.disk.way.itself", script: "deps.disk.way.script" };

export function lockText(lock: DiskLock): string {
  switch (lock.why) {
    case "linkedFrom":
    case "holds":
    case "process":
      return t(`deps.disk.lock.${lock.why}`, { name: lock.name });
    case "server":
    case "command":
    case "editor":
    case "processUnknown":
      return lock.name === null ? t(`deps.disk.lock.${lock.why}`) : t(`deps.disk.lock.${lock.why}Named`, { name: lock.name });
    default:
      return t(`deps.disk.lock.${lock.why}`);
  }
}

function folderRow(folders: DiskFolder[], ends: ReadonlyMap<string, DiskEnd>, going: ReadonlySet<string>): DiskRow {
  const [first] = folders;
  const isFree = folders.every(free);
  const size = sum(folders.map((folder) => folder.size));
  const end = ends.get(first.id);
  const changed = Math.max(...folders.map((folder) => folder.changed));
  const busy = folders.some((folder) => going.has(folder.id)) || (size === null && !first.lock);
  return {
    key: folders.map((folder) => folder.id).join("\n"),
    title: first.name,
    what: kindText(first),
    where: folders.map((folder) => folder.folder).join(", "),
    size,
    text: first.lock ? lockText(first.lock) : wayText(folders),
    note: end && end.end !== "cleaned" ? endText(end) : changed ? t("deps.disk.changed", { ago: agoDays(changed, now.value) }) : "",
    mark: busy ? "busy" : isFree ? "check" : "lock",
    free: isFree,
    on: isFree && folders.every((folder) => chosen.value.has(folder.id)),
    folders,
    install: null,
  };
}

/** What became of a folder that wasn't wholly deleted. */
function endText(end: DiskEnd): string {
  if (end.end === "kept") return end.lock ? t("deps.disk.end.kept", { reason: lockText(end.lock) }) : "";
  return t(end.end === "partly" ? "deps.disk.end.partly" : "deps.disk.end.failed");
}

function endRow(folders: DiskEnd[]): DiskRow {
  const [first] = folders;
  const cleaned = first.end === "cleaned";
  const { way } = first;
  const install = cleaned && way.kind === "install" && way.garage ? { project: first.project, ecosystems: [...new Set(folders.flatMap((folder) => (folder.way.kind === "install" ? [folder.way.ecosystem] : [])))], commands: commandsOf(folders) } : null;
  return {
    key: `end\n${folders.map((folder) => folder.id).join("\n")}`,
    title: first.name,
    what: kindText(first),
    where: folders.map((folder) => folder.folder).join(", "),
    size: cleaned ? 0 : null,
    text: cleaned ? t("deps.disk.end.cleaned", { size: diskSize(sum(folders.map((folder) => folder.size)) ?? 0) }) : endText(first),
    note: install ? t("deps.disk.end.install") : cleaned ? wayText(folders) : "",
    mark: cleaned ? "done" : "none",
    free: false,
    on: false,
    folders,
    install,
  };
}

const SHOWN: Record<DiskShown["kind"], Key> = { claude: "deps.disk.shown.sessions", codex: "deps.disk.shown.sessions.codex", logs: "deps.disk.shown.logs", venv: "deps.disk.shown.venv", shared: "deps.disk.shown.shared" };

/** A path in a listed project as it is from there; any other from the home folder. */
function inProject(path: string): string {
  const project = snapshot.value?.projects.find((each) => path.startsWith(each.path) && /[\\/]/.test(path[each.path.length] ?? ""));
  return project ? path.slice(project.path.length + 1) : homePath(path);
}

function shownRow(items: DiskShown[]): DiskRow {
  const [first] = items;
  const what = t(SHOWN[first.kind]);
  const recent = items.reduce((all, item) => all + item.recent, 0);
  const size = sum(items.map((item) => item.size));
  return {
    key: items.map((item) => item.path).join("\n"),
    title: first.name ?? what,
    what: first.name ? what : "",
    where: items.map((item) => inProject(item.path)).join(", "),
    size,
    text: t("deps.disk.shown.only"),
    note: recent ? t("deps.disk.shown.recent", { size: diskSize(recent) }) : "",
    mark: size === null ? "busy" : "lock",
    free: false,
    on: false,
    folders: [],
    install: null,
  };
}

/** The list, the largest first; over it what the last clean-up took away, in sight with the way
 * back of the packages. */
export const diskRows = computed<DiskRow[]>(() => {
  const state = disk.value;
  if (!state) return [];
  const here = new Set(state.folders.map((folder) => folder.id));
  const ends = new Map((state.done?.ends ?? []).map((end) => [end.id, end]));
  const going = new Set(state.cleaning ?? []);
  const shown = new Map<string, DiskShown[]>();
  for (const item of state.shown) {
    const key = item.kind === "claude" || item.kind === "codex" ? item.kind : item.path;
    shown.set(key, [...(shown.get(key) ?? []), item]);
  }
  const rows = [
    ...grouped(state.folders, (folder) => JSON.stringify([ends.get(folder.id)?.end, ends.get(folder.id)?.lock, going.has(folder.id)])).map((folders) => folderRow(folders, ends, going)),
    ...[...shown.values()].map(shownRow),
  ];
  // Measured for the first time, they stand as they were found until every size is in: a list that
  // sorts itself at each one is no list to read.
  if (state.measuredAt !== null) rows.sort((a, b) => (b.size ?? -1) - (a.size ?? -1) || a.title.localeCompare(b.title) || a.key.localeCompare(b.key));
  return [...grouped((state.done?.ends ?? []).filter((end) => !here.has(end.id)), (end) => end.end).map(endRow), ...rows];
});

/* ---------- sums ---------- */

const total = (folders: ReadonlyArray<{ size: number | null }>): number => folders.reduce((all, { size }) => all + (size ?? 0), 0);

/** What the whole list takes, what of it can go and what is picked of that. */
export const diskSums = computed(() => {
  const state = disk.value;
  const folders = state?.folders ?? [];
  return { listed: total(folders) + total(state?.shown ?? []), free: total(folders.filter(free)), picked: total(picked.value) };
});

/** A size as the disk's own window tells it, a tenth of a gigabyte the least that shows there. */
export function diskSize(bytes: number): string {
  const units = ["B", "KB", "MB", "GB", "TB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1000 && unit < units.length - 1) {
    value /= 1024;
    unit++;
  }
  const digits = unit > 2 && value < 100 ? 1 : 0;
  return `${new Intl.NumberFormat(language.value, { maximumFractionDigits: digits }).format(value)} ${units[unit]}`;
}

/** `7 projects · sizes measured 1 min ago`. */
export const diskSubtitle = computed(() => {
  const state = disk.value;
  if (!state) return "";
  const parts = [t("deps.projects", { count: new Set(state.folders.map((folder) => folder.project)).size })];
  if (state.measuring) parts.push(t("deps.disk.measuring"));
  else if (state.measuredAt) parts.push(t("deps.disk.measured", { ago: ago(state.measuredAt, now.value) }));
  return parts.join(" · ");
});
