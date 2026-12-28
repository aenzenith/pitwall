<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";

import Icon from "../../components/Icon.vue";
import KitSelect, { type KitOption } from "../../components/KitSelect.vue";
import Spinner from "../../components/Spinner.vue";
import { t } from "../../lib/i18n";
import { isMac, isWindows } from "../../lib/platform";
import { loadMailView, mailSettings, mailView, needsUser, problemOf, problemText, providerMark, stateText } from "../../lib/mail";
import { api } from "../../lib/store";
import type { MailAccountView, MailRule, MailSettings } from "../../lib/types";
import MailAddDialog from "../mail/MailAddDialog.vue";
import MailAsk, { type AskButton } from "../mail/MailAsk.vue";
import MailAccountDialog from "./MailAccountDialog.vue";
import MailRuleDialog from "./MailRuleDialog.vue";

/**
 * Settings › Integrations › Posta, the picked integration's part: its head, then, while it is on,
 * the accounts (how each stands, its own switch, its settings, a sign-in again, its removal), what
 * is told and shown of new mail, the rules that bind mail to projects (they travel with the
 * project's settings) and the conversation bonds kept on this Mac. Asked of the core as this shows
 * (`seen`) and as the window comes back. The integration's own switch is on its row.
 */
const props = withDefaults(defineProps<{ seen?: boolean }>(), { seen: true });

const error = ref("");
const own = mailSettings;
const view = mailView;
const on = computed(() => own.value.on);
const accounts = computed(() => view.value?.accounts ?? []);

const headLine = computed(() => {
  if (!on.value) return t("mail.settings.off");
  if (!accounts.value.length) return t("mail.settings.noAccounts");
  return t("mail.subtitle.accounts", { count: accounts.value.length });
});

/* ---------- accounts ---------- */

const adding = ref(false);
const editing = ref<{ id: string; password: boolean } | null>(null);
const busy = ref<string | null>(null);

function put(account: MailAccountView): void {
  if (!view.value) return;
  view.value = { ...view.value, accounts: view.value.accounts.map((each) => (each.id === account.id ? account : each)) };
}

function via(account: MailAccountView): string {
  return stateText(account.state, account.provider) ?? account.address;
}

/** A mailbox that didn't open, tried again now (IMAP was just turned on in Outlook.com). */
async function retry(account: MailAccountView): Promise<void> {
  if (busy.value) return;
  busy.value = account.id;
  error.value = "";
  try {
    put(await api.mailAccountRetry(account.id));
  } catch (reason) {
    error.value = problemText(reason);
  } finally {
    busy.value = null;
  }
}

async function turn(account: MailAccountView, event: Event): Promise<void> {
  const box = event.target as HTMLInputElement;
  error.value = "";
  try {
    put(await api.mailAccountEdit(account.id, { on: box.checked }));
  } catch (reason) {
    box.checked = account.on;
    error.value = problemText(reason);
  }
}

/** Sign in again: Google's or Microsoft's page in the browser; an IMAP account's new password. */
async function renew(account: MailAccountView): Promise<void> {
  if (account.provider === "imap") {
    editing.value = { id: account.id, password: true };
    return;
  }
  if (busy.value) return;
  busy.value = account.id;
  error.value = "";
  try {
    put(await api.mailAccountRenew(account.id));
  } catch (reason) {
    error.value = problemText(reason, account.provider);
  } finally {
    busy.value = null;
  }
}

const removing = ref<MailAccountView | null>(null);
const REMOVE: AskButton[] = [
  { id: "cancel", label: t("common.cancel") },
  { id: "remove", label: t("mail.settings.remove"), tone: "danger" },
];

async function removed(answer: string): Promise<void> {
  const account = removing.value;
  removing.value = null;
  if (answer !== "remove" || !account || busy.value) return;
  error.value = "";
  // What still waits to go is put into its Drafts first, which may take a few seconds.
  busy.value = account.id;
  try {
    view.value = await api.mailAccountRemove(account.id);
  } catch (reason) {
    const problem = problemOf(reason);
    error.value = problem === "keyring" || problem === "notFound" ? problemText(reason) : t("mail.settings.removeWaits", { name: account.name });
  } finally {
    busy.value = null;
  }
}

