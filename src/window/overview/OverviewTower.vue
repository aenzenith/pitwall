<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref, watch } from "vue";

import AgentMark from "../../components/AgentMark.vue";
import { clock } from "../../lib/day";
import { toggleFiles } from "../../lib/explorer";
import { t } from "../../lib/i18n";
import { useNativeMenu } from "../../lib/nativeMenu";
import { KIT } from "../../lib/hud/kit";
import { HUD_TICK } from "../../lib/hud/types";
import { towerPainter } from "../../lib/night/cockpit";
import { look } from "../../lib/night/live";
import { openInWindow, openTarget } from "../../lib/open";
import { isWait, lapList, lapping, tower, towerRank, type Lane } from "../../lib/overview";
import { rowKeys } from "../../lib/rows";
import { api, now, sessions } from "../../lib/store";
import type { Agent } from "../../lib/types";
import { bring, focusLane, openProject, selectLane, toggleServer } from "./acts";

/**
 * The tower (Kule): every lane in the order it needs you, as a timing tower lists its drivers: an
 * agent that waits on you first, then a crashed server, cards to review, an agent at work, a lap
 * under way, a server up, an agent idle, nothing. The road beside it is for the eye; this is where
 * the keyboard and VoiceOver reach the projects (one Tab stop, the arrows between rows), and a row
 * that climbs says so for a moment.
 */

/** A row's class (its bar's colour), the agent whose session it names and its line: the name of
 * the session at work (or in the middle of its turn, waiting on you) or of the lap under way, else
 * Boşta. Nothing more: no port, no time, no terminals (the user's word, 2026-11-27). */
type Row = { lane: Lane; cls: string; agent: Agent | null; sub: string; tick: string; whose: Agent | null };

const CLASSES = ["w", "cr", "rv", "k", "lp", "rn", "id", "off"];

/** Each class's state as the kit's tick at the row's left (lib/hud/types: HUD_TICK), in CLASSES'
 * order: the canvas's Kule, where the bar's colour is the row's state and its agent's. */
const TICKS: string[] = [HUD_TICK.asking, HUD_TICK.crashed, HUD_TICK.review, HUD_TICK.working, HUD_TICK.lap, HUD_TICK.running, HUD_TICK.idle, HUD_TICK.off];

/** A slot's number, as the cockpit shows the tower's places: they stay where they are while a row
 * climbs past them, lit for the row in it that waits on you or is looked at. */
function slotClass(index: number): string {
  const row = tower.value[index];
  if (!row) return "";
  if (row.path === look.focus) return "on";
  if (row.agents.some((agent) => isWait(agent.state))) return "w";
  return towerRank(row, lapping.value.has(row.path)) === CLASSES.length - 1 ? "off" : "";
}

function titleOf(session: string | null): string | null {
  if (!session) return null;
  return sessions.value?.sessions.find((row) => row.id === session)?.title ?? null;
}

function rowOf(lane: Lane): Row {
  const rank = towerRank(lane, lapping.value.has(lane.path));
  const wait = lane.agents.find((agent) => isWait(agent.state));
  const busy = lane.agents.find((agent) => agent.state === "working") ?? lane.agents.find((agent) => agent.state === "permission" || agent.state === "asking");
  const cls = rank === 0 && wait ? `w ${wait.agent}` : rank === 3 && busy ? `k ${busy.agent}` : CLASSES[rank];
  const mark = { tick: TICKS[rank], whose: rank === 0 && wait ? wait.agent : rank === 3 && busy ? busy.agent : null };
  if (busy) {
    const what = busy.state === "working" ? "claude.working" : busy.state === "permission" ? "claude.permission" : "claude.asking";
    return { lane, cls, agent: busy.agent, sub: titleOf(busy.session) ?? t(what), ...mark };
  }
  if (rank === 4) {
    const lap = lapList.value.find((each) => each.running && each.place.kind === "project" && each.place.path === lane.path);
    if (lap) return { lane, cls, agent: null, sub: lap.name, ...mark };
  }
  return { lane, cls, agent: null, sub: t("overview.lane.idle"), ...mark };
}

/** What a double click opens: the project in the list, its editor or its Files window, as its
 * settings or Pitwall's say for the window's pages (lib/open). */
const ROW_TITLES = { terminal: "overview.tower.rowTitleTerminal", list: "overview.tower.rowTitleList", editor: "overview.tower.rowTitle", files: "overview.tower.rowTitleFiles" } as const;

/* ---------- the rows that climbed ---------- */

/** The rows that moved up the tower, for a moment (by path). */
const moved = ref<Record<string, true>>({});
const timers = new Map<string, number>();
let before: string[] | null = null;

