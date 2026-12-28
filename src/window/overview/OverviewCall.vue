<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, provide, reactive, ref, watch, type Ref } from "vue";

import AgentMark from "../../components/AgentMark.vue";
import Collapse from "../../components/Collapse.vue";
import CommitButton from "../../components/CommitButton.vue";
import Icon from "../../components/Icon.vue";
import Markdown from "../../components/Markdown.vue";
import Spinner from "../../components/Spinner.vue";
import { agentOf } from "../../lib/agents";
import { chatSettings } from "../../lib/chat/open";
import { cardsOf, chatModel, loadChat } from "../../lib/chat/store";
import { decidingSessions, showCanvas } from "../../lib/canvas";
import { captures, connectCaptures, type CaptureView, type Mark } from "../../lib/beforeAfter";
import type { ChatAnswer, ChatPending } from "../../lib/chat/wire";
import { useBackdropClose } from "../../lib/dialog";
import { KIT } from "../../lib/hud/kit";
import { openUnfocused, useReturnFocus } from "../../lib/dialogFocus";
import { filesWindowOf, showFiles, type GitMark } from "../../lib/explorer";
import { agentKey, ago } from "../../lib/format";
import { t } from "../../lib/i18n";
import type { LapView } from "../../lib/laps";
import { messageState, useLastMessageRead } from "../../lib/lastMessage";
import { lanes, type LaneAgent } from "../../lib/overview";
import { panelMeasure, revealTab } from "../../lib/panel";
import { closeChord, composing, isMac, keys, terminalChord } from "../../lib/platform";
import { originView } from "../../lib/sessions";
import { api, board, now, panelPlace, sessions, snapshot } from "../../lib/store";
import { GROW, stillMotion } from "../../lib/slide";
import { teleportTarget } from "../../lib/teleport";
import { skipWhy } from "../../lib/terminalSend";
import { attach, fitView, giveBack, lend, lent, measure } from "../../lib/terminals";
import { partOf } from "../../lib/agentParts";
import type { Agent, Card, SessionRow } from "../../lib/types";
import { asks, reveal, reviewOnBoard, sessionTab, type Call } from "./acts";
import { shownHere, useChatAsk, useScreenAsk } from "./askCall";
import { offerTab, useBlockedOffer } from "./blocked";
import BeforeAfter from "./BeforeAfter.vue";
import BlockedOffer from "./BlockedOffer.vue";
import CallAsk from "./CallAsk.vue";
import { useEye } from "./eye";
import EyeFindings from "./EyeFindings.vue";
import SecondEye from "./SecondEye.vue";
import { useLapCall } from "./lapCall";
import { drafts, drawings, keyOf, nameBy, place, step, stepped } from "./walk";

/**
 * The call (GB, "terminali açmaya gerek kalmadan"): what a click on the Overview opens to be
 * answered or looked at, the prototype's floating tab (Gece dili: `.float`) at the top of the page,
 * with no veil over the rest, no terminal panel opened and no other page gone to. Its head names
 * what it is of and its project; its body:
 * - a session that waits on a permission or a question in one of Pitwall's tabs (acts: `bring`;
 *   any other session is brought up where it runs, never here): that prompt alone, in the call's
 *   own look (CallAsk; askCall: a chat's card from the chat's store, a terminal's dialog read off
 *   its screen), never the chat or the terminal around it. A terminal whose screen can't be read
 *   is lent from the panel instead (lib/terminals: `lend`), the keyboard on it, so that the dialog
 *   it shows is answered right here. Once the session no longer waits, the call closes (a lent tab
 *   goes back). A chat whose wait the call doesn't draw (Claude's plan, an MCP server's form, a
 *   dialog of the CLI's) is opened in the panel instead. "Put in the panel" brings the tab up
 *   there.
 * - a session whose turn finished (acts: `bring`, as Settings › Terminal says): what it last said,
 *   and Reply (R), a box whose text goes to its tab as the terminal panel's send window sends it
 *   (`send_to_tabs`), the call closing once it went; Open in the terminal (T) and Show changes. A
 *   session in no tab of Pitwall's takes no reply here: it is brought up where it runs. Opened, its
 *   turn is seen (its light on the road goes out). A command auto mode blocked, while its terminal
 *   offers to allow it, and a path its sandbox keeps closed stand under what was said with the
 *   offer's answers (1, 2; 3 denies a path), the call closing once one was allowed (BlockedOffer; a
 *   card in review's call too);
 * - a card in review: what its agent last said, the files Git sees changed in its project (the
 *   Files window's own `explorer_status`), and Move to Done, Give again (the Board's move into the
 *   agent's column), Show changes (the Files window on Source control) and the card on the Board.
 *   Opened, its session's finished turn is seen, as a finished session's is. Another agent can read
 *   what the card changed (SecondEye); what it found takes the place of the rest (EyeFindings).
 *   While its project's pages were taken before and after its work, the call is wide and shows them
 *   (BeforeAfter), what was said and the files folded under them;
 * - a lap's run: how it went and what it left (lapCall); while it goes, its state, and when its
 *   agent waits in its tab on a permission or a question, that wait under it, answered as a
 *   session's terminal dialog is (its tab, the laps' own, shown here when its screen can't be read,
 *   as the Laps page's dialog shows it: never lent to the panel).
 * While more than one waits, the head counts them and ‹ › (← →, A and D) go from one to the next in
 * the call's place (walk), a finished session whose turn is old told with what was asked of it and
 * the files changed.
 * What was said is read when asked and held here only. Whatever goes meanwhile (the card leaving
 * review) leaves what was shown.
 */
const props = defineProps<{ call: Call; page: HTMLElement | null; lap: LapView | null; elsewhere: boolean }>();
const emit = defineEmits<{ close: [] }>();

const dialog = ref<HTMLDialogElement | null>(null);
/** Where a popup of what the call shows goes: inside the call, since `<body>` draws behind a
 * modal dialog. */
const pops = ref<HTMLElement | null>(null);
provide(teleportTarget, () => pops.value);
useReturnFocus();
/** Come in the place of the call before it: it stands there at once, with no entrance. */
const instant = stepped.value;
stepped.value = false;

/* ---------- where it stands: the top of the page, centred over it ---------- */

const WIDTH = 620;
/** What a card's second look found (EyeFindings) takes more. */
const EYE_WIDTH = 760;
/** That shows in place of what was said. */
const eyeShown = ref(false);
/** With a card's pages from before and after its work: two pictures side by side. */
const WIDE = 980;
const TOP = 84;
/** The room kept free round it, at the window's edges. */
const EDGE = 16;
const BOTTOM = 24;
/** A terminal body's height, at most. */
const TERM = 380;

const at = ref({ left: 0, top: TOP, width: WIDTH });

/** A card in review's pages as they were taken before and after its work (BeforeAfter), kept as
 * last seen while the call is up: they go with the card once it is done. */
const pictures = ref<CaptureView | null>(null);
/** The marks drawn on them, while the calls are up. */
const drawnOf = keyOf(props.call);
const drawn = reactive(drawings.get(drawnOf) ?? new Map<string, Mark[]>());
drawings.set(drawnOf, drawn);
connectCaptures();
watch(
  () => (props.call.kind === "review" ? captures.value.find((each) => props.call.kind === "review" && each.card === props.call.card) : undefined),
  (found) => {
    if (found) pictures.value = found;
    // Let go before the later ones came (the project takes none any more).
    else if (pictures.value?.taking || pictures.value?.waiting) pictures.value = null;
  },
  { immediate: true },
);
/** What its agent said and the files changed, folded under the pictures. */
const more = ref(false);
/** The user folds it: it eases. Folded by the pictures' coming, it goes with the call's own ease. */
const folding = ref(false);
function fold(): void {
  folding.value = true;
  more.value = !more.value;
}

/** Its place, from the page's own box (right of the sidebar, under the window's top). */
function locate(): void {
  const box = props.page?.getBoundingClientRect() ?? { left: 0, top: 0, width: window.innerWidth };
  const width = Math.min(eyeShown.value ? EYE_WIDTH : pictures.value ? WIDE : WIDTH, window.innerWidth - 2 * EDGE);
  const left = Math.min(Math.max(box.left + box.width / 2 - width / 2, EDGE), window.innerWidth - EDGE - width);
  at.value = { left: Math.round(left), top: Math.round(box.top + TOP), width };
}

const placeStyle = computed(() => ({ left: `${at.value.left}px`, top: `${at.value.top}px`, width: `${at.value.width}px`, "--call-top": `${at.value.top}px` }));

/** A terminal body's height: `TERM`, or what the window leaves under the head. */
const termHeight = (): number => Math.max(120, Math.min(TERM, window.innerHeight - at.value.top - BOTTOM - 2 - 36));

const pageObserver = new ResizeObserver(locate);
watch(
  pictures,
  (found, before) => {
    if (!found !== !before) locate();
  },
);
watch(
  () => props.page,
  (el, old) => {
    if (old) pageObserver.unobserve(old);
    if (el) pageObserver.observe(el);
    locate();
  },
  { immediate: true },
);

/* ---------- its coming and going ---------- */

const LEAVE_MS = 200;
const still = (): boolean => matchMedia("(prefers-reduced-motion: reduce)").matches;
const leaving = ref(false);
let leaveTimer: number | undefined;

