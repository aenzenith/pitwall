<script setup lang="ts">
import { computed, nextTick, ref } from "vue";

import ClaudeDot from "../../components/ClaudeDot.vue";
import Icon from "../../components/Icon.vue";
import { clockText } from "../../lib/fuel";
import { parseKey, rowKey, useGroupReorder, type Drop } from "../../lib/groupReorder";
import { language, t } from "../../lib/i18n";
import { countdown, dayOffTag, lapAgent, markTone, onEvent, phaseShort, phaseText, phaseTone, resultLabel, runMoment, scheduled, towerPart, whenText, type LapView, type RunMark } from "../../lib/laps";
import { homePath } from "../../lib/format";
import type { MenuPoint } from "../../lib/nativeMenu";
import { snapshot } from "../../lib/store";

/**
 * The tower (TN1): the jobs on the schedule in the user's order, numbered; Kalan counting down
 * each second (a run in progress says what it is at instead; the next moment of all in the laps'
 * orange within the hour; a job that waits for an event, which has none, the time it last ran);
 * under each name where and when it runs. "Son 10" the last ten results as squares, the newest at the right,
 * each opening that run's result; a run in progress opens its dialog on its terminal from its
 * words. The paused jobs and those that are off at the foot, dimmed. A row is picked whole; the
 * arrows move the pick. A row dragged moves among the rows of its own part (`move`), as the
 * project list's rows do. An orange dot beside a job's name: a result of it not opened yet. Under
 * the rows, a faint Yeni iş, which never moves. A right-click on a row (⇧F10 or the menu key on the
 * row picked) asks the page for its menu (`menu`), at the click or the row's corner.
 */
const props = defineProps<{ laps: LapView[]; selected: string | null; now: number; today: string; elsewhere: boolean }>();
const emit = defineEmits<{ select: [id: string]; openRun: [lap: string, run: string]; new: []; move: [moved: string, beside: string, after: boolean]; menu: [id: string, at: MenuPoint] }>();

type Row = {
  lap: LapView;
  /** Its place in the order, for a job on the schedule; null for one paused or off. */
  place: number | null;
  tag: string | null;
  /** Under its name: where it runs, or whose event it waits for, and when. */
  sub: string;
  /** Kalan: the countdown, or what the run in progress is at (a short word for it: the column is
   * narrow; `full`, its whole words, as the tooltip); `why`, a longer word for a missing one. */
  left: { text: string; live: "waiting" | "working" | null; soon: boolean; why?: string; full?: string; past?: boolean };
  /** What stands in Son 10's place for a job off the schedule. */
  state: string | null;
  /** The kit's tick on the row's left, as every list's bar is the agent's alone (lib/hud/tick): a
   * run under way, its agent waiting on the user, a script held for the user. A failed run and a job
   * off the schedule show in Son 10 and its state, not on the bar. */
  tick: "lap" | "wait" | null;
  /** Whose colour a waiting bar takes: the run's agent, or the one that wrote the held script. */
  agent: string | undefined;
  squares: Array<RunMark | null>;
};

/** The next moment of all the jobs on the schedule that don't run now: its row's countdown is the
 * laps' orange within the hour. */
const soonest = computed(() => Math.min(...props.laps.filter((lap) => scheduled(lap) && !lap.running && lap.nextAt !== null).map((lap) => lap.nextAt as number)));

/** `telemetry-api · CI kırmızıya dönünce`, `Her proje · Kart İncelenecek'e geçince`. */
function subOf(lap: LapView): string {
  const when = lap.when;
  const text = whenText(when, lapAgent(lap));
  if (when.kind !== "event") return `${lap.project ?? homePath(lap.folder)} · ${text}`;
  if (when.event === "meeting") return text;
  const from = when.project ? (snapshot.value?.projects.find((p) => p.path === when.project)?.name ?? t("laps.event.goneProject")) : t("laps.event.anyProject");
  return `${from} · ${text}`;
}

