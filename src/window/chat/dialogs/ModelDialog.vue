<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";

import Icon from "../../../components/Icon.vue";
import Spinner from "../../../components/Spinner.vue";
import { t, type Key } from "../../../lib/i18n";
import { useReturnFocus } from "../../../lib/dialogFocus";
import { isAcpInfo, isShimInfo } from "../../../lib/chat/agent";
import { isDraft } from "../../../lib/chat/draft";
import { familiesOf, memberOf, nearestMember, type Level } from "../../../lib/chat/modelFamilies";
import { noteControl, peekChat } from "../../../lib/chat/store";
import type { ChatEffort, ChatModelInfo } from "../../../lib/chat/wire";
import NotAnswered from "./NotAnswered.vue";
import { modelRow, send, useAsk, useChipMenu, useListNav, type DialogProps } from "./shared";
import { useTeleportTarget } from "../../../lib/teleport";

const teleportTo = useTeleportTarget();

/**
 * The model (B5), as a menu over the composer's model chip (the user's word, 14 Nov: as the VS Code
 * extension draws it, no OK button, a click outside or Esc closes it): the models the CLI lists
 * (its initialize reply, then `list_models`), the one the chat runs checked at the row's end; a
 * click or Return switches to it (`set_model` with its value). Under them what that model takes:
 * its effort on the kit's segmented meter, a segment a level (`apply_flag_settings {effortLevel}`;
 * the user's pick, 13 Dec: the HUD's own gauge, not a hand-drawn slider), and thinking off or
 * on with its default budget where the model can do without (`set_max_thinking_tokens`), and
 * Claude Code's Ultracode at the foot (`apply_flag_settings {ultracode}`). No fast mode (the
 * user's word). An ACP agent (Antigravity) lists a model a level: a row is a family of them, the
 * meter its levels, and each pick the whole slug (lib/chat/modelFamilies).
 */
const props = defineProps<DialogProps>();
const emit = defineEmits<{ close: [] }>();
// The host passes every dialog's listeners; a menu teleported to the page takes none of them.
defineOptions({ inheritAttrs: false });

type Settings = { applied?: { model?: string | null; effort?: string | null; ultracode?: unknown }; effective?: { alwaysThinkingEnabled?: unknown; ultracode?: unknown } };
type Listed = { models?: ChatModelInfo[] };
/** A row as the CLI may send it: one it shows but the account can't pick (`disabled`). */
type Row = ChatModelInfo & { disabled?: boolean };

const menu = ref<HTMLElement | null>(null);
const listEl = ref<HTMLElement | null>(null);
useReturnFocus();

/** The empty panel's chat box (lib/chat/draft): a start takes the model and the effort alone, so
 * thinking and Ultracode, which only a chat's Claude Code switches, aren't offered. */
const draft = isDraft(props.id);
/** A chat behind a shim (Codex's, Antigravity's): its models came with its start (the shim's
 * `initialize`), and thinking and Ultracode are Claude Code's alone. */
const codex = isShimInfo(props.info);

const listed = useAsk<Listed>(() => props.id);
const settings = useAsk<Settings>(() => props.id);

/* ---------- the menu: over the model chip (`data-chat-model-chip` in Composer) ---------- */

const WIDTH = 420;
function close(): void {
  emit("close");
}
const place = useChipMenu({
  anchor: () => document.querySelector<HTMLElement>(`[data-chat-model-chip="${props.id}"]`),
  width: WIDTH,
  menu,
  focus: () => listEl.value,
  close,
});

onMounted(() => {
  if (!codex) void listed.load({ kind: "listModels" });
  void settings.load({ kind: "settings" });
});

function onKey(event: KeyboardEvent): void {
  if (event.key === "Escape") {
    event.preventDefault();
    event.stopPropagation();
    return close();
  }
  if (nav.onKey(event)) {
    event.preventDefault();
    event.stopPropagation();
  }
}

const all = computed<Row[]>(() => {
  const fresh = listed.value.value?.models;
  return Array.isArray(fresh) && fresh.length ? fresh : (props.info?.models ?? []);
});

/** Picked here; until then the one the CLI says it runs. */
const chosen = ref<string | null>(null);
const current = computed(() => chosen.value ?? modelRow(all.value, settings.value.value?.applied?.model ?? props.info?.model)?.value ?? null);
/** An ACP chat's models by family; none for an agent that lists a model and its levels apart. */
const families = isAcpInfo(props.info) ? computed(() => familiesOf(all.value)) : null;
const member = computed(() => (families ? memberOf(families.value, current.value) : null));
/** The menu's rows: the models, or their families, each as the member a click on it picks (the
 * one the chat runs for its own family, so its row is the checked one). */
