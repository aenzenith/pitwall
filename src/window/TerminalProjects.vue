<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";

import { composing } from "../lib/platform";
import Highlight from "../components/Highlight.vue";
import Icon from "../components/Icon.vue";
import ServerDot from "../components/ServerDot.vue";
import Spinner from "../components/Spinner.vue";
import { WAIT_LABELS } from "../lib/board";
import { agentKey, namesAgent, rowAgent } from "../lib/format";
import { follow } from "../lib/hud/follow";
import { lift, liftAttr } from "../lib/hud/lift";
import { waitTick } from "../lib/hud/tick";
import { HUD_TICK } from "../lib/hud/types";
import { fuzzy, searchProjects } from "../lib/fuzzy";
import { t } from "../lib/i18n";
import { openOrAtWork } from "../lib/pages";
import { api, snapshot } from "../lib/store";
import type { Agent, Folder, Project, RootPlace, Turn } from "../lib/types";

/**
 * The terminals' project column (window/TerminalPanel), on the terminal's left as the history is on
 * its right: the projects the panel's picker would list (Settings › Projects › "Projects in the
 * terminal"), the open ones first, then the favourites and, with every project, the others. A click
 * shows a project in the panel; its right click is Pitwall's menu of it (ProjectMenu). Typed into
 * its search, every listed project that matches, then the folders of the projects folder that
 * aren't listed yet (`project_folders`: their names alone, read as a search begins); a folder
 * picked is added to Pitwall without a star, as the quick switcher adds one, and shown. Last, behind
 * a hairline, the projects folder itself (`Snapshot.root`, core/root.rs): no project, so no server
 * dot and no Git line, but its tabs and its agents' tick as a project's; in a search, after the
 * projects found when its name matches. Gone from the disk, it says so and leads to Settings ›
 * Projects. `overlay`: a narrow panel's, over the terminal's left side, gone once a project is
 * picked.
 */
const props = defineProps<{
  /** The panel's project. */
  project: Project;
  /** What the picker would list. */
  projects: Project[];
  /** What Claude (or Codex) waits on you with in each project, by its path. */
  waits: Map<string, Turn["kind"]>;
  /** A row's menu is open (the panel's ProjectMenu): its row stays lit until it closes. */
  menuOpen?: boolean;
  overlay?: boolean;
}>();
const emit = defineEmits<{
  /** A project to show in the panel. */
  pick: [path: string];
  /** A row's right click: the project's, the folder's or the projects folder's menu, where the pointer is. */
  menu: [event: MouseEvent, target: { kind: "project"; path: string } | { kind: "folder"; folder: Folder } | { kind: "root"; path: string }];
  /** The projects folder's row while the folder is gone: Settings › Projects, where it is picked. */
  missing: [];
  close: [];
  /** Esc with nothing typed: back to the terminal. */
  leave: [];
}>();

type Line =
  | { kind: "project"; key: string; project: Project; hits: Set<number> | null }
  | { kind: "folder"; key: string; folder: Folder; hits: Set<number> }
  | { kind: "root"; key: string; root: RootPlace; hits: Set<number> | null };
type Group = { key: string; label: string; lines: Line[] };

const query = ref("");
const field = ref<HTMLInputElement | null>(null);
const listbox = ref<HTMLElement | null>(null);
/** The line the keyboard is on, by its key, while the search has the keyboard. */
const picked = ref<string | null>(null);
/** The line whose menu is open, by its key. */
const menuOf = ref<string | null>(null);
watch(
  () => props.menuOpen,
  (open) => {
    if (!open) menuOf.value = null;
  },
);

/** Lit as one looked at: the keyboard's line and the open menu's, by the kit (`data-sel`). */
function lit(line: Line): boolean {
  return line.key === picked.value || line.key === menuOf.value;
}
/** The folders of the projects folder, read as a search begins. */
const folders = ref<Folder[]>([]);
/** A folder being added, until it is a project; why one wasn't, by its path. */
const adding = ref<string | null>(null);
const failed = ref<Record<string, string>>({});

const projectsDir = computed(() => snapshot.value?.settings.projectsDir ?? null);
/** The projects folder's own row, there or not. */
const rootDir = computed(() => snapshot.value?.root ?? null);
const dirName = computed(() => projectsDir.value?.split(/[\\/]/).filter(Boolean).pop() ?? "");
const typed = computed(() => query.value.trim().toLowerCase());

