<script setup lang="ts">
import { computed, nextTick, onMounted, ref, watch } from "vue";

import Icon from "../../components/Icon.vue";
import Spinner from "../../components/Spinner.vue";
import { assistantSettings } from "../../lib/assistant";
import { t, type Key } from "../../lib/i18n";
import { composing, keys } from "../../lib/platform";
import { api } from "../../lib/store";
import type { Agent, AssistantGroup, CardEdit, EditField, Proposal } from "../../lib/types";
import { draftOf } from "./cardDraft";

/**
 * Delta's card (`propose`, core/radio/pilot_tools.rs): the acts it asks to do, each ticked until
 * the user takes it off, then done by Pitwall alone as the user says. Nothing is done but by the
 * user's click or Return in this card; Esc in it turns the whole card down. Built as a chat's card
 * is (ChatCard: a plain pane, its corners cut alike, warm while it waits), with the same room on
 * every side of what it holds.
 */
const props = defineProps<{ proposal: Proposal; agent: Agent; busy: boolean }>();
const emit = defineEmits<{ answer: [picked: number[], edits: CardEdit[]] }>();

const GROUP_ICONS: Record<AssistantGroup, "terminal" | "server" | "board" | "laps" | "settings"> = {
  tabs: "terminal",
  servers: "server",
  board: "board",
  laps: "laps",
  app: "settings",
};
const GROUP_NAMES: Record<AssistantGroup, Key> = {
  tabs: "assistant.group.tabs",
  servers: "assistant.group.servers",
  board: "assistant.group.board",
  laps: "assistant.group.laps",
  app: "assistant.group.app",
};

const ALWAYS: Record<AssistantGroup, Key> = {
  tabs: "assistant.edit.always.tabs",
  servers: "assistant.edit.always.servers",
  board: "assistant.edit.always.board",
  laps: "assistant.edit.always.laps",
  app: "assistant.edit.always.app",
};
const FIELD_NAMES: Record<string, Key> = {
  prompt: "assistant.edit.field.prompt",
  text: "assistant.edit.field.text",
  title: "assistant.edit.field.title",
  note: "assistant.edit.field.note",
  name: "assistant.edit.field.name",
};

/** What the user did on it so far (./cardDraft), as it was when the card was last seen. */
const draft = ref(draftOf(props.proposal));
watch(
  () => props.proposal.id,
  () => (draft.value = draftOf(props.proposal)),
);
const ticked = computed(() => draft.value.ticked);
const editing = computed(() => draft.value.editing);
const words = computed(() => draft.value.words);

/** Of a mail made a card, whose mail it is: asked of the core as the card shows and held here
 * alone, since no snapshot carries it. */
const mails = ref<(string | null)[]>([]);
watch(
  () => props.proposal.id,
  async (id) => {
    mails.value = [];
    if (!props.proposal.items.some((item) => item.tool === "mail_card")) return;
    const read = await api.assistantCardDetails(id).catch(() => []);
    if (props.proposal.id === id) mails.value = read ?? [];
  },
  { immediate: true },
);

/** A field the user changed from what Delta wrote. */
function changed(at: number, field: EditField): boolean {
  return (words.value[at]?.[field.key] ?? field.value) !== field.value;
}

/** A row the user corrected: its tag beside Delta's words. */
function corrected(at: number): boolean {
  return props.proposal.items[at]?.edits.some((field) => changed(at, field)) ?? false;
}

function toggleEdit(at: number): void {
  if (props.busy) return;
  editing.value[at] = !editing.value[at];
  if (editing.value[at]) {
    void nextTick(() => root.value?.querySelector<HTMLElement>(`[data-edit="${at}"] [data-h="field"]`)?.focus());
  }
}

/** Words changed on a row tick it: what the user corrected is what they mean to run. */
function write(at: number, key: string, value: string): void {
  const row = words.value[at];
  if (!row) return;
  row[key] = value;
  ticked.value[at] = true;
}

/** The corrections of the rows that run, each field only when it changed. */
function edits(rows: number[]): CardEdit[] {
  return rows.flatMap((at) => (props.proposal.items[at]?.edits ?? []).filter((field) => changed(at, field)).map((field) => ({ at, key: field.key, value: words.value[at]?.[field.key] ?? "" })));
}

/** The card's "always do it yourself": the kind of its first act, while the user's settings ask
 * about it. */
const alwaysGroup = computed<AssistantGroup | null>(() => {
  const group = props.proposal.items[0]?.group;
  return group && assistantSettings.value.allow[group] === "ask" ? group : null;
});

async function setAlways(): Promise<void> {
  const group = alwaysGroup.value;
  if (!group || props.busy) return;
  try {
    await api.assistantAlways(group);
    draft.value.always = group;
  } catch {
    // The setting stays as it was; the button stays for another try.
  }
}

const count = computed(() => ticked.value.filter(Boolean).length);

/** The kinds of act it holds, in the card's order: its meta line. */
const groups = computed(() => [...new Set(props.proposal.items.map((item) => item.group))].map((group) => t(GROUP_NAMES[group] ?? "assistant.group.app")));

