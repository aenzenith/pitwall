<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";

import Icon from "../components/Icon.vue";
import PitwallGlyph from "../components/PitwallGlyph.vue";
import Spinner from "../components/Spinner.vue";
import { agentsKey, shortcutLabel } from "../lib/format";
import { t, type Key } from "../lib/i18n";
import { agents } from "../lib/agents";
import { KIT } from "../lib/hud/kit";
import { dragRegion, isMac } from "../lib/platform";
import { api, snapshot } from "../lib/store";
import type { IntegrationId } from "../lib/integrations";
import type { ExtensionStatus } from "../lib/types";
import StepAgents from "./setup/StepAgents.vue";
import StepAlerts from "./setup/StepAlerts.vue";
import StepAssistant from "./setup/StepAssistant.vue";
import IntegrationDialog from "./setup/IntegrationDialog.vue";
import StepExtension from "./setup/StepExtension.vue";
import StepLook from "./setup/StepLook.vue";
import StepProjects from "./setup/StepProjects.vue";
import StepStartup from "./setup/StepStartup.vue";

/**
 * The first run: over the whole window, in the HUD kit's words, the night road (NightGround, the
 * window's own ground) running behind it. A welcome on the road first, from Settings too, then the
 * steps one at a time on a pane of the kit's, Back and Next at its foot and Finish on the last;
 * from step to step the pane turns as Settings turns its tabs. Next never waits for a step: each
 * can be left as it is. `fade`: it fades in (asked for again from Settings; the first run's is
 * there at once). `covered`: Settings stands over it. `done`: the steps are over, finished or put
 * off; `openPhone`: Settings at the phone's part is asked for (an integration's row opens its part
 * here, IntegrationDialog); `stage`: the welcome or the steps is up, for the road's camera (on the road at
 * the welcome, up at the horizon on a step).
 */
const props = defineProps<{ fade: boolean; covered: boolean }>();
const emit = defineEmits<{ done: []; openPhone: []; stage: [stage: "welcome" | "steps"] }>();

/** The integration whose part is up over the sixth step (its row was clicked), none while none is. */
const integrationShown = ref<IntegrationId | null>(null);

type Step = "projects" | "agents" | "extension" | "startup" | "alerts" | "assistant" | "look";

const steps = computed<Array<{ id: Step; title: Key; hint: Key }>>(() => [
  { id: "projects", title: "setup.step.projects", hint: "setup.step.projectsHint" },
  // Every agent in one step, in the same words however many are on (the user's word, 3 Nov).
  { id: "agents", title: "setup.step.agents", hint: "setup.step.agentsHint" },
  { id: "extension", title: "setup.step.extension", hint: "setup.step.extensionHint" },
  { id: "startup", title: "setup.step.startup", hint: "setup.step.startupHint" },
  // The pitwall command is macOS's alone so far: elsewhere its line says nothing of it.
  { id: "alerts", title: "setup.step.alerts", hint: isMac ? "setup.step.alertsHint" : "setup.step.alertsHintNoCli" },
  // Delta, which can be turned on here, and the integrations, set up later in Settings (the user's
  // pick, 15 Dec: a step of its own before the last).
  { id: "assistant", title: "setup.step.assistant", hint: "setup.step.assistantHint" },
  // How Pitwall is drawn, Kalite or Performans (the user's pick, 6 Dec: a step of its own, the last).
  { id: "look", title: "setup.step.look", hint: "setup.step.lookHint" },
]);
const order = computed(() => steps.value.map((item) => item.id));

/* ---------- Pitwall for VS Code ---------- */

/** Whether the chosen editor has the extension: its step's, and its sector's colour. Read again
 * when the editor changes and when the window comes back (after installing it there). */
const extension = ref<ExtensionStatus | null>(null);
const checking = ref(false);
const checkFailed = ref(false);
/** Readings asked for so far: an answer to an older one is dropped. */
let checks = 0;

const editor = computed(() => snapshot.value?.settings.editor ?? "vscode");

async function checkExtension(): Promise<void> {
  const mine = ++checks;
  checking.value = true;
  try {
    const status = await api.extensionStatus(editor.value);
    if (mine !== checks) return;
    extension.value = status;
    checkFailed.value = !status;
  } catch {
    if (mine !== checks) return;
    extension.value = null;
    checkFailed.value = true;
  } finally {
    if (mine === checks) checking.value = false;
  }
}

watch(editor, () => void checkExtension(), { immediate: true });
window.addEventListener("focus", checkExtension);
onBeforeUnmount(() => window.removeEventListener("focus", checkExtension));