let asked = 0;
async function loadFolders(): Promise<void> {
  const ask = ++asked;
  const list = projectsDir.value ? await api.projectFolders().catch(() => []) : [];
  if (ask === asked) folders.value = list;
}
watch(typed, (now, before) => {
  if (now && !before) void loadFolders();
  picked.value = null;
});
watch(projectsDir, () => {
  if (typed.value) void loadFolders();
});

/** Its row's line: open or at work, a favourite, or one more of every project. */
const groups = computed<Group[]>(() => {
  const q = typed.value;
  if (!q) {
    const open: Line[] = [];
    const favourites: Line[] = [];
    const others: Line[] = [];
    for (const project of props.projects) {
      const line: Line = { kind: "project", key: project.path, project, hits: null };
      if (project.path === props.project.path || openOrAtWork(project)) open.push(line);
      else if (project.favourite) favourites.push(line);
      else others.push(line);
    }
    return [
      { key: "open", label: t("terminal.projectsOpen"), lines: open },
      { key: "favourites", label: t("window.filter.favourites"), lines: favourites },
      { key: "others", label: t("terminal.projectsOthers"), lines: others },
    ].filter((group) => group.lines.length);
  }

  // A search covers every listed project, whatever the picker would list.
  const all = snapshot.value?.projects ?? [];
  const found: Line[] = searchProjects(all, q).map((match) => ({ kind: "project", key: match.project.path, project: match.project, hits: match.hits }));
  const rootHit = rootDir.value ? fuzzy(rootDir.value.name, q) : null;
  if (rootDir.value && rootHit) found.push({ kind: "root", key: "root", root: rootDir.value, hits: new Set(rootHit.hits) });
  const listed = new Set(all.map((p) => p.path));
  const dirs: Array<{ line: Line; score: number }> = [];
  for (const folder of folders.value) {
    if (listed.has(folder.path)) continue;
    const hit = fuzzy(folder.name, q);
    if (hit) dirs.push({ line: { kind: "folder", key: `folder:${folder.path}`, folder, hits: new Set(hit.hits) }, score: hit.score });
  }
  dirs.sort((a, b) => b.score - a.score);
  return [
    { key: "found", label: t("common.projects"), lines: found },
    { key: "folders", label: t("switcher.foldersIn", { folder: dirName.value }), lines: dirs.slice(0, 50).map((d) => d.line) },
  ].filter((group) => group.lines.length);
});

/** The projects folder's row under the groups, behind its hairline, while nothing is typed. */
const rootLine = computed<Line | null>(() => (!typed.value && rootDir.value ? { kind: "root", key: "root", root: rootDir.value, hits: null } : null));
const lines = computed(() => [...groups.value.flatMap((group) => group.lines), ...(rootLine.value ? [rootLine.value] : [])]);
/** The heads and the lines as one list, so that a line going from one group to another slides there.
 * A head counts its lines at its right, as the canvas's. */
const items = computed<Array<Line | { kind: "group"; key: string; label: string; count: number } | { kind: "rule"; key: string }>>(() => [
  ...groups.value.flatMap((group) => [{ kind: "group" as const, key: `group:${group.key}`, label: group.label, count: group.lines.length }, ...group.lines]),
  ...(rootLine.value ? [{ kind: "rule" as const, key: "rule:root" }, rootLine.value] : []),
]);

/**
 * The list changing by itself (a project opened, closed, starred, added or forgotten, a Git line
 * coming) moves: the lines that stay slide to their new places, one that comes fades in once its
 * room has opened, one that goes fades and folds up where it stood. A search answers at once, as it
 * is typed and as it is emptied: `still` holds until the frame after the list was drawn, its lines'
 * enter hooks having run by then.
 */
const still = ref(false);
watch(query, () => {
  still.value = true;
  requestAnimationFrame(() => (still.value = !!typed.value));
});

const EASE = "cubic-bezier(0.4, 0, 0.2, 1)";

function calm(): boolean {
  return still.value || window.matchMedia("(prefers-reduced-motion: reduce)").matches;
}

