<script setup lang="ts">
import { computed, onMounted, ref } from "vue";

import Icon from "../../components/Icon.vue";
import KitSelect, { type KitOption } from "../../components/KitSelect.vue";
import Spinner from "../../components/Spinner.vue";
import { useBackdropClose } from "../../lib/dialog";
import { useReturnFocus } from "../../lib/dialogFocus";
import { agentsOn } from "../../lib/agents";
import { columnLabel } from "../../lib/board";
import { clickup, clickupOf, failureText, listPath, statusOfColumn, type ListStatuses } from "../../lib/clickup";
import { t } from "../../lib/i18n";
import { notePreview } from "../../lib/markdown";
import { keys, primary } from "../../lib/platform";
import { snapshot } from "../../lib/store";
import type { Card, Project } from "../../lib/types";
import ClickUpMark from "../settings/ClickUpMark.vue";

/**
 * "ClickUp'ta görev aç" (lib/clickup): a new task in the ClickUp list the project works with (its
 * own, else its team's), for one card or for several (the unbound cards of "Up next"), each card
 * bound to its own task once ClickUp made it. What goes is shown before it goes: the title, the
 * status (one card: picked among the list's, the column's first), the note as the description, the
 * images as attachments and the account as the assignee, each as ticked. The core sends them one
 * after another in the background, once each; the sheet closes as soon as they wait their turn.
 */
const props = defineProps<{ project: Project; cards: Card[] }>();
const emit = defineEmits<{ close: [] }>();

const dialog = ref<HTMLDialogElement | null>(null);
const backdrop = useBackdropClose(dialog);
useReturnFocus();

const many = computed(() => props.cards.length > 1);
const one = computed(() => props.cards[0]);
const bound = computed(() => clickupOf(snapshot.value, props.project));
const place = computed(() => (bound.value ? `${props.project.name} · ${[bound.value.teamName, listPath(bound.value)].filter(Boolean).join(" › ")}` : props.project.name));

const picked = ref<Set<string>>(new Set(props.cards.map((card) => card.id)));
const withNote = ref(true);
const withImages = ref(true);
const assign = ref(true);
const sending = ref(false);
const error = ref("");

/** The list's statuses, for one card's pick: none while they are read or when they can't be. */
const statuses = ref<ListStatuses | null>(null);
const statusesFailed = ref(false);
const status = ref<string | null>(null);

/** The status a card goes with when none is picked: its column's, as its project's list writes. */
function columnStatus(card: Card): string | undefined {
  return statusOfColumn(bound.value, card.column);
}

const statusOptions = computed<KitOption[]>(() => {
  const own = one.value ? columnStatus(one.value) : undefined;
  return (statuses.value?.statuses ?? []).map((known) => ({
    value: known.name,
    label: known.name,
    ...(known.name === own && one.value ? { detail: t("clickup.create.statusColumn", { column: t(columnLabel(one.value.column, agentsOn.value)) }) } : {}),
  }));
});

const noted = computed(() => !!one.value?.note.trim());
const preview = computed(() => (one.value ? notePreview(one.value.note) : ""));
const images = computed(() => (many.value ? props.cards.filter((card) => picked.value.has(card.id)).reduce((sum, card) => sum + card.images.length, 0) : (one.value?.images.length ?? 0)));
const count = computed(() => (many.value ? picked.value.size : 1));
const goKeys = keys("mod+Enter");

onMounted(() => {
  dialog.value?.showModal();
  if (!many.value && bound.value) {
    clickup.statuses(bound.value.list).then(
      (read) => {
        statuses.value = read;
        const own = one.value ? columnStatus(one.value) : undefined;
        status.value = read.statuses.some((known) => known.name === own) ? own! : (read.statuses.find((known) => known.kind === "open")?.name ?? null);
      },
      () => (statusesFailed.value = true),
    );
  }
});

function toggle(card: Card): void {
  const next = new Set(picked.value);
  if (next.has(card.id)) next.delete(card.id);
  else next.add(card.id);
  picked.value = next;
}

/** The row the keys are on: the kit's light stands on it (`data-on`), the picked ones lit under it
 * (`data-sel`); a click leaves no light behind. */
const keyed = ref<string | null>(null);

function onRowFocus(event: FocusEvent, card: Card): void {
  keyed.value = (event.target as HTMLElement).matches(":focus-visible") ? card.id : null;
}