/** It fades out, then the dialog closes (its close event lets the page drop it). */
function dismiss(): void {
  const el = dialog.value;
  if (!el?.open || leaving.value) return;
  if (still()) return el.close();
  leaving.value = true;
  // The kit's pane fades with its words (it draws it; the CSS fade is the glass's).
  if (KIT.gl) KIT.fade(el, 0, LEAVE_MS / 1000);
  leaveTimer = window.setTimeout(() => el.close(), LEAVE_MS);
}

const backdrop = useBackdropClose(dialog, dismiss);

/* ---------- what the call is of ---------- */

/** The card as last seen on the board: kept when it leaves it. */
const card = ref<Card | null>(null);
const liveCard = computed(() => {
  const asked = props.call;
  return asked.kind === "review" ? ((board.value ?? []).find((each) => each.id === asked.card) ?? null) : null;
});
watch(
  liveCard,
  (found) => {
    if (found) card.value = found;
  },
  { immediate: true },
);

const sessionId = computed(() => (props.call.kind === "session" || props.call.kind === "finished" ? props.call.session : props.call.kind === "review" ? (card.value?.session ?? null) : null));
const path = computed(() => (props.call.kind === "session" || props.call.kind === "finished" ? props.call.path : props.call.kind === "review" ? (card.value?.path ?? null) : null));

/** The session's row as last seen in the sessions' list: kept when it leaves it. */
const row = ref<SessionRow | null>(null);
watch(
  () => (sessionId.value ? ((sessions.value?.sessions ?? []).find((each) => each.id === sessionId.value) ?? null) : null),
  (found) => {
    if (found) row.value = found;
  },
  { immediate: true },
);

/** The session as its lane has it now. */
const laneAgent = computed<LaneAgent | null>(() => {
  const id = sessionId.value;
  if (!id) return null;
  return lanes.value.find((lane) => lane.path === path.value)?.agents.find((each) => each.session === id) ?? null;
});

const agent = computed<Agent>(() => laneAgent.value?.agent ?? row.value?.agent ?? agentOf(card.value?.start?.agent));

const projectName = computed(() => {
  if (props.call.kind === "lap") return props.lap ? (props.lap.project ?? props.lap.folder) : "";
  return panelPlace(path.value)?.name ?? row.value?.project ?? "";
});

/** A card's title; a lap's name; a session's name, else the card it was given, else its project's. */
const title = computed(() => {
  if (props.call.kind === "lap") return props.lap?.name ?? t("laps.title");
  if (props.call.kind === "review") return card.value?.title ?? projectName.value;
  const given = sessionId.value ? (board.value ?? []).find((each) => each.session === sessionId.value && each.column !== "done") : undefined;
  return row.value?.title ?? given?.title ?? projectName.value;
});

/* ---------- a session that waits: its tab, or its chat's card ---------- */

/** The Pitwall tab the session runs in, while it is open. */
const tab = computed(() => ((props.call.kind === "session" || props.call.kind === "finished") && sessionId.value ? sessionTab(sessionId.value) : null));

/** It still waits on an answer, as its lane says it (else its row). */
const waits = computed(() => {
  if (laneAgent.value) return asks(laneAgent.value.state);
  const r = row.value;
  return !!r && r.phase === "waiting" && asks(r.turn?.kind);
});

/** A chat's model, for a chat's tab: what waits on the user is in it. */
const chat = computed(() => (tab.value?.kind === "chat" ? chatModel(tab.value.id) : null));
/** The chat's first card waiting on the user, those its turn waits for first (a later one comes up once it is answered). */
const chatAsk = computed<ChatPending | null>(() => (chat.value ? (cardsOf(chat.value)[0] ?? null) : null));
/** A chat's wait the call doesn't draw, opened in the panel: Claude's plan (a screen of its own in
 * the chat), an MCP server's form, a dialog of the CLI's, a request its rows couldn't show whole. */
const chatElsewhere = computed(() => {
  const request = chatAsk.value?.request;
  return !!request && (request.subtype !== "can_use_tool" || !shownHere(request));
});
/** The chat has been read, so that what waits in it is known. */
const chatRead = ref(false);
/** A card of the chat's was shown here: once none is left, it was answered. */
const chatAsked = ref(false);
watch(
  chatAsk,
  (pending) => {
    if (pending && !chatElsewhere.value) chatAsked.value = true;
  },
  { immediate: true },
);

/** The tab in the terminal panel, the call closed: the dock, and a wait the call can't draw. */
function toPanel(): void {
  const view = tab.value;
  if (held !== null) giveBack(held);
  held = null;
  heldIn = null;
  if (view?.kind === "chat") revealTab(view.path, view.id);
  else if (sessionId.value && path.value) reveal(path.value, sessionId.value);
  dismiss();
}

/** The cards whose answer is on its way (a second click waits for the first). */
const answering = new Set<string>();

/** A chat's card answered, as the chat answers it (ChatView: `answer`). */
async function answerChat(pending: ChatPending, given: ChatAnswer): Promise<void> {
  const view = tab.value;
  if (!view || answering.has(pending.requestId)) return;
  answering.add(pending.requestId);
  error.value = "";
  try {
    await api.chatAnswer(view.id, pending.requestId, given);
    const model = chatModel(view.id);
    model.pending = model.pending.filter((each) => each.requestId !== pending.requestId);
  } catch (failure) {
    error.value = String(failure);
    void loadChat(view.id, true);
  } finally {
    answering.delete(pending.requestId);
  }
}

/** A chat's card, in the call's own look. */
const chatSource = useChatAsk({
  pending: () => (chatElsewhere.value ? null : chatAsk.value),
  path: () => tab.value?.path ?? path.value ?? "",
  answer: answerChat,
});

/** The tool the session waits to use, as the hook names it (never its input). */
const waitTool = computed(() => laneAgent.value?.tool ?? row.value?.tool ?? null);
/** The session waits on a question, not a permission. */
const waitsQuestion = computed(() => (laneAgent.value?.state ?? row.value?.turn?.kind) === "asking" || waitTool.value === "AskUserQuestion");

/** A terminal's dialog, read off its screen; Claude's plan (the plan itself above its choices) is
 * left to the terminal. */
const screenSource = useScreenAsk({
  id: () => (props.call.kind === "session" && tab.value && tab.value.kind !== "chat" && waitTool.value !== "ExitPlanMode" ? tab.value.id : null),
  agent: () => agent.value,
  tool: () => waitTool.value,
  question: () => waitsQuestion.value,
});

/** What the call shows of the wait, and where its answers go. */
const asking = computed(() => (tab.value?.kind === "chat" ? chatSource : screenSource));

// Answered: the session no longer waits (a chat: its card shown here is gone), the tab goes back,
// the call closes. A chat whose wait the call doesn't draw, or one with no card to draw while it
// still waits, opens in the panel instead.
watch(
  () => {
    if (props.call.kind !== "session") return "open";
    if (!tab.value) return "gone";
    // A terminal's: also once the answer given here took its dialog off the screen (Codex still
    // counts a permission as waiting while the command it allowed runs).
    if (tab.value.kind !== "chat") return waits.value && !screenSource.taken.value ? "open" : "gone";
    if (!chatRead.value) return "open";
    if (chatElsewhere.value) return "panel";
    if (chatAsk.value) return "open";
    return !chatAsked.value && waits.value ? "panel" : "gone";
  },
  (now) => {
    if (now === "gone") {
      if (held !== null) giveBack(held);
      held = null;
      dismiss();
    } else if (now === "panel") toPanel();
  },
);

/* ---------- a lap's run ---------- */

/** The size of the call's terminal body, measured off-screen: a lap's tab is seen at it. */
function termSize(): { cols: number; rows: number } | null {
  const probe = document.createElement("div");
  // Less the call's border and the screen's padding (`.screen`).
  probe.style.cssText = `position: fixed; left: -10000px; top: 0; width: ${Math.max(at.value.width - 2 - 14, 80)}px; height: ${Math.max(termHeight() - 16, 40)}px; visibility: hidden`;
  document.body.appendChild(probe);
  try {
    return measure(probe);
  } catch {
    return null;
  } finally {
    probe.remove();
  }
}

const lapRun = reactive(
  useLapCall({
    run: () => (props.call.kind === "lap" ? props.call.run : null),
    lap: () => props.lap,
    elsewhere: () => props.elsewhere,
    close: dismiss,
    size: termSize,
  }),
);

/** The run waits in its tab, which the call holds: what it waits on shows under its state. */
const lapAsks = computed(() => props.call.kind === "lap" && lapRun.waits && lapRun.tab !== null);

/** Its dialog, read off the tab's screen as a session's terminal's is; Claude's plan is left to
 * the terminal. */
const lapScreen = useScreenAsk({
  id: () => (lapAsks.value && lapRun.tool !== "ExitPlanMode" ? lapRun.tab : null),
  agent: () => lapRun.waiter,
  tool: () => lapRun.tool,
  question: () => lapRun.question,
  size: termSize,
});

// Answered, from here (its dialog off the screen) or in its terminal shown here (the run no longer
// waits): the call closes, the run going on. A run that ended meanwhile stays, its result read.
const lapShown = ref(false);
watch(lapAsks, (on) => {
  if (on) lapShown.value = true;
});
watch(
  () => lapShown.value && lapRun.going && (lapScreen.taken.value || !lapRun.waits),
  (done) => {
    if (done) dismiss();
  },
);

/* ---------- the bodies ---------- */

