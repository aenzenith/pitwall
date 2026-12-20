<script setup lang="ts">
import { computed, onMounted, ref } from "vue";

import Icon from "../../components/Icon.vue";
import { accountName, accountsOf, loginEndView, switchAccount, type LoginEndView } from "../../lib/accounts";
import { t } from "../../lib/i18n";
import { useNativeMenu, type MenuPoint } from "../../lib/nativeMenu";
import { isMac, isWindows } from "../../lib/platform";
import { api, now } from "../../lib/store";
import { partOf } from "../../lib/agentParts";
import type { Agent, ClaudeAccount } from "../../lib/types";
import RenameDialog from "../RenameDialog.vue";
import AccountAddDialog from "./AccountAddDialog.vue";
import AccountRemoveDialog from "./AccountRemoveDialog.vue";
import AccountRenewDialog from "./AccountRenewDialog.vue";

/**
 * Settings › Claude's accounts: every Claude account, the main one first (it is always there: it
 * can be renamed, never removed), the one in use marked, each added one with its "Sync when
 * switching" switch. A row's right-click: Use, Rename…, Show folder, Remove…. "Add account…"
 * under them is the only way to add one. Everything here goes to the core by its own command,
 * never with the form (`@change.stop`, `@submit.stop`: the dialogs' own forms).
 *
 * A Claude account's third line says when its claude.ai sign-in ends (`loginEnds`, asked as the
 * tab shows: SettingsView), and within three days of it, or past it, "Renew sign-in" runs Claude
 * Code's own sign-in again for it (`AccountRenewDialog`). Codex's accounts have none of it.
 *
 * `startAdd`: the Fuel page's "Add account" opened Settings: the add dialog comes up at once.
 * `agent`: whose accounts (none: Claude's, as before); Codex's in Settings › Codex, each a home
 * of its own (`CODEX_HOME`).
 */
const props = defineProps<{ startAdd?: boolean; agent?: Agent }>();

const agent: Agent = props.agent ?? "claude";
/** An agent whose commands name it (Codex's); Claude's are the core's older ones. */
const other = !partOf(agent).bare;
const accounts = computed(() => accountsOf(agent));

const error = ref("");
const adding = ref(false);
const renaming = ref<ClaudeAccount | null>(null);
const removing = ref<ClaudeAccount | null>(null);
const renewing = ref<ClaudeAccount | null>(null);

/** When each one's sign-in ends, by its id: Claude's accounts' alone. */
const ends = computed<Record<string, LoginEndView | null>>(() =>
  Object.fromEntries(accounts.value.map((account) => [account.id, !partOf(agent).signInEnds || account.missing ? null : loginEndView(account.id, now.value)])),
);

/** Its settings, beside its name: shared with the main account's or its own (none for the main). */
function settingsTag(account: ClaudeAccount): string {
  return account.main ? "" : t(account.shared ? "accounts.sharedSettings" : "accounts.ownSettings");
}

const revealLabel = computed(() => t(isMac ? "accounts.menu.revealMac" : isWindows ? "accounts.menu.revealWindows" : "accounts.menu.revealLinux"));

const menu = useNativeMenu();

function rowMenu(event: MouseEvent | MenuPoint, account: ClaudeAccount): void {
  error.value = "";
  void menu.popup(event, [
    { text: t("accounts.menu.use"), enabled: !account.inUse && !account.missing, action: () => void use(account) },
    { text: t("accounts.menu.rename"), action: () => (renaming.value = account) },
    { text: revealLabel.value, enabled: !account.missing, action: () => void act(() => (other ? api.agentAccountReveal(agent, account.id) : api.accountReveal(account.id))) },
    // The main account is never removed: no line for it.
    ...(account.main ? [] : ["separator" as const, { text: t("accounts.menu.remove"), action: () => (removing.value = account) }]),
  ]);
}

