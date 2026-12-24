<script setup lang="ts">
import { computed, onMounted, ref } from "vue";

import { useBackdropClose } from "../../lib/dialog";
import { openUnfocused, useReturnFocus } from "../../lib/dialogFocus";
import { diskSize, wayText } from "../../lib/disk";
import { t } from "../../lib/i18n";
import type { DiskFolder } from "../../lib/types";

/**
 * Asks before folders are deleted for good: each one, what it takes and how it comes back. What
 * is confirmed is what is shown (`folders`, as they stood when it opened); the core checks every
 * one again before it goes. Esc, Cancel or a click outside deletes nothing.
 */
const props = defineProps<{ folders: DiskFolder[] }>();
const emit = defineEmits<{ clean: [folders: DiskFolder[]]; close: [] }>();

const dialog = ref<HTMLDialogElement | null>(null);
const backdrop = useBackdropClose(dialog);
useReturnFocus();
const cancelButton = ref<HTMLButtonElement | null>(null);

const folders = computed(() => [...props.folders].sort((a, b) => (b.size ?? 0) - (a.size ?? 0)));
const size = computed(() => diskSize(folders.value.reduce((all, folder) => all + (folder.size ?? 0), 0)));
const title = computed(() => t("deps.disk.confirm", { count: new Set(folders.value.map((folder) => folder.project)).size, size: size.value }));

// Deleting nothing is the safe answer, and the one Return gives.
onMounted(() => openUnfocused(dialog.value, () => cancelButton.value));

function clean(): void {
  emit("clean", folders.value);
  dialog.value?.close();
}
</script>

<template>
  <dialog ref="dialog" class="clean-dialog" data-h="pane" data-hroot="dialog" data-modal :aria-label="title" @close="emit('close')" @pointerdown="backdrop.down" @click="backdrop.click">
    <div class="body">
      <div class="title">{{ title }}</div>
      <ul class="folders" data-hclip>
        <li v-for="folder in folders" :key="folder.id">
          <span class="words">
            <span class="name"><b>{{ folder.name }}</b><code :title="folder.path">{{ folder.folder }}</code></span>
            <span class="way">{{ wayText([folder]) }}</span>
          </span>
          <span class="size">{{ diskSize(folder.size ?? 0) }}</span>
        </li>
      </ul>
      <p class="note">{{ t("deps.disk.confirmNote") }}</p>
      <div class="actions">
        <button ref="cancelButton" type="button" class="control" data-h="btn" @click="dialog?.close()">{{ t("common.cancel") }}</button>
        <button type="button" class="control" data-h="btn" data-tone="bad" @click="clean">{{ t("deps.disk.confirmYes", { size }) }}</button>
      </div>
    </div>
  </dialog>
</template>

<style scoped src="../dialog.css"></style>

<style scoped>
.clean-dialog {
  width: 560px;
  max-width: calc(100vw - 32px);
  max-height: calc(100vh - 64px);
  padding: 0;
  font-size: 13px;
  overflow: hidden;
}

.clean-dialog[open] {
  display: flex;
  animation: clean-pop 0.16s ease-out;
}

.body {
  flex: 1 1 auto;
  min-width: 0;
  min-height: 0;
  display: flex;
  flex-direction: column;
  gap: 12px;
  padding: 18px 20px 16px;
}

.title {
  flex-shrink: 0;
  font-size: 15px;
  font-weight: 600;
}

.folders {
  flex: 0 1 auto;
  min-height: 60px;
  margin: 0;
  padding: 0;
  overflow-y: auto;
  list-style: none;
}

.folders li {
  display: flex;
  align-items: center;
  gap: 16px;
  padding: 8px 2px;
}

.folders li + li {
  border-top: 1px solid var(--line-inset);
}

.words {
  flex: 1 1 auto;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.name {
  display: flex;
  align-items: baseline;
  gap: 8px;
  min-width: 0;
}

.name b {
  flex-shrink: 0;
  max-width: 60%;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-weight: 550;
}

.name code {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-family: var(--font-mono);
  font-size: 11.5px;
  color: var(--text-muted);
}

.way,
.note {
  font-size: 12px;
  line-height: 1.5;
  color: var(--text-subtle);
}

.note {
  flex-shrink: 0;
  margin: 0;
  color: var(--text-muted);
}

.size {
  flex-shrink: 0;
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
}

.actions {
  flex-shrink: 0;
  display: flex;
  justify-content: flex-end;
  gap: 8px;
  margin-top: 4px;
}

.control {
  height: 30px;
  padding: 0 12px;
  font-size: 13px;
}

@keyframes clean-pop {
  from {
    opacity: 0;
    transform: translateY(6px) scale(0.98);
  }
}

@media (prefers-reduced-motion: reduce) {
  .clean-dialog[open] {
    animation: none;
  }
}
</style>
