<script setup lang="ts">
// The mail picked, whole: who wrote it to whom and when, what can be done with it (answer, forward,
// a card, a reply the project's agent writes, unread, flag, archive, trash), the project it is bound
// to and what goes on there, the conversation's earlier mails folded above it, its body (MailFrame)
// and its attachments. The list's copy of the mail is the header's until its body comes.
import { computed, nextTick, onBeforeUnmount, ref, watch } from "vue";

import AgentMark from "../../components/AgentMark.vue";
import ContextMenu, { type ContextEntry } from "../../components/ContextMenu.vue";
import Icon from "../../components/Icon.vue";
import Spinner from "../../components/Spinner.vue";
import { agentsOn } from "../../lib/agents";
import { codeOf, hostsOn, isRed, openOnCheckpoint, pageAsked, runTitle } from "../../lib/checkpoint";
import { agentKey } from "../../lib/format";
import { t } from "../../lib/i18n";
import { accountName, accountView, fileSize, longWhen, mailSettings, needsUser, openForward, openReply, problemOf, problemText, quoteOf, shortWhen, who } from "../../lib/mail";
import { cardRequest } from "../../lib/panel";
import { isMac, isWindows } from "../../lib/platform";
import { projectAgent } from "../../lib/start";
import { api, board, snapshot } from "../../lib/store";
import type { Agent, Card, MailAddr, MailAttachment, MailBody, MailFolder, MailItem } from "../../lib/types";
import MailAsk from "./MailAsk.vue";
import MailCardDialog from "./MailCardDialog.vue";
import MailFrame from "./MailFrame.vue";
import MailProjectPop, { type BindScope } from "./MailProjectPop.vue";

/** What the list's menu asked of this mail: its project's pick, a card, the agent's reply. */
export type ReadAsk = { id: string; what: "bind" | "card" | "agent"; n: number };

const props = defineProps<{
  item: MailItem;
  body: MailBody | null;
  reading: boolean;
  error: string;
  ask?: ReadAsk | null;
  /** The mail of the same sender the inbox holds, this one too: what a list left can archive. */
  sameSender?: string[];
  /** The role of the folder it lies in: no way to move it where it is. */
  here?: MailFolder["role"];
}>();
const emit = defineEmits<{
  archive: [id: string];
  archiveAll: [ids: string[]];
  trash: [id: string];
  mark: [item: MailItem, what: "seen" | "flagged", on: boolean];
  changed: [item: MailItem];
  select: [id: string];
  reconnect: [];
}>();

const now = Date.now();
const account = computed(() => accountView(props.item.account));
const projects = computed(() => snapshot.value?.projects ?? []);

function projectOf(path: string | null | undefined) {
  return path ? (projects.value.find((project) => project.path === path) ?? null) : null;
}

function projectName(path: string | null | undefined): string {
  return projectOf(path)?.name ?? path?.split("/").pop() ?? "";
}

const bound = computed(() => projectOf(props.item.project));
/** The agent that writes the reply or takes the card: the bound project's, else the first one on. */
const agent = computed<Agent>(() => projectAgent(bound.value));
const anyAgent = computed(() => agentsOn.value.length > 0);

const initial = computed(() => (props.item.from.name || props.item.from.address).trim().slice(0, 1).toUpperCase() || "?");

function names(list: MailAddr[]): string {
  return list.map(who).join(", ");
}

/* ---------- the project ---------- */

const WHY = {
  thread: "mail.bind.why.thread",
  from: "mail.bind.why.from",
  to: "mail.bind.why.to",
  domain: "mail.bind.why.domain",
  subject: "mail.bind.why.subject",
} as const;

const red = computed(() => {
  if (!hostsOn.value) return null;
  const run = codeOf(props.item.project)?.run;
  return run && isRed(run) ? run : null;
});

const bondBusy = ref(false);
const bondError = ref("");

async function bind(path: string, scope: BindScope): Promise<void> {
  pop.value = null;
  bondBusy.value = true;
  bondError.value = "";
  try {
    emit("changed", await api.mailBind(props.item.id, scope, path));
  } catch (reason) {
    bondError.value = problemText(reason);
  } finally {
    bondBusy.value = false;
  }
}

async function unbind(): Promise<void> {
  bondBusy.value = true;
  bondError.value = "";
  try {
    emit("changed", await api.mailUnbind(props.item.id));
  } catch (reason) {
    bondError.value = problemText(reason);
  } finally {
    bondBusy.value = false;
  }
}

/** The card bound to this mail: the one the core found, or the one just made. */
const madeCard = ref<Card | null>(null);
const cardId = computed(() => madeCard.value?.id ?? props.body?.card ?? null);

