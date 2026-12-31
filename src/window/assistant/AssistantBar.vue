<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, ref, watch } from "vue";

import { composing } from "../../lib/platform";
import Collapse from "../../components/Collapse.vue";
import Icon from "../../components/Icon.vue";
import Markdown from "../../components/Markdown.vue";
import Spinner from "../../components/Spinner.vue";
import { accountByIdOf, accountName } from "../../lib/accounts";
import { agentName } from "../../lib/agents";
import { assistantSettings, assistantView, closeDelta, delta, deltaOn, type DeltaMood } from "../../lib/assistant";
import type { Shot } from "../../lib/cardImages";
import { refusedAnswer } from "../../lib/chat/ui";
import type { Attachment } from "../../lib/chat/composer";
import { cardsOf, chatModel, forgetChat, keepHearing, loadChat, type ChatEntry, type ToolEntry } from "../../lib/chat/store";
import { cancelTake, DELTA_TAKE, voiceUsable } from "../../lib/chat/voice";
import { useVoiceInput, type VoiceAction } from "../../lib/chat/voiceInput";
import type { ChatAnswer, ChatPending } from "../../lib/chat/wire";
import { deltaFiles, sendToDelta } from "../../lib/deltaAsk";
import { DELTA_FILES_MAX, takeFile, textLength, tooMany } from "../../lib/deltaAttach";
import { foldAnswer, type Folded } from "../../lib/deltaFold";
import { pastStamp } from "../../lib/deltaPast";
import { useRecall } from "../../lib/deltaRecall";
import { useSuggestions } from "../../lib/deltaSuggestions";
import { toolWords } from "../../lib/deltaTools";
import { agentKey, uptime } from "../../lib/format";
import { t, type Key } from "../../lib/i18n";
import { look } from "../../lib/night/live";
import { assistantModelOf } from "../../lib/agentParts";
import { modelLabel } from "../../lib/start";
import { api, snapshot } from "../../lib/store";
import { resolvedTheme } from "../../lib/theme";
import type { Agent, AssistantPast, CardEdit, WatchView } from "../../lib/types";
import { agentOf, isAgent } from "../../lib/types";
import ImageLightbox from "../board/ImageLightbox.vue";
import ChatCard from "../chat/ChatCard.vue";
import ChatIcon from "../chat/ChatIcon.vue";
import SendRing from "../chat/SendRing.vue";
import VoiceModelCard from "../chat/VoiceModelCard.vue";
import VoiceTakeRow from "../chat/VoiceTakeRow.vue";
import DeltaMark from "./DeltaMark.vue";
import PastList from "./PastList.vue";
import ProposeCard from "./ProposeCard.vue";
import WaitingCard from "./WaitingCard.vue";
import { waitingRows } from "./waiting";

/**
 * Delta's bar (core/assistant.rs; the user's picks of 13 Dec: Y1, a bar at the foot of the
 * Overview, its talk rising over it): a field that writes to Delta, what it said and did over it,
 * and its card. On the Overview it stands while Delta is on, and leaves while a lane is looked at
 * (its actions are open there; the user's word, 13 Dec); on another page it shows only once ⌘J
 * called it, until Esc or a click elsewhere lets it go. Every surface is the kit's, its corners cut
 * alike on both sides since it stands in the middle (the user's word, 13 Dec), its sheets' tops
 * level. What is typed lives in this page's memory alone; its conversation is its chat's.
 */
const props = defineProps<{ overview: boolean }>();
const emit = defineEmits<{ settings: [part: "assistant" | "projects" | "agents"] }>();

const settings = assistantSettings;
const view = assistantView;
const agent = computed<Agent>(() => agentOf(settings.value.agent));
/** A newer Pitwall's word for Delta's agent, which this version doesn't know: Delta waits for one
 * to be picked in its settings. */
const foreign = computed<string | null>(() => (isAgent(settings.value.agent) ? null : settings.value.agent));

/** The chat's id: the snapshot's, or the one a send just opened before the snapshot told it. */
const opened = ref<number | null>(null);
const tab = computed(() => view.value.tab ?? opened.value);
const model = computed(() => (tab.value === null ? null : chatModel(tab.value)));

watch(
  tab,
  (id, was) => {
    keepHearing(id);
    if (was !== undefined && was !== null && was !== id) forgetChat(was);
    if (id !== null) void loadChat(id);
  },
  { immediate: true },
);
watch(
  () => view.value.tab,
  (id) => {
    if (id !== null) opened.value = null;
  },
);

/** Whether the bar shows: Delta on, and on the Overview while no lane is looked at, elsewhere
 * while ⌘J called it. */
const shown = computed(() => deltaOn.value && (props.overview ? !look.focus : delta.away));

watch(
  () => props.overview,
  (here) => {
    if (here) delta.away = false;
  },
);

/** Too narrow for the bar to stand between the Overview's columns (its 340px at least and their 600):
 * it lies over them then. The page's own width, the sidebar out of it. */
const narrow = ref(false);

/** On the Overview with the dark road alone behind it, the whole is one root as the page is. */
const bare = computed(() => props.overview && !narrow.value && resolvedTheme.value === "dark");

/** Elsewhere each box is a root of the kit's own, over the page (20) and under the terminal panel
 * (40): opaque, and the page's words masked under it, so none of them shows through. So it is over
 * the Overview's columns in a narrow window, and over the light theme's road, where a bare field
 * and its words were lost. */
const over = computed(() => (bare.value ? {} : { "data-hroot": "window", "data-z": "30" }));

/* ---------- the field ---------- */

const typed = ref("");
const field = ref<HTMLInputElement | null>(null);
const focused = ref(false);
const sending = ref(false);
const failed = ref<string | null>(null);

watch(
  () => delta.ask,
  async () => {
    warm();
    if (!shown.value) await nextTick();
    delta.open = true;
    await nextTick();
    const el = field.value;
    el?.focus();
    // The caret after what is there: a project's name a menu put in, a question begun.
    el?.setSelectionRange(el.value.length, el.value.length);
  },
);

// A project's menu "Ask Delta…": its name in the field, the question to follow (lib/assistant:
// `askDeltaAbout`, whose ⌘J-like call then takes the keyboard).
watch(
  () => delta.seeds,
  () => {
    typed.value = delta.seed;
    leaveRecall();
  },
);

/** The bar taken (its field, ⌘J): Delta's chat opened in the background while there is none, so
 * the first message finds it up; nothing is sent. The core opens one at most. */
let warming = false;
function warm(): void {
  if (warming || tab.value !== null || view.value.problem || !deltaOn.value) return;
  warming = true;
  api
    .assistantWarm()
    .then((id) => {
      if (id !== null && view.value.tab === null) opened.value = id;
    })
    .catch(() => {
      // The first message opens it, as before.
    })
    .finally(() => (warming = false));
}

const busy = computed(() => sending.value || model.value?.state === "running" || model.value?.state === "starting");
/** Send turns to Stop while Delta works and nothing is typed or attached, as the chat's does. */
const stopping = computed(() => busy.value && tab.value !== null && !typed.value.trim() && !attachments.value.length);
/** Something to send: words, or a file with none. */
const sendable = computed(() => !!typed.value.trim() || (attachments.value.length > 0 && !reading.value));

/** The field's hint: what Delta is at while its talk is folded away and it works (the user's word,
 * 13 Dec), the looking line's words; else what it may be asked. */
const placeholder = computed(() => {
  if (talkShown.value || (!busy.value && !unseen.value)) return t("assistant.bar.placeholder");
  if (!busy.value) return briefAt.value ? t("assistant.brief.ready", { at: briefAt.value }) : news.value ? t("assistant.watch.barRead", { what: news.value }) : t("assistant.bar.answered");
  const call = going.value;
  const working = t("assistant.bar.working");
  if (!call) return working;
  return call.words ? [call.words, call.target].filter(Boolean).join(" · ") : `${working} ${[call.name, call.target].filter(Boolean).join(" · ")}`;
});

/** An answer that came while the talk was folded away, not looked at yet: the field says so and the
 * mark's eye glows until the talk opens (the user's word, 13 Dec). */
const unseen = ref(false);
/** The field tells of Delta's work or its answer, in brighter words than a hint's. */
const told = computed(() => !talkShown.value && (busy.value || unseen.value));
/** An answer waiting to be seen lights the bar as the kit lights a row waiting on you: its edge in
 * Delta's agent's colour and a wave crossing it (the user's pick, 14 Dec). */
const waits = computed(() => unseen.value && !talkShown.value);

async function send(text: string): Promise<void> {
  const words = text.trim();
  const going = attachments.value;
  if ((!words && !going.length) || sending.value || reading.value) return;
  sending.value = true;
  failed.value = null;
  delta.open = true;
  pastOpen.value = false;
  sug.value = -1;
  try {
    const id = await sendToDelta(words, going);
    if (view.value.tab === null) opened.value = id;
    // What came while it went, words or files, stays for the next message.
    if (typed.value === text) {
      typed.value = "";
      leaveRecall();
    }
    attachments.value = attachments.value.filter((each) => !going.includes(each));
    resumed.value = null;
    suggestionsSent();
    void loadChat(id, true);
  } catch (error) {
    failed.value = typeof error === "string" ? error : error instanceof Error ? error.message : t("assistant.bar.failed");
  } finally {
    sending.value = false;
  }
}

async function stop(): Promise<void> {
  if (tab.value === null) return;
  try {
    await api.chatInterrupt(tab.value);
  } catch {
    // Its turn ended meanwhile.
  }
}

/** Send, or Stop while Delta works with nothing typed; either ends a voice message's wait. */
function onSendButton(): void {
  stopCountdown(false);
  if (stopping.value) void stop();
  else void send(typed.value);
}

