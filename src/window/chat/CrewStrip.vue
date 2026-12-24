<script setup lang="ts">
import { computed, onBeforeUnmount, reactive, ref, watch } from "vue";

import Collapse from "../../components/Collapse.vue";
import HoverTip from "../../components/HoverTip.vue";
import Icon from "../../components/Icon.vue";
import Spinner from "../../components/Spinner.vue";
import type { TaskEntry } from "../../lib/chat/store";
import { clock, doing, taskTag, taskTitle, titleMono } from "../../lib/chat/tasks";
import { useHoverTip } from "../../lib/hoverTip";
import { t } from "../../lib/i18n";

/**
 * The strip over the to-do list (the user's word, 9 Dec): the tasks at work. One task has its row,
 * what it is and what it is at (Y4, the user's pick of 8 Dec); from the second on, one line as tall
 * as that row whatever the count (the user's word, 9 Dec: ten agents left no room): the count, a pip
 * per task in the order they started, and on the right the task that took the latest step, held a
 * few seconds. A pip lights as its task takes a step and a faint light passes over the running ones
 * (H1 + H3); a new one grows in at the end, one that ends goes green and shrinks out, one that failed
 * stays red while the others run. A pip clicked opens the card's Görevler on its task, the line
 * elsewhere on the task it names. It comes and goes easing its height, the room under it with it,
 * at once while `still` (a view coming up).
 */
const props = defineProps<{ tasks: TaskEntry[]; path: string; now: number; still?: boolean }>();
const emit = defineEmits<{ pick: [key: string] }>();

/** How long a task that ended stays, with its end. */
const LINGER = 3000;
/** How long the line's right names one task before the next step's may take its place. */
const HOLD = 3000;
/** A pip's light after a step. */
const FLASH = 90;
/** Below this width the line keeps the count and the pips: a pip's name shows over it. */
const NARROW = 460;
/** The counts whose words the count's room is as wide as (each language's plural forms; two digits). */
const SIZES = [1, 2, 5, 88];

/** The tasks that just ended, until their moment is over. */
const leaving = reactive(new Map<string, ReturnType<typeof setTimeout>>());
/** The tasks that failed while others ran: red on the line until none runs, then their moment. */
const failed = reactive(new Set<string>());

function linger(key: string): void {
  leaving.set(
    key,
    setTimeout(() => leaving.delete(key), LINGER),
  );
}

watch(
  () => props.tasks.filter((task) => task.state === "running").map((task) => task.key),
  (now, was) => {
    for (const key of was ?? []) {
      if (now.includes(key) || leaving.has(key) || failed.has(key)) continue;
      const task = props.tasks.find((each) => each.key === key);
      if (!task || task.history) continue;
      if (task.state === "failed" && now.length) failed.add(key);
      else linger(key);
    }
    for (const key of now) {
      const timer = leaving.get(key);
      if (timer !== undefined) {
        clearTimeout(timer);
        leaving.delete(key);
      }
      failed.delete(key);
    }
    if (!now.length) {
      for (const key of [...failed]) {
        failed.delete(key);
        linger(key);
      }
    }
  },
);

/** In the order they started (each task's key is made from one count, in the order things came). */
const rows = computed(() => props.tasks.filter((task) => task.state === "running" || leaving.has(task.key) || failed.has(task.key)));
const single = computed(() => rows.value.length === 1);
const running = computed(() => rows.value.some((task) => task.state === "running"));
const failures = computed(() => rows.value.filter((task) => task.state === "failed").length);

/* ---------- steps ---------- */

/** What each task had done when last looked at (its count of calls, its latest call), when it last
 * took a step and the pips lit now: in memory only. */
const marks = new Map<string, string>();
const stepped = reactive(new Map<string, number>());
const lit = reactive(new Set<string>());
const timers = new Set<ReturnType<typeof setTimeout>>();

