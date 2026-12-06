<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";

import { clockText, compactText, modelName, moneyText, percentText } from "../../lib/fuel";
import { language, t } from "../../lib/i18n";
import { api, visible } from "../../lib/store";
import type { Agent, DaySummary, SpendToday } from "../../lib/types";

/**
 * The Fuel page's side: what the agent picked used today, in all and split by model (its
 * `today`, the payload's own) or by project (the day's file, as the Today page reads it through
 * `day_summary`: each project's tokens and cost). A row picked tells its part in a sentence under
 * the list. Under the totals, the day's tokens hour by hour as a line, from the counts the day's
 * file holds (`samples`); none from a core that doesn't send them.
 */
const props = defineProps<{ agent: Agent; today: SpendToday | null; stale: boolean }>();

const REFRESH_MS = 30_000;
const HOUR_MS = 3_600_000;
/** The hours drawn at least: a day just begun still reads as hours, not as one short dash. */
const MIN_HOURS = 8;

type Row = { key: string; name: string; tokens: number; cost: number | null; mono: boolean };

const by = ref<"model" | "project">("model");
const picked = ref<{ model: string | null; project: string | null }>({ model: null, project: null });

/* ---------- the projects' part: the day's file ---------- */

const day = ref<DaySummary | null>(null);
let asked = 0;
let timer = 0;

async function load(): Promise<void> {
  const ask = ++asked;
  try {
    const summary = await api.daySummary(null);
    if (ask === asked) day.value = summary;
  } catch {
    // Kept as it was; the next refresh tries again.
  }
}

/** Asked for as the side comes up (the hours and the projects are both of it), and kept up while
 * the window is on screen. */
onMounted(() => {
  if (visible.value) void load();
  timer = window.setInterval(() => {
    if (visible.value) void load();
  }, REFRESH_MS);
});
onBeforeUnmount(() => window.clearInterval(timer));
watch(visible, (on) => {
  if (on) void load();
});
watch(by, (to) => {
  if (to === "project") void load();
});

/* ---------- the hours: the day's counts ---------- */

/** The start of the hour `at` is in, on this Mac's clock. */
function hourOf(at: number): number {
  const d = new Date(at);
  d.setMinutes(0, 0, 0);
  return d.getTime();
}

/** The hour after the one starting at `at` (a day with a clock change has one of 23 or 25). */
function nextHour(at: number): number {
  const d = new Date(at);
  d.setHours(d.getHours() + 1);
  return d.getTime();
}

/**
 * Each hour's tokens, from the first with any to the hour now: a count's rise over the one before
 * goes into the hour it was written in, so what was used while Pitwall was closed falls into the
 * first hour it counted again (the tooltip says so); a count lower than the one before (logs gone
 * from the day) adds nothing, and the next rise is over it.
 */
const hours = computed(() => {
  const summary = day.value;
  const samples = (codex.value ? summary?.codexSpend : summary?.spend)?.samples;
  if (!summary?.today || !samples?.length) return null;

  const used = new Map<number, number>();
  let before = 0;
  for (const [at, tokens] of samples) {
    const rise = Math.max(0, tokens - before);
    before = tokens;
    if (rise > 0) used.set(hourOf(at), (used.get(hourOf(at)) ?? 0) + rise);
  }
  if (!used.size) return null;

  const last = hourOf(Math.min(Math.max(summary.now, ...used.keys()), summary.end - 1));
  const starts: number[] = [];
  for (let at = Math.min(...used.keys()); at <= last; at = nextHour(at)) starts.push(at);
  while (starts.length < MIN_HOURS && starts[0] - HOUR_MS >= summary.start) starts.unshift(hourOf(starts[0] - HOUR_MS));

  // Four hours named at most, each under its own point of the line: the first, the last and two between.
  const n = starts.length;
  const marks = [...new Set([0, 1, 2, 3].map((k) => Math.round((k * (n - 1)) / 3)))];
  const ticks = marks.map((i) => ({ text: clockText(starts[i], lang.value), left: `${((i + 0.5) / n) * 100}%` }));
  return { values: starts.map((at) => used.get(at) ?? 0), ticks };
});

/* ---------- the rows ---------- */

const codex = computed(() => props.agent === "codex");
const lang = computed(() => language.value);

const total = computed(() => props.today?.tokens.total ?? 0);

const models = computed<Row[]>(() =>
  (props.today?.models ?? [])
    .filter((m) => m.tokens.total > 0)
    .map((m) => ({ key: m.model, name: modelName(m.model), tokens: m.tokens.total, cost: m.priced ? m.costUsd : null, mono: false })),
);