/** The row's ⋯: the same menu, under the button. */
function moreMenu(event: MouseEvent, account: ClaudeAccount): void {
  const box = (event.currentTarget as HTMLElement).getBoundingClientRect();
  rowMenu({ clientX: box.left, clientY: box.bottom + 4 }, account);
}

/** A command whose failure is told under the list. */
async function act(run: () => Promise<unknown>): Promise<void> {
  error.value = "";
  try {
    await run();
  } catch (reason) {
    error.value = String(reason);
  }
}

function use(account: ClaudeAccount): Promise<void> {
  return act(() => switchAccount(account.id, agent));
}

function rename(account: ClaudeAccount, name: string): void {
  void act(() => (other ? api.agentAccountRename(agent, account.id, name) : api.accountRename(account.id, name)));
}

async function setSync(account: ClaudeAccount, event: Event): Promise<void> {
  const box = event.target as HTMLInputElement;
  error.value = "";
  try {
    await (other ? api.agentAccountSetSync(agent, account.id, box.checked) : api.accountSetSync(account.id, box.checked));
  } catch (reason) {
    // Not taken: the switch shows what is stored again.
    box.checked = account.sync;
    error.value = String(reason);
  }
}

function openAdd(): void {
  error.value = "";
  adding.value = true;
}

onMounted(() => {
  if (props.startAdd) openAdd();
});
</script>

<template>
  <!-- The canvas's accounts: a row an account, the one in use named so (no bar: a row's bar is an
       agent's state alone, lib/hud/tick); its name with how it stands
       and its settings, under them its folder, plan and when its sign-in ends; at the row's end what
       can be done to it, the rest in its menu (⋯, or a right-click). -->
  <div class="section accounts" role="group" :aria-labelledby="other ? `accounts-section-${agent}` : 'accounts-section'" @change.stop @submit.stop>
    <div :id="other ? `accounts-section-${agent}` : 'accounts-section'" class="section-label">{{ t("accounts.title") }}</div>
    <!-- The main account is there all the same with none added; nothing before the core says. -->
    <div v-if="accounts.length" class="list">
      <div
        v-for="account in accounts"
        :key="account.id"
        data-h="row"
        :class="['account', { missing: account.missing }]"
        @contextmenu.prevent="rowMenu($event, account)"
      >
        <span class="account-text">
          <span class="account-head">
            <span class="account-name">{{ accountName(account) }}</span>
            <span v-if="account.inUse" class="in-use">{{ t("accounts.inUse") }}</span>
            <span v-if="settingsTag(account)" class="tag">{{ settingsTag(account) }}</span>
          </span>
          <span class="account-sub">
            <span class="dir">{{ account.dir }}</span>
            <span v-if="account.missing" class="gone">{{ t("accounts.missing") }}</span>
            <!-- A Codex account whose hook Codex doesn't run yet: the radio can't follow its tabs. -->
            <span v-if="other && account.hook === 'waiting'" class="gone">{{ t("accounts.codexHookWaiting") }}</span>
            <span v-if="account.limits.plan">{{ account.limits.plan }}</span>
            <span v-if="ends[account.id]" :class="['account-end', ends[account.id]?.level]" :title="ends[account.id]?.title ?? undefined">{{ ends[account.id]?.text }}</span>
          </span>
        </span>
        <span class="account-acts">
          <!-- Its sign-in over: renewing it is the thing to do, lit. -->
          <button
            v-if="ends[account.id]?.renew"
            type="button"
            data-h="btn"
            :data-primary="ends[account.id]?.level === 'near' ? undefined : ''"
            class="control renew"
            :aria-label="t('accounts.loginEnd.renewFor', { name: accountName(account) })"
            @click="
              error = '';
              renewing = account;
            "
          >
            {{ t("accounts.loginEnd.renew") }}
          </button>
          <button v-if="!account.inUse && !account.missing" type="button" data-h="btn" class="control" @click="use(account)">{{ t("accounts.menu.use") }}</button>
          <!-- The whole label is the switch's. -->
          <label v-if="!account.main" class="sync">
            {{ t("accounts.syncOnSwitch") }}
            <input type="checkbox" role="switch" data-h="switch" :checked="account.sync" :aria-label="t('accounts.syncOnSwitchFor', { name: accountName(account) })" @change="setSync(account, $event)" />
          </label>
          <button type="button" data-h="btn" data-quiet class="more" aria-haspopup="menu" :aria-label="t('laps.more')" :title="t('laps.more')" @click="moreMenu($event, account)">
            <Icon name="more" :size="14" />
          </button>
        </span>
      </div>
    </div>
    <div class="foot">
      <button type="button" data-h="btn" class="control add" @click="openAdd"><Icon name="plus" :size="13" />{{ t("accounts.addMenu") }}</button>
    </div>
    <p v-if="error" class="error" role="alert">{{ error }}</p>

    <AccountAddDialog v-if="adding" :agent="other ? agent : undefined" @close="adding = false" />
    <RenameDialog
      v-if="renaming"
      :name="accountName(renaming)"
      :project-name="renaming.dir"
      :clearable="renaming.main"
      @save="(name) => renaming && rename(renaming, name)"
      @close="renaming = null"
    />
    <AccountRenewDialog v-if="renewing" :account="renewing" @close="renewing = null" />
    <AccountRemoveDialog v-if="removing" :account="removing" :agent="other ? agent : undefined" @close="removing = null" />
  </div>
