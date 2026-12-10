<script setup lang="ts">
// Posta: every account's mail on one page, in three columns (the user's pick, Y1): the folders (the
// smart ones, each account's own, the projects mail is bound to), the list of the folder picked,
// grouped by day, and the mail picked, whole (MailRead). The composer floats over the page
// (MailCompose); a mail sent waits ten seconds at the page's foot, to be sent at once or taken back.
// J/K move along the list, R replies, E archives, Delete puts the mail in the trash, while the
// keyboard isn't in a field. What the servers hold is asked of the core as the page shows and as it
// says something changed (`mail-changed`); none of it outlives the page.
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";

import Icon from "../../components/Icon.vue";
import Spinner from "../../components/Spinner.vue";
import { t } from "../../lib/i18n";
import {
  accountName,
  accountView,
  composer,
  dayLabel,
  failedBack,
  loadMailView,
  loadOutbox,
  mailChanged,
  mailPick,
  mailSettingsAsked,
  mailSummary,
  mailView,
  lostText,
  needsUser,
  newMail,
  openDraft,
  openReply,
  outbox,
  problemText,
  quoteOf,
  reopenFailed,
  sendNow,
  sentShown,
  shortWhen,
  stateText,
  undoSend,
  who,
} from "../../lib/mail";
import { api, now, snapshot } from "../../lib/store";
import type { MailBody, MailFolder, MailItem, MailList, MailProvider, MailScope } from "../../lib/types";
import MailAddDialog from "./MailAddDialog.vue";
import MailCompose from "./MailCompose.vue";
import MailRead from "./MailRead.vue";

const emit = defineEmits<{ openSettings: [] }>();

/* ---------- the folders ---------- */

type Smart = "inbox" | "sent" | "drafts" | "archive";
const SMART: Array<{
  id: Smart;
  icon: "inbox" | "send" | "pencil" | "archive";
  label: "mail.folder.inbox" | "mail.folder.sent" | "mail.folder.drafts" | "mail.folder.archive";
}> = [
  { id: "inbox", icon: "inbox", label: "mail.folder.inbox" },
  { id: "sent", icon: "send", label: "mail.folder.sent" },
  { id: "drafts", icon: "pencil", label: "mail.folder.drafts" },
  { id: "archive", icon: "archive", label: "mail.folder.archive" },
];

const scope = ref<MailScope>({ kind: "inbox" });

function keyOf(each: MailScope): string {
  if (each.kind === "folder") return `folder:${each.account}:${each.path}`;
  if (each.kind === "project") return `project:${each.path}`;
  return each.kind;
}
const scopeKey = computed(() => keyOf(scope.value));

const accounts = computed(() => mailSummary.value?.accounts ?? []);
const noAccounts = computed(() => !accounts.value.length);
const unreadAll = computed(() => accounts.value.reduce((sum, account) => sum + account.unread, 0));

function smartCount(id: Smart): number {
  if (id === "inbox") return unreadAll.value;
  return 0;
}

const folders = ref<MailFolder[]>([]);
/** The accounts whose folders are unfolded, by id. */
const unfolded = ref(new Set<string>());

function inboxOf(account: string): string {
  return folders.value.find((folder) => folder.account === account && folder.role === "inbox")?.path ?? "INBOX";
}

/** An account's own folders and labels, under its row while it is unfolded. */
function foldersOf(account: string): MailFolder[] {
  return folders.value.filter((folder) => folder.account === account);
}

function fold(account: string): void {
  const next = new Set(unfolded.value);
  if (next.has(account)) next.delete(account);
  else next.add(account);
  unfolded.value = next;
}

/** The projects mail is bound to: by a rule, or seen bound in a list this page showed. */
const seenProjects = ref(new Set<string>());
const projects = computed(() => {
  const paths = new Set<string>(seenProjects.value);
  for (const group of mailView.value?.rules ?? []) if (group.rules.length) paths.add(group.path);
  const listed = snapshot.value?.projects ?? [];
  return listed.filter((project) => paths.has(project.path)).map((project) => ({ path: project.path, name: project.name }));
});

/** Every row of the column, in its order, for ↑/↓. */
const folderKeys = computed<MailScope[]>(() => {
  const out: MailScope[] = SMART.map((smart) => ({ kind: smart.id }) as MailScope);
  for (const account of accounts.value) {
    out.push({ kind: "folder", account: account.id, path: inboxOf(account.id) });
    if (unfolded.value.has(account.id))
      for (const folder of foldersOf(account.id)) if (folder.selectable && folder.role !== "inbox") out.push({ kind: "folder", account: account.id, path: folder.path });
  }
  for (const project of projects.value) out.push({ kind: "project", path: project.path });
  return out;
});

function pickScope(next: MailScope): void {
  if (keyOf(next) === scopeKey.value) return;
  scope.value = next;
}