/** What a session waits on in the call's own look, its terminal lent when its screen can't be
 * read (or shows Claude's plan), or what was said (a lap's: how its run went, or what it waits on
 * in its tab, its terminal shown when its screen can't be read). */
const body = computed<"terminal" | "ask" | "said">(() => {
  if (props.call.kind === "lap") return lapAsks.value && (lapRun.tool === "ExitPlanMode" || lapScreen.lost.value) ? "terminal" : "said";
  if (props.call.kind !== "session") return "said";
  if (tab.value?.kind === "chat") return "ask";
  return waitTool.value === "ExitPlanMode" || screenSource.lost.value ? "terminal" : "ask";
});

/** What the agent last said of a card in review or a finished session: asked again as its state
 * moves. */
const { text: said, read } = useLastMessageRead(
  () => (props.call.kind === "review" || props.call.kind === "finished" ? sessionId.value : null),
  () => (row.value ? messageState(row.value, now.value) : `${laneAgent.value?.state ?? ""} ${laneAgent.value?.since ?? ""} ${card.value?.movedAt ?? ""}`),
);

/** Its turn finished a while ago: what was asked of it is told again over what it said, and the
 * files changed are listed, so that the thread is picked up here. As the call opened: one that
 * grows old meanwhile stays as it is. */
const OLD_MS = 15 * 60_000;
const old = ref(props.call.kind === "finished" && now.value - (props.call.at ?? now.value) > OLD_MS);
const request = ref<string | null>(null);
if (old.value && props.call.kind === "finished") {
  api.lastRequest(props.call.session).then(
    (text) => (request.value = text),
    () => undefined,
  );
}

/** The files Git sees changed in a card's project (an old finished session's too), as the Files window reads them; none: no list. */
const changes = ref<GitMark[] | null>(null);
const FILES_SHOWN = 8;
watch(
  () => (props.call.kind === "review" || old.value ? path.value : null),
  (where) => {
    changes.value = null;
    if (!where) return;
    api
      .explorerStatus(where)
      .then((list) => {
        if (path.value !== where) return;
        changes.value = (list ?? []).filter((each) => each.mark !== "I").sort((a, b) => a.path.localeCompare(b.path));
      })
      .catch(() => undefined);
  },
  { immediate: true },
);
const filesShown = computed(() => (changes.value ?? []).slice(0, FILES_SHOWN));
const filesMore = computed(() => Math.max(0, (changes.value?.length ?? 0) - FILES_SHOWN));
const TONE: Record<GitMark["mark"], string> = { M: "mod", R: "mod", A: "new", U: "new", D: "del", "!": "del", I: "" };

/* ---------- the tab, lent ---------- */

const host = ref<HTMLElement | null>(null);
/** The tab this call holds, until it is given back, and where it put it. */
let held: number | null = null;
let heldIn: HTMLElement | null = null;

/** The user was typing in the call's own field when its screen turned unreadable: the tab lent in
 * its place doesn't take the keyboard, or the next keys meant for that field would answer the
 * terminal's dialog (a digit picks a choice there). */
let typingInAsk = false;
watch(
  () => screenSource.lost.value || lapScreen.lost.value,
  (now) => {
    const active = document.activeElement;
    typingInAsk = now && !!active?.matches("input, textarea") && !!dialog.value?.querySelector(".cask")?.contains(active);
  },
  { flush: "sync" },
);

/** A waiting session's terminal tab lent into the body, any other given back. */
function lendTab(): void {
  const view = body.value === "terminal" && !leaving.value ? tab.value : null;
  const id = view?.id ?? null;
  if (held !== null && held !== id) {
    giveBack(held);
    held = null;
    heldIn = null;
  }
  if (!view || !dialog.value?.open || !host.value) return;
  if (held === view.id && lent.value === view.id && heldIn === host.value) return;
  // Stepped to, the keyboard stays with the call: the next A or D would be typed into the tab.
  lend(view.id, host.value, !typingInAsk && !instant);
  typingInAsk = false;
  held = view.id;
  heldIn = host.value;
}

watch([body, () => tab.value?.id ?? null, host], lendTab, { flush: "post" });

/** Where a lap's tab is shown, while it is: in the body, as the Laps page's dialog shows it
 * (`attach`), the laps' own and never lent to the panel. */
let lapIn: HTMLElement | null = null;

/** A lap's tab whose screen can't be read (or shows Claude's plan) into the body, the keyboard on
 * it, but for one stepped to (`lendTab`). */
function showLapTab(): void {
  const id = body.value === "terminal" && props.call.kind === "lap" && !leaving.value ? lapRun.tab : null;
  if (id === null || !dialog.value?.open || !host.value) {
    lapIn = null;
    return;
  }
  if (lapIn === host.value) return;
  attach(id, host.value, true, !typingInAsk && !instant);
  typingInAsk = false;
  lapIn = host.value;
}

watch([body, () => lapRun.tab, host], showLapTab, { flush: "post" });

const observer = new ResizeObserver(() => {
  if (held !== null) fitView(held);
  else if (lapIn && lapRun.tab !== null) fitView(lapRun.tab);
});
watch(
  host,
  (el, old) => {
    if (old) observer.unobserve(old);
    if (el) observer.observe(el);
  },
  { flush: "post" },
);

onMounted(() => {
  window.addEventListener("resize", locate);
  locate();
  openUnfocused(dialog.value);
  // The ask came up with the call (a chat read already): the keyboard back on it.
  dialog.value?.querySelector<HTMLElement>(".cask")?.focus({ preventScroll: true });
  lendTab();
  if (replying.value) fit(true);
  lapRun.start();
  const view = tab.value;
  if (props.call.kind === "session" && view?.kind === "chat") {
    void loadChat(view.id).finally(() => {
      chatRead.value = true;
    });
  }
  // Read here: its finished turn is seen, as a look at its tab sees it; a card in review's session
  // too, or its light would stay on the road after the card went to Done.
  const seen = props.call.kind === "finished" || props.call.kind === "review" ? sessionId.value : null;
  if (seen) void api.markSessionSeen(seen).catch(() => undefined);
});

onBeforeUnmount(() => {
  window.removeEventListener("resize", locate);
  window.clearTimeout(leaveTimer);
  pageObserver.disconnect();
  observer.disconnect();
  if (held !== null) giveBack(held);
  held = null;
});

/* ---------- the keys ---------- */

/** ⌘W closes the call and nothing behind it; ⌘T takes no keyboard to the panel while it is up. A
 * finished session's: R opens its reply box, T its terminal, while no field has the keyboard; 1 and
 * 2 allow what auto mode blocked or a path its sandbox keeps closed, 3 denies that path, while that
 * shows (a card in review's call too). */
function onKey(event: KeyboardEvent): void {
  if (closeChord(event)) {
    event.preventDefault();
    if (!event.repeat) dismiss();
  } else if (terminalChord(event) && event.code === "KeyT") {
    event.preventDefault();
    event.stopPropagation();
  } else if (walks(event)) {
    event.preventDefault();
    step(event.key === "ArrowLeft" || event.key.toLowerCase() === "a" ? -1 : 1);
  } else if ((props.call.kind === "finished" || blocked.value) && !event.metaKey && !event.ctrlKey && !event.altKey && !event.repeat && !(event.target instanceof Element && event.target.closest("input, textarea"))) {
    const key = event.key.toLowerCase();
    // Never while a second look's findings show in its place: what isn't on screen isn't allowed.
    if (blocked.value && !(eyeShown.value && eye.answered) && (key === "1" || key === "2" || key === "3")) {
      event.preventDefault();
      allow(key === "1" ? "once" : key === "2" ? "always" : "deny");
    } else if (props.call.kind !== "finished") return;
    else if (key === "r" && canReply.value) {
      event.preventDefault();
      openReply();
    } else if (key === "t") {
      event.preventDefault();
      toPanel();
    }
  }
}

/** ← → (A, D) go to the call before and after, where the keys aren't a field's or a menu's: the
 * prompt's own arrows (a form's questions) are taken before they come here. */
function walks(event: KeyboardEvent): boolean {
  if (place.value.count < 2 || event.metaKey || event.ctrlKey || event.altKey || event.shiftKey || composing(event)) return false;
  if (event.target instanceof Element && event.target.closest("input, textarea, [role='menu']")) return false;
  return event.key === "ArrowLeft" || event.key === "ArrowRight" || event.key === "a" || event.key === "d" || event.key === "A" || event.key === "D";
}

/** The key that opened the call (the radio's Return), still held: its repeats reach nothing, where
 * in the terminal they would answer the dialog shown there. Let go once a key comes up. */
let opening = true;
function onKeyFirst(event: KeyboardEvent): void {
  // A new press: no key that opened it is held (a call opened by a click had none).
  if (!event.repeat) opening = false;
  else if (opening) {
    event.preventDefault();
    event.stopPropagation();
  }
}

function letGo(): void {
  opening = false;
}

/** Esc is the prompt's (a permission's "No", Claude's interrupt) while the terminal or the chat's
 * card has the keyboard; in a finished session's reply box it closes the box (what is typed kept
 * while the call is up); elsewhere it closes the call, fading as a click outside does. */
