<script setup lang="ts">
// The mail picked, whole: who wrote it to whom and when, what can be done with it (answer, forward,
// a card, a reply the project's agent writes, unread, flag, archive, trash), the project it is bound
// to and what goes on there, the conversation's earlier mails folded above it, its body (MailFrame)
// and its attachments. The list's copy of the mail is the header's until its body comes.
import { computed, onBeforeUnmount, ref, watch } from "vue";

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
import type { Agent, Card, MailAddr, MailAttachment, MailBody, MailItem } from "../../lib/types";
import MailCardDialog from "./MailCardDialog.vue";
import MailFrame from "./MailFrame.vue";
import MailProjectPop, { type BindScope } from "./MailProjectPop.vue";

const props = defineProps<{ item: MailItem; body: MailBody | null; reading: boolean; error: string }>();
const emit = defineEmits<{
  archive: [id: string];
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

function askWrite(event: MouseEvent): void {
  ask("write", event);
}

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
  if (event.key !== "ArrowDown") return;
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

/* ---------- the conversation ---------- */

const earlierOpen = ref(false);
const earlier = computed(() => props.body?.conversation ?? []);
const earlierWho = computed(() => {
  const seen = new Set<string>();
  const own = account.value?.address.toLowerCase();
  for (const mail of earlier.value) seen.add(mail.from.address.toLowerCase() === own ? t("mail.read.you") : who(mail.from));
  return [...seen].slice(0, 3).join(", ");
});

function openEarlier(event: KeyboardEvent, id: string): void {
  if (event.key !== "Enter" && event.key !== " ") return;
  event.preventDefault();
  emit("select", id);
}

const canArchive = computed(() => !!account.value?.roles.archive);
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
  <div class="read">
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
          <span class="wto">
            {{ t("mail.read.toAccount", { name: accountName(item.account) }) }} · {{ longWhen(item.date, now)
            }}<template v-if="item.thread > 1"> · {{ t("mail.read.thread", { count: item.thread }) }}</template>
          </span>
        </span>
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
      <!-- No project yet: the card made of it, the one suggested and the pick, in the row between
           the card and the agent. -->
      <template v-if="!item.project && !item.clash?.length">
        <button v-if="cardId" type="button" class="ab" data-h="btn" data-cut="4" @click="openCard"><Icon name="board" :size="13" />{{ t("mail.card.open") }}</button>
        <button v-if="body?.suggest" type="button" class="ab" data-h="btn" data-cut="4" :disabled="bondBusy" @click="bind(body.suggest.path, 'from')">
          <Icon name="link" :size="13" />{{ t("mail.bind.suggest", { name: body.suggest.name }) }}
        </button>
        <button type="button" class="ab bind" data-h="btn" data-cut="4" aria-haspopup="dialog" :disabled="bondBusy" :title="t('mail.bind.title')" @click="ask('bind', $event)">
          <span :class="['lab', { hidden: bondBusy }]"><Icon name="link" :size="13" /><span class="lbl">{{ t("mail.bind.title") }}</span></span>
          <Spinner v-if="bondBusy" class="over" :size="11" />
        </button>
      </template>
      <button
        v-if="anyAgent"
        type="button"
        class="ab agent"
        data-h="btn"
        :data-tone="agent"
        data-cut="4"
        :disabled="!body || !!drafting"
        :aria-haspopup="'menu'"
        :title="t(agentKey('mail.agent.write', agent))"
        @click="askWrite"
        @contextmenu.prevent="agentMenu($event)"
        @keydown="agentKeyDown"
      >
        <AgentMark :agent="agent" :size="12" /><span class="lbl">{{ t(agentKey("mail.agent.write", agent)) }}</span>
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
      <button type="button" class="ib" data-h="btn" data-quiet :title="t('mail.read.trash')" :aria-label="t('mail.read.trash')" @click="emit('trash', item.id)">
        <Icon name="trash" :size="15" />
      </button>
      </span>
    </div>

    <!-- The project: bound (why, what goes on there), two that fit, a suggestion, or none yet. -->
    <div v-if="item.project" class="bond" data-h="row" :data-state="red ? 'crash' : undefined" data-tick="2">
      <span class="bp">{{ projectName(item.project) }}</span>
      <span class="bl">{{ item.bind ? t(WHY[item.bind]) : "" }}</span>
      <span class="grow"></span>
      <button v-if="red" type="button" class="chipb bad" data-h="btn" data-cut="3" @click="openOnCheckpoint(item.project)">
        <Icon name="pull-request" :size="12" />{{ runTitle(red) }}
      </button>
      <button v-if="cardId" type="button" class="chipb" data-h="btn" data-cut="3" @click="openCard"><Icon name="board" :size="12" />{{ t("mail.card.open") }}</button>
      <button type="button" class="chipb" data-h="btn" data-cut="3" :disabled="bondBusy" @click="unbind">
        <span :class="{ hidden: bondBusy }">{{ t("mail.bind.remove") }}</span><Spinner v-if="bondBusy" class="over" :size="11" />
      </button>
    </div>
    <div v-else-if="item.clash?.length" class="bond" data-h="row" data-state="warn" data-tick="2">
      <span class="bl">{{ t("mail.bind.clash", { count: item.clash.length }) }}</span>
      <span class="grow"></span>
      <button type="button" class="chipb" data-h="btn" data-cut="3" :disabled="bondBusy" @click="ask('clash', $event)">{{ t("mail.bind.pickOne") }}</button>
    </div>
    <p v-if="bondError" class="line bad" role="alert">{{ bondError }}</p>

    <!-- The agent writing the reply. -->
    <div v-if="drafting" class="dstrip" data-h="row" data-state="work" :data-agent="drafting.agent" data-tick="2" :data-tone="drafting.agent">
      <AgentMark :agent="drafting.agent" :size="12" />
      <span v-if="drafting.path">{{ t(agentKey("mail.agent.writing", drafting.agent), { name: projectName(drafting.path) }) }}</span>
      <span v-else>{{ t(agentKey("mail.agent.writingFree", drafting.agent)) }}</span>
      <Spinner :size="11" />
      <span class="grow"></span>
      <button type="button" class="sb" data-h="btn" data-cut="3" @click="stopDraft">{{ t("common.stop") }}</button>
    </div>
    <p v-else-if="draftError" class="line bad" role="alert">{{ draftError }}</p>

    <div class="scroll fadey" data-hclip>
      <template v-if="earlier.length">
        <button type="button" class="earlier" data-h="btn" data-cut="3" :aria-expanded="earlierOpen" @click="earlierOpen = !earlierOpen">
          <Icon :name="earlierOpen ? 'chevron-down' : 'chevron'" :size="10" />
          <span>{{ t("mail.read.earlier", { count: earlier.length }) }}</span>
          <span class="eh">{{ earlierWho }}</span>
        </button>
        <template v-if="earlierOpen">
          <div
            v-for="mail in earlier"
            :key="mail.id"
            class="tc"
            data-h="card"
            data-cut="5"
            role="button"
            tabindex="0"
            @click="emit('select', mail.id)"
            @keydown="openEarlier($event, mail.id)"
          >
            <span class="tcw">{{ mail.from.address.toLowerCase() === account?.address.toLowerCase() ? t("mail.read.you") : who(mail.from) }}</span>
            <span class="tcl">{{ mail.snippet || mail.subject }}</span>
            <span class="tct">{{ shortWhen(mail.date, now) }}</span>
          </div>
        </template>
      </template>

      <!-- Where the mail will stand: the kit's pane, its glass a shade lighter (data-alpha) so its
           ground and edge show, until it comes. -->
      <div v-if="!body && reading" class="wait" data-h="pane" data-cut="8 8 8 8" data-alpha="1.8"><Spinner :size="16" /></div>
      <div v-else-if="!body && error" class="wait bad" data-h="pane" data-cut="8 8 8 8" data-alpha="1.8">
        <span>{{ error }}</span>
        <button v-if="lost" type="button" class="ab" data-h="btn" data-cut="4" @click="emit('reconnect')">{{ t("mail.reconnect") }}</button>
      </div>
      <MailFrame v-else-if="body" :html="body.html" :text="body.text" :swap="swap" @blocked="blocked = $event" />

      <template v-if="body?.attachments.length">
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
.bond {
  margin: 0 14px 6px;
  display: flex;
  align-items: center;
  gap: 10px;
  min-height: 40px;
  padding: 8px 10px 8px 14px;
  font-size: 12px;
  color: var(--text-subtle);
}
.bp {
  flex-shrink: 0;
  white-space: nowrap;
  font-family: var(--font-mono);
  font-weight: 500;
  color: var(--text-strong);
}
/* Its words' width, cut only when the row runs out: .grow takes what is left. */
.bl {
  flex: 0 1 auto;
  min-width: 0;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.chipb {
  position: relative;
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 24px;
  padding: 0 9px;
  font-size: 11.5px;
  color: var(--text-soft);
  white-space: nowrap;
  flex-shrink: 0;
}
.chipb.bad {
  color: var(--crash-text);
  flex-shrink: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
}
.line {
  margin: 0 22px 8px;
  font-size: 12px;
  line-height: 1.5;
}
.bad {
  color: var(--bad-text);
}
.dstrip {
  display: flex;
  align-items: center;
  gap: 8px;
  min-height: 32px;
  margin: 0 14px 8px;
  padding: 3px 6px 3px 14px;
  font-size: 12px;
  color: var(--claude-soft);
}
.dstrip[data-tone="codex"] {
  color: var(--codex-text);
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
  padding: 8px 10px 8px 12px;
  margin-top: 8px;
  flex-shrink: 0;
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
.earlier {
  align-self: flex-start;
  display: flex;
  align-items: center;
  gap: 8px;
  height: 26px;
  margin: 0 0 10px;
  padding: 0 10px 0 8px;
  font-size: 12px;
  color: var(--text-soft);
  white-space: nowrap;
  flex-shrink: 0;
}
.eh {
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--text-faint);
}
.tc {
  display: grid;
  grid-template-columns: auto minmax(0, 1fr) auto;
  gap: 12px;
  align-items: baseline;
  padding: 10px 14px;
  margin-bottom: 8px;
  font-size: 12.5px;
  cursor: pointer;
  flex-shrink: 0;
}
.tcw {
  font-weight: 500;
  color: var(--text-name);
  white-space: nowrap;
}
.tcl {
  color: var(--text-subtle);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.tct {
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--text-faint);
  white-space: nowrap;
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