/** When a job last ran, for one with no next moment: the time today, else the day. */
function lastRun(lap: LapView): Row["left"] {
  const ran = [...lap.last].reverse().find((mark) => mark.result !== "skipped");
  if (!ran) return { text: "—", live: null, soon: false, full: t("laps.event.waiting") };
  const at = runMoment(ran.due);
  const today = new Date(ran.due).toDateString() === new Date(props.now).toDateString();
  return { text: today ? clockText(ran.due, language.value) : at, live: null, soon: false, past: true, full: t("laps.event.last", { time: at }) };
}

const rows = computed<Row[]>(() => {
  let place = 0;
  return props.laps.map((lap) => {
    const on = scheduled(lap);
    if (on) place++;
    const last = lap.last.slice(-10);
    const squares: Array<RunMark | null> = [...Array<null>(10 - last.length).fill(null), ...last];
    let left: Row["left"] = { text: "—", live: null, soon: false };
    if (lap.running) left = { text: phaseShort(lap.running, lap), full: phaseText(lap.running, lap), live: phaseTone(lap.running), soon: false };
    else if (on && lap.nextAt !== null) {
      const ms = lap.nextAt - props.now;
      left = { text: countdown(ms), live: null, soon: lap.nextAt === soonest.value && ms < 3_600_000 };
    } else if (on && lap.when.kind === "refill" && lap.noReading) left = { text: t("popover.fuel.unread"), live: null, soon: false, why: t("laps.reason.noReading") };
    else if (on && onEvent(lap)) left = lastRun(lap);
    let state: string | null = null;
    if (lap.paused === "failures") state = t("laps.paused.failures", { count: Math.max(lap.streak, lap.pauseAfter ?? 0) });
    else if (lap.paused === "user") state = t("laps.paused.user");
    else if (!lap.on) state = t("laps.off");
    const tick = lap.running ? (phaseTone(lap.running) === "waiting" ? "wait" : "lap") : lap.review ? "wait" : null;
    const agent = tick !== "wait" ? undefined : lap.running ? lapAgent(lap) : (lap.by ?? "claude");
    return { lap, place: on ? place : null, tag: onEvent(lap) ? null : dayOffTag(lap, props.today), sub: subOf(lap), left, state, tick, agent, squares };
  });
});

const list = ref<HTMLElement | null>(null);

/** Drag to reorder, as the project list (lib/groupReorder): a row among the rows of its part
 * alone (`data-zone`), held at its part's edge when the pointer goes beyond it. Not while
 * another Pitwall holds the laps: the core would refuse the order. */
const drag = useGroupReorder(list, (change: Drop) => emit("move", parseKey(change.moved).id, parseKey(change.beside).id, change.after));

function press(event: PointerEvent, id: string): void {
  if (!props.elsewhere) drag.down(event, rowKey(id));
}

function pick(id: string): void {
  if (drag.isClick()) emit("select", id);
}

/** ↑/↓ (and Home/End) move the pick, the keyboard going with it; ⇧F10 or the menu key opens the
 * picked row's menu at its corner. */
function onKey(event: KeyboardEvent): void {
  if (event.key === "ContextMenu" || (event.shiftKey && event.key === "F10")) {
    event.preventDefault();
    const row = props.selected ? list.value?.querySelector<HTMLElement>(`[data-lap="${props.selected}"]`) : null;
    if (!row || !props.selected) return;
    const box = row.getBoundingClientRect();
    emit("menu", props.selected, { clientX: box.left + 24, clientY: box.bottom - 8 });
    return;
  }
  const at = props.laps.findIndex((lap) => lap.id === props.selected);
  let to = at;
  if (event.key === "ArrowDown") to = Math.min(props.laps.length - 1, at + 1);
  else if (event.key === "ArrowUp") to = Math.max(0, at - 1);
  else if (event.key === "Home") to = 0;
  else if (event.key === "End") to = props.laps.length - 1;
  else return;
  event.preventDefault();
  const next = props.laps[to];
  if (!next) return;
  emit("select", next.id);
  void nextTick(() => list.value?.querySelector<HTMLElement>(`[data-lap="${next.id}"]`)?.focus({ preventScroll: false }));
}

