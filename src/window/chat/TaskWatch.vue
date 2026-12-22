<script setup lang="ts">
import { computed, ref, watch } from "vue";

import Collapse from "../../components/Collapse.vue";
import Icon from "../../components/Icon.vue";
import Spinner from "../../components/Spinner.vue";
import { toolOf, type TaskEntry, type TaskStep } from "../../lib/chat/store";
import { clock, duration, stepLook, taskTag, taskTitle, titleMono } from "../../lib/chat/tasks";
import { compactNumber } from "../../lib/chat/tools";
import { language, t } from "../../lib/i18n";
import { api } from "../../lib/store";

/**
 * One task watched beside the card's list (Y4, the user's pick of 8 Dec): what it was given, its
 * steps as they come (a subagent's calls and its words between them), what it answered once over,
 * and Durdur while it runs. `back`: the card is narrow and this stands in the list's place.
 */
const props = defineProps<{ id: number; path: string; task: TaskEntry; now: number; back: boolean }>();
const emit = defineEmits<{ back: []; long: [title: string, text: string] }>();

const running = computed(() => props.task.state === "running");
const title = computed(() => taskTitle(props.task));
const tag = computed(() => taskTag(props.task));
const call = computed(() => toolOf(props.id, props.task.tool));

const facts = computed(() => {
  const parts: string[] = [];
  const { started, ended, tools, tokens } = props.task;
  if (started) parts.push(duration((running.value ? props.now : (ended ?? props.now)) - started));
  if (tools) parts.push(t("chat.task.tools", { count: new Intl.NumberFormat(language.value).format(tools) }));
  if (tokens) parts.push(t("chat.task.tokens", { count: compactNumber(tokens) }));
  if (props.task.background && props.task.kind === "agent") parts.push(t("chat.task.background"));
  return parts;
});

/** What a subagent was given: its call's prompt. */
const brief = computed(() => {
  if (props.task.kind !== "agent") return null;
  const prompt = call.value?.input.prompt;
  return typeof prompt === "string" && prompt.trim() ? prompt.trim() : null;
});

/** What it answered: a subagent in the foreground by its call's result, one in the background by
 * what its task said at its end. The CLI's own lines after it (its id, its usage) are left out;
 * its first lines show here without Markdown's marks, the whole of it in the long text's window. */
const report = computed(() => {
  if (running.value || props.task.state === "stopped") return null;
  const answer = props.task.background ? null : call.value?.result?.text;
  const text = (answer || props.task.summary || "")
    .replace(/<usage>[\s\S]*?<\/usage>/g, "")
    .replace(/^agentId: .*$/gm, "")
    .trim();
  return text || null;
});