function onRowKey(event: KeyboardEvent, card: Card): void {
  // ⌘↵ / Ctrl+↵ is the sheet's own (it sends), never a row's tick.
  if (event.metaKey || event.ctrlKey || event.altKey) return;
  if (event.key === " " || event.key === "Enter") {
    event.preventDefault();
    toggle(card);
  } else if (event.key === "ArrowDown" || event.key === "ArrowUp") {
    event.preventDefault();
    const row = event.currentTarget as HTMLElement;
    const next = (event.key === "ArrowDown" ? row.nextElementSibling : row.previousElementSibling) as HTMLElement | null;
    next?.focus();
  }
}

/** A card's status in the list of several: its column's, else the list's first open one. */
function rowStatus(card: Card): string {
  return columnStatus(card) ?? t("clickup.create.firstOpen");
}

async function go(): Promise<void> {
  if (sending.value || !count.value) return;
  sending.value = true;
  error.value = "";
  try {
    const ids = props.cards.filter((card) => picked.value.has(card.id)).map((card) => card.id);
    await clickup.create(ids, { note: withNote.value, images: withImages.value, assign: assign.value, status: many.value ? null : status.value });
    dialog.value?.close();
  } catch (reason) {
    error.value = failureText(reason);
  } finally {
    sending.value = false;
  }
}

function onKey(event: KeyboardEvent): void {
  if (event.key === "Enter" && primary(event)) {
    event.preventDefault();
    void go();
  }
}
</script>

<template>
  <dialog
    ref="dialog"
    data-h="pane"
    data-hroot="dialog"
    data-modal
    data-cut="8 8 8 8"
    class="dialog cuc"
    :aria-label="many ? t('clickup.create.titleCount', { count: cards.length }) : t('clickup.create.title')"
    @close="emit('close')"
    @keydown="onKey"
    @pointerdown="backdrop.down"
    @click="backdrop.click"
  >
    <div class="body">
      <div class="head">
        <div class="title"><ClickUpMark :size="15" :stroke="2.2" />{{ many ? t("clickup.create.titleCount", { count: cards.length }) : t("clickup.create.title") }}</div>
        <div class="project">{{ place }}</div>
      </div>

      <!-- One card: what goes, row by row. -->
      <div v-if="!many && one" class="grid">
        <span class="k">{{ t("clickup.create.name") }}</span>
        <span class="v strong">{{ one.title }}</span>

        <span class="k">{{ t("clickup.status") }}</span>
        <span v-if="statuses && statusOptions.length" class="v"><KitSelect class="sel" :options="statusOptions" :value="status" :label="t('clickup.status')" @pick="status = $event" /></span>
        <span v-else-if="statusesFailed" class="v">{{ columnStatus(one) ?? t("clickup.create.firstOpen") }}</span>
        <span v-else class="v loading"><Spinner :size="11" />{{ t("clickup.create.statusLoading") }}</span>

        <span class="k">{{ t("clickup.create.description") }}</span>
        <span class="v col">
          <template v-if="noted">
            <label class="checkline"><input v-model="withNote" type="checkbox" data-h="check" />{{ t("clickup.create.sendNote") }}</label>
            <div v-if="withNote" class="note" data-h="card" data-cut="6">{{ preview }}</div>
          </template>
          <span v-else class="meta">{{ t("clickup.create.noNote") }}</span>
          <label v-if="images" class="checkline"><input v-model="withImages" type="checkbox" data-h="check" />{{ t("clickup.create.sendImages", { count: images }) }}</label>
          <label class="checkline"><input v-model="assign" type="checkbox" data-h="check" />{{ t("clickup.create.assign") }}</label>
        </span>
      </div>

      <!-- Several cards: each a task of its own, picked or left out. -->
      <template v-else>
        <div class="rows" data-h="list" role="listbox" aria-multiselectable="true" :aria-label="t('clickup.create.titleCount', { count: cards.length })">
          <div
            v-for="card in cards"
            :key="card.id"
            class="row"
            data-h="row"
            role="option"
            :aria-checked="picked.has(card.id)"
            :data-sel="picked.has(card.id) ? '1' : undefined"
            :data-on="keyed === card.id ? '1' : undefined"
            tabindex="0"
            @click="toggle(card)"
            @keydown="onRowKey($event, card)"
            @focus="onRowFocus($event, card)"
            @blur="keyed = null"
          >
            <input type="checkbox" data-h="check" :checked="picked.has(card.id)" tabindex="-1" aria-hidden="true" @click.stop="toggle(card)" />
            <span class="name">{{ card.title }}</span>
            <span class="what">{{ card.note.trim() ? t("clickup.create.withNote") : t("clickup.create.titleOnly") }}</span>
            <span class="status">{{ rowStatus(card) }}</span>
          </div>
        </div>
        <div class="checks">
          <label class="checkline"><input v-model="withNote" type="checkbox" data-h="check" />{{ t("clickup.create.sendNotes") }}</label>
          <label v-if="images" class="checkline"><input v-model="withImages" type="checkbox" data-h="check" />{{ t("clickup.create.sendImagesAll") }}</label>
          <label class="checkline"><input v-model="assign" type="checkbox" data-h="check" />{{ t("clickup.create.assignAll") }}</label>
        </div>
      </template>

      <p class="hint"><Icon name="info" :size="12" />{{ many ? t("clickup.create.hintMany") : t("clickup.create.hint") }}</p>
      <p v-if="error" class="error" role="alert">{{ error }}</p>

      <div class="actions">
        <span class="grow"></span>
        <button type="button" class="control" data-h="btn" @click="dialog?.close()">{{ t("common.cancel") }}</button>
        <button type="button" class="control primary" data-h="btn" data-primary :disabled="sending || !count || (!many && !statuses && !statusesFailed)" @click="go">
          <span :class="{ hidden: sending }">{{ many ? t("clickup.create.goCount", { count }) : t("clickup.create.go") }}</span>
          <Spinner v-if="sending" :size="11" class="spin" />
          <span v-if="!sending" class="keys" aria-hidden="true">{{ goKeys }}</span>
        </button>
      </div>
    </div>
  </dialog>