function squareLabel(mark: RunMark): string {
  return `${resultLabel(mark.result)} · ${runMoment(mark.due)}`;
}
</script>

<template>
  <section class="tower" data-h="sheet" data-bend="left" data-cut="4 14 4 14" data-grid="0 0 48 48">
    <div class="tower-head" aria-hidden="true">
      <span class="section-label">{{ t("laps.tower.place") }}</span>
      <span class="section-label">{{ t("laps.tower.job") }}</span>
      <span class="section-label left-head">{{ t("laps.tower.left") }}</span>
      <span class="section-label last-head">{{ t("laps.tower.last") }}</span>
    </div>
    <div class="tower-rule" data-h="rule" data-fade="right"></div>
    <!-- Its rows are its own children, one under the other: the drag (lib/groupReorder) counts on it. -->
    <div ref="list" :class="['tower-rows', drag.listClass()]" data-h="list" data-hclip role="listbox" :aria-label="t('laps.title')" @keydown="onKey">
      <div
        v-for="row in rows"
        :key="row.lap.id"
        :data-lap="row.lap.id"
        :data-path="row.lap.id"
        :data-zone="towerPart(row.lap)"
        :class="['tower-row', { on: row.lap.id === selected, dim: row.place === null }, drag.lineClass(rowKey(row.lap.id))]"
        :style="drag.lineStyle(rowKey(row.lap.id))"
        data-h="row"
        :data-state="row.tick ?? undefined"
        :data-agent="row.agent"
        data-tick="1"
        role="option"
        :aria-selected="row.lap.id === selected"
        :tabindex="row.lap.id === selected ? 0 : -1"
        @pointerdown="press($event, row.lap.id)"
        @click="pick(row.lap.id)"
        @contextmenu.prevent="emit('menu', row.lap.id, $event)"
      >
        <span v-if="row.place !== null" class="place">{{ row.place }}</span>
        <span v-else class="place idle"><Icon :name="row.lap.paused ? 'pause' : 'minus'" :size="11" /></span>

        <span class="job">
          <span class="job-head">
            <span class="name" :title="row.lap.name">{{ row.lap.name }}</span>
            <span v-if="row.lap.unread" class="unread" role="img" :aria-label="t('laps.unread', { count: row.lap.unread })" :title="t('laps.unread', { count: row.lap.unread })"></span>
            <span v-if="row.tag" class="pill tag">{{ row.tag }}</span>
          </span>
          <span class="sub" :title="row.sub"><Icon :name="onEvent(row.lap) ? 'zap' : 'clock'" :size="11" class="sub-icon" /><span class="sub-text">{{ row.sub }}</span></span>
        </span>

        <!-- A run in progress: its words open its dialog, on its terminal; the row still picks. -->
        <span
          v-if="row.lap.running"
          :class="['left', 'live', 'open']"
          role="button"
          data-no-drag
          :title="`${row.left.full}\n${t('laps.runs.terminal')}`"
          @click.stop="emit('openRun', row.lap.id, row.lap.running.run)"
        >
          <ClaudeDot :live="{ phase: row.left.live ?? 'working', text: row.left.text }" />
          <span class="left-text">{{ row.left.text }}</span>
        </span>
        <span v-else :class="['left', { soon: row.left.soon, live: row.left.live, said: row.left.why, past: row.left.past }]" :title="row.left.why ?? row.left.full">
          <ClaudeDot v-if="row.left.live" :live="{ phase: row.left.live, text: row.left.text }" />
          <span class="left-text">{{ row.left.text }}</span>
        </span>

        <span v-if="row.state" class="last"><span class="pill">{{ row.state }}</span></span>
        <span v-else class="last squares">
          <template v-for="(mark, i) in row.squares" :key="mark?.id ?? `none-${i}`">
            <button
              v-if="mark"
              type="button"
              tabindex="-1"
              :class="['square', markTone(mark.result)]"
              data-no-drag
              :aria-label="squareLabel(mark)"
              :title="squareLabel(mark)"
              @click.stop="mark.result === null ? emit('select', row.lap.id) : emit('openRun', row.lap.id, mark.id)"
            ></button>
            <span v-else class="square none" aria-hidden="true"></span>
          </template>
        </span>
      </div>
    </div>
    <!-- The next row's place: a new job, as the head's Yeni iş. -->
    <button type="button" class="tower-new" @click="emit('new')">
      <span class="new-plus"><Icon name="plus" :size="13" /></span>
      <span class="new-text">{{ t("laps.edit.new") }}</span>
    </button>
    <slot name="foot" />
  </section>
