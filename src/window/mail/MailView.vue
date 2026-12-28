<script setup lang="ts">
// Posta: every account's mail on one page, in three columns (the user's pick, Y1): the folders (the
// smart ones, each account's own, the projects mail is bound to), the list of the folder picked,
// grouped by day, and the mail picked, whole (MailRead). The composer floats over the page
// (MailCompose); a mail sent waits ten seconds at the page's foot, to be sent at once or taken back.
// J/K move along the list, R replies, E archives, Delete puts the mail in the trash, while the
// keyboard isn't in a field; ⌘ and ⇧ pick several (⌘A all), and the bulk bar acts on them. A move
// (archive, trash, spam, another folder) can be taken back from its strip at the page's foot. What
// the servers hold is asked of the core as the page shows and as it says something changed
// (`mail-changed`); none of it outlives the page. Nothing that comes or goes over the list jumps:
// its head is one slot, the filter's row and the rows that leave ease their height (Collapse).
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";

import AgentMark from "../../components/AgentMark.vue";
import Collapse from "../../components/Collapse.vue";
import ContextMenu, { type ContextEntry, type ContextSubEntry } from "../../components/ContextMenu.vue";
import Icon from "../../components/Icon.vue";
import Spinner from "../../components/Spinner.vue";
import { agentsFor, agentsOn } from "../../lib/agents";
import { inDelta } from "../../lib/assistant";
import { lift, liftAttr } from "../../lib/hud/lift";
import { agentKey } from "../../lib/format";
import { projectAgent } from "../../lib/start";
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
  problemOf,
  newMail,
  openDraft,
  openForward,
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
import { composing, keys } from "../../lib/platform";
import { api, now, snapshot } from "../../lib/store";
import type { Agent, MailBody, MailDigest, MailFolder, MailItem, MailList, MailMoveTarget, MailProvider, MailScope } from "../../lib/types";
import MailAddDialog from "./MailAddDialog.vue";
import MailCompose from "./MailCompose.vue";
import MailMovePop from "./MailMovePop.vue";
import MailRead, { type ReadAsk } from "./MailRead.vue";

const emit = defineEmits<{ openSettings: [] }>();

/* ---------- the folders ---------- */

type Smart = "inbox" | "flagged" | "sent" | "drafts" | "archive";
const SMART: Array<{
  id: Smart;
  icon: "inbox" | "flag" | "send" | "pencil" | "archive";
  label: "mail.folder.inbox" | "mail.folder.flagged" | "mail.folder.sent" | "mail.folder.drafts" | "mail.folder.archive";
}> = [
  { id: "inbox", icon: "inbox", label: "mail.folder.inbox" },
  { id: "flagged", icon: "flag", label: "mail.folder.flagged" },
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
  // While the inbox shows, what it holds counts: the rows under it add up to it.
  if (id === "inbox") return scopeKey.value === "inbox" && !searched.value ? items.value.filter((item) => !item.seen).length : unreadAll.value;
  return 0;
}

/* The inbox's rows (the user's pick, Y2): people's mail, lists and newsletters, notices. */
type Kind = MailItem["kind"];
const KINDS: Array<{ id: Kind; icon: "user" | "file" | "bell"; label: "mail.kind.person" | "mail.kind.news" | "mail.kind.notice" }> = [
  { id: "person", icon: "user", label: "mail.kind.person" },
  { id: "news", icon: "file", label: "mail.kind.news" },
  { id: "notice", icon: "bell", label: "mail.kind.notice" },
];
/** The inbox's row picked under it: none, the whole inbox. */
const splitBy = ref<Kind | "">("");

/** The unread of a kind, while the inbox shows (what isn't held isn't counted). */
function kindUnread(kind: Kind): number {
  if (scopeKey.value !== "inbox" || searched.value) return 0;
  return items.value.filter((item) => item.kind === kind && !item.seen).length;
}

