<script setup lang="ts">
// The composer: a pane floating over the page, as the Files window's are, its head dragged to move
// it. From (an account), To, Cc and Bcc as chips, the subject and the text, written as in a mail app
// and kept as Markdown (MailEditor); the mail
// answered or forwarded under a fold (it goes below the text as a quote, lib/mail `composed`), the
// files picked and those a forward takes along. Send puts it in the outbox (it waits ten seconds at
// the page's foot); closing it, or another composer asked for in its place (a reply, a draft, a send
// taken back), asks first whether the draft is kept while it holds words that are nowhere else.
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";

import AgentMark from "../../components/AgentMark.vue";
import ContextMenu from "../../components/ContextMenu.vue";
import Icon from "../../components/Icon.vue";
import KitSelect, { type KitOption } from "../../components/KitSelect.vue";
import Spinner from "../../components/Spinner.vue";
import { agentKey } from "../../lib/format";
import { t } from "../../lib/i18n";
import {
  LINES,
  closeComposer,
  composer,
  dropFiles,
  fileSize,
  keepDraft,
  longWhen,
  mailView,
  parseAddrs,
  problemText,
  replaced,
  replacing,
  sendMail,
  takeLine,
  unkept,
  validAddr,
  type Composer,
  type Line,
} from "../../lib/mail";
import { lift, liftAttr } from "../../lib/hud/lift";
import { composing, isMac } from "../../lib/platform";
import { api, snapshot } from "../../lib/store";
import type { MailAddr, MailContact } from "../../lib/types";
import MailAsk, { type AskButton } from "./MailAsk.vue";
import MailEditor from "./MailEditor.vue";

// Keyed by the composer's own key: this one is the composer it was made for.
const box = composer.value as Composer;
const draft = box.draft;
// What is typed into an address line lives on the composer, so a quit can save it (lib/mail).
const typed = box.typed;

const LABELS: Record<Line, "mail.compose.to" | "mail.compose.cc" | "mail.compose.bcc"> = { to: "mail.compose.to", cc: "mail.compose.cc", bcc: "mail.compose.bcc" };

const shown = ref<Record<Line, boolean>>({ to: true, cc: draft.cc.length > 0, bcc: draft.bcc.length > 0 });
const inputs: Partial<Record<Line, HTMLInputElement | null>> = {};
const text = ref<InstanceType<typeof MailEditor> | null>(null);
const root = ref<HTMLElement | null>(null);

const accounts = computed<KitOption[]>(() =>
  (mailView.value?.accounts ?? [])
    .filter((account) => account.on || account.id === draft.account)
    .map((account) => ({ value: account.id, label: account.name, detail: account.address })),
);

/** An account's name beside an offered address, only while more than one account is on. */
function hitNote(hit: MailContact): string {
  const on = (mailView.value?.accounts ?? []).filter((account) => account.on);
  const account = on.length > 1 ? on.find((each) => each.id === hit.account) : undefined;
  return account ? t("mail.compose.hitCountIn", { count: hit.count, name: account.name }) : t("mail.compose.hitCount", { count: hit.count });
}

const sending = ref(false);
const saving = ref(false);
// A send that timed out may have gone all the same: it says where to look before sending again.
const problem = ref(box.problem === "timeout" ? t("mail.outbox.maybeSent") : box.problem ? problemText(box.problem) : "");
const quoteOpen = ref(false);
const small = ref(false);

const title = computed(() => draft.subject.trim() || t(draft.reply ? "mail.compose.reply" : draft.forward ? "mail.compose.forward" : "mail.compose.new"));
const projectName = computed(() => (box.agent ? (snapshot.value?.projects.find((project) => project.path === box.agent?.project)?.name ?? "") : ""));

/* ---------- addresses ---------- */

// The lines whose typed text isn't an address: shown on the line until it is typed again.
const bad = ref<Record<Line, boolean>>({ to: false, cc: false, bcc: false });