</template>

<style scoped src="./laps.css"></style>

<style scoped>
.tower {
  flex: 1 1 auto;
  min-width: 0;
  min-height: 0;
  display: flex;
  flex-direction: column;
  container-type: inline-size;
}

.tower-head,
.tower-row,
.tower-new {
  display: grid;
  grid-template-columns: 44px minmax(0, 1fr) 104px 142px;
  align-items: center;
  padding: 0 12px;
}

.tower-head {
  height: 40px;
  flex-shrink: 0;
  padding: 0 18px 0 16px;
}

.tower-rule {
  flex-shrink: 0;
  margin: 0 14px;
}

.left-head {
  text-align: right;
  padding-right: 14px;
}

/* As tall as its rows, up to the room there is: the new job's row comes right under them. */
.tower-rows {
  flex: 0 1 auto;
  min-height: 0;
  overflow-y: auto;
  scrollbar-width: none;
  padding: 8px 8px 12px;
}

/* The line between rows is straight and its own, not the row's border, which its rounded corners
   would bend; it gives way beside a row that is lit (picked, under the pointer, carried), whose
   rounded ground stands alone. */
.tower-row {
  position: relative;
  height: 58px;
  padding: 0 10px 0 8px;
  cursor: pointer;
}

.tower-row:focus-visible {
  outline: 2px solid var(--focus-ring);
  outline-offset: -2px;
}

.tower-row.dim {
  opacity: 0.55;
}

.tower-row.dim.on {
  opacity: 0.8;
}

/* Drag to reorder, as the project list's rows (lib/groupReorder): the row lifts and follows the
   pointer, the others of its part slide aside to show where it lands, and on release it slides
   into place. */
.tower-rows.reordering .tower-row {
  transition: transform 180ms cubic-bezier(0.2, 0.8, 0.2, 1);
}

/* The shadow falls below the row only: sideways it would be cut at the list's edges. */
.tower-row.dragging {
  z-index: 2;
  background: var(--bg-selected-solid);
  box-shadow:
    0 14px 22px -14px var(--shade-drag),
    inset 0 0 0 1px var(--line-selected);
}

.tower-rows.reordering .carried {
  transition: none;
}

.tower-rows.reordering .carried.settling {
  transition: transform 160ms ease-out;
}

.tower-rows.frozen .tower-row {
  transition: none !important;
}

@media (prefers-reduced-motion: reduce) {
  .tower-rows.reordering .tower-row,
  .tower-rows.reordering .carried.settling {
    transition: none;
  }
}

.place {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  justify-self: center;
  min-width: 26px;
  height: 26px;
  color: var(--text-strong);
  font-family: var(--font-mono);
  font-size: 17px;
  font-weight: 500;
  letter-spacing: -0.02em;
}

.place.idle {
  color: var(--text-faint);
}

.tower-row.dim .place {
  color: var(--text-muted);
}