function openCard(): void {
  const id = cardId.value;
  if (!id) return;
  const path = board.value?.find((card) => card.id === id)?.path ?? madeCard.value?.path ?? props.item.project ?? "";
  cardRequest.value = { id, path };
  pageAsked.value = "board";
}

/** A menu under the button clicked, kept inside the window by the menu itself. */
function menuUnder(event: MouseEvent, entries: ContextEntry[]): void {
  const box = (event.currentTarget as HTMLElement).getBoundingClientRect();
  menu.value?.show({ clientX: box.left, clientY: box.bottom + 4 }, entries);
}

/** The bound project's button: why it is bound, its red run, its card, and the unbinding. */
function projectMenu(event: MouseEvent): void {
  const path = props.item.project;
  if (!path) return;
  const entries: ContextEntry[] = [];
  if (props.item.bind) entries.push({ kind: "head", key: "why", label: t(WHY[props.item.bind]) });
  const run = red.value;
  if (run) entries.push({ kind: "item", key: "red", label: runTitle(run), icon: "pull-request", danger: true, run: () => openOnCheckpoint(path) });
  if (cardId.value) entries.push({ kind: "item", key: "card", label: t("mail.card.open"), icon: "board", run: openCard });
  if (run || cardId.value) entries.push({ kind: "sep", key: "sep" });
  entries.push({ kind: "item", key: "unbind", label: t("mail.bind.remove"), icon: "close", run: () => void unbind() });
  menuUnder(event, entries);
}

/* ---------- the project picked in a pane under its button ---------- */

type Pop = { kind: "bind" | "clash" | "write"; anchor: HTMLElement };
const pop = ref<Pop | null>(null);

function ask(kind: Pop["kind"], event: Event): void {
  const anchor = event.currentTarget as HTMLElement;
  pop.value = pop.value?.kind === kind ? null : { kind, anchor };
}

function picked(path: string, scope: BindScope, note: string): void {
  const kind = pop.value?.kind;
  if (kind === "write") {
    pop.value = null;
    void write(path || null, note);
  } else void bind(path, scope);
}

/* ---------- the reply the agent writes ---------- */

/** The agent writing, and the project it may read (none: it writes from the mail alone). */
const drafting = ref<{ agent: Agent; path: string | null } | null>(null);
const draftError = ref("");
let draftAsk = 0;

/** The reply drafted by an agent: the project's, in its folder, else the first agent on, from the
 * mail alone; `note` is what the user told it. */
async function write(path: string | null, note: string): Promise<void> {
  const body = props.body;
  if (!body || drafting.value) return;
  const mine = ++draftAsk;
  const by = projectAgent(projectOf(path));
  drafting.value = { agent: by, path };
  draftError.value = "";
  try {
    const text = await api.mailAgentDraft(props.item.id, path, note);
    if (mine === draftAsk) openReply(body, false, quoteOf(body), text, { agent: by, project: path ?? "" });
  } catch (reason) {
    if (mine === draftAsk && problemOf(reason) !== "cancelled") draftError.value = t(agentKey("mail.agent.failed", by));
  } finally {
    if (mine === draftAsk) drafting.value = null;
  }
}

/** The agent's button: its pane while nothing is written, the stop while its agent writes. */
function askWrite(event: MouseEvent): void {
  if (drafting.value) stopDraft();
  else ask("write", event);
}

/** What the agent's button says it does: the reason it failed, what it is writing, or its word. */
const agentTip = computed(() => {
  if (draftError.value) return draftError.value;
  const going = drafting.value;
  if (!going) return t(agentKey("mail.agent.write", agent.value));
  return going.path ? t(agentKey("mail.agent.writing", going.agent), { name: projectName(going.path) }) : t(agentKey("mail.agent.writingFree", going.agent));
});

function stopDraft(): void {
  draftAsk += 1;
  drafting.value = null;
  void api.mailAgentCancel();
}

onBeforeUnmount(() => {
  if (drafting.value) stopDraft();
});

/* ---------- a card ---------- */

const carding = ref<{ give: boolean } | null>(null);

function made(card: Card): void {
  madeCard.value = card;
}

/** The agent button's other choices: on its right click, or ↓ on it. */
const menu = ref<InstanceType<typeof ContextMenu> | null>(null);

function agentMenu(point: { clientX: number; clientY: number }): void {
  const entries: ContextEntry[] = [
    { kind: "item", key: "give", label: t(agentKey("mail.agent.cardGive", agent.value)), agent: agent.value, enabled: !!props.body, run: () => (carding.value = { give: true }) },
  ];
  menu.value?.show(point, entries);
}

