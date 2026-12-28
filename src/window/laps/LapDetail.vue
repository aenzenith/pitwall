<script setup lang="ts">
import { computed, ref, watch } from "vue";

import AgentMark from "../../components/AgentMark.vue";
import Icon from "../../components/Icon.vue";
import Collapse from "../../components/Collapse.vue";
import Rich from "../../components/Rich.vue";
import Spinner from "../../components/Spinner.vue";
import { agentName } from "../../lib/agents";
import { agentKey, homePath } from "../../lib/format";
import { language, t } from "../../lib/i18n";
import {
  countdown,
  dayOffTag,
  hasAgent,
  KIND_LABELS,
  lapAgent,
  onEvent,
  phaseText,
  reasonText,
  refusalText,
  resultLabel,
  runLength,
  runMoment,
  scheduled,
  shareText,
  whenText,
  type LapRun,
  type LapView,
} from "../../lib/laps";
import { dayName } from "../../lib/day";
import { useNativeMenu } from "../../lib/nativeMenu";
import { isMac } from "../../lib/platform";
import { partOf } from "../../lib/agentParts";
import { modelLabel, timeParams } from "../../lib/start";
import { api, snapshot } from "../../lib/store";
import LapMark from "./LapMark.vue";

/**
 * The selected job (TN1 with DG3's head): its name, its agent and model and where it runs, the
 * countdown ring; Şimdi çalıştır (Durdur while it runs), Düzenle and ⋯ (Bu seferi atla, Duraklat
 * or Sürdür, İşi sil). Under it what the job is (only what is set), then its kept runs, newest
 * first: a row opens its result, the run that goes its terminal. The first line of what the agent said in each run that went well
 * is read when the job is shown, and held here only.
 */
const props = defineProps<{ lap: LapView; now: number; elsewhere: boolean }>();
const emit = defineEmits<{ edit: []; remove: []; openRun: [run: string] }>();

const agent = computed(() => lapAgent(props.lap));
const withAgent = computed(() => hasAgent(props.lap.kind));

/** `Codex · gpt-6.1-terra`, `Claude · Opus`; the agent alone on its own choice of model. */
const model = computed(() => {
  const start = props.lap.start;
  const model = partOf(agent.value).kept(start).model;
  return model ? modelLabel(agent.value, model) : null;
});

const place = computed(() => props.lap.project ?? homePath(props.lap.folder));

/* ---------- the ring ---------- */


/** The moment before the next one: the last run's, else when the job was made. */
const from = computed(() => {
  const next = props.lap.nextAt;
  const before = props.lap.last.map((mark) => mark.due).filter((due) => next === null || due < next);
  return before.length ? Math.max(...before) : props.lap.createdAt;
});

const ring = computed<{ big: string; small: string; arc: number }>(() => {
  const lap = props.lap;
  if (lap.running) {
    return { big: countdown(props.now - lap.running.startedAt).replace(/^00:/, ""), small: phaseText(lap.running, lap), arc: 1 };
  }
  if (!scheduled(lap) || lap.nextAt === null) {
    // Held for its script: the agent that added it, unless the user has changed it since.
    const small = lap.review
      ? lap.by
        ? t(agentKey("laps.paused.review", lap.by))
        : t("laps.paused.reviewChanged")
      : lap.paused === "failures"
        ? t("laps.paused.failures", { count: Math.max(lap.streak, lap.pauseAfter ?? 0) })
        : lap.paused === "user"
          ? t("laps.paused.user")
          : !lap.on
            ? t("laps.off")
            : lap.when.kind === "refill" && lap.noReading
              ? t("laps.reason.noReading")
              : onEvent(lap)
                ? t("laps.event.waiting")
                : "";
    return { big: "—", small, arc: 0 };
  }
  const left = lap.nextAt - props.now;
  const span = lap.nextAt - from.value;
  const arc = span > 0 ? Math.min(1, Math.max(0, left / span)) : 0;
  const params = timeParams(lap.nextAt, language.value);
  const today = new Date(lap.nextAt).toDateString() === new Date(props.now).toDateString();
  const small = today ? t("laps.ring.at", params) : t("laps.ring.atDay", { ...params, day: new Date(lap.nextAt).toLocaleDateString(language.value, { weekday: "short" }) });
  return { big: countdown(left), small, arc };
});