/* ---------- what is told and shown ---------- */

const NOTIFY: Array<{ value: MailSettings["notify"]; label: "mail.settings.notify.mine" | "mail.settings.notify.all" | "mail.settings.notify.off" }> = [
  { value: "mine", label: "mail.settings.notify.mine" },
  { value: "all", label: "mail.settings.notify.all" },
  { value: "off", label: "mail.settings.notify.off" },
];
const notifyOptions = computed<KitOption[]>(() => NOTIFY.map((each) => ({ value: each.value, label: t(each.label) })));

async function option(key: "overview" | "bar" | "remoteImages", event: Event): Promise<void> {
  const box = event.target as HTMLInputElement;
  error.value = "";
  try {
    view.value = await api.mailOption(key, box.checked);
  } catch (reason) {
    box.checked = own.value[key];
    error.value = problemText(reason);
  }
}

async function notify(value: string): Promise<void> {
  error.value = "";
  try {
    view.value = await api.mailOption("notify", value);
  } catch (reason) {
    error.value = problemText(reason);
  }
}

/* ---------- rules and bonds ---------- */

const KINDS: Record<MailRule["kind"], "mail.rule.from" | "mail.rule.domain" | "mail.rule.to" | "mail.rule.subject"> = {
  from: "mail.rule.from",
  domain: "mail.rule.domain",
  to: "mail.rule.to",
  subject: "mail.rule.subject",
};

const ruling = ref(false);
const rules = computed(() => (view.value?.rules ?? []).filter((group) => group.rules.length));

async function dropRule(path: string, rule: MailRule): Promise<void> {
  error.value = "";
  try {
    view.value = await api.mailRuleRemove(path, rule);
  } catch (reason) {
    error.value = problemText(reason);
  }
}

const forgetting = ref(false);
const FORGET: AskButton[] = [
  { id: "cancel", label: t("common.cancel") },
  { id: "forget", label: t("mail.settings.bondsForget"), tone: "danger" },
];

async function forgot(answer: string): Promise<void> {
  forgetting.value = false;
  if (answer !== "forget") return;
  error.value = "";
  try {
    view.value = await api.mailBondsForget();
  } catch (reason) {
    error.value = problemText(reason);
  }
}

function load(): void {
  if (props.seen) void loadMailView();
}
watch(() => props.seen, load);
onMounted(() => {
  load();
  window.addEventListener("focus", load);
});
onBeforeUnmount(() => window.removeEventListener("focus", load));
</script>