/* ---------- the pages ---------- */

/** A step is done when its condition holds. The last four have none: they are always done, so
 * they show green whether anything in them was touched or not. */
const done = computed<Record<Step, boolean>>(() => ({
  projects: !!snapshot.value?.projects.length,
  // Every agent that is on has this Pitwall's hook. Installed counts: Codex's approval is given in
  // Codex, not here. The radios are the user's choice and hold nothing back.
  agents: agents.value.every((info) => !info.on || !info.caps.hook || (info.hook !== "missing" && !info.hookOutdated)),
  extension: !!extension.value?.version,
  startup: true,
  alerts: true,
  assistant: true,
  look: true,
}));

const page = ref<"welcome" | Step>("welcome");
/** The page the pane shows: the one gone to, from the moment the pane stands edge on (KIT.fold,
 * as Settings turns its tabs). */
const shown = ref<"welcome" | Step>("welcome");
const sheet = ref<HTMLElement | null>(null);
let turning = false;

function turnTo(): void {
  if (turning || shown.value === page.value) return;
  const el = sheet.value;
  const swap = (): void => {
    shown.value = page.value;
  };
  // The welcome and the step's pane are two things: no turn between them, only from step to step.
  if (!el || !KIT.started || KIT.still || shown.value === "welcome" || page.value === "welcome") {
    swap();
    return;
  }
  turning = true;
  let swapped = false;
  const put = (): void => {
    if (!swapped) {
      swapped = true;
      swap();
    }
  };
  KIT.fold(el, put, {
    done: () => {
      put();
      turning = false;
      turnTo();
    },
  });
}

watch(page, () => {
  emit("stage", page.value === "welcome" ? "welcome" : "steps");
  turnTo();
});

const at = computed(() => (shown.value === "welcome" ? -1 : order.value.indexOf(shown.value)));
const current = computed(() => steps.value[at.value] ?? null);
const last = computed(() => at.value === order.value.length - 1);

// The agents' step seen is the user told of each agent found and turned on by it: the found
// notice doesn't come as well.
watch(page, (shown) => {
  if (shown !== "agents") return;
  for (const info of agents.value) if (info.undecided) void api.agentTold(info.id).catch(() => undefined);
});

function hint(item: (typeof steps.value)[number]): string {
  return t(item.hint, { keys: shortcutLabel(snapshot.value?.settings.shortcutKeys ?? "") });
}

const heading = ref<HTMLElement | null>(null);

/**
 * To another page. On a step the keyboard goes to its heading (whose page it is now), since what
 * it was on may be gone; on the welcome it is nowhere, and Return starts all the same.
 */
function go(to: "welcome" | Step): void {
  page.value = to;
  if (to !== "welcome") void nextTick(() => heading.value?.focus({ preventScroll: true }));
}

/** The step gone to, while the pane may still show the one before it turning. */
const goingAt = computed(() => (page.value === "welcome" ? -1 : order.value.indexOf(page.value)));

function back(): void {
  go(goingAt.value > 0 ? order.value[goingAt.value - 1] : "welcome");
}

function next(): void {
  if (page.value === "welcome") go(order.value[0]);
  else if (goingAt.value === order.value.length - 1) void leave("finish");
  else go(order.value[goingAt.value + 1]);
}

/* ---------- the keyboard ---------- */

/** What takes these keys itself: a field, a list to pick from, a switch. */
const TAKES_KEYS = "input, textarea, select, [contenteditable]:not([contenteditable='false'])";

/**
 * ←/→ move between pages and Return goes on, unless the key belongs to what has the keyboard
 * (Return on a button presses it; arrows in a field move its caret). Escape puts the run off, as
 * Later does. A dialog over the window (Settings) keeps its keys.
 */
function onKey(event: KeyboardEvent): void {
  if (event.defaultPrevented || props.covered || leaving.value || event.metaKey || event.ctrlKey || event.altKey) return;
  const target = event.target instanceof Element ? event.target : null;
  if (target?.closest("dialog") || document.querySelector("dialog[open]")) return;
  if (event.key === "Escape") {
    event.preventDefault();
    void leave("later");
    return;
  }
  if (target?.closest(TAKES_KEYS)) return;
  if (event.key === "ArrowRight" && !event.shiftKey && !last.value) {
    event.preventDefault();
    next();
  } else if (event.key === "ArrowLeft" && !event.shiftKey && page.value !== "welcome") {
    event.preventDefault();
    back();
  } else if (event.key === "Enter" && !target?.closest("button, a, [role='button'], [role='switch'], label")) {
    event.preventDefault();
    next();
  }
}