const root = ref<HTMLElement | null>(null);

function picked(): number[] {
  return ticked.value.flatMap((on, at) => (on ? [at] : []));
}

function go(): void {
  if (props.busy || !count.value) return;
  const rows = picked();
  emit("answer", rows, edits(rows));
}

function decline(): void {
  if (props.busy) return;
  emit("answer", [], []);
}

function onKey(event: KeyboardEvent): void {
  // The Return (or Esc) that ends an input method's composition is its own.
  if (event.defaultPrevented || event.metaKey || event.ctrlKey || event.altKey || composing(event)) return;
  // In a correction, Return writes a line and Esc leaves the words for the card, never turning
  // the card down.
  if (event.target instanceof HTMLTextAreaElement && event.key === "Enter") return;
  if ((event.target instanceof HTMLTextAreaElement || event.target instanceof HTMLInputElement) && event.key === "Escape") {
    event.preventDefault();
    event.stopPropagation();
    root.value?.focus({ preventScroll: true });
    return;
  }
  if (event.key === "Enter" && !(event.target instanceof HTMLButtonElement)) {
    event.preventDefault();
    event.stopPropagation();
    go();
  } else if (event.key === "Escape") {
    event.preventDefault();
    event.stopPropagation();
    decline();
  }
}

/** The keyboard comes to the card from the bar's field alone, never from a field with words in it
 * or from another part of the window. */
function takeFocus(): void {
  const active = document.activeElement;
  const bar = root.value?.closest(".delta");
  if (active && active !== document.body && (!bar || !bar.contains(active))) return;
  if (active instanceof HTMLInputElement && active.value.length) return;
  root.value?.focus({ preventScroll: true });
}

onMounted(() => void nextTick(takeFocus));
watch(
  () => props.proposal.id,
  () => void nextTick(takeFocus),
);
</script>

<template>
  <section
    ref="root"
    class="pc"
    data-h="pane"
    data-plain
    data-cut="7 7 7 7"
    data-warm=".04 .12 .5 150"
    :data-warm-tone="agent"
    tabindex="-1"
    :aria-label="proposal.title"
    @keydown="onKey"
  >
    <header class="pc-head">
      <Icon name="shield" :size="13" class="pc-icon" />
      <span class="pc-title">{{ proposal.title }}</span>
    </header>
    <p class="pc-meta">{{ groups.join(" · ") }} · {{ t("assistant.card.waits") }}</p>
    <div class="pc-list" data-h="list" role="group" :aria-label="proposal.title">
      <template v-for="(item, at) in proposal.items" :key="at">
        <label class="pc-row" data-h="row">
          <input v-model="ticked[at]" type="checkbox" data-h="check" :disabled="busy" />
          <Icon :name="GROUP_ICONS[item.group] ?? 'settings'" :size="12" class="pc-kind" />
          <span class="pc-project">{{ item.project }}</span>
          <!-- Delta's words, and under them what runs, as Pitwall reads it from the act itself. -->
          <span class="pc-what">
            <span class="pc-label-line">
              <span class="pc-label">{{ item.label }}</span>
              <span v-if="corrected(at)" class="pc-pen-tag"><Icon name="pencil" :size="11" />{{ t("assistant.edit.editing") }}</span>
            </span>
            <span class="pc-detail">{{ item.detail }}</span>
            <span v-if="mails[at]" class="pc-detail">{{ mails[at] }}</span>
          </span>
          <button
            v-if="item.edits.length"
            type="button"
            class="pc-pen"
            data-h="btn"
            data-quiet
            :data-sel="editing[at] ? '1' : '0'"
            :disabled="busy"
            :title="t('assistant.edit.edit')"
            :aria-label="t('assistant.edit.edit')"
            :aria-expanded="editing[at]"
            @click.prevent.stop="toggleEdit(at)"
          >
            <Icon name="pencil" :size="12" />
          </button>
        </label>
        <!-- The act's words, as Delta wrote them, for the user to correct before it runs. -->
        <div v-if="editing[at]" class="pc-edit" :data-edit="at">
          <label v-for="field in item.edits" :key="field.key" class="pc-field">
            <span class="pc-edit-l">{{ t(FIELD_NAMES[field.key] ?? "assistant.edit.field.text") }}</span>
            <textarea
              v-if="field.long"
              data-h="field"
              rows="3"
              spellcheck="false"
              :maxlength="field.max"
              :disabled="busy"
              :value="words[at]?.[field.key] ?? field.value"
              @input="write(at, field.key, ($event.target as HTMLTextAreaElement).value)"
            ></textarea>
            <input
              v-else
              data-h="field"
              type="text"
              spellcheck="false"
              :maxlength="field.max"
              :disabled="busy"
              :value="words[at]?.[field.key] ?? field.value"
              @input="write(at, field.key, ($event.target as HTMLInputElement).value)"
            />
          </label>
        </div>
      </template>
    </div>
    <footer class="pc-foot">
      <span class="pc-keys"><kbd>{{ keys("Enter") }}</kbd> {{ t("assistant.card.keyDo") }} · <kbd>{{ keys("Escape") }}</kbd> {{ t("assistant.card.keyNo") }}</span>
      <span v-if="draft.always" class="pc-always" :title="t('assistant.edit.alwaysHint')">{{ t("assistant.edit.alwaysSet") }}</span>
      <button v-else-if="alwaysGroup" type="button" class="pc-btn" data-h="btn" :disabled="busy" :title="t('assistant.edit.alwaysHint')" @click="setAlways">
        {{ t(ALWAYS[alwaysGroup]) }}
      </button>
      <span class="pc-ends">
        <button type="button" class="pc-btn" data-h="btn" :disabled="busy" @click="decline">{{ t("assistant.card.no") }}</button>
        <button type="button" class="pc-btn" data-h="btn" data-primary :data-tone="agent" :disabled="busy || !count" @click="go">
          <Spinner v-if="busy" :size="11" />{{ count === proposal.items.length ? t("assistant.card.doAll", { count }) : t("assistant.card.doSome", { count }) }}
        </button>
      </span>
    </footer>
  </section>