function lineEnter(el: Element, done: () => void): void {
  if (calm()) return done();
  const motion = (el as HTMLElement).animate([{ opacity: 0 }, { opacity: 1 }], { duration: 180, delay: 120, easing: EASE, fill: "backwards" });
  motion.onfinish = () => done();
  motion.oncancel = () => done();
}

function lineLeave(el: Element, done: () => void): void {
  if (calm()) return done();
  const line = el as HTMLElement;
  // It stays in the flow and folds up, so that the lines after it close its place as it goes.
  const style = getComputedStyle(line);
  const full = { height: `${line.offsetHeight}px`, paddingTop: style.paddingTop, paddingBottom: style.paddingBottom };
  const none = { height: "0px", paddingTop: "0px", paddingBottom: "0px" };
  Object.assign(line.style, { minHeight: "0px", overflow: "hidden", pointerEvents: "none" });
  const motion = line.animate([{ ...full, opacity: 1 }, { opacity: 0, offset: 0.6 }, { ...none, opacity: 0 }], { duration: 220, easing: EASE, fill: "forwards" });
  motion.onfinish = () => done();
  motion.oncancel = () => done();
}

/** No projects folder to look in: a search says so under what it found. */
const noFolder = computed(() => !!typed.value && !projectsDir.value);

/** Claude's (or Codex's) state in the row, waiting on you or at work: the kit's tick at its edge
 * shows it, and these words tell it to a screen reader. */
function live(project: Project): { phase: "waiting" | "working"; text: string } | null {
  const whose: Agent = namesAgent.value ? (rowAgent(project) ?? "claude") : "claude";
  const wait = props.waits.get(project.path);
  if (wait) return { phase: "waiting", text: t(agentKey(WAIT_LABELS[wait], whose), { name: project.name }) };
  if (project.claudeWorking) return { phase: "working", text: t(agentKey("board.picker.working", whose), { name: project.name }) };
  return null;
}

/** The kit's tick at the row's edge (lib/hud/types: HUD_TICK): the agent's alone, its wait (a turn
 * that ended told apart, lib/hud/tick) or its work; the dev server has its own dot (serverDot). */
function tick(project: Project): string | undefined {
  const wait = props.waits.get(project.path);
  if (wait) return waitTick(wait);
  return project.claudeWorking ? HUD_TICK.working : undefined;
}

function rowId(key: string): string {
  return `projects-${props.project.path}-${key}`.replace(/[^\w-]/g, "_");
}

function choose(line: Line): void {
  picked.value = null;
  if (line.kind === "project" || line.kind === "root") {
    if (line.kind === "root" && line.root.missing) emit("missing");
    else emit("pick", line.kind === "root" ? line.root.path : line.project.path);
    if (query.value) query.value = "";
    return;
  }
  void add(line.folder);
}

/** A folder picked: added to Pitwall without a star, then shown in the panel. */
async function add(folder: Folder): Promise<void> {
  if (adding.value) return;
  adding.value = folder.path;
  const { [folder.path]: _, ...rest } = failed.value;
  failed.value = rest;
  try {
    await api.addProject(folder.path);
    query.value = "";
    emit("pick", folder.path);
  } catch (reason) {
    failed.value = { ...failed.value, [folder.path]: String(reason) };
  } finally {
    adding.value = null;
  }
}

function move(by: number): void {
  const all = lines.value;
  if (!all.length) return;
  const at = all.findIndex((line) => line.key === picked.value);
  const next = at < 0 ? (by > 0 ? 0 : all.length - 1) : Math.max(0, Math.min(all.length - 1, at + by));
  picked.value = all[next].key;
  void nextTick(() => listbox.value?.querySelector(`#${rowId(picked.value ?? "")}`)?.scrollIntoView({ block: "nearest" }));
}

/** In the search: ↑/↓ go along the lines, ↵ picks one (the first when none is), Esc empties the
 * search, then goes back to the terminal. */
function onKey(event: KeyboardEvent): void {
  if (composing(event)) return;
  switch (event.key) {
    case "ArrowDown":
      move(1);
      break;
    case "ArrowUp":
      move(-1);
      break;
    case "Enter": {
      const line = lines.value.find((each) => each.key === picked.value) ?? (typed.value ? lines.value[0] : undefined);
      if (line) choose(line);
      break;
    }
    case "Escape":
      if (query.value) query.value = "";
      else if (props.overlay) emit("close");
      else emit("leave");
      break;
    default:
      return;
  }
  event.preventDefault();
  event.stopPropagation();
}

