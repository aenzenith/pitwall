<script setup lang="ts">
// A project's Kod section (core/hosts.rs, lib/checkpoint): its branch's pull request and reviews, the
// reviews asked of the user, and its newest CI run with its jobs as sectors. In a project's
// details it is short, without the log: the red step, "Claude'a ver" and "Ayrıntı", which opens
// the run's call. On the checkpoint's page (`full`) every job shows, and the red one's log is read
// as it opens (`hosts_log`), kept by this section alone and let go with it.
import { computed } from "vue";

import AgentMark from "../../components/AgentMark.vue";
import Collapse from "../../components/Collapse.vue";
import Icon from "../../components/Icon.vue";
import SectorBar from "../../components/SectorBar.vue";
import Spinner from "../../components/Spinner.vue";
import { HOST_NAMES, codeOf, failedStep, giveLabel, giveRun, giveRunMenu, reviewLine, runCall, runGiving, runLine, runRefusal, runTitle, span, useRunLog } from "../../lib/checkpoint";
import { ago } from "../../lib/format";
import { t } from "../../lib/i18n";
import { projectAgent } from "../../lib/start";
import { api, now, snapshot } from "../../lib/store";

const props = defineProps<{ path: string; full?: boolean }>();

const code = computed(() => codeOf(props.path));
const run = computed(() => code.value?.run ?? null);
const red = computed(() => failedStep(run.value));
const agent = computed(() => projectAgent(snapshot.value?.projects.find((p) => p.path === props.path)));
const hostIn = computed(() => (code.value ? t(`checkpoint.openHost.${code.value.host}`) : ""));
const tone = computed(() => (run.value?.state === "failed" || run.value?.state === "nostart" ? "bad" : run.value?.state === "ok" ? "run" : "idle"));

const runText = computed(() => (run.value ? runLine(run.value, now.value) : ""));

/** The red step's log, read for the full section. */
const { log, logState } = useRunLog(
  () => props.path,
  () => !!props.full,
);

const giving = computed(() => runGiving.value.get(props.path) ?? null);
const refusal = computed(() => runRefusal(props.path));
function give(): void {
  void giveRun(props.path);
}
function giveMore(): void {
  void giveRunMenu(props.path);
}
function openHost(): void {
  void api.hostsOpen(props.path, code.value?.pr ? "pr" : "run");
}
</script>