</template>

<style scoped src="../board/reset.css"></style>
<style scoped>
/* The same room on every side of what the card holds (the user's word, 13 Dec: "alta çok
   yapışık"); the kit draws its glass, its edge and its corners. */
.pc {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 12px;
  outline: none;
  color: var(--ink);
}

.pc-head {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
  font-size: 13px;
  font-weight: 600;
}

.pc-icon {
  flex-shrink: 0;
  color: var(--warn);
}

.pc-title {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.pc-meta {
  margin: -4px 0 0 21px;
  font-size: 11.5px;
  color: var(--faint);
}

/* The rows in one grid, so every project and every label starts where the one above does. */
.pc-list {
  display: grid;
  grid-template-columns: auto auto minmax(0, max-content) minmax(0, 1fr) auto;
  row-gap: 2px;
  max-height: 232px;
  overflow-y: auto;
}

.pc-row {
  grid-column: 1 / -1;
  display: grid;
  grid-template-columns: subgrid;
  align-items: center;
  column-gap: 9px;
  min-width: 0;
  padding: 5px 8px;
  font-size: 12.5px;
  cursor: pointer;
}

.pc-kind {
  flex-shrink: 0;
  color: var(--muted);
}

/* Whole, however long: two projects of one name are told apart by their folders' paths. */
.pc-project {
  max-width: 22ch;
  overflow-wrap: anywhere;
  font-family: var(--font-mono);
  font-size: 12px;
  color: var(--ink);
}

.pc-what {
  display: flex;
  flex-direction: column;
  gap: 1px;
  min-width: 0;
}

.pc-label-line {
  display: flex;
  align-items: baseline;
  gap: 8px;
  min-width: 0;
}

.pc-label {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: var(--muted);
}

/* What runs, read whole before it is ticked: never cut, however long what it acts on is. */
.pc-detail {
  min-width: 0;
  overflow-wrap: anywhere;
  font-family: var(--font-mono);
  font-size: 11px;
  line-height: 1.4;
  color: var(--faint);
}

/* "düzeltiliyor": the row's words are the user's now. */
.pc-pen-tag {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  flex-shrink: 0;
  font-size: 11px;
  color: var(--warn);
}

.pc-pen {
  width: 24px;
  height: 24px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  padding: 0;
}

.pc-edit {
  grid-column: 1 / -1;
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 2px 10px 10px 30px;
}

.pc-field {
  display: flex;
  flex-direction: column;
  gap: 5px;
}

.pc-edit-l {
  font-size: 11px;
  color: var(--faint);
}

.pc-field textarea,
.pc-field input {
  width: 100%;
  font: inherit;
  font-size: 12.5px;
  line-height: 1.5;
  padding: 7px 9px;
  color: var(--text);
}

.pc-field textarea {
  resize: none;
}

.pc-always {
  font-size: 11.5px;
  color: var(--muted);
  white-space: nowrap;
}

/* The keys at the left, the buttons at the right; where one line can't hold them all (a narrow
   window, a longer language) they go on to the next, the card's two answers always together. */
.pc-foot {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: flex-end;
  gap: 8px;
  padding-top: 2px;
}

.pc-ends {
  display: flex;
  gap: 8px;
}

.pc-keys {
  font-size: 11px;
  color: var(--faint);
  white-space: nowrap;
  margin-right: auto;
}

.pc-btn {
  height: 28px;
  padding: 0 12px;
  display: inline-flex;
  align-items: center;
  gap: 6px;
  font-size: 12px;
  white-space: nowrap;
  flex-shrink: 0;
}

/* The switcher's keys (Switcher.vue). */
kbd {
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--text-muted);
  padding: 1px 5px;
  border: 1px solid var(--line-strong);
  border-radius: 2px;
  background: var(--bg-key);
}
</style>
