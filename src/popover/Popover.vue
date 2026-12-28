<script setup lang="ts">
import { LogicalSize } from "@tauri-apps/api/dpi";
import { emitTo } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";

import AgentMark from "../components/AgentMark.vue";
import Icon from "../components/Icon.vue";
import Marquee from "../components/Marquee.vue";
import MutedMark from "../components/MutedMark.vue";
import ServerDot from "../components/ServerDot.vue";
import Spinner from "../components/Spinner.vue";
import { agentKey, ago, gitLine, meta, namesAgent, rowAgent, shortcutLabel, turnLine } from "../lib/format";
import { rowKey, useGroupReorder } from "../lib/groupReorder";
import { useHudWindow } from "../lib/hud/bare";
import { projectTick } from "../lib/hud/tick";
import { t } from "../lib/i18n";
import { useNativeMenu, type MenuEntry } from "../lib/nativeMenu";
import { actsInMain, nativeProjectMenu, projectMenuEntries } from "../lib/projectMenu";
import { openFromOutside, openTarget } from "../lib/open";
import { atWork } from "../lib/pages";
import { missed, notifications, quiet, quietLine, waits } from "../lib/quiet";
import { rowKeys } from "../lib/rows";
import { enterKey } from "../lib/platform";
import { api, connectFuel, connectUpdate, fuel, now, snapshot, update, visible } from "../lib/store";
import { applyDrop, teamOf, teams } from "../lib/teams";
import type { Agent, Project, Turn } from "../lib/types";
import FuelStrip from "./FuelStrip.vue";
import MissedList from "./MissedList.vue";
import QuietBanner from "./QuietBanner.vue";
import ResumeBanner from "./ResumeBanner.vue";
import UpdateStrip from "./UpdateStrip.vue";

const MAX_HEIGHT = 620;
/** Three rows of the project list with the room over and under them: what it keeps before
 * anything else gives way. */
const LIST_KEEPS = 160;
/** Kept between the popover's foot and the screen's, when the fuel strip makes it taller. */
const SCREEN_GAP = 16;

const panel = ref<HTMLElement | null>(null);
const platform = document.documentElement.dataset.platform;
/** The pane's cut corners (the kit's `data-cut`); on Linux the window is opaque and square. */
const cut = platform === "linux" ? "0 0 0 0" : "10 10 10 10";
// The pane comes in at every show as a menu opens in the main window, the kit's own entrance (the
// glass whole from the first frame, the rim drawn round, the frontier sweeping, the rows after their
// `data-delay`). On macOS the system fades the window in (tray.rs), so only the light comes in here;
// elsewhere glass and words fade in over the menus' POP_IN as well (lib/hud/bare).
useHudWindow(panel, { windowFades: platform === "mac" });
const strip = ref<InstanceType<typeof FuelStrip> | null>(null);
const list = ref<HTMLElement | null>(null);
/** Drag to reorder, as the window's list drawn without its heads. */
const reorder = useGroupReorder(list, applyDrop);
/** What it lists, as Settings › Projects says: every project, or the favourites and the projects
 * at work (lib/pages), the default. */
const all = computed(() => snapshot.value?.projects ?? []);
const projects = computed(() => (snapshot.value?.settings.barProjects === "all" ? all.value : all.value.filter((p) => p.favourite || atWork(p))));
/** A turn held while it was quiet is listed under what was missed, not here a second time. */
const held = computed(() => new Set(missed.value.filter((entry) => waits(entry.kind)).map((entry) => entry.path)));
/** A session that waits on you; `session` is null for a wait read with no session listed for it. */
type Waiting = { key: string; path: string; name: string; session: string | null; agent: Agent; turn: Turn; tool?: string };
/** Each session that waits, a row of its own as the head's count has them, a project's newest first.
 * The projects folder's agents too (`Snapshot.root`), under its folder's name: counted as a
 * project's, they are named here as well. */