onMounted(() => window.addEventListener("keydown", onKey));
onBeforeUnmount(() => window.removeEventListener("keydown", onKey));

/* ---------- leaving ---------- */

/** Which button is ending the run, while the core is told. */
const leaving = ref<"later" | "finish" | null>(null);

/** "Later" and "Finish" both end the first run: the steps don't come up by themselves again. */
async function leave(by: "later" | "finish"): Promise<void> {
  if (leaving.value) return;
  leaving.value = by;
  try {
    await api.setOnboarded();
  } catch {
    // A core that doesn't take it keeps nobody here: the steps come up again at the next start.
  }
  leaving.value = null;
  emit("done");
}
</script>

<template>
  <section :class="['setup', { fade, steps: shown !== 'welcome' }]" data-hroot="window" data-z="70" role="dialog" aria-modal="true" :aria-label="t('setup.title')">
    <!-- The top edge drags the window, as a title bar would; the traffic lights sit in it. -->
    <div class="bar" :data-tauri-drag-region="dragRegion"></div>

    <!-- The welcome, on the road: the glyph, two lines rising, what Pitwall is in one, and the two
         ways on. The road's words keep out from under them (`data-road-clear`, window/night/NightGround). -->
    <div v-if="shown === 'welcome'" class="welcome">
      <PitwallGlyph class="glyph" :size="72" data-road-clear />
      <h1 class="title" data-road-clear>
        <span v-for="(line, index) in t('setup.welcome.title').split('\n')" :key="index" class="line">
          <span :style="{ animationDelay: `${0.25 + index * 0.11}s` }">{{ line }}</span>
        </span>
      </h1>
      <p class="lead" data-road-clear>{{ t(agentsKey("setup.welcome.lead")) }}</p>
      <div class="ways" data-road-clear>
        <button type="button" data-h="btn" data-primary data-go class="way" :disabled="!!leaving" @click="go(order[0])">
          {{ t("setup.start") }}
          <Icon name="arrow-right" :size="14" />
        </button>
        <button type="button" data-h="btn" class="way" :disabled="!!leaving" :aria-busy="leaving === 'later'" @click="leave('later')">
          <span :class="{ hidden: leaving === 'later' }">{{ t("setup.later") }}</span>
          <Spinner v-if="leaving === 'later'" class="over" :size="12" />
        </button>
      </div>
    </div>

    <!-- A step: a pane of the kit's, the road gone up to the horizon behind it. -->
    <div v-else ref="sheet" class="card" data-h="pane" data-cut="10 10 10 10">
      <div class="top">
        <span class="count">{{ t("setup.stepOf", { n: at + 1, total: steps.length }) }}</span>
        <!-- Each step's sector, a meter of the kit's: the open one white, a done one green. -->
        <span class="sectors" aria-hidden="true">
          <span
            v-for="(item, index) in steps"
            :key="item.id"
            class="sector"
            data-h="bar"
            :data-v="index === at || done[item.id] ? 100 : 0"
            :data-tone="index === at ? 'white' : done[item.id] ? 'run' : 'off'"
          ></span>
        </span>
      </div>
      <div v-if="current" class="intro">
        <h2 :id="`setup-title-${current.id}`" ref="heading" tabindex="-1">{{ t(current.title) }}</h2>
        <p>{{ hint(current) }}</p>
      </div>
      <div class="stage">
        <StepProjects v-show="shown === 'projects'" id="setup-pane-projects" role="group" aria-labelledby="setup-title-projects" @added="go(order[1])" />
        <StepAgents v-show="shown === 'agents'" id="setup-pane-agents" role="group" aria-labelledby="setup-title-agents" :shown="shown === 'agents'" />
        <StepExtension v-show="shown === 'extension'" id="setup-pane-extension" role="group" aria-labelledby="setup-title-extension" :editor="editor" :status="extension" :checking="checking" :failed="checkFailed" @recheck="checkExtension" />
        <StepStartup v-show="shown === 'startup'" id="setup-pane-startup" role="group" aria-labelledby="setup-title-startup" />
        <StepAlerts v-show="shown === 'alerts'" id="setup-pane-alerts" role="group" aria-labelledby="setup-title-alerts" :shown="shown === 'alerts'" :covered="covered" @open-phone="emit('openPhone')" />
        <StepAssistant v-show="shown === 'assistant'" id="setup-pane-assistant" role="group" aria-labelledby="setup-title-assistant" @open-integration="integrationShown = $event" @to-agents="go('agents')" />
        <StepLook v-show="shown === 'look'" id="setup-pane-look" role="group" aria-labelledby="setup-title-look" />
      </div>
      <div class="foot">
        <button type="button" data-h="btn" data-quiet class="later" :disabled="!!leaving" :aria-busy="leaving === 'later'" @click="leave('later')">
          <span :class="{ hidden: leaving === 'later' }">{{ t("setup.later") }}</span>
          <Spinner v-if="leaving === 'later'" class="over" :size="11" />
        </button>
        <span class="moves">
          <button type="button" data-h="btn" class="move" :disabled="!!leaving" @click="back">
            <Icon name="back" :size="13" />
            {{ t("setup.back") }}
          </button>
          <button type="button" data-h="btn" data-next :data-primary="last || (current && done[current.id]) ? '' : undefined" :data-tone="!last && current && done[current.id] ? 'run' : undefined" class="move" :disabled="!!leaving" :aria-busy="leaving === 'finish'" @click="next">
            <span class="faces">
              <span :class="['face', { hidden: last }]">{{ t("setup.next") }} <Icon name="arrow-right" :size="13" /></span>
              <span :class="['face', 'finish', { hidden: !last || leaving === 'finish' }]">{{ t("setup.finish") }} <Icon name="check" :size="13" /></span>
            </span>
            <Spinner v-if="leaving === 'finish'" class="over" :size="12" />
          </button>
        </span>
      </div>
    </div>
    <!-- A row of the sixth step: that integration's part alone, over the step. -->
    <IntegrationDialog v-if="integrationShown" :id="integrationShown" @close="integrationShown = null" />
  </section>