const models = computed<Row[]>(() => {
  if (!families) return all.value;
  return families.value.map((family) => ({ ...nearestMember(family, member.value?.level ?? null), displayName: family.name }));
});
const currentRow = computed(() => models.value.find((row) => row.value === current.value) ?? null);

/** The thing under way: `model:<value>`, `effort:<level>`, `thinking` or `ultracode`. */
const busy = ref<string | null>(null);
const actionError = ref<string | null>(null);

async function pick(row: Row): Promise<void> {
  if (busy.value || row.disabled || row.value === current.value) return;
  busy.value = `model:${row.value}`;
  actionError.value = null;
  const error = await send(props.id, { kind: "setModel", model: row.value });
  busy.value = null;
  if (error) actionError.value = error;
  else chosen.value = row.value;
}

const nav = useListNav(
  () => models.value.length,
  (index) => void pick(models.value[index]),
  listEl,
);

// The keyboard starts on the model `/model <name>` named, else on the one the chat runs.
const startRow = computed(() => {
  const wanted = props.arg?.trim().toLowerCase();
  const named = wanted ? models.value.findIndex((row) => [row.value, row.displayName, row.resolvedModel].some((name) => name?.toLowerCase() === wanted)) : -1;
  return named >= 0 ? named : models.value.findIndex((row) => row.value === current.value);
});
// Once, when the list and the current model are known.
let placed = false;
watch(
  () => models.value.length > 0 && (!settings.busy.value || !!props.arg),
  (ready) => {
    if (!ready || placed) return;
    placed = true;
    nav.move(Math.max(0, startRow.value));
  },
  { immediate: true },
);

/* ---------- effort ---------- */

const EFFORTS: Record<Level | "auto", Key> = {
  none: "chatDialog.effort.none",
  auto: "chatDialog.effort.auto",
  low: "chatDialog.effort.low",
  medium: "chatDialog.effort.medium",
  high: "chatDialog.effort.high",
  xhigh: "chatDialog.effort.xhigh",
  max: "chatDialog.effort.max",
};

const effortSet = ref<string | null>(null);
const effort = computed(() => member.value?.level ?? effortSet.value ?? settings.value.value?.applied?.effort ?? null);
// The chip names the effort beside the model (frames never tell of it): what the CLI says, once.
watch(
  () => settings.value.value?.applied?.effort,
  (said) => {
    if (!families && typeof said === "string" && said in EFFORTS && !peekChat(props.id)?.effort) noteControl(props.id, { kind: "setEffort", level: said as ChatEffort });
  },
);
/** The slider's stops: the model's own levels (Auto, the CLI's choice, is where none is set). */
const levels = computed<Level[]>(() => {
  if (families) return member.value?.family.members.map((each) => each.level) ?? [];
  const row = currentRow.value;
  if (!row?.supportsEffort) return [];
  return (row.supportedEffortLevels ?? []).filter((level): level is Exclude<ChatEffort, "auto"> => level in EFFORTS && level !== "auto");
});
const stop = computed(() => levels.value.indexOf(effort.value as Level));
const effortName = computed(() => t(EFFORTS[(effort.value && effort.value in EFFORTS ? effort.value : "auto") as Level | "auto"]));
/** The segment the pointer is on (-1: none): the meter marks it and its name shows in the set
 * level's place until a moment after the pointer leaves the row. */
const hovered = ref(-1);
const meterEl = ref<HTMLElement | null>(null);
/** The level under the pointer, by where it is along the meter (the row above and below it too). */
function levelAt(event: MouseEvent): number {
  const box = meterEl.value?.getBoundingClientRect();
  const count = levels.value.length;
  if (!box || !box.width || !count) return -1;
  return Math.max(0, Math.min(count - 1, Math.floor(((event.clientX - box.left) / box.width) * count)));
}
/** Leaving the meter lets the mark go only after a moment, so a pointer that slips off and back
 * doesn't make it flicker back to the level set. */
const LET_GO_MS = 350;
let letting = 0;
function pointAt(event: PointerEvent): void {
  window.clearTimeout(letting);
  hovered.value = levelAt(event);
}
function letGo(): void {
  window.clearTimeout(letting);
  letting = window.setTimeout(() => (hovered.value = -1), LET_GO_MS);
}
function pickAt(event: MouseEvent): void {
  const at = levelAt(event);
  if (at >= 0) void setEffort(levels.value[at]);
}
onBeforeUnmount(() => window.clearTimeout(letting));
/** The level pointed at (the one set too: the mark shows only while the pointer is on the meter). */
const pointed = computed(() => (hovered.value >= 0 && hovered.value < levels.value.length ? hovered.value : -1));
/** Pointed at, and not the level set: its name stands in for the set one's, a shade fainter. */
const near = computed(() => (pointed.value !== stop.value ? pointed.value : -1));
const shownName = computed(() => (pointed.value >= 0 ? t(EFFORTS[levels.value[pointed.value]]) : effortName.value));
/** Every name the level can show, so its place keeps the widest one's width. */
const effortSizers = computed(() => (families ? levels.value : [...levels.value, "auto" as const]).map((level) => t(EFFORTS[level])));