function onCancel(event: Event): void {
  event.preventDefault();
  const active = document.activeElement;
  if (active && dialog.value?.querySelector(".screen, .ask")?.contains(active)) return;
  if (replying.value && active && replyField.value === active) {
    replying.value = false;
    dialog.value?.focus({ preventScroll: true });
    return;
  }
  // A mark's note: Esc leaves the field, not the marks with the call.
  if (active?.matches(".ba .note input")) {
    dialog.value?.focus({ preventScroll: true });
    return;
  }
  dismiss();
}

/* ---------- a finished session: what it said, and a reply ---------- */

/** When its turn finished, as the click saw it (its turn is seen once the call opens). */
const finishedAt = computed(() => (props.call.kind === "finished" ? (props.call.at ?? row.value?.turn?.at ?? null) : null));

/** Where it runs, as the Sessions page names it, when that isn't one of Pitwall's tabs. */
const runsIn = computed(() => {
  const r = row.value;
  if (tab.value || !r) return null;
  return originView(r.origin, r.project, snapshot.value?.settings.editor, r.agent).long;
});

/** A reply goes to its tab: one of Pitwall's, its agent's (a terminal or a chat), not an
 * administrator's. */
const canReply = computed(() => {
  const view = tab.value;
  return props.call.kind === "finished" && !!view && view.kind !== "shell" && !view.elevated;
});

const draftOf = keyOf(props.call);
const draft = ref(drafts.get(draftOf) ?? "");
const replying = ref(!!draft.value);
watch(draft, (text) => void (text ? drafts.set(draftOf, text) : drafts.delete(draftOf)), { flush: "sync" });
const sendingReply = ref(false);
const replyField = ref<HTMLTextAreaElement | null>(null);

/** The chat's send key (Settings › Terminal › Sohbet): Return, or ⌘Return with Return a new line. */
const sendsWithMod = computed(() => chatSettings.value.sendKey === "mod-enter");
const sendKeys = computed(() => keys(sendsWithMod.value ? "mod+Enter" : "Enter"));

/** The field grows and shrinks with its lines, to a few, then scrolls; smoothly, from where it
 * stands, as the chat's composer does (the user's word, 6 Dec: it grew "pat diye"); `still`, it
 * takes its height at once (the box opening, which eases in round it: Collapse). */
function fit(still = false): void {
  const el = replyField.value;
  if (!el) return;
  const from = el.offsetHeight;
  el.style.transition = "none";
  el.style.height = "auto";
  const to = Math.min(el.scrollHeight, 140);
  el.style.height = `${still ? to : from}px`;
  void el.offsetHeight;
  el.style.transition = "";
  if (!still && to !== from) el.style.height = `${to}px`;
}

function openReply(): void {
  if (!canReply.value) return;
  replying.value = true;
  void nextTick(() => {
    fit(true);
    replyField.value?.focus({ preventScroll: true });
  });
}

function replyKeys(event: KeyboardEvent): void {
  if (event.key !== "Enter" || composing(event)) return;
  const mod = isMac ? event.metaKey : event.ctrlKey;
  const sends = sendsWithMod.value ? mod && !event.shiftKey && !event.altKey : !event.shiftKey && !event.altKey;
  if (!sends) return;
  event.preventDefault();
  void sendReply();
}

/** A paste as the core gives an agent one (core/send.rs: `pasted`), control characters out. */
function pasted(text: string): string {
  const clean = text.replace(/\r\n?/g, "\n").replace(/[\u0000-\u0009\u000b-\u001f\u007f]/g, "");
  return `\u001b[200~${clean.replace(/\n/g, "\r")}\u001b[201~`;
}

/** The reply to its tab, as the send window sends it (`send_to_tabs`: a paste and its Return, a
 * chat's next message; nothing to an agent that shows a dialog), the call closing once it went. A
 * tab whose session rests is typed into as a key would be: the rest wakes it and hands it the text
 * once it is up (core/rest.rs). Left out, the reason shows and the text stays. */
async function sendReply(): Promise<void> {
  if (await say(draft.value.trim(), sendingReply)) draft.value = "";
}

async function say(text: string, going: Ref<boolean>): Promise<boolean> {
  const view = tab.value;
  if (!view || !text || sendingReply.value || committing.value) return false;
  going.value = true;
  error.value = "";
  try {
    if (view.rest) {
      await api.writeTerminal(view.id, pasted(text));
      await new Promise((done) => window.setTimeout(done, 60));
      await api.writeTerminal(view.id, "\r");
    } else {
      const [result] = await api.sendToTabs([view.id], text);
      if (result?.skipped) {
        error.value = skipWhy(result.skipped, view.kind);
        return false;
      }
    }
    dismiss();
    return true;
  } catch (failure) {
    error.value = String(failure);
    return false;
  } finally {
    going.value = false;
  }
}

/* ---------- its changes: committed by its agent, told so from here (CommitButton) ---------- */

const committing = ref(false);

function commitSay(text: string): void {
  void say(text, committing);
}

/** A longer sentence into the reply box, before what is typed there already, to be read and sent. */
function draftSay(text: string): void {
  draft.value = draft.value.trim() ? `${text}\n${draft.value}` : text;
  openReply();
}

/** Its work is done (its pull request open, nothing left to commit): its tab closes with the call. */
function closeTab(): void {
  const view = tab.value;
  if (!view) return;
  dismiss();
  void api.closeTerminal(view.id);
}

/** The canvas its session put up, while it waits for the user's decisions. */
const canvas = computed(() => (props.call.kind === "finished" && sessionId.value ? (decidingSessions.value.get(sessionId.value) ?? null) : null));
function openCanvas(): void {
  if (!canvas.value) return;
  showCanvas(canvas.value.id);
  dismiss();
}

/* ---------- what auto mode blocked, a path the sandbox keeps closed: answered from here ---------- */

const {
  offer: blocked,
  sent: allowing,
  taken: allowed,
  allow,
} = useBlockedOffer(() => ((props.call.kind === "finished" || props.call.kind === "review") && partOf(agent.value).blockedOffer ? offerTab(sessionId.value) : null));

// Allowed: the offer is off its screen and a new turn under way.
watch(allowed, (now) => {
  if (now) dismiss();
});

/* ---------- a card's buttons ---------- */

const busy = ref<"done" | "again" | null>(null);
const error = ref("");

/** Move to Done: the card to Done, as the Board's move does. */
async function toDone(): Promise<void> {
  const c = liveCard.value;
  if (!c || busy.value) return;
  busy.value = "done";
  error.value = "";
  try {
    await api.boardMove(c.id, "done", 0);
    dismiss();
  } catch (failure) {
    error.value = String(failure);
  } finally {
    busy.value = null;
  }
}

/** Give again: as the Board gives a card in review back, moved into its agent's column (its
 * session goes on: the core follows one that still runs and opens one that has ended again). */
async function giveAgain(): Promise<void> {
  const c = liveCard.value;
  if (!c || busy.value) return;
  busy.value = "again";
  error.value = "";
  try {
    await api.boardGive(c.id, "continue", panelMeasure.size());
    dismiss();
  } catch (failure) {
    error.value = String(failure);
  } finally {
    busy.value = null;
  }
}

/** Show changes: the project's Files window, on its Source control tab. */
function showChanges(): void {
  const where = path.value;
  if (!where) return;
  showFiles(where);
  const win = filesWindowOf(where);
  if (win) win.side = "scm";
  dismiss();
}

function onBoard(): void {
  const c = liveCard.value ?? card.value;
  if (c) reviewOnBoard(c);
}

const inReview = computed(() => liveCard.value?.column === "review");
const listed = computed(() => !!path.value && !!snapshot.value?.projects.some((each) => each.path === path.value));

/* ---------- a card's second look ("İkinci göz") ---------- */

const eye = useEye(
  () => (props.call.kind === "review" ? (liveCard.value ?? card.value) : null),
  () => agent.value,
);
/** It can be read: its card is in review and an agent that reads is on. */
const eyeReads = computed(() => props.call.kind === "review" && inReview.value && listed.value && eye.readers.length > 0);

// What was found and not dealt with yet is what the call opens on; so is a look that ends while it
// is up.
watch(
  () => (eye.known ? (eye.answered?.at ?? 0) : null),
  (found, before) => {
    if (found === null) return;
    if (!found) eyeShown.value = false;
    // Not over marks being drawn on the pages' pictures: its line says that there are findings.
    else if ([...drawn.values()].some((marks) => marks.length)) return;
    else if (typeof before === "number" || (!eye.answered?.sent && !eye.stale)) eyeShown.value = true;
  },
  { immediate: true },
);
watch(eyeShown, locate, { flush: "sync" });

/* ---------- its size, as what it shows changes ---------- */

/** What a card's call shows, as far as its size goes: another view of it (its last word, the
 * pictures, the findings), a look that begins or ends, a line more. */
const shape = computed(() => {
  if (props.call.kind !== "review") return "";
  const { answered, record, view } = eye;
  return JSON.stringify([
    [eyeShown.value && !!answered, !!pictures.value, read.value, said.value.length, filesShown.value.length, inReview.value, error.value],
    [eye.known, eyeReads.value, !!eye.going, eye.reader, eye.base, eye.lowWeek, eye.told, eye.error, eye.stale, eye.ended],
    [answered?.at, answered?.sent?.at, record?.failed?.at, view?.skipped, view?.held, view?.unsent],
  ]);
});
/** What fills it right after it opened just stands there. */
const FILLED_MS = 300;
const opened = performance.now();