</template>

<style scoped src="./settings.css"></style>
<style scoped>
.accounts {
  display: flex;
  flex-direction: column;
  font-size: 13px;
}

/* Its name, as a tab's part's, a little closer to its rows. */
.accounts > .section-label {
  margin-bottom: 4px;
}

.list {
  display: flex;
  flex-direction: column;
  gap: 2px;
  margin-top: 4px;
}

/* A row a little wider than its words, the kit's tick at its start for the one in use. */
.account {
  min-height: 54px;
  margin: 0 -12px;
  padding: 8px 12px 8px 18px;
  box-sizing: border-box;
  display: flex;
  align-items: center;
  gap: 12px;
}

.account-text {
  flex-grow: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.account-head {
  min-width: 0;
  display: flex;
  align-items: center;
  gap: 9px;
}

.account-name {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 13px;
  font-weight: 500;
  color: var(--ink);
}

.in-use {
  flex-shrink: 0;
  font-size: 11px;
  color: var(--run-text);
}

.tag {
  flex-shrink: 0;
  font-size: 11px;
  color: var(--faint);
  white-space: nowrap;
}

.account-sub {
  min-width: 0;
  display: flex;
  align-items: center;
  gap: 14px;
  overflow: hidden;
  white-space: nowrap;
  font-size: 11.5px;
  color: var(--muted);
}

.account-sub > span {
  flex-shrink: 0;
}

.account-sub > .account-end {
  flex-shrink: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
}

.dir {
  font-family: var(--mono, var(--font-mono));
  color: var(--faint);
}

/* When its sign-in ends: plain while far, in the warning's colour within three days, the crash's
   once past. */
.account-end.near {
  color: var(--warn-text);
}

.account-end.ended,
.account-end.out {
  color: var(--bad-text);
}

.gone {
  color: var(--warn-text);
}

.account.missing .account-name {
  color: var(--soft);
}

.account-acts {
  flex-shrink: 0;
  display: inline-flex;
  align-items: center;
  gap: 8px;
}

.sync {
  display: inline-flex;
  align-items: center;
  gap: 10px;
  margin-left: 4px;
  font-size: 12px;
  color: var(--soft);
  white-space: nowrap;
}

.more {
  width: 26px;
  height: 26px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  padding: 0;
  color: var(--soft);
}

.foot {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-top: 12px;
}

.add {
  display: inline-flex;
  align-items: center;
  gap: 7px;
}

.accounts > .error {
  margin-top: 8px;
}
</style>