/** ←/→ on the slider: a level down or up. */
function onSliderKey(event: KeyboardEvent): void {
  const step = event.key === "ArrowRight" || event.key === "ArrowUp" ? 1 : event.key === "ArrowLeft" || event.key === "ArrowDown" ? -1 : 0;
  if (!step) return;
  event.preventDefault();
  event.stopPropagation();
  const next = levels.value[Math.max(0, Math.min(levels.value.length - 1, (stop.value < 0 ? (step > 0 ? -1 : levels.value.length) : stop.value) + step))];
  if (next) void setEffort(next);
}

async function setEffort(level: Level): Promise<void> {
  if (busy.value || level === effort.value) return;
  // Of a family, the model that thinks at that level; else the model's own effort.
  const model = member.value?.family.members.find((each) => each.level === level)?.model.value;
  if (!model && level === "none") return;
  busy.value = `effort:${level}`;
  actionError.value = null;
  const error = await send(props.id, model ? { kind: "setModel", model } : { kind: "setEffort", level: level as ChatEffort });
  busy.value = null;
  if (error) actionError.value = error;
  else if (model) chosen.value = model;
  else {
    effortSet.value = level;
    noteControl(props.id, { kind: "setEffort", level: level as ChatEffort });
  }
}

/* ---------- thinking ---------- */

const thinkingSet = ref<boolean | null>(null);
const thinking = computed(() => {
  if (thinkingSet.value !== null) return thinkingSet.value;
  const said = settings.value.value?.effective?.alwaysThinkingEnabled;
  return typeof said === "boolean" ? said : true;
});

async function setThinking(event: Event): Promise<void> {
  const box = event.target as HTMLInputElement;
  const on = box.checked;
  box.checked = thinking.value;
  if (busy.value) return;
  busy.value = "thinking";
  actionError.value = null;
  // On is the model's own default budget; off is none.
  const error = await send(props.id, { kind: "setThinking", tokens: on ? null : 0 });
  busy.value = null;
  if (error) actionError.value = error;
  else thinkingSet.value = on;
}

/* ---------- Ultracode ---------- */

/** Claude Code's Ultracode (the user's word, 14 Nov: at the menu's foot): Claude may run a
 * workflow of agents for a task. Whether it is on is what the CLI's settings say, until switched
 * here. */
const ultracodeSet = ref<boolean | null>(null);
const ultracode = computed(() => {
  if (ultracodeSet.value !== null) return ultracodeSet.value;
  const said = settings.value.value?.applied;
  return (said?.ultracode ?? settings.value.value?.effective?.ultracode) === true || said?.effort === "ultracode";
});

async function setUltracode(event: Event): Promise<void> {
  const box = event.target as HTMLInputElement;
  const on = box.checked;
  box.checked = ultracode.value;
  if (busy.value) return;
  busy.value = "ultracode";
  actionError.value = null;
  const error = await send(props.id, { kind: "setUltracode", on });
  busy.value = null;
  if (error) actionError.value = error;
  else ultracodeSet.value = on;
}

const rowId = (index: number) => `chat-model-${props.id}-${index}`;
</script>

