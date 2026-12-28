<script setup lang="ts">
import { computed, onMounted, ref } from "vue";

import Icon from "../../components/Icon.vue";
import { useBackdropClose } from "../../lib/dialog";
import { openUnfocused, useReturnFocus } from "../../lib/dialogFocus";
import { trash, type Buffer } from "../../lib/fileEdit";
import type { ProjectFiles } from "../../lib/explorer";
import { t } from "../../lib/i18n";
import { isMac, isWindows } from "../../lib/platform";

/** Asks before the tree's "Move to Trash": the file or folder goes to the system's Trash (the
 * Recycle Bin), from where it can be put back; its changes not saved, when it has some, go with
 * it. Esc, Cancel or a click outside keeps it. */
const props = defineProps<{ files: ProjectFiles; path: string; dir: boolean; unsaved: Buffer[] }>();
/** `gone`: it went to the Trash, told before `close`. */
const emit = defineEmits<{ close: []; gone: [] }>();

const dialog = ref<HTMLDialogElement | null>(null);
const backdrop = useBackdropClose(dialog);
useReturnFocus();
const cancelButton = ref<HTMLButtonElement | null>(null);
const busy = ref(false);
const failed = ref(false);

const name = computed(() => props.path.slice(props.path.lastIndexOf("/") + 1));
const where = isMac ? "mac" : isWindows ? "windows" : "linux";

onMounted(() => openUnfocused(dialog.value, () => cancelButton.value));

async function confirm(): Promise<void> {
  if (busy.value) return;
  busy.value = true;
  failed.value = false;
  const done = await trash(props.files, props.path);
  busy.value = false;
  if (done) {
    emit("gone");
    dialog.value?.close();
  } else failed.value = true;
}
</script>

<template>
  <dialog ref="dialog" data-hroot="dialog" data-modal data-h="pane" data-cut="8 8 8 8" data-z="84" class="trash-dialog" :aria-label="t(`files.trash.ask.${where}`, { name })" @close="emit('close')" @pointerdown="backdrop.down" @click="backdrop.click">
    <div class="body">
      <div class="head">
        <div class="title">{{ t(`files.trash.ask.${where}`, { name }) }}</div>
        <div class="path">{{ path }}</div>
      </div>
      <p class="text">{{ t(dir ? `files.trash.backFolder.${where}` : `files.trash.back.${where}`) }}</p>
      <p v-if="unsaved.length" class="text warn">{{ t("files.trash.unsaved", { count: unsaved.length }) }}</p>
      <p v-if="failed" class="text bad" role="alert">{{ t(`files.trash.failed.${where}`) }}</p>
      <div class="actions">
        <button ref="cancelButton" type="button" class="control" data-h="btn" :disabled="busy" @click="dialog?.close()">{{ t("common.cancel") }}</button>
        <button type="button" class="control danger" data-h="btn" data-primary data-tone="bad" :disabled="busy" @click="confirm">
          <Icon name="trash" :size="12" />{{ t(`files.trash.do.${where}`) }}
        </button>
      </div>
    </div>
  </dialog>
</template>

<style scoped src="../dialog.css"></style>
<style scoped>
.trash-dialog {
  width: 380px;
  max-width: calc(100vw - 32px);
  padding: 0;
  font-size: 13px;
  /* The files' layer it stands in lets every press through, and a dialog takes that from it. */
  pointer-events: auto;
}

.trash-dialog[open] {
  animation: pop 0.16s ease-out;
}

.body {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 18px 20px 16px;
}

.head {
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.title {
  font-size: 15px;
  font-weight: 600;
  overflow-wrap: anywhere;
}

.path {
  font-family: var(--font-mono);
  font-size: 12px;
  color: var(--muted);
  overflow-wrap: anywhere;
}

.text {
  margin: 0;
  font-size: 12px;
  color: var(--faint);
}

.text.warn {
  color: var(--warn-text);
}

.text.bad {
  color: var(--bad-text);
}

.actions {
  display: flex;
  justify-content: flex-end;
  gap: 8px;
  margin-top: 6px;
}

.control {
  display: inline-flex;
  align-items: center;
  gap: 7px;
  height: 30px;
  padding: 0 12px;
  font-size: 13px;
}

.control.danger {
  color: var(--bad-text);
}

@keyframes pop {
  from {
    opacity: 0;
    transform: translateY(6px) scale(0.98);
  }
}

@media (prefers-reduced-motion: reduce) {
  .trash-dialog[open] {
    animation: none;
  }
}
</style>