function onFieldKey(event: KeyboardEvent): void {
  if (composing(event)) return;
  // A take in the field's place sends nothing (Esc, the voice's own, lets it go: lib/chat/voiceInput).
  if (myTake.value && event.key === "Enter") {
    event.preventDefault();
    return;
  }
  if (event.key === "Enter" && !event.shiftKey && !event.metaKey && !event.ctrlKey && !event.altKey) {
    event.preventDefault();
    const pick = sugShown.value && sug.value >= 0 ? suggestions.value[sug.value] : null;
    if (pick) pickSug(pick, true);
    else void send(typed.value);
  } else if ((event.key === "ArrowDown" || event.key === "ArrowUp") && sugShown.value) {
    event.preventDefault();
    const n = suggestions.value.length;
    sug.value = event.key === "ArrowDown" ? (sug.value + 1) % n : sug.value <= 0 ? n - 1 : sug.value - 1;
  } else if (!sugShown.value && !myTake.value && recallKey(event)) {
    // This conversation's questions again (lib/deltaRecall).
    event.preventDefault();
  } else if (event.key === "Escape") {
    event.preventDefault();
    event.stopPropagation();
    back();
  }
}

/** Esc, one step back: the suggestions, the past conversations, then the talk, then the bar off
 * the Overview. What is attached stays, as the chat's composer keeps it. */
function back(): void {
  if (sugShown.value && sug.value >= 0) {
    sug.value = -1;
    return;
  }
  if (pastShown.value) {
    pastOpen.value = false;
    return;
  }
  if (delta.open && talkShown.value) {
    delta.open = false;
    return;
  }
  field.value?.blur();
  if (!props.overview) closeDelta();
}

/* ---------- pictures, PDFs and text files with the message (lib/deltaAttach) ----------
   Pasted into the field or dropped on the bar or its talk: the field shows the first beside Delta's
   face, `+N` for the rest, × taking that one off. They are the page's memory until sent, and go
   inside the message, never written to disk. What isn't taken is told on the voice's line. */

const attachments = ref<Attachment[]>([]);
/** Files still being read: Send waits for them. */
const reading = ref(0);
/** The one the field shows. */
const firstAttachment = computed(() => attachments.value[0] ?? null);
/** The pictures among them, numbered as the lightbox and the card name them. */
const fieldShots = computed<Shot[]>(() =>
  attachments.value.flatMap((each) => (each.kind === "image" ? [{ key: each.key, src: `data:${each.mediaType};base64,${each.data}` }] : [])).map((each, i) => ({ n: i + 1, src: each.src })),
);

/** An attachment's name as the field shows it: a picture by its number, a file by its own. */
function attachmentName(each: Attachment): string {
  if (each.kind !== "image") return each.name ?? "";
  const n = attachments.value.filter((one) => one.kind === "image").indexOf(each) + 1;
  return t("board.image", { n });
}

/** The card's tooltip: every attachment's name, the first one's alone when it is alone. */
const attachmentsTitle = computed(() => attachments.value.map(attachmentName).join(", "));

/** Why a file wasn't taken, on the line over the bar until it goes by itself. */
const attachWord = ref<string | null>(null);
let attachWordTimer: ReturnType<typeof setTimeout> | undefined;
function sayAttach(text: string): void {
  attachWord.value = text;
  clearTimeout(attachWordTimer);
  attachWordTimer = setTimeout(() => (attachWord.value = null), 7000);
}
onBeforeUnmount(() => clearTimeout(attachWordTimer));

async function addFile(file: File): Promise<void> {
  reading.value++;
  try {
    const taken = await takeFile(file, () => ({
      agent: agent.value,
      text: typed.value.trim().length + textLength(attachments.value),
      files: attachments.value.length,
    }));
    if ("refused" in taken) sayAttach(taken.refused);
    // Read beside others, which may have taken the last places meanwhile.
    else if (attachments.value.length >= DELTA_FILES_MAX) sayAttach(tooMany(file.name || "file").refused);
    else attachments.value = [...attachments.value, taken.attachment];
  } finally {
    reading.value--;
  }
}

function addFiles(files: File[]): void {
  attachWord.value = null;
  for (const file of files) void addFile(file);
}

function dropAttachment(key: string): void {
  attachments.value = attachments.value.filter((each) => each.key !== key);
  field.value?.focus();
}

/** Files pasted into the field come with the message; words paste as words. */
function onPaste(event: ClipboardEvent): void {
  const files = Array.from(event.clipboardData?.files ?? []);
  if (!files.length) return;
  event.preventDefault();
  addFiles(files);
}

/* A drag of files over the bar or its talk puts the drop sheet in the talk's place and lights the
   field. The place it may land is the bar and its talk as they stood when it came, so the sheet,
   lower than the talk, doesn't send it away; it ends as it lands or leaves that place. A folder is
   no file of Delta's (the window adds it as a project, lib.rs) and is told so. */
const dragging = ref(false);
let dropZone: DOMRect | null = null;
let dragQuiet: ReturnType<typeof setTimeout> | undefined;

const carriesFiles = (event: DragEvent): boolean => !!event.dataTransfer?.types.includes("Files");

function inZone(event: DragEvent): boolean {
  const here = root.value?.getBoundingClientRect();
  const within = (r: DOMRect | null | undefined) => !!r && event.clientX >= r.left && event.clientX <= r.right && event.clientY >= r.top && event.clientY <= r.bottom;
  return within(here) || within(dropZone);
}

function onDragEnter(event: DragEvent): void {
  if (!carriesFiles(event) || view.value.problem) return;
  event.preventDefault();
  if (dragging.value) return;
  dropZone = root.value?.getBoundingClientRect() ?? null;
  dragging.value = true;
  window.addEventListener("dragover", onWindowDrag, true);
  window.addEventListener("drop", onWindowDrop, true);
  window.addEventListener("dragleave", onWindowLeave, true);
  field.value?.focus();
  keepDragging();
}

/** No word of the drag for a while: it left the window (a drag gives none as it does). */
function keepDragging(): void {
  clearTimeout(dragQuiet);
  dragQuiet = setTimeout(endDrag, 600);
}

function endDrag(): void {
  clearTimeout(dragQuiet);
  dragging.value = false;
  dropZone = null;
  window.removeEventListener("dragover", onWindowDrag, true);
  window.removeEventListener("drop", onWindowDrop, true);
  window.removeEventListener("dragleave", onWindowLeave, true);
}

function onWindowDrag(event: DragEvent): void {
  if (!inZone(event)) return endDrag();
  event.preventDefault();
  if (event.dataTransfer) event.dataTransfer.dropEffect = "copy";
  keepDragging();
}

function onWindowLeave(event: DragEvent): void {
  if (event.relatedTarget === null && !inZone(event)) endDrag();
}

function onWindowDrop(event: DragEvent): void {
  const here = inZone(event);
  endDrag();
  if (!here || !event.dataTransfer) return;
  event.preventDefault();
  const items = Array.from(event.dataTransfer.items ?? []);
  const files: File[] = [];
  let folder: string | null = null;
  for (const [at, file] of Array.from(event.dataTransfer.files).entries()) {
    if (items[at]?.webkitGetAsEntry?.()?.isDirectory) folder = file.name;
    else files.push(file);
  }
  if (files.length) addFiles(files);
  if (folder !== null) sayAttach(t("assistant.attach.folder", { name: folder }));
  field.value?.focus();
}
onBeforeUnmount(endDrag);

/** A picture shown large: the field's, or one a message sent (board/ImageLightbox). */
const lightbox = ref<{ images: Shot[]; start: number; thumb: (n: number) => HTMLElement | null } | null>(null);

function showFieldShot(): void {
  const first = firstAttachment.value;
  if (first?.kind !== "image") return;
  lightbox.value = { images: fieldShots.value, start: 1, thumb: (n) => (n === 1 ? (root.value?.querySelector<HTMLElement>(".att-in .att-thumb") ?? null) : null) };
}

/** Each sent picture's size in pixels, read as its thumbnail loads, by its row and place. */
const shotSizes = ref<Record<string, string>>({});
function sized(key: string, event: Event): void {
  const img = event.target as HTMLImageElement;
  if (img.naturalWidth) shotSizes.value = { ...shotSizes.value, [key]: `${img.naturalWidth}×${img.naturalHeight}` };
}

function showSentShot(row: Extract<Row, { kind: "me" }>, n: number): void {
  lightbox.value = {
    images: row.images.map((image, i) => ({ n: i + 1, src: `data:${image.mediaType};base64,${image.data}` })),
    start: n,
    thumb: (at) => root.value?.querySelector<HTMLElement>(`[data-shot="${row.key}:${at}"] .att-sthumb`) ?? null,
  };
}

/* ---------- the suggestions over the bar, while its field is empty ---------- */

/** What is on the road now, most pressing first (lib/deltaSuggestions); `suggestionsSent` drops the
 * absence it offered once the user asked something. */
const { list: roadSugs, sent: suggestionsSent } = useSuggestions();
/** A suggestion row: Delta asked its words, or "Seni bekleyenler", which opens the list itself and
 * asks Delta nothing (the user's pick, 14 Dec). */
type SugRow = { icon: InstanceType<typeof Icon>["$props"]["name"]; text: string; meta: string; ask: string; act?: "waiting" };
const suggestions = computed<SugRow[]>(() => {
  const n = waitingRows.value.length;
  if (!n) return roadSugs.value;
  const head: SugRow = { icon: "bell", text: t("assistant.waiting.sug"), meta: String(n), ask: "", act: "waiting" };
  return [head, ...roadSugs.value.slice(0, 3)];
});
const sug = ref(-1);
/** The suggestions put away by their ×: they stay away until the field is left and taken again. */
const sugOff = ref(false);

