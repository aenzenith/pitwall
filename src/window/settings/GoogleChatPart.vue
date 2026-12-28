<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";

import Icon from "../../components/Icon.vue";
import KitSelect from "../../components/KitSelect.vue";
import Spinner from "../../components/Spinner.vue";
import { gchatSettings as own, loadSide, loadView, problemOf, problemText, sheet, side, view } from "../../lib/gchat/store";
import { t, type Key } from "../../lib/i18n";
import { isMac, isWindows } from "../../lib/platform";
import { api } from "../../lib/store";
import type { GChatNotify, GChatView } from "../../lib/types";
import MailAsk, { type AskButton } from "../mail/MailAsk.vue";
import GoogleChatBonds from "./GoogleChatBonds.vue";

/**
 * Settings › Integrations › Google Chat, the picked integration's part: signing in with Google in
 * the browser (with a client of the user's own when Pitwall's is turned away), then the account,
 * the permissions that weren't given, what is told and shown, and which project's agents reach
 * which chat. The integration's own switch is on its row.
 */
const props = withDefaults(defineProps<{ seen?: boolean }>(), { seen: true });

const on = computed(() => own.value.on);
const account = computed(() => view.value?.account ?? null);
const error = ref("");
const headLine = computed(() => {
  if (!on.value) return t("gchat.settings.off");
  if (!account.value) return t("gchat.notConnected");
  return [account.value.address, side.value.rows.length ? t("gchat.settings.chats", { count: side.value.rows.length }) : ""].filter(Boolean).join(" · ");
});
const trouble = computed(() => {
  const now = view.value;
  if (!now?.account) return "";
  if (now.problem) return problemText(now.problem);
  return now.stand === "expired" ? t("gchat.stand.expired") : now.stand === "refused" ? t("gchat.talk.refused") : now.stand === "offline" ? t("gchat.stand.offline") : "";
});

async function put(act: () => Promise<GChatView>): Promise<boolean> {
  error.value = "";
  try {
    view.value = await act();
    return true;
  } catch (reason) {
    const problem = problemOf(reason);
    if (problem !== "cancelled") error.value = problemText(problem);
    return false;
  }
}

/* The sign-in. */
const signing = ref(false);
async function signIn(): Promise<void> {
  if (signing.value) return void api.gchatSignInCancel();
  signing.value = true;
  await put(() => api.gchatSignIn());
  signing.value = false;
  void loadSide();
}
const leaving = ref(false);
const LEAVE: AskButton[] = [
  { id: "cancel", label: t("common.cancel") },
  { id: "out", label: t("gchat.settings.signOut"), tone: "danger" },
];
function left(answer: string): void {
  leaving.value = false;
  if (answer === "out") void put(() => api.gchatSignOut());
}

/* A client of the user's own. */
const owning = ref(false);
const id = ref("");
const secret = ref("");
const checking = ref(false);
async function putClient(): Promise<void> {
  checking.value = true;
  if (await put(() => api.gchatClientSet(id.value.trim(), secret.value.trim()))) {
    id.value = "";
    secret.value = "";
    owning.value = false;
    void signIn();
  }
  checking.value = false;
}
const STEPS: Key[] = ["gchat.client.step1", "gchat.client.step2", "gchat.client.step3", "gchat.client.step4"];

/* The permissions, by what they open. */
const SCOPES: Array<{ of: string[]; name: Key; about: Key }> = [
  { of: ["chat.messages"], name: "gchat.scope.messages", about: "gchat.scope.messages.about" },
  { of: ["chat.spaces", "chat.memberships"], name: "gchat.scope.spaces", about: "gchat.scope.spaces.about" },
  { of: ["chat.users.readstate", "chat.users.spacesettings", "chat.users.sections", "chat.users.availability"], name: "gchat.scope.own", about: "gchat.scope.own.about" },
  { of: ["directory.readonly", "contacts.readonly", "contacts.other.readonly"], name: "gchat.scope.people", about: "gchat.scope.people.about" },
  { of: ["meetings.space.created"], name: "gchat.scope.meet", about: "gchat.scope.meet.about" },
  { of: ["chat.customemojis"], name: "gchat.scope.emojis", about: "gchat.scope.emojis.about" },
];
const missing = computed(() => SCOPES.filter((each) => each.of.some((scope) => view.value?.missing.includes(scope))));