function rowMenu(event: MouseEvent, line: Line): void {
  event.preventDefault();
  // A folder that is gone has nothing to open in it.
  if (line.kind === "root" && line.root.missing) return;
  menuOf.value = line.key;
  if (line.kind === "root") return emit("menu", event, { kind: "root", path: line.root.path });
  emit("menu", event, line.kind === "project" ? { kind: "project", path: line.project.path } : { kind: "folder", folder: line.folder });
}

function focus(): void {
  field.value?.focus();
}

/** The search emptied (a folder the menu added is a project now). */
function clear(): void {
  query.value = "";
}

// A narrow panel's, over the terminal: in the top layer (lib/hud/lift), the kit's window pane, so
// nothing of the terminal shows through it; its CSS places it in the panel's body it stands in,
// whose box it follows (lib/hud/follow).
const root = ref<HTMLElement | null>(null);
let unfollow = (): void => {};
onMounted(() => {
  if (!props.overlay || !root.value) return;
  const el = root.value;
  lift(el);
  unfollow = follow(el, () => el.parentElement);
});
onBeforeUnmount(() => unfollow());

defineExpose({ focus, clear });
</script>

<template>
  <div
    ref="root"
    :data-hroot="overlay ? 'window' : undefined"
    :data-hwhole="overlay ? '' : undefined"
    :data-z="overlay ? 50 : undefined"
    :data-h="overlay ? 'pane' : 'sheet'"
    data-plain
    :data-bend="overlay ? undefined : 'left'"
    :data-cut="overlay ? '6 6 6 6' : '2 10 10 2'"
    :popover="overlay ? liftAttr : undefined"
    :class="['projects', { overlay }]"
    :role="overlay ? 'dialog' : undefined"
    :aria-label="t('common.projects')"
  >
    <!-- Beside the terminal the box fills the sheet's top: its top corners take the sheet's cuts, so
         its frame neither stands out past them nor leaves a gap inside; its own bottom-right one stays. -->
    <label data-h="field" class="search" :data-cut="overlay ? undefined : '2 10 5 0'">
      <Icon name="search" :size="13" />
      <input
        ref="field"
        v-model="query"
        type="text"
        role="combobox"
        spellcheck="false"
        autocomplete="off"
        aria-autocomplete="list"
        aria-expanded="true"
        :aria-controls="rowId('list')"
        :aria-activedescendant="picked ? rowId(picked) : undefined"
        :aria-label="t('common.searchProjects')"
        :placeholder="t('common.searchProjects')"
        @keydown="onKey"
        @blur="picked = null"
      />
    </label>
    <div :id="rowId('list')" ref="listbox" data-h="list" data-hclip class="rows" role="listbox" :aria-label="t('common.projects')">
      <div v-if="typed && !lines.length" class="note">
        {{ projectsDir ? t("switcher.noMatchAnywhere", { folder: dirName, query: query.trim() }) : t("switcher.noMatch", { query: query.trim() }) }}
      </div>
      <TransitionGroup :name="still ? 'still' : 'line'" :css="false" @enter="lineEnter" @leave="lineLeave">
        <template v-for="line in items" :key="line.key">
          <div v-if="line.kind === 'group'" class="group" role="presentation">
            <span class="label">{{ line.label }}</span><span class="count">{{ line.count }}</span>
          </div>
          <div v-else-if="line.kind === 'rule'" class="rule" role="presentation"></div>
          <!-- The projects folder: the kit's tick as a project's, no dot in the dot's place (its name
               lines up with the projects'), its open terminals at the right; gone, faint and saying so. -->
          <div
            v-else-if="line.kind === 'root'"
            :id="rowId(line.key)"
            data-h="row" :data-sel="lit(line) ? '1' : undefined" data-tick="4" :data-state="line.root.missing ? undefined : tick(line.root)" :data-agent="rowAgent(line.root) ?? 'claude'"
            :class="['row', 'project', 'root', { on: line.root.path === project.path, picked: lit(line), gone: line.root.missing }]"
            role="option"
            :aria-selected="line.root.path === project.path"
            :title="line.root.path"
            @click="choose(line)"
            @contextmenu="rowMenu($event, line)"
          >
            <span class="server slot" aria-hidden="true"></span>
            <span class="lines">
              <span class="name"><Highlight v-if="line.hits" :text="line.root.name" :hits="line.hits" /><template v-else>{{ line.root.name }}</template></span>
            </span>
            <span v-if="!line.root.missing && live(line.root)" class="sr-only">{{ live(line.root)?.text }}</span>
            <span v-if="line.root.missing" class="missing">{{ t("terminal.rootMissing") }}</span>
            <span v-else-if="line.root.terminals.length" class="meta" :aria-label="t('window.openTerminals', { count: line.root.terminals.length })">
              <Icon name="terminal" :size="11" />{{ line.root.terminals.length }}
            </span>
          </div>
          <!-- A project: its agent's state the kit's tick at the row's left edge (the canvas's
               column), its dev server's the kit's dot beside it, its name and under it its Git line,
               its open terminals at the right. -->
          <div
            v-else-if="line.kind === 'project'"
            :id="rowId(line.key)"
            data-h="row" :data-sel="lit(line) ? '1' : undefined" data-tick="4" :data-state="tick(line.project)" :data-agent="rowAgent(line.project) ?? 'claude'" :class="['row', 'project', { on: line.project.path === project.path, picked: lit(line) }]"
            role="option"
            :aria-selected="line.project.path === project.path"
            :title="line.project.name"
            @click="choose(line)"
            @contextmenu="rowMenu($event, line)"
          >
            <ServerDot class="server" :project="line.project" />
            <span class="lines">
              <span class="name"><Highlight v-if="line.hits" :text="line.project.name" :hits="line.hits" /><template v-else>{{ line.project.name }}</template></span>
              <span v-if="line.project.git" class="git">
                <span class="branch">{{ line.project.git.branch }}</span>
                <span v-if="line.project.git.changes" class="changes" :title="t('git.changed', { count: line.project.git.changes })">
                  ·
                  <span class="count" :aria-label="t('git.changed', { count: line.project.git.changes })"><Icon name="file" :size="10" />{{ line.project.git.changes }}</span>
                </span>
                <span v-if="line.project.git.ahead || line.project.git.behind" class="sync">
                  ·
                  <span v-if="line.project.git.ahead" :title="t('git.ahead', { count: line.project.git.ahead })">↑{{ line.project.git.ahead }}</span>
                  <span v-if="line.project.git.behind" :title="t('git.behind', { count: line.project.git.behind })">↓{{ line.project.git.behind }}</span>
                </span>
              </span>
            </span>
            <span v-if="live(line.project)" class="sr-only">{{ live(line.project)?.text }}</span>
            <span v-if="line.project.terminals.length" class="meta" :aria-label="t('window.openTerminals', { count: line.project.terminals.length })">
              <Icon name="terminal" :size="11" />{{ line.project.terminals.length }}
            </span>
          </div>
          <div
            v-else
            :id="rowId(line.key)"
            data-h="row" :data-sel="lit(line) ? '1' : undefined" :class="['row', 'folder', { picked: lit(line), failed: failed[line.folder.path] }]"
            role="option"
            :aria-selected="false"
            :title="line.folder.path"
            @click="choose(line)"
            @contextmenu="rowMenu($event, line)"
          >
            <span class="mark"><Icon name="folder" :size="13" /></span>
            <span class="name"><Highlight :text="line.folder.name" :hits="line.hits" /></span>
            <Spinner v-if="adding === line.folder.path" :size="12" />
            <span v-else-if="failed[line.folder.path]" class="error" :title="failed[line.folder.path]">{{ failed[line.folder.path] }}</span>
            <span v-else class="add">{{ t("suggest.add") }}</span>
          </div>
        </template>
      </TransitionGroup>
      <div v-if="noFolder" class="hint">{{ t("switcher.chooseFolderHint") }}</div>
    </div>
  </div>
