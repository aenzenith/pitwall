<script setup lang="ts">
// A mail account added: Google or Microsoft through their own sign-in in the browser (the core waits
// for it, five minutes at most), or any other through IMAP and SMTP with its password, the servers
// filled from the address's domain. A build without Google's or Microsoft's sign-in takes them over
// IMAP too, their servers filled in. The core tries both servers before it keeps anything; what went
// wrong is told in a sentence of the app's own.
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";

import Icon from "../../components/Icon.vue";
import Spinner from "../../components/Spinner.vue";
import { useBackdropClose } from "../../lib/dialog";
import { useReturnFocus } from "../../lib/dialogFocus";
import { t } from "../../lib/i18n";
import { loadMailView, mailView, problemOf, problemText } from "../../lib/mail";
import { api } from "../../lib/store";
import type { MailAccountView, MailPreset, MailProvider, MailServer } from "../../lib/types";

const props = defineProps<{ start?: MailProvider }>();
const emit = defineEmits<{ close: []; added: [account: MailAccountView] }>();

const dialog = ref<HTMLDialogElement | null>(null);
const backdrop = useBackdropClose(dialog);
useReturnFocus();

type Step = "choose" | "oauth" | "waiting" | "imap";
const step = ref<Step>("choose");
const provider = ref<MailProvider>("google");
const error = ref("");
const busy = ref(false);
let gone = false;

const CHOICES: Array<{
  id: MailProvider;
  mark: string;
  name: string;
  sub: "mail.add.google.sub" | "mail.add.microsoft.sub" | "mail.add.imap.sub";
  how: "mail.add.google.how" | "mail.add.microsoft.how" | "mail.add.imap.how";
}> = [
  { id: "google", mark: "G", name: "Google", sub: "mail.add.google.sub", how: "mail.add.google.how" },
  { id: "microsoft", mark: "M", name: "Microsoft", sub: "mail.add.microsoft.sub", how: "mail.add.microsoft.how" },
  { id: "imap", mark: "@", name: "IMAP", sub: "mail.add.imap.sub", how: "mail.add.imap.how" },
];

/** This build signs in with the provider itself (its client id was compiled in). */
function canSignIn(id: MailProvider): boolean {
  if (id === "imap") return true;
  return !!mailView.value?.oauth[id];
}

function howOf(choice: (typeof CHOICES)[number]): string {
  return canSignIn(choice.id) ? t(choice.how) : t(choice.id === "google" ? "mail.add.noOAuth.google" : "mail.add.noOAuth.microsoft");
}

/* ---------- the choice ---------- */

const choices = ref<HTMLElement | null>(null);

/** The user picked a kind: nothing picks it for them afterwards. */
let picked = false;

function choose(id: MailProvider): void {
  picked = true;
  provider.value = id;
}

function chooseKey(event: KeyboardEvent): void {
  const at = CHOICES.findIndex((choice) => choice.id === provider.value);
  if (event.key === "ArrowDown" || event.key === "ArrowRight") {
    event.preventDefault();
    choose(CHOICES[(at + 1) % CHOICES.length].id);
  } else if (event.key === "ArrowUp" || event.key === "ArrowLeft") {
    event.preventDefault();
    choose(CHOICES[(at + CHOICES.length - 1) % CHOICES.length].id);
  } else if (event.key === "Enter" || event.key === " ") {
    event.preventDefault();
    next();
  }
}

/** Neither Google nor Microsoft signs in with this build: IMAP is the kind picked first. */
function pickFirst(): void {
  if (!picked && mailView.value && !canSignIn("google") && !canSignIn("microsoft")) provider.value = "imap";
}

function next(): void {
  error.value = "";
  step.value = provider.value !== "imap" && canSignIn(provider.value) ? "oauth" : "imap";
  if (step.value === "imap") takeRoad(provider.value);
  void nextTick(() => (step.value === "oauth" ? nameInput.value : addressInput.value)?.focus());
}

function back(): void {
  error.value = "";
  step.value = "choose";
  void nextTick(() => choices.value?.focus());
}

/* ---------- Google, Microsoft ---------- */

const name = ref("");
/** The name recipients see (the account's own name never goes out); it may stay empty. */
const sender = ref("");
const nameInput = ref<HTMLInputElement | null>(null);

