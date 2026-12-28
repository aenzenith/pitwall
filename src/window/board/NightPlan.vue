<script setup lang="ts">
import { computed, nextTick, onMounted, ref, watch } from "vue";

import AgentMark from "../../components/AgentMark.vue";
import Collapse from "../../components/Collapse.vue";
import Icon from "../../components/Icon.vue";
import KitSelect, { type KitOption } from "../../components/KitSelect.vue";
import Spinner from "../../components/Spinner.vue";
import { agentOn } from "../../lib/agents";
import { agentKey, readTime } from "../../lib/format";
import { clockText, percentText } from "../../lib/fuel";
import { parseKey, rowKey, useGroupReorder } from "../../lib/groupReorder";
import { language, t, type Key } from "../../lib/i18n";
import {
  agentLeft,
  agentName,
  codexUnheard,
  estimateOf,
  firstPlan,
  guess,
  hoursOf,
  leftOut,
  loadEstimates,
  mayAsk,
  meet,
  minutesText,
  night,
  nightOpen,
  offered,
  over,
  plan,
  planned,
  planRules,
  projectName,
  startOf,
  summaryAsked,
  type NightRules,
  type Slot,
} from "../../lib/nightShift";
import { dragRegion, isMac, keys } from "../../lib/platform";
import { useSlide } from "../../lib/slide";
import { choiceAgent, modeLabel, modesOf } from "../../lib/start";
import { api, now, snapshot } from "../../lib/store";
import type { Agent } from "../../lib/types";
import NightTracks, { type NightBlock } from "./NightTracks.vue";

/**
 * The next night shift, before it starts: the cards up next in the order they will be given, with
 * the mode each starts in, the hours and the limits, when each is expected to run and what it may
 * take (known only where enough cards of that project and agent were counted), and what may hold
 * the night up. Nothing is given from here: the core takes the plan as it stands (`night_start`).
 */
const rules = computed<NightRules>(() => planRules.value ?? night.value?.rules ?? { from: 23 * 60, to: 7 * 60, keep: 35, codex: false, moveOn: true, awake: true, tell: false });
function set(change: Partial<NightRules>): void {
  planRules.value = { ...rules.value, ...change };
}

// One with nothing in it is made again: cards may have come up next since.
if (!plan.value?.length) plan.value = firstPlan();
onMounted(() => void loadEstimates());

const span = computed(() => hoursOf(rules.value, now.value));
const slots = computed(() => {
  const cards = planned.value.map((row) => ({ id: row.id, path: row.card.path, agent: choiceAgent(row.start) }));
  return new Map(guess(cards, span.value, rules.value).map((slot) => [slot.id, slot]));
});

const clock = (at: number): string => clockText(at, language.value);
const share = (value: number): string => percentText(value, language.value, value < 10 ? 1 : 0);

const NOTES: Record<NonNullable<Slot["why"]>, Key> = { refill: "night.why.refill", share: "night.overShare", hours: "night.wontFit", noReading: "night.noReadingShort" };

const rows = computed(() =>
  planned.value.map((row) => {
    const slot = slots.value.get(row.id);
    const agent = slot?.agent ?? choiceAgent(row.start);
    const cost = estimateOf(row.card.path, agent).share;
    const notes = [slot?.handed ? t("night.handed") : "", slot?.why ? t(NOTES[slot.why]) : "", row.second ? t("night.second") : ""].filter(Boolean);
    return {
      ...row,
      agent,
      own: choiceAgent(row.start),
      project: projectName(row.card.path),
      notes: notes.join(" · "),
      time: slot?.start ? (slot.known ? `≈ ${clock(slot.start)} – ${clock(slot.end ?? slot.start)}` : `≈ ${clock(slot.start)}`) : "—",
      cost: cost === null ? null : `≈ ${share(cost)}`,
    };
  }),
);