function onFolderKey(event: KeyboardEvent): void {
  if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
  event.preventDefault();
  const keys = folderKeys.value;
  const at = keys.findIndex((each) => keyOf(each) === scopeKey.value);
  const next = keys[Math.min(keys.length - 1, Math.max(0, at + (event.key === "ArrowDown" ? 1 : -1)))];
  if (next) pickScope(next);
}

async function loadFolders(): Promise<void> {
  try {
    folders.value = await api.mailFolders();
  } catch {
    // The accounts' rows stay without their folders until the next change.
  }
}

/* ---------- the list ---------- */

const typed = ref("");
const searched = ref("");
let searchTimer: number | undefined;
watch(typed, (value) => {
  window.clearTimeout(searchTimer);
  searchTimer = window.setTimeout(() => (searched.value = value.trim()), 350);
});

function searchNow(): void {
  window.clearTimeout(searchTimer);
  searched.value = typed.value.trim();
}

function onSearchKey(event: KeyboardEvent): void {
  if (event.key === "Enter") searchNow();
  else if (event.key === "Escape" && typed.value) {
    event.preventDefault();
    typed.value = "";
    searchNow();
  }
}

const list = ref<MailList | null>(null);
const listing = ref(false);
const listError = ref("");
/** What an action on a mail couldn't do. */
const actionError = ref("");
let listAsk = 0;

async function loadList(quiet = false): Promise<void> {
  const mine = ++listAsk;
  if (!quiet) listing.value = true;
  try {
    const got = await api.mailList(scope.value, searched.value);
    if (mine !== listAsk) return;
    list.value = got;
    listError.value = "";
    const bound = got.items.flatMap((item) => (item.project ? [item.project] : []));
    if (bound.some((path) => !seenProjects.value.has(path))) seenProjects.value = new Set([...seenProjects.value, ...bound]);
  } catch (reason) {
    if (mine === listAsk) listError.value = problemText(reason, scope.value.kind === "folder" ? accountView(scope.value.account)?.provider : undefined);
  } finally {
    if (mine === listAsk) listing.value = false;
  }
}

watch([scopeKey, searched], () => {
  selected.value = null;
  list.value = null;
  void loadList();
});

const items = computed<MailItem[]>(() => [...(list.value?.items ?? [])].sort((a, b) => b.date - a.date));

const groups = computed(() => {
  const out: Array<{ label: string; items: MailItem[] }> = [];
  for (const item of items.value) {
    const label = dayLabel(item.date, now.value);
    const last = out[out.length - 1];
    if (last?.label === label) last.items.push(item);
    else out.push({ label, items: [item] });
  }
  return out;
});

/** Accounts that need the user, over the list: their mail isn't in it until they are reconnected.
 * In an account's own folders only that account's; in a list of every account's mail, each one. */
const lost = computed(() => {
  const own = scope.value.kind === "folder" ? scope.value.account : null;
  return accounts.value.filter((account) => needsUser(account.state) && (!own || account.id === own));
});
/** The folder's own account is the one missing: its strip says why, so the list's error doesn't. */
const ownLost = computed(() => scope.value.kind === "folder" && lost.value.length > 0);
const retrying = ref<string | null>(null);

/** A mailbox that didn't open, tried again now (IMAP was just turned on). */
async function retry(id: string): Promise<void> {
  if (retrying.value) return;
  retrying.value = id;
  actionError.value = "";
  try {
    await api.mailAccountRetry(id);
  } catch (reason) {
    actionError.value = problemText(reason);
  } finally {
    retrying.value = null;
  }
}

const drafts = computed(() => scope.value.kind === "drafts");

/* ---------- the mail picked ---------- */

const selected = ref<string | null>(null);
const body = ref<MailBody | null>(null);
const reading = ref(false);
const readError = ref("");
let readAsk = 0;

const pickedItem = computed(() => items.value.find((item) => item.id === selected.value) ?? (body.value?.item.id === selected.value ? body.value.item : null));

watch(selected, async (id) => {
  const mine = ++readAsk;
  body.value = null;
  readError.value = "";
  if (!id) return;
  reading.value = true;
  try {
    const got = await api.mailOpen(id);
    if (mine !== readAsk) return;
    body.value = got;
    patch(got.item);
  } catch (reason) {
    if (mine === readAsk) readError.value = problemText(reason);
  } finally {
    if (mine === readAsk) reading.value = false;
  }
});

/** A click on a row: a draft opens in the composer, any other mail in the reading pane. */
async function pick(item: MailItem): Promise<void> {
  actionError.value = "";
  if (item.draft || drafts.value) {
    try {
      await openDraft(item.id);
    } catch (reason) {
      actionError.value = problemText(reason);
    }
    return;
  }
  selected.value = item.id;
}

