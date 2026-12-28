<script setup lang="ts">
// A run's call (Kontrol noktası): its details, floating over the page as the Overview's call does. A
// run's gate on the road clicked, a run row of a lane's panel or a project's "Ayrıntı" opens it.
// It holds the pull request, the run's length against the last green one, its jobs as sectors and
// the red step with its log's last lines, read as it opens and as another step turns red under it
// (`hosts_log`), and let go as it closes. A run that is gone meanwhile closes it.
// Esc, ⌘W or a click outside closes it, but the second click of a double click: the first opened it.
import { computed, onBeforeUnmount, onMounted, ref, shallowRef, watch } from "vue";

import AgentMark from "../../components/AgentMark.vue";
import Collapse from "../../components/Collapse.vue";
import Icon from "../../components/Icon.vue";
import SectorBar from "../../components/SectorBar.vue";
import Spinner from "../../components/Spinner.vue";
import { useBackdropClose } from "../../lib/dialog";
import { openUnfocused, useReturnFocus } from "../../lib/dialogFocus";
import { codeOf, failedStep, giveLabel, giveRun, giveRunMenu, openOnCheckpoint, reviewLine, runGiving, runLine, runRefusal, runTitle, span, useRunLog } from "../../lib/checkpoint";
import { KIT } from "../../lib/hud/kit";
import { t } from "../../lib/i18n";
import { closeChord } from "../../lib/platform";
import { projectAgent } from "../../lib/start";
import { api, now, snapshot } from "../../lib/store";
import type { CodeView } from "../../lib/types";

const props = defineProps<{ path: string }>();
const emit = defineEmits<{ close: [] }>();

useReturnFocus();

const dialog = ref<HTMLDialogElement | null>(null);
/** The project as last read with a run: one whose run is gone (another branch, no longer read) stays
 * drawn while the call fades out. */
const code = shallowRef<CodeView | null>(null);
watch(
  () => codeOf(props.path),
  (read) => {
    if (read?.run) code.value = read;
    else dismiss();
  },
  { immediate: true },
);
const run = computed(() => code.value?.run ?? null);
const red = computed(() => failedStep(run.value));
const project = computed(() => snapshot.value?.projects.find((p) => p.path === props.path) ?? null);
const agent = computed(() => projectAgent(project.value));
const title = computed(() => (run.value ? runTitle(run.value) : ""));
const tone = computed(() => (run.value?.state === "failed" || run.value?.state === "nostart" ? "bad" : run.value?.state === "ok" ? "ok" : "idle"));

/* ---------- its place ---------- */

const WIDTH = 620;
const TOP = 84;
const EDGE = 16;
const at = ref({ left: 0, top: TOP, width: WIDTH });

/** Over the page, centred (right of the sidebar, under the window's top), as the Overview's call. */
function locate(): void {
  const box = document.querySelector(".page")?.getBoundingClientRect() ?? { left: 0, top: 0, width: window.innerWidth };
  const width = Math.min(WIDTH, window.innerWidth - 2 * EDGE);
  const left = Math.min(Math.max(box.left + box.width / 2 - width / 2, EDGE), window.innerWidth - EDGE - width);
  at.value = { left: Math.round(left), top: Math.round(box.top + TOP), width };
}
const placeStyle = computed(() => ({ left: `${at.value.left}px`, top: `${at.value.top}px`, width: `${at.value.width}px`, "--call-top": `${at.value.top}px` }));

/* ---------- its coming and going ---------- */

const LEAVE_MS = 200;
const leaving = ref(false);
let leaveTimer: number | undefined;

function dismiss(): void {
  const el = dialog.value;
  if (!el?.open || leaving.value) return;
  if (matchMedia("(prefers-reduced-motion: reduce)").matches) return el.close();
  leaving.value = true;
  if (KIT.gl) KIT.fade(el, 0, LEAVE_MS / 1000);
  leaveTimer = window.setTimeout(() => el.close(), LEAVE_MS);
}

const backdrop = useBackdropClose(dialog, dismiss);
/** A click outside, unless it is a double click's second, whose first opened the call. */
function onOutside(event: MouseEvent): void {
  if (event.detail < 2) backdrop.click(event);
}

function onCancel(event: Event): void {
  event.preventDefault();
  dismiss();
}

function onKey(event: KeyboardEvent): void {
  if (!closeChord(event)) return;
  event.preventDefault();
  if (!event.repeat) dismiss();
}

/* ---------- the red step's log: kept by the call alone ---------- */

const { log, logState } = useRunLog(() => props.path);

