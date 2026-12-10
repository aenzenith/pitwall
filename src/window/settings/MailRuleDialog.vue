<script setup lang="ts">
// A rule that binds mail to a project: by its sender, the sender's domain, a recipient (or the
// mailing list) or a word of the subject. It is kept in the project's settings and travels with them.
import { computed, onMounted, ref } from "vue";

import KitSelect, { type KitOption } from "../../components/KitSelect.vue";
import Spinner from "../../components/Spinner.vue";
import { useBackdropClose } from "../../lib/dialog";
import { useReturnFocus } from "../../lib/dialogFocus";
import { t } from "../../lib/i18n";
import { mailView, problemText } from "../../lib/mail";
import { api, snapshot } from "../../lib/store";
import type { MailRule } from "../../lib/types";

const emit = defineEmits<{ close: [] }>();

const dialog = ref<HTMLDialogElement | null>(null);
const backdrop = useBackdropClose(dialog);
useReturnFocus();
const valueInput = ref<HTMLInputElement | null>(null);

const KINDS: Array<{
  id: MailRule["kind"];
  label: "mail.rule.from" | "mail.rule.domain" | "mail.rule.to" | "mail.rule.subject";
  hint: "mail.rule.fromHint" | "mail.rule.domainHint" | "mail.rule.toHint" | "mail.rule.subjectHint";
}> = [
  { id: "from", label: "mail.rule.from", hint: "mail.rule.fromHint" },
  { id: "domain", label: "mail.rule.domain", hint: "mail.rule.domainHint" },
  { id: "to", label: "mail.rule.to", hint: "mail.rule.toHint" },
  { id: "subject", label: "mail.rule.subject", hint: "mail.rule.subjectHint" },
];

const kind = ref<MailRule["kind"]>("from");
const value = ref("");
const path = ref<string | null>(null);
const busy = ref(false);
const error = ref("");

const options = computed<KitOption[]>(() => (snapshot.value?.projects ?? []).map((project) => ({ value: project.path, label: project.name })));
const placeholder = computed(() => t(KINDS.find((each) => each.id === kind.value)?.hint ?? "mail.rule.fromHint"));

/** What is kept: an address or a domain in lower case, a word as typed. */
const cleaned = computed(() => {
  const typed = value.value.trim();
  if (kind.value === "domain") return typed.replace(/^.*@/, "").toLowerCase();
  if (kind.value === "subject") return typed;
  return typed.toLowerCase();
});

const ready = computed(() => {
  if (!path.value || !cleaned.value) return false;
  if (kind.value === "from") return /^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(cleaned.value);
  if (kind.value === "domain") return /^[^\s@]+\.[^\s@]+$/.test(cleaned.value);
  if (kind.value === "subject") return !/\s/.test(cleaned.value);
  return true;
});

function pickKind(id: MailRule["kind"]): void {
  kind.value = id;
  valueInput.value?.focus();
}

async function add(): Promise<void> {
  if (busy.value || !ready.value || !path.value) return;
  busy.value = true;
  error.value = "";
  try {
    mailView.value = await api.mailRuleAdd(path.value, { kind: kind.value, value: cleaned.value });
    dialog.value?.close();
  } catch (reason) {
    error.value = problemText(reason);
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

onMounted(() => {
  dialog.value?.showModal();
  if (dialog.value && !dialog.value.hasAttribute("tabindex")) dialog.value.tabIndex = -1;
  valueInput.value?.focus();
});
</script>

<template>
  <dialog
    ref="dialog"
    data-h="pane"
    data-hroot="dialog"
    data-modal
    data-z="84"
    class="mrule"
    :aria-label="t('mail.settings.ruleAdd')"
    @cancel="onCancel"
    @close="emit('close')"
    @pointerdown="backdrop.down"
    @click="onBackdrop"
  >
    <form class="body" @submit.prevent="add">
      <div class="title">{{ t("mail.settings.ruleAdd") }}</div>
      <div class="f">
        <span id="mail-rule-kind">{{ t("mail.rule.kind") }}</span>
        <span data-h="seg" class="seg" role="radiogroup" aria-labelledby="mail-rule-kind">
          <button
            v-for="each in KINDS"
            :key="each.id"
            type="button"
            role="radio"
            :aria-checked="kind === each.id"
            :class="{ on: kind === each.id }"
            :disabled="busy"
            @click="pickKind(each.id)"
          >
            {{ t(each.label) }}
          </button>
        </span>
      </div>
      <label class="f">
        <span>{{ t("mail.rule.value") }}</span>
        <input ref="valueInput" v-model="value" data-h="field" spellcheck="false" autocomplete="off" :placeholder="placeholder" :disabled="busy" />
      </label>
      <div class="f">
        <span>{{ t("mail.bind.project") }}</span>
        <KitSelect
          :options="options"
          :value="path"
          :label="t('mail.bind.project')"
          :placeholder="t('mail.bind.pick')"
          :search="t('mail.bind.search')"
          :empty="t('mail.bind.none')"
          @pick="path = $event"
        />
      </div>
      <p v-if="error" class="error" role="alert">{{ error }}</p>
      <div class="actions">
        <button type="button" data-h="btn" class="control" :disabled="busy" @click="dialog?.close()">{{ t("common.cancel") }}</button>
        <button type="submit" data-h="btn" data-primary class="control primary" :disabled="busy || !ready" :aria-busy="busy">
          <span :class="{ hidden: busy }">{{ t("mail.rule.add") }}</span>
          <Spinner v-if="busy" class="over" :size="12" />
        </button>
      </div>
    </form>
  </dialog>
</template>

<style scoped src="../dialog.css"></style>
<style scoped>
.mrule {
  width: 460px;
  max-width: calc(100vw - 32px);
  padding: 0;
  color: var(--ink);
  font-size: 13px;
  overflow: visible;
}
.mrule[open] {
  animation: pop 0.16s ease-out;
}
.mrule:focus-visible {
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
.f {
  display: flex;
  flex-direction: column;
  gap: 6px;
  min-width: 0;
  font-size: 12px;
  color: var(--soft);
}
.seg {
  align-self: flex-start;
  display: inline-flex;
  padding: 2px;
}
.seg button {
  height: 24px;
  padding: 0 10px;
  color: var(--soft);
  font-size: 12px;
  white-space: nowrap;
}
.seg button[aria-checked="true"] {
  color: var(--strong);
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
  .mrule[open] {
    animation: none;
  }
}
</style>
