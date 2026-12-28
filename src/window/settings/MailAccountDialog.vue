<script setup lang="ts">
// A mail account's settings: its name, the name its mail goes out under, its signature (Markdown, put below `-- ` in every mail it
// sends) and, for an IMAP account, its servers, its login name and a new password, which the core
// tries before it keeps it. Opened on the password when its password was refused.
import { computed, onMounted, ref } from "vue";

import Spinner from "../../components/Spinner.vue";
import { useBackdropClose } from "../../lib/dialog";
import { useReturnFocus } from "../../lib/dialogFocus";
import { t } from "../../lib/i18n";
import { accountView, problemText } from "../../lib/mail";
import { api } from "../../lib/store";
import type { MailAccountView, MailServer } from "../../lib/types";

const props = defineProps<{ id: string; askPassword?: boolean }>();
const emit = defineEmits<{ close: []; saved: [account: MailAccountView] }>();

const dialog = ref<HTMLDialogElement | null>(null);
const backdrop = useBackdropClose(dialog);
useReturnFocus();
const nameInput = ref<HTMLInputElement | null>(null);
const passwordInput = ref<HTMLInputElement | null>(null);

const account = accountView(props.id);
const imapAccount = account?.provider === "imap";

type Server = { host: string; port: string; security: MailServer["security"] };
function form(server: MailServer | undefined, port: number): Server {
  return { host: server?.host ?? "", port: String(server?.port ?? port), security: server?.security ?? "tls" };
}

const name = ref(account?.name ?? "");
const sender = ref(account?.sender ?? "");
const signature = ref(account?.signature ?? "");
const user = ref(account?.user ?? account?.address ?? "");
const imap = ref<Server>(form(account?.imap, 993));
const smtp = ref<Server>(form(account?.smtp, 465));
const password = ref("");

const busy = ref(false);
const error = ref("");

const SECURITY: Array<{ id: MailServer["security"]; label: string }> = [
  { id: "tls", label: "TLS" },
  { id: "starttls", label: "STARTTLS" },
];

function server(from: Server): MailServer | null {
  const port = Number(from.port);
  if (!from.host.trim() || !Number.isInteger(port) || port <= 0 || port > 65535) return null;
  return { host: from.host.trim(), port, security: from.security };
}

function same(a: MailServer | null | undefined, b: MailServer | null | undefined): boolean {
  return !!a && !!b && a.host === b.host && a.port === b.port && a.security === b.security;
}

const ready = computed(() => !!name.value.trim() && (!imapAccount || (!!server(imap.value) && !!server(smtp.value) && !!user.value.trim())));

async function save(): Promise<void> {
  if (busy.value || !ready.value || !account) return;
  busy.value = true;
  error.value = "";
  try {
    const patch: Parameters<typeof api.mailAccountEdit>[1] = {};
    if (name.value.trim() !== account.name) patch.name = name.value.trim();
    if (sender.value.trim() !== (account.sender ?? "")) patch.sender = sender.value.trim();
    if (signature.value !== account.signature) patch.signature = signature.value;
    if (imapAccount) {
      const incoming = server(imap.value);
      const outgoing = server(smtp.value);
      if (incoming && !same(incoming, account.imap)) patch.imap = incoming;
      if (outgoing && !same(outgoing, account.smtp)) patch.smtp = outgoing;
      if (user.value.trim() !== (account.user ?? "")) patch.user = user.value.trim();
    }
    let saved: MailAccountView | null = null;
    if (Object.keys(patch).length) saved = await api.mailAccountEdit(account.id, patch);
    // A new password is tried by the core before it is kept.
    if (imapAccount && password.value) saved = await api.mailAccountPassword(account.id, password.value);
    password.value = "";
    if (saved) emit("saved", saved);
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
  (props.askPassword && passwordInput.value ? passwordInput.value : nameInput.value)?.focus();
});
</script>

