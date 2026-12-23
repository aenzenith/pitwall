<script setup lang="ts">
import { computed, onMounted, ref } from "vue";

import { useBackdropClose } from "../lib/dialog";
import { useReturnFocus } from "../lib/dialogFocus";
import { t } from "../lib/i18n";
import { isWindows } from "../lib/platform";
import type { CustomCommand } from "../lib/types";

/** `running`: the command being edited runs right now; changes reach it on its next run. */
const props = defineProps<{ command: CustomCommand | null; running?: boolean; projectName: string }>();
const emit = defineEmits<{ save: [command: CustomCommand]; close: [] }>();

const dialog = ref<HTMLDialogElement | null>(null);
const backdrop = useBackdropClose(dialog);
useReturnFocus();
const nameInput = ref<HTMLInputElement | null>(null);
const draft = ref<CustomCommand>(props.command ? { ...props.command } : { id: "", name: "", command: "", keepRunning: false, confirm: false, withServer: false });
const error = ref("");
const title = computed(() => t(props.command ? "command.editTitle" : "command.newTitle"));

onMounted(() => {
  dialog.value?.showModal();
  nameInput.value?.focus();
});

function submit(): void {
  const name = draft.value.name.trim();
  const command = draft.value.command.trim();

  if (!name || !command) {
    error.value = t("command.missing");
    return;
  }

  emit("save", { ...draft.value, name, command });
}

/** Esc, Cancel and a click outside all end here, through the dialog's own close event. */
function cancel(): void {
  dialog.value?.close();
}
</script>

<template>
  <dialog data-h="pane" data-hroot="dialog" data-modal ref="dialog" class="dialog" :aria-label="title" @close="emit('close')" @pointerdown="backdrop.down" @click="backdrop.click">
    <form class="body" @submit.prevent="submit">
      <div class="head">
        <div class="title">{{ title }}</div>
        <div class="project">{{ projectName }}</div>
      </div>
      <label class="field">{{ t("command.name") }} <input data-h="field" ref="nameInput" v-model="draft.name" :placeholder="t('command.namePlaceholder')" spellcheck="false" /></label>
      <label class="field">{{ t("command.command") }} <input data-h="field" v-model="draft.command" class="mono" placeholder="php artisan queue:work" spellcheck="false" /></label>
      <div class="checks">
        <label class="check"><input data-h="check" v-model="draft.keepRunning" type="checkbox" /> {{ t("command.keepRunning") }}</label>
        <label class="check"><input data-h="check" v-model="draft.confirm" type="checkbox" /> {{ t("command.confirm") }}</label>
        <label class="check"><input data-h="check" v-model="draft.withServer" type="checkbox" /> {{ t("command.withServer") }}</label>
      </div>
      <p v-if="error" class="error">{{ error }}</p>
      <p v-if="running" class="note">{{ t("command.runningNote") }}</p>
      <p class="hint">{{ t(isWindows ? "command.hint.windows" : "command.hint") }}</p>
      <div class="actions">
        <button type="button" data-h="btn" class="control" @click="cancel">{{ t("common.cancel") }}</button>
        <button type="submit" data-h="btn" data-primary class="control primary">{{ t(command ? "common.save" : "command.add") }}</button>
      </div>
    </form>
  </dialog>
</template>

<style scoped src="./dialog.css"></style>
<style scoped>
.dialog {
  width: 440px;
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
  margin-bottom: 2px;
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

.checks {
  display: flex;
  flex-direction: column;
  gap: 8px;
  margin-top: 2px;
}

.check {
  display: flex;
  align-items: center;
  gap: 8px;
}

.error {
  margin: 0;
  font-size: 12px;
  color: var(--bad-text);
}

.note {
  margin: 0;
  font-size: 12px;
  color: var(--claude-text);
}

.hint {
  margin: 0;
  font-size: 12px;
  line-height: 1.5;
  color: var(--muted);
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
</style>