async function signIn(): Promise<void> {
  if (busy.value || !name.value.trim() || provider.value === "imap") return;
  busy.value = true;
  error.value = "";
  step.value = "waiting";
  try {
    const account = await api.mailAccountAddOauth(provider.value, name.value.trim(), sender.value.trim());
    if (gone) return;
    await loadMailView();
    emit("added", account);
    dialog.value?.close();
  } catch (reason) {
    if (gone) return;
    step.value = "oauth";
    if (problemOf(reason) !== "cancelled") error.value = problemText(reason, provider.value);
    void nextTick(() => nameInput.value?.focus());
  } finally {
    busy.value = false;
  }
}

function cancelSignIn(): void {
  void api.mailOauthCancel();
}

/* ---------- IMAP ---------- */

const address = ref("");
const user = ref("");
/** The login name was typed by hand: the address no longer fills it. */
let userTyped = false;
const password = ref("");
const imap = ref<{ host: string; port: string; security: MailServer["security"] }>({ host: "", port: "993", security: "tls" });
const smtp = ref<{ host: string; port: string; security: MailServer["security"] }>({ host: "", port: "465", security: "tls" });
const note = ref<MailPreset["note"] | null>(null);
const addressInput = ref<HTMLInputElement | null>(null);
let presetAsk = 0;
/** The servers as they were last filled in here: once they differ, they were typed by hand, and the
 * address no longer changes them. */
let filled = servers();
function servers(): string {
  return JSON.stringify([imap.value, smtp.value]);
}
/** Whose servers the form holds: IMAP's own (from the address), or Google's or Microsoft's, taken
 * over IMAP by a build without their sign-in. */
const road = ref<MailProvider>("imap");

/** The servers of the provider picked: Gmail's for Google (Workspace's are the same), Outlook's for
 * Microsoft, as the core knows them; IMAP's from the address typed. */
function takeRoad(id: MailProvider): void {
  if (road.value === id) return;
  road.value = id;
  imap.value = { host: "", port: "993", security: "tls" };
  smtp.value = { host: "", port: "465", security: "tls" };
  filled = servers();
  note.value = null;
  void preset(id === "google" ? "@gmail.com" : id === "microsoft" ? "@outlook.com" : undefined);
}

const SECURITY: Array<{ id: MailServer["security"]; label: string }> = [
  { id: "tls", label: "TLS" },
  { id: "starttls", label: "STARTTLS" },
];

function typedAddress(): void {
  if (!userTyped) user.value = address.value.trim();
}

function typedUser(): void {
  userTyped = user.value.trim() !== "" && user.value.trim() !== address.value.trim();
}

/** The servers of the address's domain, as the core knows them (nothing is fetched). On Google's or
 * Microsoft's road, only an address of that provider's own changes them (Outlook's servers differ
 * for an outlook.com address and a work one); any other keeps the provider's. */
async function preset(of?: string): Promise<void> {
  const typed = of ?? address.value.trim();
  if (of === undefined && !/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(typed)) return;
  if (!typed) return;
  const mine = ++presetAsk;
  try {
    const found = await api.mailPreset(typed);
    if (mine !== presetAsk || gone) return;
    if (of === undefined && road.value !== "imap" && found.provider !== road.value) return;
    note.value = found.note ?? null;
    if (servers() !== filled) return;
    if (found.imap) imap.value = { host: found.imap.host, port: String(found.imap.port), security: found.imap.security };
    if (found.smtp) smtp.value = { host: found.smtp.host, port: String(found.smtp.port), security: found.smtp.security };
    filled = servers();
  } catch {
    // No preset: the servers are typed by hand.
  }
}

function server(from: { host: string; port: string; security: MailServer["security"] }): MailServer | null {
  const port = Number(from.port);
  if (!from.host.trim() || !Number.isInteger(port) || port <= 0 || port > 65535) return null;
  return { host: from.host.trim(), port, security: from.security };
}

// The account's name may stay empty: the core names it by its address then.
const imapReady = computed(
  () => /^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(address.value.trim()) && !!user.value.trim() && !!password.value && !!server(imap.value) && !!server(smtp.value),
);

// What went wrong goes once what it was about changes.
watch(
  [address, user, password, imap, smtp],
  () => {
    if (!busy.value) error.value = "";
  },
  { deep: true },
);