/** The day's tokens of the agent as its file has them: the share of each project is of these. */
const dayTotal = computed(() => (codex.value ? day.value?.codexSpend?.tokens : day.value?.spend?.tokens) ?? total.value);

const projects = computed<Row[]>(() =>
  (day.value?.projects ?? [])
    .map((p) => {
      const spend = codex.value ? p.codexSpend : p.spend;
      return { key: p.path, name: p.name, tokens: spend?.tokens ?? 0, cost: spend?.cost ?? null, mono: true };
    })
    .filter((r) => r.tokens > 0)
    .sort((a, b) => b.tokens - a.tokens),
);

const rows = computed(() => (by.value === "model" ? models.value : projects.value));
const base = computed(() => (by.value === "model" ? total.value : dayTotal.value));
const most = computed(() => Math.max(1, ...rows.value.map((r) => r.tokens)));

/** The row picked, else the first. */
const current = computed(() => {
  const key = picked.value[by.value];
  return rows.value.find((r) => r.key === key) ?? rows.value[0] ?? null;
});

function pick(row: Row): void {
  picked.value = { ...picked.value, [by.value]: row.key };
}

const shareOf = (row: Row) => (base.value ? (row.tokens / base.value) * 100 : 0);

const detail = computed(() => {
  const row = current.value;
  if (!row) return "";
  const tokens = compactText(row.tokens, lang.value);
  if (by.value === "project") return t("fuel.side.projectLine", { name: row.name, tokens, share: percentText(shareOf(row), lang.value) });
  if (row.cost === null) return t("fuel.side.modelUnpriced", { name: row.name, tokens });
  return t("fuel.side.modelLine", { name: row.name, tokens, cost: moneyText(row.cost, "USD", lang.value) });
});

const empty = computed(() => {
  if (!total.value) return t(codex.value ? "fuel.side.none.codex" : "fuel.side.none");
  return by.value === "project" ? t("fuel.side.noProjects") : t(codex.value ? "fuel.side.none.codex" : "fuel.side.none");
});

const tone = computed(() => (props.stale ? "idle" : props.agent));
const totalText = computed(() => (total.value ? compactText(total.value, lang.value) : "—"));
const costText = computed(() => (props.today && props.today.costUsd > 0 ? `≈ ${moneyText(props.today.costUsd, "USD", lang.value)}` : "—"));
</script>

<template>
  <!-- A plate of the HUD's glass along the page's right side, bending toward it. -->
  <aside :class="['side', { stale }]" data-h="sheet" data-bend="right" data-cut="16 4 16 4" data-delay="0.12" :aria-label="t(codex ? 'fuel.side.title.codex' : 'fuel.side.title')">
    <div class="head">
      <span class="caps">{{ t(codex ? "fuel.side.title.codex" : "fuel.side.title") }}</span>
      <span class="by" data-h="seg" role="group" :aria-label="t('fuel.side.by')">
        <button type="button" :class="{ on: by === 'model' }" :aria-pressed="by === 'model'" @click="by = 'model'">{{ t("fuel.side.model") }}</button>
        <button type="button" :class="{ on: by === 'project' }" :aria-pressed="by === 'project'" @click="by = 'project'">{{ t("fuel.side.project") }}</button>
      </span>
    </div>
    <div class="totals">
      <div>
        <b data-swap>{{ totalText }}</b>
        <small>{{ t("fuel.side.tokens") }}</small>
      </div>
      <div>
        <b data-swap>{{ costText }}</b>
        <small>{{ t("fuel.side.cost") }}</small>
      </div>
    </div>
    <div v-if="hours" class="hours" role="img" :aria-label="t('fuel.side.hours')" :title="t('fuel.side.hoursTip')">
      <i class="spark" data-h="spark" :data-tone="tone" data-shape="line" :data-values="hours.values.join(',')" aria-hidden="true"></i>
      <div class="ticks" aria-hidden="true">
        <span v-for="tick in hours.ticks" :key="tick.text" :style="{ left: tick.left }">{{ tick.text }}</span>
      </div>
    </div>
    <i :class="['rule', { below: hours }]" data-h="rule" data-fade="right" aria-hidden="true"></i>
    <div class="list" data-h="list" data-hclip role="listbox" :aria-label="t(by === 'model' ? 'fuel.side.models' : 'fuel.side.projects')">
      <button
        v-for="row in rows"
        :key="row.key"
        type="button"
        role="option"
        :class="['row', { on: current?.key === row.key }]"
        data-h="row"
        :aria-selected="current?.key === row.key"
        @click="pick(row)"
      >
        <span :class="['name', { mono: row.mono }]" :title="row.name">{{ row.name }}</span>
        <span class="tokens">{{ compactText(row.tokens, lang) }}</span>
        <span class="cost">{{ row.cost === null ? "" : moneyText(row.cost, "USD", lang) }}</span>
        <i class="bar" data-h="bar" data-max="100" :data-v="Math.round((row.tokens / most) * 100)" :data-tone="tone" aria-hidden="true"></i>
        <span class="share">{{ percentText(shareOf(row), lang) }}</span>
      </button>
      <p v-if="!rows.length" class="empty">{{ empty }}</p>
    </div>
    <p v-if="current" class="detail" data-swap>{{ detail }}</p>
    <p class="note">{{ t("fuel.side.note") }}</p>
  </aside>