onMounted(() => {
  window.addEventListener("resize", locate);
  locate();
  openUnfocused(dialog.value);
  if (!code.value) dialog.value?.close();
});

onBeforeUnmount(() => {
  window.removeEventListener("resize", locate);
  window.clearTimeout(leaveTimer);
});

/* ---------- what it does ---------- */

const giving = computed(() => runGiving.value.get(props.path) ?? null);
const refusal = computed(() => runRefusal(props.path));
function give(): void {
  void giveRun(props.path).then((went) => went && dismiss());
}
function giveMore(): void {
  void giveRunMenu(props.path);
}
function openHost(): void {
  void api.hostsOpen(props.path, "run");
}
</script>

<template>
  <dialog
    ref="dialog"
    data-hroot="dialog"
    data-h="pane"
    data-cut="10 10 10 10"
    :class="['call-float', { leaving }]"
    :style="placeStyle"
    :aria-label="title"
    @close="emit('close')"
    @cancel="onCancel"
    @keydown="onKey"
    @pointerdown="backdrop.down"
    @click="onOutside"
  >
    <template v-if="code && run">
      <div class="fhd">
        <span :class="['fg', tone]">
          <Spinner v-if="run.state === 'running'" :size="10" />
          <Icon v-else-if="tone === 'bad'" name="close" :size="11" />
          <Icon v-else-if="run.state === 'ok'" name="check" :size="11" />
          <svg v-else width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.6" stroke-linecap="round"><path d="M6 12h12" /></svg>
        </span>
        <span class="fnm">{{ title }}</span>
        <span v-if="project" class="fpj">{{ project.name }}</span>
        <span class="sp"></span>
        <button type="button" class="ib" data-h="btn" data-quiet :aria-label="t('common.close')" :title="t('common.close')" @click="dismiss">
          <Icon name="close" :size="13" />
        </button>
      </div>
      <div class="fbody">
        <div v-if="code.pr" class="prl">
          <Icon name="pull-request" :size="13" class="prg" />
          <span>
            <b>#{{ code.pr.id }} {{ code.pr.title }}</b>
            <small>{{ code.pr.from }} → {{ code.pr.to }} · {{ reviewLine(code) }}</small>
          </span>
        </div>
        <p class="when">{{ runLine(run, now) }}</p>
        <SectorBar class="sb" :steps="run.steps" size="lg" labels />

        <template v-if="red">
          <div class="said-h">{{ t("checkpoint.redStep") }}</div>
          <div class="step">
            <b>{{ red.part ? `${red.name} › ${red.part}` : red.name }}</b>
            <span>{{ red.took ? span(red.took) : "" }}</span>
          </div>
          <div v-if="logState === 'reading'" class="note"><Spinner :size="10" /> {{ t("checkpoint.log.reading") }}</div>
          <div v-else-if="logState === 'failed'" class="note">{{ t("checkpoint.log.failed") }}</div>
          <template v-else-if="log">
            <div v-if="log.tests.length" class="tests">
              <span class="tests-h">{{ t("checkpoint.tests") }}</span>
              <span v-for="test in log.tests" :key="test">{{ test }}</span>
            </div>
            <pre v-if="log.lines.length" class="tail">{{ log.lines.join("\n") }}</pre>
          </template>
        </template>
        <p v-else-if="run.state === 'nostart'" class="hint">{{ t(`checkpoint.nostart.${code.host}`) }}</p>

        <div class="facts">
          <span v-if="red" class="split">
            <button type="button" :class="['mb', agent === 'codex' ? 'cx' : 'cl']" data-h="btn" :data-tone="agent" :disabled="!!giving" :aria-busy="giving === 'give'" @click="give"><Spinner v-if="giving === 'give'" :size="11" /><AgentMark v-else :agent="agent" :size="11" />{{ giveLabel(agent) }}</button>
            <button type="button" :class="['mb', 'sq', agent === 'codex' ? 'cx' : 'cl']" data-h="btn" :data-tone="agent" :aria-label="t('checkpoint.give.more')" :title="t('checkpoint.give.more')" :disabled="!!giving" :aria-busy="giving === 'more'" @click="giveMore"><Spinner v-if="giving === 'more'" :size="10" /><Icon v-else name="chevron-down" :size="10" /></button>
          </span>
          <button type="button" class="mb" data-h="btn" @click="openHost"><Icon name="arrow-up-right" :size="11" />{{ red ? t("checkpoint.fullLog") : t(`checkpoint.openHost.${code.host}`) }}</button>
          <button type="button" class="mb" data-h="btn" @click="openOnCheckpoint(path)"><Icon name="pull-request" :size="11" />{{ t("checkpoint.openPage") }}</button>
        </div>
        <Collapse :show="!!refusal">
          <p class="refusal" role="alert">{{ refusal }}</p>
        </Collapse>
      </div>
    </template>
  </dialog>