async function addImap(): Promise<void> {
  const incoming = server(imap.value);
  const outgoing = server(smtp.value);
  if (busy.value || !imapReady.value || !incoming || !outgoing) return;
  busy.value = true;
  error.value = "";
  try {
    const account = await api.mailAccountAddImap({
      name: name.value.trim(),
      sender: sender.value.trim(),
      address: address.value.trim(),
      user: user.value.trim(),
      password: password.value,
      imap: incoming,
      smtp: outgoing,
    });
    if (gone) return;
    password.value = "";
    await loadMailView();
    emit("added", account);
    dialog.value?.close();
  } catch (reason) {
    if (!gone) error.value = problemText(reason);
  } finally {
    busy.value = false;
  }
}

/* ---------- the dialog ---------- */

const title = computed(() => {
  if (step.value === "choose") return t("mail.add.title");
  if (step.value === "imap") return t("mail.add.imap.title");
  return t(provider.value === "microsoft" ? "mail.add.microsoft.title" : "mail.add.google.title");
});

function onCancel(event: Event): void {
  if (step.value === "waiting") {
    event.preventDefault();
    cancelSignIn();
  } else if (busy.value) event.preventDefault();
}

function onBackdrop(event: MouseEvent): void {
  if (step.value === "waiting" || busy.value) return;
  backdrop.click(event);
}

onMounted(async () => {
  dialog.value?.showModal();
  if (dialog.value && !dialog.value.hasAttribute("tabindex")) dialog.value.tabIndex = -1;
  // Opened from a provider's button on the empty page: that provider's step at once, once it is
  // known whether this build signs in with it.
  if (props.start) {
    provider.value = props.start;
    if (!mailView.value) await loadMailView();
    if (!gone) next();
    return;
  }
  // Nothing is focused but the choice, which is no button.
  choices.value?.focus();
  if (!mailView.value) await loadMailView();
  if (!gone) pickFirst();
});

onBeforeUnmount(() => {
  gone = true;
  password.value = "";
  if (step.value === "waiting") cancelSignIn();
});
</script>