const waiting = computed(() =>
  [...projects.value, ...(snapshot.value?.root ? [snapshot.value.root] : [])].flatMap((p): Waiting[] => {
    const own = p.claude;
    if (!own || held.value.has(p.path)) return [];
    const sessions = p.claudeSessions.filter((session) => session.phase === "waiting");
    if (!sessions.length) return [{ key: p.path, path: p.path, name: p.name, session: null, agent: "claude", turn: own }];
    return sessions
      .map((each) => ({ key: `${p.path}\n${each.id}`, path: p.path, name: p.name, session: each.id, agent: each.agent, turn: each.turn ?? own, tool: each.tool }))
      .sort((a, b) => b.turn.at - a.turn.at);
  }),
);
function openWaiting(row: Waiting): void {
  void (row.session ? api.revealClaude(row.path, row.session) : api.openClaude(row.path));
}
/** The card's head says who waits: Claude, as it always did, another agent by its name when it
 * alone waits, the agents together when more than one does. Its look stays as it is. */
const waitingLabel = computed(() => {
  const who = [...new Set(waiting.value.map((row) => row.agent))];
  return who.length > 1 ? t("popover.claudeWaiting.agents") : t(agentKey("popover.claudeWaiting", who[0] ?? "claude"));
});
const summary = computed(() => {
  const s = snapshot.value;
  if (!s || s.projects.length === 0) return t("popover.noProjects");
  const parts = [t("flag.servers", { count: s.running })];
  if (s.waiting > 0) parts.push(t("popover.waiting", { count: s.waiting }));
  // Posta's new mail written to the user, while it is on.
  const mail = s.settings.integrations?.mail?.on ? (s.mail?.fresh ?? 0) : 0;
  if (mail > 0) parts.push(t("popover.mail", { count: mail }));
  // Google Chat's messages to the user, while it is on.
  const chat = s.settings.integrations?.gchat?.on ? (s.gchat?.fresh ?? 0) : 0;
  if (chat > 0) parts.push(t("popover.gchat", { count: chat }));
  return parts.join(" · ");
});

/** A click on the row, or ↵: with Claude waiting on you there, its waiting session comes up where
 * it runs (the core's `open_claude`); else the project opens as Settings › Projects says for the
 * menu bar (lib/open). */
function openRow(project: Project): void {
  if (!reorder.isClick()) return;
  openProject(project);
}

function openProject(project: Project): void {
  if (project.claude) void api.openClaude(project.path);
  else openFromOutside(project.path);
}

/** The rows' light comes in one after another as the pane opens (`data-delay`, seconds), a step
 * apart; the eighth row on comes with the eighth. */
const rowDelay = (at: number): string => (Math.min(at, 8) * 0.025).toFixed(3);

/** What VoiceOver reads for a row's mark: the server's state, and the agent's when it waits or works
 * (StatusIcon's words). */
function statusLabel(project: Project): string {
  const status = t(`status.${project.status}`);
  const agent = namesAgent.value ? (rowAgent(project) ?? "claude") : "claude";
  if (project.claude) return t(agentKey("status.claudeWaiting", agent), { status });
  if (project.claudeWorking) return t(agentKey("status.claudeWorking", agent), { status });
  return status;
}

/** The row's state tick (the kit's `data-state`): an agent that waits, works or is done, as every
 * list has it (lib/hud/tick). A server's own state is its mark's. */
function rowTick(project: Project): { state: string | undefined; agent: string | undefined } {
  return projectTick(project);
}

/** Whose card waits: one agent's tone, Claude's while more than one waits. */
const waitTone = computed(() => {
  const who = new Set(waiting.value.map((row) => row.agent));
  return who.size === 1 ? [...who][0] : "claude";
});

/** Stands in for a tool's name while its sentence is put together (no name ever holds it). */
const TOOL = "\uE000";

/** A permission's wait names its tool (the hook's `tool_name`, nothing more), apart from the words
 * round it; any other wait is its line as before. */
function waitParts({ turn, tool }: Waiting): { before: string; tool: string; after: string } | null {
  if (turn.kind !== "permission" || !tool) return null;
  const [before = "", after = ""] = t("sessions.status.permissionTool", { tool: TOOL, duration: ago(turn.at, now.value) }).split(TOOL);
  return { before, tool, after };
}

const ROW_TITLES = { terminal: "popover.rowTitleTerminal", list: "popover.rowTitleList", editor: "popover.rowTitle", files: "popover.rowTitleFiles" } as const;

/** While there are teams a row is dragged among its own team's rows only, or among those of the
 * projects in no team (lib/groupReorder: `data-zone`); with no team it goes anywhere. */
function zone(project: Project): string | undefined {
  return teams.value.length ? (teamOf(project.path)?.id ?? "") : undefined;
}