/** What was typed into a line, as chips: the addresses that are whole go, the rest stays typed. */
function take(line: Line): boolean {
  const whole = takeLine(box, line);
  bad.value[line] = !whole;
  return whole;
}

function lineKey(line: Line, event: KeyboardEvent): void {
  if (composing(event)) return;
  // The addresses offered under the line: ↑/↓ walk them, ↵ or Tab takes one, Esc lets them go.
  if (hits.value.length && hitsLine.value === line) {
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      hitAt.value = hitOn.value < 0 ? 0 : Math.max(0, Math.min(hits.value.length - 1, hitAt.value + (event.key === "ArrowDown" ? 1 : -1)));
      walked.value = true;
      return;
    }
    if (event.key === "Enter" || (event.key === "Tab" && !event.shiftKey)) {
      const hit = hits.value[hitOn.value];
      if (hit) {
        event.preventDefault();
        takeHit(line, hit);
        return;
      }
      // Nothing picked: what was typed is the address, taken below.
      hits.value = [];
    }
    if (event.key === "Escape") {
      event.preventDefault();
      hits.value = [];
      return;
    }
  }
  if (event.key === "Enter" || event.key === "," || event.key === ";" || (event.key === "Tab" && !event.shiftKey && typed[line].trim())) {
    if (event.key === "Tab" && !typed[line].trim()) return;
    if (!typed[line].trim() && event.key === "Enter") return;
    event.preventDefault();
    take(line);
  } else if (event.key === "Backspace" && !typed[line] && draft[line].length) {
    event.preventDefault();
    draft[line].pop();
  }
}

/* ---------- the addresses offered as one is typed ---------- */

/** The people of the mail held whose name or address holds what is typed (the core's memory). */
const hits = ref<MailContact[]>([]);
const hitsLine = ref<Line | null>(null);
const hitAt = ref(0);
/** The user walked to a row themselves (an arrow, the pointer). */
const walked = ref(false);
/** The row Enter takes; none (-1) while what is typed is a whole address of its own, which an
 * offered one that only holds it (`ali@firma.com` in `kali@firma.com`) never replaces unasked. */
const hitOn = computed(() => {
  const line = hitsLine.value;
  if (!line || walked.value) return hitAt.value;
  const written = parseAddrs(typed[line]);
  if (written.length !== 1 || !validAddr(written[0])) return hitAt.value;
  return hits.value.findIndex((hit) => hit.address.toLowerCase() === written[0].address.toLowerCase());
});
const hitsAt = ref<{ left: number; top: number; width: number } | null>(null);
const hitsPop = ref<HTMLElement | null>(null);
let hitsTimer: number | undefined;
let hitsAsk = 0;

function lookUp(line: Line): void {
  window.clearTimeout(hitsTimer);
  walked.value = false;
  // Each keystroke makes the answers asked for before it stale, those it clears too.
  const mine = ++hitsAsk;
  const typedNow = typed[line].trim();
  if (typedNow.length < 2 || typedNow.includes(",") || typedNow.includes(";")) {
    hits.value = [];
    return;
  }
  // Until the new answer comes, those shown still fit what is typed now, so a Tab takes none
  // that no longer does.
  const lower = typedNow.toLowerCase();
  hits.value = hitsLine.value === line ? hits.value.filter((hit) => `${hit.name} ${hit.address}`.toLowerCase().includes(lower)) : [];
  hitAt.value = Math.min(hitAt.value, Math.max(0, hits.value.length - 1));
  hitsTimer = window.setTimeout(async () => {
    const got = await api.mailContacts(typedNow).catch(() => []);
    // Shown only for what the field still holds, while it has the keyboard.
    if (mine !== hitsAsk || typed[line].trim() !== typedNow || document.activeElement !== inputs[line]) return;
    const have = new Set(LINES.flatMap((each) => draft[each].map((addr) => addr.address.toLowerCase())));
    hits.value = got.filter((hit) => !have.has(hit.address.toLowerCase()));
    hitsLine.value = line;
    hitAt.value = 0;
    const field = inputs[line]?.closest(".cfld") as HTMLElement | null;
    const box = field?.getBoundingClientRect();
    hitsAt.value = box ? { left: box.left, top: box.bottom + 4, width: box.width } : null;
  }, 120);
}