/* ---------- İş: what the job is, only what is set ---------- */

/** The script as the gate's line names it: a saved command's line, or the first line written. */
const scriptName = computed(() => {
  const script = props.lap.script;
  if (!script) return "";
  if (script.kind === "text") return script.text.split("\n")[0].trim();
  const project = snapshot.value?.projects.find((p) => p.path === props.lap.place.path);
  const command = project?.commands.find((c) => c.id === script.id);
  return command?.command ?? command?.name ?? script.id;
});

/** A held job's script whole, each line as a run's output shows it (`$ npm test`): what Sürdür lets run. */
const heldScript = computed(() => {
  const script = props.lap.script;
  if (!props.lap.review || !script) return "";
  const text = script.kind === "text" ? script.text : scriptName.value;
  return text
    .split("\n")
    .map((line) => `$ ${line}`)
    .join("\n");
});

/** When it runs, with its days off; an event with the project it is waited for in. */
const whenLine = computed(() => {
  const when = props.lap.when;
  const text = whenText(when, agent.value);
  if (when.kind !== "event") return [text, dayOffTag(props.lap, dayName(props.now))].filter(Boolean).join(" · ");
  if (when.event === "meeting") return text;
  const from = when.project ? (snapshot.value?.projects.find((p) => p.path === when.project)?.name ?? t("laps.event.goneProject")) : t("laps.event.anyProject");
  return `${text} · ${from}`;
});

type Fact = { label: string; text: string; script?: boolean; wrap?: boolean };

const facts = computed<Fact[]>(() => {
  const lap = props.lap;
  const list: Fact[] = [
    { label: t("laps.fact.kind"), text: t(KIND_LABELS[lap.kind]) },
    { label: t("laps.fact.where"), text: place.value },
    { label: t("laps.fact.when"), text: whenLine.value, wrap: true },
  ];
  if (lap.when.kind === "event") {
    const { gapMin, perDay } = lap.when;
    const gap = t("laps.event.gap", { gap: t(gapMin === 1440 ? "laps.event.gap.1440" : gapMin === 60 ? "laps.event.gap.60" : "laps.event.gap.10") });
    const most = t("laps.event.perDay", { count: perDay === null ? t("laps.event.perDay.none") : t("laps.event.perDay.most", { count: perDay }) });
    list.push({ label: t("laps.event.brake"), text: `${gap} ${most}`, wrap: true });
  }
  const gates: string[] = [];
  if (lap.kind === "scriptAgent" && lap.gate.script === "onFailure") gates.push(t("laps.gate.sum.onFailure"));
  if (lap.kind === "scriptAgent" && lap.gate.script === "onOutput") gates.push(t("laps.gate.sum.onOutput"));
  if (lap.gate.git) gates.push(t("laps.gate.sum.git"));
  if (lap.gate.sameSilent) gates.push(t("laps.gate.sum.same"));
  if (gates.length) list.push({ label: t("laps.fact.gate"), text: gates.join(" · "), script: true, wrap: true });
  const time: string[] = [];
  if (lap.timeoutMin !== null) time.push(t("laps.time.sum.timeout", { minutes: lap.timeoutMin }));
  if (lap.awake) time.push(t(isMac ? "laps.time.sum.awake" : "laps.time.sum.awake.other"));
  if (time.length) list.push({ label: t("laps.fact.time"), text: time.join(" · "), wrap: true });
  if (withAgent.value && lap.fuel) {
    const key = lap.fuel.then === "wait" ? "laps.fuel.sum.wait" : "laps.fuel.sum.skip";
    list.push({ label: t("laps.fact.fuel"), text: t(agentKey(key, agent.value), { share: shareText(lap.fuel.over) }), wrap: true });
  }
  return list;
});