<template>
  <Teleport :to="teleportTo()">
    <div ref="menu" class="chip-menu" data-hroot="menu" data-h="pane" data-cut="6 6 6 6" tabindex="-1" :style="{ width: `${WIDTH}px`, ...place }" role="dialog" :aria-label="t('chatDialog.model.title')" @keydown="onKey">
      <div class="cap">{{ t("chatDialog.model.pick") }}</div>

      <div v-if="!models.length" class="state">
        <NotAnswered v-if="listed.error.value && !listed.busy.value" :id="id" :state="state" :error="listed.error.value" @done="close" />
        <Spinner v-else :size="14" />
      </div>

      <div v-else ref="listEl" class="scroll list" role="listbox" tabindex="0" :aria-label="t('chatDialog.model.title')" :aria-activedescendant="rowId(nav.active.value)">
        <div
          v-for="(row, i) in models"
          :id="rowId(i)"
          :key="row.value"
          :data-row="i"
          role="option"
          :aria-selected="i === nav.active.value"
          :aria-checked="row.value === current"
          :aria-disabled="row.disabled || undefined"
          data-h="row"
          :class="['row', { active: i === nav.active.value, off: row.disabled }]"
          @mouseenter="nav.active.value = i"
          @click="pick(row)"
        >
          <span class="text">
            <span class="name">{{ row.displayName || row.value }}</span>
            <span v-if="row.description" class="desc one" :title="row.description">{{ row.description }}</span>
          </span>
          <span class="mark end">
            <Spinner v-if="busy === `model:${row.value}`" :size="12" />
            <Icon v-else-if="row.value === current" name="check" :size="13" />
          </span>
        </div>
      </div>

      <template v-if="models.length && (!draft || (currentRow && levels.length))">
      <i class="foot-rule" data-h="rule"></i>
      <div class="options">
        <div v-if="currentRow && levels.length" class="option">
          <span id="chat-effort-label" class="option-name">{{ t("chatDialog.model.effort") }}</span>
          <Spinner v-if="busy?.startsWith('effort:')" :size="11" />
          <span class="said">
            <span v-for="name in effortSizers" :key="name" class="sizer" aria-hidden="true">{{ name }}</span>
            <span :class="['now', { near: near >= 0 }]">{{ shownName }}</span>
          </span>
          <div
            ref="meterEl"
            class="meter"
            role="slider"
            tabindex="0"
            aria-labelledby="chat-effort-label"
            :aria-valuemin="1"
            :aria-valuemax="levels.length"
            :aria-valuenow="stop + 1 || undefined"
            :aria-valuetext="effortName"
            @keydown="onSliderKey"
          >
            <i class="meter-bar" data-h="bar" data-tone="ink" :data-max="levels.length" :data-seg="levels.length" :data-v="stop + 1" :data-ghost="pointed >= 0 ? pointed + 1 : undefined"></i>
            <span class="hits" @pointermove="pointAt" @pointerleave="letGo" @click="pickAt"></span>
          </div>
        </div>

        <label v-if="!draft && !codex && currentRow?.supportsThinkingOff" class="option" data-h="row">
          <span class="option-name">{{ t("chatDialog.model.thinking") }}</span>
          <Spinner v-if="busy === 'thinking'" :size="11" />
          <input type="checkbox" role="switch" data-h="switch" :checked="thinking" :disabled="!!busy" @change="setThinking" />
        </label>

        <label v-if="!draft && !codex" class="option" data-h="row" :title="t('chatDialog.model.ultracodeNote')">
          <span class="option-name">{{ t("chatDialog.model.ultracode") }}</span>
          <Spinner v-if="busy === 'ultracode'" :size="11" />
          <input type="checkbox" role="switch" data-h="switch" :checked="ultracode" :disabled="!!busy" @change="setUltracode" />
        </label>
      </div>
      </template>

      <NotAnswered v-if="actionError" :id="id" :state="state" :error="actionError" @done="actionError = null" />
    </div>
  </Teleport>
</template>

<style scoped src="./dialog.css"></style>
<style scoped src="./menu.css"></style>

<style scoped>
.row {
  min-height: 0;
  padding: 5px 10px;
}

.row .name {
  font-weight: 500;
}

.row .desc {
  font-size: 11.5px;
}

.foot-rule {
  flex-shrink: 0;
  margin: 4px 10px 0;
}

.options {
  flex-shrink: 0;
  display: flex;
  flex-direction: column;
  padding-top: 4px;
}

.option {
  display: flex;
  align-items: center;
  gap: 8px;
  min-height: 32px;
  padding: 0 10px;
}

.option-name {
  flex: 1;
  min-width: 0;
  font-weight: 500;
}

/* The effort: the kit's meter (data-h="bar"), a segment a level, lit up to the one set; the room
 * over it takes the pointer, as tall as the row, and tells the level from where it is along it. */
.meter {
  position: relative;
  display: flex;
  align-items: center;
  flex-shrink: 0;
  width: 128px;
  margin-left: 4px;
  height: 18px;
  outline: none;
}

.meter:focus-visible {
  box-shadow: 0 0 0 2px var(--focus-ring);
}

.meter-bar {
  width: 100%;
}

.hits {
  position: absolute;
  inset: -7px -4px;
  cursor: pointer;
}

/* The level's name, left of the meter, its place as wide as the widest it can show. */
.said {
  display: inline-grid;
  flex-shrink: 0;
  justify-items: end;
  font-size: 12px;
  color: var(--text-subtle);
}

.said > * {
  grid-area: 1 / 1;
  white-space: nowrap;
}

.said .sizer {
  visibility: hidden;
}

.said .near {
  color: var(--text-muted);
}
</style>
