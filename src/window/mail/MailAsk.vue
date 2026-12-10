<script setup lang="ts">
// A question before something goes (a draft not saved, an account, the conversation bonds): its
// words and its answers, the safe one given by Return. It opens with nothing focused; Esc, a click
// outside or the safe answer keeps everything as it was.
import { onMounted, ref } from "vue";

import { useBackdropClose } from "../../lib/dialog";
import { openUnfocused, useReturnFocus } from "../../lib/dialogFocus";

export type AskButton = { id: string; label: string; tone?: "primary" | "danger" };

const props = defineProps<{ title: string; text?: string; buttons: AskButton[]; safe: string }>();
const emit = defineEmits<{ answer: [id: string] }>();

const dialog = ref<HTMLDialogElement | null>(null);
const backdrop = useBackdropClose(dialog);
useReturnFocus();
const refs: Array<HTMLButtonElement | null> = [];
let answered = false;

function answer(id: string): void {
  if (answered) return;
  answered = true;
  emit("answer", id);
  dialog.value?.close();
}

onMounted(() => {
  openUnfocused(dialog.value, () => refs[props.buttons.findIndex((button) => button.id === props.safe)] ?? null);
});
</script>

<template>
  <dialog
    ref="dialog"
    data-h="pane"
    data-hroot="dialog"
    data-modal
    data-z="86"
    class="mask"
    :aria-label="title"
    @close="answer(safe)"
    @pointerdown="backdrop.down"
    @click="backdrop.click"
  >
    <div class="body">
      <div class="title">{{ title }}</div>
      <p v-if="text" class="text">{{ text }}</p>
      <div class="actions">
        <button
          v-for="(button, at) in buttons"
          :key="button.id"
          :ref="(el) => (refs[at] = el as HTMLButtonElement | null)"
          type="button"
          data-h="btn"
          :data-primary="button.tone === 'primary' ? '' : undefined"
          :data-tone="button.tone === 'danger' ? 'bad' : undefined"
          :class="['control', { danger: button.tone === 'danger', primary: button.tone === 'primary' }]"
          @click="answer(button.id)"
        >
          {{ button.label }}
        </button>
      </div>
    </div>
  </dialog>
</template>

<style scoped src="../dialog.css"></style>
<style scoped>
.mask {
  width: 380px;
  max-width: calc(100vw - 32px);
  padding: 0;
  color: var(--ink);
  font-size: 13px;
}
.mask[open] {
  animation: pop 0.16s ease-out;
}
.mask:focus-visible {
  outline: none;
}
.body {
  padding: 18px 20px 16px;
  display: flex;
  flex-direction: column;
  gap: 10px;
}
.title {
  font-size: 15px;
  font-weight: 600;
  overflow-wrap: anywhere;
}
.text {
  margin: 0;
  line-height: 1.5;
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
  .mask[open] {
    animation: none;
  }
}
</style>