type Box = { left: string; width: string; height: string };
let was: Box | null = null;
let growing: Animation | null = null;
function box(el: HTMLElement): Box {
  const { left, width, height } = getComputedStyle(el);
  return { left, width, height };
}
watch(
  shape,
  () => {
    const el = dialog.value;
    was = el?.open && !leaving.value && !stillMotion() && performance.now() - opened > FILLED_MS ? box(el) : null;
  },
  { flush: "pre" },
);
// It eases from the size it had to the new one, what it shows laid out for the new one from the
// first frame, so that no line breaks anew on the way.
watch(
  shape,
  () => {
    const el = dialog.value;
    const from = was;
    was = null;
    if (!el?.open) return;
    growing?.cancel();
    growing = null;
    delete el.dataset.growing;
    // What had the keyboard went with the view: the call's own keys go on.
    if (document.activeElement === document.body) el.focus({ preventScroll: true });
    const body = el.querySelector<HTMLElement>(":scope > .fbody");
    const to = box(el);
    if (!from || !body || (["left", "width", "height"] as const).every((side) => Math.abs(parseFloat(from[side]) - parseFloat(to[side])) < 0.5)) return;
    const { width, height } = getComputedStyle(body);
    el.style.setProperty("--body-width", width);
    el.style.setProperty("--body-height", height);
    const mine = el.animate([from, to], GROW);
    // Another view of it: it comes in as the edges open.
    if (from.width !== to.width) body.animate([{ opacity: 0.2 }, { opacity: 1 }], { duration: GROW.duration, easing: "cubic-bezier(0.2, 0.8, 0.2, 1)" });
    const rest = (): void => {
      if (growing !== mine) return;
      growing = null;
      delete el.dataset.growing;
    };
    mine.onfinish = rest;
    mine.oncancel = rest;
    growing = mine;
    el.dataset.growing = "";
  },
  { flush: "post" },
);
</script>