<template>
  <dialog
    ref="dialog"
    data-h="pane"
    data-hroot="dialog"
    data-modal
    data-z="84"
    class="madd"
    :aria-label="title"
    @cancel="onCancel"
    @close="emit('close')"
    @pointerdown="backdrop.down"
    @click="onBackdrop"
  >
    <!-- 1 · Which kind -->
    <div v-if="step === 'choose'" class="body">
      <div class="title">{{ title }}</div>
      <div ref="choices" class="provs" data-h="list" role="radiogroup" :aria-label="title" tabindex="0" @keydown="chooseKey">
        <div
          v-for="choice in CHOICES"
          :key="choice.id"
          data-h="card"
          data-cut="6"
          role="radio"
          :aria-checked="provider === choice.id"
          :data-on="provider === choice.id ? '1' : undefined"
          :class="['prov', { on: provider === choice.id }]"
          @click="choose(choice.id)"
          @dblclick="next"
        >
          <span class="pm">{{ choice.mark }}</span>
          <span class="pt">
            <b>{{ choice.name }}</b>
            <span class="ps">{{ t(choice.sub) }}</span>
            <span :class="['ph', { off: !canSignIn(choice.id) }]">{{ howOf(choice) }}</span>
          </span>
        </div>
      </div>
      <div class="actions">
        <button type="button" data-h="btn" class="control" @click="dialog?.close()">{{ t("common.cancel") }}</button>
        <span class="grow"></span>
        <button type="button" data-h="btn" data-primary class="control" @click="next">{{ t("mail.add.next") }}</button>
      </div>
    </div>

    <!-- 2a · Google or Microsoft: a name, then the browser -->
    <form v-else-if="step === 'oauth'" class="body" @submit.prevent="signIn">
      <div class="title">{{ title }}</div>
      <div class="names">
        <label class="f">
          <span>{{ t("mail.add.name") }}</span>
          <input ref="nameInput" v-model="name" data-h="field" maxlength="60" spellcheck="false" autocomplete="off" :placeholder="t('mail.add.namePlaceholder')" />
        </label>
        <label class="f">
          <span>{{ t("mail.add.sender") }}</span>
          <input v-model="sender" data-h="field" maxlength="80" spellcheck="false" autocomplete="off" aria-describedby="madd-sender" />
        </label>
        <p id="madd-sender" class="hint">{{ t("mail.add.senderHint") }}</p>
      </div>
      <div class="scopes">
        <div class="section-label">{{ t("mail.add.scopes") }}</div>
        <div class="sc">
          <Icon name="eye" :size="13" /><span>{{ t("mail.add.scope.read") }}</span>
        </div>
        <div class="sc">
          <Icon name="send" :size="13" /><span>{{ t("mail.add.scope.send") }}</span>
        </div>
        <div class="sc">
          <Icon name="archive" :size="13" /><span>{{ t("mail.add.scope.change") }}</span>
        </div>
      </div>
      <p v-if="provider === 'microsoft'" class="hint">{{ t("mail.add.microsoft.imap") }}</p>
      <p v-if="error" class="error" role="alert">{{ error }}</p>
      <div class="actions">
        <button type="button" data-h="btn" class="control" @click="back">{{ t("common.back") }}</button>
        <span class="grow"></span>
        <button type="submit" data-h="btn" data-primary class="control" :disabled="!name.trim()">
          <Icon name="arrow-up-right" :size="12" />{{ t(provider === "microsoft" ? "mail.add.microsoft.signIn" : "mail.add.google.signIn") }}
        </button>
      </div>
    </form>

    <!-- 2b · Waiting for the browser -->
    <div v-else-if="step === 'waiting'" class="body">
      <div class="title">{{ title }}</div>
      <div class="wait">
        <Spinner :size="18" />
        <b>{{ t("mail.add.waiting") }}</b>
        <span>{{ t(provider === "microsoft" ? "mail.add.microsoft.waitingHint" : "mail.add.google.waitingHint") }}</span>
      </div>
      <div class="actions">
        <span class="grow"></span>
        <button type="button" data-h="btn" class="control" @click="cancelSignIn">{{ t("common.cancel") }}</button>
      </div>
    </div>

    <!-- 2c · IMAP and SMTP -->
    <form v-else class="body" @submit.prevent="addImap">
      <div class="title">{{ title }}</div>
      <div class="grid">
        <label class="f wide">
          <span>{{ t("mail.add.address") }}</span>
          <input ref="addressInput" v-model="address" data-h="field" type="email" spellcheck="false" autocomplete="off" :disabled="busy" @input="typedAddress" @blur="preset()" />
        </label>
        <div class="names wide">
          <label class="f">
            <span>{{ t("mail.add.name") }}</span>
            <input
              v-model="name"
              data-h="field"
              maxlength="60"
              spellcheck="false"
              autocomplete="off"
              :placeholder="address.trim() || t('mail.add.namePlaceholder')"
              :disabled="busy"
            />
          </label>
          <label class="f">
            <span>{{ t("mail.add.sender") }}</span>
            <input v-model="sender" data-h="field" maxlength="80" spellcheck="false" autocomplete="off" aria-describedby="madd-sender" :disabled="busy" />
          </label>
          <p id="madd-sender" class="hint">{{ t("mail.add.senderHint") }}</p>
        </div>
        <template v-for="(each, at) in [imap, smtp]" :key="at">
          <label class="f">
            <span>{{ t(at === 0 ? "mail.add.imapHost" : "mail.add.smtpHost") }}</span>
            <input v-model="each.host" data-h="field" class="mono" spellcheck="false" autocomplete="off" :disabled="busy" />
          </label>
          <label class="f port">
            <span>{{ t("mail.add.port") }}</span>
            <input v-model="each.port" data-h="field" class="mono" inputmode="numeric" maxlength="5" autocomplete="off" :disabled="busy" />
          </label>
          <div class="f sec">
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
        <label class="f wide">
          <span>{{ t("mail.add.user") }}</span>
          <input v-model="user" data-h="field" spellcheck="false" autocomplete="off" :disabled="busy" @input="typedUser" />
        </label>
        <label class="f wide">
          <span>{{ t("mail.add.password") }}</span>
          <input v-model="password" data-h="field" type="password" autocomplete="off" :disabled="busy" />
        </label>
      </div>
      <p v-if="note" class="hint">{{ t(note === "icloud" ? "mail.add.note.icloud" : "mail.add.note.appPassword") }}</p>
      <p v-if="error" class="error" role="alert">{{ error }}</p>
      <div class="actions">
        <button type="button" data-h="btn" class="control" :disabled="busy" @click="back">{{ t("common.back") }}</button>
        <span class="grow"></span>
        <button type="submit" data-h="btn" data-primary class="control" :disabled="busy || !imapReady" :aria-busy="busy">
          <span :class="{ hidden: busy }">{{ t("mail.add.test") }}</span>
          <Spinner v-if="busy" class="over" :size="12" />
        </button>
      </div>
    </form>
  </dialog>