/** The agents of the plan, and Codex while it may take over. */
const agents = computed<Agent[]>(() => {
  const all = new Set<Agent>(rows.value.flatMap((row) => [row.own, row.agent]));
  if (rules.value.codex && agentOn("codex")) all.add("codex");
  return (["claude", "codex", "antigravity"] as Agent[]).filter((agent) => all.has(agent));
});

/** What each agent's cards may take of its week; null when one of them isn't known. */
const weeks = computed(() =>
  agents.value.map((agent) => {
    const mine = rows.value.filter((row) => row.agent === agent && slots.value.get(row.id)?.start);
    const costs = mine.map((row) => estimateOf(row.card.path, agent).share);
    const spent = costs.includes(null) ? null : costs.reduce<number>((sum, each) => sum + (each ?? 0), 0);
    const left = agentLeft(agent, now.value);
    return { agent, cards: mine.length, spent, week: left.week, after: left.week === null ? null : Math.max(0, left.week - (spent ?? 0)), read: left.read };
  }),
);

const sub = computed(() =>
  [
    t("night.sub", { count: rows.value.length }),
    `${clock(span.value.from)} – ${clock(span.value.to)}`,
    ...weeks.value.flatMap((each) => (each.cards && each.spent !== null ? [`${agentName(each.agent)} ≈ ${share(each.spent)}`] : [])),
  ].join(" · "),
);

const blocks = computed<NightBlock[]>(() =>
  rows.value.flatMap((row) => {
    const slot = slots.value.get(row.id);
    if (!slot?.start || !slot.end) return [];
    return { id: row.id, agent: slot.agent, title: row.card.title, start: slot.start, end: slot.end, state: slot.known ? "coming" : "guess" };
  }),
);
const refills = computed(() => agents.value.flatMap((agent) => {
  const at = agentLeft(agent, now.value).refill;
  return at ? [{ agent, at }] : [];
}));

/* ---------- the cards ---------- */

const more = computed<KitOption[]>(() => {
  const taken = planned.value;
  return offered.value
    .filter((card) => !taken.some((row) => row.id === card.id))
    .map((card) => ({ value: card.id, label: card.title, group: projectName(card.path), detail: taken.some((row) => meet(row.card.path, card.path)) ? t("night.addSecond") : undefined }));
});

function add(id: string): void {
  const card = offered.value.find((each) => each.id === id);
  if (card && planned.value.length < 40) plan.value = [...(plan.value ?? []), { id, start: startOf(card) }];
}

function remove(id: string): void {
  const at = rows.value.findIndex((row) => row.id === id);
  plan.value = planned.value.filter((row) => row.id !== id).map(({ id: card, start }) => ({ id: card, start }));
  focusRow(rows.value[Math.min(at, rows.value.length - 1)]?.id);
}

function setMode(id: string, mode: string): void {
  plan.value = (plan.value ?? []).map((row) => (row.id === id ? { ...row, start: { ...row.start, mode } } : row));
}

function place(moved: string, beside: string, after: boolean): void {
  const order = planned.value.map(({ id, start }) => ({ id, start }));
  const row = order.find((each) => each.id === moved);
  if (!row || moved === beside) return;
  const rest = order.filter((each) => each !== row);
  rest.splice(rest.findIndex((each) => each.id === beside) + (after ? 1 : 0), 0, row);
  plan.value = rest;
}

function step(id: string, by: 1 | -1): void {
  const at = rows.value.findIndex((row) => row.id === id);
  const beside = rows.value[at + by];
  if (!beside) return;
  place(id, beside.id, by > 0);
  focusRow(id);
}

const list = ref<HTMLElement | null>(null);
/** The box the list scrolls in, with what stands under it. */
const scroller = ref<HTMLElement | null>(null);
const drag = useGroupReorder(list, (change) => place(parseKey(change.moved).id, parseKey(change.beside).id, change.after), scroller);

// A card added, taken out or moved by its keys: the rest slides to its new place, as a drag leaves it.
useSlide(scroller, () => rows.value.map((row) => row.id).join(), "top");

const current = ref<string | null>(null);
const held = computed(() => (rows.value.some((row) => row.id === current.value) ? current.value : (rows.value[0]?.id ?? null)));

