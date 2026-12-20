<script setup lang="ts">
import { computed } from "vue";

import Rich from "../../components/Rich.vue";
import { clockText, dayClockText, isWeek, pace, position } from "../../lib/fuel";
import { language, t, type Key } from "../../lib/i18n";
import type { Agent, UsageWindow } from "../../lib/types";

/**
 * The session window, or the week on a reading without one, as a strip from its start to its
 * reset: the time gone by, now, what is still ahead and, at the pace so far, when the fuel runs
 * out. `readAt`: when `window` was read, the moment the pace is measured to. `agent`: whose window
 * (none: Claude's), named in what it says.
 */
const props = defineProps<{ window: UsageWindow; readAt: number; now: number; stale: boolean; agent?: Agent }>();

const HOUR = 3_600_000;
const DAY = 24 * HOUR;

const week = computed(() => isWeek(props.window));
const state = computed(() => pace(props.window, props.readAt));

/** A moment on the strip: the time in the session, the day and time in the week. */
function clock(at: number): string {
  return week.value ? dayClockText(at, language.value) : clockText(at, language.value);
}

function duration(ms: number): string {
  const minutes = Math.max(1, Math.round(ms / 60_000));
  const hours = Math.floor(minutes / 60);
  return hours ? t("time.duration", { hours, minutes: String(minutes % 60).padStart(2, "0") }) : t("time.durationMinutes", { minutes });
}

/** A label at `pct` of the strip, kept inside it at the ends. */
function label(pct: number): Record<string, string> {
  const shift = pct < 8 ? "0" : pct > 92 ? "-100%" : "-50%";
  return { left: `${pct}%`, transform: `translateX(${shift})` };
}

const strip = computed(() => {
  const s = state.value;
  if (s.kind === "idle") return null;
  const now = position(props.now, s.start, s.end);
  const hours: number[] = [];
  for (let at = s.start; at <= s.end; at += week.value ? DAY : HOUR) hours.push(at);
  return {
    range: `${clock(s.start)} – ${clock(s.end)}`,
    now,
    hours,
    empty: s.kind === "out" ? position(s.emptyAt, s.start, s.end) : null,
  };
});

/** The strip as the kit draws it (`data-h="spark"` spans, in tenths of a percent of the window):
 * what is gone in the agent's colour, what is ahead as a wait, from the moment it runs dry in red. */
const spans = computed(() => {
  const at = strip.value;
  if (!at) return null;
  const tone = props.stale ? "idle" : (props.agent ?? "claude");
  const n = Math.round(at.now * 10);
  const parts = [`0-${n}:${tone}`];
  if (at.empty !== null) {
    const e = Math.max(n, Math.round(at.empty * 10));
    parts.push(`${n}-${e}:${tone}!`, `${e}-1000:${props.stale ? "idle" : "bad"}!`);
  } else parts.push(`${n}-1000:${tone}!`);
  return { spans: parts.join(","), now: String(n) };
});

const SENTENCES = { idle: "fuel.pace.idle", empty: "fuel.pace.empty", early: "fuel.pace.early", out: "fuel.pace.out", lasts: "fuel.pace.lasts" } as const;
/** Codex's, where the sentence names the agent. */
const CODEX_SENTENCES = { ...SENTENCES, idle: "fuel.pace.idle.codex", empty: "fuel.pace.empty.codex", out: "fuel.pace.out.codex" } as const;
/** The week's, where the window is named a week and its moments have their day. */
const WEEK_SENTENCES = { idle: "fuel.pace.week.idle", empty: "fuel.pace.week.empty", early: "fuel.pace.week.early", out: "fuel.pace.week.out", lasts: "fuel.pace.week.lasts" } as const;
const CODEX_WEEK_SENTENCES = { ...WEEK_SENTENCES, idle: "fuel.pace.week.idle.codex", empty: "fuel.pace.week.empty.codex", out: "fuel.pace.week.out.codex" } as const;