</template>

<style scoped>
.call-float {
  --fl-bg: rgba(9, 11, 14, 0.94);
  --fl-line: #2f343d;
  --fl-shadow: 0 30px 80px rgba(0, 0, 0, 0.7);
  --fl-head: #101216;
  --fl-head-line: #23262d;
  --fl-ink: #e6e8eb;
  --fl-project: #80868f;
  --fl-label: #7f8794;
  --fl-ib: #9aa0aa;
  --fl-ib-hover: #262a33;
  --fl-ib-hover-ink: #fff;
  --fl-blur: blur(24px) saturate(1.2);
  position: fixed;
  inset: auto;
  margin: 0;
  padding: 0;
  max-width: none;
  max-height: calc(100vh - var(--call-top, 84px) - 24px);
  display: flex;
  flex-direction: column;
  overflow: hidden;
  isolation: isolate;
  border: 1px solid var(--fl-line);
  border-radius: 12px;
  background: var(--fl-bg);
  box-shadow: var(--fl-shadow);
  color: var(--fl-ink);
  font-family: var(--font);
  animation:
    call-fade 0.25s ease backwards,
    call-rise 0.35s cubic-bezier(0.2, 0.9, 0.2, 1) backwards;
}

.call-float::before {
  content: "";
  position: absolute;
  inset: 0;
  z-index: -1;
  border-radius: inherit;
  -webkit-backdrop-filter: var(--fl-blur);
  backdrop-filter: var(--fl-blur);
  pointer-events: none;
}

.call-float.leaving {
  pointer-events: none;
  animation:
    call-fade-out 0.18s ease forwards,
    call-sink 0.2s ease forwards;
}

.call-float::backdrop {
  background: transparent;
}

:root[data-theme="light"] .call-float {
  --fl-bg: rgba(255, 255, 255, 0.84);
  --fl-line: var(--line-dialog);
  --fl-shadow: 0 24px 64px rgba(15, 17, 20, 0.18), inset 0 1px 0 rgba(255, 255, 255, 0.7);
  --fl-head: rgba(246, 247, 249, 0.82);
  --fl-head-line: var(--line);
  --fl-ink: var(--text);
  --fl-project: var(--text-faint);
  --fl-label: var(--text-subtle);
  --fl-ib: var(--text-muted);
  --fl-ib-hover: var(--bg-icon-hover);
  --fl-ib-hover-ink: var(--text-strong);
  --fl-blur: blur(28px) saturate(1.4);
}

@keyframes call-fade {
  from {
    opacity: 0;
  }
}

@keyframes call-rise {
  from {
    transform: translateY(-8px) scale(0.985);
  }
}

@keyframes call-fade-out {
  to {
    opacity: 0;
  }
}

@keyframes call-sink {
  to {
    transform: translateY(-4px) scale(0.99);
  }
}

@media (prefers-reduced-motion: reduce) {
  .call-float,
  .call-float.leaving {
    animation: none;
  }
}

:root.h-gl .call-float,
:root.h-gl .call-float.leaving {
  border-color: transparent;
  border-radius: 0;
  background: transparent;
  box-shadow: none;
  animation: none;
}

:root.h-gl .call-float::before {
  -webkit-backdrop-filter: none;
  backdrop-filter: none;
}

:root.h-gl .call-float .fhd {
  background: transparent;
}

:root.h-gl .call-float .mb,
:root.h-gl .call-float .mb:hover:not(:disabled),
:root.h-gl .call-float .ib:hover:not(:disabled) {
  border-color: transparent;
  background: transparent;
}

.fhd {
  height: 36px;
  flex-shrink: 0;
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 0 8px 0 14px;
  border-bottom: 1px solid var(--fl-head-line);
  background: var(--fl-head);
  font-size: 12.5px;
}

.fg {
  width: 12px;
  flex-shrink: 0;
  display: inline-flex;
  justify-content: center;
  color: var(--fl-ib);
}

.fg.ok {
  color: var(--run-text);
}

.fg.bad {
  color: var(--bad-text);
}