<template>
  <div :class="['agent-head', { faded: !on }]">
    <span class="head-mark"><Icon name="mail" :size="26" /></span>
    <span class="head-text">
      <span class="agent-name">{{ t("mail.nav") }}</span>
      <span class="agent-line">{{ headLine }}</span>
    </span>
  </div>

  <div v-if="!on" class="hook stack">
    <span class="hook-title">{{ t("mail.settings.offTitle") }}</span>
    <small>{{ t("mail.settings.offBody") }}</small>
  </div>
  <template v-else>
    <div class="section-label part-label">{{ t("mail.accounts") }}</div>
    <p v-if="!view" class="none"><Spinner :size="12" /></p>
    <p v-else-if="!accounts.length" class="none">{{ t("mail.settings.noAccountsBody") }}</p>
    <div v-else class="rows" role="group" :aria-label="t('mail.accounts')">
      <div v-for="account in accounts" :key="account.id" data-h="row" class="row acc" :data-state="needsUser(account.state) ? 'warn' : undefined" data-tick="2">
        <span class="pm">{{ providerMark(account.provider) }}</span>
        <span class="name">
          <span class="an">{{ account.name }}</span>
          <small :class="['hint', 'mono', { warn: needsUser(account.state) }]" :title="account.state === 'noMailbox' ? t('mail.problem.noMailbox') : undefined">{{
            via(account)
          }}</small>
        </span>
        <button v-if="account.state === 'noMailbox'" type="button" data-h="btn" class="control sm" :disabled="busy === account.id" @click="retry(account)">
          <span :class="{ hidden: busy === account.id }">{{ t("mail.retry") }}</span><Spinner v-if="busy === account.id" class="over" :size="11" />
        </button>
        <button v-else-if="needsUser(account.state)" type="button" data-h="btn" class="control sm" :disabled="busy === account.id" @click="renew(account)">
          <span :class="{ hidden: busy === account.id }">{{ t("mail.reconnect") }}</span><Spinner v-if="busy === account.id" class="over" :size="11" />
        </button>
        <button
          type="button"
          data-h="btn"
          data-quiet
          class="x"
          :title="t('mail.settings.edit')"
          :aria-label="t('mail.settings.editName', { name: account.name })"
          @click="editing = { id: account.id, password: false }"
        >
          <Icon name="pencil" :size="12" />
        </button>
        <button
          type="button"
          data-h="btn"
          data-quiet
          class="x"
          :title="t('mail.settings.remove')"
          :aria-label="t('mail.settings.removeName', { name: account.name })"
          :disabled="busy === account.id"
          @click="removing = account"
        >
          <Icon name="trash" :size="12" />
        </button>
        <input type="checkbox" role="switch" data-h="switch" :checked="account.on" :aria-label="account.name" @change="turn(account, $event)" />
      </div>
    </div>
    <div class="buttons">
      <button type="button" data-h="btn" class="control" @click="adding = true"><Icon name="plus" :size="12" />{{ t("mail.account.add") }}</button>
    </div>

    <div class="section-label part-label">{{ t("mail.settings.shown") }}</div>
    <div class="rows" role="group">
      <div data-h="row" class="row">
        <span class="name">{{ t("mail.settings.notify") }}</span>
        <KitSelect class="nsel" :options="notifyOptions" :value="own.notify" :label="t('mail.settings.notify')" align="end" @pick="notify" />
      </div>
      <label data-h="row" class="row">
        <span class="name">{{ t("mail.settings.overview") }}</span>
        <input type="checkbox" role="switch" data-h="switch" :checked="own.overview" @change="option('overview', $event)" />
      </label>
      <label v-if="!isWindows" data-h="row" class="row">
        <span class="name">{{ t(isMac ? "mail.settings.bar" : "mail.settings.bar.tray") }}</span>
        <input type="checkbox" role="switch" data-h="switch" :checked="own.bar" @change="option('bar', $event)" />
      </label>
      <label data-h="row" class="row">
        <span class="name">
          {{ t("mail.settings.remoteImages") }}
          <small class="hint">{{ t("mail.settings.remoteImagesHint") }}</small>
        </span>
        <input type="checkbox" role="switch" data-h="switch" :checked="own.remoteImages" @change="option('remoteImages', $event)" />
      </label>
    </div>

    <div class="section-label part-label">{{ t("mail.settings.rules") }}</div>
    <small class="lead">{{ t("mail.settings.rulesHint") }}</small>
    <p v-if="!rules.length" class="none">{{ t("mail.settings.noRules") }}</p>
    <div v-for="group in rules" :key="group.path" class="group">
      <span class="group-name">{{ group.name }}</span>
      <div class="rows" role="group" :aria-label="group.name">
        <div v-for="rule in group.rules" :key="`${rule.kind}:${rule.value}`" data-h="row" class="row rule">
          <span class="kind">{{ t(KINDS[rule.kind]) }}</span>
          <span class="name mono">{{ rule.value }}</span>
          <button
            type="button"
            data-h="btn"
            data-quiet
            class="x"
            :title="t('mail.settings.ruleRemove')"
            :aria-label="t('mail.settings.ruleRemove')"
            @click="dropRule(group.path, rule)"
          >
            <Icon name="close" :size="12" />
          </button>
        </div>
      </div>
    </div>
    <div class="buttons">
      <button type="button" data-h="btn" class="control" @click="ruling = true"><Icon name="plus" :size="12" />{{ t("mail.settings.ruleAdd") }}</button>
    </div>

    <div class="rows bonds" role="group">
      <div data-h="row" class="row">
        <span class="name">
          {{ t("mail.settings.bonds", { count: view?.bonds ?? 0 }) }}
          <small class="hint">{{ t("mail.settings.bondsHint") }}</small>
        </span>
        <button type="button" data-h="btn" class="control sm" :disabled="!view?.bonds" @click="forgetting = true">{{ t("mail.settings.bondsForget") }}</button>
      </div>
    </div>

    <small class="privacy">{{ t("mail.settings.privacy") }}</small>
  </template>
  <p v-if="error" class="error" role="alert">{{ error }}</p>

  <MailAddDialog v-if="adding" @close="adding = false" />
  <MailAccountDialog v-if="editing" :id="editing.id" :ask-password="editing.password" @close="editing = null" @saved="put" />
  <MailRuleDialog v-if="ruling" @close="ruling = false" />
  <MailAsk
    v-if="removing"
    :title="t('mail.settings.removeTitle', { name: removing.name })"
    :text="t('mail.settings.removeBody')"
    :buttons="REMOVE"
    safe="cancel"
    @answer="removed"
  />
  <MailAsk v-if="forgetting" :title="t('mail.settings.bondsForgetTitle')" :text="t('mail.settings.bondsForgetBody')" :buttons="FORGET" safe="cancel" @answer="forgot" />