<template>
  <dialog
    ref="dialog"
    data-h="pane"
    data-hroot="dialog"
    data-modal
    data-z="84"
    class="macc"
    :aria-label="t('mail.settings.editTitle')"
    @cancel="onCancel"
    @close="((password = ''), emit('close'))"
    @pointerdown="backdrop.down"
    @click="onBackdrop"
  >
    <form class="body" @submit.prevent="save">
      <div class="title">
        {{ t("mail.settings.editTitle") }}<span v-if="account" class="addr">{{ account.address }}</span>
      </div>
      <label class="f">
        <span>{{ t("mail.add.name") }}</span>
        <input ref="nameInput" v-model="name" data-h="field" maxlength="60" spellcheck="false" autocomplete="off" :disabled="busy" />
      </label>
      <label class="f">
        <span>{{ t("mail.add.sender") }}</span>
        <input v-model="sender" data-h="field" maxlength="80" spellcheck="false" autocomplete="off" aria-describedby="macc-sender" :disabled="busy" />
        <small id="macc-sender" class="hint">{{ t("mail.add.senderHint") }}</small>
      </label>
      <label class="f">
        <span>{{ t("mail.settings.signature") }}</span>
        <textarea v-model="signature" data-h="field" rows="4" spellcheck="true" :placeholder="t('mail.settings.signaturePlaceholder')" :disabled="busy"></textarea>
      </label>
      <template v-if="imapAccount">
        <div class="grid">
          <template v-for="(each, at) in [imap, smtp]" :key="at">
            <label class="f">
              <span>{{ t(at === 0 ? "mail.add.imapHost" : "mail.add.smtpHost") }}</span>
              <input v-model="each.host" data-h="field" class="mono" spellcheck="false" autocomplete="off" :disabled="busy" />
            </label>
            <label class="f">
              <span>{{ t("mail.add.port") }}</span>
              <input v-model="each.port" data-h="field" class="mono" inputmode="numeric" maxlength="5" autocomplete="off" :disabled="busy" />
            </label>
            <div class="f">
              <span>{{ t("mail.add.security") }}</span>
              <span data-h="seg" class="seg" role="radiogroup" :aria-label="t(at === 0 ? 'mail.add.imapSecurity' : 'mail.add.smtpSecurity')">
                <button
                  v-for="kind in SECURITY"
                  :key="kind.id"
                  type="button"
                  role="radio"
                  :aria-checked="each.security === kind.id"
                  :class="{ on: each.security === kind.id }"
                  :disabled="busy"
                  @click="each.security = kind.id"
                >
                  {{ kind.label }}
                </button>
              </span>
            </div>
          </template>
        </div>
        <label class="f">
          <span>{{ t("mail.add.user") }}</span>
          <input v-model="user" data-h="field" spellcheck="false" autocomplete="off" :disabled="busy" />
        </label>
        <label class="f">
          <span>{{ t("mail.settings.newPassword") }}</span>
          <input ref="passwordInput" v-model="password" data-h="field" type="password" autocomplete="off" :placeholder="t('mail.settings.newPasswordHint')" :disabled="busy" />
        </label>
      </template>
      <p v-if="error" class="error" role="alert">{{ error }}</p>
      <div class="actions">
        <button type="button" data-h="btn" class="control" :disabled="busy" @click="dialog?.close()">{{ t("common.cancel") }}</button>
        <button type="submit" data-h="btn" data-primary class="control primary" :disabled="busy || !ready" :aria-busy="busy">
          <span :class="{ hidden: busy }">{{ t("common.save") }}</span>
          <Spinner v-if="busy" class="over" :size="12" />
        </button>
      </div>
    </form>
  </dialog>
</template>

<style scoped src="../dialog.css"></style>
<style scoped>
.macc {
  width: 480px;
  max-width: calc(100vw - 32px);
  max-height: calc(100vh - 32px);
  padding: 0;
  color: var(--ink);
  font-size: 13px;
  overflow: auto;
}
.macc[open] {
  animation: pop 0.16s ease-out;
}
.macc:focus-visible {
  outline: none;
}
.body {
  padding: 18px 20px 16px;
  display: flex;
  flex-direction: column;
  gap: 12px;
}
.title {
  display: flex;
  align-items: baseline;
  gap: 8px;
  min-width: 0;
  font-size: 15px;
  font-weight: 600;
}
.addr {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-family: var(--font-mono);
  font-size: 12px;
  font-weight: 400;
  color: var(--muted);
}
.f {
  display: flex;
  flex-direction: column;
  gap: 6px;
  min-width: 0;
  font-size: 12px;
  color: var(--soft);
}
.hint {
  font-size: 11.5px;
  line-height: 1.5;
  color: var(--muted);
}
.f textarea {
  resize: vertical;
  min-height: 80px;
  line-height: 1.5;
}
.grid {
  display: grid;
  grid-template-columns: minmax(0, 1fr) 76px auto;
  gap: 10px;
  align-items: end;
}
.seg {
  display: inline-flex;
  padding: 2px;
}
.seg button {
  height: 24px;
  padding: 0 9px;
  color: var(--soft);
  font-size: 11.5px;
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
  .macc[open] {
    animation: none;
  }
}
</style>