</template>

<style scoped>
/* Beside the terminal, in the room the panel opens for it on the left: the history's twin. */
.projects {
  position: absolute;
  top: 6px;
  bottom: var(--edge, 20px);
  left: var(--edge, 20px);
  width: var(--projects-width, 220px);
  box-sizing: border-box;
  display: flex;
  flex-direction: column;
  gap: 2px;
  overflow: hidden;
}

/* A narrow panel's: over the terminal's left side, on a ground of its own. */
.projects.overlay {
  z-index: 1;
  left: var(--edge, 20px);
  width: min(var(--projects-width, 220px) + 16px, calc(100% - 80px));
  padding: 10px 8px 8px;
  border-radius: 8px;
  background: var(--bg-dialog);
  -webkit-backdrop-filter: var(--glass-blur-strong);
  backdrop-filter: var(--glass-blur-strong);
  border: 1px solid var(--line-dialog);
  box-shadow: var(--shadow-menu);
}

.search {
  height: 30px;
  flex-shrink: 0;
  box-sizing: border-box;
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 0 10px;
  margin-bottom: 4px;
  border-radius: 7px;
  background: var(--bg-input);
  border: 1px solid var(--line-dialog);
  color: var(--text-faint);
  cursor: text;
}

/* No ring when it has the keyboard, as the history's search: the caret is enough. */
.search input {
  flex: 1 1 auto;
  min-width: 0;
  padding: 0;
  border: 0;
  outline: none;
  background: transparent;
  font: inherit;
  font-size: 13px;
  color: var(--text);
}