function agentKeyDown(event: KeyboardEvent): void {
  if (event.key !== "ArrowDown" || drafting.value) return;
  event.preventDefault();
  const box = (event.currentTarget as HTMLElement).getBoundingClientRect();
  agentMenu({ clientX: box.left, clientY: box.bottom + 4 });
}

/* ---------- attachments ---------- */

const saving = ref<number | null>(null);
const saved = ref<string | null>(null);
const attachError = ref("");
const revealLabel = t(isMac ? "files.reveal.mac" : isWindows ? "files.reveal.windows" : "files.reveal.linux");

async function save(attachment: MailAttachment): Promise<void> {
  if (saving.value !== null) return;
  saving.value = attachment.index;
  attachError.value = "";
  try {
    const name = await api.mailAttachmentSave(props.item.id, attachment.index);
    if (name) saved.value = name;
  } catch (reason) {
    attachError.value = problemText(reason);
  } finally {
    saving.value = null;
  }
}

/** Every attachment at once, into a folder the system's dialog picks. */
const savingAll = ref(false);
const attTotal = computed(() => fileSize((props.body?.attachments ?? []).reduce((sum, attachment) => sum + attachment.size, 0)));

async function saveAll(): Promise<void> {
  if (savingAll.value || saving.value !== null) return;
  savingAll.value = true;
  attachError.value = "";
  try {
    const got = await api.mailAttachmentsSaveAll(props.item.id);
    if (got) saved.value = t("mail.attach.savedAll", { count: got.count });
  } catch (reason) {
    attachError.value = problemText(reason);
  } finally {
    savingAll.value = false;
  }
}

/* ---------- the list left ---------- */

/** "Abonelikten çık": asked first; a page of the list's opens in the browser, the rest Pitwall
 * sends (one request, or an empty mail from this account). */
const unsubAsking = ref(false);
const unsubBusy = ref(false);
const unsubError = ref("");
const unsubDone = computed(() => props.item.unsubscribed);

async function unsubscribe(answer: string): Promise<void> {
  unsubAsking.value = false;
  if (answer !== "yes" || unsubBusy.value) return;
  unsubBusy.value = true;
  unsubError.value = "";
  try {
    const got = await api.mailUnsubscribe(props.item.id);
    if (got.done) emit("changed", { ...props.item, unsubscribed: true });
  } catch (reason) {
    unsubError.value = problemText(reason);
  } finally {
    unsubBusy.value = false;
  }
}

const unsubText = computed(() => {
  const way = props.item.unsubscribe;
  return t(way === "post" ? "mail.unsub.askPost" : way === "mail" ? "mail.unsub.askMail" : "mail.unsub.askWeb", { name: accountName(props.item.account) });
});

/* ---------- what the list's menu asked ---------- */

const readEl = ref<HTMLElement | null>(null);
let askDone = 0;
watch(
  () => [props.ask?.n, !!props.body] as const,
  async () => {
    const asked = props.ask;
    if (!asked || asked.id !== props.item.id || askDone === asked.n) return;
    if (asked.what === "card") {
      askDone = asked.n;
      carding.value = { give: false };
      return;
    }
    await nextTick();
    const anchor = readEl.value?.querySelector<HTMLElement>(asked.what === "agent" ? ".ab.agent" : ".ab.bind, .ab.proj, .ab.clash");
    if (!anchor) return;
    askDone = asked.n;
    pop.value = { kind: asked.what === "agent" ? "write" : props.item.clash?.length ? "clash" : "bind", anchor };
  },
  { immediate: true },
);

/* ---------- the conversation ---------- */

const earlier = computed(() => props.body?.conversation ?? []);
/** The menu lists this many of them, the latest first. */
const EARLIER_SHOWN = 15;

/** The conversation's earlier mails, in a menu under the header's count: one picked opens. */
function earlierMenu(event: MouseEvent): void {
  const own = account.value?.address.toLowerCase();
  const entries: ContextEntry[] = [{ kind: "head", key: "head", label: t("mail.read.earlier", { count: earlier.value.length }) }];
  for (const mail of earlier.value.slice(-EARLIER_SHOWN).reverse()) {
    const from = mail.from.address.toLowerCase() === own ? t("mail.read.you") : who(mail.from);
    entries.push({ kind: "item", key: mail.id, label: `${from} · ${mail.snippet || mail.subject}`, meta: shortWhen(mail.date, now), run: () => emit("select", mail.id) });
  }
  menuUnder(event, entries);
}