/** The field taken: nothing of the suggestions is picked until a key or the pointer picks it. */
function onFocus(): void {
  focused.value = true;
  warm();
  sug.value = -1;
  sugOff.value = false;
  // A conversation folded away comes back as the field is taken, in place of the suggestions (the
  // user's word, 13 Dec).
  if (rows.value.length) delta.open = true;
}

/** A click on the bar: the keyboard into its field, and a folded conversation back. */
function takeBar(): void {
  if (document.activeElement === field.value && rows.value.length) delta.open = true;
  field.value?.focus();
}

function closeSugs(): void {
  sugOff.value = true;
  sug.value = -1;
}

/** A suggestion picked: its words to Delta, or the list of what waits opened under the talk, the
 * keyboard to it when it was picked with ↵. */
function pickSug(item: SugRow, keys = false): void {
  if (item.act !== "waiting") return void send(item.ask);
  sug.value = -1;
  openWaiting(keys);
}

/* ---------- "Seni bekleyenler": the list of what waits, under the talk (./WaitingCard) ---------- */

/** The list takes the keyboard as it comes up (picked with ↵); it says when it took it. */
const waitingKeys = ref(false);

function openWaiting(keys: boolean): void {
  delta.waiting = true;
  delta.open = true;
  waitingKeys.value = keys;
}

/** The list's Esc: the keyboard back to the field. */
function leaveWaiting(): void {
  field.value?.focus();
}

/* ---------- Delta's past conversations, in the talk's place (./PastList) ---------- */

/** The list shows over the bar in the talk's place, from the clock in the talk's head or the
 * suggestions'; it closes with the talk. */
const pastOpen = ref(false);
const pastShown = computed(() => pastOpen.value && delta.open);
/** The conversations as the core read them as the list opened (`assistant_past`); null meanwhile. */
const past = ref<AssistantPast[] | null>(null);
/** The list takes the keyboard as it comes up; it says when it took it. */
const pastKeys = ref(false);
/** The conversation being taken up, by its session, while it is. */
const resuming = ref<string | null>(null);
/** The day and time of the conversation taken up, in the talk's head until a message goes. */
const resumed = ref<string | null>(null);

/** The read of the list under way, counted: one answered after the list closed is dropped. */
let pastRead = 0;

watch(
  () => delta.open,
  (open) => open || (pastOpen.value = false),
);
// Nothing of it is kept once it closes; it is read again as it opens.
watch(pastOpen, (open) => {
  if (open) return;
  pastRead++;
  past.value = null;
});

async function togglePast(): Promise<void> {
  stopCountdown(false);
  if (pastOpen.value) {
    pastOpen.value = false;
    field.value?.focus();
    return;
  }
  past.value = null;
  pastOpen.value = true;
  delta.open = true;
  pastKeys.value = true;
  const read = ++pastRead;
  const list = await api.assistantPast().catch(() => []);
  if (read === pastRead) past.value = list;
}

/** The list's Esc: it closes, the keyboard back to the field. */
function leavePast(): void {
  pastOpen.value = false;
  field.value?.focus();
}

/** A conversation picked: the core closes the open one's chat and opens this one's, its past read
 * back as a chat's is. The open one is only the list closed. */
async function resumePast(item: AssistantPast): Promise<void> {
  if (resuming.value) return;
  if (item.open) return leavePast();
  dropVoice();
  resuming.value = item.session;
  failed.value = null;
  try {
    await api.assistantResume(item.session);
    opened.value = null;
    delta.waiting = false;
    resumed.value = pastStamp(item, Date.now());
    pastOpen.value = false;
    const id = await api.assistantWarm();
    if (id !== null) {
      if (view.value.tab === null) opened.value = id;
      void loadChat(id, true);
    }
  } catch (error) {
    pastOpen.value = false;
    failed.value = typeof error === "string" ? error : error instanceof Error ? error.message : t("assistant.bar.failed");
  } finally {
    resuming.value = null;
    field.value?.focus();
  }
}

/* ---------- the talk over the bar ---------- */

/** What the talk shows: the user's messages, Delta's words and what went wrong; the latest 40. A
 * call is never one of them (no history of calls, the user's word, 13 Dec): the one going now is
 * told on the line under the talk (`going`). */
const PITWALL = "[Pitwall]";
/** The morning brief's message (core/assistant.rs, `BRIEF_MARK`): its first line names its time,
 * and the talk shows that line alone. */
const BRIEF = /^\[Pitwall\] brief (\d{2}:\d{2})\n/;
/** Pitwall's word of a tab Delta follows (core/assistant/watch.rs), and of a card's acts undone
 * (undo.rs): their first line is the user's, in their language. */
const WATCHED = "[Pitwall/watch] ";
const UNDONE = "[Pitwall/undo] ";
type Row =
  /** The user's words, the pictures sent from this page, the text files inside the message and how
   * many pictures and PDFs of a message read back aren't had. */
  | { kind: "me"; key: string; text: string; images: { mediaType: string; data: string }[]; files: { name: string; lines: number }[]; attached: number }
  | { kind: "brief"; key: string; at: string }
  | { kind: "pitwall"; key: string; text: string; icon: "check" | "eye" | "back"; card: boolean }
  | { kind: "say"; key: string; text: string; streaming: boolean }
  | { kind: "error"; key: string; text: string };

/** A radio tool's name as the talk shows it: Pitwall's tools without their server's prefix. */
function toolName(entry: ToolEntry): string {
  return entry.name.replace(/^mcp__pitwall__/, "");
}

/** What a call names, as its line shows it while it runs: the project, the page, the saved
 * command, the tab, or the file or the words a reading tool looks for (a path's last two parts). */
function callTarget(entry: ToolEntry): string {
  const input = entry.input ?? {};
  const word = (key: string) => (typeof input[key] === "string" ? (input[key] as string).trim() : "");
  const file = word("file_path") || word("path");
  const parts = [word("project"), word("page"), word("name"), word("pattern"), file ? file.split("/").filter(Boolean).slice(-2).join("/") : ""];
  return parts.filter(Boolean).slice(0, 2).join(" · ");
}

function pitwallLine(text: string): string {
  const lines = text.split("\n");
  if (lines.length === 1) return t("assistant.talk.declined");
  const done = lines.filter((line) => line.startsWith("- done")).length;
  const refused = lines.filter((line) => line.startsWith("- refused")).length;
  return refused ? t("assistant.talk.answeredSome", { done, refused }) : t("assistant.talk.answered", { count: done });
}

function undoLine(text: string): string {
  const lines = text.split("\n");
  const done = lines.filter((line) => line.startsWith("- undone")).length;
  const left = lines.filter((line) => line.startsWith("- not undone")).length;
  if (!done) return t("assistant.undo.rowNone");
  return left ? t("assistant.undo.rowSome", { done, left }) : t("assistant.undo.rowAll");
}

function rowOf(entry: ChatEntry): Row | null {
  switch (entry.kind) {
    case "user": {
      const brief = BRIEF.exec(entry.text);
      if (brief) return { kind: "brief", key: entry.key, at: brief[1] };
      if (entry.text.startsWith(WATCHED)) return { kind: "pitwall", key: entry.key, text: entry.text.slice(WATCHED.length).split("\n")[0], icon: "eye", card: false };
      if (entry.text.startsWith(UNDONE)) return { kind: "pitwall", key: entry.key, text: undoLine(entry.text), icon: "back", card: false };
      if (entry.text.startsWith(PITWALL)) return { kind: "pitwall", key: entry.key, text: pitwallLine(entry.text), icon: "check", card: true };
      const { text, files } = deltaFiles(entry.text);
      return { kind: "me", key: entry.key, text, images: entry.images, files, attached: entry.attached };
    }
    case "text":
      return entry.text.trim() ? { kind: "say", key: entry.key, text: entry.text, streaming: entry.streaming } : null;
    case "error":
      return { kind: "error", key: entry.key, text: entry.text };
    default:
      return null;
  }
}

/** Every row of the conversation the page holds; the talk shows the latest 40 of them. */
const allRows = computed<Row[]>(() => {
  const chat = model.value;
  if (!chat) return [];
  const out: Row[] = [];
  for (const entry of [...chat.history, ...chat.entries]) {
    const row = rowOf(entry);
    if (row) out.push(row);
  }
  return out;
});
const rows = computed<Row[]>(() => allRows.value.slice(-40));

/* ---------- ↑ and ↓: this conversation's questions again (lib/deltaRecall) ---------- */

/** The user's questions in this conversation, oldest first, one asked twice in a row once. */
const asked = computed(() => {
  const out: string[] = [];
  for (const row of allRows.value) if (row.kind === "me" && row.text && row.text !== out[out.length - 1]) out.push(row.text);
  return out;
});
const { key: recallKey, leave: leaveRecall, place: recallPlace } = useRecall(() => asked.value, typed);

/* ---------- a long answer folded after its summary, and copied whole ---------- */

/** Each answer's fold, worked out again only when its words grew. */
const folds = new Map<string, { length: number; fold: Folded | null }>();
function foldOf(row: Extract<Row, { kind: "say" }>): Folded | null {
  const kept = folds.get(row.key);
  if (kept && kept.length === row.text.length) return kept.fold;
  const fold = foldAnswer(row.text);
  folds.set(row.key, { length: row.text.length, fold });
  return fold;
}

