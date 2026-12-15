<script setup lang="ts">
import { computed, onMounted, ref } from "vue";

import Spinner from "../../components/Spinner.vue";
import { accountName } from "../../lib/accounts";
import { useBackdropClose } from "../../lib/dialog";
import { openUnfocused, useReturnFocus } from "../../lib/dialogFocus";
import { t } from "../../lib/i18n";
import { api } from "../../lib/store";
import type { AccountUses, Agent, ClaudeAccount } from "../../lib/types";

/** Asks before an added account goes: Remove takes back what Pitwall added to its folder (the
 * folder and its sign-in stay); Esc, Cancel or a click outside keeps it. `agent`: whose account
 * (none: Claude's). */
const props = defineProps<{ account: ClaudeAccount; agent?: Agent }>();
const emit = defineEmits<{ close: [] }>();

const dialog = ref<HTMLDialogElement | null>(null);
const backdrop = useBackdropClose(dialog);
useReturnFocus();
const cancelButton = ref<HTMLButtonElement | null>(null);
const busy = ref(false);
const error = ref("");

/** What runs with the account (Delta, the laps' jobs): told before it goes, since each goes on with
 * the main account once it is removed (core/assistant.rs: `account_gone`). Nothing is removed until
 * it is known. */
const uses = ref<AccountUses | null>(null);
const usedBy = computed(() => {
  const now = uses.value;
  if (!now) return [];
  return [...(now.assistant ? [t("accounts.remove.usesDelta")] : []), ...now.laps.map((name) => t("accounts.remove.usesLap", { name }))];
});

onMounted(() => {
  // Keeping it is the safe answer, and the one Return gives.
  openUnfocused(dialog.value, () => cancelButton.value);
  void api
    .accountUses(props.account.id, props.agent ?? "claude")
    .then((found) => (uses.value = found))
    .catch((reason) => (error.value = String(reason)));
});

async function remove(): Promise<void> {
  if (busy.value || !uses.value) return;
  busy.value = true;
  error.value = "";
  try {
    await (props.agent && props.agent !== "claude" ? api.agentAccountRemove(props.agent, props.account.id) : api.accountRemove(props.account.id));
    dialog.value?.close();
  } catch (reason) {
    error.value = String(reason);
  } finally {
    busy.value = false;
  }
}

/** While the core takes back what it added nothing closes it. */
function onCancel(event: Event): void {
  if (busy.value) event.preventDefault();
}

function onBackdrop(event: MouseEvent): void {
  if (!busy.value) backdrop.click(event);
}
</script>

<template>
  <dialog
    data-h="pane"
    data-hroot="dialog"
    data-modal
    data-z="84"
    ref="dialog"
    class="remove"
    :aria-label="t('accounts.remove.title', { name: accountName(account) })"
    @cancel="onCancel"
    @close="emit('close')"
    @pointerdown="backdrop.down"
    @click="onBackdrop"
  >
    <div class="body">
      <div class="title">{{ t("accounts.remove.title", { name: accountName(account) }) }}</div>
      <p class="text">{{ t("accounts.remove.body") }}</p>
      <!-- What runs with it, which goes on with the main account. -->
      <div v-if="usedBy.length" class="uses" data-h="pane" data-plain data-cut="6 6 6 6">
        <p class="uses-head">{{ t("accounts.remove.usesHead", { count: usedBy.length }) }}</p>
        <ul class="uses-list">
          <li v-for="line in usedBy" :key="line">{{ line }}</li>
        </ul>
      </div>
      <p v-if="error" class="error" role="alert">{{ error }}</p>
      <div class="actions">
        <button ref="cancelButton" type="button" data-h="btn" class="control" :disabled="busy" @click="dialog?.close()">{{ t("common.cancel") }}</button>
        <button type="button" data-h="btn" data-tone="bad" class="control danger" :disabled="busy || !uses" :aria-busy="busy" @click="remove">
          <span :class="{ hidden: busy }">{{ t("accounts.remove.confirm") }}</span>
          <Spinner v-if="busy" class="over" :size="12" />
        </button>
      </div>
    </div>
  </dialog>
</template>

<style scoped src="../dialog.css"></style>
<style scoped>
/* The same look as the team's delete dialog. */
.remove {
  width: 360px;
  max-width: calc(100vw - 32px);
  padding: 0;
  color: var(--ink);
  font-size: 13px;
}

.remove[open] {
  animation: pop 0.16s ease-out;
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

.uses {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 10px 12px;
}

.uses-head {
  margin: 0;
  font-size: 12.5px;
  line-height: 1.45;
  color: var(--ink);
}

.uses-list {
  margin: 0;
  padding-left: 16px;
  font-size: 12.5px;
  line-height: 1.5;
  color: var(--muted);
}

.error {
  margin: 0;
  font-size: 12px;
  line-height: 1.5;
  color: var(--bad-text);
  overflow-wrap: anywhere;
}

.actions {
  display: flex;
  justify-content: flex-end;
  gap: 8px;
  margin-top: 6px;
}

/* A busy button's label stays, unseen, under its spinner: the button never changes width. */
.hidden {
  visibility: hidden;
}

.over {
  position: absolute;
  inset: 0;
  margin: auto;
}

@keyframes pop {
  from {
    opacity: 0;
    transform: translateY(6px) scale(0.98);
  }
}

@media (prefers-reduced-motion: reduce) {
  .remove[open] {
    animation: none;
  }
}
</style>