function pickKind(kind: Kind | ""): void {
  splitBy.value = kind;
  chosen.value = new Set();
  pickScope({ kind: "inbox" });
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
  if (keyOf(next) === scopeKey.value) {
    // In a narrow window the folder's own row leads back to its list too.
    if (paneOpen.value) back();
    return;
  }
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
  if (composing(event)) return;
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

/** The list read again; whether this read is the one the list now shows. */
async function loadList(quiet = false): Promise<boolean> {
  const mine = ++listAsk;
  if (!quiet) listing.value = true;
  try {
    const got = await api.mailList(scope.value, searched.value);
    if (mine !== listAsk) return false;
    list.value = got;
    listError.value = "";
    const bound = got.items.flatMap((item) => (item.project ? [item.project] : []));
    if (bound.some((path) => !seenProjects.value.has(path))) seenProjects.value = new Set([...seenProjects.value, ...bound]);
    return true;
  } catch (reason) {
    if (mine === listAsk) listError.value = problemText(reason, scope.value.kind === "folder" ? accountView(scope.value.account)?.provider : undefined);
    return false;
  } finally {
    if (mine === listAsk) listing.value = false;
  }
}

watch([scopeKey, searched], () => {
  selected.value = null;
  list.value = null;
  moreAsk++;
  moreGoing.value = false;
  moreError.value = "";
  moreStalled.value = false;
  if (lcolEl.value) lcolEl.value.scrollTop = 0;
  sight.value = { top: 0, height: sight.value.height };
  chosen.value = new Set();
  closing.value = new Set();
  if (scope.value.kind !== "inbox") splitBy.value = "";
  void loadList();
});
watch(splitBy, () => {
  chosen.value = new Set();
  if (selected.value && !shown.value.some((item) => item.id === selected.value)) selected.value = null;
});

const items = computed<MailItem[]>(() => [...(list.value?.items ?? [])].sort((a, b) => b.date - a.date));

/* ---------- what the list shows: the filter, the inbox's row ---------- */

type Filter = "all" | "unread" | "flagged" | "attach" | "me";
const FILTERS: Array<{ id: Filter; label: "mail.filter.all" | "mail.filter.unread" | "mail.filter.flagged" | "mail.filter.attach" | "mail.filter.me" }> = [
  { id: "all", label: "mail.filter.all" },
  { id: "unread", label: "mail.filter.unread" },
  { id: "flagged", label: "mail.filter.flagged" },
  { id: "attach", label: "mail.filter.attach" },
  { id: "me", label: "mail.filter.me" },
];
const filterBy = ref<Filter>("all");
const filterLabel = computed(() => t(FILTERS.find((each) => each.id === filterBy.value)?.label ?? "mail.filter.all"));

/** Rows on their way out (moved, or no longer what the list shows): they ease shut, then go. */
const closing = ref(new Set<string>());
/** How long a row takes to shut (Collapse's ease, and a little). */
const CLOSE_MS = 230;

function passes(item: MailItem): boolean {
  if (closing.value.has(item.id)) return true;
  if (splitBy.value && scope.value.kind === "inbox" && item.kind !== splitBy.value) return false;
  if (filterBy.value === "unread") return !item.seen || item.id === selected.value;
  if (filterBy.value === "flagged") return item.flagged;
  if (filterBy.value === "attach") return item.attachments;
  if (filterBy.value === "me") return item.toYou && !item.bulk;
  return true;
}
const shown = computed<MailItem[]>(() => items.value.filter(passes));
const unreadShown = computed(() => shown.value.filter((item) => !item.seen && !closing.value.has(item.id)).length);

/** Rows shut, then taken out of the list (`gone`) or left to the filter. */
function closeOut(ids: string[], gone: boolean): void {
  if (!ids.length) return;
  closing.value = new Set([...closing.value, ...ids]);
  window.setTimeout(() => {
    // Only those still shutting: a row brought back meanwhile (a move that failed) stays.
    const still = ids.filter((id) => closing.value.has(id));
    if (!still.length) return;
    if (gone && list.value) list.value = { ...list.value, items: list.value.items.filter((item) => !still.includes(item.id)) };
    const next = new Set(closing.value);
    for (const id of still) next.delete(id);
    closing.value = next;
  }, CLOSE_MS);
}

/** Rows a failed move took out (`rows`, as they were), back as the server holds them: the list is
 * read again first, so those that did go stay gone and the rest ease open. When it can't be read,
 * the rows the move left (`stayed`) are put back as they were. */
async function bringBack(rows: MailItem[], stayed: string[]): Promise<void> {
  const ids = rows.map((row) => row.id);
  const scopeWas = scopeKey.value;
  const read = await loadList(true);
  if (!read && list.value && scopeKey.value === scopeWas) {
    const have = new Set(list.value.items.map((item) => item.id));
    const missing = rows.filter((row) => stayed.includes(row.id) && !have.has(row.id));
    if (missing.length) list.value = { ...list.value, items: [...list.value.items, ...missing] };
  }
  closing.value = new Set([...closing.value].filter((id) => !ids.includes(id)));
}

function openFilter(event: MouseEvent): void {
  const box = (event.currentTarget as HTMLElement).getBoundingClientRect();
  menuView.value?.show(
    { clientX: box.left, clientY: box.bottom + 4 },
    FILTERS.map((each) => ({ kind: "item", key: each.id, label: t(each.label), icon: filterBy.value === each.id ? "check" : undefined, run: () => (filterBy.value = each.id) })),
  );
}

const groups = computed(() => {
  const out: Array<{ label: string; items: MailItem[] }> = [];
  for (const item of shown.value) {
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

/** Whose name a row leads with: whom it goes to in the drafts and in what was sent, else its sender. */
function rowName(item: MailItem): string {
  const to = item.to.map(who).join(", ");
  if (drafts.value || item.draft) return to || t("mail.draft.noOne");
  return ((scope.value.kind === "sent" || roleOf(item) === "sent") && to) || who(item.from);
}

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
  digest.value = null;
  reading.value = true;
  try {
    const got = await api.mailOpen(id);
    if (mine !== readAsk) return;
    body.value = got;
    patch(got.item);
    if (replyOnOpen === id) {
      replyOnOpen = null;
      openReply(got, false, quoteOf(got));
    }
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
  patchAll([next]);
}

/** Several at once, the list gone through once for all of them. */
function patchAll(changed: MailItem[]): void {
  if (!changed.length) return;
  const byId = new Map(changed.map((item) => [item.id, item]));
  const shownNow = body.value && byId.get(body.value.item.id);
  if (body.value && shownNow && body.value.item !== shownNow) body.value = { ...body.value, item: shownNow };
  if (!list.value) return;
  list.value = { ...list.value, items: list.value.items.map((item) => byId.get(item.id) ?? item) };
  const projects = changed.flatMap((item) => (item.project && !seenProjects.value.has(item.project) ? [item.project] : []));
  if (projects.length) seenProjects.value = new Set([...seenProjects.value, ...projects]);
}

/** Gone from the list (archived, in the trash, moved): the next mail is picked, else the one
 * before; the rows ease shut, then go. */
function drop(ids: string[]): void {
  const all = shown.value;
  const at = all.findIndex((item) => item.id === selected.value);
  const left = all.filter((item) => !ids.includes(item.id));
  if (selected.value && ids.includes(selected.value)) {
    const next = all.slice(at + 1).find((item) => !ids.includes(item.id)) ?? left[left.length - 1] ?? null;
    selected.value = next?.id ?? null;
  }
  closeOut(ids, true);
}

/** A move's strip at the page's foot, while its undo holds. */
type Undone = { token: string; icon: "archive" | "trash" | "shield" | "inbox" | "folder" | "send"; text: string; who: string; until: number };
const undos = ref<Undone[]>([]);
/** A move's strip stays this long. */
const UNDO_SHOWN_MS = 8000;

function senders(ids: string[]): string {
  const names = [...new Set(items.value.filter((item) => ids.includes(item.id)).map((item) => who(item.from)))];
  return names.slice(0, 3).join(", ") + (names.length > 3 ? ` +${names.length - 3}` : "");
}

function movedText(target: MailMoveTarget, count: number, folder: string): string {
  if (target.kind === "archive") return t("mail.undo.archived", { count });
  if (target.kind === "trash") return t("mail.undo.trashed", { count });
  if (target.kind === "junk") return t("mail.undo.spam", { count });
  if (target.kind === "inbox") return t("mail.undo.inbox", { count });
  return t("mail.undo.moved", { count, folder });
}

const ICON_OF: Record<MailMoveTarget["kind"], Undone["icon"]> = { archive: "archive", trash: "trash", junk: "shield", inbox: "inbox", folder: "folder" };

/** The folder each account's mail was moved to last, for the picker's first row. */
const lastMoved = ref(new Map<string, string>());

/** The role of the folder a mail lies in. */
const roleOf = (item: MailItem): MailFolder["role"] => folders.value.find((folder) => folder.account === item.account && folder.path === item.folder)?.role;

/** It lies where the move would put it (Gmail's archive is All Mail). */
function thereAlready(item: MailItem, target: MailMoveTarget): boolean {
  if (target.kind === "folder") return item.folder === target.path;
  const role = roleOf(item);
  return role === target.kind || (target.kind === "archive" && role === "all");
}

/** A move of the mail: out of the list at once, its strip offering it back. What lies there already
 * stays as it is. */
async function moveTo(asked: string[], target: MailMoveTarget): Promise<void> {
  const ids = asked.filter((id) => !items.value.some((item) => item.id === id && thereAlready(item, target)));
  if (!ids.length) return;
  actionError.value = "";
  const who = senders(ids);
  const folder = target.kind === "folder" ? (folders.value.find((each) => each.path === target.path)?.name ?? target.path) : "";
  if (target.kind === "folder") {
    const account = items.value.find((item) => ids.includes(item.id))?.account;
    if (account) lastMoved.value = new Map([...lastMoved.value, [account, target.path]]);
  }
  chosen.value = new Set();
  const rows = items.value.filter((item) => ids.includes(item.id));
  drop(ids);
  try {
    const done = target.kind === "archive" ? await api.mailArchive(ids) : target.kind === "trash" ? await api.mailTrash(ids) : await api.mailMove(ids, target);
    if (done.undo && done.moved) {
      undos.value = [...undos.value, { token: done.undo, icon: ICON_OF[target.kind], text: movedText(target, done.moved, folder), who, until: Date.now() + UNDO_SHOWN_MS }].slice(-3);
    }
    // One account's went, another's didn't: those are shown again with the reason.
    if (done.failed) {
      actionError.value = problemText(done.failed);
      void bringBack(rows, done.kept ?? []);
    } else if (!done.moved) void bringBack(rows, ids);
  } catch (reason) {
    actionError.value = problemText(reason);
    void bringBack(rows, ids);
  }
}

const archive = (ids: string[]): Promise<void> => moveTo(ids, { kind: "archive" });
const trash = (ids: string[]): Promise<void> => moveTo(ids, { kind: "trash" });

/** "Geri al" on a move's strip. */
async function undoMove(token: string): Promise<void> {
  if (stripBusy.value) return;
  stripBusy.value = `undo:${token}`;
  stripError.value = "";
  const strip = undos.value.find((each) => each.token === token);
  try {
    await api.mailUndo(token);
    undos.value = undos.value.filter((each) => each.token !== token);
    void loadList(true);
    void loadFolders();
  } catch (reason) {
    if (problemOf(reason) === "notFound") {
      // Its ten minutes are over: nothing left to try again.
      undos.value = undos.value.filter((each) => each.token !== token);
      actionError.value = problemText(reason);
    } else {
      // The strip stays for another try, whenever the answer came.
      stripError.value = problemText(reason);
      const until = Date.now() + UNDO_SHOWN_MS;
      const sent = outbox.value.find((box) => box.undo === token);
      if (strip) undos.value = [...undos.value.filter((each) => each.token !== token), { ...strip, until }];
      else if (sent) sentShown.value = new Map(sentShown.value).set(sent.nonce, until);
    }
  } finally {
    stripBusy.value = null;
  }
}

/** The list no longer shows a mail once it changed so (read under Unread, unflagged in Flagged). */
function leavesAfter(item: MailItem, next: MailItem): boolean {
  if (scope.value.kind === "flagged" && item.flagged && !next.flagged) return true;
  return passes(item) && !closing.value.has(item.id) && !passes(next) && next.id !== selected.value;
}

async function mark(item: MailItem, what: "seen" | "flagged", on: boolean): Promise<void> {
  return markMany([item], what, on);
}

/** Read or unread, flagged or not, of one mail or several at once. */
async function markMany(picked: MailItem[], what: "seen" | "flagged", on: boolean): Promise<void> {
  if (!picked.length) return;
  actionError.value = "";
  const leaving: string[] = [];
  const changed = picked.map((item) => (what === "seen" ? { ...item, seen: on } : { ...item, flagged: on }));
  picked.forEach((item, at) => {
    if (leavesAfter(item, changed[at])) leaving.push(item.id);
  });
  patchAll(changed);
  closeOut(leaving, scope.value.kind === "flagged" && what === "flagged");
  try {
    await api.mailMark(
      picked.map((item) => item.id),
      what,
      on,
    );
  } catch (reason) {
    actionError.value = problemText(reason);
    patchAll(picked);
  }
}

/** "Tümünü okundu": a whole folder on its servers (an inbox, an account's folder, seen as it is),
 * else the unread the list shows. */
const markingAll = ref(false);
async function markAllRead(places?: { account: string; path: string }[]): Promise<void> {
  if (markingAll.value) return;
  actionError.value = "";
  const whole = !searched.value && filterBy.value === "all" && !splitBy.value;
  const own =
    places ??
    (whole && scope.value.kind === "inbox"
      ? accounts.value.map((account) => ({ account: account.id, path: inboxOf(account.id) }))
      : whole && scope.value.kind === "folder"
        ? [{ account: scope.value.account, path: scope.value.path }]
        : null);
  const unread = shown.value.filter((item) => !item.seen);
  markingAll.value = true;
  try {
    if (own) {
      const touched = new Set(own.map((each) => `${each.account}:${each.path}`));
      patchAll(items.value.filter((item) => !item.seen && touched.has(`${item.account}:${item.folder}`)).map((item) => ({ ...item, seen: true })));
      await api.mailMarkAll(own);
      void loadFolders();
    } else await markMany(unread, "seen", true);
  } catch (reason) {
    actionError.value = problemText(reason);
    void loadList(true);
  } finally {
    markingAll.value = false;
  }
}

/* ---------- several at once ---------- */

/** The mails picked with ⌘ and ⇧ (several: the bulk bar acts on them). */
const chosen = ref(new Set<string>());
const many = computed(() => chosen.value.size > 1);
const chosenItems = computed(() => items.value.filter((item) => chosen.value.has(item.id)));
let anchor: string | null = null;

// A picked mail the list no longer shows (another filter, one read under Unread) leaves the pick: the
// bulk bar acts on what is in sight alone.
watch(
  () => shown.value,
  (list) => {
    if (!chosen.value.size) return;
    const seen = new Set(list.map((item) => item.id));
    const left = [...chosen.value].filter((id) => seen.has(id));
    if (left.length < chosen.value.size) chosen.value = new Set(left.length > 1 ? left : []);
  },
);

/** A row's click: alone, the mail opens; with ⌘ it joins or leaves the pick; with ⇧ the rows from
 * the last one clicked are picked. */
function rowClick(item: MailItem, event: MouseEvent): void {
  if (dragged) {
    dragged = false;
    return;
  }
  if (event.metaKey || event.ctrlKey) {
    toggleChosen(item);
    anchor = item.id;
    return;
  }
  const from = anchor ?? selected.value;
  if (event.shiftKey && from) {
    const all = shown.value;
    const a = all.findIndex((each) => each.id === from);
    const b = all.findIndex((each) => each.id === item.id);
    if (a >= 0 && b >= 0) {
      const [lo, hi] = a < b ? [a, b] : [b, a];
      setChosen(new Set(all.slice(lo, hi + 1).map((each) => each.id)));
      return;
    }
  }
  chosen.value = new Set();
  anchor = item.id;
  void pick(item);
}

function toggleChosen(item: MailItem): void {
  const next = new Set(chosen.value);
  if (!next.size && selected.value && selected.value !== item.id) next.add(selected.value);
  if (next.has(item.id)) next.delete(item.id);
  else next.add(item.id);
  setChosen(next);
}

function chooseAll(): void {
  setChosen(new Set(shown.value.map((item) => item.id)));
}

/** The pick as it stands; one mail left of it is no pick but the mail open, so that what the
 * actions name is what the reading pane shows. */
function setChosen(next: Set<string>): void {
  // In a narrow window that mail would cover the list the others are picked in.
  if (next.size !== 1 || narrow.value) {
    chosen.value = next;
    return;
  }
  const [id] = next;
  chosen.value = new Set();
  anchor = id;
  const item = items.value.find((each) => each.id === id);
  if (item && selected.value !== id) void pick(item);
}

/** The mails an action is for: those picked, else the one open. */
function targets(item?: MailItem | null): MailItem[] {
  if (many.value && (!item || chosen.value.has(item.id))) return chosenItems.value;
  const one = item ?? pickedItem.value;
  return one ? [one] : [];
}

const allSeen = computed(() => chosenItems.value.every((item) => item.seen));
const allFlagged = computed(() => chosenItems.value.every((item) => item.flagged));
/** Whether the picked mails are all in a Spam folder: the bar offers "Spam değil". */
const inJunk = (picked: MailItem[]): boolean => picked.length > 0 && picked.every((item) => folders.value.find((folder) => folder.account === item.account && folder.path === item.folder)?.role === "junk");
const canMoveAll = (picked: MailItem[], role: "archive" | "trash" | "junk"): boolean =>
  picked.some((item) => !thereAlready(item, { kind: role })) && picked.every((item) => (role === "archive" ? !!accountView(item.account)?.roles.archive : role === "trash" ? !!accountView(item.account)?.roles.trash : folders.value.some((folder) => folder.account === item.account && folder.role === "junk")));

function spam(picked: MailItem[]): void {
  void moveTo(
    picked.map((item) => item.id),
    inJunk(picked) ? { kind: "inbox" } : { kind: "junk" },
  );
}

/* ---------- "Taşı": its pane, the menus ---------- */

const moving = ref<{ anchor: HTMLElement | null; ids: string[]; account: string; here: string } | null>(null);

function openMove(event: MouseEvent, picked: MailItem[]): void {
  if (moving.value) {
    moving.value = null;
    return;
  }
  const first = picked[0];
  // One account's folders at a time: a pick of several accounts moves by role alone.
  if (!first || picked.some((item) => item.account !== first.account)) return;
  moving.value = { anchor: event.currentTarget as HTMLElement, ids: picked.map((item) => item.id), account: first.account, here: picked.every((item) => item.folder === first.folder) ? first.folder : "" };
}

const oneAccount = (picked: MailItem[]): boolean => picked.length > 0 && picked.every((item) => item.account === picked[0]?.account);

const menuView = ref<InstanceType<typeof ContextMenu> | null>(null);

function moveSub(picked: MailItem[]): ContextSubEntry[] {
  const first = picked[0];
  if (!first) return [];
  const out: ContextSubEntry[] = [{ kind: "head", key: "head", label: accountName(first.account) }];
  for (const folder of foldersOf(first.account)) {
    if (!folder.selectable || folder.role === "drafts" || folder.role === "sent" || folder.role === "all" || folder.role === "flagged") continue;
    if (picked.every((item) => item.folder === folder.path)) continue;
    const name = folder.role === "inbox" ? t("mail.move.inbox") : folder.name;
    out.push({ kind: "item", key: folder.path, label: `${"\u00a0\u00a0\u00a0".repeat(folder.depth)}${name}`, run: () => void moveTo(picked.map((item) => item.id), folderTarget(first.account, folder.path)) });
  }
  return out;
}

/** The mail's body for an action of the list's menu: the one open, else read now. */
async function withBody(item: MailItem, then: (body: MailBody) => void): Promise<void> {
  if (body.value?.item.id === item.id) return then(body.value);
  try {
    then(await api.mailOpen(item.id));
  } catch (reason) {
    actionError.value = problemText(reason);
  }
}

/** What the read pane is asked to open for its mail (the list's menu: bind, card, the agent). */
const paneAsk = ref<ReadAsk | null>(null);
let paneAsks = 0;
function askRead(item: MailItem, what: ReadAsk["what"]): void {
  chosen.value = new Set();
  selected.value = item.id;
  paneAsk.value = { id: item.id, what, n: ++paneAsks };
}

/** The agent the read pane's button would take: the first one on, by default. */
const firstAgent = computed<Agent>(() => agentsFor("background")[0] ?? "claude");

function rowMenu(item: MailItem, event: MouseEvent): void {
  if (!chosen.value.has(item.id)) chosen.value = new Set();
  const picked = targets(item);
  const one = picked.length === 1;
  const entries: ContextEntry[] = [];
  if (one && !item.draft) {
    entries.push({ kind: "item", key: "reply", label: t("mail.read.reply"), icon: "reply", keys: "R", run: () => void withBody(item, (got) => openReply(got, false, quoteOf(got))) });
    entries.push({ kind: "item", key: "replyAll", label: t("mail.read.replyAll"), icon: "reply-all", run: () => void withBody(item, (got) => openReply(got, true, quoteOf(got))) });
    entries.push({ kind: "item", key: "forward", label: t("mail.read.forward"), icon: "forward", run: () => void withBody(item, (got) => openForward(got, quoteOf(got))) });
    entries.push({ kind: "sep", key: "s0" });
  }
  const seen = picked.every((each) => each.seen);
  const flagged = picked.every((each) => each.flagged);
  entries.push({ kind: "item", key: "seen", label: t(seen ? "mail.read.markUnread" : "mail.read.markRead"), icon: "mail", run: () => void markMany(picked, "seen", !seen) });
  entries.push({ kind: "item", key: "flag", label: t(flagged ? "mail.read.unflag" : "mail.read.flag"), icon: "flag", run: () => void markMany(picked, "flagged", !flagged) });
  entries.push({ kind: "sep", key: "s1" });
  const ids = picked.map((each) => each.id);
  entries.push({ kind: "item", key: "archive", label: t("mail.read.archive"), icon: "archive", keys: one ? "E" : undefined, enabled: canMoveAll(picked, "archive"), run: () => void archive(ids) });
  entries.push({ kind: "item", key: "move", label: t("mail.move.menu"), icon: "folder", enabled: oneAccount(picked), sub: oneAccount(picked) ? moveSub(picked) : undefined, run: () => {} });
  const junk = inJunk(picked);
  entries.push({ kind: "item", key: "spam", label: t(junk ? "mail.spam.not" : "mail.spam.report"), icon: "shield", enabled: junk || canMoveAll(picked, "junk"), run: () => spam(picked) });
  entries.push({ kind: "item", key: "trash", label: t("mail.read.trash"), icon: "trash", keys: one ? keys("Backspace") : undefined, enabled: canMoveAll(picked, "trash"), run: () => void trash(ids) });
  if (one && !item.draft) {
    entries.push({ kind: "sep", key: "s2" });
    entries.push({ kind: "item", key: "bind", label: t("mail.menu.bind"), icon: "link", run: () => askRead(item, "bind") });
    entries.push({ kind: "item", key: "card", label: t("mail.menu.card"), icon: "board", run: () => askRead(item, "card") });
    if (agentsOn.value.length) entries.push({ kind: "item", key: "agent", label: t(agentKey("mail.agent.write", item.project ? firstAgentOf(item.project) : firstAgent.value)), agent: item.project ? firstAgentOf(item.project) : firstAgent.value, run: () => askRead(item, "agent") });
  }
  menuView.value?.show(event, entries);
}

/** The agent that drafts a reply for a project's mail, as the core picks it (`core/mail/agent.rs`):
 * the project's own while it is on and drafts in the background, else the first one that does. */
function firstAgentOf(path: string): Agent {
  const own = projectAgent(snapshot.value?.projects.find((each) => each.path === path) ?? null);
  return agentsFor("background").includes(own) ? own : firstAgent.value;
}

/** A folder's menu: all of it read; an account's settings. */
function folderMenu(event: MouseEvent, places: { account: string; path: string }[], count: number, account?: string): void {
  const entries: ContextEntry[] = [
    { kind: "item", key: "allRead", label: t("mail.allRead.menu"), icon: "check", note: count ? String(count) : undefined, enabled: count > 0 && !markingAll.value, run: () => void markAllRead(places) },
  ];
  if (account) {
    entries.push({ kind: "sep", key: "s1" });
    entries.push({ kind: "item", key: "settings", label: t("mail.menu.accountSettings"), icon: "settings", run: () => reconnect() });
  }
  menuView.value?.show(event, entries);
}

/* ---------- dragged onto a folder ---------- */

/** A drag of the mail picked, by the pointer (no system drag: nothing leaves the page). */
const dragging = ref<{ ids: string[]; account: string | null; x: number; y: number; over: string | null } | null>(null);
let dragFrom: { item: MailItem; x: number; y: number } | null = null;
let dragged = false;

/** A folder of an account as a move's target: its role's, where it has one (Gmail moves by role). */
function folderTarget(account: string, path: string): MailMoveTarget {
  const role = folders.value.find((each) => each.account === account && each.path === path)?.role;
  if (role === "inbox") return { kind: "inbox" };
  if (role === "trash") return { kind: "trash" };
  if (role === "junk") return { kind: "junk" };
  if (role === "archive") return { kind: "archive" };
  return { kind: "folder", path };
}

function movePicked(path: string): void {
  const going = moving.value;
  moving.value = null;
  if (going) void moveTo(going.ids, folderTarget(going.account, path));
}

/** Into the top layer once shown, over the page's columns (the drag's ghost). */
const vLift = { mounted: (el: HTMLElement) => requestAnimationFrame(() => lift(el)) };

/** Where the outbox's strips stand: over everything at the page's foot, lifted, so what scrolls
 * under them never shows through. Read as they come and as the window changes. */
const pageEl = ref<HTMLElement | null>(null);
const footAt = ref<Record<string, string>>({});
function placeFoot(): void {
  const page = pageEl.value?.getBoundingClientRect();
  if (page) footAt.value = { left: `${page.left + page.width / 2}px`, bottom: `${window.innerHeight - page.bottom + 22}px`, width: `${Math.min(560, page.width - 48)}px` };
}

/** Where a row of the column takes the mail dropped on it, if it does: by its `data-drop`. */
function dropTarget(key: string | null, ids: string[]): MailMoveTarget | null {
  if (!key) return null;
  if (key === "inbox" || key === "archive") {
    const target: MailMoveTarget = { kind: key };
    return items.value.some((item) => ids.includes(item.id) && !thereAlready(item, target)) ? target : null;
  }
  const [kind, account, ...rest] = key.split(":");
  const path = rest.join(":");
  if (kind !== "folder" || !account) return null;
  const picked = items.value.filter((item) => ids.includes(item.id));
  if (!picked.length || picked.some((item) => item.account !== account)) return null;
  const folder = folders.value.find((each) => each.account === account && each.path === path);
  if (!folder?.selectable || folder.role === "drafts" || folder.role === "sent" || folder.role === "all" || folder.role === "flagged") return null;
  if (picked.every((item) => item.folder === path)) return null;
  return folderTarget(account, path);
}

function rowDown(item: MailItem, event: PointerEvent): void {
  if (event.button !== 0 || item.draft) return;
  dragFrom = { item, x: event.clientX, y: event.clientY };
  window.addEventListener("pointermove", dragMove);
  window.addEventListener("pointerup", dragUp, { once: true });
}

function dragMove(event: PointerEvent): void {
  if (!dragFrom) return;
  if (!dragging.value) {
    if (Math.hypot(event.clientX - dragFrom.x, event.clientY - dragFrom.y) < 6) return;
    const picked = chosen.value.has(dragFrom.item.id) ? chosenItems.value : [dragFrom.item];
    dragging.value = { ids: picked.map((item) => item.id), account: oneAccount(picked) ? (picked[0]?.account ?? null) : null, x: 0, y: 0, over: null };
  }
  const drop = (document.elementFromPoint(event.clientX, event.clientY) as HTMLElement | null)?.closest<HTMLElement>("[data-drop]")?.dataset.drop ?? null;
  dragging.value = { ...dragging.value, x: event.clientX, y: event.clientY, over: dropTarget(drop, dragging.value.ids) ? drop : null };
}

function dragUp(): void {
  window.removeEventListener("pointermove", dragMove);
  const drag = dragging.value;
  dragFrom = null;
  dragging.value = null;
  if (!drag) return;
  // The click that ends a drag opens nothing.
  dragged = true;
  window.setTimeout(() => (dragged = false), 0);
  const target = dropTarget(drag.over, drag.ids);
  if (target) void moveTo(drag.ids, target);
}

/* ---------- the unread summed up ---------- */

const digest = ref<MailDigest | null>(null);
const digesting = ref<Agent | null>(null);
/** A mail of the summary to reply to once it opens. */
let replyOnOpen: string | null = null;

async function sumUp(): Promise<void> {
  if (digesting.value) {
    void api.mailAgentCancel();
    return;
  }
  const ids = shown.value.filter((item) => !item.seen).map((item) => item.id);
  if (!ids.length) return;
  actionError.value = "";
  digesting.value = firstAgent.value;
  selected.value = null;
  digest.value = null;
  try {
    digest.value = await api.mailAgentDigest(ids);
  } catch (reason) {
    if (problemOf(reason) !== "cancelled") actionError.value = t(agentKey("mail.digest.failed", digesting.value ?? "claude"));
  } finally {
    digesting.value = null;
  }
}

const digestCount = computed(() => (digest.value ? digest.value.asks.length + digest.value.info.length : 0));
const digestWho = (id: string): string => {
  const item = items.value.find((each) => each.id === id);
  return item ? who(item.from) : "";
};

function digestOpen(id: string, reply = false): void {
  replyOnOpen = reply ? id : null;
  digest.value = null;
  selected.value = id;
  void nextTick(() => reveal(id));
}

/* ---------- a narrow window: the mail in the list's place ---------- */

/** What the three columns need side by side: the folders, a list of 320 and a mail of 360. */
const THREE = 952;
const narrow = ref(false);
/** The mail picked, or the summary, stands in the list's place, with a way back over it. */
const paneOpen = computed(() => narrow.value && (!!selected.value || !!digesting.value || !!digest.value));
const sideEl = ref<HTMLElement | null>(null);
/** The mail last read: the keys go on from it once the list is back. */
let lastRead: string | null = null;
watch(selected, (id) => {
  if (id) lastRead = id;
});

const pageWatch = new ResizeObserver(([entry]) => (narrow.value = entry.contentRect.width < THREE));

/** Back to the list, where it was left. */
function back(): void {
  if (digesting.value) void api.mailAgentCancel();
  digest.value = null;
  selected.value = null;
}

// The keyboard follows from the one to the other, never out of a field.
watch(
  paneOpen,
  (open) => {
    if (inField(document.activeElement)) return;
    (open ? sideEl.value : listEl.value)?.focus({ preventScroll: true });
  },
  { flush: "post" },
);

/* ---------- keys ---------- */

const listEl = ref<HTMLElement | null>(null);

/* ---------- the list, made where it shows ---------- */

// Only the rows in sight, and a screen's worth above and below, are made: a list of hundreds of
// mails opens, scrolls and answers a click as one of a dozen does. The rows' heights are read as
// they are drawn (one row's stands for those not drawn yet), and two spacers stand for the rest.
type Entry = { key: string; group?: { label: string; items: MailItem[] }; first?: boolean; item?: MailItem };
const entries = computed<Entry[]>(() =>
  groups.value.flatMap((group, at): Entry[] => [{ key: `g:${group.label}`, group, first: at === 0 }, ...group.items.map((item) => ({ key: item.id, item }))]),
);
/** The list's gap between two entries (`.list`'s). */
const GAP = 2;
/** What is drawn above and below the screen, in px. */
const OVER = 640;
const guess = { row: 72, label: 34, first: 24 };
const sizes = new Map<string, number>();
const sized = ref(0);
const lcolEl = ref<HTMLElement | null>(null);
/** Where the list's screen stands, in the list's own px (its top is 0). */
const sight = ref({ top: 0, height: 1200 });

function sizeOf(entry: Entry): number {
  return sizes.get(entry.key) ?? (entry.item ? guess.row : entry.first ? guess.first : guess.label);
}

/** Each entry's top, and the list's whole height last. */
const tops = computed(() => {
  void sized.value;
  const all = entries.value;
  const out = new Array<number>(all.length + 1);
  let y = 0;
  for (let at = 0; at < all.length; at++) {
    out[at] = y;
    y += sizeOf(all[at]) + GAP;
  }
  out[all.length] = y;
  return out;
});

/** The first entry whose top is at or past `y`. */
function firstFrom(y: number): number {
  const top = tops.value;
  let lo = 0;
  let hi = top.length - 1;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (top[mid] < y) lo = mid + 1;
    else hi = mid;
  }
  return lo;
}

const drawn = computed(() => {
  const all = entries.value;
  const top = tops.value;
  const start = Math.max(0, firstFrom(sight.value.top - OVER) - 1);
  const end = Math.min(all.length, firstFrom(sight.value.top + sight.value.height + OVER) + 1);
  return { start, end, entries: all.slice(start, end), above: start > 0 ? top[start] - GAP : 0, below: end < all.length ? top[all.length] - top[end] - GAP : 0 };
});

/** Each shown mail's place, for the screen reader (the list holds only those in sight). */
const placeOf = computed(() => new Map(shown.value.map((item, at) => [item.id, at + 1])));

function readSight(): void {
  const box = lcolEl.value;
  const own = listEl.value;
  if (!box || !own) {
    wantMore();
    return;
  }
  const listTop = own.getBoundingClientRect().top - box.getBoundingClientRect().top + box.scrollTop;
  const next = { top: Math.round(box.scrollTop - listTop), height: box.clientHeight };
  if (Math.abs(next.top - sight.value.top) > 1 || next.height !== sight.value.height) sight.value = next;
  wantMore();
}
/** Read as the scroll comes (scroll events come once a frame, before it is drawn): the rows in
 * sight are made before the frame shows the place they stand in, however far it went. */
function onListScroll(): void {
  readSight();
}
const sightWatch = new ResizeObserver(() => readSight());
watch(lcolEl, (box, was) => {
  if (was) sightWatch.unobserve(was);
  if (box) sightWatch.observe(box);
});

/** The heights of the entries drawn, read after each draw; one that differs from its guess moves
 * the spacers. Entries on their way out are left as they were. */
watch(
  () => [drawn.value.start, drawn.value.end, entries.value, many.value, closing.value] as const,
  () => {
    const own = listEl.value;
    if (!own) return;
    let changed = false;
    for (const el of own.querySelectorAll<HTMLElement>(":scope > [data-vkey]")) {
      const key = el.dataset.vkey!;
      if (closing.value.has(key) || el.dataset.vshut === "1") continue;
      const height = el.offsetHeight;
      if (!height) continue;
      if (Math.abs((sizes.get(key) ?? -1) - height) > 0.5) {
        sizes.set(key, height);
        changed = true;
      }
      if (key.startsWith("g:")) {
        if (el.dataset.vfirst === "1") guess.first = height;
        else guess.label = height;
      } else guess.row = height;
    }
    if (changed) sized.value++;
    onListScroll();
  },
  { flush: "post" },
);

/** Brings a mail of the list into sight, made or not. */
function reveal(id: string): void {
  const box = lcolEl.value;
  const own = listEl.value;
  const at = entries.value.findIndex((entry) => entry.key === id);
  if (!box || !own || at < 0) return;
  const listTop = own.getBoundingClientRect().top - box.getBoundingClientRect().top + box.scrollTop;
  const top = listTop + tops.value[at];
  const bottom = top + sizeOf(entries.value[at]);
  if (top < box.scrollTop + 8) box.scrollTop = top - 8;
  else if (bottom > box.scrollTop + box.clientHeight - 8) box.scrollTop = bottom - box.clientHeight + 8;
  readSight();
}

/* ---------- the list's next page ---------- */

const moreGoing = ref(false);
const moreError = ref("");
let moreAsk = 0;
/** The last page added nothing the list shows: the next is read only when its button is pressed,
 * so that a folder of mail the view hides isn't read through unasked. */
const moreStalled = ref(false);

/** The next page, when the end of what is held is near, or nothing of it is shown (a filter, a
 * row of the inbox) while the folders hold more. */
function wantMore(): void {
  if (!list.value?.more) return;
  const box = lcolEl.value;
  if (!shown.value.length || !box || box.scrollHeight - box.scrollTop - box.clientHeight < 900) void loadMore();
}
// A page that came in short of the end (a filter showing few of it) has the next one asked for.
watch(
  () => [list.value, shown.value.length, moreGoing.value] as const,
  () => {
    if (!moreStalled.value) wantMore();
  },
  { flush: "post" },
);

/** The messages below those held, as the list's end comes into sight; one ask at a time. */
async function loadMore(again = false): Promise<void> {
  if (!list.value?.more || moreGoing.value || listing.value || searched.value || ((moreError.value || moreStalled.value) && !again)) return;
  const mine = ++moreAsk;
  const was = listAsk;
  moreGoing.value = true;
  moreError.value = "";
  try {
    const got = await api.mailListMore(scope.value);
    // The list was made again meanwhile (another folder, a search, a change): this page is its own.
    if (mine !== moreAsk || was !== listAsk) return;
    const shownBefore = shown.value.length;
    list.value = got;
    moreStalled.value = shown.value.length <= shownBefore;
  } catch (reason) {
    if (mine === moreAsk) moreError.value = problemText(reason);
  } finally {
    if (mine === moreAsk) moreGoing.value = false;
  }
}

function move(by: number): void {
  chosen.value = new Set();
  const all = shown.value.filter((item) => !item.draft);
  if (!all.length) return;
  const at = all.findIndex((item) => item.id === (selected.value ?? lastRead));
  const next = all[at < 0 ? 0 : Math.min(all.length - 1, Math.max(0, at + by))];
  if (!next) return;
  selected.value = next.id;
  reveal(next.id);
}

function inField(el: Element | null): boolean {
  if (!(el instanceof HTMLElement)) return false;
  return el.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(el.tagName) || !!el.closest(".mail-compose");
}

function onKey(event: KeyboardEvent): void {
  if (event.defaultPrevented || event.metaKey || event.ctrlKey || event.altKey || composing(event)) return;
  if (document.querySelector("dialog[open]") || inField(document.activeElement) || inDelta(event)) return;
  const item = pickedItem.value;
  const picked = targets();
  const key = event.key.toLowerCase();
  if (event.key === "Escape" && many.value) chosen.value = new Set();
  else if (event.key === "Escape" && paneOpen.value) {
    // Once every other listener had it: a menu or a pane over the mail closes first.
    window.setTimeout(() => {
      if (!event.defaultPrevented) back();
    });
    return;
  }
  else if (key === "j") move(1);
  else if (key === "k") move(-1);
  else if (key === "r" && body.value && item && !many.value) openReply(body.value, false, quoteOf(body.value));
  else if (key === "e" && picked.length && canMoveAll(picked, "archive")) void archive(picked.map((each) => each.id));
  else if ((event.key === "Delete" || event.key === "Backspace") && picked.length && canMoveAll(picked, "trash")) void trash(picked.map((each) => each.id));
  else return;
  event.preventDefault();
}

function onListKey(event: KeyboardEvent): void {
  if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "a") {
    event.preventDefault();
    chooseAll();
    return;
  }
  if (event.key === "ArrowDown" || event.key === "ArrowUp") {
    event.preventDefault();
    move(event.key === "ArrowDown" ? 1 : -1);
  }
}

/* ---------- the outbox at the page's foot ---------- */

const tick = ref(Date.now());
let ticker: number | undefined;

const strips = computed(() => {
  const shownUntil = sentShown.value;
  return outbox.value.filter((box) => box.state === "waiting" || box.state === "sending" || (box.state === "sent" && (shownUntil.get(box.nonce) ?? 0) > tick.value));
});
/** The moves whose strip still shows. */
const undoStrips = computed(() => undos.value.filter((each) => each.until > tick.value));

watch(
  () => strips.value.length > 0 || undos.value.length > 0,
  (any) => {
    window.clearInterval(ticker);
    ticker = undefined;
    if (any) ticker = window.setInterval(() => (tick.value = Date.now()), 250);
  },
  { immediate: true },
);
// A move's strip gone by: let go of it.
watch(tick, (at) => {
  if (undos.value.some((each) => each.until <= at)) undos.value = undos.value.filter((each) => each.until > at);
});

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

watch(
  () => strips.value.length > 0 || failedBack.value.length > 0 || undoStrips.value.length > 0,
  (shows) => {
    if (shows) placeFoot();
  },
  { immediate: true },
);

onMounted(() => {
  window.addEventListener("resize", placeFoot);
  if (pageEl.value) pageWatch.observe(pageEl.value);
  void loadMailView();
  void loadFolders();
  void loadOutbox();
  void loadList();
  window.addEventListener("keydown", onKey);
});

onBeforeUnmount(() => {
  window.removeEventListener("keydown", onKey);
  window.removeEventListener("resize", placeFoot);
  sightWatch.disconnect();
  pageWatch.disconnect();
  window.clearInterval(ticker);
  window.clearTimeout(searchTimer);
  window.clearTimeout(changedTimer);
  // The mail read leaves with the page.
  body.value = null;
  list.value = null;
});
</script>

<template>
  <main ref="pageEl" class="mail-page">
    <header class="bar" data-on-road data-tauri-drag-region>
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
        <button
          type="button"
          class="ab sqb"
          data-h="btn"
          data-cut="5"
          :data-sel="filterBy !== 'all' ? '1' : undefined"
          :aria-pressed="filterBy !== 'all'"
          :title="t('mail.filter.title')"
          :aria-label="t('mail.filter.title')"
          @click="openFilter"
        >
          <Icon name="filter" :size="14" /><span v-if="filterBy !== 'all'" class="fbn">{{ filterLabel }}</span>
        </button>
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

    <div v-else :class="['body', 'three', { two: narrow }]">
      <!-- The folders: the smart ones, each account's, the projects mail is bound to. -->
      <section class="fcol" data-h="sheet" data-bend="left" data-cut="4 14 4 14" data-grid="0 0 0 0">
        <div class="list" data-h="list" role="listbox" tabindex="0" :aria-label="t('mail.folders')" @keydown="onFolderKey">
          <template v-for="smart in SMART" :key="smart.id">
            <div
              role="option"
              data-h="row"
              :aria-selected="scopeKey === smart.id && !(smart.id === 'inbox' && splitBy)"
              :data-on="scopeKey === smart.id && !(smart.id === 'inbox' && splitBy) ? '1' : undefined"
              :data-drop="smart.id === 'inbox' || smart.id === 'archive' ? smart.id : undefined"
              :data-sel="dragging?.over === smart.id ? '1' : undefined"
              :class="['frow', { on: scopeKey === smart.id && !(smart.id === 'inbox' && splitBy) }]"
              @click="smart.id === 'inbox' ? pickKind('') : pickScope({ kind: smart.id })"
              @contextmenu.prevent="
                smart.id === 'inbox' &&
                folderMenu(
                  $event,
                  accounts.map((account) => ({ account: account.id, path: inboxOf(account.id) })),
                  unreadAll,
                )
              "
            >
              <Icon :name="smart.icon" :size="14" /><span class="fl">{{ t(smart.label) }}</span
              ><span v-if="smartCount(smart.id)" class="fn">{{ smartCount(smart.id) }}</span>
            </div>
            <template v-if="smart.id === 'inbox'">
              <div
                v-for="kind in KINDS"
                :key="kind.id"
                role="option"
                data-h="row"
                :aria-selected="scopeKey === 'inbox' && splitBy === kind.id"
                :data-on="scopeKey === 'inbox' && splitBy === kind.id ? '1' : undefined"
                :class="['frow', 'sub', 'ksub', { on: scopeKey === 'inbox' && splitBy === kind.id }]"
                @click="pickKind(kind.id)"
              >
                <Icon :name="kind.icon" :size="12" /><span class="fl">{{ t(kind.label) }}</span
                ><span v-if="kindUnread(kind.id)" class="fn">{{ kindUnread(kind.id) }}</span>
              </div>
            </template>
          </template>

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
              :data-drop="`folder:${account.id}:${inboxOf(account.id)}`"
              :data-sel="dragging?.over === `folder:${account.id}:${inboxOf(account.id)}` ? '1' : undefined"
              @click="pickScope({ kind: 'folder', account: account.id, path: inboxOf(account.id) })"
              @contextmenu.prevent="folderMenu($event, [{ account: account.id, path: inboxOf(account.id) }], account.unread, account.id)"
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
                :data-drop="folder.selectable ? `folder:${account.id}:${folder.path}` : undefined"
                :data-sel="dragging?.over === `folder:${account.id}:${folder.path}` ? '1' : undefined"
                @click="folder.selectable && pickScope({ kind: 'folder', account: account.id, path: folder.path })"
                @contextmenu.prevent="folder.selectable && folderMenu($event, [{ account: account.id, path: folder.path }], folder.unread ?? 0)"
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
      <section ref="lcolEl" :class="['lcol', { away: paneOpen }]" data-h="sheet" data-bend="none" data-cut="12 12 4 4" data-grid="0 0 0 0" @scroll.passive="onListScroll">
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
        <p v-if="actionError && actionError !== listError" class="quiet bad" role="alert">{{ actionError }}</p>

        <!-- The list's head: one slot, the bulk bar standing where the unread line stands, the same
             height; it eases open and shut as a whole. -->
        <Collapse :show="list !== null && (many || unreadShown > 0)">
          <div v-if="many" class="lslot bbar" data-h="row" data-tick="2" data-on="1">
            <input
              type="checkbox"
              data-h="check"
              :checked="chosen.size === shown.length"
              :indeterminate.prop="chosen.size < shown.length"
              :aria-label="t('mail.bulk.all')"
              @change="chosen.size === shown.length ? (chosen = new Set()) : chooseAll()"
            />
            <span class="bn">{{ t("mail.bulk.count", { count: chosen.size }) }}</span>
            <span class="grow"></span>
            <button type="button" class="ib" data-h="btn" data-quiet :title="t(allSeen ? 'mail.read.markUnread' : 'mail.read.markRead')" @click="markMany(chosenItems, 'seen', !allSeen)">
              <Icon name="mail" :size="15" />
            </button>
            <button type="button" class="ib" data-h="btn" data-quiet :title="t(allFlagged ? 'mail.read.unflag' : 'mail.read.flag')" @click="markMany(chosenItems, 'flagged', !allFlagged)">
              <Icon name="flag" :size="15" />
            </button>
            <button type="button" class="ib" data-h="btn" data-quiet :title="t('mail.read.archive')" :disabled="!canMoveAll(chosenItems, 'archive')" @click="archive([...chosen])">
              <Icon name="archive" :size="15" />
            </button>
            <button
              type="button"
              class="ib"
              data-h="btn"
              data-quiet
              :data-sel="moving ? '1' : undefined"
              :title="t('mail.move.menu')"
              :disabled="!oneAccount(chosenItems)"
              @click="openMove($event, chosenItems)"
            >
              <Icon name="folder" :size="15" />
            </button>
            <button
              type="button"
              class="ib"
              data-h="btn"
              data-quiet
              :title="t(inJunk(chosenItems) ? 'mail.spam.not' : 'mail.spam.report')"
              :disabled="!inJunk(chosenItems) && !canMoveAll(chosenItems, 'junk')"
              @click="spam(chosenItems)"
            >
              <Icon name="shield" :size="15" />
            </button>
            <button type="button" class="ib" data-h="btn" data-quiet :title="t('mail.read.trash')" :disabled="!canMoveAll(chosenItems, 'trash')" @click="trash([...chosen])">
              <Icon name="trash" :size="15" />
            </button>
            <i class="vsep" data-h="rule" aria-hidden="true"></i>
            <button type="button" class="ib" data-h="btn" data-quiet :title="t('mail.bulk.clear')" @click="chosen = new Set()"><Icon name="close" :size="13" /></button>
          </div>
          <div v-else class="lslot lhead">
            <span class="lh1">{{ t("mail.unread.head", { count: unreadShown }) }}</span>
            <span class="grow"></span>
            <button
              v-if="agentsOn.length"
              type="button"
              class="ab sm agent"
              data-h="btn"
              :data-tone="digesting ?? firstAgent"
              data-cut="3"
              :data-sel="digest || digesting ? '1' : undefined"
              :title="t(agentKey(digesting ? 'mail.digest.going' : 'mail.digest.tip', digesting ?? firstAgent))"
              @click="sumUp"
            >
              <Spinner v-if="digesting" :size="11" /><AgentMark v-else :agent="firstAgent" :size="11" />{{ t("mail.digest.button") }}
            </button>
            <button type="button" class="ab sm" data-h="btn" data-cut="3" :disabled="markingAll" @click="markAllRead()">
              <Spinner v-if="markingAll" :size="11" /><Icon v-else name="check" :size="12" />{{ t("mail.allRead.button") }}
            </button>
          </div>
        </Collapse>
        <Collapse :show="filterBy !== 'all'">
          <div class="fchip">
            <span
              >{{ t("mail.filter.chip", { name: filterLabel }) }} · <b class="num">{{ shown.length }}</b></span
            >
            <button type="button" class="ab sm" data-h="btn" data-cut="3" @click="filterBy = 'all'">{{ t("mail.filter.remove") }}</button>
          </div>
        </Collapse>

        <div v-if="!list && listing" class="lwait"><Spinner :size="16" /></div>
        <!-- Nothing shown yet while the folders hold more: the next page is read for it. -->
        <div v-else-if="list && !shown.length && list.more && !searched" class="lmore" role="status">
          <template v-if="moreError || (moreStalled && !moreGoing)">
            <span v-if="moreError">{{ moreError }}</span>
            <button type="button" class="ab sm" data-h="btn" data-cut="3" @click="loadMore(true)">{{ t(moreError ? "mail.retry" : "mail.list.more") }}</button>
          </template>
          <template v-else><Spinner :size="13" /><span>{{ t("mail.list.loadingMore") }}</span></template>
        </div>
        <div v-else-if="list && !shown.length" class="lnone">{{ t(searched ? "mail.list.noMatch" : filterBy !== "all" || splitBy ? "mail.list.noneShown" : "mail.list.empty") }}</div>
        <!-- Only the entries in sight are made (data-hsteady: those that come as it scrolls stand
             whole); the spacers stand for the rest. -->
        <div v-else ref="listEl" class="list" data-h="list" data-hsteady role="listbox" tabindex="0" :aria-multiselectable="true" :aria-label="t('mail.list')" @keydown="onListKey">
          <div v-if="drawn.start > 0" class="vpad" aria-hidden="true" :style="{ height: `${drawn.above}px` }"></div>
          <template v-for="{ key, group, first, item } in drawn.entries" :key="key">
            <div v-if="group" class="ve" :data-vkey="key" :data-vfirst="first ? '1' : undefined" :data-vshut="group.items.every((each) => closing.has(each.id)) ? '1' : undefined">
              <Collapse :show="group.items.some((each) => !closing.has(each.id))">
                <div :class="['gl', 'section-label', { first }]">{{ group.label }}</div>
              </Collapse>
            </div>
            <div v-else-if="item" class="ve" :data-vkey="key">
            <Collapse :show="!closing.has(item.id)">
            <div
              role="option"
              data-h="row"
              :data-mail="item.id"
              :aria-selected="selected === item.id || chosen.has(item.id)"
              :aria-posinset="placeOf.get(item.id)"
              :aria-setsize="shown.length"
              :data-on="selected === item.id ? '1' : undefined"
              :data-sel="chosen.has(item.id) ? '1' : undefined"
              data-tick="2"
              :class="['r1', { on: selected === item.id, unread: !item.seen, checks: many }]"
              @click="rowClick(item, $event)"
              @pointerdown="rowDown(item, $event)"
              @contextmenu.prevent="rowMenu(item, $event)"
            >
              <input v-if="many" type="checkbox" class="rck" data-h="check" :checked="chosen.has(item.id)" :aria-label="t('mail.bulk.pick')" @click.stop="toggleChosen(item)" @pointerdown.stop />
              <span class="r1a">
                <i v-if="!item.seen" class="ud" data-h="dot" data-tone="white"></i>
                <b>{{ rowName(item) }}</b>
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
            </Collapse>
            </div>
          </template>
          <div v-if="drawn.end < entries.length" class="vpad" aria-hidden="true" :style="{ height: `${drawn.below}px` }"></div>
          <!-- The list's end while its folders hold more: the next page is read as it comes into sight. -->
          <div v-if="list?.more" class="lmore" role="status">
            <template v-if="moreError || (moreStalled && !moreGoing)">
              <span v-if="moreError">{{ moreError }}</span>
              <button type="button" class="ab sm" data-h="btn" data-cut="3" @click="loadMore(true)">{{ t(moreError ? "mail.retry" : "mail.list.more") }}</button>
            </template>
            <template v-else><Spinner :size="13" /><span>{{ t("mail.list.loadingMore") }}</span></template>
          </div>
        </div>
      </section>

      <!-- The mail picked, whole. -->
      <section ref="sideEl" :class="['side', { away: narrow && !paneOpen }]" tabindex="-1" data-h="sheet" data-bend="right" data-cut="14 4 14 4" data-grid="0 0 0 0">
        <div v-if="paneOpen" class="backbar">
          <button type="button" class="ab sm" data-h="btn" data-cut="3" @click="back"><Icon name="back" :size="13" />{{ t("mail.read.back") }}</button>
        </div>
        <!-- The unread summed up by an agent, in two groups: what asks something of the user, and
             what is there to be known. -->
        <div v-if="digesting && !selected" class="digest">
          <div class="dh">
            <AgentMark :agent="digesting" :size="14" /><b>{{ t("mail.digest.title") }}</b><span class="grow"></span>
          </div>
          <div class="dwait"><Spinner :size="14" />{{ t(agentKey("mail.digest.going", digesting)) }}</div>
          <div><button type="button" class="ab sm" data-h="btn" data-cut="3" @click="sumUp">{{ t("common.cancel") }}</button></div>
        </div>
        <div v-else-if="digest && !selected" class="digest">
          <div class="dh">
            <AgentMark :agent="firstAgent" :size="14" /><b>{{ t("mail.digest.title") }}</b><span class="dm">{{ t("mail.digest.count", { count: digestCount }) }}</span>
            <span class="grow"></span>
            <button type="button" class="ib" data-h="btn" data-quiet :title="t('common.close')" :aria-label="t('common.close')" @click="digest = null"><Icon name="close" :size="13" /></button>
          </div>
          <template v-if="digest.asks.length">
            <div class="dg section-label">{{ t("mail.digest.asks") }}</div>
            <div class="dlist" data-h="list">
              <div v-for="row in digest.asks" :key="row.id" class="drow" data-h="row" data-press data-tick="2" @click="digestOpen(row.id)">
                <span class="dt"
                  ><b>{{ digestWho(row.id) }}</b><span>{{ row.line }}</span></span
                >
                <button type="button" class="ab sm" data-h="btn" data-cut="3" @click.stop="digestOpen(row.id, true)">{{ t("mail.read.reply") }}</button>
              </div>
            </div>
          </template>
          <template v-if="digest.info.length">
            <div class="dg section-label">{{ t("mail.digest.info") }}</div>
            <div class="dlist" data-h="list">
              <div v-for="row in digest.info" :key="row.id" class="drow" data-h="row" data-press data-tick="2" @click="digestOpen(row.id)">
                <span class="dt"
                  ><b>{{ digestWho(row.id) }}</b><span>{{ row.line }}</span></span
                >
              </div>
            </div>
            <div class="dfoot">
              <button
                type="button"
                class="ab sm"
                data-h="btn"
                data-cut="3"
                @click="
                  archive(digest.info.map((row) => row.id));
                  digest = { asks: digest.asks, info: [] };
                "
              >
                <Icon name="archive" :size="12" />{{ t("mail.digest.archiveInfo", { count: digest.info.length }) }}
              </button>
            </div>
          </template>
        </div>
        <MailRead
          v-else-if="selected && pickedItem"
          :key="selected"
          :item="pickedItem"
          :body="body"
          :reading="reading"
          :error="readError"
          :ask="paneAsk?.id === selected ? paneAsk : null"
          :here="roleOf(pickedItem)"
          :same-sender="items.filter((each) => each.from.address.toLowerCase() === pickedItem!.from.address.toLowerCase() && each.folder === inboxOf(each.account)).map((each) => each.id)"
          @archive="archive([$event])"
          @archive-all="archive($event)"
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
    <div v-if="strips.length || failedBack.length || undoStrips.length" v-lift class="outbox" :popover="liftAttr" data-hroot="menu" :style="footAt">
      <div v-for="each in undoStrips" :key="each.token" class="ostrip" data-h="pane" data-cut="6 6 6 6">
        <Icon :name="each.icon" :size="13" />
        <span class="ow">{{ each.text }}</span>
        <span class="os">{{ each.who }}</span>
        <button type="button" class="ab sm" data-h="btn" data-primary data-cut="3" :disabled="!!stripBusy" @click="undoMove(each.token)">
          <span :class="{ hidden: stripBusy === `undo:${each.token}` }">{{ t("mail.outbox.undo") }}</span>
          <Spinner v-if="stripBusy === `undo:${each.token}`" class="over" :size="11" />
        </button>
      </div>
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
          <span class="ow">{{ t(box.undo ? "mail.outbox.sentArchived" : "mail.outbox.sent") }}</span>
          <span class="os">{{ box.subject || t("mail.noSubject") }}</span>
          <button v-if="box.undo" type="button" class="ab sm" data-h="btn" data-primary data-cut="3" :disabled="!!stripBusy" @click="undoMove(box.undo)">
            <span :class="{ hidden: stripBusy === `undo:${box.undo}` }">{{ t("mail.outbox.undo") }}</span>
            <Spinner v-if="stripBusy === `undo:${box.undo}`" class="over" :size="11" />
          </button>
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

    <MailMovePop
      v-if="moving"
      :anchor="moving.anchor"
      :folders="foldersOf(moving.account)"
      :account="accountName(moving.account)"
      :count="moving.ids.length"
      :here="moving.here"
      :last="lastMoved.get(moving.account) ?? null"
      @pick="movePicked"
      @close="moving = null"
    />
    <span v-if="dragging" v-lift class="ghost" :popover="liftAttr" data-hroot="menu" data-h="pane" data-cut="4 4 4 4" :style="{ left: `${dragging.x + 14}px`, top: `${dragging.y + 10}px` }"
      ><Icon name="mail" :size="12" />{{ t("mail.drag.count", { count: dragging.ids.length }) }}</span
    >
    <ContextMenu ref="menuView" />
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
  grid-template-columns: 216px minmax(320px, 400px) minmax(360px, 1fr);
}
/* Too narrow for the three: the list and the mail share the second column, one of them seen. The
   other keeps its box, so the list stays where it was scrolled. */
.body.three.two {
  grid-template-columns: 216px minmax(0, 1fr);
}
.body.two > .lcol,
.body.two > .side {
  grid-area: 1 / 2;
}
.away {
  visibility: hidden;
}
.side:focus {
  outline: none;
}
.backbar {
  flex-shrink: 0;
  display: flex;
  padding: 14px 22px 0;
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
/* The list's day labels each stand in a box of their own: the first alone sits tight. */
.ve .gl {
  padding-top: 14px;
}
.ve .gl.first {
  padding-top: 4px;
}
.vpad {
  flex-shrink: 0;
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
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 8px;
  min-height: 44px;
  padding: 8px 12px;
  font-size: 11.5px;
  color: var(--text-faint);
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
  position: fixed;
  inset: auto;
  margin: 0;
  padding: 0;
  border: 0;
  background: transparent;
  color: inherit;
  overflow: visible;
  transform: translateX(-50%);
  display: flex;
  flex-direction: column;
  align-items: stretch;
  gap: 8px;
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
/* The list's head: one slot of one height, the unread line or the bulk bar. */
.lslot {
  height: 36px;
  display: flex;
  align-items: center;
  gap: 6px;
  margin: 0 2px 8px;
}
.lhead {
  padding: 0 4px 0 12px;
  font-size: 12px;
  color: var(--text-subtle);
}
.lh1 {
  white-space: nowrap;
}
.bbar {
  gap: 2px;
  padding: 0 6px 0 12px;
  font-size: 12.5px;
}
.bn {
  margin-left: 10px;
  color: var(--text-strong);
  white-space: nowrap;
}
.ib {
  width: 28px;
  height: 28px;
  flex-shrink: 0;
  display: grid;
  place-items: center;
  padding: 0;
  color: var(--text-muted);
}
.ib:disabled {
  opacity: 0.4;
}
.vsep {
  width: 1px;
  height: 16px;
  margin: 0 4px;
}
.ab.agent {
  gap: 6px;
}
.sqb {
  height: 28px;
  padding: 0 9px;
  display: inline-flex;
  align-items: center;
  gap: 6px;
  color: var(--text-muted);
}
.sqb[aria-pressed="true"] {
  color: var(--text-strong);
}
.fbn {
  font-size: 12px;
}
.frow.ksub {
  padding-left: 36px;
  gap: 9px;
}
.fchip {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 0 6px 8px 12px;
  font-size: 12px;
  color: var(--text-subtle);
}
.fchip span {
  flex: 1;
  min-width: 0;
}
.fchip .num {
  font-family: var(--font-mono);
  color: var(--text-soft);
  font-weight: 500;
}
.r1.checks {
  position: relative;
  padding-left: 40px;
}
.rck {
  position: absolute;
  left: 13px;
  top: 12px;
  margin: 0;
}
/* The unread summed up, in the read pane. */
.digest {
  flex: 1;
  overflow: auto;
  padding: 18px 22px;
  display: flex;
  flex-direction: column;
  gap: 6px;
}
.dh {
  display: flex;
  align-items: center;
  gap: 9px;
  padding-bottom: 6px;
  font-size: 14px;
}
.dh b {
  color: var(--text-strong);
  font-weight: 600;
}
.dm {
  font-size: 12px;
  color: var(--text-faint);
}
.dwait {
  display: flex;
  align-items: center;
  gap: 9px;
  padding: 8px 2px 10px;
  font-size: 12.5px;
  color: var(--text-subtle);
}
.dg {
  padding: 12px 2px 4px;
}
.dlist {
  display: flex;
  flex-direction: column;
  gap: 2px;
}
.drow {
  display: flex;
  align-items: flex-start;
  gap: 12px;
  padding: 10px 12px 10px 14px;
  cursor: pointer;
}
.dt {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 3px;
  font-size: 12.5px;
  color: var(--text-soft);
  line-height: 1.5;
}
.dt b {
  font-weight: 500;
  color: var(--text-strong);
  font-size: 13px;
}
.dfoot {
  margin-top: 10px;
}
/* The mail dragged, under the pointer. */
.ghost {
  position: fixed;
  margin: 0;
  inset: auto;
  border: 0;
  background: transparent;
  color: var(--text-strong);
  overflow: visible;
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 5px 10px;
  font-size: 12px;
  white-space: nowrap;
  pointer-events: none;
}
</style>
