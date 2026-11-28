<script setup lang="ts">
import { onMounted, ref } from "vue";

import { useBackdropClose } from "../lib/dialog";
import { useReturnFocus } from "../lib/dialogFocus";
import { t } from "../lib/i18n";

/** Renames a terminal tab (or a Claude account, Settings › Claude): opens with the name selected,
 * Enter saves, Esc or a click outside cancels. `projectName`: the line under the title (an
 * account's folder). `clearable`: an empty name is saved too (the main account's goes back to its
 * default). */
const props = defineProps<{ name: string; projectName: string; clearable?: boolean }>();
const emit = defineEmits<{ save: [name: string]; close: [] }>();

const dialog = ref<HTMLDialogElement | null>(null);
const backdrop = useBackdropClose(dialog);
useReturnFocus();
const input = ref<HTMLInputElement | null>(null);
const draft = ref(props.name);

onMounted(() => {
  dialog.value?.showModal();
  input.value?.focus();
  input.value?.select();
});

/** An empty name keeps the old one, unless it may be cleared. */
function submit(): void {
  const name = draft.value.trim();
  if ((name || props.clearable) && name !== props.name) emit("save", name);
  dialog.value?.close();
}

/** Esc, Cancel and a click outside all end here, through the dialog's own close event. */
function cancel(): void {
  dialog.value?.close();
}
</script>

<template>
  <dialog ref="dialog" class="dialog" :aria-label="t('terminal.renameName', { name })" @close="emit('close')" @pointerdown="backdrop.down" @click="backdrop.click">
    <form class="body" @submit.prevent="submit">
      <div class="head">
        <div class="title">{{ t("terminal.renameName", { name }) }}</div>
        <div class="project">{{ projectName }}</div>
      </div>
      <label class="field">
        {{ t("command.name") }}
        <input ref="input" v-model="draft" maxlength="200" spellcheck="false" />
      </label>
      <div class="actions">
        <button type="button" class="control" @click="cancel">{{ t("common.cancel") }}</button>
        <button type="submit" class="control primary">{{ t("common.save") }}</button>
      </div>
    </form>
  </dialog>
</template>

<style scoped>
/* The same look as the command dialog, smaller. */
.dialog {
  width: 360px;
  max-width: calc(100vw - 32px);
  padding: 0;
  border: 1px solid var(--line-dialog);
  border-radius: 12px;
  background: var(--bg-dialog);
  -webkit-backdrop-filter: var(--glass-blur-strong);
  backdrop-filter: var(--glass-blur-strong);
  color: var(--text);
  font-size: 13px;
  box-shadow: var(--shadow-dialog);
}

.dialog[open] {
  animation: pop 0.16s ease-out;
}

.body {
  padding: 18px 20px 16px;
  display: flex;
  flex-direction: column;
  gap: 12px;
}

.head {
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.title {
  font-size: 15px;
  font-weight: 600;
}

.project {
  font-family: var(--font-mono);
  font-size: 12px;
  color: var(--text-subtle);
}

.field {
  display: flex;
  flex-direction: column;
  gap: 4px;
  font-size: 12px;
  color: var(--text-muted);
}

.field input {
  height: 30px;
  padding: 0 10px;
  border: 1px solid var(--line-strong);
  border-radius: var(--radius-control);
  background: var(--bg-input);
  color: var(--text);
  font: inherit;
  font-size: 13px;
}

.actions {
  display: flex;
  justify-content: flex-end;
  gap: 8px;
  margin-top: 4px;
}

.control {
  height: 30px;
  padding: 0 12px;
  border: 1px solid var(--line-strong);
  border-radius: var(--radius-control);
  background: var(--bg-control);
  font-size: 13px;
}

.control:hover {
  background: var(--bg-control-hover);
}

.control.primary {
  background: var(--btn-primary-bg);
  border-color: var(--btn-primary-line);
  color: var(--btn-primary-text);
}

.control.primary:hover {
  background: var(--btn-primary-hover);
}

@keyframes pop {
  from {
    opacity: 0;
    transform: translateY(6px) scale(0.98);
  }
}

@media (prefers-reduced-motion: reduce) {
  .dialog[open] {
    animation: none;
  }
}
</style>