/** The answers whose details were opened, by their row's key: the page's memory, as the talk is. */
const unfolded = ref(new Set<string>());
function toggleFold(key: string): void {
  const next = new Set(unfolded.value);
  if (!next.delete(key)) next.add(key);
  unfolded.value = next;
}

/** What an answer shows: its summary while folded, else all of it. */
function sayText(row: Extract<Row, { kind: "say" }>): string {
  const fold = foldOf(row);
  return fold && !unfolded.value.has(row.key) ? fold.head : row.text;
}

/** The latest answer's end: the last of Delta's words in the talk (its calls between them are no
 * rows), written whole. Its copy button stands there alone. */
function answerEnd(at: number): boolean {
  const row = rows.value[at];
  if (row?.kind !== "say" || row.streaming) return false;
  // The latest answer alone carries it: an earlier one is selected and copied by hand, and the talk
  // keeps no empty line under each answer.
  for (let i = at + 1; i < rows.value.length; i++) if (rows.value[i].kind === "say") return false;
  return at < rows.value.length - 1 || !busy.value;
}

/** The whole answer that ends at `at`: its words before its calls too. */
function answerText(at: number): string {
  const parts: string[] = [];
  for (let i = at; i >= 0; i--) {
    const row = rows.value[i];
    if (row.kind !== "say") break;
    parts.unshift(row.text.trim());
  }
  return parts.join("\n\n");
}

/** The answer just copied, by its last row's key: its button's check for a moment. */
const copied = ref<string | null>(null);
let copiedTimer: ReturnType<typeof setTimeout> | undefined;
function copyAnswer(at: number): void {
  const key = rows.value[at]?.key;
  if (!key) return;
  void api.copyText(answerText(at)).then(
    () => {
      copied.value = key;
      clearTimeout(copiedTimer);
      copiedTimer = setTimeout(() => (copied.value = null), 1200);
    },
    () => undefined,
  );
}
onBeforeUnmount(() => clearTimeout(copiedTimer));

/** The news of a followed tab that Delta's last turn answered, while its answer waits unseen: the
 * bar tells it in the field (the waiting row's wave, the user's pick, 14 Dec). */
const news = computed(() => {
  for (let at = rows.value.length - 1; at >= 0; at--) {
    const row = rows.value[at];
    if (row.kind === "me") return null;
    if (row.kind === "pitwall") return row.icon === "eye" ? row.text.split(" · ")[0] : null;
  }
  return null;
});

/* ---------- the tabs Delta follows, and the last card's undo ---------- */

const watched = computed<WatchView[]>(() => view.value.watch ?? []);
const now = ref(Date.now());
let clock: ReturnType<typeof setInterval> | undefined;
watch(
  () => watched.value.length > 0 || !!view.value.undo,
  (on) => {
    clearInterval(clock);
    clock = undefined;
    now.value = Date.now();
    if (on) clock = setInterval(() => (now.value = Date.now()), 1000);
  },
  { immediate: true },
);
onBeforeUnmount(() => clearInterval(clock));

const STAND_ICONS: Record<WatchView["stand"], "shield" | "info" | "check" | "power" | null> = {
  starting: null,
  working: null,
  permission: "shield",
  asking: "info",
  idle: "check",
  ended: "power",
};

/** Where a followed tab stands, in the row's words. */
function standLine(tab: WatchView): string {
  switch (tab.stand) {
    case "starting":
      return t(agentKey("assistant.watch.starting", tab.agent));
    case "working":
      return t(agentKey("assistant.watch.working", tab.agent), { time: uptime(tab.since, now.value) });
    case "permission":
      return [t(agentKey("assistant.watch.permission", tab.agent)), tab.tool].filter(Boolean).join(" · ");
    case "asking":
      return t(agentKey("assistant.watch.asking", tab.agent));
    case "idle":
      return t(agentKey("assistant.watch.idle", tab.agent));
    default:
      return t(agentKey("assistant.watch.ended", tab.agent));
  }
}

function unwatch(tab: WatchView): void {
  void api.assistantUnwatch(tab.tab).catch(() => {
    // It left the list meanwhile.
  });
}

/** The last card's undo, under its answer while it lasts: the minutes left, counted up. */
const undoLeft = computed(() => {
  const undo = view.value.undo;
  if (!undo || now.value >= undo.until) return null;
  return Math.max(1, Math.ceil((undo.until - now.value) / 60_000));
});
/** The row it stands under: the last answer of a card in the talk. */
const undoRow = computed(() => {
  if (undoLeft.value === null) return null;
  for (let at = rows.value.length - 1; at >= 0; at--) {
    const row = rows.value[at];
    if (row.kind === "pitwall" && row.card) return row.key;
  }
  return null;
});
const undoing = ref(false);

async function undo(): Promise<void> {
  const card = view.value.undo?.card;
  if (card === undefined || undoing.value) return;
  undoing.value = true;
  failed.value = null;
  try {
    await api.assistantUndo(card);
  } catch (error) {
    failed.value = typeof error === "string" ? error : error instanceof Error ? error.message : t("assistant.bar.failed");
  } finally {
    undoing.value = false;
  }
}

/** Delta's words are the last thing in the talk: they stand where the "looking" line stood, the line
 * gone as they begin and back only for a call (the user's word, 13 Dec: no jump as the answer starts
 * and the line leaves under it). */
const saying = computed(() => rows.value[rows.value.length - 1]?.kind === "say");

/** The brief the latest turn answers, by its time: while its answer is unseen, the field tells of
 * the brief rather than of an answer. */
const briefAt = computed(() => {
  for (let i = rows.value.length - 1; i >= 0; i--) {
    const row = rows.value[i];
    if (row.kind === "brief") return row.at;
    if (row.kind === "me" || row.kind === "pitwall") return null;
  }
  return null;
});

/** The call going now, the latest unanswered one of this turn, told on the "looking" line beside
 * Delta's words while it runs and gone with its answer (the user's word, 13 Dec). */
const going = computed(() => {
  const chat = model.value;
  if (!busy.value || !chat) return null;
  // From the end back to the turn's own message: a call a cut turn left before it never shows.
  const all = [...chat.history, ...chat.entries];
  for (let i = all.length - 1; i >= 0; i--) {
    const entry = all[i];
    if (entry.kind === "user") return null;
    if (entry.kind === "tool" && !entry.result) {
      const name = toolName(entry);
      // What it does, in words ("Reading the Git history"); a tool not known keeps its name.
      return { key: entry.key, name, words: toolWords(name), target: callTarget(entry) };
    }
  }
  return null;
});

const pending = computed<ChatPending | null>(() => (model.value && cardsOf(model.value)[0]) ?? null);
const proposal = computed(() => view.value.proposal);
const talkShown = computed(() => delta.open && (pastShown.value || rows.value.length > 0 || !!proposal.value || !!pending.value || watched.value.length > 0 || delta.waiting || sending.value || !!failed.value));

/** The latest `show_waiting` of the conversation: the list opens under the talk as Delta calls it
 * in a turn under way, never for one read from its past or replayed with the page. */
const waitingCall = computed(() => {
  const chat = model.value;
  if (!chat) return null;
  for (let i = chat.entries.length - 1; i >= 0; i--) {
    const entry = chat.entries[i];
    if (entry.kind === "tool" && toolName(entry) === "show_waiting") return entry.history ? null : entry.key;
  }
  return null;
});
watch(waitingCall, (key, was) => {
  if (!key || key === was || !busy.value) return;
  delta.waiting = true;
  showCard();
});
const sugShown = computed(() => focused.value && !sugOff.value && !typed.value.trim() && !attachments.value.length && !rows.value.length && !talkShown.value && !trouble.value && suggestions.value.length > 0);

/** Held from the answer until the card goes (the snapshot that drops it), so it isn't answered
 * twice in between. */
const answering = ref(false);

// A card of Delta's opens the talk: on the Overview, where the bar stands, and on another page
// over it, since the card is the answer to what the user asked there; one waiting as the window
// comes up too.
watch(
  () => proposal.value?.id,
  (id) => {
    answering.value = false;
    if (id !== undefined) showCard();
  },
  { immediate: true },
);
// A question of its agent's (a dialog of the chat's) waits on the user the same way.
watch(
  () => pending.value?.requestId,
  (id) => id !== undefined && showCard(),
);

/** A card waiting on the user is put in front of them: the talk opens, over another page as on the
 * Overview, and a lane looked at there is let go, since the bar leaves while one is and the work
 * would wait unseen (the user's word, 14 Dec, in place of 13 Dec's). */
function showCard(): void {
  if (!props.overview) delta.away = true;
  else if (look.focus) look.focus = null;
  delta.open = true;
}

/** The talk follows its end while it is there. */
const body = ref<HTMLElement | null>(null);
watch(
  () => [rows.value.length, rows.value[rows.value.length - 1]?.kind === "say" ? (rows.value[rows.value.length - 1] as { text: string }).text.length : 0, !!proposal.value, failed.value, talkShown.value],
  async () => {
    await nextTick();
    const el = body.value;
    if (el) el.scrollTop = el.scrollHeight;
  },
);

/** What waits on the user, when there is more of it than the talk has room for: the card that just
 * came stands last and is brought into sight, its buttons with it. */
const waitsBox = ref<HTMLElement | null>(null);
watch(
  () => [proposal.value?.id, pending.value?.requestId, talkShown.value, pastShown.value],
  async () => {
    if (!proposal.value && !pending.value) return;
    await nextTick();
    const el = waitsBox.value;
    if (el) el.scrollTop = el.scrollHeight;
  },
);

const mood = computed<DeltaMood>(() => {
  if (trouble.value) return "err";
  if (proposal.value || pending.value) return "ask";
  if (going.value) return "act";
  if (busy.value) return "think";
  return waits.value ? "told" : "idle";
});