function toggle(project: Project): void {
  void api.act(project.path, project.status === "running" ? "stop" : "start");
}

const menu = useNativeMenu();
/** The bell: where the keyboard goes when what it was on is gone (the quiet banner's "Turn off",
 * the last of what was missed). */
const bell = ref<HTMLElement | null>(null);

/** The bell's menu, under the button: quiet for a while (or over, while it is), what quiet lets
 * through, and the way to the quiet hours. */
function bellMenu(event: MouseEvent): void {
  const box = (event.currentTarget as HTMLElement).getBoundingClientRect();
  const { questionsThrough, soundsToo, quietHours } = notifications.value;
  const entries: MenuEntry[] = quiet.value ? [{ text: t("quiet.end"), action: () => void api.quietEnd() }, "separator"] : [];
  entries.push(
    { text: t("quiet.hour"), action: () => void api.quietStart("hour") },
    { text: t("quiet.morning"), action: () => void api.quietStart("morning") },
    { text: t("quiet.open"), action: () => void api.quietStart("open") },
    "separator",
    { text: t("quiet.questions"), checked: questionsThrough, action: () => void api.quietOption("questions", !questionsThrough) },
    { text: t("quiet.sounds"), checked: soundsToo, action: () => void api.quietOption("sounds", !soundsToo) },
    "separator",
    { text: quietHours.on ? t("quiet.hoursSet", { from: quietHours.from, to: quietHours.to }) : t("quiet.hours"), action: openQuietHours },
  );
  void menu.popup({ clientX: box.left, clientY: box.bottom + 4 }, entries);
}

/** Pitwall's window, on Settings › Notifications: the way the switcher's `/` opens a page. */
function openQuietHours(): void {
  void emitTo("main", "reveal-page", { page: "settings", tab: "notifications" });
  void api.openWindow();
}

/** Right-click on a row: the project's menu, as its row's in Pitwall's window, in the system's look
 * (lib/projectMenu); what reaches beyond the core is done in Pitwall's window. */
function rowMenu(event: MouseEvent, project: Project): void {
  void menu.popup(event, nativeProjectMenu(projectMenuEntries({ kind: "project", path: project.path }, project, actsInMain, [], false)));
}

/** Pressed from the keyboard, the button turns busy (disabled) and would drop the focus: the row keeps it. */
function toggleFrom(event: MouseEvent, project: Project): void {
  toggle(project);
  if (event.detail === 0) ((event.currentTarget as HTMLElement).closest("[data-path]") as HTMLElement | null)?.focus();
}

/** The row the keyboard is on: the list's one Tab stop (the first row until the arrows move it), and
 * the row the kit's selection light locks on. A show starts with none. */
const focusedPath = ref<string | null>(null);
watch(visible, (on) => {
  if (!on) focusedPath.value = null;
});
const tabStop = computed(() => (projects.value.some((p) => p.path === focusedPath.value) ? focusedPath.value : (projects.value[0]?.path ?? null)));

/** ↑/↓ move between rows, ↵ does what a click does, Space starts or stops. */
function onListKey(event: KeyboardEvent): void {
  const find = (path: string) => projects.value.find((p) => p.path === path);
  rowKeys(event, {
    move: (path) => (focusedPath.value = path),
    enter: (path) => {
      const project = find(path);
      if (project) openProject(project);
    },
    space: (path) => {
      const project = find(path);
      if (project && project.status !== "busy") toggle(project);
    },
  });
}