watch(
  () => tower.value.map((lane) => lane.path),
  (order) => {
    if (before) {
      const was = before;
      order.forEach((path, k) => {
        const from = was.indexOf(path);
        if (from < 0 || from <= k) return;
        moved.value = { ...moved.value, [path]: true };
        window.clearTimeout(timers.get(path));
        timers.set(
          path,
          window.setTimeout(() => {
            const next = { ...moved.value };
            delete next[path];
            moved.value = next;
            timers.delete(path);
          }, 2600),
        );
      });
    }
    before = order;
  },
  { immediate: true },
);

/** The tower's own marks (its bars, ticks and ports) on the kit's sheet. */
const sheet = ref<HTMLElement | null>(null);
onMounted(() => {
  if (sheet.value) KIT.paint(sheet.value, towerPainter(sheet.value));
});

onBeforeUnmount(() => {
  if (sheet.value) KIT.paint(sheet.value, null);
  for (const timer of timers.values()) window.clearTimeout(timer);
});

/* ---------- acts ---------- */

const menu = useNativeMenu();

/** Right-click: the project's files or its editor, as the project list's row menu begins. */
function rowMenu(event: MouseEvent, lane: Lane): void {
  selectLane(lane.path);
  void menu.popup(event, [
    { text: t("files.show"), accelerator: "CmdOrCtrl+Shift+E", action: () => toggleFiles(lane.path) },
    { text: t("common.openInEditor"), action: () => void api.openEditor(lane.path) },
  ]);
}

/** A click looks at the row's lane, or lets it go; the second click of a double click (which opens
 * the project) leaves it looked at. */
function onRowClick(event: MouseEvent, path: string): void {
  if (event.detail > 1) selectLane(path);
  else focusLane(path);
}

/** One Tab stop: the arrows move the lane looked at, ↵ goes to the project (to its session, when an
 * agent waits on you there), Space starts or stops its server. */
function onKey(event: KeyboardEvent): void {
  rowKeys(event, {
    move: (path) => selectLane(path),
    enter: (path) => {
      const lane = tower.value.find((each) => each.path === path);
      if (!lane) return;
      if (lane.agents.some((agent) => isWait(agent.state))) bring(lane);
      else openProject(path);
    },
    space: (path) => toggleServer(path),
  });
}
</script>

<template>
  <section ref="sheet" class="glass tower" data-h="sheet" data-bend="left" data-cut="4 14 4 14" data-grid="46 34 47.5 39" :aria-label="t('overview.tower')">
    <div class="gh">
      <span>{{ t("overview.tower") }}</span><span class="num">{{ clock(now) }}</span>
    </div>
    <i class="ghr" data-h="rule" data-fade="right" aria-hidden="true"></i>
    <TransitionGroup name="tw" tag="div" class="rows" data-h="list" data-hclip role="grid" :aria-label="t('common.projects')" @keydown="onKey" @mouseleave="look.hot = null">
      <div key="slots" class="slots" aria-hidden="true">
        <span v-for="index in tower.length" :key="index" :class="['num', slotClass(index - 1)]">{{ index }}</span>
      </div>
      <div
        v-for="(row, index) in tower.map(rowOf)"
        :key="row.lane.path"
        role="row"
        data-h="row"
        data-tick="30"
        :data-state="row.tick"
        :data-agent="row.whose ?? undefined"
        :data-path="row.lane.path"
        :data-n="row.lane.agents.length"
        :tabindex="row.lane.path === look.focus || (!tower.some((lane) => lane.path === look.focus) && index === 0) ? 0 : -1"
        :aria-selected="row.lane.path === look.focus"
        :class="['trow', row.cls, { hot: look.hot === row.lane.path, on: look.focus === row.lane.path }]"
        :title="t(ROW_TITLES[openTarget(row.lane.path, 'pages')])"
        data-dblopen
        data-picks-project
        @click="onRowClick($event, row.lane.path)"
        @dblclick="openInWindow(row.lane.path, 'pages')"
        @contextmenu="rowMenu($event, row.lane)"
        @mouseenter="look.hot = row.lane.path"
      >
        <span class="pos num" role="gridcell">{{ index + 1 }}</span>
        <span class="nm" role="gridcell">
          <b>{{ row.lane.name }}</b>
          <small><AgentMark v-if="row.agent" class="mk" :agent="row.agent" :size="10" /><span class="tx">{{ row.sub }}</span></small>
        </span>
        <span v-if="moved[row.lane.path]" class="mv" role="img" :aria-label="t('overview.tower.up')">▲</span>
      </div>
    </TransitionGroup>
  </section>
</template>