/** The list's copy of a mail, as the core last told it. */
function patch(next: MailItem): void {
  if (body.value?.item.id === next.id && body.value.item !== next) body.value = { ...body.value, item: next };
  if (!list.value) return;
  list.value = { ...list.value, items: list.value.items.map((item) => (item.id === next.id ? next : item)) };
  if (next.project && !seenProjects.value.has(next.project)) seenProjects.value = new Set([...seenProjects.value, next.project]);
}

/** Gone from the list (archived, in the trash): the next mail is picked, else the one before. */
function drop(ids: string[]): void {
  const all = items.value;
  const at = all.findIndex((item) => item.id === selected.value);
  const left = all.filter((item) => !ids.includes(item.id));
  if (list.value) list.value = { ...list.value, items: list.value.items.filter((item) => !ids.includes(item.id)) };
  if (selected.value && ids.includes(selected.value)) {
    const next = all.slice(at + 1).find((item) => !ids.includes(item.id)) ?? left[left.length - 1] ?? null;
    selected.value = next?.id ?? null;
  }
}

async function archive(ids: string[]): Promise<void> {
  if (!ids.length) return;
  actionError.value = "";
  drop(ids);
  try {
    await api.mailArchive(ids);
  } catch (reason) {
    actionError.value = problemText(reason);
    void loadList(true);
  }
}

async function trash(ids: string[]): Promise<void> {
  if (!ids.length) return;
  actionError.value = "";
  drop(ids);
  try {
    await api.mailTrash(ids);
  } catch (reason) {
    actionError.value = problemText(reason);
    void loadList(true);
  }
}

async function mark(item: MailItem, what: "seen" | "flagged", on: boolean): Promise<void> {
  actionError.value = "";
  const next = what === "seen" ? { ...item, seen: on } : { ...item, flagged: on };
  patch(next);
  if (body.value?.item.id === item.id) body.value = { ...body.value, item: next };
  try {
    await api.mailMark([item.id], what, on);
  } catch (reason) {
    actionError.value = problemText(reason);
    patch(item);
  }
}

function canArchive(item: MailItem | null): boolean {
  return !!item && !!accountView(item.account)?.roles.archive;
}

/* ---------- keys ---------- */

const listEl = ref<HTMLElement | null>(null);

function move(by: number): void {
  const all = items.value.filter((item) => !item.draft);
  if (!all.length) return;
  const at = all.findIndex((item) => item.id === selected.value);
  const next = all[at < 0 ? 0 : Math.min(all.length - 1, Math.max(0, at + by))];
  if (!next) return;
  selected.value = next.id;
  void nextTick(() => listEl.value?.querySelector(`[data-mail="${CSS.escape(next.id)}"]`)?.scrollIntoView({ block: "nearest" }));
}

function inField(el: Element | null): boolean {
  if (!(el instanceof HTMLElement)) return false;
  return el.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(el.tagName) || !!el.closest(".mail-compose");
}

function onKey(event: KeyboardEvent): void {
  if (event.defaultPrevented || event.metaKey || event.ctrlKey || event.altKey || event.isComposing) return;
  if (document.querySelector("dialog[open]") || inField(document.activeElement)) return;
  const item = pickedItem.value;
  const key = event.key.toLowerCase();
  if (key === "j") move(1);
  else if (key === "k") move(-1);
  else if (key === "r" && body.value && item) openReply(body.value, false, quoteOf(body.value));
  else if (key === "e" && item && canArchive(item)) void archive([item.id]);
  else if ((event.key === "Delete" || event.key === "Backspace") && item) void trash([item.id]);
  else return;
  event.preventDefault();
}

function onListKey(event: KeyboardEvent): void {
  if (event.key === "ArrowDown" || event.key === "ArrowUp") {
    event.preventDefault();
    move(event.key === "ArrowDown" ? 1 : -1);
  }
}

/* ---------- the outbox at the page's foot ---------- */

const tick = ref(Date.now());
let ticker: number | undefined;

const strips = computed(() => {
  const shown = sentShown.value;
  return outbox.value.filter((box) => box.state === "waiting" || box.state === "sending" || (box.state === "sent" && (shown.get(box.nonce) ?? 0) > tick.value));
});

watch(
  () => strips.value.length > 0,
  (any) => {
    window.clearInterval(ticker);
    ticker = undefined;
    if (any) ticker = window.setInterval(() => (tick.value = Date.now()), 250);
  },
  { immediate: true },
);

function secondsLeft(at: number): number {
  return Math.max(0, Math.ceil((at - tick.value) / 1000));
}

/** The strip's buttons: one at a time, a spinner on the one pressed. */
const stripBusy = ref<string | null>(null);
const stripError = ref("");