function focusRow(id: string | undefined): void {
  if (!id) return;
  current.value = id;
  void nextTick(() => list.value?.querySelector<HTMLElement>(`[data-path="${CSS.escape(id)}"]`)?.focus());
}

/** ↑/↓ go between the cards, with ⌥ they move the card; ⌫ takes it out. */
function onKey(event: KeyboardEvent): void {
  if (event.target instanceof HTMLElement && event.target.getAttribute("role") !== "option") return;
  const at = rows.value.findIndex((row) => row.id === held.value);
  const id = rows.value[at]?.id;
  if (!id) return;
  const by = event.key === "ArrowDown" ? 1 : event.key === "ArrowUp" ? -1 : 0;
  if (by && event.altKey) step(id, by);
  else if (by) focusRow(rows.value[at + by]?.id);
  else if (event.key === "Delete" || event.key === "Backspace") remove(id);
  else return;
  event.preventDefault();
}

/* ---------- what may hold it up ---------- */

const warnings = computed(() => {
  const said: Array<{ key: string; text: string }> = [];
  const asks = rows.value.filter((row) => mayAsk(row.start)).length;
  if (asks) said.push({ key: "asks", text: t("night.warn.asks", { count: asks }) });
  const paths = new Set(rows.value.map((row) => row.card.path));
  const changed = (snapshot.value?.projects ?? []).filter((project) => paths.has(project.path) && project.git?.changes).map((project) => project.name);
  if (changed.length) said.push({ key: "changes", text: t("night.warn.changes", { names: changed.join(", ") }) });
  const waits = rows.value.filter((row) => row.card.schedule).length;
  if (waits) said.push({ key: "waits", text: t("night.warn.waits", { count: waits }) });
  for (const week of weeks.value) if (!week.read) said.push({ key: `reading-${week.agent}`, text: t(agentKey("night.warn.noReading", week.agent)) });
  if (agents.value.includes("codex") && codexUnheard()) said.push({ key: "hook", text: t("night.warn.noHook.codex") });
  if (leftOut.value) said.push({ key: "left-out", text: t("core.night.error.unfollowed.antigravity") });
  said.push({ key: "lid", text: t(isMac ? "night.warn.lid" : "night.warn.lid.other") });
  return said;
});

/* ---------- the limits ---------- */

const keeps = computed<KitOption[]>(() => [...new Set([0, 10, 20, 25, 30, 35, 40, 50, 60, 70, 80, rules.value.keep])].sort((a, b) => a - b).map((value) => ({ value: String(value), label: percentText(value, language.value) })));

type End = "from" | "to";
/** What is typed in a field and not taken yet: kept as typed while the page redraws by the clock. */
const typed = ref<Partial<Record<End, string>>>({});
const timeError = ref(false);
const timeText = (which: End): string => typed.value[which] ?? minutesText(rules.value[which]);

/** An hour as the laps' fields take one (lib/format: `readTime`). */
function setTime(event: Event, which: End): void {
  const value = readTime((event.target as HTMLInputElement).value);
  if (value !== null) {
    const [hours, minutes] = value.split(":").map(Number);
    delete typed.value[which];
    set({ [which]: hours * 60 + minutes });
  }
  timeError.value = Object.values(typed.value).some((text) => readTime(text) === null);
}

const switches = computed(() => {
  const list: Array<{ key: "codex" | "moveOn" | "awake" | "tell"; name: Key; hint: Key }> = [
    { key: "moveOn", name: "night.moveOn", hint: "night.moveOn.hint" },
    { key: "awake", name: isMac ? "night.awake" : "night.awake.other", hint: "night.awake.hint" },
    { key: "tell", name: "night.tell", hint: "night.tell.hint" },
  ];
  if (agentOn("claude") && agentOn("codex")) list.unshift({ key: "codex", name: "night.codex", hint: "night.codex.hint" });
  return list;
});

/* ---------- the start ---------- */