// A turn that ends while the talk is folded leaves its answer unseen; the talk opening sees it, and
// a conversation cleared has none.
watch(busy, (now, was) => {
  // A turn stopped before Delta wrote anything leaves the user's own words last: nothing answered.
  const last = rows.value[rows.value.length - 1];
  if (was && !now && !talkShown.value && last && last.kind !== "me" && last.kind !== "pitwall" && last.kind !== "brief") unseen.value = true;
});
watch(talkShown, (on) => on && (unseen.value = false));
watch(
  () => rows.value.length,
  (n) => {
    if (n) return;
    // A conversation cleared: nothing of its answers' folds is kept.
    unseen.value = false;
    folds.clear();
    unfolded.value = new Set();
  },
);

/** The talk's head: the agent, its model and its account, after the day and time of a conversation
 * taken up again; while the past conversations show, those and their count. */
const meta = computed(() => {
  if (pastShown.value) return t("assistant.past.head", { count: past.value?.length ?? 0 });
  const set = settings.value;
  const parts: string[] = [agentName(agent.value)];
  const model = assistantModelOf(set, agent.value);
  const modelWord = model ? modelLabel(agent.value, model) : null;
  if (modelWord) parts.push(modelWord);
  const account = accountByIdOf(agent.value, set.account);
  parts.push(account ? accountName(account) : t("accounts.main"));
  if (resumed.value) parts.unshift(resumed.value);
  return parts.join(" · ");
});

/** × (New conversation): the talk closes and its conversation goes to the past ones; the next
 * message begins a new one (the fold beside it only puts the talk away, ⌘J bringing it back). */
async function end(): Promise<void> {
  dropVoice();
  delta.open = false;
  delta.waiting = false;
  failed.value = null;
  opened.value = null;
  resumed.value = null;
  await api.assistantClear();
}

async function answerCard(picked: number[], edits: CardEdit[]): Promise<void> {
  const card = proposal.value;
  if (!card || answering.value) return;
  answering.value = true;
  try {
    await api.assistantAnswer(card.id, picked, edits);
  } catch (error) {
    failed.value = String(error);
    answering.value = false;
  } finally {
    field.value?.focus();
  }
}

async function answerPending(given: ChatAnswer): Promise<void> {
  const card = pending.value;
  const id = tab.value;
  if (!card || id === null) return;
  try {
    await api.chatAnswer(id, card.requestId, given);
    if (model.value) model.value.pending = model.value.pending.filter((each) => each.requestId !== card.requestId);
  } catch (error) {
    failed.value = String(error);
    refusedAnswer.value = { requestId: card.requestId };
    void loadChat(id, true);
  }
}

/* ---------- why it can't run, and what changed for it ---------- */

type Trouble = { text: string; go: { label: Key; part: "assistant" | "projects" | "agents" } | null; seen: boolean };

const trouble = computed<Trouble | null>(() => {
  const v = view.value;
  if (v.problem === "folder") return { text: t("assistant.trouble.folder"), go: { label: "assistant.trouble.toSettings", part: "projects" }, seen: false };
  if (v.problem === "agent" && foreign.value) return { text: t("assistant.trouble.agentForeign", { agent: foreign.value }), go: { label: "assistant.trouble.toSettings", part: "assistant" }, seen: false };
  if (v.problem === "agent") return { text: t(agentKey("assistant.trouble.agentOff", agent.value)), go: { label: "assistant.trouble.toSettings", part: "assistant" }, seen: false };
  if (v.notice === "account") return { text: t(agentKey("assistant.trouble.accountGone", agent.value)), go: { label: "assistant.trouble.toSettings", part: "assistant" }, seen: true };
  if (v.notice === "agent") return { text: t(agentKey("assistant.trouble.agentMoved", agent.value)), go: { label: "assistant.trouble.toSettings", part: "assistant" }, seen: true };
  return null;
});

function seen(): void {
  void api.assistantNoticeSeen();
}

/* ---------- the microphone: the chat's own (lib/chat/voiceInput) ----------
   Tapped, the take ends once you are quiet; held, when you let go, for nothing once dragged away or
   after Esc; ⇧⌘M while the keyboard is in the bar. Its words land in the field and go after the wait
   Settings › Asistan sets, as the chat's go after the chat's (the user's word, 13 Dec). */

const micShown = computed(() => settings.value.voice && voiceUsable() && !trouble.value);
const micBtn = ref<HTMLButtonElement | null>(null);
/** The voice's word over the bar (a take that heard nothing, the microphone refused) and its way out. */
const micWord = ref<string | null>(null);
const micAction = ref<VoiceAction | null>(null);
let micWordTimer: ReturnType<typeof setTimeout> | undefined;

const {
  myTake,
  recording,
  writing,
  rowHints,
  rowHint,
  micTitle,
  takeClock,
  card: voiceCard,
  countdown,
  stopCountdown,
  leave: leaveVoice,
  micDown,
  micMove,
  micUp,
  micCancelled,
  micKey,
} = useVoiceInput({
  chat: () => DELTA_TAKE,
  shown: () => micShown.value,
  disabled: () => !!view.value.problem,
  prefs: () => settings.value,
  prompt: () => "Pitwall",
  field,
  mic: micBtn,
  ours: () => !!root.value?.contains(document.activeElement),
  text: () => typed.value,
  put: (_, text, here) => {
    if (!here) return;
    typed.value = text;
    leaveRecall();
    micWord.value = null;
  },
  send: () => void send(typed.value),
  say: (text, action = null) => {
    micWord.value = text;
    micAction.value = action;
    clearTimeout(micWordTimer);
    micWordTimer = setTimeout(() => (micWord.value = null), action ? 12000 : 7000);
  },
});
onBeforeUnmount(() => clearTimeout(micWordTimer));

/** The one line that shows over the bar. */
const lineKind = computed(() =>
  trouble.value ? "trouble" : voiceCard.value ? "card" : countdown.value ? "soon" : attachWord.value ? "refused" : micWord.value ? "mic" : null,
);

/** A take let go unwritten, and the wait before its words go ended: they were for the conversation
 * or the agent Delta is leaving. What is in the field stays there. */
function dropVoice(): void {
  leaveVoice(DELTA_TAKE);
  const take = myTake.value;
  if (take) cancelTake(take.id);
}

/** The bar gone (Esc off the Overview, a click elsewhere, a lane looked at): its take is let go
 * unwritten, and the suggestions start afresh when it comes back. */
function letGo(): void {
  dropVoice();
  sug.value = -1;
  focused.value = false;
}
watch(shown, (on) => on || letGo());
onBeforeUnmount(letGo);

// Another agent, account or projects folder is another Delta: its past conversations are others, and
// nothing said to the one before goes to it.
watch(
  () => [settings.value.agent, settings.value.account ?? "", snapshot.value?.settings.projectsDir ?? ""].join("\n"),
  () => {
    dropVoice();
    pastOpen.value = false;
    resumed.value = null;
  },
);

/* ---------- a click elsewhere puts the talk away, and the bar off the Overview ---------- */

const root = ref<HTMLElement | null>(null);

/* How wide the page is, for `narrow`. */
let page: ResizeObserver | null = null;
watch(root, (el) => {
  page?.disconnect();
  const host = el?.offsetParent;
  if (!host) return;
  page = new ResizeObserver(() => (narrow.value = host.clientWidth < 940));
  page.observe(host);
});
onBeforeUnmount(() => page?.disconnect());

/** A click outside the bar and its talk: on the Overview the talk folds as its arrow folds it (the
 * conversation kept, the bar or ⌘J bringing it back; the user's word, 13 Dec), on another page the
 * bar goes. A card waiting for the user keeps both until it is answered. */
function onDown(event: PointerEvent): void {
  if (!shown.value || proposal.value || pending.value) return;
  const away = !props.overview && delta.away;
  if (!away && !delta.open) return;
  const target = event.target instanceof Node ? event.target : null;
  if (target && root.value?.contains(target)) return;
  if (target instanceof Element && target.closest("dialog, [popover], .kit-menu")) return;
  if (away) closeDelta();
  else delta.open = false;
}
window.addEventListener("pointerdown", onDown, true);
onBeforeUnmount(() => window.removeEventListener("pointerdown", onDown, true));

</script>