/* ---------- Son koşular ---------- */

const runs = ref<LapRun[]>([]);
/** The first line of what the agent last said, by run: read when the job is shown. */
const summaries = ref<Record<string, string>>({});
const asked = new Set<string>();

/** What moves the list: another job, a run that started, ended, was added or was read. */
const runsKey = computed(() => `${props.lap.id}\u0000${props.lap.last.map((mark) => `${mark.id}:${mark.result ?? ""}`).join()}\u0000${props.lap.running?.run ?? ""}\u0000${props.lap.unread}`);

let asking = 0;
watch(
  runsKey,
  async (_key, before) => {
    const id = props.lap.id;
    if (!before || before.split("\u0000")[0] !== id) {
      runs.value = [];
      summaries.value = {};
      asked.clear();
    }
    const ask = ++asking;
    const kept = await api.lapRuns(id).catch(() => null);
    if (ask !== asking || !kept) return;
    runs.value = kept;
    // What the agent said in each run that went well, the ones not read yet.
    const wanted = kept.filter((run) => run.result === "ok" && run.session && run.agent && !asked.has(run.id)).map((run) => run.id);
    if (!wanted.length) return;
    for (const run of wanted) asked.add(run);
    const read = await api.lapSummaries(wanted).catch(() => null);
    if (ask !== asking || !read) return;
    summaries.value = { ...summaries.value, ...read };
  },
  { immediate: true },
);

type RunRow = { run: LapRun; when: string; length: string; text: string };

const rows = computed<RunRow[]>(() =>
  runs.value.map((run) => {
    const end = run.endedAt ?? props.now;
    // A run skipped before it started took no time.
    const ran = run.result !== "skipped" || end - run.startedAt >= 1000;
    let text = "";
    if (run.result === null) text = props.lap.running?.run === run.id ? phaseText(props.lap.running, props.lap) : t("laps.phase.running");
    else text = summaries.value[run.id] ?? reasonText(run, props.lap.gate.script, undefined, props.lap.when) ?? (run.event ? t(`laps.event.${run.event.kind}.past`) : resultLabel(run.result));
    return { run, when: runMoment(run.due), length: ran ? runLength(end - run.startedAt) : "", text };
  }),
);

/** The rest stands behind "Tümünü göster", shut again with another job. */
const FIRST = 5;
const allRuns = ref(false);
const runParts = computed(() => [rows.value.slice(0, FIRST), rows.value.slice(FIRST)]);

/* ---------- the buttons ---------- */

const busy = ref<"run" | "stop" | null>(null);
const error = ref("");

// Another job: what the last one's buttons said goes with it.
watch(
  () => props.lap.id,
  () => {
    error.value = "";
    busy.value = null;
    allRuns.value = false;
  },
);

async function act(kind: "run" | "stop", call: () => Promise<unknown>): Promise<void> {
  if (busy.value) return;
  busy.value = kind;
  error.value = "";
  try {
    await call();
  } catch (reason) {
    error.value = refusalText(reason);
  } finally {
    busy.value = null;
  }
}

function runNow(): void {
  void act("run", () => api.lapRunNow(props.lap.id));
}

function stop(): void {
  void act("stop", () => api.lapStop(props.lap.id));
}

const menu = useNativeMenu();

