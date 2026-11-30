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
  <dialog data-h="pane" data-hroot="dialog" data-modal data-z="84" ref="dialog" class="dialog" :aria-label="t('terminal.renameName', { name })" @close="emit('close')" @pointerdown="backdrop.down" @click="backdrop.click">
    <form class="body" @submit.prevent="submit">
      <div class="head">
        <div class="title">{{ t("terminal.renameName", { name }) }}</div>
        <div class="project">{{ projectName }}</div>
      </div>
      <label class="field">
        {{ t("command.name") }}
        <input data-h="field" ref="input" v-model="draft" maxlength="200" spellcheck="false" />
      </label>
      <div class="actions">
        <button type="button" data-h="btn" class="control" @click="cancel">{{ t("common.cancel") }}</button>
        <button type="submit" data-h="btn" data-primary class="control primary">{{ t("common.save") }}</button>
      </div>
    </form>
  </dialog>
</template>

<style scoped src="./dialog.css"></style>
<style scoped>
/* The same look as the command dialog, smaller. */
.dialog {
  width: 360px;
  max-width: calc(100vw - 32px);
  padding: 0;
  color: var(--ink);
  font-size: 13px;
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
  color: var(--muted);
}

.field {
  display: flex;
  flex-direction: column;
  gap: 4px;
  font-size: 12px;
  color: var(--soft);
}

.actions {
  display: flex;
  justify-content: flex-end;
  gap: 8px;
  margin-top: 4px;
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