<template>
  <section v-if="code" class="block code">
    <div class="commands-head">
      <div class="section-label">
        <span>{{ t("checkpoint.section") }} · <span lang="en">{{ HOST_NAMES[code.host] }}</span></span>
      </div>
      <button v-if="code.pr || run" type="button" class="k-btn k-add" data-h="btn" data-ghostbtn data-cut="3" @click="openHost"><Icon name="arrow-up-right" :size="11" /> {{ hostIn }}</button>
    </div>

    <p v-if="code.problem" class="problem">{{ t(`checkpoint.problem.${code.problem}`) }}</p>

    <!-- Reviews asked of the user. -->
    <div v-for="ask in code.asks" :key="ask.id" class="ask" data-h="row" data-tick="0" data-state="wait" data-agent="warn">
      <Icon class="eye" name="eye" :size="14" />
      <span class="ask-text">
        <span class="ask-title"><span class="num">#{{ ask.id }}</span> {{ ask.title }}</span>
        <span class="sub">{{ t("checkpoint.ask.line", { who: ask.author }) }} · {{ ago(ask.at, now) }}</span>
      </span>
      <button type="button" class="k-btn" data-h="btn" data-cut="4" data-primary data-tone="warn" @click="api.hostsOpen(path, 'ask', ask.id)"><Icon name="arrow-up-right" :size="11" /> {{ t("checkpoint.ask.review") }}</button>
    </div>

    <!-- The branch's pull request. -->
    <div v-if="code.pr" class="pr">
      <Icon class="prg" name="pull-request" :size="14" />
      <span class="pr-text">
        <span class="pr-title"><span class="num">#{{ code.pr.id }}</span> {{ code.pr.title }}</span>
        <span class="sub">{{ code.pr.from }} → {{ code.pr.to }}</span>
        <span :class="['sub', 'reviews', { okw: code.pr.approvals > 0 && !code.pr.changes }]">{{ reviewLine(code) }}</span>
      </span>
    </div>

    <!-- The newest run. -->
    <div v-if="run" class="run">
      <span class="run-title"><span class="state-dot" data-h="dot" data-ring :data-tone="tone"></span>{{ runTitle(run) }}</span>
      <span class="sub run-sub">{{ runText }}</span>
      <div class="run-sb"><SectorBar :steps="run.steps" size="lg" labels /></div>
      <p v-if="run.state === 'nostart'" class="nostart">{{ t(`checkpoint.nostart.${code.host}`) }}</p>

      <template v-if="!full && red">
        <div class="step failed cfail">
          <span class="sg"><Icon name="close" :size="11" /></span>
          <span class="sn">{{ red.part ? `${red.name} › ${red.part}` : red.name }}</span>
          <span class="st">{{ red.took ? span(red.took) : "" }}</span>
        </div>
        <div class="acts cacts">
          <span class="bsplit">
            <button type="button" class="bbtn claude" data-h="btn" :data-tone="agent" data-cut="4" :disabled="!!giving" :aria-busy="giving === 'give'" @click="give"><Spinner v-if="giving === 'give'" :size="12" /><AgentMark v-else :agent="agent" :size="12" /><span>{{ giveLabel(agent) }}</span></button>
            <button type="button" class="bbtn claude square" data-h="btn" :data-tone="agent" data-cut="4" :aria-label="t('checkpoint.give.more')" :title="t('checkpoint.give.more')" :disabled="!!giving" :aria-busy="giving === 'more'" @click="giveMore"><Spinner v-if="giving === 'more'" :size="11" /><Icon v-else name="chevron-down" :size="11" /></button>
          </span>
          <button type="button" class="k-btn" data-h="btn" data-ghostbtn data-cut="3" @click="runCall = path">{{ t("checkpoint.details") }}</button>
        </div>
        <Collapse :show="!!refusal">
          <p class="refusal crefusal" role="alert">{{ refusal }}</p>
        </Collapse>
      </template>

      <div v-if="full" class="steps">
        <div v-for="(step, i) in run.steps" :key="i" :class="['step', step.state]">
          <span class="sg">
            <Spinner v-if="step.state === 'running'" :size="10" />
            <Icon v-else-if="step.state === 'failed'" name="close" :size="11" />
            <Icon v-else-if="step.state === 'ok'" name="check" :size="11" />
            <span v-else class="ring"></span>
          </span>
          <span class="sn">{{ step.part ? `${step.name} › ${step.part}` : step.name }}</span>
          <span class="st">{{ step.took ? span(step.took) : step.state === "running" ? t("checkpoint.running") : "" }}</span>
          <template v-if="step.state === 'failed' && step === red">
            <div v-if="logState === 'reading'" class="tail-note"><Spinner :size="10" /> {{ t("checkpoint.log.reading") }}</div>
            <div v-else-if="logState === 'failed'" class="tail-note">{{ t("checkpoint.log.failed") }}</div>
            <template v-else-if="log">
              <div v-if="log.tests.length" class="tests">
                <span class="tests-h">{{ t("checkpoint.tests") }}</span>
                <span v-for="test in log.tests" :key="test" class="test">{{ test }}</span>
              </div>
              <pre v-if="log.lines.length" class="tail">{{ log.lines.join("\n") }}</pre>
            </template>
            <div class="acts">
              <span class="bsplit">
                <button type="button" class="bbtn claude" data-h="btn" :data-tone="agent" data-cut="4" :disabled="!!giving" :aria-busy="giving === 'give'" @click="give"><Spinner v-if="giving === 'give'" :size="12" /><AgentMark v-else :agent="agent" :size="12" /><span>{{ giveLabel(agent) }}</span></button>
                <button type="button" class="bbtn claude square" data-h="btn" :data-tone="agent" data-cut="4" :aria-label="t('checkpoint.give.more')" :title="t('checkpoint.give.more')" :disabled="!!giving" :aria-busy="giving === 'more'" @click="giveMore"><Spinner v-if="giving === 'more'" :size="11" /><Icon v-else name="chevron-down" :size="11" /></button>
              </span>
              <button type="button" class="k-btn" data-h="btn" data-ghostbtn data-cut="3" @click="api.hostsOpen(path, 'run')"><Icon name="arrow-up-right" :size="11" /> {{ t("checkpoint.fullLog") }}</button>
            </div>
            <Collapse :show="!!refusal" class="srefusal">
              <p class="refusal" role="alert">{{ refusal }}</p>
            </Collapse>
          </template>
        </div>
      </div>
      <div v-if="full && run.state === 'nostart'" class="acts nacts">
        <button type="button" class="k-btn" data-h="btn" data-ghostbtn data-cut="3" @click="api.hostsOpen(path, 'run')"><Icon name="arrow-up-right" :size="11" /> {{ hostIn }}</button>
      </div>
    </div>
    <p v-else-if="!code.pr && !code.asks.length && !code.problem" class="none">{{ t("checkpoint.noRun", { branch: code.branch }) }}</p>
  </section>
</template>