const canArchive = computed(() => !!account.value?.roles.archive && props.here !== "archive" && props.here !== "all");
const lost = computed(() => needsUser(account.value?.state));

/* ---------- Remote pictures: asked about in the actions row, so nothing over the paper comes and goes ---------- */

/** What the frame keeps out (its cleaner's list) and the pictures the core fetched, by address. */
const blocked = ref<string[]>([]);
const swap = ref<Record<string, string>>({});
/** Asked for (the button, or the setting that loads them): what didn't come stays out, unasked again. */
const asked = ref(false);
const imgLoading = ref(false);
const imgError = ref("");

watch(
  () => props.item.id,
  () => {
    blocked.value = [];
    swap.value = {};
    asked.value = false;
    imgLoading.value = false;
    imgError.value = "";
  },
);

/** The button stands while pictures are out and not yet asked for, while they come, and after a failure. */
const imagesShown = computed(() => !!props.body && blocked.value.length > 0 && (!asked.value || imgLoading.value || !!imgError.value));
const imagesTip = computed(() => {
  if (imgLoading.value) return t("mail.images.loading");
  if (imgError.value) return imgError.value;
  return `${t("mail.images.blocked", { count: blocked.value.length })} · ${t("mail.images.show")}`;
});

async function showImages(): Promise<void> {
  if (imgLoading.value || !blocked.value.length) return;
  const id = props.item.id;
  imgLoading.value = true;
  imgError.value = "";
  asked.value = true;
  try {
    const got = await api.mailImages(id, blocked.value.slice(0, 30));
    if (props.item.id === id) swap.value = { ...swap.value, ...got };
  } catch (reason) {
    if (props.item.id === id) imgError.value = problemText(reason);
  } finally {
    if (props.item.id === id) imgLoading.value = false;
  }
}

// With "Uzaktaki görselleri yükle" on, they come as the mail opens.
watch(
  () => blocked.value.length > 0 && mailSettings.value.remoteImages && !asked.value,
  (load) => {
    if (load) void showImages();
  },
  { immediate: true },
);
</script>