</template>

<style scoped>
/* Over the whole window, sidebar and all (WindowApp hides them while it is up): no ground of its
   own, the night road (window/night/NightGround) under it and the kit's glass on it. */
.setup {
  position: absolute;
  inset: 0;
  z-index: 44;
  display: flex;
  align-items: center;
  justify-content: center;
  overflow: clip;
  color: var(--ink);
  -webkit-user-select: none;
  user-select: none;
}

.setup.fade {
  animation: setup-in 0.4s ease both;
}

@keyframes setup-in {
  from {
    opacity: 0;
  }
}

.bar {
  position: absolute;
  top: 0;
  left: 0;
  right: 0;
  height: 40px;
}

/* ---------- shared words ---------- */

.glyph {
  flex-shrink: 0;
  color: var(--soft);
  animation: setup-fade 0.9s ease-out both 0.1s;
}

.title {
  margin: 0;
  font-size: clamp(44px, 6vw, 62px);
  font-weight: 600;
  line-height: 0.98;
  letter-spacing: -0.045em;
  color: var(--strong);
}

.title .line {
  display: block;
  overflow: hidden;
  padding-bottom: 0.08em;
}

.title .line > span {
  display: block;
  animation: setup-rise 1.1s cubic-bezier(0.16, 1, 0.3, 1) both;
}

.lead {
  max-width: 520px;
  margin: 0;
  font-size: 16px;
  line-height: 1.55;
  color: var(--soft);
  text-wrap: balance;
  animation: setup-fade 0.9s ease-out both 0.45s;
}

/* The step's number, as the HUD writes a part's name: small capitals in the mono face. */
.count {
  font-family: var(--mono, var(--font-mono));
  font-size: 10.5px;
  font-weight: 500;
  letter-spacing: 0.14em;
  text-transform: uppercase;
  color: var(--faint);
  white-space: nowrap;
}

:lang(zh) .count,
:lang(ja) .count {
  letter-spacing: 0;
}