async function stripAct(nonce: string, what: "now" | "undo"): Promise<void> {
  if (stripBusy.value) return;
  stripBusy.value = `${nonce}:${what}`;
  stripError.value = "";
  try {
    if (what === "now") await sendNow(nonce);
    else await undoSend(nonce);
  } catch (reason) {
    stripError.value = problemText(reason);
  } finally {
    stripBusy.value = null;
  }
}

/* ---------- the page ---------- */

const adding = ref(false);
/** The provider the add dialog opens on (a button of the empty page), else its choice. */
const addStart = ref<MailProvider | undefined>(undefined);
/** Brand names, the same in every language. */
const PROVIDERS: Array<{ id: MailProvider; name: string }> = [
  { id: "google", name: "Google" },
  { id: "microsoft", name: "Microsoft" },
  { id: "imap", name: "IMAP" },
];
function addWith(start: MailProvider | undefined): void {
  addStart.value = start;
  adding.value = true;
}

function reconnect(): void {
  mailSettingsAsked.value = true;
  emit("openSettings");
}

let changedTimer: number | undefined;
watch(mailChanged, () => {
  window.clearTimeout(changedTimer);
  changedTimer = window.setTimeout(() => {
    void loadList(true);
    void loadFolders();
  }, 400);
});

// A notification's click: that mail, in the inbox.
watch(
  mailPick,
  (id) => {
    if (!id) return;
    mailPick.value = null;
    if (scope.value.kind !== "inbox") scope.value = { kind: "inbox" };
    void nextTick(() => (selected.value = id));
  },
  { immediate: true },
);

const subtitle = computed(() => {
  if (noAccounts.value) return t("mail.subtitle.none");
  return `${t("mail.subtitle.accounts", { count: accounts.value.length })} · ${t("mail.subtitle.unread", { count: unreadAll.value })}`;
});

const projectName = (path: string): string => snapshot.value?.projects.find((project) => project.path === path)?.name ?? path.split("/").pop() ?? path;

onMounted(() => {
  void loadMailView();
  void loadFolders();
  void loadOutbox();
  void loadList();
  window.addEventListener("keydown", onKey);
});

onBeforeUnmount(() => {
  window.removeEventListener("keydown", onKey);
  window.clearInterval(ticker);
  window.clearTimeout(searchTimer);
  window.clearTimeout(changedTimer);
  // The mail read leaves with the page.
  body.value = null;
  list.value = null;
});
</script>