<template>
  <div ref="readEl" class="read">
    <div class="rh">
      <div class="subj">{{ item.subject || t("mail.noSubject") }}</div>
      <div class="who">
        <span class="av" data-h="card" data-cut="5" aria-hidden="true">{{ initial }}</span>
        <span class="wt">
          <span class="wn"
            >{{ item.from.name || item.from.address }}<span v-if="item.from.name" class="wa">{{ item.from.address }}</span></span
          >
          <span v-if="item.to.length || item.cc.length" class="wto">
            <template v-if="item.to.length">{{ t("mail.read.to") }} {{ names(item.to) }}</template>
            <template v-if="item.cc.length"><template v-if="item.to.length"> · </template>{{ t("mail.read.cc") }} {{ names(item.cc) }}</template>
          </span>
          <!-- The conversation's count opens its earlier mails in a menu, so nothing comes between
               the actions and the body. -->
          <span class="wto">
            {{ t("mail.read.toAccount", { name: accountName(item.account) }) }} · {{ longWhen(item.date, now)
            }}<template v-if="earlier.length">
              · <button type="button" class="thr" data-h="btn" data-quiet data-cut="3" aria-haspopup="menu" @click="earlierMenu"
                >{{ t("mail.read.thread", { count: Math.max(item.thread, earlier.length + 1) }) }}<Icon name="chevron-down" :size="10"
              /></button></template
            ><template v-else-if="item.thread > 1"> · {{ t("mail.read.thread", { count: item.thread }) }}</template>
          </span>
        </span>
        <!-- A list's mail: the way to leave it, and once left, the rest of its mail archived; both
             in the sender's row, in place of each other, so nothing under it moves. -->
        <template v-if="item.unsubscribe">
          <span class="grow"></span>
          <span v-if="unsubDone" class="unsubd">
            <Icon name="check" :size="12" class="ok" />{{ t("mail.unsub.done") }}
            <button v-if="sameSender?.length" type="button" class="ab sm" data-h="btn" data-cut="3" @click="emit('archiveAll', sameSender)">
              <Icon name="archive" :size="12" />{{ t("mail.unsub.archive", { count: sameSender.length }) }}
            </button>
          </span>
          <button
            v-else
            type="button"
            :class="['ab', 'sm', 'unsubb', { bad: !!unsubError }]"
            data-h="btn"
            data-cut="3"
            :data-tone="unsubError ? 'bad' : undefined"
            :title="unsubError || undefined"
            :disabled="unsubBusy"
            @click="unsubAsking = true"
          >
            <span :class="['lab', { hidden: unsubBusy }]">{{ t("mail.unsub.button") }}</span>
            <Spinner v-if="unsubBusy" class="over" :size="11" />
          </button>
        </template>
      </div>
    </div>

    <div class="acts">
      <button type="button" class="ab" data-h="btn" data-primary data-cut="4" :disabled="!body" :title="t('mail.read.reply')" @click="body && openReply(body, false, quoteOf(body))">
        <Icon name="reply" :size="13" /><span class="lbl reply">{{ t("mail.read.reply") }}</span>
      </button>
      <button
        type="button"
        class="ab sq"
        data-h="btn"
        data-cut="4"
        :disabled="!body"
        :title="t('mail.read.replyAll')"
        :aria-label="t('mail.read.replyAll')"
        @click="body && openReply(body, true, quoteOf(body))"
      >
        <Icon name="reply-all" :size="14" />
      </button>
      <button
        type="button"
        class="ab sq"
        data-h="btn"
        data-cut="4"
        :disabled="!body"
        :title="t('mail.read.forward')"
        :aria-label="t('mail.read.forward')"
        @click="body && openForward(body, quoteOf(body))"
      >
        <Icon name="forward" :size="14" />
      </button>
      <i class="sep" data-h="rule" aria-hidden="true"></i>
      <button type="button" class="ab card" data-h="btn" data-cut="4" :disabled="!body" :title="t('mail.card.title')" @click="carding = { give: false }">
        <Icon name="board" :size="13" /><span class="lbl">{{ t("mail.card.title") }}</span>
      </button>
      <!-- The project's place, between the card and the agent: the one bound (its menu holds why,
           its red run, its card and the unbinding), the two that fit, or none yet (the card made of
           it, the one suggested and the pick). A failure turns the button red, its reason the tip. -->
      <button
        v-if="item.project"
        type="button"
        :class="['ab', 'proj', { bad: !!bondError }]"
        data-h="btn"
        data-cut="4"
        :data-tone="bondError ? 'bad' : undefined"
        aria-haspopup="menu"
        :disabled="bondBusy"
        :title="bondError || (item.bind ? t(WHY[item.bind]) : projectName(item.project))"
        @click="projectMenu"
      >
        <span :class="['lab', { hidden: bondBusy }]">
          <i v-if="red" class="pdot" data-h="dot" data-tone="bad"></i><Icon v-else name="link" :size="13" /><span class="pn">{{ projectName(item.project) }}</span
          ><Icon name="chevron-down" :size="10" class="cv" />
        </span>
        <Spinner v-if="bondBusy" class="over" :size="11" />
      </button>
      <button
        v-else-if="item.clash?.length"
        type="button"
        :class="['ab', 'clash', { bad: !!bondError }]"
        data-h="btn"
        data-cut="4"
        :data-tone="bondError ? 'bad' : 'warn'"
        aria-haspopup="dialog"
        :disabled="bondBusy"
        :title="bondError || t('mail.bind.clash', { count: item.clash.length })"
        @click="ask('clash', $event)"
      >
        <span :class="['lab', { hidden: bondBusy }]">
          <Icon name="link" :size="13" /><span class="lbl">{{ t("mail.bind.clash", { count: item.clash.length }) }}</span><Icon name="chevron-down" :size="10" class="cv" />
        </span>
        <Spinner v-if="bondBusy" class="over" :size="11" />
      </button>
      <template v-else>
        <button v-if="cardId" type="button" class="ab" data-h="btn" data-cut="4" @click="openCard"><Icon name="board" :size="13" />{{ t("mail.card.open") }}</button>
        <button v-if="body?.suggest" type="button" class="ab" data-h="btn" data-cut="4" :disabled="bondBusy" @click="bind(body.suggest.path, 'from')">
          <Icon name="link" :size="13" />{{ t("mail.bind.suggest", { name: body.suggest.name }) }}
        </button>
        <button
          type="button"
          :class="['ab', 'bind', { bad: !!bondError }]"
          data-h="btn"
          data-cut="4"
          :data-tone="bondError ? 'bad' : undefined"
          aria-haspopup="dialog"
          :disabled="bondBusy"
          :title="bondError || t('mail.bind.title')"
          @click="ask('bind', $event)"
        >
          <span :class="['lab', { hidden: bondBusy }]"><Icon name="link" :size="13" /><span class="lbl">{{ t("mail.bind.title") }}</span></span>
          <Spinner v-if="bondBusy" class="over" :size="11" />
        </button>
      </template>
      <!-- The agent's button is also where its reply is being written (a click stops it) and where
           it failed (red, the reason its tip). -->
      <button
        v-if="anyAgent"
        type="button"
        :class="['ab', 'agent', { bad: !!draftError && !drafting }]"
        data-h="btn"
        :data-tone="draftError && !drafting ? 'bad' : (drafting?.agent ?? agent)"
        data-cut="4"
        :disabled="!body"
        :aria-haspopup="drafting ? undefined : 'menu'"
        :aria-label="drafting ? `${agentTip} · ${t('common.stop')}` : undefined"
        :title="agentTip"
        @click="askWrite"
        @contextmenu.prevent="!drafting && agentMenu($event)"
        @keydown="agentKeyDown"
      >
        <template v-if="drafting">
          <Spinner :size="11" /><span class="lbl">{{ t(agentKey("mail.agent.writingFree", drafting.agent)) }}</span><Icon name="stop" :size="10" class="stopm" />
        </template>
        <template v-else>
          <AgentMark :agent="agent" :size="12" /><span class="lbl">{{ t(agentKey("mail.agent.write", agent)) }}</span>
        </template>
      </button>
      <span class="grow"></span>
      <!-- The quiet marks stand together at the right: on a pane too narrow for the row they go to
           a line of their own there, never out of sight. -->
      <span class="marks">
      <!-- The mail's remote pictures, kept out: their count to show them, a spinner while they come,
           the reason in red when they didn't (a click tries again). -->
      <button
        v-if="imagesShown"
        type="button"
        class="ib img"
        :class="{ bad: !!imgError }"
        data-h="btn"
        data-quiet
        :aria-busy="imgLoading"
        :title="imagesTip"
        :aria-label="imagesTip"
        @click="showImages"
      >
        <Spinner v-if="imgLoading" :size="13" /><Icon v-else name="image" :size="15" /><span v-if="!imgLoading" class="imgn">{{ blocked.length }}</span>
      </button>
      <button
        type="button"
        class="ib"
        data-h="btn"
        data-quiet
        :title="t(item.seen ? 'mail.read.markUnread' : 'mail.read.markRead')"
        :aria-label="t(item.seen ? 'mail.read.markUnread' : 'mail.read.markRead')"
        @click="emit('mark', item, 'seen', !item.seen)"
      >
        <Icon name="mail" :size="15" />
      </button>
      <button
        type="button"
        :class="['ib', { on: item.flagged }]"
        data-h="btn"
        data-quiet
        :aria-pressed="item.flagged"
        :title="t('mail.read.flag')"
        :aria-label="t('mail.read.flag')"
        @click="emit('mark', item, 'flagged', !item.flagged)"
      >
        <Icon name="flag" :size="15" />
      </button>
      <button
        v-if="canArchive"
        type="button"
        class="ib"
        data-h="btn"
        data-quiet
        :title="t('mail.read.archive')"
        :aria-label="t('mail.read.archive')"
        @click="emit('archive', item.id)"
      >
        <Icon name="archive" :size="15" />
      </button>
      <button v-if="here !== 'trash'" type="button" class="ib" data-h="btn" data-quiet :title="t('mail.read.trash')" :aria-label="t('mail.read.trash')" @click="emit('trash', item.id)">
        <Icon name="trash" :size="15" />
      </button>
      </span>
    </div>

    <!-- Nothing stands between the actions and the body: what the bond, the agent and the
         conversation say is in their own buttons, so the body never moves down. A failure is also
         said aloud, the button only showing it. -->
    <p class="sr-only" role="alert">{{ bondError || draftError || unsubError }}</p>

    <div class="scroll fadey" data-hclip>
      <!-- Where the mail will stand: the kit's pane, its glass a shade lighter (data-alpha) so its
           ground and edge show, until it comes. -->
      <div v-if="!body && reading" class="wait" data-h="pane" data-cut="8 8 8 8" data-alpha="1.8"><Spinner :size="16" /></div>
      <div v-else-if="!body && error" class="wait bad" data-h="pane" data-cut="8 8 8 8" data-alpha="1.8">
        <span>{{ error }}</span>
        <button v-if="lost" type="button" class="ab" data-h="btn" data-cut="4" @click="emit('reconnect')">{{ t("mail.reconnect") }}</button>
      </div>
      <MailFrame v-else-if="body" :html="body.html" :text="body.text" :swap="swap" @blocked="blocked = $event" />

      <template v-if="body?.attachments.length">
        <div v-if="body.attachments.length > 1" class="atthead">
          <span class="ai"><Icon name="paperclip" :size="14" /></span>
          <span>{{ t("mail.attach.count", { count: body.attachments.length }) }} · {{ attTotal }}</span>
          <span class="grow"></span>
          <button type="button" class="ab sm" data-h="btn" data-cut="3" :disabled="savingAll || saving !== null" @click="saveAll">
            <span :class="['lab', { hidden: savingAll }]"><Icon name="download" :size="12" />{{ t("mail.attach.saveAll") }}</span>
            <Spinner v-if="savingAll" class="over" :size="11" />
          </button>
        </div>
        <div v-for="attachment in body.attachments" :key="attachment.index" class="att" data-h="row">
          <span class="ai"><Icon name="paperclip" :size="14" /></span>
          <span class="an">{{ attachment.name }}</span>
          <span class="as">{{ fileSize(attachment.size) }}</span>
          <span class="grow"></span>
          <button type="button" class="ab sm" data-h="btn" data-cut="3" :disabled="saving !== null" @click="save(attachment)">
            <span :class="['lab', { hidden: saving === attachment.index }]"><Icon name="download" :size="12" />{{ t("mail.attach.save") }}</span>
            <Spinner v-if="saving === attachment.index" class="over" :size="11" />
          </button>
        </div>
        <div v-if="saved" class="savedl">
          <span>{{ t("mail.attach.saved", { name: saved }) }}</span>
          <button type="button" class="sb" data-h="btn" data-cut="3" @click="api.mailAttachmentReveal()">{{ revealLabel }}</button>
        </div>
        <p v-if="attachError" class="line bad" role="alert">{{ attachError }}</p>
      </template>
    </div>

    <MailProjectPop
      v-if="pop"
      :key="pop.kind"
      :anchor="pop.anchor"
      :title="pop.kind === 'write' ? (each: Agent) => t(agentKey('mail.agent.write', each)) : t('mail.bind.title')"
      :confirm="pop.kind === 'write' ? t('mail.agent.go') : t('mail.bind.confirm')"
      :scopes="pop.kind !== 'write'"
      :agent="pop.kind === 'write'"
      :note="pop.kind === 'write'"
      :free="pop.kind === 'write' ? t('mail.agent.noProject') : undefined"
      :hint="pop.kind === 'write' ? (each: Agent) => t(agentKey('mail.agent.hint', each)) : undefined"
      :paths="pop.kind === 'clash' ? item.clash : null"
      :initial="pop.kind === 'write' ? (bound ? item.project : '') : (item.clash?.[0] ?? body?.suggest?.path ?? null)"
      @pick="picked"
      @close="pop = null"
    />
    <MailCardDialog v-if="carding" :item="item" :give="carding.give" @made="made" @close="carding = null" />
    <MailAsk
      v-if="unsubAsking"
      :title="t('mail.unsub.askTitle', { name: item.from.name || item.from.address })"
      :text="unsubText"
      :buttons="[
        { id: 'no', label: t('common.cancel') },
        { id: 'yes', label: t(item.unsubscribe === 'web' ? 'mail.unsub.openPage' : 'mail.unsub.button'), tone: 'primary' },
      ]"
      safe="no"
      @answer="unsubscribe"
    />
    <ContextMenu ref="menu" />
  </div>