watch(
  () =>
    rows.value.map((task) => {
      const last = task.steps[task.steps.length - 1];
      return [task.key, `${task.tools ?? 0}|${last?.key ?? ""}|${last?.state ?? ""}`];
    }),
  (list) => {
    const seen = new Set<string>();
    for (const [key, mark] of list) {
      seen.add(key);
      const was = marks.get(key);
      marks.set(key, mark);
      if (was === undefined || was === mark) continue;
      stepped.set(key, Date.now());
      lit.add(key);
      const timer = setTimeout(() => {
        lit.delete(key);
        timers.delete(timer);
      }, FLASH);
      timers.add(timer);
    }
    for (const key of [...marks.keys()]) {
      if (seen.has(key)) continue;
      marks.delete(key);
      stepped.delete(key);
    }
  },
  { immediate: true },
);

/** The running task that took the latest step (else the latest to start). */
const latest = computed(() => {
  let best: TaskEntry | null = null;
  let at = -Infinity;
  for (const task of rows.value) {
    if (task.state !== "running") continue;
    const when = stepped.get(task.key) ?? task.started ?? 0;
    if (when >= at) {
      best = task;
      at = when;
    }
  }
  return best;
});

/** The task the line's right names: the latest one, but each held `HOLD` at least while it runs. */
const named = ref<string | null>(null);
let namedSince = 0;
function rename(): void {
  const next = latest.value;
  const current = rows.value.find((task) => task.key === named.value);
  if (!next) {
    if (!current) named.value = rows.value[rows.value.length - 1]?.key ?? null;
    return;
  }
  if (current && (next.key === current.key || (current.state === "running" && Date.now() - namedSince < HOLD))) return;
  named.value = next.key;
  namedSince = Date.now();
}
watch([latest, () => props.now, rows], rename, { immediate: true });

/** A pip under the pointer names its task at once. */
const hovered = ref<string | null>(null);
const shownKey = computed(() => (hovered.value && rows.value.some((task) => task.key === hovered.value) ? hovered.value : named.value));
const shown = computed(() => {
  const task = rows.value.find((each) => each.key === shownKey.value) ?? rows.value[0];
  return task ? describe(task) : null;
});

function describe(task: TaskEntry) {
  const now = doing(task, props.tasks, props.path);
  // Nothing to tell of what it is at (a shell, a Codex job): its name takes that room as well.
  return { task, title: taskTitle(task), tag: taskTag(task), mono: titleMono(task), doing: now, whole: task.state === "running" && !now };
}

function time(task: TaskEntry): string {
  if (!task.started) return "";
  return clock((task.state === "running" ? props.now : (task.ended ?? props.now)) - task.started);
}

function ended(task: TaskEntry): string {
  if (task.state === "failed") return t("chat.task.failed");
  if (task.state === "stopped") return t("chat.task.stopped");
  return t("chat.task.done");
}

/** "10 iş", its number in a room two digits wide so the words after it never move. */
function counted(count: number): [string, string] {
  const text = t("chat.task.count", { count });
  const at = text.indexOf(String(count));
  return at < 0 ? [text, ""] : [text.slice(0, at), text.slice(at + String(count).length)];
}

/* ---------- the pointer ---------- */

const box = ref<HTMLElement | null>(null);
const tip = useHoverTip<string>();
const tipShown = computed(() => {
  const at = tip.shown.value;
  const task = at && rows.value.find((each) => each.key === at.key);
  if (!at || !task) return null;
  const line = task.state === "running" ? (doing(task, props.tasks, props.path)?.verb ?? "") : ended(task);
  return { anchor: at.anchor, title: taskTitle(task), lines: [[taskTag(task), line, time(task)].filter(Boolean).join(" · ")] };
});

function enter(event: PointerEvent, key: string): void {
  hovered.value = key;
  // A narrow line has no room for the name: it shows over the pip.
  if ((box.value?.offsetWidth ?? Infinity) <= NARROW && event.currentTarget instanceof Element) tip.enter(event.currentTarget, key);
}

function leave(): void {
  hovered.value = null;
  tip.leave();
}

/** A pip clicked opens its task; the line elsewhere, the task it names. */
function pickAt(event: MouseEvent): void {
  tip.hide();
  const pip = event.target instanceof Element ? event.target.closest<HTMLElement>("[data-key]") : null;
  const key = pip?.dataset.key ?? shown.value?.task.key;
  if (key) emit("pick", key);
}