.search input::placeholder {
  color: var(--text-faint);
}

/* The canvas's column: the rows stand 6 px in from the sheet's sides, so a row's box (and the kit's
   lock round the project shown) sits inside the column's, a pixel apart. */
.rows {
  flex: 1 1 auto;
  min-height: 0;
  display: flex;
  flex-direction: column;
  gap: 1px;
  margin: 0 6px;
  padding: 4px 0 10px;
  overflow-x: hidden;
  overflow-y: auto;
  overscroll-behavior: contain;
}

.rows > * {
  flex-shrink: 0;
}

/* A line that stays slides to its new place (the TransitionGroup's FLIP); none while a search is
   typed, nor with reduced motion. */
.line-move {
  transition: transform 260ms cubic-bezier(0.4, 0, 0.2, 1);
}

@media (prefers-reduced-motion: reduce) {
  .line-move {
    transition: none;
  }
}

.note {
  padding: 28px 12px;
  text-align: center;
  font-size: 12.5px;
  line-height: 1.5;
  color: var(--text-subtle);
}

.hint {
  padding: 12px 8px 4px;
  font-size: 12px;
  line-height: 1.5;
  color: var(--text-subtle);
}

/* A group's head, as the canvas's: its name in small capitals and its count at its right. */
.group {
  height: 26px;
  box-sizing: border-box;
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 8px 12px 0;
  white-space: nowrap;
}

.group .label {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  font-size: 10px;
  font-weight: 600;
  letter-spacing: 0.13em;
  text-transform: uppercase;
  color: var(--dim);
}

.group .count {
  margin-left: auto;
  flex-shrink: 0;
  font-family: var(--font-mono);
  font-size: 10.5px;
  font-variant-numeric: tabular-nums;
  color: var(--off);
}

:root[data-theme="light"] .group .count {
  color: var(--faint);
}

:lang(zh) .group .label,
:lang(ja) .group .label {
  letter-spacing: 0;
}

/* A row: the kit's state tick at its left edge (data-tick 4: x 4 to 7) in a gutter of its own, so
   it never lies on the words. */
.row {
  min-height: 32px;
  box-sizing: border-box;
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 0 10px 0 14px;
  border-radius: 6px;
  color: var(--soft);
  cursor: pointer;
}

/* The dev server's dot (ServerDot), right after the tick and close to the name. */
.server {
  margin: 0 -3px;
}

/* The projects folder has no server: its dot's place stays, empty, so its name lines up. */
.server.slot {
  width: 7px;
  height: 7px;
  flex-shrink: 0;
}

/* The hairline the projects folder's row stands behind, under the groups. */
.rule {
  height: 1px;
  margin: 4px 8px;
  background: var(--line-dialog);
}

/* One line, no Git line under it. */
.row.project.root {
  min-height: 32px;
}

