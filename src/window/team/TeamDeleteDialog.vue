<script setup lang="ts">
import { onMounted, ref } from "vue";

import Icon from "../../components/Icon.vue";
import { useBackdropClose } from "../../lib/dialog";
import { openUnfocused, useReturnFocus } from "../../lib/dialogFocus";
import { t } from "../../lib/i18n";
import type { Team } from "../../lib/types";

/** Asks before a team goes: Delete deletes it (its projects stay listed), Esc, Cancel or a click
 * outside keeps it. */
defineProps<{ team: Team }>();
const emit = defineEmits<{ remove: []; close: [] }>();

const dialog = ref<HTMLDialogElement | null>(null);
const backdrop = useBackdropClose(dialog);
useReturnFocus();
const cancelButton = ref<HTMLButtonElement | null>(null);

onMounted(() => {
  // Keeping it is the safe answer, and the one Return gives.
  openUnfocused(dialog.value, () => cancelButton.value);
});

function remove(): void {
  emit("remove");
  dialog.value?.close();
}
</script>

<template>
  <dialog data-hroot="dialog" data-modal data-h="pane" data-cut="8 8 8 8" ref="dialog" class="delete-dialog" :aria-label="t('team.delete.title')" @close="emit('close')" @pointerdown="backdrop.down" @click="backdrop.click">
    <div class="dd-body">
      <div class="dd-head">
        <div class="dd-title">{{ t("team.delete.title") }}</div>
        <div class="dd-team">{{ team.name }}</div>
      </div>
      <p class="dd-text">{{ t("team.delete.body") }}</p>
      <div class="dd-actions">
        <button ref="cancelButton" type="button" class="dd-control" data-h="btn" @click="dialog?.close()">{{ t("common.cancel") }}</button>
        <button type="button" class="dd-control danger" data-h="btn" data-primary data-tone="bad" @click="remove">
          <Icon name="trash" :size="12" />{{ t("common.delete") }}
        </button>
      </div>
    </div>
  </dialog>
</template>

<style scoped src="../dialog.css"></style>
<style scoped>
/* The same look as the board's delete dialog: the kit's pane (its cut corners and glass), drawn by the
   kit or, without WebGL, hud.css's CSS glass. */
.delete-dialog {
  width: 360px;
  max-width: calc(100vw - 32px);
  padding: 0;
  font-size: 13px;
}

.delete-dialog[open] {
  animation: dd-pop 0.16s ease-out;
}

.dd-body {
  padding: 18px 20px 16px;
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.dd-head {
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.dd-title {
  font-size: 15px;
  font-weight: 600;
}

.dd-team {
  color: var(--muted);
  overflow-wrap: anywhere;
}

.dd-text {
  margin: 0;
  font-size: 12px;
  color: var(--faint);
}

.dd-actions {
  display: flex;
  justify-content: flex-end;
  gap: 8px;
  margin-top: 6px;
}

.dd-control {
  display: inline-flex;
  align-items: center;
  gap: 7px;
  height: 30px;
  padding: 0 12px;
  font-size: 13px;
  color: var(--soft);
}

.dd-control:hover {
  color: var(--lit);
}

.dd-control.danger {
  color: var(--bad-text);
}

@keyframes dd-pop {
  from {
    opacity: 0;
    transform: translateY(6px) scale(0.98);
  }
}

@media (prefers-reduced-motion: reduce) {
  .delete-dialog[open] {
    animation: none;
  }
}
</style>