/** ⋯: Bu seferi atla, Duraklat or Sürdür (Aç for one that is off), then İşi sil, which asks. */
function more(event: MouseEvent): void {
  const box = (event.currentTarget as HTMLElement).getBoundingClientRect();
  const lap = props.lap;
  const id = lap.id;
  const fail = (reason: unknown): void => void (error.value = refusalText(reason));
  void menu.popup({ clientX: box.left, clientY: box.bottom + 4 }, [
    ...(onEvent(lap) ? [] : [{ text: t("laps.skipNext"), enabled: scheduled(lap) && lap.nextAt !== null && !props.elsewhere, action: () => void api.lapSkipNext(id).catch(fail) }]),
    lap.paused !== null
      ? { text: t("laps.resume"), action: () => void api.lapPause(id, false).catch(fail) }
      : !lap.on
        ? { text: t("laps.switchOn"), action: () => void api.lapSwitch(id, true).catch(fail) }
        : { text: t("laps.pause"), action: () => void api.lapPause(id, true).catch(fail) },
    "separator",
    { text: t("laps.delete"), action: () => emit("remove") },
  ]);
}

// The tower's right-click menu (LapsView) picks the job first, then acts through these: the head's
// buttons show their spinner, and what was refused is said under them.
defineExpose({ runNow, stop, fail: (reason: unknown) => void (error.value = refusalText(reason)) });
</script>

<template>
  <section class="detail" data-h="sheet" data-bend="right" data-cut="14 4 14 4" data-delay=".12" :aria-label="lap.name">
    <div class="detail-scroll" data-hclip>
    <div class="head">
      <div class="head-text">
        <h2 class="name">{{ lap.name }}</h2>
        <span class="meta">
          <template v-if="withAgent">
            <span class="meta-agent"><AgentMark :agent="agent" :size="11" />{{ agentName(agent) }}<template v-if="model"> · {{ model }}</template></span>
            <span class="faint">·</span>
          </template>
          <span class="meta-place" :title="lap.folder">{{ place }}</span>
        </span>
        <div class="buttons">
          <button data-h="btn" data-tone="bad" v-if="lap.running" type="button" class="control small stop" :disabled="elsewhere || busy !== null" :aria-busy="busy === 'stop'" @click="stop">
            <span :class="['label-row', { hidden: busy === 'stop' }]"><Icon name="stop" :size="11" />{{ t("common.stop") }}</span>
            <Spinner v-if="busy === 'stop'" class="over" :size="12" />
          </button>
          <button v-else type="button" :class="['control', 'small', withAgent ? 'agent' : 'primary']" data-h="btn" data-primary :data-tone="withAgent ? agent : 'lap'" :disabled="elsewhere || busy !== null" :aria-busy="busy === 'run'" @click="runNow">
            <span :class="['label-row', { hidden: busy === 'run' }]"><Icon name="play" :size="11" />{{ t("laps.runNow") }}</span>
            <Spinner v-if="busy === 'run'" class="over" :size="12" />
          </button>
          <button data-h="btn" type="button" class="control small" @click="emit('edit')"><Icon name="pencil" :size="12" />{{ t("common.edit") }}</button>
          <button data-h="btn" type="button" class="icon-button boxed" data-quiet aria-haspopup="menu" :aria-label="t('laps.more')" :title="t('laps.more')" @click="more">
            <Icon name="more" :size="14" />
          </button>
        </div>
        <p v-if="error" class="error" role="alert">{{ error }}</p>
      </div>
      <div :class="['ring', { live: lap.running }]" role="img" :aria-label="`${ring.big} · ${ring.small}`">
        <i class="dial" data-h="dial" :data-tone="lap.review ? 'warn' : 'lap'" :data-v="(ring.arc * 100).toFixed(1)" data-refill="0" aria-hidden="true"></i>
        <div class="ring-text">
          <span :class="['ring-big', { long: ring.big.length > 5 }]">{{ ring.big }}</span>
          <span class="ring-small">{{ ring.small }}</span>
        </div>
      </div>
    </div>

    <!-- Held for its script: the lines Sürdür lets run, beside the ring that says so. -->
    <pre v-if="heldScript" class="held-script selectable" :aria-label="t('laps.edit.script')">{{ heldScript }}</pre>

    <div class="rule" data-h="rule" data-fade="right"></div>

    <div class="facts">
      <span class="section-label part">{{ t("laps.fact.title") }}</span>
      <div v-for="fact in facts" :key="fact.label" :class="['fact', { tall: fact.wrap }]">
        <span class="fact-label">{{ fact.label }}</span>
        <span :class="['fact-text', { wrap: fact.wrap }]">
          <Rich v-if="fact.script" :text="fact.text">
            <template #script><code class="mono">{{ scriptName }}</code></template>
          </Rich>
          <template v-else>{{ fact.text }}</template>
        </span>
      </div>
    </div>

    <div class="rule" data-h="rule" data-fade="right"></div>

    <div class="runs" data-h="list">
      <span class="section-label part">{{ t("laps.runs.title") }}</span>
      <p v-if="!rows.length" class="hint">{{ t("laps.runs.none") }}</p>
      <!-- Another job's list stands as it is; only a press opens or shuts the rest. -->
      <Collapse v-for="(part, at) in runParts" :key="`${lap.id}:${at}`" :show="at === 0 || allRuns">
        <div class="run-part">
          <button
            v-for="row in part"
            :key="row.run.id"
            type="button"
            class="run"
            data-h="row"
            :disabled="row.run.result === null && lap.running?.run !== row.run.id"
            :aria-label="row.run.unread ? `${row.when} · ${row.text} · ${t('laps.runs.unread')}` : `${row.when} · ${row.text}`"
            @click="emit('openRun', row.run.id)"
          >
            <LapMark :result="row.run.result" />
            <span class="run-when">{{ row.when }}</span>
            <span class="run-length">{{ row.length }}</span>
            <span class="run-text" :title="row.text">{{ row.text }}</span>
            <span v-if="row.run.unread" class="run-unread" :title="t('laps.runs.unread')" aria-hidden="true"></span>
            <!-- The run that goes opens on its terminal. -->
            <span class="run-go"><span class="run-see">{{ t(row.run.result === null ? "laps.runs.terminal" : "laps.runs.see") }}</span><Icon name="chevron" :size="12" /></span>
          </button>
        </div>
      </Collapse>
      <button v-if="runParts[1].length" type="button" class="control small run-all" data-h="btn" data-ghostbtn :aria-expanded="allRuns" @click="allRuns = !allRuns">
        <Icon :class="['run-chev', { open: allRuns }]" name="chevron" :size="11" />{{ t(allRuns ? "laps.runs.fewer" : "laps.runs.all") }} <span class="run-count">{{ rows.length }}</span>
      </button>
    </div>
    </div>
  </section>