onBeforeUnmount(() => {
  for (const timer of leaving.values()) clearTimeout(timer);
  for (const timer of timers) clearTimeout(timer);
});
</script>

<template>
  <Collapse :show="rows.length > 0" :instant="still">
    <div class="room">
      <div ref="box" class="crew" data-h="pane" data-plain data-cut="6 6 6 6" role="group" :aria-label="t('chat.task.crew')">
        <!-- One task: its row, as before. -->
        <Transition name="swap" :css="!still">
          <button v-if="single && shown" key="row" type="button" data-h="row" :class="['crew-line', shown.task.state, { whole: shown.whole }]" @click="emit('pick', shown.task.key)">
            <span :class="['st', shown.task.state, shown.task.kind]">
              <Spinner v-if="shown.task.state === 'running'" :size="10" />
              <Icon v-else-if="shown.task.state === 'done'" name="check" :size="12" />
              <Icon v-else-if="shown.task.state === 'failed'" name="close" :size="12" />
              <Icon v-else name="stop" :size="10" />
            </span>
            <span class="who">
              <span :class="['name', { mono: shown.mono }]">{{ shown.title }}</span>
              <span v-if="shown.tag" class="tag">{{ shown.tag }}</span>
            </span>
            <span v-if="!shown.whole" class="doing">
              <template v-if="shown.task.state !== 'running'"
                ><span :class="['end', shown.task.state]">{{ ended(shown.task) }}</span></template
              >
              <template v-else-if="shown.doing"
                ><span class="verb">{{ shown.doing.verb }}</span><span v-if="shown.doing.arg" :class="['arg', { mono: shown.doing.mono }]">{{ shown.doing.arg }}</span></template
              >
            </span>
            <span class="time">{{ time(shown.task) }}</span>
          </button>
        </Transition>
        <!-- Two and more: one line. -->
        <Transition name="swap" :css="!still">
          <button v-if="!single && rows.length" key="line" type="button" data-h="row" class="crew-line line" @click="pickAt">
            <span :class="['st', running ? 'running' : failures ? 'failed' : 'done']">
              <Spinner v-if="running" :size="10" />
              <Icon v-else-if="failures" name="close" :size="12" />
              <Icon v-else name="check" :size="12" />
            </span>
            <span class="count">
              <span v-for="(each, i) in [rows.length, ...SIZES]" :key="i" :class="['said', { sizer: i > 0 }]" :aria-hidden="i > 0 ? 'true' : undefined"
                >{{ counted(each)[0] }}<span class="num">{{ each }}</span>{{ counted(each)[1] }}</span
              >
            </span>
            <span class="sep" aria-hidden="true"></span>
            <TransitionGroup name="pip" tag="span" class="pips" aria-hidden="true" :css="!still">
              <span
                v-for="(task, i) in rows"
                :key="task.key"
                :data-key="task.key"
                :class="['pip', task.kind, task.state, { lit: lit.has(task.key), hover: hovered === task.key }]"
                :style="{ animationDelay: `${i * 70}ms` }"
                @pointerenter="enter($event, task.key)"
                @pointerleave="leave"
              ></span>
            </TransitionGroup>
            <span class="sep wide" aria-hidden="true"></span>
            <span class="said-now wide">
              <Transition :name="hovered ? 'none' : 'tick'" mode="out-in">
                <span v-if="shown" :key="shown.task.key" class="tick">
                  <span :class="['name', { mono: shown.mono }]">{{ shown.title }}</span>
                  <span v-if="shown.tag" class="tag">{{ shown.tag }}</span>
                  <template v-if="shown.task.state !== 'running'"
                    ><span :class="['end', shown.task.state]">{{ ended(shown.task) }}</span></template
                  >
                  <template v-else-if="shown.doing"
                    ><span class="verb">{{ shown.doing.verb }}</span><span v-if="shown.doing.arg" :class="['arg', { mono: shown.doing.mono }]">{{ shown.doing.arg }}</span></template
                  >
                </span>
              </Transition>
            </span>
            <span v-if="shown" class="time wide">{{ time(shown.task) }}</span>
            <span class="grow narrow" aria-hidden="true"></span>
            <span v-if="failures" class="failures narrow">{{ t("chat.task.failedCount", { count: failures }) }}</span>
          </button>
        </Transition>
      </div>
    </div>
  </Collapse>
  <HoverTip v-if="tipShown" :anchor="tipShown.anchor" :title="tipShown.title" :lines="tipShown.lines" />
