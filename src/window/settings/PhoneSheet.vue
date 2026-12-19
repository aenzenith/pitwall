<script setup lang="ts">
import { onMounted, ref } from "vue";
import { useBackdropClose } from "../../lib/dialog";
import { openUnfocused, useReturnFocus } from "../../lib/dialogFocus";
defineProps<{ title: string; sub?: string }>();
const emit = defineEmits<{ close: [] }>();
const dialog = ref<HTMLDialogElement | null>(null);
const backdrop = useBackdropClose(dialog);
useReturnFocus();
onMounted(() => openUnfocused(dialog.value));
</script>
<template>
  <dialog ref="dialog" data-h="pane" data-cut="8 8 8 8" data-hroot="dialog" data-modal data-z="84" class="dialog phone-sheet" :aria-label="title" @close="emit('close')" @pointerdown="backdrop.down" @click="backdrop.click" @keydown.esc.stop>
    <div class="body">
      <div class="head">
        <div class="title">{{ title }}</div>
        <div v-if="sub" class="sub">{{ sub }}</div>
      </div>
      <slot />
    </div>
  </dialog>
</template>
<style scoped src="../backup/dialog.css"></style>
<style scoped src="../board/reset.css"></style>
<style scoped src="../dialog.css"></style>
<style scoped>
.phone-sheet { width: 420px; user-select: none; }
.phone-sheet :slotted(.text) { margin: 0; font-size: 12.5px; line-height: 1.5; color: var(--muted); }
.phone-sheet :slotted(.actions) { display: flex; justify-content: flex-end; gap: 8px; margin-top: 4px; }
</style>
