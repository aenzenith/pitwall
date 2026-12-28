<script setup lang="ts">
import type { UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";

import { useBackdropClose } from "../../lib/dialog";
import { asking, saveAll, settleForQuit, type Buffer, type QuitStage, type Refusal } from "../../lib/fileEdit";
import { t } from "../../lib/i18n";
import { api, snapshot } from "../../lib/store";
import FileIcon from "./FileIcon.vue";

/**
 * Files with changes not saved, asked about before they would be lost (lib/fileEdit `askUnsaved`):
 * a tab closed, a Files window closed, Pitwall quitting (the core holds the quit and says so with
 * `files-unsaved-ask`, unsaved.rs, told at once that the page heard it) or restarting for an update. Save writes each (a file that
 * can't be written stays, its reason beside it); Don't save lets the changes go; Esc, Cancel or a
 * click outside keeps everything as it is. Mounted once by WindowApp.
 */
const dialog = ref<HTMLDialogElement | null>(null);
/** A click outside is Cancel. */
const backdrop = useBackdropClose(dialog, () => finish(false));
const saveButton = ref<HTMLButtonElement | null>(null);

const ask = computed(() => asking.ask);
/** Why a file wasn't written, by its buffer, after Save. */
const failed = ref(new Map<Buffer, Refusal | "changed">());
const saving = ref(false);

const one = computed(() => ask.value?.list.length === 1 && (ask.value.reason === "tab" || ask.value.reason === "window"));
const fileName = (buffer: Buffer) => buffer.file.slice(buffer.file.lastIndexOf("/") + 1);
const folder = (buffer: Buffer) => (buffer.file.includes("/") ? buffer.file.slice(0, buffer.file.lastIndexOf("/")) : "");
/** More than one project in the list (a quit): each file says its project. */
const projects = computed(() => new Set(ask.value?.list.map((buffer) => buffer.project)).size > 1);
const projectName = (path: string) => snapshot.value?.projects.find((p) => p.path === path)?.name ?? path.slice(path.lastIndexOf("/") + 1);

const title = computed(() => {
  const now = ask.value;
  if (!now) return "";
  const count = now.list.length;
  if (now.reason === "quit") return t("files.edit.ask.quit", { count });
  if (now.reason === "update") return t("files.edit.ask.update", { count });
  return one.value ? t("files.edit.ask.one", { name: fileName(now.list[0]) }) : t("files.edit.ask.many", { count });
});

const REASONS = {
  changed: "files.edit.whyChanged",
  outside: "files.edit.refused.outside",
  name: "files.edit.refused.name",
  exists: "files.edit.refused.exists",
  notText: "files.edit.refused.notText",
  tooLarge: "files.edit.refused.tooLarge",
  readOnly: "files.edit.refused.readOnly",
  failed: "files.edit.refused.failed",
} as const;

watch(
  ask,
  (now, was) => {
    if (!now || now === was) return;
    failed.value = new Map();
    saving.value = false;
    void nextTick(() => {
      if (!dialog.value?.open) dialog.value?.showModal();
      saveButton.value?.focus();
    });
  },
  { immediate: true },
);

function finish(go: boolean): void {
  const now = ask.value;
  if (!now || saving.value) return;
  now.done(go);
  // The next ask, if one waited, keeps the dialog up.
  if (!asking.ask) dialog.value?.close();
}

/** Esc: Cancel, nothing lost. */
function onCancel(event: Event): void {
  event.preventDefault();
  finish(false);
}

async function save(): Promise<void> {
  const now = ask.value;
  if (!now || saving.value) return;
  saving.value = true;
  const left = await saveAll(now.list);
  saving.value = false;
  if (ask.value !== now) return;
  if (!left.length) return finish(true);
  // Those written are done with; the others stay, each with why.
  failed.value = new Map(left.map((buffer) => [buffer, buffer.conflict ? "changed" : (buffer.error ?? "failed")]));
}

/* ---------- a quit held by the core ---------- */

let unlisten: UnlistenFn | null = null;
let gone = false;
let quitting = false;

async function quitAsked(stage: QuitStage): Promise<void> {
  // Heard: the core waits for the answer however long it takes, even while another question
  // (a tab's, a window's) is still up before this one.
  void api.filesUnsavedShown().catch(() => undefined);
  if (quitting) return;
  quitting = true;
  const go = await settleForQuit(stage);
  quitting = false;
  void api.filesQuitAnswer(go).catch(() => undefined);
}

onMounted(async () => {
  const stop = await getCurrentWindow().listen<QuitStage | null>("files-unsaved-ask", (event) => void quitAsked(event.payload ?? "all"));
  if (gone) return stop();
  unlisten = stop;
});

onBeforeUnmount(() => {
  gone = true;
  unlisten?.();
});
</script>

<template>
  <dialog v-if="ask" ref="dialog" data-hroot="dialog" data-modal data-h="pane" data-cut="8 8 8 8" data-z="86" :class="['unsaved-dialog', { wide: !one }]" :aria-label="title" @cancel="onCancel" @pointerdown="backdrop.down" @click="backdrop.click">
    <div class="body">
      <div class="title">{{ title }}</div>
      <p class="text">{{ t(one ? "files.edit.ask.lostOne" : "files.edit.ask.lostMany") }}</p>
      <ul v-if="!one || failed.size" class="list">
        <li v-for="buffer in ask.list" :key="`${buffer.project}\n${buffer.file}`" :class="{ done: !buffer.dirty }">
          <FileIcon :path="buffer.file" class="fico" />
          <span class="name">{{ fileName(buffer) }}</span>
          <span class="dir">{{ projects ? `${projectName(buffer.project)}${folder(buffer) ? ` · ${folder(buffer)}` : ""}` : folder(buffer) }}</span>
          <span v-if="failed.get(buffer)" class="why">{{ t(REASONS[failed.get(buffer)!]) }}</span>
        </li>
      </ul>
      <div class="actions">
        <button type="button" class="control" data-h="btn" :disabled="saving" @click="finish(true)">{{ t(one ? "files.edit.ask.dontSave" : "files.edit.ask.saveNone") }}</button>
        <span class="grow"></span>
        <button type="button" class="control" data-h="btn" :disabled="saving" @click="finish(false)">{{ t("common.cancel") }}</button>
        <button ref="saveButton" type="button" class="control" data-h="btn" data-primary :disabled="saving" @click="save">{{ t(one ? "common.save" : "files.edit.ask.saveAll") }}</button>
      </div>
    </div>
  </dialog>
</template>

<style scoped src="../dialog.css"></style>
<style scoped>
.unsaved-dialog {
  width: 380px;
  max-width: calc(100vw - 32px);
  padding: 0;
  font-size: 13px;
}

.unsaved-dialog.wide {
  width: 460px;
}

.unsaved-dialog[open] {
  animation: pop 0.16s ease-out;
}

.body {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 18px 20px 16px;
}

.title {
  font-size: 15px;
  font-weight: 600;
  overflow-wrap: anywhere;
}

.text {
  margin: 0;
  font-size: 12px;
  color: var(--faint);
}

.list {
  display: flex;
  flex-direction: column;
  gap: 2px;
  max-height: 220px;
  margin: 0;
  padding: 4px 0;
  overflow-y: auto;
  list-style: none;
}

.list li {
  display: flex;
  align-items: center;
  gap: 7px;
  min-height: 24px;
  font-size: 12.5px;
  color: var(--text);
}

.list li.done {
  opacity: 0.5;
}

.name {
  flex-shrink: 0;
}

.dir {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 11.5px;
  color: var(--text-faint);
}

.why {
  margin-left: auto;
  flex-shrink: 0;
  font-size: 11.5px;
  color: var(--bad-text);
}

/* The reason reads as the strip's does after "Not saved:"; standing alone it starts a sentence. */
.why::first-letter {
  text-transform: uppercase;
}

.actions {
  display: flex;
  gap: 8px;
  margin-top: 6px;
}

.grow {
  flex: 1;
}

.control {
  display: inline-flex;
  align-items: center;
  gap: 7px;
  height: 30px;
  padding: 0 12px;
  font-size: 13px;
}

@keyframes pop {
  from {
    opacity: 0;
    transform: translateY(6px) scale(0.98);
  }
}

@media (prefers-reduced-motion: reduce) {
  .unsaved-dialog[open] {
    animation: none;
  }
}
</style>