function takeHit(line: Line, hit: MailContact): void {
  if (!draft[line].some((addr) => addr.address.toLowerCase() === hit.address.toLowerCase())) draft[line].push({ name: hit.name, address: hit.address });
  typed[line] = "";
  bad.value[line] = false;
  hits.value = [];
  inputs[line]?.focus();
}

/** A name with what was typed in it marked: before, the match, after. */
function marked(text: string): [string, string, string] {
  const typedNow = (hitsLine.value ? typed[hitsLine.value] : "").trim().toLowerCase();
  const at = typedNow ? text.toLowerCase().indexOf(typedNow) : -1;
  if (at < 0) return [text, "", ""];
  return [text.slice(0, at), text.slice(at, at + typedNow.length), text.slice(at + typedNow.length)];
}

watch(hitsPop, (el) => {
  if (el) requestAnimationFrame(() => lift(el));
});

function drop(line: Line, at: number): void {
  draft[line].splice(at, 1);
  inputs[line]?.focus();
}

function showLine(line: Line): void {
  shown.value[line] = true;
  void nextTick(() => inputs[line]?.focus());
}

function chip(addr: MailAddr): string {
  return addr.name || addr.address;
}

/* ---------- attachments ---------- */

const picking = ref(false);

async function attach(): Promise<void> {
  if (picking.value) return;
  picking.value = true;
  problem.value = "";
  try {
    const picked = await api.mailAttachPick();
    draft.attachments.push(...picked.taken.filter((file) => !draft.attachments.some((each) => each.token === file.token)));
    if (picked.left.length) problem.value = t("mail.compose.filesLeft", { names: picked.left.join(", ") });
  } catch (reason) {
    problem.value = problemText(reason);
  } finally {
    picking.value = false;
  }
}

function detach(at: number): void {
  const [file] = draft.attachments.splice(at, 1);
  if (file) dropFiles([file.token], box);
}

/* ---------- send, save, close ---------- */

const addressed = computed(() => draft.to.length + draft.cc.length + draft.bcc.length > 0 || LINES.some((line) => typed[line].trim()));

/** "Gönder", or with `archive` "Gönder ve arşivle" (a reply's): once it went, the conversation it
 * answers is archived. */
async function send(archive = false): Promise<void> {
  if (sending.value || saving.value) return;
  hits.value = [];
  problem.value = "";
  // Every line taken, so each bad one shows.
  const whole = LINES.map((line) => take(line)).every(Boolean);
  if (!whole) {
    problem.value = t("mail.compose.badAddress");
    return;
  }
  if (!draft.to.length && !draft.cc.length && !draft.bcc.length) {
    problem.value = t("mail.compose.noOne");
    return;
  }
  if (!draft.account) {
    problem.value = t("mail.compose.noAccount");
    return;
  }
  sending.value = true;
  try {
    await sendMail(box, archive && !!draft.reply);
  } catch (reason) {
    problem.value = problemText(reason);
    sending.value = false;
  }
}

/** Saved as a draft: true once every word of it is kept (lib/mail `keepDraft`). An address line
 * holding what isn't an address keeps it typed and says so on its line; the composer stays open. */
async function saveDraft(): Promise<boolean> {
  if (saving.value || sending.value) return false;
  saving.value = true;
  problem.value = "";
  try {
    if (await keepDraft(box)) return true;
    for (const line of LINES) bad.value[line] = typed[line].trim() !== "";
    if (LINES.some((line) => bad.value[line])) problem.value = t("mail.compose.badAddress");
    return false;
  } catch (reason) {
    problem.value = problemText(reason);
    return false;
  } finally {
    saving.value = false;
  }
}