</template>

<style scoped>
/* The UA's ground and border of a kit button step back in a layer, so the kit's own plates (its CSS
   glass without WebGL, unlayered) still win over them. */
@layer hud-reset {
  button[data-h],
  [data-h="seg"] > button {
    border: 0;
    border-radius: 0;
    background-color: transparent;
    box-shadow: none;
  }
}

.side {
  min-width: 0;
  min-height: 0;
  display: flex;
  flex-direction: column;
  padding: 16px 18px 14px;
}

.head {
  display: flex;
  align-items: center;
  gap: 8px;
}

.caps {
  flex: 1 1 auto;
  min-width: 0;
  font-size: 11px;
  font-weight: 600;
  text-transform: uppercase;
  letter-spacing: 0.12em;
  color: var(--text-muted);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

:lang(zh) .caps,
:lang(ja) .caps {
  letter-spacing: 0;
}

.by {
  flex-shrink: 0;
  height: 24px;
  display: inline-flex;
  align-items: center;
  gap: 2px;
  padding: 2px;
}

.by > button {
  height: 20px;
  padding: 0 8px;
  font-size: 11.5px;
  color: var(--text-muted);
  white-space: nowrap;
}

.by > button.on {
  color: var(--text-strong);
}

.totals {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 12px;
  margin: 16px 0 10px;
}

.totals b {
  display: block;
  font-size: 23px;
  line-height: 26px;
  font-weight: 500;
  letter-spacing: -0.02em;
  color: var(--text-strong);
  white-space: nowrap;
  font-variant-numeric: tabular-nums;
}

.totals small {
  display: block;
  margin-top: 2px;
  font-size: 11.5px;
  color: var(--text-muted);
}

.rule {
  display: block;
  height: 1px;
  margin: 4px 0 6px;
}

.rule.below {
  margin-top: 12px;
}

.spark {
  display: block;
  height: 34px;
}

.ticks {
  position: relative;
  height: 12px;
  margin-top: 5px;
  font-family: var(--font-mono);
  font-size: 10px;
  line-height: 12px;
  color: var(--text-faint);
  font-variant-numeric: tabular-nums;
}

.ticks > span {
  position: absolute;
  top: 0;
  transform: translateX(-50%);
  white-space: nowrap;
}

.list {
  flex: 1 1 auto;
  min-height: 60px;
  margin: 0 -8px;
  padding: 2px 8px 8px;
  overflow-y: auto;
}

/* Name, tokens and cost on a line; the bar under them, the share at its end. */
.row {
  display: grid;
  grid-template-columns: minmax(0, 1fr) auto 58px;
  grid-template-rows: auto 4px;
  align-items: center;
  column-gap: 10px;
  row-gap: 6px;
  width: 100%;
  margin: 1px 0;
  padding: 8px 10px 9px 12px;
  font-size: 12.5px;
  text-align: left;
  color: var(--text-soft);
}

.name {
  min-width: 0;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  color: var(--text);
}

.row.on .name {
  color: var(--text-strong);
}

.name.mono {
  font-family: var(--font-mono);
  font-size: 12px;
}

.tokens,
.cost,
.share {
  font-family: var(--font-mono);
  text-align: right;
  white-space: nowrap;
  font-variant-numeric: tabular-nums;
}

.tokens {
  font-size: 11.5px;
  color: var(--text-soft);
}

.cost {
  font-size: 11.5px;
  color: var(--text-muted);
}

.bar {
  grid-column: 1 / span 2;
  display: block;
  height: 3px;
}

.share {
  font-size: 10.5px;
  line-height: 4px;
  color: var(--text-faint);
}

.empty {
  margin: 18px 0;
  font-size: 12.5px;
  color: var(--text-muted);
  text-align: center;
}

.detail {
  margin: 8px 0 0;
  min-height: 34px;
  font-size: 12px;
  line-height: 1.4;
  color: var(--text-soft);
}

.note {
  margin: 6px 0 0;
  font-size: 11px;
  line-height: 1.4;
  color: var(--text-faint);
}

.stale .totals b {
  color: var(--text-muted);
}
</style>