</template>

<style scoped>
/* The foot's room under it comes and goes with it. */
.room {
  padding-bottom: 8px;
}

/* The row and the line stand in one place, one fading as the other comes. */
.crew {
  display: grid;
  padding: 2px 0;
  border: 1px solid var(--line-strong);
  border-radius: 8px;
  background: var(--bg-panel);
  container-type: inline-size;
}

.crew > * {
  grid-area: 1 / 1;
}

.swap-enter-active {
  transition: opacity 0.16s ease 0.06s;
}

.swap-leave-active {
  transition: opacity 0.1s ease;
  pointer-events: none;
}

.swap-enter-from,
.swap-leave-to {
  opacity: 0;
}

.crew-line {
  position: relative;
  display: grid;
  grid-template-columns: 14px minmax(0, auto) minmax(0, 1fr) auto;
  align-items: center;
  column-gap: 9px;
  width: 100%;
  min-width: 0;
  height: 28px;
  padding: 0 12px 0 10px;
  border: 0;
  background: none;
  color: var(--text);
  font: inherit;
  font-size: 12.5px;
  text-align: left;
}

.crew-line:hover {
  background: var(--bg-row-hover);
}

.crew-line:focus-visible {
  outline: 2px solid var(--focus-ring);
  outline-offset: -2px;
}

.st {
  display: inline-flex;
  justify-content: center;
  color: var(--text-muted);
}

.st.running {
  color: var(--claude);
}

.st.running.codex {
  color: var(--codex);
}
.st.running.antigravity {
  color: var(--antigravity);
}

.st.running.shell,
.st.running.other {
  color: var(--text-muted);
}

.st.done {
  color: var(--run);
}

.st.failed {
  color: var(--crash-text);
}

.st.stopped {
  color: var(--text-faint);
}

.who {
  display: flex;
  align-items: center;
  gap: 7px;
  min-width: 0;
}

.whole .who {
  grid-column: 2 / 4;
}

/* The name keeps its words: what the task is at takes only the room it leaves (the user's word,
   24 Dec), and the tag gives way before it. */
.name {
  flex: 0 1 auto;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: var(--text-strong);
}

.name.mono,
.arg.mono {
  font-family: var(--font-mono);
}

.name.mono {
  font-size: 12px;
}

.tag {
  flex: 0 8 auto;
  min-width: 24px;
  max-width: 45%;
  overflow: hidden;
  text-overflow: ellipsis;
  padding: 0 5px;
  border: 1px solid var(--line);
  border-radius: 3px;
  font-family: var(--font-mono);
  font-size: 10px;
  line-height: 15px;
  color: var(--text-subtle);
  white-space: nowrap;
}

.doing {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
  overflow: hidden;
  font-size: 11.5px;
  color: var(--text-subtle);
}

.verb {
  flex-shrink: 0;
  font-size: 11.5px;
  color: var(--text-subtle);
}

.arg {
  flex: 1 1 0;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 11px;
  color: var(--text-muted);
}

.end {
  flex-shrink: 0;
  font-size: 11.5px;
}

.end.done {
  color: var(--run-text);
}

.end.failed {
  color: var(--crash-text);
}

.end.stopped {
  color: var(--text-faint);
}

.time {
  font-size: 11px;
  color: var(--text-subtle);
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
}

/* ---- the line: the count, the pips, the task it names */
.line {
  display: flex;
  gap: 10px;
}

.line > .st {
  flex: 0 0 14px;
}

/* As wide as two digits and the words of each plural form, whichever is widest: "9 iş" stands
   where "10 iş" stood and the pips don't move (the user's word, 9 Dec). */
.count {
  flex-shrink: 0;
  display: inline-grid;
  color: var(--text-strong);
  white-space: nowrap;
}

.said {
  grid-area: 1 / 1;
}

.sizer {
  visibility: hidden;
}

