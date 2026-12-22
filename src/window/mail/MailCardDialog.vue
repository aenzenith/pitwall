<script setup lang="ts">
// "Karta çevir": the mail as a card in a project's "Up next", its title the mail's subject. The
// mail's text goes into the card's note only when the box is ticked; the card stays bound to the
// mail (`Card.mail`), and travels with it. "Karta çevir ve ver" gives it at once to the project's
// agent, as the board's button does.
import { computed, onMounted, ref } from "vue";

import AgentMark from "../../components/AgentMark.vue";
import KitSelect, { type KitOption } from "../../components/KitSelect.vue";
import Spinner from "../../components/Spinner.vue";
import { useBackdropClose } from "../../lib/dialog";
import { openUnfocused, useReturnFocus } from "../../lib/dialogFocus";
import { t } from "../../lib/i18n";
import { agentKey } from "../../lib/format";
import { problemText } from "../../lib/mail";
import { panelMeasure } from "../../lib/panel";
import { projectAgent } from "../../lib/start";
import { api, snapshot } from "../../lib/store";
import type { Card, MailItem } from "../../lib/types";

const props = defineProps<{ item: MailItem; give?: boolean }>();
const emit = defineEmits<{ close: []; made: [card: Card, path: string] }>();

const dialog = ref<HTMLDialogElement | null>(null);
const backdrop = useBackdropClose(dialog);
useReturnFocus();
const makeButton = ref<HTMLButtonElement | null>(null);

const path = ref<string | null>(props.item.project ?? null);
const withText = ref(false);
const busy = ref(false);
const error = ref("");

/** The agent the card goes to: the picked project's. */
const agent = computed(() => projectAgent(snapshot.value?.projects.find((project) => project.path === path.value) ?? null));
const title = computed(() => (props.give ? t(agentKey("mail.agent.cardGive", agent.value)) : t("mail.card.title")));
/** The card was made and the give failed: only Close is left. */
const made = ref(false);

const options = computed<KitOption[]>(() => (snapshot.value?.projects ?? []).map((project) => ({ value: project.path, label: project.name })));

async function make(): Promise<void> {
  if (busy.value || !path.value) return;
  busy.value = true;
  error.value = "";
  const where = path.value;
  let card: Card | null = null;
  try {
    card = await api.mailCard(props.item.id, where, withText.value);
    emit("made", card, where);
    if (props.give) await api.boardGive(card.id, "new", panelMeasure.size());
    dialog.value?.close();
  } catch (reason) {
    if (card) {
      made.value = true;
      error.value = t(agentKey("mail.card.giveFailed", agent.value));
    } else error.value = problemText(reason);
  } finally {
    busy.value = false;
  }
}

function onCancel(event: Event): void {
  if (busy.value) event.preventDefault();
}

function onBackdrop(event: MouseEvent): void {
  if (!busy.value) backdrop.click(event);
}

onMounted(() => openUnfocused(dialog.value, () => makeButton.value));
</script>

<template>
  <dialog
    ref="dialog"
    data-h="pane"
    data-hroot="dialog"
    data-modal
    data-z="84"
    class="mcard"
    :aria-label="title"
    @cancel="onCancel"
    @close="emit('close')"
    @pointerdown="backdrop.down"
    @click="onBackdrop"
  >
    <div class="body">
      <div class="title">{{ title }}</div>
      <div class="field">
        <span>{{ t("mail.card.cardTitle") }}</span>
        <span class="subject">{{ item.subject || t("mail.noSubject") }}</span>
      </div>
      <div class="field">
        <span>{{ t("mail.bind.project") }}</span>
        <KitSelect
          :options="options"
          :value="path"
          :label="t('mail.bind.project')"
          :placeholder="t('mail.bind.pick')"
          :search="t('mail.bind.search')"
          :empty="t('mail.bind.none')"
          :class="{ locked: busy || made }"
          @pick="path = $event"
        />
      </div>
      <label class="check">
        <input v-model="withText" type="checkbox" data-h="check" :disabled="busy || made" />
        <span>{{ t("mail.card.withText") }}</span>
      </label>
      <p v-if="error" class="error" role="alert">{{ error }}</p>
      <div class="actions">
        <button v-if="made" ref="makeButton" type="button" data-h="btn" class="control" @click="dialog?.close()">{{ t("common.close") }}</button>
        <template v-else>
          <button type="button" data-h="btn" class="control" :disabled="busy" @click="dialog?.close()">{{ t("common.cancel") }}</button>
          <button
            ref="makeButton"
            type="button"
            data-h="btn"
            data-primary
            :data-tone="give ? agent : undefined"
            :class="['control', 'primary', { tone: give }]"
            :disabled="busy || !path"
            :aria-busy="busy"
            @click="make"
          >
            <span :class="['lab', { hidden: busy }]"
              ><AgentMark v-if="give" :agent="agent" :size="12" />{{ give ? t(agentKey("mail.agent.cardGiveShort", agent)) : t("mail.card.make") }}</span
            >
            <Spinner v-if="busy" class="over" :size="12" />
          </button>
        </template>
      </div>
    </div>
  </dialog>
</template>

<style scoped src="../dialog.css"></style>
<style scoped>
.mcard {
  width: 400px;
  max-width: calc(100vw - 32px);
  padding: 0;
  color: var(--ink);
  font-size: 13px;
  overflow: visible;
}
.mcard[open] {
  animation: pop 0.16s ease-out;
}
.mcard:focus-visible {
  outline: none;
}
.body {
  padding: 18px 20px 16px;
  display: flex;
  flex-direction: column;
  gap: 12px;
}
.title {
  font-size: 15px;
  font-weight: 600;
}
.field {
  display: flex;
  flex-direction: column;
  gap: 6px;
  font-size: 12px;
  color: var(--soft);
}
.subject {
  font-size: 13px;
  color: var(--ink);
  overflow-wrap: anywhere;
}
.locked {
  pointer-events: none;
  opacity: 0.6;
}
.check {
  display: flex;
  align-items: center;
  gap: 9px;
  font-size: 12.5px;
  color: var(--soft);
  cursor: pointer;
}
.check input {
  flex-shrink: 0;
  width: 16px;
  height: 16px;
  margin: 0;
}
.error {
  margin: 0;
  font-size: 12px;
  line-height: 1.5;
  color: var(--bad-text);
}
.actions {
  display: flex;
  justify-content: flex-end;
  gap: 8px;
  margin-top: 4px;
}
.lab {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  white-space: nowrap;
}
.tone {
  color: var(--claude-soft);
}
.tone[data-tone="codex"] {
  color: var(--codex-text);
}
.tone[data-tone="antigravity"] {
  color: var(--antigravity-text);
}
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
  .mcard[open] {
    animation: none;
  }
}
</style>
