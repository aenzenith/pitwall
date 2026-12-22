<script setup lang="ts">
import { computed } from "vue";

import { burnRate, clockText, compactText, dayClockText, LOW_LEFT, leftAtRefill, moneyText, pace, percentText } from "../../lib/fuel";
import { language, t } from "../../lib/i18n";
import type { Agent, SpendToday, UsageWindow } from "../../lib/types";

/**
 * The cluster's trip computer: the big dial's burn rate (the session's, or the week's on a reading
 * without one), what is left when it refills (or when it runs out first), and today's tokens with
 * what the API would have charged. `readAt`: when `window` was read.
 */
/** `counts`: the agent's tokens are counted (none are of Antigravity's): today's tokens and cost
 * are told only then. */
const props = withDefaults(defineProps<{ window: UsageWindow | null; readAt: number; today: SpendToday | null; counts?: boolean; stale: boolean; agent?: Agent }>(), { counts: true, agent: undefined });

const NONE = "—";

/** `meter`: a share (0–100) drawn as a bar under the value (what is left at the refill). */
type Cell = { key: string; value: string; label: string; hot: boolean; meter?: number };

const cells = computed<Cell[]>(() => {
  const lang = language.value;
  const window = props.window;
  const rate = window ? burnRate(window, props.readAt) : null;
  const state = window ? pace(window, props.readAt) : null;
  const atRefill = window ? leftAtRefill(window, props.readAt) : null;
  const today = props.today;
  // A week's moment needs its day.
  const when = (at: number) => (window?.id === "five_hour" ? clockText(at, lang) : dayClockText(at, lang));

  const refill: Cell =
    state?.kind === "out"
      ? { key: "refill", value: t("fuel.strip.empty", { time: when(state.emptyAt) }), label: t("fuel.trip.atPace"), hot: true }
      : {
          key: "refill",
          value: atRefill === null ? NONE : `~${percentText(atRefill, lang)}`,
          label: t("fuel.trip.atRefill"),
          hot: atRefill !== null && atRefill <= LOW_LEFT,
          meter: atRefill ?? undefined,
        };

  const burn: Cell = { key: "rate", value: rate === null ? NONE : t("fuel.trip.rateValue", { value: percentText(rate, lang, 1) }), label: t("fuel.trip.rate"), hot: false };
  if (!props.counts) return [burn, refill];
  return [
    burn,
    refill,
    { key: "tokens", value: today ? compactText(today.tokens.total, lang) : NONE, label: t("fuel.trip.tokens"), hot: false },
    { key: "cost", value: today ? `≈ ${moneyText(today.costUsd, "USD", lang)}` : NONE, label: t("fuel.trip.cost"), hot: false },
  ];
});
</script>

<template>
  <!-- A plate of the HUD's glass under the dials: level on top (the dials stand above it). -->
  <dl :class="['trip', { stale, two: cells.length === 2 }]" data-h="sheet" data-bend="none" data-top="flat" data-cut="4 12 4 12" data-delay="0.16">
    <template v-for="(cell, i) in cells" :key="cell.key">
      <i v-if="i" class="rule" data-h="rule" aria-hidden="true"></i>
      <div class="cell">
        <dt class="label caps" :title="cell.label">{{ cell.label }}</dt>
        <dd :class="['value', { hot: cell.hot, none: cell.value === NONE }]" data-swap>
          <span class="figure">{{ cell.value }}</span>
          <i v-if="cell.meter !== undefined" class="meter" data-h="bar" data-max="100" data-seg="12" :data-v="Math.round(cell.meter)" :data-tone="stale ? 'idle' : cell.hot ? 'bad' : (agent ?? 'claude')" aria-hidden="true"></i>
        </dd>
      </div>
    </template>
  </dl>
</template>

<style scoped>
/* Four equal parts side by side on the page's lower ground (FuelView's `.lower`), parted by lines;
   the first one's words start where the pace's and the foot's do, as far from the page's edge as
   from a line. */
.trip {
  display: grid;
  grid-template-columns: minmax(0, 1fr) 1px minmax(0, 1fr) 1px minmax(0, 1fr) 1px minmax(0, 1fr);
  align-items: stretch;
  margin: 0;
  padding: 4px 8px;
}

/* Without today's tokens and cost (an agent whose tokens aren't counted): its two parts. */
.trip.two {
  grid-template-columns: minmax(0, 1fr) 1px minmax(0, 1fr);
}

/* The hairlines between the parts, drawn by the kit. */
.rule {
  align-self: stretch;
  margin-block: 14px;
}

/* Its label in capitals over the value, as on a car's display. */
.cell {
  display: flex;
  flex-direction: column;
  justify-content: flex-start;
  gap: 6px;
  min-width: 0;
  padding: 18px 20px;
}

/* Set like the dials' figures. */
.value {
  margin: 0;
  display: flex;
  flex-direction: column;
  gap: 8px;
  font-size: clamp(18px, 1.6cqw, 26px);
  font-weight: 500;
  letter-spacing: -0.01em;
  color: var(--text-strong);
  font-variant-numeric: tabular-nums;
}

.figure {
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.meter {
  display: block;
  width: min(150px, 80%);
  height: 4px;
}

.value.hot {
  color: var(--crash-text);
}

.value.none {
  color: var(--text-faint);
}

.label {
  color: var(--text-muted);
  letter-spacing: 0.12em;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.stale .value.hot {
  color: var(--text-muted);
}

/* A narrow window: smaller figures, so a long one ("~20:14 に枯渇") still fits its cell. */
@container (max-width: 720px) {
  .cell {
    padding: 12px 12px;
  }

  .value {
    font-size: 15px;
  }
}
</style>