<style scoped src="./detail.css"></style>
<style scoped src="../board/reset.css"></style>
<style scoped>
.state-dot {
  width: 8px;
  height: 8px;
  margin: 0 0.5px;
}
.num {
  font-family: var(--font-mono);
  color: var(--text-subtle);
  margin-right: 2px;
}
.sub {
  font-family: var(--font-mono);
  font-size: 12px;
  color: var(--text-subtle);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.problem,
.none {
  margin: 2px 0 6px;
  font-size: 12px;
  line-height: 1.5;
  color: var(--text-subtle);
}
.problem {
  color: var(--warn-text);
}
.pr,
.ask {
  display: flex;
  align-items: flex-start;
  gap: 10px;
  min-width: 0;
}
.ask {
  padding: 8px 10px;
  margin: 0 -10px;
  align-items: center;
}
.prg,
.eye {
  margin-top: 2px;
  color: var(--text-muted);
  flex-shrink: 0;
}
.eye {
  color: var(--warn-text);
  margin-top: 0;
}
.pr-text,
.ask-text {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
  flex: 1;
}
.pr-title,
.ask-title {
  font-weight: 500;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.reviews.okw {
  color: var(--run-text);
}
.run {
  display: flex;
  flex-direction: column;
  gap: 2px;
  margin-top: 4px;
}
.run-title {
  display: flex;
  align-items: center;
  gap: 10px;
  font-weight: 500;
}
.run-sub {
  padding-left: 19px;
  white-space: normal;
}
.run-sb {
  padding: 10px 0 2px 19px;
}
.run-sb .sectors {
  width: 100%;
}
.nostart {
  margin: 8px 0 0 19px;
  padding: 8px 10px;
  font-size: 12px;
  line-height: 1.55;
  color: var(--text-soft);
  border-left: 2px dashed var(--bad-text);
  background: rgba(255, 90, 80, 0.04);
}
.steps {
  display: flex;
  flex-direction: column;
  margin-top: 8px;
  padding-left: 19px;
  gap: 2px;
}
.step {
  display: grid;
  grid-template-columns: 16px 1fr auto;
  align-items: center;
  column-gap: 8px;
  font-size: 12px;
  min-height: 22px;
  color: var(--text-soft);
}
.step .sg {
  display: inline-flex;
  color: var(--run-text);
}
.step.running .sg,
.step.pending .sg,
.step.skipped .sg {
  color: var(--text-muted);
}
.step .ring {
  width: 8px;
  height: 8px;
  border-radius: 50%;
  border: 1.5px solid currentColor;
  display: inline-block;
}
.step.failed,
.step.failed .sg {
  color: var(--bad-text);
}
.step .sn {
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.step .st {
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--text-subtle);
}
.tail-note {
  grid-column: 2 / 4;
  display: flex;
  align-items: center;
  gap: 6px;
  margin: 6px 0 4px;
  font-size: 12px;
  color: var(--text-subtle);
}
.tests {
  grid-column: 2 / 4;
  display: flex;
  flex-direction: column;
  gap: 2px;
  margin: 6px 0 2px;
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--bad-text);
}
.tests-h {
  font-family: var(--font);
  font-size: 10.5px;
  font-weight: 600;
  letter-spacing: 0.08em;
  text-transform: uppercase;
  color: var(--text-subtle);
}
.tail {
  grid-column: 2 / 4;
  max-height: 260px;
  overflow: auto;
  margin: 6px 0 4px;
  padding: 8px 10px;
  font-family: var(--font-mono);
  font-size: 11px;
  line-height: 1.55;
  color: var(--text-soft);
  background: rgba(255, 90, 80, 0.05);
  border-left: 2px solid var(--bad-text);
  white-space: pre-wrap;
  word-break: break-word;
  user-select: text;
}
.acts {
  grid-column: 2 / 4;
  display: flex;
  gap: 8px;
  align-items: center;
  margin: 2px 0 6px;
}
.nacts {
  margin: 8px 0 0 19px;
}
.bbtn {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 26px;
  padding: 0 10px 0 9px;
  font-size: 12px;
  white-space: nowrap;
}
.bbtn.claude {
  color: var(--claude-soft);
}
.bbtn[data-tone="codex"] {
  color: var(--codex-soft, var(--text-soft));
}
.bbtn[data-tone="antigravity"] {
  color: var(--antigravity-soft, var(--text-soft));
}
.bbtn.square {
  width: 24px;
  padding: 0;
  justify-content: center;
}
.bsplit {
  display: inline-flex;
  gap: 2px;
}
.cfail {
  margin: 8px 0 0 19px;
}
.cacts {
  margin: 8px 0 0 43px;
}
.refusal {
  margin: 0;
  padding-top: 8px;
  font-size: 12px;
  line-height: 1.5;
  color: var(--bad-text);
  user-select: text;
}
.crefusal {
  margin-left: 43px;
}
.srefusal {
  grid-column: 2 / 4;
}
</style>