</template>

<style scoped src="./laps.css"></style>

<style scoped>
.detail {
  width: 440px;
  flex-shrink: 0;
  min-width: 0;
  min-height: 0;
  display: flex;
  flex-direction: column;
}

.detail-scroll {
  flex: 1 1 auto;
  min-height: 0;
  display: flex;
  flex-direction: column;
  gap: 12px;
  padding: 16px 22px 18px;
  overflow-y: auto;
  scrollbar-width: none;
}

@media (max-width: 1400px) {
  .detail {
    width: 372px;
  }
}

/* The smallest windows: the jobs' names beside it need the room more. */
@media (max-width: 1040px) {
  .detail {
    width: 328px;
  }
}

.head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 18px;
}

.head-text {
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 9px;
}

.name {
  margin: 0;
  font-size: 16px;
  font-weight: 600;
  color: var(--text-strong);
  overflow-wrap: anywhere;
}

.meta {
  display: flex;
  align-items: center;
  gap: 7px;
  min-width: 0;
  font-size: 12px;
  color: var(--text-muted);
}

.meta-agent {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  white-space: nowrap;
}

.meta-place {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.faint {
  color: var(--text-faint);
}

.buttons {
  display: flex;
  align-items: center;
  gap: 6px;
  padding-top: 4px;
}

.label-row {
  display: inline-flex;
  align-items: center;
  gap: 7px;
}

.held-script {
  flex-shrink: 0;
  max-height: 180px;
  margin: 0;
  overflow: auto;
  padding: 9px 11px;
  border-radius: 6px;
  background: var(--fill);
  color: var(--strong);
  font-family: var(--font-mono);
  font-size: 12px;
  line-height: 1.65;
  white-space: pre;
}

.ring {
  position: relative;
  flex-shrink: 0;
  width: 136px;
  height: 136px;
}

.dial {
  position: absolute;
  inset: 0;
  pointer-events: none;
}

.ring-text {
  position: absolute;
  left: 0;
  right: 0;
  top: 46px;
  display: flex;
  flex-direction: column;
  align-items: center;
  text-align: center;
}

.ring-big {
  font: 500 19px/22px var(--font-mono);
  letter-spacing: -0.02em;
  font-variant-numeric: tabular-nums;
  color: var(--text-strong);
}

/* Hours and seconds (`03:27:59`), or days: smaller, so that it stays clear of the ring. */
.ring-big.long {
  font-size: 15px;
  letter-spacing: -0.05em;
}

.ring-small {
  max-width: 104px;
  margin-top: 4px;
  font-size: 11px;
  line-height: 13px;
  color: var(--text-faint);
}

.ring.live .ring-small {
  color: var(--lap-text);
}

.rule {
  flex-shrink: 0;
  margin: 4px 0 2px;
}

.part {
  display: block;
  padding: 2px 0 6px;
}

.facts {
  display: flex;
  flex-direction: column;
}

.fact {
  display: flex;
  align-items: center;
  gap: 12px;
  min-height: 27px;
  font-size: 12.5px;
}

/* Words on more than one line: the label beside the first. */
.fact.tall {
  align-items: baseline;
  padding: 5px 0;
  line-height: 1.45;
}

.fact-label {
  width: 92px;
  flex-shrink: 0;
  color: var(--text-faint);
}

.fact-text {
  min-width: 0;
  color: var(--text);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.fact-text.wrap {
  white-space: normal;
}

.fact-text code {
  font-size: 11.5px;
}

/* The rows stand a little out of the column, room their light takes; the box that eases keeps it. */
.runs {
  display: flex;
  flex-direction: column;
  margin: 0 -8px;
}

.runs > .part,
.runs > .hint {
  padding-left: 8px;
  padding-right: 8px;
}

.run-part {
  display: flex;
  flex-direction: column;
  padding: 0 8px;
}

.run-all {
  align-self: flex-start;
  margin: 6px 0 0 8px;
}

.run-chev {
  transition: transform 0.15s;
}

.run-chev.open {
  transform: rotate(90deg);
}

.run-count {
  font-family: var(--font-mono);
  color: var(--text-faint);
}

.run {
  display: flex;
  align-items: center;
  gap: 10px;
  min-height: 34px;
  margin: 0 -8px;
  padding: 0 8px 0 10px;
  border: 0;
  background: transparent;
  text-align: left;
}

.run:disabled {
  cursor: default;
}

.run-when {
  width: 84px;
  flex-shrink: 0;
  font-size: 12.5px;
  color: var(--text);
}

.run-length {
  width: 80px;
  flex-shrink: 0;
  font-family: var(--font-mono);
  font-size: 11.5px;
  color: var(--text-faint);
}

.run-text {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 12px;
  color: var(--text-faint);
}

/* A result not opened yet, right after its words: the laps' orange. */
.run-unread {
  flex-shrink: 0;
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: var(--claude);
}

.run-go {
  flex-shrink: 0;
  margin-left: auto;
  display: inline-flex;
  align-items: center;
  gap: 4px;
  font-size: 11.5px;
  color: var(--claude-idle);
}

.run-see {
  display: none;
}

.run:hover:not(:disabled) .run-go,
.run:focus-visible .run-go {
  color: var(--text-soft);
}

.run:hover:not(:disabled) .run-see,
.run:focus-visible .run-see {
  display: inline;
}

.run:disabled .run-go {
  visibility: hidden;
}
</style>