<template>
  <Transition name="dl">
  <div v-if="shown" ref="root" :class="['delta', { away: !overview }]" :data-hroot="bare ? 'page' : undefined" data-delta @dragenter="onDragEnter">
    <!-- The talk: what was said and done, and Delta's card. -->
    <Transition name="db" mode="out-in">
    <!-- Files dragged over the bar or its talk: where they land, in the talk's place. -->
    <section v-if="dragging" class="drop" v-bind="over" :data-h="bare ? 'sheet' : 'pane'" data-top="flat" data-bend="none" data-cut="10 10 10 10" data-hfade :aria-label="t('assistant.attach.drop')">
      <Icon name="upload" :size="18" class="drop-i" />
      <span class="drop-t">{{ t("assistant.attach.drop") }}</span>
      <span class="drop-m">{{ t("assistant.attach.kinds") }}</span>
    </section>
    <section v-else-if="talkShown" class="talk" v-bind="over" :data-h="bare ? 'sheet' : 'pane'" data-top="flat" data-bend="none" data-cut="10 10 10 10" data-hfade :aria-label="t('assistant.name')">
      <header class="th">
        <span class="tn">{{ t("assistant.name") }}</span>
        <span class="tm">{{ meta }}</span>
        <span class="sp"></span>
        <!-- The past conversations, in the talk's place (./PastList). -->
        <button type="button" class="ib" data-h="btn" data-quiet data-sel :aria-pressed="pastShown" :title="t('assistant.past.title')" :aria-label="t('assistant.past.title')" @mousedown.prevent @click="togglePast">
          <Icon name="clock" :size="13" />
        </button>
        <button type="button" class="ib fold" data-h="btn" data-quiet :title="t('common.collapse')" :aria-label="t('common.collapse')" @click="delta.open = false">
          <Icon name="chevron" :size="13" />
        </button>
        <button type="button" class="ib" data-h="btn" data-quiet :title="t('assistant.bar.end')" :aria-label="t('assistant.bar.end')" @click="end">
          <Icon name="close" :size="13" />
        </button>
      </header>
      <i class="thr" data-h="rule" data-fade="right" aria-hidden="true"></i>
      <PastList v-if="pastShown" class="tb past" :items="past" :take-keys="pastKeys" :resuming="resuming" @took="pastKeys = false" @leave="leavePast" @pick="resumePast" />
      <div v-show="!pastShown && (rows.length || busy || failed)" ref="body" class="tb selectable">
        <template v-for="(row, at) in rows" :key="row.key">
          <template v-if="row.kind === 'me'">
            <!-- What went with the words: its pictures, its text files, and how
                 many PDFs, and pictures that couldn't be had, a message read back carried. -->
            <div v-if="row.images.length || row.files.length || row.attached" class="sent">
              <button
                v-for="(image, n) in row.images"
                :key="n"
                type="button"
                class="att"
                data-h="card"
                data-cut="4"
                :data-shot="`${row.key}:${n + 1}`"
                :title="t('board.image', { n: n + 1 })"
                @click="showSentShot(row, n + 1)"
              >
                <img class="att-sthumb" :src="`data:${image.mediaType};base64,${image.data}`" alt="" draggable="false" @load="sized(`${row.key}:${n + 1}`, $event)" />
                <span class="att-name">{{ t("board.image", { n: n + 1 }) }}</span>
                <span v-if="shotSizes[`${row.key}:${n + 1}`]" class="att-meta">{{ shotSizes[`${row.key}:${n + 1}`] }}</span>
              </button>
              <span v-for="file in row.files" :key="file.name" class="att" data-h="card" data-cut="4" :title="file.name">
                <Icon name="list" :size="13" class="att-ic" />
                <span class="att-name">{{ file.name }}</span>
                <span class="att-meta">{{ t("assistant.attach.lines", { count: file.lines }) }}</span>
              </span>
              <span v-if="row.attached" class="att-more">{{ t("chat.user.attached", { count: row.attached }) }}</span>
            </div>
            <div v-if="row.text" class="me" data-h="card">{{ row.text }}</div>
          </template>
          <div v-else-if="row.kind === 'pitwall'" class="line">
            <Icon :name="row.icon" :size="11" class="ok" /><span>{{ row.text }}</span>
            <template v-if="row.key === undoRow">
              <span class="sp"></span>
              <span class="undo-left">{{ t("assistant.undo.left", { count: undoLeft ?? 0 }) }}</span>
              <button type="button" class="mb undo" data-h="btn" :disabled="undoing" @click="undo">
                <Spinner v-if="undoing" :size="11" /><Icon v-else name="back" :size="11" />{{ t("assistant.undo.button") }}
              </button>
            </template>
          </div>
          <div v-else-if="row.kind === 'brief'" class="line"><Icon name="laps" :size="11" class="ok" /><span>{{ t("assistant.brief.row", { at: row.at }) }}</span></div>
          <div v-else-if="row.kind === 'say'" class="say">
            <Markdown :text="sayText(row)" />
            <!-- Its details, folded under the summary (lib/deltaFold), and at the answer's end, the
                 whole answer copied. -->
            <div v-if="foldOf(row) || answerEnd(at)" class="st">
              <button v-if="foldOf(row)" type="button" class="mb" data-h="btn" :aria-expanded="unfolded.has(row.key)" @click="toggleFold(row.key)">
                {{ unfolded.has(row.key) ? t("assistant.fold.less") : t("assistant.fold.more", { count: foldOf(row)?.rest ?? 0 }) }}
              </button>
              <button v-if="answerEnd(at)" type="button" class="ib" data-h="btn" data-quiet :title="t('assistant.fold.copy')" :aria-label="t('assistant.fold.copy')" @click="copyAnswer(at)">
                <Icon :name="copied === row.key ? 'check' : 'copy'" :size="12" />
              </button>
            </div>
          </div>
          <div v-else class="line bad"><Icon name="info" :size="11" /><span>{{ row.text }}</span></div>
        </template>
        <div v-if="busy && (going || !saying) && !pending && !proposal" class="line going">
          <Spinner :size="11" />
          <!-- What the call does, in words, and what it names; a tool not known by its name. -->
          <span class="gw">{{ going?.words ?? t("assistant.bar.working") }}</span>
          <span v-if="going" :key="going.key" class="call"><span v-if="!going.words" class="tk">{{ going.name }}</span><span v-if="going.target" class="tt">{{ going.target }}</span></span>
        </div>
        <p v-if="failed" class="line bad" role="alert"><Icon name="info" :size="11" /><span>{{ failed }}</span></p>
      </div>
      <!-- What waits on the user stands under the talk, whole, never scrolled out of sight. -->
      <div v-if="!pastShown && ((pending && tab !== null) || proposal || watched.length || delta.waiting)" ref="waitsBox" :class="['tc', { alone: !rows.length && !busy && !failed }]">
        <!-- What waits on the user, drawn by Pitwall from what it holds, each row a way to its place. -->
        <WaitingCard v-if="delta.waiting" :take-keys="waitingKeys" @took="waitingKeys = false" @leave="leaveWaiting" />
        <!-- The tabs Delta opened and follows, each as it stands now (the snapshot's). -->
        <section v-if="watched.length" class="watch" data-h="pane" data-cut="7 7 7 7" :aria-label="t('assistant.watch.head')">
          <header class="wh">
            <Icon name="eye" :size="12" />
            <span class="wt">{{ t("assistant.watch.head") }}</span>
            <span class="sp"></span>
            <span class="wm">{{ t("assistant.watch.hint") }}</span>
          </header>
          <div class="wl" data-h="list">
            <div v-for="item in watched" :key="item.tab" class="wr" data-h="row">
              <Spinner v-if="!STAND_ICONS[item.stand]" :size="11" />
              <Icon v-else :name="STAND_ICONS[item.stand]!" :size="11" :class="{ warnc: item.stand === 'permission' || item.stand === 'asking' }" />
              <span class="wn">{{ item.name }}</span>
              <span class="wp">{{ item.project }}</span>
              <span class="sp"></span>
              <span :class="['ws', { warnc: item.stand === 'permission' || item.stand === 'asking' }]">{{ standLine(item) }}</span>
              <button type="button" class="ib" data-h="btn" data-quiet :title="t('assistant.watch.stop')" :aria-label="t('assistant.watch.stop')" @click="unwatch(item)">
                <Icon name="close" :size="12" />
              </button>
            </div>
          </div>
        </section>
        <ChatCard v-if="pending && tab !== null" :id="tab" :path="snapshot?.settings.projectsDir ?? ''" :pending="pending" :more="(model?.pending.length ?? 1) - 1" :compact="false" @answer="answerPending" />
        <ProposeCard v-if="proposal" :proposal="proposal" :agent="agent" :busy="answering" @answer="answerCard" />
      </div>
    </section>

    <!-- What it can do from here, while its field is empty and has the keyboard. -->
    <section v-else-if="sugShown" class="sugs" v-bind="over" :data-h="bare ? 'sheet' : 'pane'" data-top="flat" data-bend="none" data-cut="8 8 8 8" data-hfade :aria-label="t('assistant.sug.head')">
      <div class="sh">
        <span>{{ t("assistant.sug.head") }}</span>
        <span class="sp"></span>
        <button type="button" class="ib" data-h="btn" data-quiet :title="t('assistant.past.title')" :aria-label="t('assistant.past.title')" @mousedown.prevent @click="togglePast">
          <Icon name="clock" :size="13" />
        </button>
        <button type="button" class="ib" data-h="btn" data-quiet :title="t('common.close')" :aria-label="t('common.close')" @mousedown.prevent @click="closeSugs">
          <Icon name="close" :size="13" />
        </button>
      </div>
      <div class="sl" data-h="list" role="listbox" :aria-label="t('assistant.sug.head')" @mouseleave="sug = -1">
        <button
          v-for="(item, at) in suggestions"
          :key="item.text"
          type="button"
          class="sr"
          data-h="row"
          role="option"
          tabindex="-1"
          :aria-selected="at === sug"
          @mousedown.prevent
          @mouseenter="sug = at"
          @click="pickSug(item)"
        >
          <Icon :name="item.icon" :size="13" class="si" />
          <span class="sw">{{ item.text }}</span>
          <span class="sp"></span>
          <span v-if="item.meta" class="sm">{{ item.meta }}</span>
        </button>
      </div>
    </section>
    </Transition>

    <!-- One line over the bar at a time (`lineKind`), each in a box of its own that eases its height,
         the gap under it with it, so the talk over it slides and never jumps (the user's pick,
         1 Jan: Y1). Why it can't run, or what changed for it, told once. -->
    <Collapse :show="lineKind === 'trouble'" fade v-bind="over">
      <div class="lroom">
        <div v-if="trouble" class="warn" data-h="pane" data-cut="6 6 6 6" role="status">
          <Icon name="info" :size="13" class="wi" />
          <span class="wl">{{ trouble.text }}</span>
          <span class="sp"></span>
          <button v-if="trouble.go" type="button" class="mb" data-h="btn" @click="emit('settings', trouble.go.part)">{{ t(trouble.go.label) }}</button>
          <button v-if="trouble.seen" type="button" class="mb" data-h="btn" data-primary @click="seen">{{ t("assistant.trouble.ok") }}</button>
        </div>
      </div>
    </Collapse>
    <!-- The voice's, as over the chat's box: the model's card, the wait before the words go, a word. -->
    <Collapse :show="lineKind === 'card'" fade v-bind="over">
      <div class="lroom"><VoiceModelCard v-if="voiceCard" :card="voiceCard" where="assistant.voice.cardWhere" /></div>
    </Collapse>
    <Collapse :show="lineKind === 'soon'" fade v-bind="over">
      <div class="lroom">
        <p class="mic-word soon" role="status">
          <ChatIcon name="mic" :size="12" />
          <span>{{ t("chatInput.voice.soon") }}</span>
          <span class="g">· {{ t("chatInput.voice.soonHint") }}</span>
        </p>
      </div>
    </Collapse>
    <Collapse :show="lineKind === 'refused'" fade v-bind="over">
      <div class="lroom">
        <p class="mic-word refused" role="status"><Icon name="info" :size="12" class="refused-i" />{{ attachWord }}</p>
      </div>
    </Collapse>
    <Collapse :show="lineKind === 'mic'" fade v-bind="over">
      <div class="lroom">
        <p class="mic-word" role="status">
          {{ micWord }}
          <button v-if="micAction" class="nlink" type="button" @click="micAction.run()">{{ micAction.label }}</button>
        </p>
      </div>
    </Collapse>

    <!-- The bar. -->
    <div :class="['bar', { told }]" v-bind="over" data-h="field" data-cut="8 8 8 8" data-hfade :data-state="waits ? 'wait' : undefined" :data-agent="agent" @click="takeBar">
      <DeltaMark :agent="agent" :state="mood" :size="36" />
      <!-- A take in the field's place, as the chat's (Composer's row): the field keeps its place and
           the keyboard, unseen, and the bar its height. -->
      <div :class="['fld', { hushed: !!myTake }]">
        <!-- What goes with the message: the first, beside Delta's face, +N for the rest (the user's
             pick, 15 Dec: A2 Y2); a picture opens large, × takes it off. -->
        <span
          v-if="firstAttachment"
          :key="firstAttachment.key"
          class="att att-in"
          data-h="card"
          data-cut="4"
          :role="firstAttachment.kind === 'image' ? 'button' : undefined"
          :tabindex="firstAttachment.kind === 'image' ? 0 : undefined"
          :title="attachmentsTitle"
          @click.stop="showFieldShot"
          @keydown.enter.self.prevent="showFieldShot"
        >
          <img v-if="firstAttachment.kind === 'image'" class="att-thumb" :src="`data:${firstAttachment.mediaType};base64,${firstAttachment.data}`" alt="" draggable="false" />
          <Icon v-else :name="firstAttachment.kind === 'pdf' ? 'file' : 'list'" :size="13" class="att-ic" />
          <span class="att-name">{{ attachmentName(firstAttachment) }}</span>
          <span v-if="attachments.length > 1" class="att-meta">+{{ attachments.length - 1 }}</span>
          <button type="button" class="att-x" data-h="btn" data-quiet :title="t('assistant.attach.remove')" :aria-label="t('assistant.attach.remove')" @mousedown.prevent @click.stop="dropAttachment(firstAttachment.key)">
            <Icon name="close" :size="10" />
          </button>
        </span>
        <input
          ref="field"
          v-model="typed"
          class="in"
          type="text"
          spellcheck="false"
          autocomplete="off"
          :placeholder="placeholder"
          :aria-label="placeholder"
          :disabled="!!view.problem"
          :readonly="!!myTake"
          @focus="onFocus"
          @blur="focused = false"
          @keydown="onFieldKey"
          @paste="onPaste"
          @input="stopCountdown(false); leaveRecall()"
          @pointerdown="stopCountdown(false)"
        />
        <VoiceTakeRow v-if="myTake" :take="myTake" :clock="takeClock" :hints="rowHints" :hint="rowHint" />
      </div>
      <!-- A question of this conversation's put back by ↑: which of how many (lib/deltaRecall). -->
      <span v-if="recallPlace" class="recall" aria-live="polite"><kbd>↑</kbd>{{ t("assistant.history.place", recallPlace) }}</span>
      <!-- The chat's own ends (Composer): the mic, a quiet icon at rest and the crash's red while it
           records, and Send in the agent's colour, Stop while Delta works and nothing is typed. -->
      <button
        v-if="micShown"
        ref="micBtn"
        type="button"
        class="mic"
        data-h="btn"
        :data-quiet="recording ? undefined : ''"
        :data-tone="recording ? 'bad' : undefined"
        :disabled="!!view.problem || writing"
        :title="micTitle"
        :aria-label="micTitle"
        :aria-pressed="recording"
        @pointerdown="micDown"
        @pointermove="micMove"
        @pointerup="micUp"
        @pointercancel="micCancelled"
        @click.prevent.stop
        @keydown.enter.prevent="micKey"
        @keydown.space.prevent="micKey"
      >
        <Icon v-if="recording" name="stop" :size="11" />
        <Spinner v-else-if="writing" :size="12" />
        <ChatIcon v-else name="mic" :size="15" />
      </button>
      <button
        type="button"
        :class="['send', { stop: stopping }]"
        data-h="btn"
        data-primary
        :data-tone="stopping || agent === 'codex' ? undefined : 'claude'"
        :disabled="!!view.problem || (!stopping && !sendable)"
        :title="stopping ? t('chatInput.stop') : t('chatInput.send')"
        :aria-label="stopping ? t('chatInput.stop') : t('chatInput.send')"
        :data-trace="countdown ? `${countdown.from} ${countdown.ms}` : undefined"
        @mousedown.prevent
        @click.stop="onSendButton"
      >
        <Icon v-if="stopping" name="stop" :size="11" />
        <svg v-else width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 19V5M5.5 11.5 12 5l6.5 6.5" /></svg>
        <SendRing v-if="countdown" :ms="countdown.ms" />
      </button>
    </div>
    <ImageLightbox v-if="lightbox" :images="lightbox.images" :start="lightbox.start" :thumb="lightbox.thumb" @close="lightbox = null" />
  </div>
  </Transition>
</template>

<style scoped src="../board/reset.css"></style>
<style scoped>
/* At the foot of the page, in its middle, clear of the Overview's columns (lcol 250, rcol 284). */
.delta {
  position: absolute;
  left: 50%;
  bottom: calc(var(--delta-floor, 0px) + 46px);
  z-index: 6;
  width: min(640px, calc(100% - 600px));
  min-width: 340px;
  transform: translateX(-50%);
  display: flex;
  flex-direction: column;
  gap: 8px;
  color: var(--ink);
  font-family: var(--font);
  -webkit-user-select: none;
  user-select: none;
}

.delta.away {
  bottom: calc(var(--delta-floor, 0px) + 24px);
  width: min(640px, calc(100% - 48px));
}

.sp {
  flex: 1;
}

/* The bar: Delta's face, 36px tall in its 44, nearer the edge the larger it is (14px at 18, a
   third of each pixel more taken off: the user's word, 14 Dec). */
.bar {
  height: 44px;
  gap: 10px;
  padding: 0 8px 0 8px;
  cursor: text;
}

.bar .in {
  font-size: 13.5px;
}

/* The field, and a take's row over it (VoiceTakeRow, the chat's), in the bar's 44px. */
.fld {
  position: relative;
  flex: 1;
  min-width: 0;
  display: flex;
  align-items: center;
  align-self: stretch;
}

.fld .in {
  flex: 1;
  min-width: 0;
}

/* What goes with the message, beside the face (A2 Y2): the kit's plain card, its picture's top
   strip or the file's mark, its name, +N for the rest and ×; the bar keeps its 44px. */
.att {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  height: 28px;
  max-width: 240px;
  padding: 0 6px 0 4px;
  font-size: 12px;
  color: var(--ink);
  flex-shrink: 0;
  cursor: default;
}

.att-in {
  margin-right: 10px;
}

.att-in[role="button"] {
  cursor: pointer;
}

.att-thumb {
  flex-shrink: 0;
  width: 40px;
  height: 20px;
  object-fit: cover;
  object-position: 0 12%;
}

.att-ic {
  flex-shrink: 0;
  margin-left: 4px;
  color: var(--muted);
}

.att-name {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-weight: 600;
  color: var(--strong);
}

.att-meta {
  flex-shrink: 0;
  white-space: nowrap;
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--faint);
}