/* Gone from the disk: faint, saying so at its right. */
.row.root.gone {
  opacity: 0.55;
}

.missing {
  flex-shrink: 0;
  font-size: 11px;
  color: var(--crash-text);
  white-space: nowrap;
}

/* A project: its name and under it its Git line (its branch, its changes and the commits going
   out and coming in), one row's height whether it has one or not. */
.row.project {
  min-height: 40px;
}

.lines {
  flex: 1 1 auto;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.git {
  min-width: 0;
  display: flex;
  align-items: baseline;
  gap: 4px;
  overflow: hidden;
  font-family: var(--font-mono);
  font-size: 10.5px;
  font-variant-numeric: tabular-nums;
  color: var(--dim);
  white-space: nowrap;
}

/* A long branch gives way; the counts never do. */
.branch {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
}

.changes,
.sync {
  flex-shrink: 0;
}

/* The changes' count, a file's mark before it in place of the word. */
.changes .count :deep(svg) {
  margin-right: 2px;
  vertical-align: -1px;
}

.row:hover,
.row.picked {
  background: var(--bg-row-hover);
}

/* The panel's own project: the history's picked row's ground. */
.row.on {
  background: var(--bg-seg-on);
}

/* The project shown, on the night's road (styles/night.css): a faint fill in a hairline, as a selected row. */
:root:is([data-surface="main"], [data-surface="terminals"])[data-theme="dark"] .row.on {
  box-shadow: inset 0 0 0 1px var(--line-selected);
}

/* A folder's mark, where a project's name begins. */
.mark {
  width: 13px;
  flex-shrink: 0;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  color: var(--dim);
}

.name {
  flex: 1 1 auto;
  min-width: 0;
  font-size: 12.5px;
  color: var(--ink);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.project .name {
  font-family: var(--font-mono);
}

.row:hover .name,
.row.picked .name {
  color: var(--strong);
}

.row.on .name {
  color: var(--lit);
  font-weight: 500;
}

.row.on .git {
  color: var(--muted);
}

.folder .name {
  color: var(--soft);
}

/* Its open terminals, at the right between its two lines. */
.meta {
  flex-shrink: 0;
  display: inline-flex;
  align-items: center;
  gap: 4px;
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--muted);
  white-space: nowrap;
}

.meta :deep(svg) {
  color: var(--dim);
}

/* A folder's "Add", in sight while the row is under the pointer or the keyboard. */
.add {
  display: none;
  flex-shrink: 0;
  padding: 1px 7px;
  border: 1px solid var(--line-strong);
  border-radius: 5px;
  background: var(--bg-control);
  font-size: 11.5px;
  color: var(--text);
  white-space: nowrap;
}

.row:hover .add,
.row.picked .add {
  display: inline-flex;
}

.error {
  flex-shrink: 1;
  min-width: 0;
  max-width: 55%;
  font-size: 11.5px;
  color: var(--crash-text);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

/* A narrow panel's, in the top layer (lib/hud/lift): over the left side of the panel's body it
   stands in (its frame, lib/hud/follow), where it stood. */
.projects.overlay[popover] {
  margin: 0;
  color: var(--text);
}

.projects.overlay:popover-open {
  inset: auto;
  top: calc(var(--fy) + 6px);
  bottom: calc(var(--fb) + var(--edge, 20px));
  left: calc(var(--fx) + var(--edge, 20px));
  height: auto;
  width: min(var(--projects-width, 220px) + 16px, var(--fw) - 80px);
}

/* While the HUD kit draws (lib/hud, `h-gl` on the root), the column beside the terminal is its
   sheet and a narrow panel's its window pane: the overlay's ground, the search's ground and frame,
   a row's hover, the row the keys are on or whose menu is open (data-sel) and the project shown are
   drawn by it. */
:root.h-gl .projects.overlay {
  border-color: transparent;
  background: transparent;
  box-shadow: none;
  -webkit-backdrop-filter: none;
  backdrop-filter: none;
}

:root.h-gl .projects .search {
  background: transparent;
  border-color: transparent;
}

:root.h-gl .projects .row:hover,
:root.h-gl .projects .row.picked {
  background: transparent;
}

:root.h-gl[data-surface][data-theme] .projects .row.on {
  background: transparent;
  box-shadow: none;
}
</style>