.job {
  display: flex;
  flex-direction: column;
  gap: 4px;
  min-width: 0;
}

.job-head {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}

.sub {
  display: flex;
  align-items: center;
  gap: 5px;
  min-width: 0;
  font-size: 11.5px;
  color: var(--text-muted);
}

.sub-icon {
  flex-shrink: 0;
}

.sub-text {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.name {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 13.5px;
  font-weight: 500;
  color: var(--text-strong);
}

.tower-row.dim .name {
  font-weight: 400;
  color: var(--text-soft);
}

/* A result not opened yet: the laps' orange. */
.unread {
  flex-shrink: 0;
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: var(--claude);
}

/* Faint until the pointer or the keyboard comes: a row of the list, not a button of its own. */
.tower-new {
  flex-shrink: 0;
  height: 40px;
  margin: 0 8px 4px;
  padding: 0 10px 0 8px;
  border: 0;
  background: transparent;
  color: var(--text-faint);
  font-size: 13px;
  text-align: left;
}

.tower-new:hover {
  color: var(--text-soft);
}

.tower-new:focus-visible {
  outline: 2px solid var(--focus-ring);
  outline-offset: -2px;
  color: var(--text-soft);
}

.new-plus {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 26px;
  height: 26px;
}

.new-text {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
}

.left {
  display: flex;
  align-items: center;
  justify-content: flex-end;
  gap: 6px;
  min-width: 0;
  padding-right: 14px;
  font-family: var(--font-mono);
  font-size: 13px;
  font-variant-numeric: tabular-nums;
  color: var(--text);
}

.left-text {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.left.soon {
  color: var(--claude-text);
}

/* Why there is no countdown, in words. */
/* When it last ran, where the others count down: quieter than a time that is still to come. */
.left.past {
  color: var(--text-subtle);
}

.left.said {
  font-family: var(--font);
  font-size: 12px;
  color: var(--text-soft);
}

/* A run in progress: its words, in the agent's colour. */
.left.live {
  font-family: var(--font);
  font-size: 12px;
  color: var(--claude-text);
}

.left.open:hover .left-text {
  text-decoration: underline;
  text-underline-offset: 2px;
}

.last {
  display: flex;
  align-items: center;
  min-width: 0;
}

.squares {
  gap: 3px;
}

.square {
  flex-shrink: 0;
  width: 11px;
  height: 11px;
  padding: 0;
  border: 0;
  border-radius: 2px;
  transition: transform 0.12s, opacity 0.12s;
}

.square.ok {
  background: var(--run);
  opacity: 0.82;
}

.square.bad {
  background: var(--crash);
  opacity: 0.9;
}

.square.grey {
  background: var(--claude-idle);
  opacity: 0.55;
}

.square.going {
  background: var(--claude);
}

.square.none {
  background: none;
  box-shadow: inset 0 0 0 1px var(--line);
  opacity: 0.6;
}

button.square:hover {
  transform: scale(1.25);
  opacity: 1;
}

/* Narrow: the squares go first, then Kalan's room shrinks. */
@container (max-width: 470px) {
  .tower-head,
  .tower-row,
  .tower-new {
    grid-template-columns: 38px minmax(0, 1fr) 96px 0;
  }

  .last,
  .last-head {
    display: none;
  }

  /* The day off stands in the job's details; its name needs the line. */
  .tag {
    display: none;
  }
}

/* The smallest windows: a name takes two lines before it is cut short. */
@container (max-width: 360px) {
  .tower-head,
  .tower-row,
  .tower-new {
    grid-template-columns: 38px minmax(0, 1fr) fit-content(84px);
    column-gap: 4px;
  }

  .left {
    padding-right: 4px;
  }

  .left-head {
    padding-right: 0;
  }

  .job {
    gap: 2px;
  }

  .name {
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    overflow-wrap: anywhere;
    white-space: normal;
    font-size: 13px;
    line-height: 1.2;
  }
}
</style>