<template>
  <dialog
    ref="dialog"
    data-hroot="dialog"
    data-h="pane"
    data-cut="10 10 10 10"
    :data-hwhole="instant ? '' : undefined"
    :class="['call-float', { leaving, instant }]"
    :style="placeStyle"
    :aria-label="title"
    @close="emit('close')"
    @cancel="onCancel"
    @keydown.capture="onKeyFirst"
    @keydown="onKey"
    @keyup.capture="letGo"
    @pointerdown="backdrop.down"
    @click="backdrop.click"
  >
    <div class="fhd">
      <AgentMark v-if="call.kind === 'session' || call.kind === 'finished'" :agent="agent" :size="12" />
      <Icon v-else :name="eyeShown ? 'eye' : call.kind === 'review' ? 'board' : 'laps'" :size="12" class="fic" />
      <span v-if="eyeShown" class="feye">{{ t("secondEye.title") }}</span>
      <span class="fnm">{{ title }}</span>
      <span v-if="projectName && projectName !== title" class="fpj">{{ projectName }}</span>
      <span class="sp"></span>
      <span v-if="place.count > 1" class="walk">
        <button type="button" class="ib" data-h="btn" data-quiet :aria-label="t('overview.call.prev', { name: nameBy(-1) })" :title="t('overview.call.prev', { name: nameBy(-1) })" @click="step(-1)"><Icon name="chevron" :size="12" class="back" /></button>
        <span class="count" aria-live="polite">{{ place.at }} / {{ place.count }}</span>
        <button type="button" class="ib" data-h="btn" data-quiet :aria-label="t('overview.call.next', { name: nameBy(1) })" :title="t('overview.call.next', { name: nameBy(1) })" @click="step(1)"><Icon name="chevron" :size="12" /></button>
      </span>
      <button v-if="(call.kind === 'session' || call.kind === 'finished') && tab" type="button" class="ib" data-h="btn" data-quiet :aria-label="t('overview.call.dock')" :title="t('overview.call.dock')" @click="toPanel">
        <Icon name="panel-dock" :size="13" />
      </button>
      <button type="button" class="ib" data-h="btn" data-quiet :aria-label="t('common.close')" :title="t('common.close')" @click="dismiss">
        <Icon name="close" :size="13" />
      </button>
    </div>

    <!-- A waiting session's terminal whose screen can't be read, lent from the panel while it shows
         here (a lap's run: its own tab, the laps'): its dialog. -->
    <div v-if="body === 'terminal'" class="fterm" :style="{ height: `${termHeight()}px` }">
      <div class="screen">
        <div ref="host" class="viewport"></div>
      </div>
    </div>

    <!-- What the session waits on, in the call's own look: neither the chat nor the terminal. -->
    <div v-else-if="body === 'ask'" class="fbody ask">
      <CallAsk
        v-if="asking.ask.value"
        :key="asking.ask.value.id"
        :ask="asking.ask.value"
        :sent="asking.sent.value"
        :agent="agent"
        @pick="asking.pick"
        @toggle="asking.toggle"
        @submit="asking.submit"
        @esc="asking.esc"
        @go="asking.go"
        @words="asking.words"
      />
      <p v-else class="loading"><Spinner :size="13" /></p>
      <p v-if="error" class="ferr" role="alert">{{ error }}</p>
    </div>

    <!-- A session whose turn finished: what it last said (read when the call opens and as its state
         moves, held here only), Reply (its box, the text to its tab), its terminal and the changes. -->
    <div v-else-if="call.kind === 'finished'" class="fbody">
      <template v-if="old && request">
        <div class="said-h">{{ t("overview.call.asked") }}</div>
        <p class="asked selectable">{{ request }}</p>
        <i class="arule" data-h="rule" aria-hidden="true"></i>
      </template>
      <div class="said-top">
        <span class="said-h">{{ t(agentKey("overview.call.saidHead", agent)) }}</span>
        <span v-if="finishedAt !== null" class="when">{{ t("overview.call.finishedAgo", { ago: ago(finishedAt, now) }) }}</span>
      </div>
      <p v-if="!read && !said" class="loading"><Spinner :size="13" /></p>
      <div v-else-if="said" class="said selectable"><Markdown :text="said" /></div>
      <p v-else class="hint">{{ t(agentKey("overview.call.saidNone", agent)) }}</p>

      <Collapse :show="!!blocked"><BlockedOffer v-if="blocked" :offer="blocked" :sent="allowing" @allow="allow" /></Collapse>

      <div v-if="filesShown.length" class="files">
        <div v-for="file in filesShown" :key="file.path" class="fr" :title="file.path">
          <span :class="['fk', TONE[file.mark]]">{{ file.mark }}</span><span class="fp">{{ file.path }}</span>
        </div>
        <div v-if="filesMore" class="fr more">{{ t("overview.call.moreFiles", { count: filesMore }) }}</div>
      </div>

      <div v-if="canvas" class="canvas-strip">
        <Icon name="layout" :size="12" />
        <span>{{ t(canvas.questions ? "overview.call.canvas" : "overview.call.canvasNote", { count: canvas.questions }) }}</span>
        <button type="button" class="mb" data-h="btn" :data-tone="agent" data-canvases @click="openCanvas">{{ t("canvas.open") }}</button>
      </div>

      <!-- The box eases open and shut, never jumping in (the user's word, 6 Dec). -->
      <Collapse :show="replying">
        <div class="reply" data-h="field" @click="replyField?.focus()">
          <textarea
            ref="replyField"
            v-model="draft"
            class="rfield"
            rows="1"
            spellcheck="false"
            :placeholder="t(agentKey('overview.call.replyPlaceholder', agent))"
            :aria-label="t(agentKey('overview.call.replyPlaceholder', agent))"
            :disabled="sendingReply"
            @input="fit()"
            @keydown="replyKeys"
          ></textarea>
          <button type="button" class="rsend" data-h="btn" :data-tone="agent" :disabled="!draft.trim() || sendingReply" :aria-busy="sendingReply" @click.stop="sendReply">
            <Spinner v-if="sendingReply" :size="11" />{{ t("terminal.send.send") }}<kbd>{{ sendKeys }}</kbd>
          </button>
        </div>
      </Collapse>

      <div class="facts">
        <button v-if="canReply && !replying" type="button" class="mb cl" data-h="btn" :data-tone="agent" @click="openReply">
          <Icon name="enter" :size="11" />{{ t("overview.call.reply") }}
        </button>
        <button v-if="tab" type="button" class="mb" data-h="btn" @click="toPanel"><Icon name="terminal" :size="11" />{{ t("overview.call.toTerminal") }}</button>
        <button v-else type="button" class="mb" data-h="btn" :title="t('sessions.action.bringUpTitle')" @click="toPanel"><Icon name="external" :size="11" />{{ t("sessions.action.bringUp") }}</button>
        <button type="button" class="mb" data-h="btn" :disabled="!listed" @click="showChanges"><Icon name="source-control" :size="11" />{{ t("overview.call.changes") }}</button>
        <CommitButton v-if="canReply && tab" :path="path" :session="sessionId" :closes="!tab.pinned" :busy="committing" @say="commitSay" @draft="draftSay" @close="closeTab" />
        <span class="sp"></span>
        <span v-if="runsIn" class="keys where">{{ runsIn }}</span>
        <span v-else-if="replying" class="keys"><kbd>{{ keys("Escape") }}</kbd> {{ t("overview.call.keyBack") }}</span>
      </div>
      <p v-if="error" class="ferr" role="alert">{{ error }}</p>
    </div>

    <!-- A lap's run: how it went and what it left; while it goes, its state, and what its agent
         waits on in its tab, in the call's own look (a session's terminal dialog's). -->
    <div v-else-if="call.kind === 'lap'" class="fbody">
      <template v-if="lapRun.going">
        <div class="said-h">{{ lapRun.label }}</div>
        <div v-if="lapAsks" class="lask ask">
          <CallAsk
            v-if="lapScreen.ask.value"
            :key="lapScreen.ask.value.id"
            :ask="lapScreen.ask.value"
            :sent="lapScreen.sent.value"
            :headed="false"
            :agent="lapRun.agent ?? 'claude'"
            @pick="lapScreen.pick"
            @toggle="lapScreen.toggle"
            @submit="lapScreen.submit"
            @esc="lapScreen.esc"
            @go="lapScreen.go"
            @words="lapScreen.words"
          />
          <p v-else class="loading"><Spinner :size="13" /></p>
        </div>
      </template>
      <template v-else-if="lapRun.result && lapRun.run">
        <div class="said-h">{{ lapRun.label }}</div>
        <p v-if="lapRun.gateLine || lapRun.why" class="why">{{ lapRun.gateLine ?? lapRun.why }}</p>
        <template v-if="lapRun.saidShown">
          <div v-if="lapRun.scriptShown" class="said-h sub">{{ t(agentKey("laps.result.said", lapRun.agent ?? "claude")) }}</div>
          <p v-if="lapRun.result.gone" class="hint">{{ t("laps.result.gone") }}</p>
          <div v-else-if="lapRun.said" class="said selectable"><Markdown :text="lapRun.said" /></div>
          <p v-else-if="!lapRun.why" class="hint">{{ t(agentKey("laps.result.saidNone", lapRun.agent ?? "claude")) }}</p>
        </template>
        <template v-if="lapRun.scriptShown">
          <div v-if="lapRun.saidShown" class="said-h sub">{{ t("laps.result.script") }}</div>
          <pre v-if="lapRun.lines !== null && (!lapRun.blank || lapRun.command)" class="output selectable"><span v-if="lapRun.command" class="command">{{ lapRun.command + (lapRun.blank ? "" : "\n") }}</span><template v-if="!lapRun.blank">{{ lapRun.output }}</template><span v-if="lapRun.tail" class="tail">{{ "\n\n" + lapRun.tail }}</span></pre>
          <p v-if="lapRun.lines !== null && lapRun.blank && lapRun.run.script" class="hint">{{ t("laps.result.noOutput") }}</p>
          <p v-else-if="lapRun.lines === null && lapRun.run.script" class="hint">{{ t("laps.result.outputGone") }}</p>
        </template>
        <div class="facts">
          <button type="button" class="mb" data-h="btn" :disabled="!lapRun.copyText" @click="lapRun.copy">
            <Icon :name="lapRun.copied ? 'check' : 'copy'" :size="11" />{{ t("laps.result.copy") }}
          </button>
          <button v-if="lapRun.canAgain" type="button" class="mb" data-h="btn" :disabled="lapRun.busy" :aria-busy="lapRun.busy" @click="lapRun.again">
            <Spinner v-if="lapRun.busy" :size="11" />
            <Icon v-else name="restart" :size="11" />{{ t("laps.result.again") }}
          </button>
        </div>
      </template>
      <p v-else-if="!lapRun.error" class="loading"><Spinner :size="13" /></p>
      <p v-if="lapRun.error" class="ferr" role="alert">{{ lapRun.error }}</p>
    </div>

    <!-- A card in review: what its agent last said (read when the call opens and as its state
         moves, held here only), the files changed, and what to do with it. -->
    <EyeFindings
      v-else-if="eyeShown && eye.answered"
      :eye="eye"
      :record="eye.answered"
      :path="listed ? path : null"
      :can-done="inReview && busy === null"
      :done-busy="busy === 'done'"
      :can-send="!!sessionId && inReview"
      :has-session="!!sessionId"
      :error="error"
      @back="eyeShown = false"
      @done="toDone"
      @changes="showChanges"
      @leave="dismiss"
    />
    <div v-else :class="['fbody', 'review', { wide: pictures }]" data-hfade>
      <template v-if="pictures">
        <BeforeAfter :view="pictures" :drawn="drawn" :agent="agent" :finished-at="card?.movedAt ?? pictures.beforeAt" :busy="busy === 'done'" :can-finish="inReview" :can-show-changes="listed" @sent="dismiss" @changes="showChanges" @finish="toDone" />
        <button type="button" class="fold" data-h="btn" data-ghostbtn :aria-expanded="more" @click="fold">
          <Icon name="chevron" :size="10" :class="['turn', { open: more }]" />{{ t(agentKey("overview.call.saidHead", agent)) }}
        </button>
      </template>
      <Collapse :show="!pictures || more" :fit="!pictures" :instant="!folding" class="rest">
      <p v-if="!sessionId" class="hint">{{ t("overview.call.noSession") }}</p>
      <template v-else>
        <div v-if="!pictures" class="said-h">{{ t(agentKey("overview.call.saidHead", agent)) }}</div>
        <p v-if="!read && !said" class="loading"><Spinner :size="13" /></p>
        <div v-else-if="said" class="said selectable"><Markdown :text="said" /></div>
        <p v-else class="hint">{{ t(agentKey("overview.call.saidNone", agent)) }}</p>
      </template>
      </Collapse>

      <Collapse :show="!!blocked"><BlockedOffer v-if="blocked" :offer="blocked" :sent="allowing" @allow="allow" /></Collapse>

      <Collapse :show="filesShown.length > 0 && (!pictures || more)" :instant="!folding">
        <div class="files">
          <div v-for="file in filesShown" :key="file.path" class="fr" :title="file.path">
            <span :class="['fk', TONE[file.mark]]">{{ file.mark }}</span><span class="fp">{{ file.path }}</span>
          </div>
          <div v-if="filesMore" class="fr more">{{ t("overview.call.moreFiles", { count: filesMore }) }}</div>
        </div>
      </Collapse>

      <SecondEye v-if="eyeReads" :eye="eye" @show="eyeShown = true" />

      <div class="facts">
        <button v-if="eyeReads && !eye.going" type="button" class="mb" data-h="btn" data-primary :disabled="eye.busy" :aria-busy="eye.busy" @click="eye.read">
          <Spinner v-if="eye.busy" :size="11" />
          <Icon v-else name="eye" :size="12" />{{ t(eye.answered ? "secondEye.readOnceMore" : "secondEye.read") }}
        </button>
        <button v-if="!pictures" type="button" class="mb" data-h="btn" :disabled="!listed" @click="showChanges"><Icon name="source-control" :size="11" />{{ t("overview.call.changes") }}</button>
        <button type="button" class="mb cl" data-h="btn" data-tone="claude" :disabled="!inReview || !listed || busy !== null" :aria-busy="busy === 'again'" @click="giveAgain">
          <Spinner v-if="busy === 'again'" :size="11" />{{ t("board.giveAgain") }}
        </button>
        <span class="ends">
          <button type="button" class="flink" data-h="btn" data-ghostbtn :disabled="!card" @click="onBoard">{{ t("overview.call.onBoard") }}</button>
          <button v-if="!pictures" type="button" class="mb rn" data-h="btn" data-tone="run" :disabled="!inReview || busy !== null" :aria-busy="busy === 'done'" @click="toDone">
            <Spinner v-if="busy === 'done'" :size="11" />
            <Icon v-else name="check" :size="11" />{{ t("overview.call.toDone") }}
          </button>
        </span>
      </div>
      <p v-if="error" class="ferr" role="alert">{{ error }}</p>
    </div>

    <!-- A popup of what the call shows, over the call and taking clicks. -->
    <div ref="pops" class="pops"></div>
  </dialog>
</template>

<style scoped>
/* The prototype's floating tab (Gece dili: `.float`), at the top of the page and centred over it
   (`locate`). Its blur is a layer of its own under the content rather than the dialog's own
   `backdrop-filter`, which would make the dialog the frame of a chat's popups placed on the window
   (`position: fixed`), and they would open in the wrong place (styles/night.css: `.night-glass`). */
.call-float {
  --fl-bg: rgba(9, 11, 14, 0.94);
  --fl-line: #2f343d;
  --fl-shadow: 0 30px 80px rgba(0, 0, 0, 0.7);
  --fl-head: #101216;
  --fl-head-line: #23262d;
  --fl-ink: #e6e8eb;
  --fl-project: #80868f;
  --fl-label: #7f8794;
  --fl-files: #aab0ba;
  --fl-ib: #9aa0aa;
  --fl-ib-hover: #262a33;
  --fl-ib-hover-ink: #fff;
  --fl-code: rgba(255, 255, 255, 0.07);
  --fl-cmd: rgba(255, 255, 255, 0.035);
  --fl-cmd-line: rgba(255, 255, 255, 0.07);
  --fl-row-hover: rgba(255, 255, 255, 0.04);
  --fl-row-on: rgba(255, 255, 255, 0.06);
  --fl-row-ring: rgba(255, 255, 255, 0.13);
  --fl-key: rgba(255, 255, 255, 0.07);
  --fl-box: rgba(255, 255, 255, 0.3);
  --fl-send: rgba(255, 255, 255, 0.05);
  --fl-send-hover: rgba(255, 255, 255, 0.1);
  --fl-send-line: rgba(255, 255, 255, 0.1);
  --fl-blur: blur(24px) saturate(1.2);
  position: fixed;
  inset: auto;
  margin: 0;
  padding: 0;
  max-width: none;
  max-height: calc(100vh - var(--call-top, 84px) - 24px);
  display: flex;
  flex-direction: column;
  overflow: hidden;
  isolation: isolate;
  border: 1px solid var(--fl-line);
  border-radius: 12px;
  background: var(--fl-bg);
  box-shadow: var(--fl-shadow);
  color: var(--fl-ink);
  font-family: var(--font);
  animation:
    call-fade 0.25s ease backwards,
    call-rise 0.35s cubic-bezier(0.2, 0.9, 0.2, 1) backwards;
}

.call-float::before {
  content: "";
  position: absolute;
  inset: 0;
  z-index: -1;
  border-radius: inherit;
  -webkit-backdrop-filter: var(--fl-blur);
  backdrop-filter: var(--fl-blur);
  pointer-events: none;
}

.call-float.leaving {
  pointer-events: none;
  animation:
    call-fade-out 0.18s ease forwards,
    call-sink 0.2s ease forwards;
}

/* No veil: the page behind stays as it is (the user's word, 28 Nov: "siyah overlaya gerek yok").
   The backdrop is still there, clear, for a click outside to close the call. */
.call-float::backdrop {
  background: transparent;
}

/* The light theme: frosted white glass. */
:root[data-theme="light"] .call-float {
  --fl-bg: rgba(255, 255, 255, 0.84);
  --fl-line: var(--line-dialog);
  --fl-shadow: 0 24px 64px rgba(15, 17, 20, 0.18), inset 0 1px 0 rgba(255, 255, 255, 0.7);
  --fl-head: rgba(246, 247, 249, 0.82);
  --fl-head-line: var(--line);
  --fl-ink: var(--text);
  --fl-project: var(--text-faint);
  --fl-label: var(--text-subtle);
  --fl-files: var(--text-muted);
  --fl-ib: var(--text-muted);
  --fl-ib-hover: var(--bg-icon-hover);
  --fl-ib-hover-ink: var(--text-strong);
  --fl-code: rgba(15, 17, 20, 0.06);
  --fl-cmd: rgba(15, 17, 20, 0.035);
  --fl-cmd-line: rgba(15, 17, 20, 0.08);
  --fl-row-hover: rgba(15, 17, 20, 0.04);
  --fl-row-on: rgba(15, 17, 20, 0.06);
  --fl-row-ring: rgba(15, 17, 20, 0.13);
  --fl-key: rgba(15, 17, 20, 0.06);
  --fl-box: rgba(15, 17, 20, 0.3);
  --fl-send: rgba(255, 255, 255, 0.8);
  --fl-send-hover: #fff;
  --fl-send-line: var(--line-strong);
  --fl-blur: blur(28px) saturate(1.4);
}

@keyframes call-fade {
  from {
    opacity: 0;
  }
}

@keyframes call-rise {
  from {
    transform: translateY(-8px) scale(0.985);
  }
}

@keyframes call-fade-out {
  to {
    opacity: 0;
  }
}

@keyframes call-sink {
  to {
    transform: translateY(-8px) scale(0.985);
  }
}

@media (prefers-reduced-motion: reduce) {
  .call-float {
    animation: none;
  }
}

.call-float.instant:not(.leaving) {
  animation: none;
}

/* The HUD kit draws the pane (lib/hud: its glass, rim and cut, and its birth for the entrance); the
   CSS glass keeps the look above. */
:root.h-gl .call-float,
:root.h-gl .call-float.leaving {
  border-color: transparent;
  border-radius: 0;
  background: transparent;
  box-shadow: none;
  animation: none;
}

:root.h-gl .call-float::before {
  -webkit-backdrop-filter: none;
  backdrop-filter: none;
}

:root.h-gl .call-float .fhd {
  background: transparent;
}

:root.h-gl .call-float .mb,
:root.h-gl .call-float .mb:hover:not(:disabled),
:root.h-gl .call-float .ib:hover:not(:disabled) {
  border-color: transparent;
  background: transparent;
}

/* A finished session's reply: its box is the kit's field, its Send the kit's button in its agent's
   tone, as Reply was. */
:root.h-gl .call-float .reply,
:root.h-gl .call-float .reply:focus-within,
:root.h-gl .call-float .rsend,
:root.h-gl .call-float .rsend:hover:not(:disabled) {
  border-color: transparent;
  border-radius: 0;
  background: transparent;
}

:root.h-gl .call-float .rsend[data-tone="claude"] {
  color: var(--claude-text);
}

:root.h-gl .call-float .rsend[data-tone="codex"] {
  color: var(--codex-text);
}
:root.h-gl .call-float .rsend[data-tone="antigravity"] {
  color: var(--antigravity-text);
}

/* The card on the Board: the kit's ghost button, its plate as wide as the buttons' beside it. */
:root.h-gl .call-float .flink {
  height: 24px;
  padding: 0 9px;
}

:root.h-gl .call-float .flink:hover:not(:disabled) {
  color: var(--fl-ink);
  text-decoration: none;
}

:root.h-gl .call-float .rsend kbd {
  color: inherit;
  opacity: 0.7;
}

/* ---------- the head ---------- */

.fhd {
  height: 36px;
  flex-shrink: 0;
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 0 8px 0 14px;
  border-bottom: 1px solid var(--fl-head-line);
  background: var(--fl-head);
  font-size: 12.5px;
  color: var(--fl-ink);
}

.fic {
  flex-shrink: 0;
}

.fnm {
  min-width: 0;
  max-width: 360px;
  font-weight: 500;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

/* The second look's head: what it is, then the card's title, fainter. */
.feye {
  flex-shrink: 0;
  font-weight: 600;
}

.feye + .fnm {
  font-weight: 400;
  color: var(--fl-project);
}

.fpj {
  min-width: 0;
  flex-shrink: 1;
  font-family: var(--font-mono);
  font-size: 11.5px;
  color: var(--fl-project);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.sp {
  flex: 1 1 auto;
}

.ib {
  width: 24px;
  height: 24px;
  flex-shrink: 0;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  padding: 0;
  border: 0;
  border-radius: 6px;
  background: transparent;
  color: var(--fl-ib);
  cursor: pointer;
}

.ib:hover:not(:disabled) {
  background: var(--fl-ib-hover);
  color: var(--fl-ib-hover-ink);
}

.ib:disabled {
  opacity: 0.45;
  cursor: default;
}

/* Where the call stands among what waits, between its two arrows. */
.walk {
  flex-shrink: 0;
  display: inline-flex;
  align-items: center;
  margin-right: 8px;
}

.walk .count {
  padding: 0 4px;
  font-family: var(--font-mono);
  font-size: 12px;
  color: var(--fl-ink);
  white-space: nowrap;
}

.walk .back {
  transform: rotate(180deg);
}

/* ---------- the bodies ---------- */

.fbody {
  flex: 0 1 auto;
  min-height: 0;
  display: flex;
  flex-direction: column;
  padding: 14px 18px 16px;
  font-size: 12.5px;
  line-height: 1.62;
  overflow: hidden;
}

.said-h {
  flex-shrink: 0;
  font-size: 10.5px;
  font-weight: 600;
  letter-spacing: 0.1em;
  text-transform: uppercase;
  color: var(--fl-label);
}

/* What was asked of an old turn, over what it said: a few lines, in faint letters. */
.asked {
  flex-shrink: 0;
  margin: 6px 0 0;
  display: -webkit-box;
  -webkit-box-orient: vertical;
  -webkit-line-clamp: 3;
  overflow: hidden;
  color: var(--fl-label);
  white-space: pre-line;
  overflow-wrap: anywhere;
}

.arule {
  flex-shrink: 0;
  height: 1px;
  margin: 12px 0;
  background: var(--fl-head-line);
}

:root.h-gl .call-float .arule {
  background: transparent;
}

/* A canvas its session put up, waiting for decisions. */
.canvas-strip {
  flex-shrink: 0;
  display: flex;
  align-items: center;
  gap: 8px;
  margin-top: 12px;
  color: var(--fl-files);
}

.canvas-strip .mb {
  margin-left: auto;
}

.said-h.sub {
  margin-top: 14px;
}

/* What a lap's run waits on, under its state. */
.lask {
  flex: 0 1 auto;
  min-height: 0;
  display: flex;
  flex-direction: column;
  margin-top: 14px;
}

.said {
  flex: 0 1 auto;
  min-height: 0;
  margin-top: 6px;
  overflow-y: auto;
}

.said :deep(.md) {
  font-size: 13px;
  line-height: 1.6;
  color: var(--fl-ink);
}

.said :deep(.md code) {
  padding: 0 4px;
  border-radius: 3px;
  background: var(--fl-code);
}

.hint,
.why {
  margin: 8px 0 0;
  font-size: 12.5px;
  line-height: 1.5;
  color: var(--fl-label);
}

.why {
  color: var(--fl-files);
}

.fbody > .hint:first-child,
.rest .hint:first-child {
  margin-top: 0;
}

/* A card's pages from before and after: taller than the window at times, the whole scrolls. */
.fbody.wide {
  overflow-y: auto;
}

.fold {
  align-self: flex-start;
  flex-shrink: 0;
  height: 24px;
  display: inline-flex;
  align-items: center;
  gap: 6px;
  margin: 10px 0 0;
  padding: 0 8px;
  border: 0;
  background: transparent;
  color: var(--fl-label);
  font: inherit;
  font-size: 12px;
}

.fold:hover {
  color: var(--fl-ink);
}

.fold .turn {
  transition: transform 0.2s ease;
}

.fold .turn.open {
  transform: rotate(90deg);
}

.loading {
  margin: 0;
  display: flex;
  justify-content: center;
  padding: 18px 0 6px;
  color: var(--fl-label);
}

.ferr {
  margin: 10px 0 0;
  font-size: 12px;
  line-height: 1.45;
  color: var(--crash-text);
}

/* The files Git sees changed: its mark, then the path, as the prototype lists them. */
.files {
  flex-shrink: 0;
  margin-top: 12px;
  display: flex;
  flex-direction: column;
  gap: 2px;
  font-family: var(--font-mono);
  font-size: 12px;
  line-height: 1.62;
  color: var(--fl-files);
}

.fr {
  display: flex;
  min-width: 0;
  white-space: nowrap;
}

.fr.more {
  padding-left: 18px;
  color: var(--fl-label);
}

.fp {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
}

.fk {
  flex-shrink: 0;
  width: 18px;
  font-weight: 600;
}

.fk.mod {
  color: var(--warn);
}

.fk.new {
  color: var(--run);
}

.fk.del {
  color: var(--crash);
}

/* A script's kept output, as a terminal's screen looks. */
.output {
  flex: 0 1 auto;
  min-height: 0;
  margin: 6px 0 0;
  padding: 10px 12px;
  border: 1px solid var(--line-inset);
  border-radius: 8px;
  background: var(--bg-log);
  font-family: var(--font-mono);
  font-size: 12px;
  line-height: 1.5;
  color: var(--text-log);
  white-space: pre-wrap;
  overflow-wrap: anywhere;
  overflow-y: auto;
}

.output .command {
  color: var(--text-faint);
}

.output .tail {
  color: var(--text-faint);
}

/* ---------- the actions ---------- */

.facts {
  flex-shrink: 0;
  display: flex;
  align-items: center;
  gap: 6px;
  margin-top: 14px;
}

/* A card's: where a language leaves them no room beside the others, the last two go under them. */
.facts:has(> .ends) {
  flex-wrap: wrap;
}

.ends {
  display: flex;
  align-items: center;
  gap: 6px;
  margin-left: auto;
}

.mb {
  height: 24px;
  flex-shrink: 0;
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding: 0 9px;
  border: 1px solid rgba(255, 255, 255, 0.1);
  border-radius: 6px;
  background: rgba(255, 255, 255, 0.05);
  color: #d7dae0;
  font: inherit;
  font-size: 12px;
  white-space: nowrap;
  cursor: pointer;
}

.mb:hover:not(:disabled) {
  background: rgba(255, 255, 255, 0.1);
  color: #fff;
}

.mb.cl {
  border-color: rgba(240, 136, 62, 0.35);
  background: rgba(240, 136, 62, 0.13);
  color: var(--claude-text);
}

.mb.cl:hover:not(:disabled) {
  background: rgba(240, 136, 62, 0.22);
  color: var(--claude-text);
}

.mb.rn {
  border-color: rgba(115, 201, 145, 0.3);
  background: rgba(115, 201, 145, 0.1);
  color: var(--run-text);
}

.mb.rn:hover:not(:disabled) {
  background: rgba(115, 201, 145, 0.18);
  color: var(--run-text);
}

.mb:disabled {
  opacity: 0.5;
  cursor: default;
}

:root[data-theme="light"] .mb {
  border-color: var(--line-strong);
  background: rgba(255, 255, 255, 0.8);
  color: var(--text-soft);
}

:root[data-theme="light"] .mb:hover:not(:disabled) {
  background: #fff;
  color: var(--text-strong);
}

:root[data-theme="light"] .mb.cl {
  border-color: rgba(234, 88, 12, 0.3);
  background: rgba(234, 88, 12, 0.08);
  color: var(--claude-text);
}

:root[data-theme="light"] .mb.cl:hover:not(:disabled) {
  background: rgba(234, 88, 12, 0.14);
}

:root[data-theme="light"] .mb.rn {
  border-color: rgba(22, 163, 74, 0.28);
  background: rgba(22, 163, 74, 0.07);
  color: var(--run-text);
}

:root[data-theme="light"] .mb.rn:hover:not(:disabled) {
  background: rgba(22, 163, 74, 0.13);
}

/* The card on the Board: a word, not a button among the three. */
.flink {
  padding: 0 2px;
  border: 0;
  background: transparent;
  color: var(--fl-label);
  font: inherit;
  font-size: 12px;
  cursor: pointer;
}

.flink:hover:not(:disabled) {
  color: var(--fl-ink);
  text-decoration: underline;
  text-underline-offset: 2px;
}

.flink:disabled {
  opacity: 0.5;
  cursor: default;
}

/* ---------- a finished session: its head line, the reply box, the keys ---------- */
.said-top {
  flex-shrink: 0;
  display: flex;
  align-items: baseline;
  gap: 10px;
}
.said-top .when {
  margin-left: auto;
  font-size: 11.5px;
  color: var(--fl-label);
  white-space: nowrap;
}
/* The reply box's and a blocked command's room (Collapse) keeps its height while what it said is squeezed in a full call:
   while it eases it clips, and a flex item that clips would be shrunk with it. */
.fbody > :deep(.collapse) {
  flex-shrink: 0;
}
/* But what a card's agent said, which is squeezed itself and scrolls; in a low window, where that
   would leave it a line or two, it keeps a few and the whole body scrolls too. */
.fbody > :deep(.collapse.fit) {
  flex-shrink: 1;
}
@media (max-height: 760px) {
  .fbody.review {
    overflow-y: auto;
  }
  .fbody.review > :deep(.collapse.fit) {
    flex-shrink: 0;
  }
  .collapse.fit .said {
    max-height: 170px;
  }
}
/* On its way to a new size (`shape`): what it shows stands as it will, the edges open round it. */
.call-float[data-growing] > .fbody {
  flex: none;
  align-self: center;
  width: var(--body-width);
  height: var(--body-height);
}
/* A kit field: its height is its lines', not the kit's one row (hud.css), and without the kit it
   keeps its own frame, no ring of the kit's within it. */
.reply {
  flex-shrink: 0;
  height: auto;
  margin-top: 14px;
  display: flex;
  align-items: flex-end;
  gap: 8px;
  padding: 6px 6px 6px 12px;
  border: 1px solid var(--fl-send-line);
  border-radius: 8px;
  background: var(--fl-cmd);
  box-shadow: none;
  cursor: text;
}
.reply:focus-within {
  border-color: var(--fl-row-ring);
  background: var(--fl-row-on);
}
.rfield {
  flex: 1 1 auto;
  min-width: 0;
  min-height: 26px;
  max-height: 140px;
  margin: 0;
  padding: 3px 0;
  border: 0;
  outline: none;
  resize: none;
  background: transparent;
  color: var(--fl-ink);
  font: inherit;
  font-size: 13px;
  line-height: 1.5;
  -webkit-user-select: text;
  user-select: text;
  transition: height 0.2s cubic-bezier(0.2, 0.8, 0.2, 1);
}
@media (prefers-reduced-motion: reduce) {
  .rfield {
    transition: none;
  }
}
.rfield::placeholder {
  color: var(--fl-label);
}
.rsend {
  height: 26px;
  flex-shrink: 0;
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 0 10px;
  border: 1px solid var(--fl-send-line);
  border-radius: 7px;
  background: var(--fl-send);
  box-shadow: none;
  color: var(--fl-ink);
  font: inherit;
  font-size: 12px;
  white-space: nowrap;
  cursor: pointer;
}
.rsend:hover:not(:disabled) {
  background: var(--fl-send-hover);
}
.rsend:disabled {
  opacity: 0.45;
  cursor: default;
}
.rsend kbd {
  font: inherit;
  font-size: 11px;
  color: var(--fl-label);
}
.keys {
  min-width: 0;
  font-size: 11.5px;
  color: var(--fl-label);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.keys kbd {
  padding: 0 4px;
  border-radius: 4px;
  background: var(--fl-key);
  color: var(--fl-files);
  font: inherit;
}
.keys.where {
  flex-shrink: 1;
}

/* ---------- a waiting session's terminal: the head sits on it ---------- */

.fterm {
  flex: 0 0 auto;
  min-height: 0;
  display: flex;
}

/* As the panel draws one (TerminalPanel: `.screen`, `.viewport`). */
.screen {
  position: relative;
  flex: 1 1 auto;
  min-width: 0;
  min-height: 0;
  display: flex;
  padding: 8px 4px 8px 10px;
  background: var(--bg-log);
  overflow: clip;
}

.viewport {
  position: relative;
  flex: 1 1 auto;
  min-width: 0;
  min-height: 0;
  overflow: clip;
}

.viewport :deep(.terminal-host),
.viewport :deep(.xterm) {
  height: 100%;
}

/* xterm paints its scroll area black; below the last row it would show as a strip. */
.viewport :deep(.xterm-viewport) {
  background-color: var(--bg-log) !important;
}

/* Takes no room: what lands in it is placed on the window. */
.pops {
  position: absolute;
  top: 0;
  left: 0;
  width: 0;
  height: 0;
}
</style>