.intro {
  flex-shrink: 0;
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.intro h2 {
  margin: 0;
  font-size: 20px;
  font-weight: 600;
  letter-spacing: -0.01em;
  color: var(--strong);
}

.intro h2:focus {
  outline: none;
}

.intro p {
  margin: 0;
  font-size: 13px;
  line-height: 1.5;
  color: var(--muted);
}

/* Start and Later side by side, as wide as each other: the kit's buttons, a size up. */
.ways {
  display: inline-grid;
  grid-auto-flow: column;
  grid-auto-columns: 1fr;
  gap: 12px;
  animation: setup-fade 0.9s ease-out both 0.55s;
}

.way {
  position: relative;
  height: 38px;
  padding: 0 22px;
  gap: 9px;
  font-size: 14px;
}

.way[data-primary] {
  font-weight: 600;
}

/* Get started: the welcome's one way on, white and solid (the user's word, 2 Dec) over the kit's
   plate, cut as the plate is (its top-left and bottom-right corners, 5 px along each side; the plate
   stands half a pixel inside the button's height), so the plate's light still shows around it. */
.way[data-go] {
  background: #eceef1;
  color: #0b0c0f;
  clip-path: polygon(5px 0.5px, 100% 0.5px, 100% calc(100% - 5.5px), calc(100% - 5px) calc(100% - 0.5px), 0 calc(100% - 0.5px), 0 5.5px);
}

.way[data-go]:hover {
  background: #ffffff;
}

.way[data-go]:active {
  background: #d9dce1;
}

/* The open step. Its panes ask how wide it is (setup/setup.css). */
.stage {
  flex: 1 1 auto;
  min-height: 0;
  display: flex;
  container: setup-step / inline-size;
}

.stage :deep(.pane) {
  padding: 16px 0 18px;
}

.foot {
  flex-shrink: 0;
  height: 56px;
  display: flex;
  align-items: center;
  gap: 8px;
  border-top: 1px solid var(--line);
}

.moves {
  margin-left: auto;
  display: inline-flex;
  gap: 10px;
}

.move {
  position: relative;
  height: 30px;
  padding: 0 14px;
  gap: 7px;
  font-size: 13px;
}

.faces {
  display: inline-grid;
}

.face {
  grid-area: 1 / 1;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 7px;
}

.face.finish {
  font-weight: 600;
}

.later {
  position: relative;
  width: auto;
  height: 28px;
  padding: 0 10px;
  font-size: 13px;
  color: var(--muted);
}

.hidden {
  visibility: hidden;
}

.over {
  position: absolute;
  inset: 0;
  margin: auto;
}

@keyframes setup-rise {
  from {
    transform: translateY(105%);
  }
}

@keyframes setup-fade {
  from {
    opacity: 0;
    transform: translateY(14px);
  }
}

/* ---------- the welcome, on the road ---------- */

/* The words over the road: a soft dark under them, so its lines never cross a letter. */
.welcome::before {
  content: "";
  position: absolute;
  z-index: -1;
  left: 50%;
  top: 12vh;
  width: min(900px, 90vw);
  height: 62vh;
  transform: translateX(-50%);
  background: radial-gradient(closest-side, rgba(4, 6, 10, 0.78), rgba(4, 6, 10, 0.5) 55%, transparent);
  pointer-events: none;
}

.welcome {
  position: absolute;
  inset: 0;
  isolation: isolate;
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 22px;
  padding: max(64px, 14vh) 32px 32px;
  text-align: center;
}

.welcome .ways {
  margin-top: 6px;
}

/* ---------- a step, on the kit's pane ---------- */

.card {
  position: relative;
  width: min(740px, calc(100% - 64px));
  height: min(624px, calc(100% - 88px));
  margin-top: 12px;
  display: flex;
  flex-direction: column;
  gap: 12px;
  padding: 20px 28px 0;
}

.top {
  flex-shrink: 0;
  display: flex;
  align-items: center;
  gap: 18px;
}

.sectors {
  flex: 1 1 auto;
  display: grid;
  grid-auto-flow: column;
  grid-auto-columns: 1fr;
  gap: 6px;
}

.sector {
  height: 4px;
}

.card .foot {
  margin: 0 -14px 0 -18px;
  padding: 0 14px 0 18px;
}

/* The browser's own ground and edge off the kit's elements (as setup/setup.css and Settings do). */
@layer hud-reset {
  button[data-h] {
    border: 0;
    border-radius: 0;
    background-color: transparent;
    box-shadow: none;
  }
}

/* Reduced motion: nothing rises or fades in. */
@media (prefers-reduced-motion: reduce) {
  .setup.fade,
  .glyph,
  .title .line > span,
  .lead,
  .ways {
    animation: none;
  }
}
</style>

<style>
/* The light theme's dusk: the words that stand on the road itself (not on a sheet) take the road's
   own pale ink, as the Overview's lane names do, over a dusky shade. */
:root[data-theme="light"] .setup .welcome {
  --strong: var(--road-strong);
  --ink: var(--road-ink);
  --soft: var(--road-ink);
  --muted: var(--road-faint);
  --faint: var(--road-faint);
}

:root[data-theme="light"] .setup .welcome::before {
  background: radial-gradient(closest-side, rgba(28, 32, 44, 0.34), rgba(28, 32, 44, 0.18) 55%, transparent);
}

:root[data-theme="light"] .setup .welcome .way:not([data-go]) {
  color: var(--road-strong);
}
</style>