const starting = ref(false);
const error = ref("");
const trouble = computed(() => error.value || (night.value?.elsewhere ? t("night.elsewhere") : ""));
/** What it said, while its line folds up. */
const lastTrouble = ref("");
watch(trouble, (_, before) => before && (lastTrouble.value = before));
const ready = computed(() => rows.value.length > 0 && rules.value.from !== rules.value.to && !night.value?.elsewhere);

async function start(): Promise<void> {
  if (starting.value || !ready.value) return;
  starting.value = true;
  try {
    await api.nightStart(
      { ...rules.value },
      planned.value.map((row) => ({ card: row.id, start: { ...row.start }, second: row.second })),
    );
    error.value = "";
    [plan.value, planRules.value] = [null, null];
  } catch (failure) {
    error.value = String(failure);
  } finally {
    starting.value = false;
  }
}
</script>

<template>
  <div class="night-page">
    <header class="night-bar" data-on-road :data-tauri-drag-region="dragRegion">
      <button type="button" class="night-back" data-h="btn" data-quiet :title="t('night.back')" :aria-label="t('night.back')" @click="nightOpen = false"><Icon name="back" :size="14" /></button>
      <div class="night-heading">
        <h1>{{ t("night.title") }}</h1>
        <p :title="sub">{{ sub }}</p>
      </div>
      <button v-if="over" type="button" class="night-act" data-h="btn" @click="summaryAsked = true"><Icon name="sun" :size="13" />{{ t("night.last") }}</button>
      <KitSelect class="night-add" :options="more" :value="null" :label="t('night.add')" :action="{ label: t('night.add'), icon: 'plus' }" :search="t('night.addSearch')" :empty="t('night.addNone')" :no-match="() => t('board.none.search')" align="end" @pick="add" />
      <button type="button" class="night-act" data-h="btn" data-primary :disabled="!ready || starting" :aria-busy="starting" @click="start">
        <Spinner v-if="starting" :size="12" />
        <Icon v-else name="moon" :size="13" />{{ t(span.from <= now ? "night.start" : "night.set") }}
      </button>
    </header>
    <Collapse :show="!!trouble">
      <p class="night-error" role="alert">{{ trouble || lastTrouble }}</p>
    </Collapse>

    <div class="night-cols">
      <div class="night-main">
        <section class="night-tracks" data-h="sheet" data-bend="left" data-cut="4 14 4 14">
          <NightTracks :from="span.from" :to="span.to" :agents="agents" :blocks="blocks" :refills="refills" @pick="focusRow" />
        </section>

        <section class="night-cards" data-h="sheet" data-bend="left" data-top="flat" data-cut="4 14 4 14">
          <div class="section-label">{{ t("night.order") }}</div>
          <div ref="scroller" class="night-scroll" data-hclip>
            <p v-if="!rows.length" class="night-text none">{{ t(offered.length ? "night.emptyPlan" : "night.empty") }}</p>
            <template v-else>
              <span id="night-keys" class="sr-only">{{ t("night.rowKeys", { alt: keys("alt") }) }}</span>
              <div ref="list" :class="['cards', drag.listClass()]" data-h="list" role="listbox" :aria-label="t('night.order')" aria-describedby="night-keys" @keydown="onKey">
                <div
                  v-for="(row, i) in rows"
                  :key="row.id"
                  :data-path="row.id"
                  :data-slide="row.id"
                  :class="['night-row', drag.lineClass(rowKey(row.id))]"
                  :style="drag.lineStyle(rowKey(row.id))"
                  data-h="row"
                  role="option"
                  :aria-selected="row.id === held"
                  :aria-label="[row.card.title, row.project, row.time, row.notes].filter(Boolean).join(', ')"
                  :tabindex="row.id === held ? 0 : -1"
                  @focus="current = row.id"
                  @pointerdown="drag.down($event, rowKey(row.id))"
                >
                  <span class="place">{{ i + 1 }}</span>
                  <span class="mark"><AgentMark :agent="row.agent" :size="14" /></span>
                  <span class="words">
                    <b :title="row.card.title">{{ row.card.title }}</b>
                    <small :title="[row.project, row.notes].filter(Boolean).join(' · ')">{{ row.project }}<span v-if="row.notes" class="chip"> · {{ row.notes }}</span></small>
                  </span>
                  <span class="mode" data-no-drag>
                    <KitSelect
                      :options="modesOf(row.own).map((mode) => ({ value: mode, label: modeLabel(row.own, mode) }))"
                      :value="row.start.mode"
                      :label="t('night.mode', { title: row.card.title })"
                      align="end"
                      @pick="setMode(row.id, $event)"
                    />
                  </span>
                  <code class="time">{{ row.time }}</code>
                  <code :class="['cost', { none: !row.cost }]">{{ row.cost ?? t("night.unknown") }}</code>
                  <span class="acts" data-no-drag>
                    <button type="button" class="icon-btn up" data-h="btn" data-quiet tabindex="-1" :title="t('night.up')" :aria-label="t('night.up')" :disabled="i === 0" @click="step(row.id, -1)"><Icon name="chevron-down" :size="12" /></button>
                    <button type="button" class="icon-btn" data-h="btn" data-quiet tabindex="-1" :title="t('night.down')" :aria-label="t('night.down')" :disabled="i === rows.length - 1" @click="step(row.id, 1)"><Icon name="chevron-down" :size="12" /></button>
                    <button type="button" class="icon-btn" data-h="btn" data-quiet tabindex="-1" :title="t('night.remove')" :aria-label="t('night.remove')" @click="remove(row.id)"><Icon name="close" :size="12" /></button>
                  </span>
                </div>
              </div>

              <div class="before" data-slide="before">
                <div class="section-label">{{ t("night.before") }}</div>
                <p v-for="warning in warnings" :key="warning.key" class="night-text"><Icon name="info" :size="12" /><span>{{ warning.text }}</span></p>
              </div>
            </template>
          </div>
        </section>
      </div>

      <section class="night-side" data-h="sheet" data-bend="right" data-cut="14 4 14 4" :aria-label="t('night.limits')">
        <div class="night-side-in" data-hclip>
          <div class="section-label">{{ t("night.hours") }}</div>
          <div class="hours-row">
            <input data-h="field" class="time-field" maxlength="5" :value="timeText('from')" :aria-label="t('night.from')" @input="typed.from = ($event.target as HTMLInputElement).value" @change="setTime($event, 'from')" />
            <span aria-hidden="true">–</span>
            <input data-h="field" class="time-field" maxlength="5" :value="timeText('to')" :aria-label="t('night.to')" @input="typed.to = ($event.target as HTMLInputElement).value" @change="setTime($event, 'to')" />
          </div>
          <p v-if="timeError" class="night-text bad" role="alert">{{ t("laps.when.badTime") }}</p>
          <p v-else class="night-text faint">{{ t("night.hours.hint") }}</p>

          <div class="section-label">{{ t("night.limits") }}</div>
          <div class="set">
            <span class="set-words"><b>{{ t("night.keep") }}</b><small>{{ t("night.keep.hint", { share: percentText(rules.keep, language) }) }}</small></span>
            <KitSelect class="keep" :options="keeps" :value="String(rules.keep)" :label="t('night.keep')" align="end" @pick="set({ keep: Number($event) })" />
          </div>
          <label v-for="each in switches" :key="each.key" class="set">
            <span class="set-words"><b>{{ t(each.name) }}</b><small>{{ t(each.hint) }}</small></span>
            <input type="checkbox" role="switch" data-h="switch" :checked="rules[each.key]" @change="set({ [each.key]: ($event.target as HTMLInputElement).checked })" />
          </label>

          <div class="section-label">{{ t("night.week") }}</div>
          <div v-for="week in weeks" :key="week.agent" class="night-week">
            <span class="mark" :title="agentName(week.agent)"><AgentMark :agent="week.agent" :size="13" /></span>
            <template v-if="week.week !== null && week.after !== null">
              <span data-h="bar" data-max="100" :data-tone="week.agent" :data-v="Math.round(week.after)"></span>
              <code>{{ week.spent ? `${percentText(week.week, language)} → ${percentText(week.after, language)}` : t("night.weekLeft", { share: percentText(week.week, language) }) }}</code>
            </template>
            <code v-else>{{ t("night.noReadingShort") }}</code>
          </div>
          <p class="night-text faint">{{ t("night.guess") }}</p>

          <div class="section-label">{{ t("night.morningAt", { time: clock(span.to) }) }}</div>
          <p class="night-text">{{ t("night.morningHint") }}</p>
        </div>
      </section>
    </div>
  </div>