// The window is as tall as the content, up to MAX_HEIGHT; past that the parts that scroll inside
// themselves give way: the project list as far as three rows, then what was missed, the list
// again, the Claude card last (see `.claude`). The fuel strip adds its own height to that limit,
// as far as the screen goes, so the list keeps the room it has without it. A window taller than
// the panel would leave a transparent area that swallows clicks.
async function fitWindow(): Promise<void> {
  await nextTick();
  const el = panel.value;
  if (!el) return;
  // Every part at its own height with its margins, plus the pane's own room at its foot...
  const outer = (Array.from(el.children) as HTMLElement[]).reduce((sum, part) => {
    const style = getComputedStyle(part);
    return sum + part.offsetHeight + parseFloat(style.marginTop) + parseFloat(style.marginBottom);
  }, 2);
  // ...and what the parts that scroll hold out of sight, each as far as its own limit.
  const unseen = Array.from(el.querySelectorAll<HTMLElement>("[data-scrolls]")).reduce((sum, box) => {
    const limit = parseFloat(getComputedStyle(box).maxHeight) || Infinity;
    return sum + Math.min(box.scrollHeight, limit) - box.clientHeight;
  }, 0);
  const natural = Math.ceil(outer + unseen);
  // No strip: its place holds a comment, which has no height.
  const fuelHeight = (strip.value?.$el as HTMLElement | undefined)?.offsetHeight ?? 0;
  const limit = Math.max(MAX_HEIGHT, Math.min(MAX_HEIGHT + fuelHeight, window.screen.availHeight - SCREEN_GAP));
  const height = Math.min(natural, limit);
  // What is over once the project list is down to its three rows is what was missed's to give
  // (MissedList's `--gives`).
  const rows = list.value?.scrollHeight ?? 0;
  el.style.setProperty("--gives", `${Math.max(0, natural - height - (rows - Math.min(rows, LIST_KEEPS)))}px`);
  if (natural > 0) await getCurrentWindow().setSize(new LogicalSize(372, height));
}

watch(() => snapshot.value, () => void fitWindow());
// The fuel strip comes, goes and takes a line more with what the core last read of the limits.
watch(fuel, () => void fitWindow());
// So does the line of a new version that waits.
watch(update, () => void fitWindow());

function onKey(event: KeyboardEvent): void {
  if (event.key === "Escape") void api.hidePopover();
}

let unlistenFuel: (() => void) | null = null;
let unlistenUpdate: (() => void) | null = null;

onMounted(async () => {
  window.addEventListener("keydown", onKey);
  void fitWindow();
  // The limits, for the strip in the foot: sent to this window too.
  unlistenFuel = await connectFuel();
  // A new version's state, for the line over the foot: sent to this window too.
  unlistenUpdate = await connectUpdate();
});

onBeforeUnmount(() => {
  window.removeEventListener("keydown", onKey);
  unlistenFuel?.();
  unlistenUpdate?.();
});
</script>