/** Markdown's marks off a few lines of it: code ticks, emphasis, heads and list marks. */
function plain(text: string): string {
  return text
    .replace(/`([^`\n]+)`/g, "$1")
    .replace(/(\*\*|__)(.+?)\1/g, "$2")
    .replace(/^#{1,6}\s+/gm, "")
    .replace(/^\s*[-*]\s+/gm, "· ");
}

/* ---------- its steps ---------- */

/** At work, the last few steps; the earlier ones behind a row of their own. Over, all of them
 * folded into one row. */
const RECENT = 12;
const earlierOpen = ref(false);
const stepsOpen = ref(false);
watch(
  () => props.task.key,
  () => {
    earlierOpen.value = false;
    stepsOpen.value = false;
    output.value = null;
  },
);

const steps = computed(() => props.task.steps);
const shownSteps = computed<TaskStep[]>(() => (running.value && !earlierOpen.value ? steps.value.slice(-RECENT) : steps.value));
const earlier = computed(() => (running.value && !earlierOpen.value ? Math.max(0, steps.value.length - RECENT) : 0));
const stepCount = computed(() => props.task.tools ?? steps.value.filter((step) => step.id !== null).length);

function look(step: TaskStep): { verb: string; arg: string; mono: boolean } {
  return stepLook(step, props.path, step.state === "running" && running.value);
}

function at(step: TaskStep): string {
  return step.at !== null && props.task.started ? clock(step.at - props.task.started) : "";
}

/* ---------- its buttons ---------- */

const busy = ref<"stop" | "output" | null>(null);
const output = ref<string | null>(null);

async function stop(): Promise<void> {
  if (!props.task.task || busy.value) return;
  busy.value = "stop";
  try {
    await api.chatControl(props.id, { kind: "stopTask", task: props.task.task });
  } catch {
    // Over already.
  } finally {
    busy.value = null;
  }
}

async function latest(): Promise<void> {
  if (!props.task.task || busy.value) return;
  busy.value = "output";
  try {
    const reply = await api.chatControl<Record<string, unknown>>(props.id, { kind: "taskOutput", task: props.task.task });
    const text = [reply?.output, reply?.stdout, reply?.content].find((each) => typeof each === "string");
    output.value = typeof text === "string" ? text : "";
  } catch {
    output.value = "";
  } finally {
    busy.value = null;
  }
}
</script>

<template>
  <div class="task-watch">
    <button v-if="back" type="button" data-h="row" class="back" @click="emit('back')">
      <Icon name="back" :size="12" />{{ t("chat.side.tasks") }}
    </button>
    <div class="head">
      <div class="title">
        <span :class="['st', task.state, task.kind]">
          <Spinner v-if="running" :size="10" />
          <Icon v-else-if="task.state === 'done'" name="check" :size="12" />
          <Icon v-else-if="task.state === 'failed'" name="close" :size="12" />
          <Icon v-else name="stop" :size="10" />
        </span>
        <span :class="['name', { mono: titleMono(task) }]" data-find>{{ title }}</span>
        <span v-if="tag" class="tag">{{ tag }}</span>
      </div>
      <div v-if="facts.length || task.state !== 'running'" class="facts">
        <span v-if="task.state === 'failed'" class="bad">{{ t("chat.task.failed") }}</span>
        <span v-else-if="task.state === 'stopped'">{{ t("chat.task.stopped") }}</span>
        <span v-for="fact in facts" :key="fact">{{ fact }}</span>
      </div>
    </div>

    <section v-if="brief" class="part">
      <span class="label">{{ t("chat.task.brief") }}</span>
      <p class="brief selectable" data-find>{{ brief }}</p>
      <button v-if="brief.length > 220 || brief.includes('\n')" type="button" data-h="btn" data-quiet class="link" @click="emit('long', title, brief)">
        {{ t("chat.task.fullBrief") }}
      </button>
    </section>

    <section v-if="report" class="part">
      <span class="label">{{ t("chat.task.report") }}</span>
      <p :class="['report', 'selectable', { bad: task.state === 'failed' }]" data-find>{{ plain(report) }}</p>
      <button type="button" data-h="btn" data-quiet class="link" @click="emit('long', title, report)">
        <Icon name="file" :size="11" />{{ t("chat.task.fullReport") }}
      </button>
    </section>

    <section v-if="task.kind === 'agent' && (steps.length || running)" :class="['part', 'steps', { over: !running }]">
      <template v-if="running">
        <span class="label">{{ t("chat.task.steps") }}</span>
        <button v-if="earlier" type="button" data-h="row" class="fold" @click="earlierOpen = true">
          <Icon name="chevron" :size="11" />{{ t("chat.task.earlier", { count: earlier }) }}
        </button>
        <p v-if="!steps.length" class="none">{{ t("chat.task.noSteps") }}</p>
      </template>
      <button v-else type="button" data-h="row" class="fold" :aria-expanded="stepsOpen" @click="stepsOpen = !stepsOpen">
        <span :class="['chev', { down: stepsOpen }]"><Icon name="chevron" :size="11" /></span>{{ t("chat.task.stepsCount", { count: stepCount }) }}
      </button>
      <Collapse :show="running || stepsOpen">
        <ol class="list">
          <li v-for="step in shownSteps" :key="step.key" :class="['step', step.state, { said: step.id === null, now: step.state === 'running' && running }]">
            <template v-if="step.id === null">
              <span class="said" data-find>{{ step.text }}</span>
            </template>
            <template v-else>
              <span class="mark">
                <Spinner v-if="step.state === 'running' && running" :size="9" />
                <Icon v-else-if="step.state === 'failed'" name="close" :size="11" />
                <Icon v-else name="check" :size="11" />
              </span>
              <span class="verb">{{ look(step).verb }}</span>
              <span :class="['arg', { mono: look(step).mono }]" data-find>{{ look(step).arg }}</span>
              <span class="at">{{ at(step) }}</span>
            </template>
          </li>
        </ol>
      </Collapse>
    </section>

    <pre v-if="output" class="out selectable" data-find>{{ output.split("\n").slice(-120).join("\n") }}</pre>

    <div v-if="running && task.task" class="acts">
      <button v-if="task.kind !== 'agent'" type="button" data-h="btn" data-quiet class="control" :disabled="!!busy" @click="latest">
        <Spinner v-if="busy === 'output'" :size="10" /><Icon v-else name="restart" :size="11" />{{ t("chat.command.latest") }}
      </button>
      <button type="button" data-h="btn" data-quiet class="control" :disabled="!!busy" @click="stop">
        <Spinner v-if="busy === 'stop'" :size="10" /><Icon v-else name="stop" :size="11" />{{ t("chat.command.stop") }}
      </button>
    </div>
  </div>
</template>

<style scoped>
.task-watch {
  display: flex;
  flex-direction: column;
  min-width: 0;
  font-size: 12px;
}

.back {
  display: flex;
  align-items: center;
  gap: 5px;
  width: 100%;
  height: 30px;
  padding: 0 12px;
  border: 0;
  border-bottom: 1px solid var(--line-soft);
  background: none;
  color: var(--text-subtle);
  font: inherit;
  font-size: 12px;
  text-align: left;
}

.back:hover {
  color: var(--text-strong);
}

.head {
  padding: 9px 14px 8px;
  border-bottom: 1px solid var(--line-soft);
}

.title {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}

.st {
  display: inline-flex;
  flex-shrink: 0;
  width: 13px;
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

.name {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 13px;
  font-weight: 600;
  color: var(--text-strong);
}

.name.mono {
  font-family: var(--font-mono);
  font-size: 12px;
}

.tag {
  flex-shrink: 0;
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

.facts {
  display: flex;
  flex-wrap: wrap;
  gap: 4px 10px;
  margin: 4px 0 0 21px;
  font-size: 11px;
  color: var(--text-subtle);
  font-variant-numeric: tabular-nums;
}

.facts .bad {
  color: var(--crash-text);
}

.part {
  padding: 8px 14px 9px;
  border-bottom: 1px solid var(--line-soft);
}

.label {
  display: block;
  margin-bottom: 4px;
  font-family: var(--font-mono);
  font-size: 10px;
  letter-spacing: 0.12em;
  text-transform: uppercase;
  color: var(--text-faint);
}

:lang(ja) .label,
:lang(zh) .label {
  letter-spacing: 0;
}

.brief,
.report {
  display: -webkit-box;
  margin: 0;
  overflow: hidden;
  -webkit-box-orient: vertical;
  line-height: 1.5;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}

.brief {
  -webkit-line-clamp: 3;
  color: var(--text-subtle);
}

.report {
  -webkit-line-clamp: 6;
  color: var(--text-soft);
}

.report.bad {
  color: var(--crash-text);
}

.link {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 22px;
  margin-top: 4px;
  padding: 0;
  border: 0;
  background: none;
  color: var(--text-soft);
  font: inherit;
  font-size: 11.5px;
}

.link:hover {
  color: var(--text-strong);
}

.link[data-h] {
  width: auto;
}

.steps.over {
  padding-top: 2px;
  padding-bottom: 2px;
}

.fold {
  display: flex;
  align-items: center;
  gap: 6px;
  width: 100%;
  height: 26px;
  padding: 0;
  border: 0;
  background: none;
  color: var(--text-subtle);
  font: inherit;
  font-size: 12px;
  text-align: left;
}

.fold:hover {
  color: var(--text-strong);
}

.chev {
  display: inline-flex;
  transition: transform 0.18s ease;
}

.chev.down {
  transform: rotate(90deg);
}

.none {
  margin: 2px 0;
  color: var(--text-faint);
}

.list {
  margin: 0;
  padding: 0 0 4px;
  list-style: none;
}

.step {
  display: flex;
  align-items: center;
  gap: 7px;
  min-width: 0;
  min-height: 22px;
}

.step.said {
  display: block;
  margin: 3px 0 3px 20px;
  line-height: 1.5;
  font-style: italic;
  color: var(--text-subtle);
}

.said {
  display: -webkit-box;
  overflow: hidden;
  -webkit-box-orient: vertical;
  -webkit-line-clamp: 3;
  overflow-wrap: anywhere;
}

.mark {
  display: inline-flex;
  flex-shrink: 0;
  width: 13px;
  justify-content: center;
  color: var(--text-faint);
}

.step.now .mark {
  color: var(--claude);
}

.step.failed .mark {
  color: var(--crash-text);
}

.verb {
  flex-shrink: 0;
  font-size: 11.5px;
  font-weight: 600;
  color: var(--text-soft);
}

.step.now .verb {
  color: var(--claude-text);
}

.arg {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 11.5px;
  color: var(--text-muted);
}

.arg.mono {
  font-family: var(--font-mono);
  font-size: 11px;
}

.at {
  flex-shrink: 0;
  margin-left: auto;
  padding-left: 6px;
  font-size: 10.5px;
  color: var(--text-faint);
  font-variant-numeric: tabular-nums;
}

.out {
  max-height: 220px;
  margin: 8px 14px 0;
  padding: 8px 10px;
  overflow: auto;
  border-radius: 6px;
  background: var(--bg-log);
  font-family: var(--font-mono);
  font-size: 12px;
  line-height: 1.5;
  white-space: pre-wrap;
  color: var(--text-log);
}

.acts {
  display: flex;
  gap: 6px;
  padding: 8px 14px 10px;
}

.control {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 24px;
  padding: 0 9px;
  border: 1px solid var(--line-strong);
  border-radius: var(--radius-control);
  background: var(--bg-control);
  color: var(--text-soft);
  font: inherit;
  font-size: 11.5px;
}

.control:hover:not(:disabled) {
  background: var(--bg-control-hover);
}

.control:disabled {
  opacity: 0.5;
}

/* The kit's quiet width is an icon's; these hold words too. */
.control[data-h] {
  width: auto;
}

/* ---- the HUD kit (lib/hud: `h-gl` on the root): rows the kit's, small actions quiet, words and
   an icon with no frame; an output on the code's ground, square; a tag's corners cut. */
:root.h-gl .back[data-h]:hover,
:root.h-gl .fold[data-h]:hover {
  background: transparent;
}

:root.h-gl .control[data-h],
:root.h-gl .control[data-h]:hover:not(:disabled) {
  border-color: transparent;
  border-radius: 0;
  background: transparent;
}

:root.h-gl .out {
  border-radius: 0;
  background: var(--chat-code);
  box-shadow: inset 0 0 0 1px var(--line);
}

:root.h-gl .tag {
  border-radius: 0;
}
</style>
