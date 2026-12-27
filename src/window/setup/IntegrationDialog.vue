<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from "vue";

import { forgetClickUpLists } from "../../lib/clickup";
import { useBackdropClose } from "../../lib/dialog";
import { integrationName, integrationSwitch, turnIntegration } from "../../lib/integrationSwitch";
import type { IntegrationId } from "../../lib/integrations";
import CalendarPart from "../settings/CalendarPart.vue";
import ClickUpPart from "../settings/ClickUpPart.vue";
import CodeHostPart from "../settings/CodeHostPart.vue";
import GoogleChatPart from "../settings/GoogleChatPart.vue";
import MailPart from "../settings/MailPart.vue";

/**
 * The first run's step "Asistan ve entegrasyonlar": a row's integration on a pane of its own over
 * the step, not the whole of Settings. The pane is that integration's part of Settings ›
 * Integrations as it is there (the same component, its own reads and commands), and its switch,
 * which Settings keeps on the integration's row, stands at the end of the part's head (scrolling
 * with it) while there is something to switch. Esc or a click beside it closes it; ClickUp's
 * lists, read while it was up, go with it as they go when Settings closes.
 */
const props = defineProps<{ id: IntegrationId }>();
const emit = defineEmits<{ close: [] }>();

const dialog = ref<HTMLDialogElement | null>(null);
const backdrop = useBackdropClose(dialog);

const name = computed(() => integrationName(props.id));
/** The switch, none while there is nothing to switch (a token not given yet: the part asks for it). */
const on = computed(() => integrationSwitch(props.id));
const turning = ref(false);

async function turn(event: Event): Promise<void> {
  const input = event.target as HTMLInputElement;
  const want = input.checked;
  turning.value = true;
  try {
    await turnIntegration[props.id]?.(want);
  } catch {
    // Not turned: the switch goes back to where the integration stands.
    input.checked = !want;
  } finally {
    turning.value = false;
  }
}

onMounted(() => dialog.value?.showModal());
onBeforeUnmount(forgetClickUpLists);
</script>

<template>
  <dialog
    ref="dialog"
    data-h="pane"
    data-hroot="dialog"
    data-modal
    data-cut="8 8 8 8"
    class="integration"
    :aria-label="name"
    @close="emit('close')"
    @pointerdown="backdrop.down"
    @click="backdrop.click"
    @change.stop
  >
    <div class="room fadey" data-hclip>
      <div class="part">
        <!-- The switch on the head's line, scrolling with it as the head does. -->
        <span v-if="on !== null" class="switch">
          <input type="checkbox" role="switch" data-h="switch" :checked="on" :disabled="turning" :aria-label="name" @change="turn" />
        </span>
        <CodeHostPart v-if="id === 'bitbucket' || id === 'github'" :host="id" />
        <ClickUpPart v-else-if="id === 'clickup'" />
        <CalendarPart v-else-if="id === 'calendar'" />
        <MailPart v-else-if="id === 'mail'" />
        <GoogleChatPart v-else />
      </div>
    </div>
  </dialog>
</template>

<style scoped src="../dialog.css"></style>
<style scoped>
/* As Settings › Integrations' pane of a part (`.ag-part.own`, `.ag-in.own`, `.agent-part.own`). */
.integration {
  width: 560px;
  max-width: calc(100vw - 48px);
  max-height: min(680px, calc(100vh - 64px));
  padding: 0;
  display: flex;
  flex-direction: column;
  overflow: visible;
  font-size: 13px;
}

.integration:not([open]) {
  display: none;
}

.integration[open] {
  animation: pop 0.16s ease-out;
}

.integration:focus-visible {
  outline: none;
}

.room {
  flex: 1 1 auto;
  min-height: 0;
  padding: 18px 22px 16px;
  overflow-x: hidden;
  overflow-y: auto;
  overscroll-behavior: contain;
}

/* Its words fade out at the room's edges as they scroll past them, as in Settings. */
.room.fadey {
  -webkit-mask-image: linear-gradient(
    180deg,
    transparent 0,
    #000 10px,
    #000 calc(100% - 18px),
    transparent 100%
  );
  mask-image: linear-gradient(
    180deg,
    transparent 0,
    #000 10px,
    #000 calc(100% - 18px),
    transparent 100%
  );
}

.part {
  position: relative;
  display: flex;
  flex-direction: column;
}

.part > * {
  flex-shrink: 0;
}

.part :deep(.part-label) {
  margin: 18px 0 4px;
}

/* The head's words keep clear of the switch beside them. */
.part :deep(.agent-head) {
  padding-right: 52px;
}

@keyframes pop {
  from {
    opacity: 0;
    transform: translateY(6px) scale(0.98);
  }
}

@media (prefers-reduced-motion: reduce) {
  .integration[open] {
    animation: none;
  }
}

/* The switch at the head's right end, on its middle line (its mark and two lines): part of the
   head's row, so it scrolls away with the head and never stands over what comes after it. */
.switch {
  position: absolute;
  top: 0;
  right: 0;
  height: 40px;
  display: flex;
  align-items: center;
}
</style>