/* What is told and shown. */
const NOTIFY: GChatNotify[] = ["mentions", "all", "off"];
const notify = computed(() => NOTIFY.map((value) => ({ value, label: t(`gchat.settings.notify.${value}`) })));
async function option(key: "notifyText" | "overview" | "bar", event: Event): Promise<void> {
  const box = event.target as HTMLInputElement;
  if (!(await put(() => api.gchatOption(key, box.checked)))) box.checked = own.value[key];
}

function load(): void {
  if (props.seen) void loadView();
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
    <span class="head-mark"><Icon name="chat" :size="26" /></span>
    <span class="head-text"><span class="agent-name">{{ t("gchat.nav") }}</span><span class="agent-line">{{ headLine }}</span></span>
  </div>

  <div v-if="!on" class="hook stack"><span class="hook-title">{{ t("gchat.settings.offTitle") }}</span><small>{{ t("gchat.settings.offBody") }}</small></div>
  <p v-else-if="!view" class="none"><Spinner :size="12" /></p>
  <template v-else-if="!account">
    <div class="hook stack"><span class="hook-title">{{ t("gchat.signIn") }}</span><small>{{ t("gchat.settings.signInBody") }}</small></div>
    <div class="buttons">
      <button v-if="view.built || view.ownClient" type="button" data-h="btn" data-primary class="control" :aria-busy="signing" @click="signIn"><Spinner v-if="signing" :size="12" /><Icon v-else name="globe" :size="13" />{{ t(signing ? "gchat.signInStop" : "gchat.signIn") }}</button>
      <button v-if="!view.ownClient" type="button" data-h="btn" class="control" :data-sel="owning ? '1' : undefined" :aria-expanded="owning" @click="owning = !owning">{{ t("gchat.client.use") }}</button>
      <button v-else type="button" data-h="btn" class="control" :disabled="signing" @click="put(() => api.gchatClientRemove())">{{ t("gchat.client.remove") }}</button>
    </div>
    <small v-if="signing" class="lead">{{ t("gchat.settings.signingIn") }}</small>
    <small v-else-if="view.ownClient" class="lead">{{ t("gchat.client.inUse", { client: view.client ?? "" }) }}</small>
    <template v-if="owning || (!view.built && !view.ownClient)">
      <div class="section-label part-label">{{ t("gchat.client.title") }}</div>
      <small class="lead">{{ t("gchat.client.lead") }}</small>
      <ol class="steps"><li v-for="step in STEPS" :key="step">{{ t(step) }}</li></ol>
      <button type="button" class="link" @click="api.openUrl('https://console.cloud.google.com/apis/credentials')">{{ t("gchat.client.console") }}</button>
      <form @submit.prevent="putClient">
        <label class="fl"><span>{{ t("gchat.client.id") }}</span><input v-model="id" data-h="field" class="mono" type="text" spellcheck="false" autocomplete="off" placeholder="…apps.googleusercontent.com" /></label>
        <label class="fl"><span>{{ t("gchat.client.secret") }}</span><input v-model="secret" data-h="field" class="mono" type="password" autocomplete="off" /></label>
        <div class="buttons end"><button type="submit" data-h="btn" data-primary class="control" :disabled="!id.trim() || checking"><Spinner v-if="checking" :size="12" />{{ t("gchat.client.save") }}</button></div>
      </form>
    </template>
    <template v-else>
      <div class="section-label part-label">{{ t("gchat.scope.title") }}</div>
      <small class="lead">{{ t("gchat.scope.lead") }}</small>
      <div class="rows"><div v-for="scope in SCOPES" :key="scope.name" class="row two"><span class="name">{{ t(scope.name) }}</span><small class="hint">{{ t(scope.about) }}</small></div></div>
    </template>
  </template>

  <template v-else>
    <p v-if="trouble" class="note" role="status">{{ trouble }}</p>
    <div class="section-label part-label">{{ t("gchat.settings.account") }}</div>
    <div class="rows">
      <div class="row acc" data-h="row" :data-state="view.stand === 'expired' || view.stand === 'refused' ? 'warn' : undefined" data-tick="2">
        <span class="pm">G</span>
        <span class="name"><span class="an">{{ account.name }}</span><small class="hint mono">{{ account.address }}</small></span>
        <button v-if="signing || missing.length || view.stand === 'expired' || view.stand === 'refused'" type="button" data-h="btn" class="control sm" @click="signIn"><Spinner v-if="signing" :size="11" />{{ t(signing ? "gchat.signInStop" : "gchat.settings.again") }}</button>
        <button type="button" data-h="btn" class="control sm" :disabled="signing" @click="leaving = true">{{ t("gchat.settings.signOut") }}</button>
      </div>
    </div>
    <template v-if="missing.length"><small class="lead gap">{{ t("gchat.scope.missing") }}</small><div class="rows"><div v-for="scope in missing" :key="scope.name" class="row two"><span class="name">{{ t(scope.name) }}</span><small class="hint">{{ t(scope.about) }}</small></div></div></template>

    <div class="section-label part-label">{{ t("gchat.settings.shown") }}</div>
    <div class="rows" role="group">
      <div data-h="row" class="row"><span class="name">{{ t("gchat.settings.notify") }}</span><KitSelect class="nsel" :options="notify" :value="own.notify" :label="t('gchat.settings.notify')" align="end" @pick="put(() => api.gchatOption('notify', $event))" /></div>
      <label data-h="row" class="row"><span class="name">{{ t("gchat.settings.notifyText") }}<small class="hint">{{ t("gchat.settings.notifyTextHint") }}</small></span><input type="checkbox" role="switch" data-h="switch" :checked="own.notifyText" @change="option('notifyText', $event)" /></label>
      <label data-h="row" class="row"><span class="name">{{ t("gchat.settings.overview") }}</span><input type="checkbox" role="switch" data-h="switch" :checked="own.overview" @change="option('overview', $event)" /></label>
      <label v-if="!isWindows" data-h="row" class="row"><span class="name">{{ t(isMac ? "gchat.settings.bar" : "gchat.settings.bar.tray") }}</span><input type="checkbox" role="switch" data-h="switch" :checked="own.bar" @change="option('bar', $event)" /></label>
    </div>

    <div class="section-label part-label">{{ t("gchat.settings.bound") }}</div>
    <small class="lead">{{ t("gchat.settings.boundHint") }}</small>
    <GoogleChatBonds />

    <div v-if="!view.missing.includes('chat.customemojis')" class="rows gap"><div data-h="row" class="row"><span class="name">{{ t("gchat.emojis.title") }}<small class="hint">{{ t("gchat.emojis.hint") }}</small></span><button type="button" data-h="btn" class="control sm" @click="sheet = { kind: 'emojis' }">{{ t("gchat.emojis.open") }}</button></div></div>
    <small class="privacy">{{ t("gchat.settings.privacy") }}</small>
  </template>
  <p v-if="error" class="error" role="alert">{{ error }}</p>
  <MailAsk v-if="leaving" :title="t('gchat.settings.signOutTitle')" :text="t('gchat.settings.signOutBody')" :buttons="LEAVE" safe="cancel" @answer="left" />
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
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-family: var(--font-mono);
  font-size: 11.5px;
  color: var(--faint);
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
.hook.stack > small,
.lead {
  font-size: 11.5px;
  line-height: 1.5;
  color: var(--muted);
}
.lead {
  display: block;
  margin-bottom: 6px;
}
.part-label {
  margin: 18px 0 2px;
}
.row {
  gap: 12px;
}
.row.two {
  align-items: baseline;
}
.row.two .name {
  flex: 0 0 170px;
}
.hint {
  font-size: 11.5px;
  line-height: 1.5;
  color: var(--muted);
}
.name .hint {
  display: block;
  margin-top: 2px;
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
.buttons {
  display: flex;
  gap: 8px;
  margin: 8px 0;
}
.buttons.end {
  justify-content: flex-end;
}
.steps {
  margin: 0 0 8px;
  padding-left: 18px;
  font-size: 12px;
  line-height: 1.6;
  color: var(--ink);
}
.link {
  align-self: flex-start;
  padding: 0;
  border: 0;
  background: none;
  font: inherit;
  font-size: 12px;
  color: var(--text-link);
}
.link:hover {
  text-decoration: underline;
}
.fl {
  display: grid;
  grid-template-columns: 170px 1fr;
  align-items: center;
  gap: 12px;
  margin: 9px 0;
  font-size: 12.5px;
}
.fl input {
  height: 28px;
  min-width: 0;
  padding: 0 11px;
  font-size: 12px;
}
.nsel {
  width: 280px;
  flex-shrink: 0;
}
.gap {
  margin-top: 14px;
}
.none,
.note {
  margin: 6px 0 0;
  font-size: 12px;
  line-height: 1.5;
  color: var(--muted);
}
.note {
  color: var(--warn-text);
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