async function saveAndClose(): Promise<void> {
  if (await saveDraft()) leave();
}

function leave(): void {
  closeComposer(box.key);
  letFilesGo();
}

/** This composer goes for good, its words on the server or thrown away: so do its files here. */
function letFilesGo(): void {
  dropFiles(
    draft.attachments.map((file) => file.token),
    box,
  );
}

/** The question up: this composer closed, or another one asked for in its place. */
const asking = ref<"close" | "replace" | null>(null);
const ASK: AskButton[] = [
  { id: "discard", label: t("mail.compose.discard"), tone: "danger" },
  { id: "cancel", label: t("common.cancel") },
  { id: "save", label: t("mail.compose.saveDraft"), tone: "primary" },
];

/** Closed: at once when nothing of it would be lost (nothing written, or saved as it is). */
function close(): void {
  if (sending.value) return;
  if (unkept(box)) asking.value = "close";
  else leave();
}

async function discard(): Promise<void> {
  try {
    await api.mailDraftDiscard(draft);
  } catch {
    // The draft on the server stays; the composer goes all the same.
  }
}

/** Save draft, Delete or Cancel; for another composer asked for, Cancel keeps this one and lets that
 * one go (set aside at the page's foot when it holds words of its own). */
async function answered(id: string): Promise<void> {
  const why = asking.value;
  asking.value = null;
  if (why === "replace") {
    if (id === "cancel") return replaced(false);
    if (id === "save" && !(await saveDraft())) return replaced(false);
    if (id === "discard") await discard();
    replaced(true);
    letFilesGo();
    return;
  }
  if (id === "save") await saveAndClose();
  else if (id === "discard") {
    await discard();
    leave();
  }
}

// Another composer asked for in this one's place: nothing to lose comes in at once (lib/mail), else
// this one asks first, the question already up taking that turn.
watch(
  () => !!replacing.value && !sending.value,
  (ask) => {
    if (ask) asking.value = "replace";
  },
  { immediate: true },
);

function dropAgent(): void {
  draft.markdown = "";
  box.agent = null;
  void nextTick(() => text.value?.focus());
}

function keys(event: KeyboardEvent): void {
  if (event.defaultPrevented || composing(event)) return;
  if (event.key === "Enter" && (isMac ? event.metaKey : event.ctrlKey)) {
    event.preventDefault();
    void send(event.shiftKey);
  } else if (event.key === "Escape" && !asking.value) {
    event.preventDefault();
    close();
  }
}

/* ---------- where it floats ---------- */

/** The send button's other way: "Gönder ve arşivle", for a reply. */
const sendMenu = ref<InstanceType<typeof ContextMenu> | null>(null);
function openSendMenu(event: MouseEvent): void {
  const group = (event.currentTarget as HTMLElement).closest(".sendg") as HTMLElement | null;
  const box = (group ?? (event.currentTarget as HTMLElement)).getBoundingClientRect();
  sendMenu.value?.show({ clientX: box.left, clientY: box.top - 6 }, [
    { kind: "item", key: "send", label: t("mail.compose.send"), icon: "send", keys: isMac ? "⌘↵" : "Ctrl+↵", run: () => void send() },
    { kind: "item", key: "archive", label: t("mail.compose.sendArchive"), icon: "archive", keys: isMac ? "⇧⌘↵" : "Ctrl+Shift+↵", run: () => void send(true) },
  ], true);
}

const place = ref({ right: 70, bottom: 84 });
let drag: { x: number; y: number; right: number; bottom: number } | null = null;