.num {
  display: inline-block;
  min-width: 2ch;
  text-align: right;
  font-variant-numeric: tabular-nums;
}

.sep {
  flex-shrink: 0;
  width: 1px;
  height: 14px;
  background: var(--line);
}

/* A pip per task, in the order they started; they narrow when there are many. */
.pips {
  display: inline-flex;
  align-items: center;
  gap: 3px;
  flex: 0 1 auto;
  min-width: 0;
  height: 18px;
  overflow: hidden;
}

.pip {
  position: relative;
  flex: 0 1 5px;
  width: 5px;
  min-width: 2px;
  height: 12px;
  border-radius: 1px;
  background: var(--claude);
  transform-origin: 50% 100%;
  transition:
    width 0.2s ease,
    flex-basis 0.2s ease,
    margin 0.2s ease,
    opacity 0.2s ease,
    background-color 0.3s ease,
    filter 0.35s ease,
    transform 0.35s ease;
}

.pip.codex {
  background: var(--codex);
}
.pip.antigravity {
  background: var(--antigravity);
}

.pip.shell,
.pip.other {
  background: var(--text-muted);
}

.pip.done {
  background: var(--run);
}

.pip.failed {
  background: var(--crash-text);
}

.pip.stopped {
  background: var(--text-faint);
}

.pip.hover {
  outline: 1px solid var(--line-strong);
  outline-offset: 2px;
}

/* A faint light passes over the running pips, one after another (H1). */
.pip.running::after {
  content: "";
  position: absolute;
  inset: 0;
  border-radius: inherit;
  background: #fff;
  opacity: 0;
  animation: glow 1.8s linear infinite;
  animation-delay: inherit;
}

@keyframes glow {
  0% {
    opacity: 0;
  }

  5% {
    opacity: 0.3;
  }

  17%,
  100% {
    opacity: 0;
  }
}

/* A step: the pip lights and grows a little (H3). */
.pip.lit {
  filter: brightness(1.8);
  transform: scaleY(1.25);
  transition-duration: 0.08s;
}

.pip-enter-from {
  flex-basis: 0;
  width: 0;
  min-width: 0;
  opacity: 0;
}

.pip-leave-to {
  flex-basis: 0;
  width: 0;
  min-width: 0;
  margin-left: -3px;
  opacity: 0;
}

.said-now {
  flex: 1;
  min-width: 0;
  overflow: hidden;
}

.tick {
  display: flex;
  align-items: center;
  gap: 7px;
  min-width: 0;
}

.tick .verb {
  margin-left: 1px;
}

.tick-enter-active,
.tick-leave-active {
  transition:
    opacity 0.16s ease,
    transform 0.16s ease;
}

.tick-enter-from {
  opacity: 0;
  transform: translateY(3px);
}

.tick-leave-to {
  opacity: 0;
  transform: translateY(-3px);
}

.line .time {
  flex-shrink: 0;
}

.grow {
  flex: 1;
  min-width: 0;
}

.failures {
  flex-shrink: 0;
  font-size: 11.5px;
  color: var(--crash-text);
  white-space: nowrap;
}

.narrow {
  display: none;
}

/* A narrow chat: who and how long; what it is at waits for the card. The line keeps its count and
   pips, and how many failed. */
@container (max-width: 460px) {
  .crew-line {
    grid-template-columns: 14px minmax(0, 1fr) auto;
  }

  .doing {
    display: none;
  }

  .whole .who {
    grid-column: auto;
  }

  .wide {
    display: none;
  }

  .narrow {
    display: block;
  }
}

@media (prefers-reduced-motion: reduce) {
  .pip,
  .pip.running::after,
  .swap-enter-active,
  .swap-leave-active,
  .tick-enter-active,
  .tick-leave-active {
    transition: none;
    animation: none;
  }
}

/* ---- the HUD kit (lib/hud: `h-gl` on the root): the strip is the kit's pane, its rows the kit's,
   lit under the pointer by the kit. */
:root.h-gl .crew[data-h] {
  border-color: transparent;
  border-radius: 0;
  background: transparent;
}

:root.h-gl .crew-line[data-h]:hover {
  background: transparent;
}

:root.h-gl .tag {
  border-radius: 0;
}
</style>