</template>

<style scoped src="./reset.css"></style>
<style scoped src="../dialog.css"></style>
<style scoped>
.dialog {
  width: 560px;
  max-width: calc(100vw - 32px);
  padding: 0;
  color: var(--ink);
  font-size: 13px;
}

.body {
  padding: 18px 20px 16px;
  display: flex;
  flex-direction: column;
  gap: 16px;
}

.head {
  display: flex;
  flex-direction: column;
  gap: 3px;
}

.title {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 15px;
  font-weight: 600;
}

.project {
  font-family: var(--font-mono);
  font-size: 12px;
  color: var(--muted);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.grid {
  display: grid;
  grid-template-columns: 84px minmax(0, 1fr);
  align-items: baseline;
  row-gap: 12px;
  font-size: 13px;
}

.k {
  color: var(--text-faint);
  font-size: 12.5px;
}

.v {
  color: var(--text-soft);
  min-width: 0;
}

.v.strong {
  color: var(--text-strong);
  overflow-wrap: anywhere;
}

.v.col {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.v.loading {
  display: inline-flex;
  align-items: center;
  gap: 7px;
  color: var(--text-subtle);
}

.meta {
  color: var(--text-faint);
  font-size: 12.5px;
}

.sel {
  width: 240px;
  max-width: 100%;
}

.checkline {
  display: flex;
  align-items: center;
  gap: 8px;
  color: var(--text-soft);
  font-size: 12.5px;
}

.checkline input {
  margin: 0;
}

.note {
  padding: 10px 12px;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
  font-size: 12.5px;
  line-height: 1.55;
  color: var(--text-subtle);
  /* Whole, scrolled when long: what goes is seen to its end (a note signed at its foot too). */
  max-height: 140px;
  overflow-y: auto;
}

/* The kit's list: its rows lit by the kit (picked ones' ground, the keys' light), no hand ground. */
.rows {
  max-height: min(300px, 45vh);
  overflow-y: auto;
  display: flex;
  flex-direction: column;
  gap: 2px;
  margin: 0 -6px;
  padding: 2px 0;
}

.row {
  flex-shrink: 0;
  display: grid;
  grid-template-columns: 44px minmax(0, 1fr) auto 110px;
  align-items: center;
  gap: 10px;
  height: 36px;
  padding: 0 10px 0 2px;
  outline: none;
  cursor: pointer;
}

.row input {
  justify-self: center;
  margin: 0;
}

.row .name {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: var(--text);
}

.row .what {
  color: var(--text-subtle);
  font-size: 12px;
  white-space: nowrap;
}

.row .status {
  font-size: 12px;
  color: var(--text-faint);
  text-align: right;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.checks {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.hint {
  margin: 0;
  display: flex;
  align-items: center;
  gap: 7px;
  font-size: 12px;
  color: var(--text-subtle);
}

.error {
  margin: 0;
  font-size: 12.5px;
  color: var(--warn-text);
}

.actions {
  display: flex;
  gap: 8px;
  align-items: center;
}

.grow {
  flex: 1;
}

.control .hidden {
  visibility: hidden;
}

.spin {
  position: absolute;
  inset: 0;
  margin: auto;
}

.keys {
  margin-left: 8px;
  font-family: var(--font-mono);
  font-size: 11px;
  opacity: 0.7;
}
</style>