.fnm {
  min-width: 0;
  max-width: 360px;
  font-weight: 500;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.fpj {
  min-width: 0;
  font-family: var(--font-mono);
  font-size: 11.5px;
  color: var(--fl-project);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.sp {
  flex: 1 1 auto;
}

.ib {
  width: 24px;
  height: 24px;
  flex-shrink: 0;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  padding: 0;
  border: 0;
  border-radius: 6px;
  background: transparent;
  color: var(--fl-ib);
  cursor: pointer;
}

.ib:hover:not(:disabled) {
  background: var(--fl-ib-hover);
  color: var(--fl-ib-hover-ink);
}

.fbody {
  min-height: 0;
  display: flex;
  flex-direction: column;
  padding: 14px 18px 16px;
  font-size: 12.5px;
  line-height: 1.6;
  overflow: auto;
}

.prl {
  display: flex;
  gap: 10px;
  align-items: flex-start;
  color: var(--fl-ib);
}

.prg {
  margin-top: 4px;
  flex-shrink: 0;
}

.prl span {
  display: flex;
  flex-direction: column;
  min-width: 0;
}

.prl b {
  font-weight: 500;
  color: var(--fl-ink);
  font-size: 13px;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.prl small {
  font-family: var(--font-mono);
  font-size: 11.5px;
  color: var(--fl-project);
}

.when {
  margin: 8px 0 0;
  font-family: var(--font-mono);
  font-size: 11.5px;
  color: var(--fl-label);
}

.sb {
  width: 100%;
  margin-top: 12px;
}

.said-h {
  margin-top: 16px;
  font-size: 10.5px;
  font-weight: 600;
  letter-spacing: 0.1em;
  text-transform: uppercase;
  color: var(--fl-label);
}

.step {
  display: flex;
  justify-content: space-between;
  gap: 12px;
  margin-top: 6px;
  color: var(--bad-text);
}

.step b {
  font-weight: 500;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.step span {
  font-family: var(--font-mono);
  font-size: 11.5px;
  color: var(--fl-label);
}

.note {
  display: flex;
  align-items: center;
  gap: 6px;
  margin-top: 8px;
  font-size: 12px;
  color: var(--fl-label);
}

.tests {
  display: flex;
  flex-direction: column;
  margin-top: 8px;
  font-family: var(--font-mono);
  font-size: 11.5px;
  color: var(--bad-text);
}

.tests-h {
  font-family: var(--font);
  font-size: 10.5px;
  font-weight: 600;
  letter-spacing: 0.08em;
  text-transform: uppercase;
  color: var(--fl-label);
}

.tail {
  max-height: 300px;
  overflow: auto;
  margin: 8px 0 0;
  padding: 9px 11px;
  font-family: var(--font-mono);
  font-size: 11.5px;
  line-height: 1.6;
  color: var(--fl-ink);
  background: rgba(255, 90, 80, 0.06);
  border-left: 2px solid var(--bad-text);
  white-space: pre-wrap;
  word-break: break-word;
  user-select: text;
}

.hint {
  margin: 10px 0 0;
  font-size: 12px;
  line-height: 1.5;
  color: var(--fl-label);
}

.facts {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 6px;
  margin-top: 14px;
}

.refusal {
  margin: 0;
  padding-top: 8px;
  font-size: 12px;
  line-height: 1.5;
  color: var(--bad-text);
  user-select: text;
}

.split {
  display: inline-flex;
  gap: 2px;
}

.mb {
  height: 24px;
  flex-shrink: 0;
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding: 0 9px;
  border: 1px solid rgba(255, 255, 255, 0.1);
  border-radius: 6px;
  background: rgba(255, 255, 255, 0.05);
  color: #d7dae0;
  font: inherit;
  font-size: 12px;
  white-space: nowrap;
  cursor: pointer;
}

.mb:hover:not(:disabled) {
  background: rgba(255, 255, 255, 0.1);
  color: #fff;
}

.mb.cl {
  border-color: rgba(240, 136, 62, 0.35);
  background: rgba(240, 136, 62, 0.13);
  color: var(--claude-text);
}

.mb.cx {
  color: var(--codex-text);
}

.mb.sq {
  width: 24px;
  padding: 0;
  justify-content: center;
}

.mb:disabled {
  opacity: 0.5;
  cursor: default;
}

:root[data-theme="light"] .mb {
  border-color: var(--line-strong);
  background: rgba(255, 255, 255, 0.8);
  color: var(--text-soft);
}

:root[data-theme="light"] .mb.cl {
  color: var(--claude-text);
}

:root[data-theme="light"] .mb.cx {
  color: var(--codex-text);
}

:root.h-gl .call-float .mb.cl {
  color: var(--claude-text);
}

:root.h-gl .call-float .mb.cx {
  color: var(--codex-text);
}
</style>