function grab(event: PointerEvent): void {
  if (event.button !== 0 || (event.target as HTMLElement).closest("button")) return;
  drag = { x: event.clientX, y: event.clientY, ...place.value };
  (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
}

function pull(event: PointerEvent): void {
  if (!drag) return;
  const width = root.value?.offsetWidth ?? 620;
  const height = root.value?.offsetHeight ?? 400;
  const right = Math.min(Math.max(drag.right - (event.clientX - drag.x), 8), window.innerWidth - width - 8);
  const bottom = Math.min(Math.max(drag.bottom - (event.clientY - drag.y), 8), window.innerHeight - Math.min(height, 40) - 8);
  place.value = { right, bottom };
}

function letGo(): void {
  drag = null;
}

onMounted(() => {
  if (!draft.to.length && !draft.reply) inputs.to?.focus();
  else text.value?.focus();
});

onBeforeUnmount(() => {
  drag = null;
});
</script>

<template>
  <Teleport to="body">
    <section
      ref="root"
      :class="['mail-compose', { small }]"
      data-hroot="window"
      data-h="pane"
      data-cut="10 10 10 10"
      data-z="30"
      data-float="1"
      role="dialog"
      :aria-label="title"
      :style="{ right: `${place.right}px`, bottom: `${place.bottom}px` }"
      @keydown="keys"
    >
      <header class="cbar" @pointerdown="grab" @pointermove="pull" @pointerup="letGo" @pointercancel="letGo">
        <Icon name="mail" :size="14" />
        <span class="ct">{{ title }}</span>
        <span class="grow"></span>
        <button
          type="button"
          class="ib"
          data-h="btn"
          data-quiet
          :title="t(small ? 'common.expand' : 'mail.compose.minimize')"
          :aria-label="t(small ? 'common.expand' : 'mail.compose.minimize')"
          @click="small = !small"
        >
          <Icon :name="small ? 'maximize' : 'minus'" :size="14" />
        </button>
        <button type="button" class="ib" data-h="btn" data-quiet :title="t('common.close')" :aria-label="t('common.close')" :disabled="sending" @click="close">
          <Icon name="close" :size="13" />
        </button>
      </header>

      <div v-show="!small" class="cform">
        <div class="cl">
          <span class="ck">{{ t("mail.compose.from") }}</span>
          <KitSelect
            class="cfrom"
            :options="accounts"
            :value="draft.account || null"
            :label="t('mail.compose.from')"
            :placeholder="t('mail.compose.pickAccount')"
            @pick="draft.account = $event"
          />
        </div>
        <template v-for="line in LINES" :key="line">
          <div v-if="shown[line]" class="cl">
            <span class="ck">{{ t(LABELS[line]) }}</span>
            <span class="cfld chips" data-h="field" @click.self="inputs[line]?.focus()">
              <span v-for="(addr, at) in draft[line]" :key="addr.address" class="tok" data-h="card" data-cut="3" :title="addr.address">
                <span class="tn">{{ chip(addr) }}</span>
                <button type="button" class="tx" data-h="btn" data-quiet :aria-label="t('mail.compose.removeAddr', { name: chip(addr) })" @click="drop(line, at)">
                  <Icon name="close" :size="9" />
                </button>
              </span>
              <input
                :ref="(el) => (inputs[line] = el as HTMLInputElement | null)"
                v-model="typed[line]"
                type="text"
                spellcheck="false"
                autocomplete="off"
                :aria-label="t(LABELS[line])"
                :aria-invalid="bad[line] || undefined"
                @keydown="lineKey(line, $event)"
                @input="
                  bad[line] = false;
                  lookUp(line);
                "
                @blur="
                  hits = [];
                  take(line);
                "
              />
            </span>
            <template v-if="line === 'to'">
              <button v-if="!shown.cc" type="button" class="sb" data-h="btn" data-cut="3" @click="showLine('cc')">{{ t("mail.compose.cc") }}</button>
              <button v-if="!shown.bcc" type="button" class="sb" data-h="btn" data-cut="3" @click="showLine('bcc')">{{ t("mail.compose.bcc") }}</button>
            </template>
          </div>
        </template>
        <div class="cl">
          <span class="ck">{{ t("mail.compose.subject") }}</span>
          <span class="cfld" data-h="field"><input v-model="draft.subject" type="text" spellcheck="false" :aria-label="t('mail.compose.subject')" /></span>
        </div>

        <div v-if="box.agent" class="dstrip" data-h="row" data-state="review" :data-agent="box.agent.agent" data-tick="2" :data-tone="box.agent.agent">
          <AgentMark :agent="box.agent.agent" :size="12" />
          <span>{{ t(agentKey("mail.agent.drafted", box.agent.agent)) }}</span>
          <span v-if="projectName" class="dh">{{ projectName }}</span>
          <span class="grow"></span>
          <button type="button" class="sb" data-h="btn" data-cut="3" @click="dropAgent">{{ t("mail.compose.clear") }}</button>
        </div>

        <MailEditor ref="text" v-model="draft.markdown" :placeholder="t('mail.compose.placeholder')" :label="t('mail.compose.body')" />

        <template v-if="box.quote">
          <button type="button" class="qfold" data-h="btn" data-cut="3" :aria-expanded="quoteOpen" @click="quoteOpen = !quoteOpen">
            <Icon :name="quoteOpen ? 'chevron-down' : 'chevron'" :size="10" />
            <span>{{ t(draft.forward ? "mail.compose.forwarded" : "mail.compose.quoted", { name: box.quote.from, when: longWhen(box.quote.date, Date.now()) }) }}</span>
          </button>
          <div v-if="quoteOpen" class="quote">
            <i class="qbar" data-h="rule" aria-hidden="true"></i>
            <pre class="qtext">{{ box.quote.text }}</pre>
          </div>
        </template>

        <div v-if="box.carried?.length || draft.attachments.length" class="files">
          <span v-for="file in box.carried ?? []" :key="`c${file.index}`" class="file" data-h="row">
            <Icon name="paperclip" :size="12" /><span class="fn">{{ file.name }}</span
            ><span class="fs">{{ fileSize(file.size) }}</span>
          </span>
          <span v-for="(file, at) in draft.attachments" :key="file.token" class="file" data-h="row">
            <Icon name="paperclip" :size="12" /><span class="fn">{{ file.name }}</span
            ><span class="fs">{{ fileSize(file.size) }}</span>
            <button type="button" class="tx" data-h="btn" data-quiet :aria-label="t('mail.compose.removeFile', { name: file.name })" @click="detach(at)">
              <Icon name="close" :size="9" />
            </button>
          </span>
        </div>

        <p v-if="problem" class="problem" role="alert">{{ problem }}</p>

        <div class="cfoot">
          <button type="button" class="ib" data-h="btn" data-quiet :title="t('mail.compose.attach')" :aria-label="t('mail.compose.attach')" :disabled="picking" @click="attach">
            <Spinner v-if="picking" :size="12" /><Icon v-else name="paperclip" :size="14" />
          </button>
          <span class="grow"></span>
          <span class="kh">{{ isMac ? "⌘" : "Ctrl" }} ↵</span>
          <button type="button" class="ab" data-h="btn" data-cut="4" :disabled="saving || sending" :aria-busy="saving" @click="saveAndClose">
            <span :class="{ hidden: saving }">{{ t("mail.compose.keepDraft") }}</span><Spinner v-if="saving" class="over" :size="12" />
          </button>
          <!-- A reply's send has a second way beside it: sent and its conversation archived. -->
          <span v-if="draft.reply" class="sendg">
            <button type="button" class="ab" data-h="btn" data-primary data-cut="4 0 0 4" :disabled="sending || saving || !addressed" :aria-busy="sending" @click="send()">
              <span :class="['lab', { hidden: sending }]"
                ><Icon name="send" :size="13" /><span>{{ t("mail.compose.send") }}</span></span
              >
              <Spinner v-if="sending" class="over" :size="12" />
            </button>
            <button
              type="button"
              class="ab sendc"
              data-h="btn"
              data-primary
              data-cut="0 4 4 0"
              aria-haspopup="menu"
              :disabled="sending || saving || !addressed"
              :title="t('mail.compose.sendWays')"
              :aria-label="t('mail.compose.sendWays')"
              @click="openSendMenu"
            >
              <Icon name="chevron-down" :size="11" />
            </button>
          </span>
          <button v-else type="button" class="ab" data-h="btn" data-primary data-cut="4" :disabled="sending || saving || !addressed" :aria-busy="sending" @click="send()">
            <span :class="['lab', { hidden: sending }]"
              ><Icon name="send" :size="13" /><span>{{ t("mail.compose.send") }}</span></span
            >
            <Spinner v-if="sending" class="over" :size="12" />
          </button>
        </div>
      </div>
    </section>
    <MailAsk v-if="asking" :title="t('mail.compose.askTitle')" :buttons="ASK" safe="cancel" @answer="answered" />
    <!-- The addresses offered under the line typed in: lifted over the composer, so nothing in it
         moves. A press on one keeps the keyboard in the line. -->
    <div
      v-if="hits.length && hitsAt"
      ref="hitsPop"
      class="hits"
      :popover="liftAttr"
      data-hroot="menu"
      data-h="pane"
      data-cut="5 5 5 5"
      :style="{ left: `${hitsAt.left}px`, top: `${hitsAt.top}px`, width: `${hitsAt.width}px` }"
    >
      <div data-h="list" class="hl" role="listbox" :aria-label="t('mail.compose.hits')">
        <div
          v-for="(hit, at) in hits"
          :key="hit.address"
          class="hr"
          role="option"
          data-h="row"
          :aria-selected="at === hitOn"
          :data-on="at === hitOn ? '1' : undefined"
          @pointerdown.prevent="hitsLine && takeHit(hitsLine, hit)"
          @pointermove="((hitAt = at), (walked = true))"
        >
          <span class="hn"
            ><template v-for="(piece, i) in marked(hit.name || hit.address)" :key="i"
              ><b v-if="i === 1">{{ piece }}</b><template v-else>{{ piece }}</template></template
            ></span
          >
          <span v-if="hit.name" class="ha">{{ hit.address }}</span>
          <span class="grow"></span>
          <span class="hc">{{ hitNote(hit) }}</span>
        </div>
      </div>
    </div>
    <ContextMenu ref="sendMenu" />
  </Teleport>
</template>

<style scoped src="./reset.css"></style>
<style scoped>
.mail-compose {
  position: fixed;
  width: 620px;
  max-width: calc(100vw - 32px);
  max-height: calc(100vh - 32px);
  display: flex;
  flex-direction: column;
  color: var(--text);
  -webkit-user-select: none;
  user-select: none;
}
.cbar {
  height: 40px;
  flex-shrink: 0;
  display: flex;
  align-items: center;
  gap: 9px;
  padding: 0 8px 0 16px;
  color: var(--text-muted);
  cursor: grab;
}
.cbar:active {
  cursor: grabbing;
}
.ct {
  min-width: 0;
  font-size: 13px;
  font-weight: 600;
  color: var(--text-strong);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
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
  cursor: pointer;
}
.cform {
  min-height: 0;
  overflow: auto;
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 6px 16px 14px;
}
.cl {
  display: flex;
  align-items: center;
  gap: 10px;
}
.ck {
  width: 52px;
  flex-shrink: 0;
  font-family: var(--font-mono);
  font-size: 10.5px;
  letter-spacing: 0.08em;
  text-transform: uppercase;
  color: var(--text-faint);
}
.cfrom {
  width: 260px;
}
.cfld {
  flex: 1;
  min-width: 0;
  display: flex;
  align-items: center;
  gap: 6px;
  min-height: 30px;
  padding: 0 8px;
}
.cfld.chips {
  flex-wrap: wrap;
  padding: 3px 8px;
  cursor: text;
}
.cfld input {
  flex: 1;
  min-width: 120px;
  height: 24px;
  border: 0;
  outline: 0;
  background: transparent;
  color: var(--text);
  font: inherit;
  font-size: 13px;
  -webkit-user-select: text;
  user-select: text;
}
/* What was typed and isn't an address: its words in the bad tone, the line's own problem. */
.cfld input[aria-invalid="true"] {
  color: var(--bad-text);
}
.tok {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  height: 22px;
  max-width: 100%;
  padding: 0 2px 0 8px;
  font-size: 12px;
  color: var(--text-soft);
}
.tn {
  min-width: 0;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.tx {
  width: 18px;
  height: 18px;
  flex-shrink: 0;
  display: grid;
  place-items: center;
  padding: 0;
  color: var(--text-faint);
  cursor: pointer;
}
.sb {
  flex-shrink: 0;
  height: 22px;
  padding: 0 8px;
  font-size: 12px;
  cursor: pointer;
}
.dstrip {
  display: flex;
  align-items: center;
  gap: 8px;
  min-height: 30px;
  padding: 3px 4px 3px 14px;
  font-size: 12px;
  color: var(--claude-soft);
}
.dstrip[data-tone="codex"] {
  color: var(--codex-text);
}
.dstrip[data-tone="antigravity"] {
  color: var(--antigravity-text);
}
.dh {
  color: var(--text-subtle);
  font-family: var(--font-mono);
  font-size: 11.5px;
}
.qfold {
  align-self: flex-start;
  display: inline-flex;
  align-items: center;
  gap: 8px;
  height: 24px;
  padding: 0 10px 0 8px;
  font-size: 12px;
  color: var(--text-soft);
  white-space: nowrap;
  cursor: pointer;
}
.quote {
  display: flex;
  gap: 12px;
  max-height: 160px;
}
.qbar {
  width: 1px;
  height: auto;
  flex-shrink: 0;
  align-self: stretch;
}
.qtext {
  flex: 1;
  min-width: 0;
  margin: 0;
  overflow: auto;
  padding: 2px 0;
  font: inherit;
  font-size: 12.5px;
  line-height: 1.55;
  color: var(--text-subtle);
  white-space: pre-wrap;
  overflow-wrap: anywhere;
  -webkit-user-select: text;
  user-select: text;
}
.files {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}
.file {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 26px;
  max-width: 100%;
  padding: 0 4px 0 9px;
  font-size: 12px;
  color: var(--text-muted);
}
.fn {
  min-width: 0;
  font-family: var(--font-mono);
  color: var(--text-strong);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.fs {
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--text-faint);
  padding-right: 5px;
}
.problem {
  margin: 0;
  font-size: 12px;
  line-height: 1.5;
  color: var(--bad-text);
}
.cfoot {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-top: 4px;
}
.kh {
  color: var(--text-faint);
  font-size: 11px;
  font-family: var(--font-mono);
  white-space: nowrap;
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
  cursor: pointer;
}
.ab[data-primary] {
  color: var(--text-strong);
}
.ab:disabled,
.ib:disabled {
  cursor: default;
}
.lab {
  display: inline-flex;
  align-items: center;
  gap: 6px;
}
.hidden {
  visibility: hidden;
}
.over {
  position: absolute;
  inset: 0;
  margin: auto;
}
.sendg {
  display: inline-flex;
  gap: 1px;
}
.sendc {
  padding-left: 8px;
  padding-right: 8px;
}
.hits {
  position: fixed;
  margin: 0;
  inset: auto;
  border: 0;
  background: transparent;
  color: inherit;
  overflow: visible;
  padding: 4px;
}
.hl {
  display: flex;
  flex-direction: column;
}
.hr {
  display: flex;
  align-items: center;
  gap: 10px;
  min-width: 0;
  padding: 7px 10px;
  font-size: 12.5px;
  cursor: pointer;
}
.hn {
  color: var(--text);
  white-space: nowrap;
}
.hn b {
  font-weight: 700;
  text-decoration: underline;
  text-underline-offset: 3px;
}
.ha {
  min-width: 0;
  color: var(--text-muted);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.hc {
  flex-shrink: 0;
  color: var(--text-muted);
  font-size: 11px;
  white-space: nowrap;
}
</style>