.att-x {
  width: 20px;
  height: 20px;
  padding: 0;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  flex-shrink: 0;
  color: var(--muted);
}

/* What a message carried, over its words on the right (the chat's own cards). */
.sent {
  align-self: flex-end;
  max-width: 85%;
  display: flex;
  flex-wrap: wrap;
  justify-content: flex-end;
  align-items: center;
  gap: 6px;
  margin-bottom: -2px;
}

.sent .att {
  height: 32px;
  gap: 9px;
  padding: 0 11px 0 4px;
}

.sent button.att {
  cursor: pointer;
}

.sent .att-ic {
  margin-left: 7px;
}

.att-sthumb {
  flex-shrink: 0;
  width: 54px;
  height: 24px;
  object-fit: cover;
  object-position: 0 12%;
}

.att-more {
  font-size: 11.5px;
  color: var(--faint);
}

.fld.hushed .in {
  opacity: 0;
}

/* Send holds the ring of a voice message's wait (SendRing) while the kit doesn't draw its light. */
.send {
  position: relative;
}

/* Delta at work, or its answer waiting, with the talk folded: the hint reads as words, not a hint. */
.bar.told .in::placeholder {
  color: var(--soft);
}

/* The chat's mic and Send (Composer's), as round and as large: the kit draws their plates. */
.mic,
.send {
  width: 28px;
  height: 28px;
  padding: 0;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  flex-shrink: 0;
}