<template>
  <main class="mail-page">
    <header class="bar" data-tauri-drag-region>
      <div class="heading">
        <span class="title">{{ t("mail.nav") }}</span>
        <span class="subtitle">{{ subtitle }}</span>
      </div>
      <span class="grow" data-tauri-drag-region></span>
      <template v-if="!noAccounts">
        <label class="search" data-h="field">
          <Icon name="search" :size="13" />
          <input v-model="typed" type="search" spellcheck="false" autocomplete="off" :placeholder="t('mail.search')" :aria-label="t('mail.search')" @keydown="onSearchKey" />
          <Spinner v-if="listing && searched" :size="11" />
        </label>
        <button type="button" class="newb" data-h="btn" data-primary data-cut="5" @click="newMail()">
          <Icon name="pencil" :size="13" /><span>{{ t("mail.new") }}</span>
        </button>
      </template>
    </header>

    <!-- No account yet: what it is, and the way to add one. -->
    <!-- One sheet across the page: its top level (no side to rise toward), its corners cut as the
         columns' outer ones are. -->
    <div v-if="noAccounts" class="body solo">
      <section class="col" data-h="sheet" data-bend="none" data-cut="4 14 4 14" data-grid="0 0 0 0">
        <div class="empty">
          <Icon name="mail" :size="26" />
          <b>{{ t("mail.empty.title") }}</b>
          <span>{{ t("mail.empty.body") }}</span>
          <div class="eacts">
            <button type="button" class="ab" data-h="btn" data-primary data-cut="5" @click="addWith(undefined)">
              <Icon name="plus" :size="13" /><span>{{ t("mail.account.add") }}</span>
            </button>
          </div>
          <div class="eprov">
            <button v-for="each in PROVIDERS" :key="each.id" type="button" data-h="btn" data-cut="4" @click="addWith(each.id)">{{ each.name }}</button>
          </div>
        </div>
      </section>
    </div>

    <div v-else class="body three">
      <!-- The folders: the smart ones, each account's, the projects mail is bound to. -->
      <section class="fcol" data-h="sheet" data-bend="left" data-cut="4 14 4 14" data-grid="0 0 0 0">
        <div class="list" data-h="list" role="listbox" tabindex="0" :aria-label="t('mail.folders')" @keydown="onFolderKey">
          <div
            v-for="smart in SMART"
            :key="smart.id"
            role="option"
            data-h="row"
            :aria-selected="scopeKey === smart.id"
            :data-on="scopeKey === smart.id ? '1' : undefined"
            :class="['frow', { on: scopeKey === smart.id }]"
            @click="pickScope({ kind: smart.id })"
          >
            <Icon :name="smart.icon" :size="14" /><span class="fl">{{ t(smart.label) }}</span
            ><span v-if="smartCount(smart.id)" class="fn">{{ smartCount(smart.id) }}</span>
          </div>

          <div class="gl section-label">{{ t("mail.accounts") }}</div>
          <template v-for="account in accounts" :key="account.id">
            <div
              role="option"
              data-h="row"
              :aria-selected="scopeKey === `folder:${account.id}:${inboxOf(account.id)}`"
              :data-on="scopeKey === `folder:${account.id}:${inboxOf(account.id)}` ? '1' : undefined"
              :data-state="needsUser(account.state) || account.state === 'offline' ? 'warn' : undefined"
              data-tick="2"
              :class="['frow', 'acc', { on: scopeKey === `folder:${account.id}:${inboxOf(account.id)}`, faded: account.state === 'off' }]"
              :title="stateText(account.state, accountView(account.id)?.provider) ?? undefined"
              @click="pickScope({ kind: 'folder', account: account.id, path: inboxOf(account.id) })"
            >
              <button
                type="button"
                :class="['chev', { open: unfolded.has(account.id), none: !foldersOf(account.id).length }]"
                data-h="btn"
                data-quiet
                tabindex="-1"
                :aria-label="t(unfolded.has(account.id) ? 'common.collapse' : 'common.expand')"
                :aria-expanded="unfolded.has(account.id)"
                @click.stop="fold(account.id)"
              >
                <Icon name="chevron" :size="10" />
              </button>
              <span class="fl fst"
                ><span class="fln">{{ account.name }}</span
                ><span v-if="accountView(account.id)?.address && accountView(account.id)?.address !== account.name" class="fad">{{
                  accountView(account.id)?.address
                }}</span></span
              >
              <Icon v-if="needsUser(account.state)" :name="account.state === 'noMailbox' ? 'inbox' : 'lock'" :size="12" class="fwarn" />
              <Icon v-else-if="account.state === 'offline'" name="wifi-off" :size="12" class="fwarn" />
              <Spinner v-else-if="account.state === 'connecting'" :size="10" class="fspin" />
              <span v-if="account.unread" class="fn">{{ account.unread }}</span>
            </div>
            <template v-if="unfolded.has(account.id)">
              <div
                v-for="folder in foldersOf(account.id).filter((each) => each.role !== 'inbox')"
                :key="`${account.id}:${folder.path}`"
                role="option"
                data-h="row"
                :aria-selected="scopeKey === `folder:${account.id}:${folder.path}`"
                :aria-disabled="!folder.selectable"
                :data-on="scopeKey === `folder:${account.id}:${folder.path}` ? '1' : undefined"
                :class="['frow', 'sub', { on: scopeKey === `folder:${account.id}:${folder.path}`, inert: !folder.selectable }]"
                :style="{ paddingLeft: `${44 + folder.depth * 12}px` }"
                @click="folder.selectable && pickScope({ kind: 'folder', account: account.id, path: folder.path })"
              >
                <span class="fl">{{ folder.name }}</span><span v-if="folder.unread" class="fn">{{ folder.unread }}</span>
              </div>
            </template>
          </template>

          <template v-if="projects.length">
            <div class="gl section-label">{{ t("mail.projects") }}</div>
            <div
              v-for="project in projects"
              :key="project.path"
              role="option"
              data-h="row"
              :aria-selected="scopeKey === `project:${project.path}`"
              :data-on="scopeKey === `project:${project.path}` ? '1' : undefined"
              :class="['frow', { on: scopeKey === `project:${project.path}` }]"
              @click="pickScope({ kind: 'project', path: project.path })"
            >
              <span class="pmono">{{ project.name }}</span>
            </div>
          </template>
        </div>
      </section>

      <!-- The list of the folder picked, by day: a middle column, level, cut as the board's are. -->
      <section class="lcol" data-h="sheet" data-bend="none" data-cut="12 12 4 4" data-grid="0 0 0 0">
        <div v-for="account in lost" :key="account.id" class="estrip" data-h="row" data-state="warn" data-tick="2">
          <Icon :name="account.state === 'noMailbox' ? 'inbox' : 'lock'" :size="13" />
          <span class="et">{{ lostText(account.state, accountView(account.id)?.provider, account.name) }}</span>
          <button v-if="account.state === 'noMailbox'" type="button" class="ab sm" data-h="btn" data-cut="3" :disabled="!!retrying" @click="retry(account.id)">
            <span :class="{ hidden: retrying === account.id }">{{ t("mail.retry") }}</span><Spinner v-if="retrying === account.id" class="over" :size="11" />
          </button>
          <button v-else type="button" class="ab sm" data-h="btn" data-cut="3" @click="reconnect">{{ t("mail.reconnect") }}</button>
        </div>
        <p v-if="list?.partial.length" class="quiet">{{ t("mail.partial", { count: list.partial.length }) }}</p>
        <p v-if="listError && !ownLost" class="quiet bad" role="alert">{{ listError }}</p>
        <p v-if="actionError" class="quiet bad" role="alert">{{ actionError }}</p>

        <div v-if="!list && listing" class="lwait"><Spinner :size="16" /></div>
        <div v-else-if="list && !items.length" class="lnone">{{ t(searched ? "mail.list.noMatch" : "mail.list.empty") }}</div>
        <div v-else ref="listEl" class="list" data-h="list" role="listbox" tabindex="0" :aria-label="t('mail.list')" @keydown="onListKey">
          <template v-for="group in groups" :key="group.label">
            <div class="gl section-label">{{ group.label }}</div>
            <div
              v-for="item in group.items"
              :key="item.id"
              role="option"
              data-h="row"
              :data-mail="item.id"
              :aria-selected="selected === item.id"
              :data-on="selected === item.id ? '1' : undefined"
              data-tick="2"
              :class="['r1', { on: selected === item.id, unread: !item.seen }]"
              @click="pick(item)"
            >
              <span class="r1a">
                <i v-if="!item.seen" class="ud" data-h="dot" data-tone="white"></i>
                <b>{{ drafts || item.draft ? item.to.map(who).join(", ") || t("mail.draft.noOne") : who(item.from) }}</b>
                <Icon v-if="item.flagged" name="flag" :size="11" class="mk" />
                <Icon v-if="item.attachments" name="paperclip" :size="11" class="mk" />
                <span class="t">{{ shortWhen(item.date, now) }}</span>
              </span>
              <span class="r1b"
                ><span class="sj">{{ item.subject || t("mail.noSubject") }}</span
                ><span v-if="item.thread > 1" class="th">{{ item.thread }}</span></span
              >
              <span class="r1c">
                <span class="acn">{{ accountName(item.account) }}</span>
                <template v-if="item.project">
                  · <span class="pj">{{ projectName(item.project) }}</span></template
                >
                <template v-if="item.snippet"> · {{ item.snippet }}</template>
              </span>
            </div>
          </template>
          <div v-if="list?.more" class="lmore">{{ t("mail.list.more") }}</div>
        </div>
      </section>

      <!-- The mail picked, whole. -->
      <section class="side" data-h="sheet" data-bend="right" data-cut="14 4 14 4" data-grid="0 0 0 0">
        <MailRead
          v-if="selected && pickedItem"
          :key="selected"
          :item="pickedItem"
          :body="body"
          :reading="reading"
          :error="readError"
          @archive="archive([$event])"
          @trash="trash([$event])"
          @mark="(item, what, on) => mark(item, what, on)"
          @changed="patch"
          @select="selected = $event"
          @reconnect="reconnect"
        />
        <div v-else-if="selected && reading" class="rwait" data-h="pane" data-cut="8 8 8 8" data-alpha="1.8"><Spinner :size="16" /></div>
        <div v-else-if="selected && readError" class="rnone bad">{{ readError }}</div>
        <div v-else class="rnone">{{ t("mail.read.none") }}</div>
      </section>
    </div>

    <!-- Sent, and still to be taken back: the ten seconds, "Şimdi gönder" and "Geri al". -->
    <div v-if="strips.length || failedBack.length" class="outbox">
      <div v-for="box in strips" :key="box.nonce" class="ostrip" data-h="pane" data-cut="6 6 6 6">
        <template v-if="box.state === 'waiting'">
          <Icon name="send" :size="13" />
          <span class="ow"
            >{{ t("mail.outbox.waiting") }} · <b class="num">{{ secondsLeft(box.at) }}</b></span
          >
          <span class="os">{{ box.subject || t("mail.noSubject") }}</span>
          <button type="button" class="ab sm" data-h="btn" data-cut="3" :disabled="!!stripBusy" @click="stripAct(box.nonce, 'now')">
            <span :class="{ hidden: stripBusy === `${box.nonce}:now` }">{{ t("mail.outbox.now") }}</span>
            <Spinner v-if="stripBusy === `${box.nonce}:now`" class="over" :size="11" />
          </button>
          <button type="button" class="ab sm" data-h="btn" data-primary data-cut="3" :disabled="!!stripBusy" @click="stripAct(box.nonce, 'undo')">
            <span :class="{ hidden: stripBusy === `${box.nonce}:undo` }">{{ t("mail.outbox.undo") }}</span>
            <Spinner v-if="stripBusy === `${box.nonce}:undo`" class="over" :size="11" />
          </button>
        </template>
        <template v-else-if="box.state === 'sending'">
          <Spinner :size="12" />
          <span class="ow">{{ t("mail.outbox.sending") }}</span>
          <span class="os">{{ box.subject || t("mail.noSubject") }}</span>
        </template>
        <template v-else>
          <Icon name="check" :size="13" class="ok" />
          <span class="ow">{{ t("mail.outbox.sent") }}</span>
          <span class="os">{{ box.subject || t("mail.noSubject") }}</span>
        </template>
      </div>
      <div v-for="back in failedBack" :key="back.key" class="ostrip" data-h="pane" data-cut="6 6 6 6">
        <Icon v-if="back.problem === 'timeout'" name="info" :size="13" class="warn" />
        <Icon v-else-if="back.problem" name="close" :size="13" class="bad" />
        <Icon v-else name="pencil" :size="13" />
        <span class="ow">{{ t(back.problem === "timeout" ? "mail.outbox.unsure" : back.problem ? "mail.outbox.failed" : "mail.outbox.back") }}</span>
        <span class="os">{{ back.draft.subject || t("mail.noSubject") }}</span>
        <button type="button" class="ab sm" data-h="btn" data-primary data-cut="3" @click="reopenFailed(back)">{{ t("common.open") }}</button>
      </div>
      <p v-if="stripError" class="quiet bad" role="alert">{{ stripError }}</p>
    </div>

    <MailCompose v-if="composer" :key="composer.key" />
    <MailAddDialog v-if="adding" :start="addStart" @close="adding = false" />
  </main>