<template>
  <!-- The pane (the kit's, as a menu of the main window is: data-hroot="menu"): the whole window. -->
  <div ref="panel" class="panel" data-hroot="menu" data-h="pane" :data-cut="cut">
    <header class="head">
      <div class="titles">
        <div class="title">Pitwall</div>
        <div class="summary">{{ summary }}</div>
        <!-- The list's keys, read with it; here rather than a child of the panel, which would count in its height. -->
        <span id="rows-keys" class="sr-only">{{ t("common.rowKeys", { enter: enterKey() }) }}</span>
      </div>
      <button
        type="button"
        class="icon"
        data-h="btn"
        data-quiet
        data-cut="4"
        :aria-label="t('common.searchProjects')"
        :title="snapshot?.settings.shortcut ? t('popover.searchWithShortcut', { shortcut: shortcutLabel(snapshot.settings.shortcutKeys) }) : t('common.searchProjects')"
        @click="api.showSwitcher()"
      >
        <Icon name="search" :size="16" />
      </button>
      <button
        ref="bell"
        type="button"
        :class="['icon', { on: quiet }]"
        data-h="btn"
        data-quiet
        data-cut="4"
        aria-haspopup="menu"
        :aria-label="quiet ? quietLine(quiet, now) : t('quiet.bell')"
        :title="quiet ? quietLine(quiet, now) : t('quiet.bell')"
        @click="bellMenu"
      >
        <Icon :name="quiet ? 'bell-off' : 'bell'" :size="16" />
      </button>
      <button type="button" class="icon" data-h="btn" data-quiet data-cut="4" :aria-label="t('common.openWindow')" :title="t('common.openWindow')" @click="api.openWindow()">
        <Icon name="window" :size="16" />
      </button>
      <button type="button" class="icon" data-h="btn" data-quiet data-cut="4" :aria-label="t('common.quit')" :title="t('common.quit')" @click="api.quit()">
        <Icon name="power" :size="16" />
      </button>
    </header>

    <!-- While it is quiet: until when, and the way out. It comes and goes with the snapshot, which
         fits the window again. -->
    <QuietBanner v-if="quiet" @leave="bell?.focus()" />

    <!-- What was open at the last quit, while that is still to be answered: it comes and goes with
         the snapshot, which fits the window again. -->
    <ResumeBanner v-if="snapshot?.resume" />

    <!-- Who waits on you: the kit's card in the agent's tone, its dot breathing. -->
    <section v-if="waiting.length" class="claude" data-h="card" :data-tone="waitTone" data-cut="6" data-scrolls :aria-label="waitingLabel">
      <div :class="['claude-label', waitTone !== 'claude' && `is-${waitTone}`]"><span data-h="dot" :data-tone="waitTone" data-pulse aria-hidden="true"></span>{{ waitingLabel }}</div>
      <div class="claude-rows" data-h="list">
        <button v-for="row in waiting" :key="row.key" type="button" class="claude-row" data-h="row" @click="openWaiting(row)">
          <span :class="['claude-mark', row.agent !== 'claude' && `is-${row.agent}`]" aria-hidden="true"><AgentMark :agent="row.agent" :size="13" /></span>
          <span class="claude-text">
            <span class="claude-name">{{ row.name }}</span>
            <span :class="['claude-what', row.agent !== 'claude' && `is-${row.agent}`]">
              <template v-if="waitParts(row)">{{ waitParts(row)?.before }}<span class="tool">{{ waitParts(row)?.tool }}</span>{{ waitParts(row)?.after }}</template>
              <template v-else>{{ turnLine(row.turn, now) }}</template>
            </span>
          </span>
          <span :class="['claude-open', row.agent !== 'claude' && `is-${row.agent}`]">{{ t("common.open") }} <Icon name="chevron" :size="12" /></span>
        </button>
      </div>
    </section>

    <!-- What wasn't told while it was quiet. -->
    <MissedList v-if="missed.length" @leave="bell?.focus()" />

    <template v-if="projects.length">
      <div class="section-label label">{{ t("common.projects") }}</div>
      <!-- One Tab stop: ↑/↓ move between rows, ←/→ reach a row's buttons. The kit's list: its
           selection light springs to the keyboard's row. -->
      <ul
        ref="list"
        :class="['list', reorder.listClass()]"
        data-h="list"
        data-hclip
        data-scrolls
        role="grid"
        :aria-label="t('common.projects')"
        aria-describedby="rows-keys"
        @keydown="onListKey"
      >
        <li
          v-for="(project, at) in projects"
          :key="project.path"
          role="row"
          :tabindex="project.path === tabStop ? 0 : -1"
          :aria-selected="project.path === focusedPath"
          :data-path="project.path"
          :data-zone="zone(project)"
          data-h="row"
          data-tick="2"
          :data-state="rowTick(project).state"
          :data-agent="rowTick(project).agent"
          :data-delay="rowDelay(at)"
          :class="['row', reorder.lineClass(rowKey(project.path))]"
          :style="reorder.lineStyle(rowKey(project.path))"
          :title="t(ROW_TITLES[openTarget(project.path, 'outside')], { name: project.name })"
          @pointerdown="reorder.down($event, rowKey(project.path))"
          @focus="focusedPath = project.path"
          @click="openRow(project)"
          @contextmenu="rowMenu($event, project)"
        >
          <span class="cell-status" role="gridcell">
            <span class="status" role="img" :aria-label="statusLabel(project)">
              <ServerDot :project="project" aria-hidden="true" />
            </span>
          </span>
          <div class="text" role="gridcell">
            <div class="name">
              <span class="name-text">{{ project.name }}</span>
              <span v-if="rowAgent(project)" :class="['name-agent', rowAgent(project) !== 'claude' && `is-${rowAgent(project)}`]" aria-hidden="true"><AgentMark :agent="rowAgent(project) ?? 'claude'" :size="11" /></span>
              <MutedMark v-if="project.muted" class="name-mark" />
            </div>
            <div :class="['meta', { bad: project.status === 'crashed' }]">
              <Marquee :text="[meta(project, now), gitLine(project.git)].filter(Boolean).join(' · ')" />
            </div>
          </div>
          <span class="cell-actions" role="gridcell" data-no-drag>
            <button
              v-if="project.status === 'running'"
              type="button"
              class="icon"
              data-h="btn"
              data-quiet
              data-cut="4"
              tabindex="-1"
              :aria-label="t('popover.openInBrowserName', { name: project.name })"
              :title="t('common.openInBrowser')"
              @click.stop="api.openBrowser(project.path)"
            >
              <Icon name="external" />
            </button>
            <button
              type="button"
              class="icon"
              data-h="btn"
              data-quiet
              data-cut="4"
              tabindex="-1"
              :disabled="project.status === 'busy'"
              :aria-label="t(project.status === 'running' ? 'common.stopName' : 'common.startName', { name: project.name })"
              :title="t(project.status === 'running' ? 'common.stop' : 'common.start')"
              @click.stop="toggleFrom($event, project)"
            >
              <Spinner v-if="project.status === 'busy'" />
              <Icon v-else :name="project.status === 'running' ? 'stop' : 'play'" :size="14" />
            </button>
          </span>
        </li>
      </ul>
    </template>

    <!-- Projects, but none of them a favourite or at work: nothing to add, only nothing to list. -->
    <section v-else-if="all.length" class="empty">
      <p>{{ t("popover.noneWorking") }}</p>
    </section>
    <section v-else class="empty">
      <p>{{ t("popover.empty") }}</p>
      <button type="button" class="primary" data-h="btn" data-primary data-cut="5" @click="api.pickFolder()">{{ t("common.addProject") }}</button>
    </section>

    <!-- Over the foot, while a new version waits for the user: the way to its dialog. -->
    <UpdateStrip />

    <!-- The foot, when there is fuel to show: Claude's limits. -->
    <FuelStrip ref="strip" />
  </div>
</template>

<style scoped>
/* The kit draws the pane (its glass, rim and cut corners; without WebGL, the CSS glass) over the
   window's ground (lib/hud/bare); the panel only places the words. */
.panel {
  height: 100vh;
  display: flex;
  flex-direction: column;
  padding-bottom: 2px;
  color: var(--ink);
  overflow: hidden;
}

/* Linux: square corners on the solid ground the page paints there (tokens.css), as the window may
   not be see-through. */
:root[data-platform="linux"] .panel {
  border-radius: 0;
}

.head,
.label,
.empty {
  flex-shrink: 0;
}

.head {
  display: flex;
  align-items: center;
  gap: 2px;
  padding: 13px 10px 10px 16px;
}

.titles {
  display: flex;
  flex-direction: column;
  gap: 2px;
  flex-grow: 1;
  min-width: 0;
}

.title {
  font-size: 14px;
  font-weight: 600;
  letter-spacing: 0.01em;
  color: var(--strong);
}

.summary {
  font-size: 12px;
  color: var(--muted);
}

.icon {
  width: 28px;
  height: 28px;
  padding: 0;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  flex-shrink: 0;
  border: 0;
  background: transparent;
  color: var(--muted);
}

/* The kit's colours for a quiet button (hud.css), which the page's `button { color: inherit }`
   would otherwise win over. */
.icon:hover:not(:disabled),
.icon.on {
  color: var(--lit);
}

/* The bell while it is quiet: on, as the kit locks a button that is (without WebGL, a fill). */
:root:not(.h-gl) .icon.on {
  border-radius: 6px;
  background: var(--fill);
}

/* Out of room, the popover's parts give way in turn, each scrolling inside itself: the projects
   as far as three rows (`fitWindow`), what was missed down to two lines (MissedList), the
   projects down to one row, this card last and no further than its first row. The foot is never
   cut. */
.claude {
  margin: 0 8px 8px;
  padding: 6px;
  display: flex;
  flex-direction: column;
  gap: 2px;
  flex: 0 1 auto;
  min-height: 91px;
  overflow-y: auto;
  overscroll-behavior: contain;
}

.claude-label {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 4px 8px 6px;
  font-size: 10.5px;
  font-weight: 600;
  letter-spacing: 0.09em;
  text-transform: uppercase;
  color: var(--claude-text);
}

.claude-label [data-h="dot"] {
  width: 6px;
  height: 6px;
}

:lang(zh) .claude-label,
:lang(ja) .claude-label {
  letter-spacing: 0;
}

.claude-rows {
  display: flex;
  flex-direction: column;
}

.claude-row {
  position: relative;
  width: 100%;
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 7px 8px;
  border: 0;
  background: transparent;
  text-align: left;
}

.claude-mark {
  display: inline-flex;
  flex-shrink: 0;
}

.claude-text {
  display: flex;
  flex-direction: column;
  gap: 2px;
  flex-grow: 1;
  min-width: 0;
}

.claude-name {
  font-size: 13px;
  font-weight: 500;
  color: var(--strong);
}

.claude-what {
  font-size: 12px;
  color: var(--claude-text);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

/* A permission's tool, apart from the words round it. */
.tool {
  margin: 0 1px;
  padding: 0 5px;
  border-radius: 3px;
  background: var(--fill);
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--strong);
}

.claude-open {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  flex-shrink: 0;
  font-size: 12px;
  color: var(--claude-text);
}

.claude-label.is-codex,
.claude-what.is-codex,
.claude-open.is-codex {
  color: var(--codex-text);
}

.claude-label.is-antigravity,
.claude-what.is-antigravity,
.claude-open.is-antigravity {
  color: var(--antigravity-text);
}

.claude-mark,
.name-agent {
  color: var(--claude-mark);
}

.claude-mark.is-codex,
.name-agent.is-codex {
  color: var(--codex);
}

.claude-mark.is-antigravity,
.name-agent.is-antigravity {
  color: var(--antigravity);
}

.label {
  padding: 6px 16px 0;
  font-size: 10.5px;
  letter-spacing: 0.09em;
  color: var(--faint);
}

/* The kit softens what reaches into the list's top 10px and its foot's 12px (its data-hclip box,
   lib/hud/kit.ts), so the rows lie inside that room: the first and the last row's light and hover
   stay whole, and a row scrolled past fades out in it. */
.list {
  list-style: none;
  margin: 0;
  padding: 10px 8px 12px;
  display: flex;
  flex-direction: column;
  flex: 0 1e6 auto;
  /* One row, and the room over and under it. */
  min-height: 68px;
  overflow-y: auto;
  overscroll-behavior: contain;
}

.row {
  position: relative;
  display: flex;
  align-items: center;
  gap: 10px;
  flex-shrink: 0;
  height: 46px;
  padding: 0 6px 0 12px;
  cursor: pointer;
}

/* The keyboard's row: the ring inside, so the list's edge never cuts it; with the kit's light, the
   light it springs to is the ring. */
.row:focus-visible {
  outline-offset: -2px;
}

:root.h-gl .row:focus-visible {
  outline: none;
}

.cell-status {
  display: inline-flex;
  flex-shrink: 0;
}

.status {
  width: 16px;
  height: 16px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
}

/* The row's buttons, side by side. */
.cell-actions {
  display: inline-flex;
  align-items: center;
  gap: 2px;
  flex-shrink: 0;
}

/* Drag to reorder: the dragged row lifts and follows the pointer, the others slide aside to
   show where it lands, and on release it slides into place (lib/groupReorder). */
.list.reordering .row {
  transition: transform 180ms cubic-bezier(0.2, 0.8, 0.2, 1);
}

/* The shadow falls below the row only: sideways it would be cut at the list's edges. */
.row.dragging {
  z-index: 2;
  background: var(--fill);
  box-shadow: 0 12px 20px -12px var(--shade-drag);
}

.list.reordering .row.dragging {
  transition: none;
}

.list.reordering .row.dragging.settling {
  transition: transform 160ms ease-out;
}

.list.frozen .row {
  transition: none !important;
}

@media (prefers-reduced-motion: reduce) {
  .list.reordering .row,
  .list.reordering .row.dragging.settling {
    transition: none;
  }
}

.text {
  display: flex;
  flex-direction: column;
  gap: 2px;
  flex-grow: 1;
  min-width: 0;
}

.name {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
  font-size: 13px;
  font-weight: 500;
  color: var(--strong);
}

.name-text {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.name-agent {
  display: inline-flex;
  flex-shrink: 0;
}

/* A muted project's mark, on the name's line. */
.name-mark {
  display: inline-flex;
  flex-shrink: 0;
  color: var(--dim);
}

.meta {
  font-family: var(--font-mono);
  font-size: 11.5px;
  color: var(--faint);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.meta.bad {
  color: var(--bad-text);
}

.empty {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 14px;
  padding: 24px 32px 26px;
  text-align: center;
  color: var(--muted);
}

.empty p {
  margin: 0;
  line-height: 1.5;
}

.primary {
  height: 30px;
  padding: 0 14px;
  border: 0;
  background: transparent;
  font-size: 13px;
  font-weight: 500;
  color: var(--strong);
}
</style>