</template>

<style scoped src="./settings.css"></style>
<style scoped>
.agent-head {
  display: flex;
  align-items: center;
  gap: 14px;
  padding-bottom: 8px;
}
.head-mark {
  width: 30px;
  flex-shrink: 0;
  display: inline-flex;
  justify-content: center;
  color: var(--text-soft);
}
.faded .head-mark,
.faded .agent-name {
  opacity: 0.6;
}
.head-text {
  flex: 1 1 auto;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 3px;
}
.agent-name {
  font-size: 17px;
  font-weight: 600;
  color: var(--strong);
}
.agent-line {
  font-family: var(--mono, var(--font-mono));
  font-size: 11.5px;
  color: var(--faint);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.hook.stack {
  flex-direction: column;
  align-items: stretch;
  gap: 4px;
  padding: 12px 0 6px;
}
.hook.stack > .hook-title {
  margin-bottom: 2px;
  font-size: 13px;
  color: var(--ink);
}
.hook.stack > small {
  font-size: 11.5px;
  line-height: 1.5;
  color: var(--muted);
}
.part-label {
  margin: 18px 0 2px;
}
.name .hint {
  display: block;
  margin-top: 2px;
  font-size: 11.5px;
  line-height: 1.5;
  color: var(--muted);
}
.name .hint.warn {
  font-family: var(--font);
  color: var(--warn-text);
}
.lead {
  display: block;
  margin-bottom: 6px;
  font-size: 11.5px;
  line-height: 1.5;
  color: var(--muted);
}
.acc {
  gap: 12px;
}
.pm {
  width: 16px;
  flex-shrink: 0;
  text-align: center;
  font-family: var(--font-mono);
  font-size: 12px;
  font-weight: 600;
  color: var(--text-muted);
}
.an {
  color: var(--strong);
  font-weight: 500;
}
.mono {
  font-family: var(--font-mono);
}
.control {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  white-space: nowrap;
}
.control.sm {
  height: 24px;
  font-size: 12px;
}
.x {
  width: 26px;
  height: 26px;
  flex-shrink: 0;
  display: grid;
  place-items: center;
  padding: 0;
  color: var(--text-muted);
}
.nsel {
  width: 280px;
  flex-shrink: 0;
}
.group {
  margin-top: 8px;
}
.group-name {
  display: block;
  font-size: 11.5px;
  font-weight: 600;
  color: var(--faint);
}
.rule {
  gap: 12px;
  min-height: 38px;
  padding: 4px 0;
}
.kind {
  width: 110px;
  flex-shrink: 0;
  font-size: 12px;
  color: var(--muted);
  white-space: nowrap;
}
.rule .name {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 12.5px;
}
.bonds {
  margin-top: 14px;
}
.none {
  margin: 6px 0 0;
  font-size: 12px;
  color: var(--muted);
}
.privacy {
  display: block;
  margin-top: 16px;
  font-size: 11.5px;
  line-height: 1.5;
  color: var(--faint);
}
.error {
  margin: 8px 0 0;
  font-size: 12px;
}
</style>