</template>

<style scoped src="../dialog.css"></style>
<style scoped>
/* Its top stays where it is as it grows (a step, the error under the form): it grows downward. */
.madd {
  width: 560px;
  max-width: calc(100vw - 32px);
  margin-top: max(16px, 10vh);
  margin-bottom: auto;
  max-height: calc(100vh - max(16px, 10vh) - 16px);
  padding: 0;
  color: var(--ink);
  font-size: 13px;
  /* The IMAP form with a note and an error is taller than a small window. */
  overflow: auto;
}
.madd[open] {
  animation: pop 0.16s ease-out;
}
.madd:focus-visible {
  outline: none;
}
.body {
  padding: 20px 22px 18px;
  display: flex;
  flex-direction: column;
  gap: 14px;
}
.title {
  font-size: 15px;
  font-weight: 600;
  color: var(--text-strong);
}
.provs {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 10px;
  outline: none;
}
.prov {
  display: flex;
  gap: 12px;
  align-items: flex-start;
  padding: 14px 14px 14px 12px;
  text-align: left;
  color: inherit;
  min-height: 112px;
  cursor: pointer;
}
.provs:focus-visible .prov.on {
  outline: 2px solid var(--focus-ring);
  outline-offset: 2px;
}
.pm {
  width: 18px;
  height: 22px;
  flex-shrink: 0;
  display: grid;
  place-items: center;
  font-family: var(--font-mono);
  font-size: 12.5px;
  font-weight: 600;
  color: var(--text-soft);
}
.pt {
  display: flex;
  flex-direction: column;
  gap: 3px;
  min-width: 0;
  white-space: normal;
}
.pt b {
  font-size: 13.5px;
  font-weight: 600;
  color: var(--text-strong);
}
.ps {
  font-size: 12px;
  color: var(--text-soft);
}
.ph {
  margin-top: 4px;
  font-size: 11.5px;
  line-height: 1.45;
  color: var(--text-faint);
}
.ph.off {
  color: var(--warn-text);
}
.actions {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-top: 4px;
}
.grow {
  flex: 1;
}
.control {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  white-space: nowrap;
}
.wait {
  display: flex;
  flex-direction: column;
  align-items: center;
  text-align: center;
  gap: 8px;
  padding: 18px 20px 10px;
  font-size: 12.5px;
  line-height: 1.5;
  color: var(--text-subtle);
}
.wait b {
  font-weight: 500;
  font-size: 13.5px;
  color: var(--text-soft);
  margin-top: 6px;
}
.scopes {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding-top: 4px;
}
.section-label {
  font-family: var(--font-mono);
  font-size: 10.5px;
  letter-spacing: 0.08em;
  text-transform: uppercase;
  color: var(--text-faint);
}
.sc {
  display: flex;
  align-items: center;
  gap: 10px;
  font-size: 12.5px;
  color: var(--text-soft);
}
.sc svg {
  color: var(--text-faint);
}
.grid {
  display: grid;
  grid-template-columns: minmax(0, 1fr) 76px auto;
  gap: 10px;
  align-items: end;
}
.f {
  display: flex;
  flex-direction: column;
  gap: 5px;
  min-width: 0;
  font-size: 11.5px;
  color: var(--text-subtle);
}
.wide {
  grid-column: 1 / -1;
}
/* The account's name and the one that goes out, side by side; what the second does under both. */
.names {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 6px 10px;
}
.names .hint {
  grid-column: 1 / -1;
}
.f input {
  height: 30px;
  font-size: 13px;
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
.hint {
  margin: 0;
  font-size: 12px;
  line-height: 1.5;
  color: var(--text-subtle);
}
.error {
  margin: 0;
  font-size: 12px;
  line-height: 1.5;
  color: var(--bad-text);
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
  .madd[open] {
    animation: none;
  }
}
</style>