</template>

<style scoped src="./reset.css"></style>
<style scoped src="./night-shift.css"></style>
<style scoped>
.night-page {
  flex: 1 1 auto;
  min-width: 0;
  min-height: 0;
  display: flex;
  flex-direction: column;
}

.night-add :deep(.ksel-action) {
  height: 28px;
  padding: 0 12px;
  gap: 8px;
  font-size: 13px;
}

.night-text.none {
  padding: 6px 10px;
}

/* Drag to order, as the laps' tower's rows (lib/groupReorder). */
.cards {
  position: relative;
}

.cards.reordering .night-row {
  transition: transform 180ms cubic-bezier(0.2, 0.8, 0.2, 1);
}

.night-row.dragging {
  z-index: 2;
  background: var(--bg-selected-solid);
  box-shadow: 0 14px 22px -14px var(--shade-drag);
}

.cards.reordering .carried {
  transition: none;
}

.cards.reordering .carried.settling {
  transition: transform 160ms ease-out;
}

.cards.frozen .night-row {
  transition: none !important;
}

@media (prefers-reduced-motion: reduce) {
  .cards.reordering .night-row,
  .cards.reordering .carried.settling {
    transition: none;
  }
}

.mode {
  width: 168px;
  flex-shrink: 1;
  min-width: 90px;
}