</template>

<style scoped src="./reset.css"></style>
<style scoped>
.read {
  flex: 1;
  display: flex;
  flex-direction: column;
  min-height: 0;
  min-width: 0;
}
.rh {
  padding: 18px 22px 10px;
}
.subj {
  font-size: 17px;
  font-weight: 600;
  color: var(--text-strong);
  line-height: 1.3;
  overflow-wrap: anywhere;
}
.who {
  display: flex;
  gap: 11px;
  align-items: center;
  margin-top: 12px;
}
.av {
  width: 30px;
  height: 30px;
  flex-shrink: 0;
  display: grid;
  place-items: center;
  color: var(--text-soft);
  font-size: 13px;
  font-weight: 600;
}
.wt {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
}
.wn {
  font-size: 13px;
  font-weight: 500;
  color: var(--text-name);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.wa {
  margin-left: 6px;
  font-family: var(--font-mono);
  font-size: 11.5px;
  font-weight: 400;
  color: var(--text-subtle);
}
.wto {
  font-family: var(--font-mono);
  font-size: 11.5px;
  color: var(--text-subtle);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
/* The row as wide as the read pane lets it be: on a narrow one the card's and the agent's words go
   (their marks and tooltips stay), then Reply's; narrower still, the quiet marks take a line. */
.acts {
  container-type: inline-size;
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 6px 22px 12px;
  flex-wrap: wrap;
  min-width: 0;
}
.marks {
  margin-left: auto;
  display: flex;
  align-items: center;
  gap: 6px;
}
@container (max-width: 640px) {
  .ab.card .lbl,
  .ab.bind .lbl,
  .ab.agent .lbl {
    display: none;
  }
  .ab.card,
  .ab.bind,
  .ab.agent {
    width: 28px;
    padding: 0;
    justify-content: center;
  }
}
@container (max-width: 440px) {
  .ab .lbl.reply {
    display: none;
  }
  .ab[data-primary] {
    width: 28px;
    padding: 0;
    justify-content: center;
  }
}
.ab {
  position: relative;
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 28px;
  padding: 0 11px 0 10px;
  font-size: 12.5px;
  white-space: nowrap;
  color: var(--text-soft);
  flex-shrink: 0;
}
.ab[data-primary] {
  color: var(--text-strong);
}
.ab.agent {
  color: var(--claude-soft);
}
.ab.agent[data-tone="codex"] {
  color: var(--codex-text);
}
.ab.agent[data-tone="antigravity"] {
  color: var(--antigravity-text);
}
/* An icon of its own in a framed button, as square as the words' buttons are tall. */
.ab.sq {
  width: 28px;
  padding: 0;
  justify-content: center;
}
.ab.sm {
  height: 24px;
  font-size: 12px;
  padding: 0 9px 0 8px;
}
.lab {
  display: inline-flex;
  align-items: center;
  gap: 6px;
}
.sep {
  width: 1px;
  height: 18px;
  margin: 0 4px;
  flex-shrink: 0;
}
.grow {
  flex: 1;
}
.ib {
  width: 30px;
  height: 30px;
  flex-shrink: 0;
  display: grid;
  place-items: center;
  padding: 0;
  color: var(--text-muted);
}
.ib.on {
  color: var(--warn-text);
}
/* The pictures' button carries its count beside the mark. */
.ib.img {
  width: auto;
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 0 7px;
}
.ib.img.bad {
  color: var(--bad-text);
}
.imgn {
  font-size: 12px;
  font-variant-numeric: tabular-nums;
}
/* The conversation's count in the header's line, a quiet button in its words' face. */
.thr {
  display: inline-flex;
  align-items: center;
  gap: 3px;
  width: auto;
  height: auto;
  padding: 0 4px;
  margin: 0 -2px;
  font: inherit;
  line-height: inherit;
  color: var(--text-soft);
}
.cv {
  flex-shrink: 0;
  color: var(--text-muted);
}
/* The bound project's name, cut on a narrow pane; its red run a dot before it. */
.pn {
  max-width: 160px;
  overflow: hidden;
  text-overflow: ellipsis;
}
.pdot {
  width: 7px;
  height: 7px;
  flex-shrink: 0;
}
.ab.clash {
  color: var(--warn-text);
}
.ab.bad,
.ab.bad .cv {
  color: var(--bad-text);
}
.stopm {
  flex-shrink: 0;
  opacity: 0.85;
}
.line {
  margin: 0 22px 8px;
  font-size: 12px;
  line-height: 1.5;
}
.bad {
  color: var(--bad-text);
}
.scroll {
  flex: 1;
  min-height: 0;
  overflow: auto;
  padding: 4px 22px 14px;
  display: flex;
  flex-direction: column;
}
.wait {
  flex: 1;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 12px;
  min-height: 120px;
  font-size: 12.5px;
  color: var(--text-faint);
  text-align: center;
}
.sb {
  flex-shrink: 0;
  height: 22px;
  padding: 0 8px;
  font-size: 12px;
}
.att {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 3px 6px 3px 12px;
  margin-top: 2px;
  flex-shrink: 0;
}
.mframe + .att {
  margin-top: 10px;
}
/* Several attachments: their count and weight, and all of them saved at once. */
.atthead {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 3px 6px 3px 12px;
  margin-top: 10px;
  margin-bottom: 2px;
  font-size: 12px;
  color: var(--text-subtle);
}
.unsubd {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  font-size: 12px;
  color: var(--text-subtle);
  white-space: nowrap;
}
.unsubb,
.unsubd .ab {
  flex-shrink: 0;
}
.unsubd .ok {
  color: var(--run-text);
}
.ai {
  color: var(--text-muted);
  display: inline-flex;
}
.an {
  min-width: 0;
  font-family: var(--font-mono);
  font-size: 12px;
  color: var(--text-strong);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.as {
  flex-shrink: 0;
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--text-faint);
}
.savedl {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-top: 8px;
  font-size: 12px;
  color: var(--text-subtle);
}
.hidden {
  visibility: hidden;
}
.over {
  position: absolute;
  inset: 0;
  margin: auto;
}
button {
  cursor: pointer;
}
button:disabled {
  cursor: default;
}
</style>
