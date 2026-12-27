<script setup lang="ts">
// An agent's message that waits for a yes, over whichever page is up. It comes unasked, so it opens
// with nothing focused and Return answers nothing: what the user was typing sends no message.
// Closing it (its ×, Esc, a click outside) is a no, as its "Don't send" is: the ask goes from the
// core, and the dialog with it. One the core didn't take stays up and says why.
import { onMounted, ref } from "vue";

import { useBackdropClose } from "../../lib/dialog";
import { openUnfocused, useReturnFocus } from "../../lib/dialogFocus";
import { t } from "../../lib/i18n";
import type { GChatAsk } from "../../lib/types";
import GAsk from "./GAsk.vue";

defineProps<{ ask: GChatAsk; more: number }>();

const dialog = ref<HTMLDialogElement | null>(null);
const card = ref<InstanceType<typeof GAsk> | null>(null);
const backdrop = useBackdropClose(dialog, refuse);
useReturnFocus();
onMounted(() => {
  openUnfocused(dialog.value);
  card.value?.fit();
});
function refuse(): void {
  void card.value?.refuse();
}
/** The browser may close it on Esc whatever the page says: up again until the ask is gone. */
function closed(): void {
  if (dialog.value?.isConnected) openUnfocused(dialog.value);
  refuse();
}
</script>

<template>
  <dialog ref="dialog" data-h="pane" data-hroot="dialog" data-modal data-z="84" class="dlg" :aria-label="t('gchat.ask.waiting')" @cancel.prevent="refuse" @close="closed" @pointerdown="backdrop.down" @click="backdrop.click">
    <GAsk :key="ask.id" ref="card" over :ask="ask" :more="more" />
  </dialog>
</template>

<style scoped src="../dialog.css"></style>
<style scoped>
.dlg {
  width: 460px;
  max-width: calc(100vw - 32px);
  margin: auto;
  padding: 6px;
  color: var(--text);
}
.dlg[open] {
  animation: pop 0.16s ease-out;
}
.dlg:focus-visible {
  outline: none;
}
@keyframes pop {
  from {
    opacity: 0;
    transform: translateY(6px) scale(0.98);
  }
}
@media (prefers-reduced-motion: reduce) {
  .dlg[open] {
    animation: none;
  }
}
</style>