.mic {
  color: var(--text-nav);
}

.send {
  color: var(--strong);
}

.send:disabled {
  color: var(--text-faint);
}

.ib {
  width: 26px;
  height: 24px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  flex-shrink: 0;
  color: var(--muted);
}


/* The last card's undo, at the end of its answer's line. */
.undo-left {
  color: var(--faint);
  font-size: 11.5px;
  white-space: nowrap;
}

.mb.undo {
  height: 24px;
}

/* "Takipte": the tabs Delta follows, under the talk. */
.watch {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 10px 10px 8px;
}

.wh {
  display: flex;
  align-items: center;
  gap: 7px;
  padding: 0 4px;
  font-size: 12px;
  color: var(--muted);
}

.wt {
  color: var(--text);
  font-weight: 600;
}

.wm {
  font-size: 11.5px;
  color: var(--faint);
}

.wl {
  display: flex;
  flex-direction: column;
}

.wr {
  display: flex;
  align-items: center;
  gap: 9px;
  height: 30px;
  padding: 0 4px 0 8px;
  font-size: 12.5px;
  min-width: 0;
}

.wn {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: var(--text);
}

.wp {
  flex-shrink: 0;
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--faint);
}

.ws {
  flex-shrink: 0;
  font-size: 12px;
  color: var(--muted);
}

.warnc {
  color: var(--warn);
}

.mb {
  height: 26px;
  padding: 0 11px;
  display: inline-flex;
  align-items: center;
  gap: 6px;
  font-size: 12px;
  white-space: nowrap;
  flex-shrink: 0;
}

/* The talk. */
.talk {
  --talk: min(520px, calc(100vh - 220px));
  display: flex;
  flex-direction: column;
  max-height: var(--talk);
  position: relative;
}

.th {
  height: 36px;
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 0 8px 0 14px;
  flex-shrink: 0;
}

.tn {
  font-size: 11px;
  font-weight: 600;
  letter-spacing: 0.14em;
  text-transform: uppercase;
}

.tm {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 11.5px;
  color: var(--muted);
}

.thr {
  position: absolute;
  left: 14px;
  right: 14px;
  top: 36px;
}

/* The same room on every side of what it holds, the card's too. With more of it than the talk has
   room for, it scrolls on its own under the head (36px) and a line or two of the talk. */
.tc {
  flex-shrink: 0;
  display: flex;
  flex-direction: column;
  gap: 8px;
  max-height: calc(var(--talk) - 100px);
  padding: 0 14px 14px;
  overflow-y: auto;
}

.tc > * {
  flex-shrink: 0;
}

/* Nothing said yet (the list opened from the suggestions): it stands right under the head. */
.tc.alone {
  max-height: calc(var(--talk) - 36px);
  padding-top: 14px;
}

.tb {
  min-height: 0;
  overflow-y: auto;
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 14px;
  font-size: 13px;
  line-height: 1.5;
}

/* The user's words: the kit's plain card, quieter than the chat's primary plate (the user's word,
   13 Dec), as wide as its words, on the right, in the size and line of Delta's answers (Markdown's
   `.md`). */
.me {
  align-self: flex-end;
  max-width: 85%;
  padding: 7px 11px 8px 12px;
  font-size: 13px;
  line-height: 1.5;
  color: var(--text);
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}

.say {
  overflow-wrap: anywhere;
}

/* Under an answer: "Show details · N lines" and its copy, the room of the talk's own lines. */
.st {
  display: flex;
  align-items: center;
  gap: 6px;
  margin-top: 6px;
}

/* ↑'s place among this conversation's questions, between the field and its buttons. */
.recall {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  flex-shrink: 0;
  font-size: 11.5px;
  color: var(--faint);
  white-space: nowrap;
}

.recall kbd {
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--text-muted);
  padding: 0 5px;
  border: 1px solid var(--line-strong);
  border-radius: 2px;
  background: var(--bg-key);
}

.line {
  display: flex;
  align-items: center;
  gap: 7px;
  margin: 0;
  font-size: 12px;
  color: var(--muted);
}

.line .ok {
  color: var(--run);
}

.line .no,
.line.bad {
  color: var(--bad);
}

/* The call going now, after the "looking" words: its tool, then what it names, cut at the line's end. */
.going {
  min-width: 0;
}

.gw {
  flex-shrink: 0;
}

.call {
  display: flex;
  align-items: baseline;
  gap: 7px;
  min-width: 0;
}

.tk {
  flex-shrink: 0;
  font-family: var(--font-mono);
  font-size: 10.5px;
  color: var(--faint);
  white-space: nowrap;
}

.tt {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: var(--faint);
}

/* The past conversations, in the body's place (./PastList): the rows reach nearer the edges. */
.tb.past {
  gap: 0;
  padding: 8px 10px 12px;
}

/* Files dragged over the bar: where they land, in the talk's place. */
.drop {
  height: 132px;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 6px;
}

.drop-i {
  margin-bottom: 4px;
  color: var(--soft);
}

.drop-t {
  font-size: 14px;
  font-weight: 600;
  color: var(--strong);
}

.drop-m {
  font-size: 12px;
  color: var(--faint);
}

/* The suggestions. */
.sugs {
  display: flex;
  flex-direction: column;
  padding: 6px 8px 8px;
}

.sh {
  height: 28px;
  display: flex;
  align-items: center;
  padding: 0 0 0 8px;
  font-size: 10px;
  font-weight: 600;
  letter-spacing: 0.14em;
  text-transform: uppercase;
  color: var(--faint);
}

.sl {
  display: flex;
  flex-direction: column;
}

.sr {
  height: 32px;
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 0 10px;
  font-size: 13px;
  color: var(--ink);
  text-align: left;
  cursor: pointer;
}

.si {
  color: var(--muted);
}

.sm {
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--faint);
}

/* Its trouble. */
.warn {
  min-height: 40px;
  display: flex;
  align-items: center;
  gap: 9px;
  padding: 6px 8px 6px 13px;
  font-size: 13px;
}

.wi {
  flex-shrink: 0;
  color: var(--warn);
}

.wl {
  min-width: 0;
}

/* A line over the bar eases to nothing (Collapse) with the column's gap under it: that gap is its own
   room, and the box gives the column's back, as the chat's queue does. */
.delta > :deep(.collapse) {
  margin-bottom: -8px;
}

.lroom {
  padding-bottom: 8px;
}

.mic-word {
  margin: 0;
  padding: 0 14px;
  font-size: 12px;
  color: var(--muted);
}

/* A voice message's words about to go (the chat's `vline`). */
.mic-word.soon {
  display: flex;
  align-items: center;
  gap: 7px;
  color: var(--claude-text);
}

.mic-word .g {
  color: var(--text-faint);
}

/* A file not taken, and why. */
.mic-word.refused {
  display: flex;
  align-items: center;
  gap: 7px;
  color: var(--soft);
}

.refused-i {
  flex-shrink: 0;
  color: var(--warn);
}

/* A word's way out (the microphone's permission): a link at its end, as the chat's. */
.nlink {
  margin-left: 4px;
  padding: 0;
  border: none;
  background: none;
  font: inherit;
  color: var(--text-link, var(--text));
  text-decoration: underline;
  text-underline-offset: 2px;
}

/* The fold: the terminal panel's own, its chevron pointing down. */
.fold :deep(svg) {
  transform: rotate(90deg);
}

/* ---------- coming and going (the user's word, 13 Dec: "pat diye değil") ---------- */

/* Each box is data-hfade: the kit's sheet, rim and buttons take the box's opacity, so they go and
   come with its words, never standing on alone. The bar leaves and comes back (a project focused,
   a click away from it) by its boxes fading as it sinks a step; the root's own move is what tells
   Vue how long that takes. */
@media (prefers-reduced-motion: no-preference) {
  .dl-enter-active {
    transition: translate 0.26s cubic-bezier(0.2, 0, 0, 1);
  }

  .dl-leave-active {
    pointer-events: none;
    transition: translate 0.18s cubic-bezier(0.4, 0, 1, 1);
  }

  .dl-enter-active > * {
    transition: opacity 0.24s cubic-bezier(0.2, 0, 0, 1);
  }

  .dl-leave-active > * {
    transition: opacity 0.18s cubic-bezier(0.4, 0, 1, 1);
  }

  .dl-enter-from,
  .dl-leave-to {
    translate: 0 10px;
  }

  .dl-enter-from > *,
  .dl-leave-to > * {
    opacity: 0;
  }

  /* A box that closes (the talk, the suggestions) fades out, rim and all. One that opens
     comes in by the kit's own light (its rim drawn round), and its words follow it in. */
  .db-leave-active {
    pointer-events: none;
    transition: opacity 0.16s cubic-bezier(0.4, 0, 1, 1);
  }

  .db-leave-to {
    opacity: 0;
  }

  .th,
  .tb > *,
  .tc > *,
  .sugs > *,
  .drop > *,
  .call {
    animation: words-in 0.3s 0.06s cubic-bezier(0.2, 0, 0, 1) both;
  }
}

@keyframes words-in {
  from {
    opacity: 0;
    translate: 0 3px;
  }
}
</style>