type Sentences = Record<keyof typeof SENTENCES, Key>;
/** Each agent's sentences, the session's and the week's: Claude's name no agent. */
const AGENT_SENTENCES: Record<Agent, { session: Sentences; week: Sentences }> = {
  claude: { session: SENTENCES, week: WEEK_SENTENCES },
  codex: { session: CODEX_SENTENCES, week: CODEX_WEEK_SENTENCES },
};

const title = computed(() => t(week.value ? "fuel.pace.week.title" : "fuel.pace.title"));

/** What the strip means in words; all of it red once the fuel is out. */
const sentence = computed(() => {
  const own = AGENT_SENTENCES[props.agent ?? "claude"];
  const keys = week.value ? own.week : own.session;
  return { key: keys[state.value.kind], out: state.value.kind === "empty" };
});
</script>

<template>
  <!-- A plate of the HUD's glass under the trip computer, level on top. -->
  <section :class="['pace', { stale }]" :aria-label="title" data-h="sheet" data-bend="none" data-top="flat" data-cut="4 12 4 12" data-delay="0.2">
    <div class="head">
      <span class="card-title caps">{{ title }}</span>
      <p :class="['sentence', { out: sentence.out }]" data-swap>
        <Rich :text="t(sentence.key)">
          <template #empty><strong v-if="state.kind === 'out'" class="hot">{{ clock(state.emptyAt) }}</strong></template>
          <template #reset><span v-if="state.kind !== 'idle'">{{ clock(state.end) }}</span></template>
          <template #wait><span v-if="state.kind === 'out'">{{ duration(state.end - state.emptyAt) }}</span></template>
        </Rich>
      </p>
      <span v-if="strip" class="range" data-swap>{{ strip.range }}</span>
    </div>

    <!-- Drawn for the eye; the sentence above says the same. -->
    <div v-if="strip" class="strip" aria-hidden="true" data-swap>
      <div class="track">
        <span class="tag" :style="label(strip.now)">{{ t("fuel.strip.now", { time: clock(now) }) }}</span>
        <i v-if="spans" class="spans" data-h="spark" data-domain="0-1000" :data-spans="spans.spans" :data-now="spans.now"></i>
      </div>
      <div class="hours">
        <span v-for="at in strip.hours" :key="at">{{ clock(at) }}</span>
      </div>
    </div>
  </section>
</template>

<style scoped>
/* A plate of its own under the trip computer. */
.pace {
  display: flex;
  flex-direction: column;
  gap: 12px;
  min-width: 0;
  padding: 16px 20px 10px;
}

/* Title, the pace in words, the window's span; only the words may take a second line. */
.head {
  display: flex;
  align-items: baseline;
  gap: 10px;
  min-width: 0;
}

.head .card-title,
.range {
  flex-shrink: 0;
  white-space: nowrap;
}

.sentence {
  flex: 1 1 auto;
  min-width: 0;
  margin: 0;
  font-size: 13px;
  line-height: 1.5;
  color: var(--text-soft);
}

.sentence .hot {
  font-weight: 500;
  color: var(--crash-text);
}

.sentence.out {
  color: var(--crash-text);
}

.stale .sentence.out,
.stale .sentence .hot {
  color: inherit;
}

.range {
  font-family: var(--font-mono);
  font-size: 12px;
  color: var(--text-subtle);
}

.strip {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

/* "now" above the bar; the bar; the marks across it. */
.track {
  position: relative;
  height: 36px;
}

.tag {
  position: absolute;
  top: -2px;
  font-family: var(--font-mono);
  font-size: 12px;
  color: var(--text);
  white-space: nowrap;
}

/* The kit's spans, under "now". */
.spans {
  position: absolute;
  left: 0;
  right: 0;
  top: 24px;
  height: 7px;
}

/* Every hour (every day in the week) from the start to the refill, the first and last at the ends. */
.hours {
  display: flex;
  justify-content: space-between;
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--text-subtle);
  white-space: nowrap;
}
</style>