</template>

<style scoped src="./reset.css"></style>
<style scoped>
.mail-page {
  position: relative;
  flex-grow: 1;
  min-width: 0;
  min-height: 0;
  display: flex;
  flex-direction: column;
  overflow: clip;
}
.bar {
  height: 56px;
  flex-shrink: 0;
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 0 18px 0 22px;
}
.heading {
  display: flex;
  flex-direction: column;
}
.title {
  font-size: 15px;
  font-weight: 600;
  color: var(--text-strong);
}
.subtitle {
  font-size: 12px;
  color: var(--text-subtle);
}
.grow {
  flex: 1;
  align-self: stretch;
}
.search {
  display: flex;
  align-items: center;
  gap: 7px;
  height: 28px;
  width: 220px;
  padding: 0 10px;
  color: var(--text-faint);
}
.search input {
  flex: 1;
  min-width: 0;
  border: 0;
  outline: 0;
  background: transparent;
  color: var(--text);
  font: inherit;
  font-size: 12.5px;
  -webkit-user-select: text;
  user-select: text;
}
.search input::-webkit-search-cancel-button {
  display: none;
}
.newb,
.ab {
  position: relative;
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 28px;
  padding: 0 12px 0 10px;
  font-size: 12.5px;
  white-space: nowrap;
  color: var(--text-strong);
}
.ab.sm {
  height: 24px;
  font-size: 12px;
  padding: 0 10px;
  color: var(--text-soft);
}
.ab.sm[data-primary] {
  color: var(--text-strong);
}
.hidden {
  visibility: hidden;
}
.over {
  position: absolute;
  inset: 0;
  margin: auto;
}
.body {
  flex: 1;
  min-height: 0;
  display: grid;
  gap: 14px;
  padding: 20px 14px 14px;
}
.body.solo {
  grid-template-columns: minmax(0, 1fr);
}
.body.three {
  grid-template-columns: 216px 400px minmax(0, 1fr);
}
.col,
.fcol,
.lcol {
  padding: 12px 10px;
  display: flex;
  flex-direction: column;
  overflow: auto;
  min-height: 0;
}
.side {
  min-height: 0;
  min-width: 0;
  overflow: hidden;
  display: flex;
  flex-direction: column;
}
.list {
  display: flex;
  flex-direction: column;
  gap: 2px;
  outline: none;
}
.gl {
  padding: 14px 12px 6px;
  display: flex;
  gap: 8px;
}
.gl:first-child {
  padding-top: 4px;
}
.ud {
  width: 7px;
  height: 7px;
  flex-shrink: 0;
  display: inline-block;
  border-radius: 50%;
}
/* The folders */
.frow {
  display: flex;
  align-items: center;
  gap: 10px;
  height: 32px;
  padding: 0 10px 0 12px;
  text-align: left;
  font-size: 13px;
  color: var(--text-nav);
  cursor: pointer;
}
.frow.on {
  color: var(--text-strong);
}
.frow.faded {
  opacity: 0.55;
}
.frow.sub {
  height: 28px;
  font-size: 12.5px;
}
/* An account's row: its name, and under it, faint, the address it reads. */
.frow.acc {
  height: auto;
  min-height: 32px;
  padding-top: 5px;
  padding-bottom: 5px;
}
.fst {
  display: flex;
  flex-direction: column;
  gap: 1px;
  line-height: 1.3;
}
.fln,
.fad {
  overflow: hidden;
  text-overflow: ellipsis;
}
.fad {
  font-size: 11px;
  color: var(--text-faint);
}
.frow.inert {
  cursor: default;
  color: var(--text-faint);
}
.chev {
  width: 18px;
  height: 18px;
  margin: 0 -4px 0 -4px;
  flex-shrink: 0;
  color: var(--text-muted);
  transition: transform 0.15s ease;
  cursor: pointer;
}
.chev.open {
  transform: rotate(90deg);
}
.chev.none {
  visibility: hidden;
}
.fl {
  flex: 1;
  min-width: 0;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.fn {
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--text-muted);
}
.fwarn {
  flex-shrink: 0;
  color: var(--warn-text);
}
.fspin {
  color: var(--text-faint);
}
.pmono {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-family: var(--font-mono);
  font-size: 12px;
  color: var(--text-soft);
}
/* The list */
.r1 {
  display: flex;
  flex-direction: column;
  align-items: stretch;
  min-width: 0;
  gap: 3px;
  padding: 10px 12px 10px 14px;
  text-align: left;
  cursor: pointer;
}
.r1a {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}
.r1a b {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-weight: 500;
  font-size: 13px;
  color: var(--text-muted);
}
.r1.unread .r1a b {
  color: var(--text-strong);
}
.mk {
  flex-shrink: 0;
  color: var(--text-faint);
}
.r1a .t {
  flex-shrink: 0;
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--text-subtle);
}
.r1b {
  display: flex;
  align-items: baseline;
  gap: 8px;
  min-width: 0;
  font-size: 12.5px;
  color: var(--text-soft);
}
.sj {
  min-width: 0;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.th {
  flex-shrink: 0;
  font-family: var(--font-mono);
  font-size: 10.5px;
  color: var(--text-faint);
}
.r1c {
  min-width: 0;
  font-size: 12px;
  color: var(--text-faint);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.acn {
  color: var(--text-subtle);
}
.pj {
  font-family: var(--font-mono);
  font-size: 11.5px;
  color: var(--text-soft);
}
.estrip {
  display: flex;
  align-items: center;
  gap: 10px;
  margin: 0 2px 8px;
  padding: 8px 10px 8px 14px;
  font-size: 12.5px;
  color: var(--warn-text);
}
.et {
  flex: 1;
  min-width: 0;
  color: var(--text-soft);
  line-height: 1.4;
}
.quiet {
  margin: 0 12px 8px;
  font-size: 12px;
  line-height: 1.45;
  color: var(--text-faint);
}
.quiet.bad,
.rnone.bad {
  color: var(--bad-text);
}
/* A mail on its way that the list doesn't hold yet: the pane it will stand in, as MailRead's. */
.rwait {
  flex: 1;
  display: flex;
  align-items: center;
  justify-content: center;
  margin: 18px 22px;
  min-height: 120px;
}
.lwait,
.lnone,
.rnone {
  margin: auto;
  padding: 24px;
  font-size: 12.5px;
  color: var(--text-faint);
  text-align: center;
}
.lmore {
  padding: 12px;
  font-size: 11.5px;
  color: var(--text-faint);
  text-align: center;
}
/* No account yet */
.empty {
  margin: auto;
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 8px;
  text-align: center;
  max-width: 440px;
  color: var(--text-subtle);
  font-size: 12.5px;
  line-height: 1.55;
}
.empty svg {
  color: var(--text-faint);
  margin-bottom: 6px;
}
.empty b {
  font-weight: 500;
  color: var(--text-soft);
  font-size: 14px;
}
.eacts {
  margin-top: 10px;
}
.eprov {
  display: flex;
  gap: 8px;
  margin-top: 10px;
}
.eprov button {
  height: 26px;
  padding: 0 12px;
  font-size: 12px;
}
/* The outbox */
.outbox {
  position: absolute;
  left: 50%;
  bottom: 22px;
  transform: translateX(-50%);
  z-index: 5;
  display: flex;
  flex-direction: column;
  align-items: stretch;
  gap: 8px;
  width: min(560px, calc(100% - 48px));
}
.ostrip {
  display: flex;
  align-items: center;
  gap: 10px;
  min-height: 42px;
  padding: 7px 8px 7px 14px;
  font-size: 12.5px;
  color: var(--text-soft);
}
.ow {
  flex-shrink: 0;
  white-space: nowrap;
  color: var(--text-strong);
}
.ow .num {
  display: inline-block;
  min-width: 1.4em;
  font-family: var(--font-mono);
  font-weight: 600;
  font-variant-numeric: tabular-nums;
}
.os {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: var(--text-subtle);
}
.ok {
  color: var(--run-text);
}
.bad {
  color: var(--bad-text);
}
.warn {
  color: var(--warn-text);
}
</style>