.time {
  width: 124px;
  text-align: right;
}

.acts {
  display: flex;
  flex-shrink: 0;
}

.up svg {
  transform: rotate(180deg);
}

@container night-main (max-width: 760px) {
  .acts .icon-btn:not(:last-child) {
    display: none;
  }

  .mode {
    width: 154px;
  }

  .time {
    width: 108px;
  }

  .night-row .cost {
    min-width: 72px;
  }
}

/* No room for one line: the mode goes under the card's words. */
@container night-main (max-width: 600px) {
  .time {
    display: none;
  }

  .night-row {
    flex-wrap: wrap;
    row-gap: 6px;
    height: auto;
    padding-block: 9px;
  }

  .mode {
    order: 1;
    width: calc(100% - 56px);
    max-width: 220px;
    flex-shrink: 0;
    margin-left: 56px;
  }
}

.before {
  position: relative;
  padding: 18px 10px 4px;
  display: flex;
  flex-direction: column;
  gap: 7px;
}

.before p {
  display: flex;
  gap: 9px;
  max-width: 92ch;
}

.before svg {
  flex-shrink: 0;
  margin-top: 3px;
  color: var(--text-subtle);
}

.hours-row {
  display: flex;
  align-items: center;
  gap: 8px;
  color: var(--text-subtle);
}

/* As the laps' time fields (laps/laps.css). */
.time-field {
  width: 62px;
  height: 26px;
  padding: 0 6px;
  color: var(--text);
  font-family: var(--font-mono);
  font-size: 12px;
  text-align: center;
  font-variant-numeric: tabular-nums;
}

.night-text.bad {
  color: var(--crash-text);
}

.set {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 14px;
  padding: 5px 0;
}

.set-words {
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.set-words b {
  font-size: 13px;
  font-weight: 550;
}

.set-words small {
  font-size: 12px;
  line-height: 1.4;
  color: var(--text-subtle);
}

.set input {
  flex-shrink: 0;
}

.keep {
  width: 76px;
  flex-shrink: 0;
}
</style>
