<script lang="ts">
import { shallowReactive } from "vue";

/** Where a conversation scrolled away from its end was left: the turn at the view's top (its key)
 * and how far above that top the turn begins. By the chat's own state, in memory only; a view
 * shown again draws from that turn on and stands where it stood. */
const places = new WeakMap<object, { key: string; offset: number }>();
/** What a chat just opened from another says over its composer, by its id, until its view takes it. */
const opening = shallowReactive(new Map<number, string>());
</script>

<script setup lang="ts">
import { computed, inject, nextTick, onBeforeUnmount, onMounted, provide, ref, shallowRef, watch } from "vue";

import AgentMark from "../../components/AgentMark.vue";
import ClaudeDot from "../../components/ClaudeDot.vue";
import Collapse from "../../components/Collapse.vue";
import CommitButton from "../../components/CommitButton.vue";
import Icon from "../../components/Icon.vue";
import Spinner from "../../components/Spinner.vue";
import type { Shot } from "../../lib/cardImages";
import { ChatFind } from "../../lib/chat/find";
import { startChat } from "../../lib/chat/open";
import {
  askBack,
  askedBack,
  blocks,
  cardsOf,
  chainBefore,
  chainNow,
  chatModel,
  chatSettings,
  contextFor,
  draftFor,
  dropQueued,
  editHeld,
  holdQueued,
  keepInDraft,
  limitClosed,
  limitKey,
  loadChat,
  loadOlder,
  markUsed,
  noteControl,
  registerComposer,
  releaseHeld,
  type ChangeEntry,
  type DetailTab,
  type ChatEntry,
  type CommandEntry,
  type TaskEntry,
  type UserEntry,
} from "../../lib/chat/store";
import { parseCommand, skillNames } from "../../lib/chat/commands";
import { noteInfo, takeHandOff } from "../../lib/chat/draft";
import { draftOf, newKey, outgoing, scrub } from "../../lib/chat/composer";
import { EXAMPLES_MOST, chatExamples, keepFirstExamples, setExamples } from "../../lib/chat/examples";
import { planTitle, startsIn } from "../../lib/chat/plan";
import { CHAT_PLAN, CHAT_ROW, refusedAnswer, type ChatDialogOpen, type ChatMessageRef, type ComposerApi, type PlanMode, type TerminalRef } from "../../lib/chat/ui";
import type { ChatAnswer, ChatControl, ChatOutgoing, ChatPending } from "../../lib/chat/wire";
import { language, t } from "../../lib/i18n";
import { useNativeMenu, type MenuEntry } from "../../lib/nativeMenu";
import { PANEL_FOLDED, PANEL_HELD, revealTab } from "../../lib/panel";
import { composing, enterKey } from "../../lib/platform";
import { api, snapshot, visible } from "../../lib/store";
import { KIT } from "../../lib/hud/kit";
import { canLift } from "../../lib/hud/lift";
import { FIND_LIMIT, findOptions, finds, hostChat, type ChatHost } from "../../lib/terminals";
import { partOf } from "../../lib/agentParts";
import { typedWords } from "../../lib/deltaAsk";
import type { TerminalView } from "../../lib/types";
import ImageLightbox from "../board/ImageLightbox.vue";
import TerminalFind from "../TerminalFind.vue";
import ChatCard from "./ChatCard.vue";
import ChatIcon from "./ChatIcon.vue";
import ChatLongText from "./ChatLongText.vue";
import ChatTurn, { type Turn } from "./ChatTurn.vue";
import Composer from "./Composer.vue";
import CrewStrip from "./CrewStrip.vue";
import DetailCard from "./DetailCard.vue";
import PlanScreen from "./PlanScreen.vue";
import PlanStart from "./PlanStart.vue";
import { chatAgent } from "../../lib/chat/agent";
import ChatDialogHost from "./dialogs/ChatDialogHost.vue";
import TodoList from "./TodoList.vue";
import ToEndButton from "./ToEndButton.vue";
import { agentKey } from "../../lib/format";

/**
 * A chat tab (docs/SOHBET.md, TS3), where a terminal tab draws its xterm: the conversation on the
 * left with the composer at its foot (the cards waiting on the user over it), and over them all
 * the status line, whose buttons open Görevler, Değişiklikler and Komutlar in a card. It has no
 * PTY: the panel only gives it the keyboard (lib/terminals: `hostChat`).
 */
const props = defineProps<{ view: TerminalView }>();
const emit = defineEmits<{ settings: [] }>();

const id = computed(() => props.view.id);
const path = computed(() => props.view.path);
const model = computed(() => chatModel(props.view.id));
const settings = chatSettings;
const ui = computed(() => model.value.ui);
/** The panel collapsed or easing (lib/panel): the way to the end, in the top layer, stays down. */
const panelHeld = inject(PANEL_HELD, null);
/** The panel folded to its tab row (lib/panel): the card over the line shuts. */
const panelFolded = inject(PANEL_FOLDED, null);

const root = ref<HTMLElement | null>(null);
const scroller = ref<HTMLElement | null>(null);
const thread = ref<HTMLElement | null>(null);
/** Over the thread, the fraction of a pixel that makes the conversation a whole number of pixels
 * high (`evenOut`). */
const leadBox = ref<HTMLElement | null>(null);
const composer = ref<(InstanceType<typeof Composer> & ComposerApi) | null>(null);

/* ---------- reading the chat ---------- */

onMounted(() => void loadChat(id.value, model.value.loaded));
// Back from out of sight (the window hidden): what came meanwhile is read from the last frame.
watch(visible, (shown) => {
  if (shown) void loadChat(id.value, true);
});

const session = computed(() => model.value.session ?? props.view.chat?.session ?? null);
/** Claude's chat, or Codex's (its app server behind the core's shim). */
const agent = computed(() => chatAgent(props.view));

// Bookmarks are the session's (message uuids in Pitwall's own file, no text).
watch(
  session,
  (now) => {
    if (!now) return;
    void api
      .chatBookmarks(now)
      .then((list) => (model.value.bookmarks = new Set(list)))
      .catch(() => undefined);
  },
  { immediate: true },
);

/* ---------- the turns ---------- */

const all = computed<ChatEntry[]>(() => [...model.value.history, ...model.value.entries]);

const turns = computed<Turn[]>(() => {
  const out: Turn[] = [];
  let current: Turn | null = null;
  for (const entry of all.value) {
    if (entry.kind === "user") {
      current = { key: entry.key, user: entry, items: [], last: false };
      out.push(current);
    } else {
      if (!current) {
        current = { key: `lead-${entry.key}`, user: null, items: [], last: false };
        out.push(current);
      }
      current.items.push(entry);
    }
  }
  if (out.length) out[out.length - 1].last = true;
  return out;
});

/** A long conversation draws its latest turns; older ones come on asking (V125). */
const PAGE = 40;
const shownCount = ref(PAGE);
const hiddenTurns = computed(() => Math.max(0, turns.value.length - shownCount.value));

/* Of those, a view draws only the latest few at first and the older ones by itself right after,
   a few at a time over the top with the view held where it is: a chat's tab is drawn anew each
   time it is shown, and forty turns at once kept the window from answering for 170–200 ms
   (measured 17 Nov). `drawn` is how many of the page's turns are in the page so far; once all
   are, it is the page's own count, so a conversation that grows never loses its oldest turn to
   it. The button for what is beyond the page shows once the page is whole. */
const FIRST = 8;
const drawn = ref(FIRST);
const wanted = computed(() => Math.min(shownCount.value, turns.value.length));
const whole = computed(() => drawn.value >= wanted.value);
const shownTurns = computed(() => turns.value.slice(Math.max(0, turns.value.length - Math.min(drawn.value, shownCount.value))));

/* Turns drawn over the top push what is in view down, and go on pushing for a moment: a turn's
   Markdown comes in a little after the turn itself. So the first turn that was there is held
   where it is in the view (`held`: the turn, and how far down the conversation it begins): each
   time the conversation's height changes, the scroll position takes up what was added above it,
   before anything is painted. A view following its end is left to that. */
let held: { turn: HTMLElement; at: number; want: number | null; owed: number } | null = null;
let letGo: ReturnType<typeof setTimeout> | undefined;

/* A long message stuck at the top is cut where its turn's end would be (ChatTurn's `cut`), on the
   conversation's scroll. A move the page makes itself (a view put back where it was left, a turn
   held where it is, the end) is told as a scroll only at the next frame: for that frame the message
   stood whole over the words under it, and the band under it was masked as deep (the user's word,
   15 Dec: "proje sekmeleri arası geçişte titreme"). So such a move is followed at once by the cuts
   and the band under the stuck message (`moved`). */
const cuts = new Set<() => void>();
function moved(): void {
  for (const cut of cuts) cut();
  measureUnder();
  stickTop();
}

/** A long message's cut that changed by itself (its first size, another width): the band under the
 * stuck message is read again before the frame is drawn, once for all that changed with it. */
let resticking = false;
function restick(): void {
  if (resticking) return;
  resticking = true;
  queueMicrotask(() => {
    resticking = false;
    if (!gone) stickTop();
  });
}

function startOf(turn: HTMLElement, box: HTMLElement): number {
  return turn.getBoundingClientRect().top - box.getBoundingClientRect().top + box.scrollTop;
}

/** Holds `turn` where it is, or `want` under the view's top (a view shown again, put back where
 * it was left: its turns have no height yet to scroll to, so the place is taken as they get it,
 * until the user scrolls). A turn held already stays the one. */
function hold(turn: HTMLElement | null, want: number | null = null): void {
  const box = scroller.value;
  clearTimeout(letGo);
  letGo = undefined;
  if (held?.turn.isConnected || !box) return;
  held = turn ? { turn, at: startOf(turn, box), want, owed: 0 } : null;
}

function keepHeld(): void {
  const box = scroller.value;
  if (!held || !box) return;
  if (!held.turn.isConnected) {
    held = null;
    return;
  }
  const at = startOf(held.turn, box);
  if (!following && (held.want !== null || at !== held.at)) {
    // A scroll position is a whole number of pixels here: the part lost is owed to the next
    // move, so the steps never add up to a drift. The nearest one: WebKit drops the fraction, and
    // a view put back stood up to a pixel off its place until the older turns came over it, its
    // words then moving by that pixel.
    const to = held.want !== null ? at - held.want : box.scrollTop + at - held.at + held.owed;
    const was = box.scrollTop;
    box.scrollTop = Math.round(to);
    const lost = to - box.scrollTop;
    held.owed = held.want === null && Math.abs(lost) < 1 ? lost : 0;
    if (box.scrollTop !== was) moved();
  }
  held.at = at;
}

/* WebKit scrolls by whole pixels, and a turn is a fraction of a pixel high or more: each step of
   turns drawn over the top, each turn's Markdown coming in, moved what was in view by the fraction
   the whole took on, up to a pixel, held where it was or at the end alike, up and down a dozen
   times as a long chat came up after its tab was picked (the user's word, 15 Dec: "hala daha
   titreme oluyor sekme geçişinde"). The fraction is taken up over the thread (`leadBox`, under a
   pixel, never watched by the conversation's size observer, which it would wake again), before
   anything is put in its place by the scroll position: a view at its end has the conversation a
   whole number of pixels high, and a view holding a turn keeps that turn's fraction, so what is
   added over the view moves it by whole pixels. A view the user left elsewhere is left alone, as
   the words coming at the end would otherwise move what is read up there. */
const EVEN = 1 / 128;
let lead = 0;
const fraction = (value: number): number => value - Math.floor(value);
function evenOut(): void {
  const el = thread.value;
  const box = leadBox.value;
  const view = scroller.value;
  if (!el || !box || !view) return;
  let next: number;
  if (empty.value) next = 0;
  else if (following) {
    const height = el.getBoundingClientRect().height;
    next = Math.ceil(height - EVEN) - height;
  } else if (held?.turn.isConnected) next = fraction(lead + fraction(held.at) - fraction(startOf(held.turn, view)));
  else return;
  if (next < EVEN || next > 1 - EVEN) next = 0;
  if (Math.abs(next - lead) < EVEN) return;
  lead = next;
  box.style.height = `${next}px`;
}

/** `count` more of the page's turns drawn over the top; what is in view stays where it is. */
async function drawMore(count: number): Promise<void> {
  hold(thread.value?.querySelector<HTMLElement>(":scope > [data-turn]") ?? null);
  const next = drawn.value + count;
  drawn.value = next >= wanted.value ? shownCount.value : next;
  await nextTick();
  evenOut();
  keepHeld();
}

/** How many turns the next step draws, by what the last step took: its turns' Markdown, layout
 * and painting come after what is timed here and take a few times as long, and all of it is to
 * fit in a frame or two. */
let stride = 4;
let filler: ReturnType<typeof setTimeout> | undefined;
let filling = false;
let gone = false;

function fillSoon(delay: number): void {
  if (gone || filler !== undefined) return;
  filler = setTimeout(() => {
    filler = undefined;
    void fill();
  }, delay);
}

/** The rest of the page, step by step between frames. It waits while the user scrolls, unless the
 * top of what is drawn is near. */
async function fill(): Promise<void> {
  if (gone || filling) return;
  const box = scroller.value;
  if (!box || whole.value) return settle();
  if (Date.now() - userMoved < 200 && box.scrollTop > box.clientHeight) return fillSoon(100);
  filling = true;
  const began = performance.now();
  const count = stride;
  await drawMore(count);
  stride = Math.max(1, Math.min(6, Math.round((count * 6) / Math.max(1, performance.now() - began))));
  filling = false;
  if (whole.value) settle();
  else fillSoon(30);
}

/** Everything of the page is drawn: from here on the page's count alone says what shows, and the
 * turn held is let go once the last ones drawn have their height. */
function settle(): void {
  if (!whole.value) return;
  if (turns.value.length || model.value.loaded) drawn.value = shownCount.value;
  if (held && letGo === undefined) letGo = setTimeout(() => (held = null), 300);
}

/** Before the first paint of new turns: enough of them that the view is full and more (they are
 * measured before their Markdown is in, so they only get taller); the rest follow. */
async function cover(): Promise<void> {
  const box = scroller.value;
  if (!box || filling) return;
  filling = true;
  while (!gone && !whole.value && box.scrollHeight < box.clientHeight * 1.5) await drawMore(4);
  filling = false;
  if (whole.value) settle();
  else fillSoon(60);
}

/** The turns a search looks through: the page, and what a trim took out of it (`trimSoon`), so a
 * search finds what was drawn before the view went back to its end. */
function searchReach(): number {
  return trimmedFrom === null ? shownCount.value : Math.max(shownCount.value, turns.value.length - trimmedFrom);
}

/** The whole of that drawn for a search: step by step (`fill`), never in a single frame. */
function drawAll(): void {
  shownCount.value = searchReach();
  fillSoon(0);
}

// A turn that comes while the page still fills joins what is drawn: counted from the end, it would
// otherwise push the oldest drawn turn out, and a view scrolled up would lose its place.
watch(
  () => turns.value.length,
  (now, was) => {
    if (now > was && drawn.value < Math.min(shownCount.value, was)) drawn.value += now - was;
  },
);
// A conversation read after the view came up (a chat's first show) is drawn the same way.
watch(() => turns.value.length, () => void cover(), { flush: "post" });
onBeforeUnmount(() => {
  gone = true;
  clearTimeout(filler);
  clearTimeout(letGo);
});

/** The turns before those drawn: those held and not drawn, and those still to be asked for
 * (`older`), how many when that is known (Codex doesn't tell). */
const earlierLabel = computed(() => {
  const older = model.value.older;
  if (older && older.turns === null) return t("chat.earlierMore");
  return t("chat.earlier", { count: hiddenTurns.value + (older?.turns ?? 0) });
});

async function showEarlier(): Promise<void> {
  // Fewer held than a page: the next page of what is still before them comes first.
  if (hiddenTurns.value < PAGE && model.value.older) {
    const before = turns.value.length;
    await loadOlder(id.value);
    if (gone) return;
    // What a trim took out is counted from the conversation's start, which moved back.
    if (trimmedFrom !== null) trimmedFrom += turns.value.length - before;
  }
  if (!hiddenTurns.value) return;
  shownCount.value += PAGE;
  await drawMore(PAGE);
  settle();
}

const commandsByTool = computed(() => {
  const map = new Map<string, CommandEntry>();
  for (const command of model.value.commands) if (command.tool) map.set(command.tool, command);
  return map;
});
const runs = computed(() => {
  const map = new Map<string, CommandEntry>();
  for (const command of model.value.commands) if (command.run) map.set(command.run, command);
  return map;
});
const changesByTool = computed(() => new Map<string, ChangeEntry>(model.value.changes.map((change) => [change.tool, change])));
const tasksByTool = computed(() => {
  const map = new Map<string, TaskEntry>();
  for (const task of model.value.tasks) if (task.tool) map.set(task.tool, task);
  return map;
});

/** The cards waiting on the user, and the tool calls they are about. */
const cards = computed(() => cardsOf(model.value));
const pendingByTool = computed(() => {
  const map = new Map<string, ChatPending>();
  for (const each of cards.value) {
    const tool = (each.request as { tool_use_id?: string }).tool_use_id;
    if (each.request.subtype === "can_use_tool" && tool) map.set(tool, each);
  }
  return map;
});
const waitingTools = computed(() => new Set(pendingByTool.value.keys()));

/* ---------- Claude's plan on its own screen (PL5) ---------- */

/** The first card waiting, when it is Claude's plan: it shows on its screen over the chat, not as a
 * card over the composer; the cards after it wait their turn. */
const planCard = computed(() => {
  const first = cards.value[0];
  return first?.request.subtype === "can_use_tool" && first.request.tool_name === "ExitPlanMode" ? first : null;
});
const planTool = computed(() => (planCard.value ? ((planCard.value.request as { tool_use_id?: string }).tool_use_id ?? null) : null));
const planText = computed(() => {
  const input = planCard.value?.request.subtype === "can_use_tool" ? planCard.value.request.input : null;
  return typeof input?.plan === "string" ? input.plan : "";
});
const planFolded = computed(() => !!planCard.value && ui.value.planFolded === planCard.value.requestId);
/** An answered plan brought up from its row, to read. */
const reading = shallowRef<{ tool: string; plan: string } | null>(null);
watch(planCard, (card) => {
  if (card) reading.value = null;
});
const readingApproved = computed(() => {
  const tool = reading.value?.tool;
  const entry = tool ? all.value.find((each) => each.kind === "tool" && each.id === tool) : null;
  return entry?.kind === "tool" && !entry.denied && !!entry.result && !entry.result.error;
});
/** What the screen holds: the waiting plan, kept in the page while folded (hidden, so that it
 * opens again at once and as it was left: its place in the plan, its open field), else a plan
 * opened to read. */
const planShown = computed(() => {
  if (planCard.value && !(planFolded.value && reading.value)) return { key: planCard.value.requestId, tool: planTool.value, plan: planText.value, asking: true };
  if (reading.value) return { key: `read-${reading.value.tool}`, tool: reading.value.tool, plan: reading.value.plan, asking: false };
  return null;
});
const planVisible = computed(() => !!planShown.value && !(planShown.value.asking && planFolded.value));
// The screen covers the status line's card: it shuts as the screen opens.
watch(planVisible, (shown) => {
  if (shown) ui.value.card = null;
});

/** The bar stays under the screen while it grows out of it, and goes once the screen is whole:
 * the composer doesn't move under the screen's start. */
const planBarHeld = ref(false);
const planBarShown = computed(() => !!planCard.value && (planFolded.value || planBarHeld.value));

const planBar = ref<HTMLElement | null>(null);
const planBarSending = ref(false);
const planStartsIn = computed(() => t(startsIn(id.value, ui.value.planMode)));

/** Where the screen grows out of when it shows next: the box of the row or the bar clicked, taken
 * at the click (the bar is gone by the time the screen shows). */
let planFrom: DOMRect | null = null;

function planRow(tool: string | null | undefined): HTMLElement | null {
  return tool ? (thread.value?.querySelector<HTMLElement>(`[data-plan-row="${CSS.escape(tool)}"]`) ?? null) : null;
}

function foldPlan(): void {
  if (planCard.value) ui.value.planFolded = planCard.value.requestId;
}

function unfoldPlan(from: HTMLElement | null): void {
  planFrom = from?.getBoundingClientRect() ?? null;
  planBarHeld.value = planFolded.value;
  ui.value.planFolded = null;
}

async function startPlan(mode: PlanMode): Promise<void> {
  const card = planCard.value;
  if (!card || planBarSending.value) return;
  planBarSending.value = true;
  try {
    await answer(card, { kind: "allow", mode });
  } finally {
    planBarSending.value = false;
  }
}

provide(CHAT_PLAN, {
  open(tool, plan, from) {
    planFrom = from.getBoundingClientRect();
    if (planCard.value && planTool.value === tool) {
      planBarHeld.value = planFolded.value;
      ui.value.planFolded = null;
      return;
    }
    reading.value = { tool, plan };
  },
});

/* The screen grows out of what brought it (its row in the conversation, the bar over the
   composer; a plan that just came, its row when in sight, else the composer's place) and shrinks
   into the bar when folded, into its row when answered or closed (PL5D). Opening, its panel
   dissolves in over what brought it as its clip grows from that box to the whole, and the plan's
   words settle into it once it has most of its room; folding, the words go first, the panel
   shrinks onto the bar and dissolves into it at the end. Less motion asked of the system: it only
   fades. The animations are its own, kept to be undone when it shows again (it stays in the page
   while folded); a spinner's or a mark's are left alone. */
const reduceMotion = () => window.matchMedia("(prefers-reduced-motion: reduce)").matches;
const WHOLE = "inset(0px 0px 0px 0px round 0px)";
const planRuns = new WeakMap<Element, Animation[]>();

function clipOf(from: HTMLElement | DOMRect | null, box: DOMRect, within: DOMRect | null, radius = 8): string | null {
  if (!from) return null;
  const r = from instanceof DOMRect ? from : from.getBoundingClientRect();
  if (!r.width || !r.height) return null;
  if (within && (r.bottom <= within.top || r.top >= within.bottom)) return null;
  const top = Math.max(0, r.top - box.top);
  const right = Math.max(0, box.right - r.right);
  const bottom = Math.max(0, box.bottom - r.bottom);
  const left = Math.max(0, r.left - box.left);
  return `inset(${top}px ${right}px ${bottom}px ${left}px round ${radius}px)`;
}

/** The screen's own runs: those left from its last show or fold undone, the new ones kept. */
function planRun(screen: HTMLElement, runs: (Animation | undefined)[]): { runs: Animation[]; finished: Promise<unknown> } {
  for (const old of planRuns.get(screen) ?? []) old.cancel();
  const kept = runs.filter((run): run is Animation => !!run);
  planRuns.set(screen, kept);
  return { runs: kept, finished: Promise.all(kept.map((run) => run.finished)) };
}

function planEnter(el: Element, done: () => void): void {
  const screen = el as HTMLElement;
  const box = screen.getBoundingClientRect();
  const view = scroller.value?.getBoundingClientRect() ?? null;
  const from = planFrom;
  planFrom = null;
  // Brought up by the user (the bar, a row): it takes the keys, as when it first came.
  if (from) screen.focus({ preventScroll: true });
  const whole = () => {
    planBarHeld.value = false;
    done();
  };
  const fromBar = planBarHeld.value;
  const clip = reduceMotion() ? null : (clipOf(from, box, null, fromBar ? 10 : 8) ?? clipOf(planRow(screen.dataset.tool), box, view) ?? clipOf(footBox.value, box, null));
  const words = screen.querySelector(".ps-in") ?? undefined;
  if (!clip) {
    planRun(screen, [screen.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 150, easing: "ease-out" })]).finished.then(whole, whole);
    return;
  }
  planRun(screen, [
    screen.animate([{ clipPath: clip }, { clipPath: WHOLE }], { duration: 340, easing: "cubic-bezier(0.22, 1, 0.36, 1)" }),
    screen.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 110, easing: "linear" }),
    words?.animate([{ opacity: 0, transform: "translateY(12px)" }, { opacity: 1, transform: "none" }], { duration: 240, delay: 110, easing: "cubic-bezier(0.2, 0, 0, 1)", fill: "backwards" }),
  ]).finished.then(whole, whole);
}

function planLeave(el: Element, done: () => void): void {
  const screen = el as HTMLElement;
  const box = screen.getBoundingClientRect();
  const view = scroller.value?.getBoundingClientRect() ?? null;
  // The bar is in the page already, but its ref is set only after this render.
  const into = planFolded.value ? (footBox.value?.querySelector<HTMLElement>(".plan-bar") ?? null) : null;
  const clip = reduceMotion() ? null : (clipOf(into, box, null, 10) ?? clipOf(planRow(screen.dataset.tool), box, view));
  const words = screen.querySelector(".ps-in") ?? undefined;
  const made = !clip
    ? planRun(screen, [screen.animate([{ opacity: 1 }, { opacity: 0 }], { duration: 140, easing: "ease-in", fill: "forwards" })])
    : planRun(screen, [
        words?.animate([{ opacity: 1, transform: "none" }, { opacity: 0, transform: "translateY(8px)" }], { duration: 120, easing: "cubic-bezier(0.4, 0, 1, 1)", fill: "forwards" }),
        screen.animate([{ clipPath: WHOLE }, { clipPath: clip }], { duration: 280, easing: "cubic-bezier(0.4, 0, 0.2, 1)", fill: "forwards" }),
        screen.animate([{ opacity: 1 }, { opacity: 0 }], { duration: 90, delay: 190, easing: "linear", fill: "forwards" }),
      ]);
  // Folded, it stays in the page, hidden: what its own runs held at their end is let go once it
  // is (a show that came on the way has runs of its own, left alone).
  const gone = () => {
    done();
    for (const run of made.runs) run.cancel();
    if (planRuns.get(screen) === made.runs) planRuns.delete(screen);
  };
  made.finished.then(gone, gone);
}
/** The skills the CLI lists, drawn apart wherever a message names them. */
const skills = computed(() => skillNames(model.value.info));

const busy = computed(() => model.value.state === "running" || model.value.state === "requires_action");
/** Lines no conversation is made of: a notice (a switch's "Set model to …"). */
const QUIET = new Set<ChatEntry["kind"]>(["notice"]);
/** Nothing said yet: the welcome shows over whatever quiet lines came. */
const empty = computed(() => !all.value.some((entry) => !QUIET.has(entry.kind)) && !model.value.queued.length);

/* ---------- time going by ---------- */

const tick = ref(Date.now());
let ticker: ReturnType<typeof setInterval> | undefined;
const ticking = computed(() => busy.value || model.value.commands.some((each) => each.state === "running") || model.value.tasks.some((each) => each.state === "running"));
watch(
  ticking,
  (on) => {
    clearInterval(ticker);
    ticker = undefined;
    tick.value = Date.now();
    if (on) ticker = setInterval(() => (tick.value = Date.now()), 1000);
  },
  { immediate: true },
);
onBeforeUnmount(() => clearInterval(ticker));

// A row opened in the conversation draws a command's or a subagent's part with these.
provide(CHAT_ROW, { id, now: tick, cuts, restick });

/** The ring before the words at work: the tab's, without words of its own (the line says it). */
const WORKING = { phase: "working", text: "" } as const;

/** What Claude is at while a turn runs (V34): the words under the last turn. */
/* A yes or no of its own: every frame moves `lastFrame`, and the line is worked out again only
   when the answer changes, not at each word that streams in. */
const silent = computed(() => tick.value - model.value.lastFrame > 60_000);
/* `turn`: one of the three words a turn goes back and forth between, which share one width. */
const phase = computed(() => {
  if (!busy.value || cards.value.some(blocks)) return null;
  const m = model.value;
  const working = m.commands.some((each) => each.state === "running" && !each.background) || m.tasks.some((each) => each.state === "running" && !each.background);
  if (silent.value && !working) return { text: t("chat.status.silent"), stuck: true, turn: false };
  if (m.status === "compacting") return { text: t("chat.status.compacting"), stuck: false, turn: false };
  const last = m.entries[m.entries.length - 1];
  if (last?.kind === "thinking" && last.streaming && !last.ended) return { text: t("chat.status.thinking"), stuck: false, turn: true };
  if (last?.kind === "text" && last.streaming) return { text: t("chat.status.writing"), stuck: false, turn: true };
  if (working || (last?.kind === "tool" && !last.result)) return { text: t("chat.status.working"), stuck: false, turn: true };
  return { text: t("chat.status.thinking"), stuck: false, turn: true };
});
/** The turn's words, laid under the one shown: it takes the widest one's width. The light sweeps
 * over that width, so it goes on where it was as the words change many times a turn; words of
 * another width moved it and set it apart from the words under it. */
const turnWords = computed(() => [t("chat.status.thinking"), t("chat.status.writing"), t("chat.status.working")]);

const elapsed = computed(() => {
  const started = model.value.turnStarted;
  if (!started) return "";
  const seconds = Math.max(0, Math.round((tick.value - started) / 1000));
  return seconds < 60 ? t("chat.time.seconds", { count: seconds }) : t("chat.time.minutes", { minutes: Math.floor(seconds / 60), seconds: seconds % 60 });
});

/* ---------- following the end ---------- */

let following = true;
function atEnd(): boolean {
  const box = scroller.value;
  return !box || box.scrollHeight - box.scrollTop - box.clientHeight < 48;
}

/* Only the user's own scroll (the wheel, a key, a finger, its scroll bar held) lets the end go: the
   conversation growing moves it too (a session's earlier messages coming in, code coloured, a
   picture loaded), and a scroll event read in between used to stop the following halfway, so a
   session opened again started in its middle (the user's word, 14 Nov). */
let userMoved = 0;
let barHeld = false;
function userScrolls(): void {
  userMoved = Date.now();
  if (held) held.want = null;
  cancelTrim();
  trimSoon();
}
function pressScroller(event: PointerEvent): void {
  cancelTrim();
  // A press on the scroller itself, not on what it holds: its scroll bar.
  if (event.target !== scroller.value) return;
  barHeld = true;
  userScrolls();
  window.addEventListener(
    "pointerup",
    () => {
      barHeld = false;
      userScrolls();
    },
    { once: true },
  );
}

function onScroll(): void {
  if (atEnd()) following = true;
  else if (barHeld || Date.now() - userMoved < 800) following = false;
  ui.value.stuck = following;
  ui.value.scroll = scroller.value?.scrollTop ?? null;
  keepPlace();
  measureUnder();
  stickTop();
  // The top of what is drawn comes near while older turns are still to come: they come now.
  const box = scroller.value;
  if (box && !whole.value && box.scrollTop < box.clientHeight) {
    clearTimeout(filler);
    filler = undefined;
    void fill();
  }
  if (atEnd()) trimSoon();
  else cancelTrim();
}

// Reading direct children avoids WebKit matching :scope against the whole transcript per frame.
function turnElements(): HTMLElement[] {
  return [...(thread.value?.children ?? [])].filter((el): el is HTMLElement => el instanceof HTMLElement && el.hasAttribute("data-turn"));
}

/** The turn at the view's top, kept for the next time this chat is shown (`places`). */
function keepPlace(): void {
  const box = scroller.value;
  const list = following ? null : turnElements();
  if (!box || !list?.length) {
    places.delete(ui.value);
    return;
  }
  const edge = box.getBoundingClientRect().top;
  let low = 0;
  let high = list.length - 1;
  while (low < high) {
    const mid = (low + high) >> 1;
    if (list[mid].getBoundingClientRect().bottom > edge) high = mid;
    else low = mid + 1;
  }
  places.set(ui.value, { key: list[low].dataset.turn ?? "", offset: edge - list[low].getBoundingClientRect().top });
}

/* Which message stands stuck at the conversation's top (ChatTurn's sticky `.user`, `top: 8px`), or
   is about to: the one of the turn across that edge, and of a turn whose top is less than
   `STICK_EARLY` under it, marked `data-stuck` on the row itself; where the kit draws what scrolls
   under it is masked (`underStuck`). Told in the frame the view moves in (on its scroll,
   and as the thread's size changes), never a frame late as an observer's word comes, and a little
   before the message sticks, as WebKit moves the view in a thread of its own a frame before the
   page hears of it: else, for that frame, the words under it showed through. */
const STICK_EDGE = 8;
const STICK_EARLY = 32;
let stuckRows: HTMLElement[] = [];
function stickTop(): void {
  const box = scroller.value;
  const list = turnElements();
  const rows: HTMLElement[] = [];
  if (box && list?.length) {
    const edge = box.getBoundingClientRect().top + STICK_EDGE;
    let low = 0;
    let high = list.length - 1;
    while (low < high) {
      const mid = (low + high) >> 1;
      if (list[mid].getBoundingClientRect().bottom > edge) high = mid;
      else low = mid + 1;
    }
    for (let i = low; i < list.length && list[i].getBoundingClientRect().top < edge + STICK_EARLY; i++) {
      const row = [...list[i].children].find((el): el is HTMLElement => el instanceof HTMLElement && el.classList.contains("user"));
      if (row) rows.push(row);
    }
  }
  if (ON_KIT) underStuck(rows);
  if (rows.length === stuckRows.length && rows.every((row, i) => row === stuckRows[i])) return;
  for (const row of stuckRows) if (!rows.includes(row)) delete row.dataset.stuck;
  for (const row of rows) row.dataset.stuck = "";
  stuckRows = rows;
}

/* M1 (the user's pick, 29 Nov): where the HUD kit draws (the main window, the terminals' window:
   ChatTurn's `onKit`, which takes the message's ground away in both), the stuck message has no
   ground of its own. What scrolls under it is masked in its turn's box (ChatTurn's `.flow`,
   `data-under`) down to where the message ends (`--under`, from the box's top; a cut one's cut) and
   fades in under it, so it goes into the panel's glass there; the kit's own plates and frames in
   that box, drawn under the page where no mask reaches, are cut on the same line (`data-hfrom`: the
   kit draws each from so far under its top). A whole one faded as it went under, but a tall one
   (an error's card) was drawn over the message down from its top (the user's word, 10 Dec: "üste
   çıkma var mevcut üst mesaja"). A message about
   to stick is told too, and while the user scrolls the band reaches as much further down as the
   view last moved (`lead`): the view moves on in a thread of its own a frame before the page hears
   of it, and for that frame the words under the message's end showed through it. Once the view
   rests the band is told again without it. ChatTurn cuts a long message on the same scroll before
   this reads it (its listener captures). */
const ON_KIT = ["main", "terminals"].includes(document.documentElement.dataset.surface ?? "");
/** How far under the message what scrolls under it fades in (ChatTurn's `.flow[data-under]`). */
const UNDER_FADE = 16;
/** Where the kit's cut lies under the message's end: its soft edge (10 px) halfway down the words'. */
const UNDER_CUT = (UNDER_FADE - 10) / 2;
const LEAD_MOST = 120;
let underBoxes: HTMLElement[] = [];
let underCut = new Set<HTMLElement>();
let underTop = 0;
let underRest: ReturnType<typeof setTimeout> | undefined;
function underStuck(rows: HTMLElement[]): void {
  const box = scroller.value;
  const top = box?.scrollTop ?? 0;
  const moving = barHeld || Date.now() - userMoved < 300;
  const lead = moving ? Math.max(0, Math.min(LEAD_MOST, top - underTop)) : 0;
  underTop = top;
  clearTimeout(underRest);
  if (lead)
    underRest = setTimeout(() => {
      underTop = scroller.value?.scrollTop ?? 0;
      stickTop();
    }, 120);
  // Read first, then written: nothing is laid out twice in a frame.
  const boxes: { flow: HTMLElement; under: number }[] = [];
  const cuts: { el: HTMLElement; value: string }[] = [];
  for (const row of rows) {
    const flow = row.parentElement && [...row.parentElement.children].find((el): el is HTMLElement => el instanceof HTMLElement && el.classList.contains("flow"));
    if (!flow) continue;
    const at = row.getBoundingClientRect();
    const shown = row.dataset.cut !== undefined ? parseFloat(row.style.getPropertyValue("--show")) : NaN;
    const end = (Number.isFinite(shown) ? at.top + shown : at.bottom) + lead;
    const under = end - flow.getBoundingClientRect().top;
    if (under <= -UNDER_FADE) continue;
    boxes.push({ flow, under });
    for (const el of flow.querySelectorAll<HTMLElement>("[data-h]")) {
      const r = el.getBoundingClientRect();
      if (r.top > end + 4 * UNDER_FADE) break;
      const from = Math.round(end + UNDER_CUT - r.top);
      if (from > 0) cuts.push({ el, value: String(from) });
    }
  }
  for (const flow of underBoxes) {
    if (boxes.some((each) => each.flow === flow)) continue;
    delete flow.dataset.under;
    flow.style.removeProperty("--under");
  }
  for (const { flow, under } of boxes) {
    const value = `${under.toFixed(1)}px`;
    if (flow.style.getPropertyValue("--under") !== value) flow.style.setProperty("--under", value);
    if (flow.dataset.under === undefined) flow.dataset.under = "";
  }
  underBoxes = boxes.map((each) => each.flow);
  let changed = false;
  const cut = new Set<HTMLElement>();
  for (const { el, value } of cuts) {
    cut.add(el);
    if (el.dataset.hfrom === value) continue;
    el.dataset.hfrom = value;
    changed = true;
  }
  for (const el of underCut) {
    if (cut.has(el) || el.dataset.hfrom === undefined) continue;
    delete el.dataset.hfrom;
    changed = true;
  }
  underCut = cut;
  if (changed) KIT.dirty();
}

/** How much of the conversation lies under its bottom edge, up to the fade's height: the fade over
 * the foot shows as much of itself, so the conversation goes under the status line softly and its
 * last row, scrolled to the end, is never dimmed (the user's word, 16 Nov: "sert geçiş yok"). */
const FADE = 28;
/* Written straight onto the two elements that read it, and only when it changes: the scroller's
   mask (`--chat-fade`, registered as not inherited) and the foot's fade (`--fade`, the foot's
   `::before`). Set on the view's column and inherited, each change restyled every turn under it,
   about 45 ms in WebKit with forty turns drawn, and it changed twice each time older turns were
   drawn over the top (measured 29 Nov: the chat's tab coming up stuttered for over a second). */
let fadeShown = -1;
function measureUnder(): void {
  const box = scroller.value;
  const fade = (box ? Math.min(FADE, Math.max(0, box.scrollHeight - box.scrollTop - box.clientHeight)) : 0) / FADE;
  if (fade === fadeShown) return;
  fadeShown = fade;
  box?.style.setProperty("--chat-fade", String(fade));
  footBox.value?.style.setProperty("--fade", String(fade));
}

function toEnd(smooth = false): void {
  const box = scroller.value;
  if (!box) return;
  following = true;
  userMoved = 0;
  ui.value.stuck = true;
  // The empty chat's greeting reads from its top in a short pane.
  if (empty.value) return;
  if (smooth && !matchMedia("(prefers-reduced-motion: reduce)").matches) box.scrollTo({ top: box.scrollHeight, behavior: "smooth" });
  else pin(box);
}

/* The view put at its end at once. WebKit scrolls the box in the window's own process: a box whose
   room grows under a view at its end (the composer shrinking after a send) is set back to its end
   in the page, but went on being drawn where it stood, an empty band at its bottom until the next
   scroll or the next words (the user's word, 18 Nov: "mesajı ilk atınca altta boşluk oluşuyor").
   So the end is asked for even where the page has the box there already, a pixel short of it
   first: the window's process is told where the box is, and draws it there. */
function pin(box: HTMLElement): void {
  const end = box.scrollHeight - box.clientHeight;
  if (end <= 0) return;
  const was = box.scrollTop;
  if (Math.abs(box.scrollTop - end) < 1) box.scrollTop = end - 1;
  box.scrollTop = end;
  if (box.scrollTop !== was) moved();
}

/** A message sent brings the view to its end: at once, not in a glide that starts before the
 * message is in the conversation and the composer has shrunk (it ended where the end was before
 * them), and again once both have happened; the view follows whatever comes after. */
function followSent(): void {
  toEnd();
  void nextTick(() => requestAnimationFrame(() => following && toEnd()));
}

/** The conversation's scroll bar takes room beside it, and the thread is centred in what is left:
 * the foot is laid out in the same width (`--bar`), so the composer stands flush with the rows
 * (the user's word, 15 Nov). The thread's size changes as the bar comes or goes. */
const bar = ref(0);
function measureBar(): void {
  const box = scroller.value;
  if (box) bar.value = Math.max(0, box.offsetWidth - box.clientWidth);
}

/* A view left away from its end draws from the turn it was left at (and one before it), so it
   can stand there again; one whose place isn't known, or is beyond the page, draws the whole page
   and takes the scroll position it had. */
const place = ui.value.stuck || ui.value.scroll === null ? null : (places.get(ui.value) ?? null);
const placeAt = place ? turns.value.findIndex((turn) => turn.key === place.key) : -1;
const placed = placeAt >= 0 && turns.value.length - placeAt < PAGE;
if (placed) drawn.value = Math.max(FIRST, turns.value.length - placeAt + 1);
else if (!ui.value.stuck && ui.value.scroll !== null) drawn.value = PAGE;

// Finished turns keep their measured height and DOM (search, selection and actions included).
// The current turn stays uncontained: WebKit must repaint every new streamed line.
const canContain = typeof Element.prototype.checkVisibility === "function" && CSS.supports("content-visibility", "auto") && CSS.supports("contain-intrinsic-block-size", "auto 1px");
const containLongChat = computed(() => canContain && turns.value.length > PAGE);
let containTimer: ReturnType<typeof setTimeout> | undefined;
/** Whether any turn was contained: a page that never was is never looked through for one. */
let contained = false;
function containSoon(): void {
  if (!containLongChat.value || containTimer !== undefined || gone) return;
  containTimer = setTimeout(() => {
    containTimer = undefined;
    const last = turns.value[turns.value.length - 1]?.key;
    const rows = turnElements()
      .filter((row) => !row.hasAttribute("data-hcontent") && row.dataset.turn !== last && [...row.querySelectorAll(".chat-md")].every((md) => md.hasChildNodes()));
    // Read every box before writing any style. No estimated heights or per-turn observers.
    const sizes = rows.map((row) => row.getBoundingClientRect().height);
    rows.forEach((row, i) => {
      row.style.containIntrinsicBlockSize = `auto ${sizes[i]}px`;
      row.dataset.hcontent = "";
    });
    if (rows.length) contained = true;
  }, 250);
}
watch([containLongChat, shownTurns], () => {
  if (containLongChat.value) containSoon();
  else {
    clearTimeout(containTimer);
    containTimer = undefined;
    if (!contained) return;
    contained = false;
    for (const row of thread.value?.querySelectorAll<HTMLElement>("[data-hcontent]") ?? []) {
      delete row.dataset.hcontent;
      row.style.removeProperty("contain-intrinsic-block-size");
    }
  }
}, { flush: "post" });
onBeforeUnmount(() => clearTimeout(containTimer));

/* Code and output that scroll in their own box (a code block, a tool's result, a command's output):
   each one that overflows is a scrolled layer of WebKit's own, nine of them with its bar, its clip
   and its copy button, on screen or not, and every frame's compositing walks them all (a long turn
   of an agent's, its many code blocks, made thousands of them; measured 11 Dec: 1,659 layers, 235
   with them skipped). Each one is skipped while out of sight (`content-visibility: auto`), keeping
   the height it last had: it clips what it holds already, so none looks otherwise. A contained
   turn's are skipped with it. */
const SCROLLERS = ".chat-md pre, .result, .out";
let skipTimer: ReturnType<typeof setTimeout> | undefined;
function skipScrollersSoon(): void {
  if (!canContain || skipTimer !== undefined || gone) return;
  skipTimer = setTimeout(() => {
    skipTimer = undefined;
    const rows = [...(thread.value?.querySelectorAll<HTMLElement>(SCROLLERS) ?? [])].filter((el) => {
      if (el.dataset.skips !== undefined || el.closest("[data-hcontent]")) return false;
      const box = el.querySelector<HTMLElement>(":scope > code") ?? el;
      return box.scrollWidth > box.clientWidth + 1 || box.scrollHeight > box.clientHeight + 1;
    });
    // Every box read before any style is written. What it keeps is its content's height, inside its
    // padding (and its bar), as `contain-intrinsic-block-size` takes it.
    const sizes = rows.map((el) => {
      const cs = getComputedStyle(el);
      return Math.max(0, el.clientHeight - parseFloat(cs.paddingTop) - parseFloat(cs.paddingBottom));
    });
    rows.forEach((el, i) => {
      el.style.containIntrinsicBlockSize = `auto ${sizes[i]}px`;
      el.style.contentVisibility = "auto";
      el.dataset.skips = "";
    });
  }, 250);
}
onBeforeUnmount(() => clearTimeout(skipTimer));

let grower: ResizeObserver | null = null;
onMounted(() => {
  following = ui.value.stuck;
  void nextTick(() => {
    const box = scroller.value;
    evenOut();
    if (!following && ui.value.scroll !== null && box) {
      const turn = placed && place ? thread.value?.querySelector<HTMLElement>(`:scope > [data-turn="${CSS.escape(place.key)}"]`) : null;
      if (turn && place) {
        hold(turn, -place.offset);
        keepHeld();
      } else {
        box.scrollTop = ui.value.scroll;
        moved();
      }
    } else toEnd();
    void cover();
  });
  grower = new ResizeObserver(() => {
    evenOut();
    containSoon();
    skipScrollersSoon();
    if (following) toEnd();
    keepHeld();
    if (lookAgain !== undefined) refindSoon();
    trimSoon();
    measureBar();
    measureUnder();
    stickTop();
  });
  if (thread.value) grower.observe(thread.value);
  // The view's own room too: the foot grows (the status line comes, the composer takes lines) and
  // shrinks (a message sent), and a view at its end stays there.
  if (scroller.value) grower.observe(scroller.value);
});
onBeforeUnmount(() => grower?.disconnect());

/* ---------- the status line and its card (CK3) ---------- */

/** The foot's top row while there is anything to tell, over the notices and the cards (the user's
 * word, 16 Nov: "her zaman üst sırada"): what Claude is at on the left, and always at
 * the right end, as buttons with no ground (the user's word, 16 Nov: "hep sağa sabit", "zeminsiz"),
 * the session's tasks, changed files and commands, each opening the card at its tab. The card stands
 * over the line, the conversation lightly dimmed under it (the user's word, 16 Nov). */
const fileCount = computed(() => new Set(model.value.changes.map((change) => change.file)).size);
const runningTasks = computed(() => model.value.tasks.filter((task) => task.state === "running").length);
const runningCommands = computed(() => model.value.commands.filter((command) => command.state === "running").length);
const waitingCommands = computed(() => model.value.commands.filter((command) => command.tool && pendingByTool.value.has(command.tool)).length);
/** The side question's panel stands over the conversation: the keyboard is its. */
const btwOpen = computed(() => dialog.value?.kind === "btw");
/** The side questions in the line (the user's word, 16 Nov: "1 ara soru", opened again from
 * there), from the panel's opening until it is closed, open or folded away alike ("kapanana kadar
 * o kısımda kalacak"): how many, whether an answer is still coming, whether the panel shows; null
 * once it was closed. With none asked yet the button is named as the panel is. */
const btwLine = computed(() => {
  const btw = ui.value.btw;
  if (!btw) return null;
  const count = btw.items.length;
  return {
    count,
    label: count ? t("chat.side.btwCount", { count }) : t("chatDialog.btw.title"),
    busy: btw.items.some((item) => item.busy),
    open: btwOpen.value,
  };
});
/** The turn is over and its project has changes Git holds no commit of: "Commit" stands where the
 * turn's words were (the user's word, 22 Dec: no row of its own). */
const commits = computed(() => !phase.value && !busy.value && !empty.value && model.value.state !== "exited" && (snapshot.value?.projects.find((project) => project.path === path.value)?.git?.changes ?? 0) > 0);
const committing = ref(false);
async function commitSay(text: string): Promise<void> {
  if (committing.value) return;
  committing.value = true;
  await send({ text, images: [], documents: [], priority: "next", pasted: false });
  committing.value = false;
}
function commitDraft(text: string): void {
  composer.value?.lead(text);
}
const lineShown = computed(() => !!phase.value || model.value.tasks.length > 0 || fileCount.value > 0 || model.value.commands.length > 0 || !!btwLine.value || commits.value);
const WAITING = { phase: "waiting", text: "" } as const;

type Ghost = { tab: DetailTab; count: number; label: string; icon: "agent" | "pencil" | "terminal"; live: { phase: "waiting" | "working"; text: string } | null; state: string | null };

/** The line's buttons, those with anything to open: a ring while a task or a command runs, a dot
 * while a command waits for permission. */
const ghosts = computed<Ghost[]>(() => {
  const m = model.value;
  const list: Ghost[] = [];
  if (m.tasks.length) {
    const running = runningTasks.value;
    list.push({ tab: "tasks", count: m.tasks.length, label: t("chat.side.taskCount", { count: m.tasks.length }), icon: "agent", live: running ? WORKING : null, state: running ? t("chat.side.running", { count: running }) : null });
  }
  if (fileCount.value) list.push({ tab: "changes", count: fileCount.value, label: t("chat.side.files", { count: fileCount.value }), icon: "pencil", live: null, state: null });
  if (m.commands.length) {
    const waiting = waitingCommands.value;
    const running = runningCommands.value;
    list.push({
      tab: "commands",
      count: m.commands.length,
      label: t("chat.side.commandCount", { count: m.commands.length }),
      icon: "terminal",
      live: waiting ? WAITING : running ? WORKING : null,
      state: waiting ? t("chat.side.waiting", { count: waiting }) : running ? t("chat.side.running", { count: running }) : null,
    });
  }
  return list;
});

function openBtw(): void {
  ui.value.card = null;
  dialog.value = { kind: "btw" };
}

/** A row in the conversation opens under itself; the card is the whole list (the user's word, 16 Nov). */
function toggleCard(tab: DetailTab): void {
  ui.value.card = ui.value.card === tab ? null : tab;
}

/** A row of the strip over the line: the card's Görevler, on that task (Y4, 8 Dec). */
function pickTask(key: string): void {
  ui.value.task = key;
  ui.value.card = "tasks";
}

// The card shut, the task picked in it is let go: it opens again on what is at work.
watch(
  () => ui.value.card,
  (card) => {
    if (!card) ui.value.task = null;
  },
);

const mainBox = ref<HTMLElement | null>(null);
const footBox = ref<HTMLElement | null>(null);
const lineBox = ref<HTMLElement | null>(null);
/** Where the line's top is in the main column, and that column's height: the card's room. */
const lineTop = ref(0);
const mainHeight = ref(0);
function measureLine(): void {
  const main = mainBox.value;
  const line = lineBox.value;
  if (!main || !line) return;
  const box = main.getBoundingClientRect();
  mainHeight.value = box.height;
  lineTop.value = Math.max(0, Math.round(line.getBoundingClientRect().top - box.top));
}
/** The card is as tall as what it shows, at most about half the view, and never over its top. */
const cardMost = computed(() => Math.max(120, Math.min(lineTop.value - 12, Math.max(220, Math.round(mainHeight.value * 0.5)))));
let liner: ResizeObserver | null = null;
onMounted(() => {
  liner = new ResizeObserver(measureLine);
  if (mainBox.value) liner.observe(mainBox.value);
  if (footBox.value) liner.observe(footBox.value);
});
watch([lineBox, () => ui.value.card], () => void nextTick(measureLine));
onBeforeUnmount(() => liner?.disconnect());

/** The card lifted into the top layer (lib/hud/lift, DetailCard) stands where it stood in the foot:
 * on the line, as wide as it, followed each frame while it shows (a floating panel moves without a
 * resize), and as faded as the panel is while that folds, since the top layer escapes its opacity. */
const cardPlace = ref<Record<string, string> | undefined>(undefined);
let cardFollow = 0;
function placeCard(): void {
  const line = lineBox.value;
  if (!line || !canLift) {
    cardPlace.value = undefined;
    return;
  }
  const box = line.getBoundingClientRect();
  const panel = line.closest<HTMLElement>("[data-hroot]");
  const fade = panel ? Number(getComputedStyle(panel).opacity) : 1;
  const next: Record<string, string> = { left: `${Math.round(box.left)}px`, width: `${Math.round(box.width)}px`, bottom: `${Math.round(window.innerHeight - box.top + 6)}px` };
  if (box.width === 0) next.visibility = "hidden";
  if (fade < 1) next.opacity = String(fade);
  const was = cardPlace.value;
  if (!was || Object.keys(next).length !== Object.keys(was).length || Object.entries(next).some(([key, value]) => was[key] !== value)) cardPlace.value = next;
}
function followCard(): void {
  placeCard();
  cardFollow = ui.value.card ? requestAnimationFrame(followCard) : 0;
}
watch(
  () => ui.value.card,
  (open) => {
    cancelAnimationFrame(cardFollow);
    cardFollow = 0;
    if (open) followCard();
  },
  { immediate: true },
);
onBeforeUnmount(() => cancelAnimationFrame(cardFollow));

/** The panel folded, the card shuts: the top layer it stands in escapes the panel's fold, and it
 * stood over the tab row (the user's word, 19 Dec). A chat that comes up under a folded panel finds
 * it shut too, and it stays shut when the panel opens again. */
watch(
  () => !!panelFolded?.value && !!ui.value.card,
  (both) => {
    if (both) ui.value.card = null;
  },
  { immediate: true },
);

/** The card unfolds up from the line it stands on and folds back into it (the user's pick, 9 Dec):
 * its height eases from nothing, its foot in sight first and its edge rising over the line; it
 * stands over the conversation, so nothing under it moves. What it holds is read again each frame
 * on the way in, as the card takes its own height a moment after it came (DetailCard). While the
 * HUD kit runs, the kit reads no CSS opacity: on the way out its pane, frames and words fade through
 * the kit, else they stood whole as the words went and dropped at the end (the user's word, 29 Nov),
 * and on the way in the kit fades a popup in by itself. Without the kit the card fades as it eases. */
const CARD_OPEN = 0.22;
const CARD_SHUT = 0.16;
function cardFold(box: HTMLElement, open: boolean, done: () => void): void {
  if (matchMedia("(prefers-reduced-motion: reduce)").matches) {
    done();
    return;
  }
  const secs = open ? CARD_OPEN : CARD_SHUT;
  const fades = !KIT.started;
  // Its rows don't give way to the eased box (`folding`): they go under its edge, read whole here.
  const whole = (): number => [...box.children].reduce((sum, child) => sum + (child as HTMLElement).offsetHeight, 0) + box.offsetHeight - box.clientHeight;
  box.classList.add("folding");
  box.style.height = `${open ? 0 : box.offsetHeight}px`;
  if (fades) box.style.opacity = open ? "0" : "1";
  void box.offsetHeight;
  // The kit's fade writes the opacity each frame, which a transition would chase a beat behind.
  box.style.transition = `height ${secs}s ${open ? "cubic-bezier(0.2, 0, 0, 1)" : "ease"}${fades ? `, opacity ${secs}s ease` : ""}`;
  let to = open ? whole() : 0;
  box.style.height = `${to}px`;
  if (fades) box.style.opacity = open ? "1" : "0";
  let frame = 0;
  const follow = (): void => {
    const now = whole();
    if (now !== to) box.style.height = `${(to = now)}px`;
    frame = requestAnimationFrame(follow);
  };
  if (open) frame = requestAnimationFrame(follow);
  let over = false;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const ended = (event: TransitionEvent): void => {
    if (event.target === box && event.propertyName === "height") end();
  };
  const end = (): void => {
    if (over) return;
    over = true;
    cancelAnimationFrame(frame);
    clearTimeout(timer);
    box.removeEventListener("transitionend", ended);
    // A card going is gone with this call: it keeps its last frame.
    if (open) {
      box.classList.remove("folding");
      box.style.removeProperty("height");
      box.style.removeProperty("transition");
      if (fades) box.style.removeProperty("opacity");
    }
    done();
  };
  box.addEventListener("transitionend", ended);
  timer = setTimeout(end, secs * 1000 + 250);
}
function cardEnter(el: Element, done: () => void): void {
  if (el instanceof HTMLElement) cardFold(el, true, done);
  else done();
}
function cardLeave(el: Element, done: () => void): void {
  if (!(el instanceof HTMLElement)) {
    done();
    return;
  }
  // Shut by the panel's fold, it goes at once: folding into a line that slides away under it, it
  // stood a beat over the page. The kit is told it faded already (its alpha, `_hA`), else the kit
  // faded a copy of it where it stood, as of any popup that closed.
  if (panelFolded?.value) {
    (el as HTMLElement & { _hA?: number })._hA = 0;
    done();
    return;
  }
  if (KIT.started && !matchMedia("(prefers-reduced-motion: reduce)").matches) KIT.fade(el, 0, CARD_SHUT);
  cardFold(el, false, done);
}

/** Esc shuts the card first, wherever the keyboard is in this view (the composer too), unless a
 * dialog over it has the key. */
function escCard(event: KeyboardEvent): void {
  if (event.key !== "Escape" || composing(event) || !ui.value.card) return;
  if (long.value || dialog.value || lightStart.value !== null) return;
  const target = event.target;
  if (!(target instanceof Node) || !root.value?.contains(target)) return;
  event.preventDefault();
  event.stopPropagation();
  ui.value.card = null;
}
watch(
  () => !!ui.value.card,
  (open) => {
    if (open) window.addEventListener("keydown", escCard, true);
    else window.removeEventListener("keydown", escCard, true);
  },
  { immediate: true },
);
onBeforeUnmount(() => window.removeEventListener("keydown", escCard, true));

/* ---------- the composer and what it asks for ---------- */

const notice = ref<{ text: string; terminal?: boolean } | null>(null);
watch(
  () => opening.get(id.value),
  (text) => {
    if (!text) return;
    notice.value = { text };
    opening.delete(id.value);
  },
  { immediate: true },
);
const confirmTerminal = ref<string | null>(null);
const dialog = ref<ChatDialogOpen | null>(null);
const long = shallowRef<{ title: string; text: string } | null>(null);

/* ---------- the chat's pictures shown large ---------- */

/** Every picture of the chat in its order, those sent and those Claude read (a tool's result,
 * while the chat holds it), gathered as one is clicked: ← → step through them all (the user's
 * word, 15 Nov). A key: `<message key>:<index>` or `<tool id>:<index>`, the `data-shot` of its
 * small one. */
type ChatShot = Shot & { key: string };
const lightShots = shallowRef<ChatShot[]>([]);
const lightStart = ref<number | null>(null);
function showPicture(key: string): void {
  const list: ChatShot[] = [];
  const add = (at: string, mediaType: string, data: string) => list.push({ n: list.length + 1, src: `data:${mediaType};base64,${data}`, key: at });
  for (const turn of turns.value) {
    turn.user?.images.forEach((image, i) => add(`${turn.user?.key}:${i}`, image.mediaType, image.data));
    for (const entry of turn.items) if (entry.kind === "tool") entry.result?.pictures.forEach((picture, i) => add(`${entry.id}:${i}`, picture.mediaType, picture.data));
  }
  const at = list.find((each) => each.key === key);
  if (!at) return;
  lightShots.value = list;
  lightStart.value = at.n;
}
function lightThumb(n: number): HTMLElement | null {
  const key = lightShots.value[n - 1]?.key;
  return key ? (root.value?.querySelector<HTMLElement>(`[data-shot="${CSS.escape(key)}"] img`) ?? null) : null;
}

/* Older pages are kept while they are being read. Once the end has stood still for two seconds,
   only the latest page needs DOM. Entries, bookmarks and expanded rows stay in the model. */
let trimTimer: ReturnType<typeof setTimeout> | undefined;
/** The oldest turn drawn before a trim, by its place in the conversation (`searchReach`). */
let trimmedFrom: number | null = null;
function cancelTrim(): void {
  clearTimeout(trimTimer);
  trimTimer = undefined;
}
function trimSoon(): void {
  if (gone || shownCount.value <= PAGE || !following || trimTimer !== undefined) return;
  trimTimer = setTimeout(() => {
    trimTimer = undefined;
    const box = scroller.value;
    if (!box || !following || !atEnd() || barHeld || filling || !whole.value || held ||
      finds.has(id.value) || dialog.value || long.value || lightStart.value !== null || planVisible.value || ui.value.card) return;
    const picked = getSelection();
    if (picked && !picked.isCollapsed && [...Array(picked.rangeCount).keys()].some((i) => picked.getRangeAt(i).intersectsNode(thread.value!))) return;
    const older = turnElements().slice(0, -PAGE);
    // Never remove a visible turn, an editor (even blurred), or a command/diff with local state.
    if (!older.length || older[older.length - 1].getBoundingClientRect().bottom > box.getBoundingClientRect().top ||
      older.some((row) => row.contains(document.activeElement) || row.querySelector(".editing, .command-row.open, .command-row.bare, .change-row"))) return;
    trimmedFrom = Math.min(trimmedFrom ?? Infinity, Math.max(0, turns.value.length - shownCount.value));
    shownCount.value = PAGE;
    drawn.value = PAGE;
    void nextTick(() => {
      if (gone) return;
      if (following) pin(box);
      ui.value.scroll = box.scrollTop;
      keepPlace();
      measureUnder();
      stickTop();
    });
  }, 2000);
}
watch([shownCount, whole, () => finds.has(id.value), dialog, long, lightStart, planVisible, () => ui.value.card], () => {
  cancelTrim();
  trimSoon();
}, { flush: "post" });
onMounted(() => document.addEventListener("selectionchange", trimSoon));
onBeforeUnmount(() => {
  cancelTrim();
  document.removeEventListener("selectionchange", trimSoon);
});

const terminals = computed<TerminalRef[]>(() => {
  const project = snapshot.value?.projects.find((each) => each.path === path.value);
  return (project?.terminals ?? []).filter((view) => view.kind !== "chat").map((view) => ({ id: view.id, name: view.name }));
});
const context = computed(() => contextFor(path.value));
const contextShare = computed(() => {
  const { contextUsed, contextWindow } = model.value;
  return contextUsed !== null && contextWindow ? Math.min(1, contextUsed / contextWindow) : null;
});
const exited = computed(() => model.value.state === "exited");
/** The plugins that didn't load, as the latest `system/init` said (P3). */
const pluginErrors = computed(() => model.value.info?.pluginErrors ?? []);
const starting = computed(() => model.value.state === "starting" && !model.value.info);

/** The foot's rows stand where they are as the view comes up (a tab shown again, the panel opened,
 * a chat put back and its past read): only what comes and goes while the chat runs eases. */
const settled = ref(false);
onMounted(() => setTimeout(() => (settled.value = true), 600));
const still = computed(() => !settled.value || starting.value);

// What the CLI says of itself is what the empty panel's chat box offers before its chat is there
// (lib/chat/draft); a line that box couldn't run is run here, once the chat is ready for it.
watch(
  () => model.value.info,
  (info) => info && noteInfo(path.value, info),
  { immediate: true },
);
watch(
  () => !!composer.value && !!model.value.info && !starting.value && !exited.value,
  (ready) => {
    const line = ready ? takeHandOff(id.value) : null;
    if (line) composer.value?.run(line);
  },
  { immediate: true },
);

function fail(error: unknown, terminal = false): void {
  const text = typeof error === "string" ? error : error instanceof Error ? error.message : "";
  notice.value = { text: text ? t("chat.notice.failedWhy", { why: text }) : t("chat.notice.failed"), terminal };
}

async function send(message: ChatOutgoing): Promise<boolean> {
  markUsed(path.value, id.value);
  notice.value = null;
  if (settings.value.scrollOnSend) followSent();
  try {
    await api.chatSend(id.value, message);
    return true;
  } catch (error) {
    fail(error);
    return false;
  }
}

/** The composer's message: one that was refused goes back into its box. */
async function sendTyped(message: ChatOutgoing, putBack: () => void): Promise<void> {
  if (!(await send(message))) putBack();
}

function shell(line: string): void {
  markUsed(path.value, id.value);
  if (settings.value.scrollOnSend) followSent();
  void api.chatShell(id.value, line).catch(fail);
}

async function interrupt(): Promise<void> {
  try {
    const receipt = await api.chatInterrupt(id.value, false);
    if (receipt?.cancelled?.length) dropQueued(id.value, receipt.cancelled);
  } catch (error) {
    fail(error);
  }
}

/** A control, and what follows it (`/plan <task>`) once the CLI took it: never before, so the task
 * never runs in the mode it was meant to leave. */
async function control(asked: ChatControl, then?: ChatOutgoing): Promise<void> {
  try {
    await api.chatControl(id.value, asked);
    noteControl(id.value, asked);
  } catch {
    // The CLI doesn't answer it in this version: the terminal has it. What was to follow is the
    // user's still, back in the composer.
    notice.value = { text: t("chat.notice.unanswered"), terminal: true };
    if (then) composer.value?.setText(then.text);
    return;
  }
  if (then) await send(then);
}

/** A queued message's ×: its row goes only once the CLI took it back (`cancelled`). One it
 * couldn't (begun already, or not there yet) stays and moves into the conversation as it begins,
 * so a message that runs never looks withdrawn. */
async function cancelQueued(uuid: string): Promise<void> {
  const chat = id.value;
  try {
    const reply = await api.chatControl<{ cancelled?: unknown } | null>(chat, { kind: "cancelQueued", message: uuid });
    if (reply?.cancelled === true) dropQueued(chat, [uuid]);
  } catch (error) {
    fail(error);
  }
}

/** A queued message double-clicked: the CLI is asked to give it back, and only once it did
 * (`cancelled`) does its row turn into its editor, out of the CLI's queue, so it can't go unedited
 * while the user writes. One the turn took meanwhile moves into the conversation by itself. */
async function editQueued(uuid: string): Promise<void> {
  const chat = id.value;
  if (!askBack(chat, uuid)) return;
  const row = model.value.queued.find((each) => each.uuid === uuid);
  try {
    const reply = await api.chatControl<{ cancelled?: unknown } | null>(chat, { kind: "cancelQueued", message: uuid });
    // Out of the queue with nowhere to stand (the process ended meanwhile): its words are kept.
    if (reply?.cancelled === true && !holdQueued(chat, uuid)) keepInDraft(chat, row?.text ?? "", row?.images);
  } catch (error) {
    fail(error);
  } finally {
    askedBack(chat, uuid);
  }
}

/** A held message goes again, edited or as it was: behind the turn under way, else starting one.
 * Words and pictures that couldn't go are put back in the composer. */
async function releaseQueued(uuid: string, text: string | null): Promise<void> {
  const chat = id.value;
  const released = releaseHeld(chat, uuid, text);
  if (!released) return;
  const { was, ...message } = released;
  if (!(await send({ ...message, ...typedWords(agent.value, message.text, was), ...(agent.value === "codex" && was.mode ? { mode: was.mode } : {}) }))) keepInDraft(chat, message.text, message.images);
}

/** The cards whose answer is on its way (a second click waits for the first). */
const answering = new Set<string>();

async function answer(pending: ChatPending, given: ChatAnswer): Promise<void> {
  if (answering.has(pending.requestId)) return;
  answering.add(pending.requestId);
  try {
    await api.chatAnswer(id.value, pending.requestId, given);
    model.value.pending = model.value.pending.filter((each) => each.requestId !== pending.requestId);
  } catch (error) {
    // Refused (an answer the core won't build), or no longer waiting (withdrawn, the CLI gone):
    // the core's list of what still waits decides whether the card stays.
    fail(error);
    refusedAnswer.value = { requestId: pending.requestId };
    void loadChat(id.value, true);
  } finally {
    answering.delete(pending.requestId);
  }
}

/** The session goes on in Claude Code's own terminal (a command only the terminal has). */
async function toTerminal(): Promise<void> {
  confirmTerminal.value = null;
  notice.value = null;
  try {
    const opened = await api.chatToTerminal(id.value);
    if (opened.kind === "tab") revealTab(opened.view.path, opened.view.id);
  } catch (error) {
    fail(error);
  }
}

async function restart(): Promise<void> {
  notice.value = null;
  try {
    await api.chatRestart(id.value);
  } catch (error) {
    fail(error);
  }
}

/* ---------- message actions ---------- */

function copy(text: string): void {
  void api.copyText(text).catch(() => undefined);
}

/** A new chat on this session: `at` the last entry it keeps (undefined: all of it, null: none),
 * with `draft` waiting in its composer or `prompt` sent once it is ready, `images` with either;
 * `why` stands over its composer. */
async function fork(at: string | null | undefined, draft: string | null = null, prompt: string | null = null, images: ChatOutgoing["images"] = [], why: string | null = null, was: { text: string; words?: string } | null = null): Promise<void> {
  const from = session.value;
  const outgoing: ChatOutgoing | null = prompt ? { text: prompt, images, documents: [], priority: "next", pasted: false, ...typedWords(agent.value, prompt, was) } : null;
  const opened = await startChat(path.value, {
    agent: agent.value,
    fork: from && at !== null ? (at ? { session: from, at } : { session: from }) : null,
    // Nothing of the conversation kept: a new one, in the mode and on the model of this chat.
    like: at === null ? from : null,
    prompt: outgoing,
  });
  if (opened?.kind !== "tab") {
    if (opened === null) return;
    notice.value = { text: t("chat.notice.failed") };
    return;
  }
  if (draft !== null) {
    draftOf(opened.view.id).attachments.push(...images.map((image) => ({ kind: "image" as const, key: newKey(), ...image, name: "image", scaled: false })));
    draftFor(opened.view.id, draft);
  }
  if (why) opening.set(opened.view.id, why);
  revealTab(opened.view.path, opened.view.id);
}

/** The conversation's place just before message `uuid`, for a fork there: null only when nothing
 * stands before it. The chat may hold its latest turns alone: the pages before the message are read
 * first. False (and said) when they couldn't be, or the chat shown changed meanwhile. */
async function placeBefore(uuid: string): Promise<string | null | undefined | false> {
  const chat = id.value;
  let at = chainBefore(chat, uuid);
  while (at === null && chatModel(chat).older) {
    const read = await loadOlder(chat);
    if (id.value !== chat) return false;
    if (!read) {
      notice.value = { text: t("chat.notice.failed") };
      return false;
    }
    at = chainBefore(chat, uuid);
  }
  return at;
}

/** Edit and resend: a new chat forked just before the message, the new words its prompt, with the
 * message's pictures. One that held what can't go again (a PDF, a picture not had) isn't sent
 * without it: its words and pictures wait in the new chat's composer, which says why. */
async function editResend(user: UserEntry, text: string): Promise<void> {
  if (!user.uuid) return;
  const whole = !user.attached;
  const at = await placeBefore(user.uuid);
  if (at === false) return;
  void fork(at, whole ? null : text, whole ? text : null, sentImages(user), whole ? null : t("chat.notice.attachAgain"), user);
}

/** Fork from here: a new chat that keeps the conversation through this message's turn. */
function forkAfter(user: UserEntry): void {
  const at = turns.value.findIndex((turn) => turn.user === user);
  const next = turns.value.slice(at + 1).find((turn) => turn.user?.uuid)?.user;
  void fork(next?.uuid ? chainBefore(id.value, next.uuid) : chainNow(id.value));
}

/** The dialogs' fork (rewind's "in a new chat"): before that message, its words in the composer. */
async function forkFromDialog(at: string | null): Promise<void> {
  if (at === null) {
    void fork(undefined);
    return;
  }
  const user = all.value.find((entry): entry is UserEntry => entry.kind === "user" && entry.uuid === at);
  const place = await placeBefore(at);
  if (place === false) return;
  // With its pictures, as Edit and resend has them; what can't come along is said.
  void fork(place, user?.text ?? null, null, user ? sentImages(user) : [], user?.attached ? t("chat.notice.attachAgain") : null);
}

async function resume(other: string): Promise<void> {
  const opened = await startChat(path.value, { agent: agent.value, session: other });
  if (opened?.kind === "tab") revealTab(opened.view.path, opened.view.id);
}

async function bookmark(user: UserEntry): Promise<void> {
  const now = session.value;
  if (!now || !user.uuid) return;
  const on = !model.value.bookmarks.has(user.uuid);
  try {
    await api.chatBookmark(now, user.uuid, on);
    if (on) model.value.bookmarks.add(user.uuid);
    else model.value.bookmarks.delete(user.uuid);
  } catch (error) {
    fail(error);
  }
}

/** A message's pictures, to go with it again. A document's data never comes back to the page. */
function sentImages(user: UserEntry): ChatOutgoing["images"] {
  return user.images.map(({ mediaType, data }) => ({ mediaType, data }));
}

function resend(user: UserEntry): void {
  void send({ text: user.text, images: sentImages(user), documents: [], priority: "next", pasted: false, ...typedWords(agent.value, user.text, user) });
}

/** The user's messages, for the rewind and fork dialogs. */
const messages = computed<ChatMessageRef[]>(() =>
  turns.value
    .filter((turn) => turn.user?.uuid)
    .map((turn) => ({
      uuid: turn.user!.uuid!,
      text: turn.user!.text,
      time: turn.user!.time,
      changed: turn.items.filter((entry) => entry.kind === "tool" && changesByTool.value.has(entry.id)).length,
    })),
);

/* ---------- rows opened ---------- */

function toggle(key: string): void {
  const open = ui.value.expanded;
  if (open.has(key)) open.delete(key);
  else open.add(key);
}

/** A dialog asked for from the composer; the model's or the mode's chip pressed while its menu is
 * up closes it. */
function openDialog(open: ChatDialogOpen): void {
  const menu = (open.kind === "model" || open.kind === "mode" || open.kind === "remote") && !open.arg;
  dialog.value = menu && dialog.value?.kind === open.kind ? null : open;
}

/** The empty chat's ready prompts (V16, lib/chat/examples): one picked is sent as it reads, not
 * put in the composer first (the user's word, 14 Nov). One that holds invisible characters or is
 * a command's line goes into the composer instead, which checks (V28) and routes what it sends. */
function useExample(text: string): void {
  if (exited.value || editing.value) return;
  if (scrub(text).removed || parseCommand(text)) {
    composer.value?.setText(text);
    return;
  }
  void send(outgoing(text, [], "next"));
  composer.value?.focus();
}

/** A ready prompt written in place: its place in the list (past its end, a new one) and its text so
 * far. A right-click adds one, or edits or removes the one under it; the button under them adds
 * one too (the user's word, 14 Nov). */
const editing = ref<{ at: number; text: string } | null>(null);
let editBox: HTMLInputElement | null = null;
function holdEditBox(el: unknown): void {
  editBox = el instanceof HTMLInputElement ? el : null;
}
const examplesMenu = useNativeMenu();
const roomForMore = computed(() => chatExamples.value.length < EXAMPLES_MOST);

/** The prompts as shown: a new one being written at the end too. */
const exampleRows = computed(() => {
  const rows = [...chatExamples.value];
  if (editing.value && editing.value.at >= rows.length) rows.push("");
  return rows;
});

function editExample(at: number): void {
  editing.value = { at, text: chatExamples.value[at] ?? "" };
  void nextTick(() => {
    editBox?.focus();
    editBox?.select();
  });
}

/** What was written goes in its place, or at the end; written empty, an edited one stays as it was
 * and a new one goes. */
function saveExample(): void {
  const open = editing.value;
  if (!open) return;
  editing.value = null;
  const text = open.text.trim();
  const list = [...chatExamples.value];
  if (!text || list[open.at] === text) return;
  if (open.at < list.length) list[open.at] = text;
  else list.push(text);
  setExamples(list);
}

function onExampleKey(event: KeyboardEvent): void {
  if (composing(event)) return;
  if (event.key === "Enter") saveExample();
  else if (event.key === "Escape") editing.value = null;
  else return;
  event.preventDefault();
  event.stopPropagation();
}

/** Right-click on the empty chat: a new ready prompt; on one of them, editing or removing it too. */
function examplesMenuAt(event: MouseEvent, at: number | null): void {
  event.preventDefault();
  event.stopPropagation();
  if (starting.value || exited.value) return;
  saveExample();
  const add: MenuEntry = { text: t("chat.empty.add"), enabled: roomForMore.value, action: () => editExample(chatExamples.value.length) };
  const entries: MenuEntry[] =
    at === null
      ? [add]
      : [
          { text: t("common.edit"), action: () => editExample(at) },
          { text: t("common.delete"), action: () => setExamples(chatExamples.value.filter((_, i) => i !== at)) },
          "separator",
          add,
        ];
  void examplesMenu.popup(event, entries);
}

// The first chat that shows them keeps them in the language they were shown in.
watch(
  () => empty.value && !exited.value && !starting.value,
  (shown) => shown && keepFirstExamples(),
  { immediate: true },
);

/* ---------- the panel's hold on it: the keyboard, ⌘F ---------- */

const finder = new ChatFind(() => thread.value, FIND_LIMIT);
let pendingFind = "";
let findSteps: Array<"next" | "previous"> = [];

let registered: ChatHost | null = null;
let registeredComposer: ComposerApi | null = null;
onMounted(() => {
  registered = {
    // With the side question's panel up, its box: what is typed there never goes to the conversation.
    focus: () => (btwOpen.value ? root.value?.querySelector<HTMLElement>(".btw .input") : composer.value)?.focus(),
    selection: () => finder.selection(),
    search: (query, options, step) => {
      const drawing = !!query && (shownCount.value < searchReach() || !whole.value || lookAgain !== undefined);
      // A new query's step only says where to begin (the newest match), and the finder takes it
      // now; a step on the same query moves, and waits for the turns still to be drawn.
      const request = JSON.stringify([query, options]);
      const same = request === pendingFind;
      pendingFind = request;
      const found = finder.search(query, options, drawing && same ? null : step);
      if (!same || !drawing || found.invalid) findSteps = [];
      if (drawing && !found.invalid) {
        if (step && same) findSteps.push(step);
        // The match took the view from its end: it stays there while older turns come in above.
        if (!atEnd()) following = false;
        drawAll();
        refindSoon();
      }
      return found;
    },
    clear: () => {
      clearTimeout(lookAgain);
      lookAgain = undefined;
      findSteps = [];
      pendingFind = "";
      finder.clear();
      trimSoon();
    },
  };
  hostChat(id.value, registered);
  registeredComposer = composer.value;
  registerComposer(id.value, composer.value);
});
onBeforeUnmount(() => {
  finder.clear();
  hostChat(id.value, null, registered ?? undefined);
  registerComposer(id.value, null, registeredComposer ?? undefined);
});

/** Search again after the older pages and their Markdown have settled. */
let lookAgain: ReturnType<typeof setTimeout> | undefined;
onBeforeUnmount(() => clearTimeout(lookAgain));
function refindSoon(): void {
  clearTimeout(lookAgain);
  lookAgain = setTimeout(() => {
    lookAgain = undefined;
    if (gone || !finds.get(id.value)?.query) return;
    if (!whole.value) return refindSoon();
    clearTimeout(letGo);
    held = null;
    refind();
    // Brought to an older message: the view stays there as what is left to come in grows the
    // conversation, rather than following its end.
    if (!atEnd()) {
      following = false;
      ui.value.stuck = false;
    }
  }, 100);
}

/** The open search, found again where it stands. */
function refind(): void {
  const find = finds.get(id.value);
  if (!find?.query || gone) return;
  if (!whole.value) return refindSoon();
  let found = finder.search(find.query, findOptions, null);
  for (const step of findSteps) found = finder.search(find.query, findOptions, step);
  findSteps = [];
  find.index = found.index;
  find.count = found.count;
  find.invalid = found.invalid;
}

// New words while the search is open: found again where it stands.
watch(
  () => all.value.length,
  async () => {
    if (!finds.get(id.value)?.query) return;
    await nextTick();
    refind();
  },
);

/** ⌃O: every thinking block open, or all folded again (V113). */
function onKey(event: KeyboardEvent): void {
  if (event.ctrlKey && !event.metaKey && !event.altKey && event.code === "KeyO") {
    event.preventDefault();
    const open = !ui.value.thinkingOpen;
    ui.value.thinkingOpen = open;
    for (const entry of all.value) {
      if (entry.kind !== "thinking") continue;
      if (open) ui.value.expanded.add(entry.key);
      else ui.value.expanded.delete(entry.key);
    }
  }
}

/* ---------- words for the states ---------- */

const exitText = computed(() => {
  switch (model.value.exit?.reason) {
    case "error":
      return t("chat.exit.error");
    case "notFound":
      return t(agentKey("chat.exit.notFound", agent.value));
    case "startFailed":
      return t("chat.exit.startFailed");
    case "elsewhere":
      return t("chat.exit.elsewhere");
    default:
      return t("chat.exit.closed");
  }
});

function clock(at: number): string {
  return new Intl.DateTimeFormat(language.value, { hour: "2-digit", minute: "2-digit" }).format(at);
}

const rateText = computed(() => {
  const limit = model.value.rateLimit;
  if (!limit || limitClosed.value === limitKey(limit)) return null;
  const reset = limit.resetsAt ? clock(limit.resetsAt * (limit.resetsAt < 1e12 ? 1000 : 1)) : null;
  if (limit.status === "rejected") return reset ? t("chat.limit.reachedAt", { time: reset }) : t("chat.limit.reached");
  const share = limit.utilization !== null ? Math.round(limit.utilization * (limit.utilization <= 1 ? 100 : 1)) : null;
  return share !== null ? t("chat.limit.near", { share }) : t("chat.limit.nearSome");
});

function closeLimit() {
  if (model.value.rateLimit) limitClosed.value = limitKey(model.value.rateLimit);
}

const retryText = computed(() => {
  const retry = model.value.retry;
  if (!retry) return null;
  if (retry.resetsAt) return t("chat.retry.limit", { time: clock(retry.resetsAt * 1000) });
  return retry.attempt && retry.max ? t("chat.retry.count", { attempt: retry.attempt, max: retry.max }) : t("chat.retry.plain");
});

</script>

<template>
  <div ref="root" class="chat-view" @keydown="onKey" @focusin="trimSoon">
    <div ref="mainBox" class="main">
      <TerminalFind :id="id" class="find" />
      <!-- A click on the conversation keeps the keyboard in the view (⌘F, the panes' keys, the arrows). -->
      <div
        ref="scroller"
        class="scroll"
        data-scroll
        tabindex="-1"
        @scroll.passive="onScroll"
        @wheel.passive="userScrolls"
        @touchmove.passive="userScrolls"
        @keydown="userScrolls"
        @pointerdown="pressScroller"
      >
        <div ref="leadBox" aria-hidden="true"></div>
        <div ref="thread" :class="['thread', { blank: empty && !exited }]">
          <!-- Nothing yet: what a chat is for, and a few ways to begin (V16). -->
          <!-- Only once the buffer was read: a chat opened with its first message never flashes it. -->
          <div v-if="empty && !exited && model.loaded" class="empty" @contextmenu="examplesMenuAt($event, null)">
            <AgentMark :agent="agent" :size="28" />
            <h2>{{ t("chat.empty.title") }}</h2>
            <p>{{ starting ? t("chat.empty.starting") : t("chat.empty.text") }}</p>
            <div v-if="!starting" class="examples">
              <template v-for="(text, i) in exampleRows" :key="i">
                <!-- Written in place: the return key's mark where the arrow was, green. -->
                <div v-if="editing && editing.at === i" data-h="field" class="example editing">
                  <input
                    :ref="holdEditBox"
                    v-model="editing.text"
                    class="example-input"
                    type="text"
                    maxlength="1000"
                    :placeholder="t('chat.empty.addPlaceholder', { enter: enterKey() })"
                    :aria-label="t('chat.empty.addPlaceholder', { enter: enterKey() })"
                    @keydown="onExampleKey"
                    @blur="saveExample"
                  />
                  <button type="button" data-h="btn" data-quiet class="example-save" :title="t('common.save')" :aria-label="t('common.save')" @mousedown.prevent @click="saveExample">
                    <Icon name="enter" :size="13" />
                  </button>
                </div>
                <button v-else type="button" data-h="row" class="example" @click="useExample(text)" @contextmenu="examplesMenuAt($event, i)">
                  <span class="example-text">{{ text }}</span>
                  <Icon name="arrow-right" :size="13" class="example-go" />
                </button>
              </template>
              <div v-if="!editing && roomForMore" class="example-tools">
                <button type="button" data-h="btn" data-quiet class="example-tool" @click="editExample(chatExamples.length)"><Icon name="plus" :size="10" />{{ t("chat.empty.add") }}</button>
              </div>
            </div>
            <Spinner v-else :size="14" />
          </div>
          <!-- Plugins that didn't load (P3): a line at the chat's start, opening the Plugins dialog. -->
          <button v-if="pluginErrors.length && !exited" type="button" data-h="btn" data-quiet class="plugin-errors" @click="dialog = { kind: 'plugins' }">
            <Icon name="info" :size="13" />
            <span>{{ t("chat.plugins.failed", { count: pluginErrors.length }) }}</span>
          </button>
          <button v-if="(hiddenTurns || model.older) && whole" type="button" data-h="btn" data-quiet class="earlier" :disabled="model.olderLoading" :aria-busy="model.olderLoading" @click="showEarlier">
            <Spinner v-if="model.olderLoading" :size="11" />{{ earlierLabel }}
          </button>
          <p v-else-if="model.gone && whole" class="gone">{{ t("chat.earlierGone", { count: model.gone }) }}</p>
          <ChatTurn
            v-for="turn in shownTurns"
            :key="turn.key"
            :data-turn="turn.key"
            :turn="turn"
            :project="path"
            :commands="commandsByTool"
            :changes="changesByTool"
            :tasks="tasksByTool"
            :runs="runs"
            :waiting="waitingTools"
            :skills="skills"
            :expanded="ui.expanded"
            :bookmarked="!!turn.user?.uuid && model.bookmarks.has(turn.user.uuid)"
            :focus="settings.focusView"
            :timestamps="settings.timestamps"
            :running="turn.last && busy"
            :can-fork="!!session"
            :can-rewind="partOf(agent).rewinds"
            :can-mark="partOf(agent).bookmarks"
            @toggle="toggle"
            @long="(title, text) => (long = { title, text })"
            @copy="copy"
            @edit="editResend"
            @rewind="(user) => (dialog = { kind: 'rewind', arg: user.uuid ?? undefined })"
            @fork="forkAfter"
            @bookmark="bookmark"
            @resend="resend"
            @picture="showPicture"
          />
          <!-- The process ended: why, and the two ways on. -->
          <div v-if="exited" data-h="pane" data-plain data-cut="7 7 7 7" class="state-card" role="alert">
            <div class="state-head">
              <AgentMark :agent="agent" :size="14" />
              <span>{{ exitText }}</span>
            </div>
            <pre v-if="model.exit?.stderr" class="stderr selectable">{{ model.exit.stderr }}</pre>
            <div class="state-actions">
              <button v-if="model.exit?.reason !== 'notFound'" type="button" data-h="btn" data-primary class="control primary" @click="restart"><Icon name="restart" :size="12" />{{ t("chat.exit.restart") }}</button>
              <button v-if="session" type="button" data-h="btn" data-ghostbtn class="control" @click="toTerminal"><Icon name="terminal" :size="12" />{{ t("chat.exit.terminal") }}</button>
            </div>
          </div>
        </div>
      </div>

      <!-- While the card shows, the whole view dims lightly under it (the user's word, 16 Nov), the
           line's words and buttons over the dim; a press on the dim shuts the card. -->
      <Transition name="scrim">
        <div v-if="ui.card && lineShown" class="scrim" aria-hidden="true" @pointerdown="ui.card = null"></div>
      </Transition>

      <!-- Over the composer: the status line, then notices, the tasks at work, the to-do list, the
           cards waiting on the user. Each row comes and goes easing its height and the room under
           it, so the foot never jumps (the user's word, 9 Dec); at once as the view comes up. -->
      <div ref="footBox" class="foot" :style="{ '--bar': `${bar}px` }">
        <!-- In the top layer, over the dim too: it steps aside while the dim shows (the card's, the
             side question's), and while the panel is collapsed or easing, whose fade doesn't reach
             it. -->
        <ToEndButton v-if="!ui.stuck && !empty && !(ui.card && lineShown) && !btwOpen && !panelHeld" @go="toEnd(true)" />
        <!-- Always the foot's top row, over the notices, the to-do list and the cards (the user's
             word, 16 Nov). -->
        <Collapse :show="lineShown" :instant="still">
          <div ref="lineBox" class="status-line">
            <!-- What Claude is at while the turn runs: the breathing ring a working tab's name has
                 before it, and a light sweeping over the words; nothing turning (the user's word,
                 15 Nov: a spinner that never seemed to turn on its centre; 16 Nov: the tab's ring). -->
            <div v-if="phase" :class="['phase', { stuck: phase.stuck }]" role="status">
              <Icon v-if="phase.stuck" name="info" :size="12" />
              <ClaudeDot v-else :live="WORKING" />
              <span :class="['words', { shimmer: !phase.stuck }]">
                <template v-if="phase.turn"
                  ><span v-for="each in turnWords" :key="each" class="width" aria-hidden="true">{{ each }}</span></template
                >
                <span class="text">{{ phase.text }}</span>
                <!-- A new width (the words of a compaction coming or going) starts the light again
                     from the left, never from where the other width had it. -->
                <span v-if="!phase.stuck" :key="phase.turn ? 'turn' : 'alone'" class="band" aria-hidden="true"><span class="lit">{{ phase.text }}</span></span>
              </span>
              <span class="faint">{{ elapsed }}</span>
              <button v-if="phase.stuck" type="button" data-h="btn" data-ghostbtn class="control small" @click="interrupt">{{ t("chat.status.stop") }}</button>
            </div>
            <!-- In the words' place, never beside them (the user's word, 23 Dec). -->
            <CommitButton v-else-if="commits" :path="path" :session="session" :busy="committing" above quiet @say="commitSay" @draft="commitDraft" />
            <span class="grow"></span>
            <div class="ghosts" role="group" :aria-label="t('chat.side.title')">
              <!-- The side questions, until their panel is closed: it opens again as it was left;
                   lit while it shows, the icon blinking while an answer is still coming. -->
              <button
                v-if="btwLine"
                type="button"
                data-h="btn"
                data-quiet
                :class="['ghost', { on: btwLine.open }]"
                :aria-pressed="btwLine.open"
                :aria-label="btwLine.label"
                @click="openBtw"
              >
                <ChatIcon name="question" :size="13" :class="['lead', { working: btwLine.busy }]" />
                <span class="word" aria-hidden="true">{{ btwLine.label }}</span>
                <span v-if="btwLine.count" class="num" aria-hidden="true">{{ btwLine.count }}</span>
              </button>
              <button
                v-for="ghost in ghosts"
                :key="ghost.tab"
                type="button"
                data-h="btn"
                data-quiet
                :class="['ghost', { on: ui.card === ghost.tab }]"
                :aria-pressed="ui.card === ghost.tab"
                :aria-label="ghost.state ? `${ghost.label}, ${ghost.state}` : ghost.label"
                :title="ghost.state ?? undefined"
                @click="toggleCard(ghost.tab)"
              >
                <!-- Something of it at work: its own icon blinks, no ring (the user's word, 16 Nov);
                     orange while a command waits for permission. -->
                <ChatIcon :name="ghost.icon" :size="13" :class="['lead', ghost.live?.phase]" />
                <!-- In a narrow line, the number alone. -->
                <span class="word" aria-hidden="true">{{ ghost.label }}</span>
                <span class="num" aria-hidden="true">{{ ghost.count }}</span>
              </button>
            </div>
            <!-- The card stands on the line, as wide as the composer (CK3, the user's pick of 16 Nov),
                 unfolding up from it (the user's pick, 9 Dec). -->
            <Transition :css="false" @enter="cardEnter" @leave="cardLeave">
              <DetailCard
                v-if="ui.card"
                :id="id"
                class="card"
                :path="path"
                :model="model"
                :now="tick"
                :pending-by-tool="pendingByTool"
                :tab="ui.card"
                :most="cardMost"
                :style="cardPlace"
                @tab="(tab) => (ui.card = tab)"
                @close="ui.card = null"
                @long="(title, text) => (long = { title, text })"
                @answer="answer"
              />
            </Transition>
          </div>
        </Collapse>
        <div v-if="rateText" data-h="pane" data-plain data-cut="6 6 6 6" :data-warm-tone="model.rateLimit?.status === 'rejected' ? 'bad' : 'warn'" data-warm=".02 .5 .35 260" :class="['banner', { bad: model.rateLimit?.status === 'rejected' }]">
          <Icon name="fuel" :size="12" /><span class="grow">{{ rateText }}</span>
          <button type="button" data-h="btn" data-quiet class="x" :aria-label="t('common.close')" @click="closeLimit">×</button>
        </div>
        <div v-if="retryText" data-h="pane" data-plain data-cut="6 6 6 6" data-warm-tone="warn" data-warm=".02 .5 .35 260" class="banner"><Spinner :size="11" /><span>{{ retryText }}</span></div>
        <div v-if="notice" data-h="pane" data-plain data-cut="6 6 6 6" data-warm-tone="bad" data-warm=".02 .5 .35 260" class="banner bad">
          <span class="grow">{{ notice.text }}</span>
          <button v-if="notice.terminal && session" type="button" data-h="btn" data-ghostbtn class="control small" @click="toTerminal">{{ t("chat.exit.terminal") }}</button>
          <button type="button" data-h="btn" data-quiet class="x" :aria-label="t('common.close')" @click="notice = null">×</button>
        </div>
        <div v-if="confirmTerminal !== null" data-h="pane" data-plain data-cut="6 6 6 6" class="banner ask" role="alertdialog">
          <span class="grow">{{ t("chat.terminal.ask", { command: confirmTerminal }) }}</span>
          <button type="button" data-h="btn" data-ghostbtn class="control small" @click="confirmTerminal = null">{{ t("common.cancel") }}</button>
          <button type="button" data-h="btn" data-primary class="control small primary" @click="toTerminal">{{ t("chat.exit.terminal") }}</button>
        </div>
        <!-- The tasks at work, right over the to-do list (the user's word, 9 Dec). -->
        <CrewStrip :tasks="model.tasks" :path="path" :now="tick" :still="still" @pick="pickTask" />
        <!-- The to-do list and the card scroll inside their own room, so the conversation keeps some;
             the to-do list right over the composer, the card waiting on the user nearer still. -->
        <div class="pinned">
          <Collapse :show="!!model.todos?.length" fit :instant="still">
            <div class="todo-room"><TodoList :todos="model.todos ?? []" :folded="ui.todosFolded" @fold="ui.todosFolded = !ui.todosFolded" /></div>
          </Collapse>
          <ChatCard v-if="cards.length && !planCard" :id="id" :key="cards[0].requestId" class="pin" :path="path" :pending="cards[0]" :more="cards.length - 1" :compact="false" :behind="btwOpen" @answer="(given) => answer(cards[0], given)" @terminal="toTerminal" />
          <!-- Claude's plan folded away: it waits here, opened again or approved as it is. -->
          <div v-if="planBarShown" ref="planBar" data-h="pane" data-plain data-cut="7 7 7 7" data-warm=".04 .12 .45 150" :data-warm-tone="agent === 'claude' ? 'claude' : undefined" class="plan-bar pin">
            <ChatIcon name="plan" :size="14" class="plan-bar-icon" />
            <div class="plan-bar-q">
              <b>{{ t(agentKey("chatInput.plan.waiting", agent)) }}</b>
              <span>{{ planTitle(planText) || planStartsIn }}</span>
            </div>
            <span v-if="cards.length > 1" class="cc-more">{{ t("chatInput.card.more", { count: cards.length - 1 }) }}</span>
            <div class="plan-bar-acts">
              <button type="button" data-h="btn" data-ghostbtn class="cc-btn" @click="unfoldPlan(planBar)"><Icon name="maximize" :size="12" />{{ t("chatInput.plan.open") }}</button>
              <PlanStart :id="id" :mode="ui.planMode" :sending="planBarSending" @start="startPlan" @pick="(picked) => (ui.planMode = picked)" />
            </div>
          </div>
        </div>
        <Composer
          :id="id"
          ref="composer"
          :path="path"
          :info="model.info"
          :state="model.state"
          :settings="settings"
          :suggestion="settings.suggestions ? model.suggestion : null"
          :queued="model.queued"
          :context="context"
          :terminals="terminals"
          :model="model.model"
          :mode="model.mode"
          :effort="model.effort"
          :context-share="contextShare"
          :remote="model.remote"
          :agent="agent"
          :disabled="exited"
          :still="still"
          @send="sendTyped"
          @shell="shell"
          @interrupt="interrupt"
          @dialog="openDialog"
          @control="control"
          @cancel-queued="cancelQueued"
          @edit-queued="editQueued"
          @held-input="(uuid, text) => editHeld(id, uuid, text)"
          @release-queued="releaseQueued"
          @terminal="(command) => (confirmTerminal = command)"
          @settings="emit('settings')"
        />
      </div>

      <!-- Claude's plan on its own screen over the chat, the composer too (PL5). -->
      <Transition :css="false" @enter="planEnter" @leave="planLeave">
        <PlanScreen
          v-if="planShown"
          v-show="planVisible"
          :id="id"
          :key="planShown.key"
          :data-tool="planShown.tool ?? undefined"
          :plan="planShown.plan"
          :asking="planShown.asking"
          :more="planShown.asking ? cards.length - 1 : 0"
          :mode="ui.planMode"
          :approved="!planShown.asking && readingApproved"
          :request="planShown.asking ? planShown.key : undefined"
          :behind="btwOpen"
          @answer="(given) => planCard && answer(planCard, given)"
          @fold="foldPlan"
          @close="reading = null"
          @pick="(picked) => (ui.planMode = picked)"
        />
      </Transition>
    </div>

    <ChatDialogHost :id="id" :path="path" :session="session" :info="model.info" :state="model.state" :open="dialog" :messages="messages" @close="dialog = null" @insert="(text) => composer?.insert(text)" @fork="forkFromDialog" @resume="resume" />
    <ChatLongText v-if="long" :title="long.title" :text="long.text" @close="long = null" />
    <ImageLightbox v-if="lightStart !== null" :images="lightShots" :start="lightStart" :thumb="lightThumb" @close="lightStart = null" />
  </div>
</template>

<style scoped>
.chat-view {
  position: relative;
  display: flex;
  width: 100%;
  height: 100%;
  min-width: 0;
  min-height: 0;
  background: var(--bg-log);
  color: var(--text);
}

.main {
  position: relative;
  display: flex;
  flex-direction: column;
  flex: 1;
  min-width: 0;
  min-height: 0;
}

.scroll {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  overflow-x: hidden;
}
.scroll:focus {
  outline: none;
}

/* Only measured, finished turns in long chats. Eight pixels keep the sticky row's shadow whole. */
.thread > [data-hcontent] {
  content-visibility: auto;
  overflow-clip-margin: 8px;
}

.thread {
  display: flex;
  flex-direction: column;
  gap: 10px;
  max-width: 900px;
  margin: 0 auto;
  padding: 16px 20px 12px;
  /* A layer of its own for as long as the chat shows. A turn masked under its stuck message
     (ChatTurn's `.flow[data-under]`) inside the scroller's own mask took a layer the size of the turn
     each time a tool's icon began to breathe, and WebKit never gave its memory back: about 16 MB a
     tool call in a window of 2560×1410 (measured 22 Dec 2026). With this one standing it makes none. */
  will-change: opacity;
}

/* The search bar over the conversation's top right, as over a terminal's. */
.find {
  z-index: 5;
}

/* Nothing said yet: the thread fills the room, so the welcome stands in its middle (the user's
   word, 14 Nov). */
.thread.blank {
  box-sizing: border-box;
  min-height: 100%;
}

.empty {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 8px;
  margin: auto;
  padding: 16px 12px;
  text-align: center;
  color: var(--text-soft);
}

.empty h2 {
  margin: 6px 0 0;
  font-size: 16px;
  font-weight: 600;
  color: var(--text-strong);
}

.empty p {
  max-width: 440px;
  margin: 0;
  font-size: 13px;
  line-height: 1.55;
}

.examples {
  display: flex;
  flex-direction: column;
  align-items: stretch;
  gap: 6px;
  width: min(100%, 420px);
  margin-top: 12px;
}

/* A row is sent at a click: its arrow on the right says so. The add button under the rows stays
   faint, so the welcome reads as ways to begin (the user's word, 14 Nov: "çok göze batacak şekilde
   olmasın"). A right-click adds, edits or removes one. */
.example-tools {
  display: flex;
  justify-content: center;
  gap: 14px;
  margin-top: 2px;
}

.example-tool {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding: 2px 4px;
  border: 0;
  border-radius: 5px;
  background: none;
  color: var(--text-faint);
  font: inherit;
  font-size: 11.5px;
}

.example-tool:hover {
  color: var(--text-muted);
}

.example {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 8px 10px 8px 12px;
  border: 1px solid var(--line-inset);
  border-radius: 8px;
  background: var(--bg-panel);
  color: var(--text-soft);
  font: inherit;
  font-size: 12.5px;
  text-align: left;
}

.example:hover {
  background: var(--bg-row-hover);
  color: var(--text);
}

.example-text {
  flex: 1;
  min-width: 0;
}

/* The arrow only brightens under the pointer; it doesn't move (the user's word, 14 Nov). */
.example-go {
  flex-shrink: 0;
  color: var(--text);
  opacity: 0.35;
  transition: opacity 0.15s ease;
}

.example:hover .example-go {
  opacity: 1;
}

.example.editing {
  padding: 4px 4px 4px 12px;
  border-color: var(--focus-ring);
  background: var(--bg-panel);
}

.example-input {
  flex: 1;
  min-width: 0;
  height: 26px;
  padding: 0;
  border: 0;
  outline: none;
  background: transparent;
  color: var(--text-strong);
  font: inherit;
  font-size: 12.5px;
}

.example-input::placeholder {
  color: var(--text-faint);
}

/* Where the arrow was: the return key, green, which keeps it. */
.example-save {
  flex-shrink: 0;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 24px;
  height: 24px;
  padding: 0;
  border: 0;
  border-radius: 6px;
  background: transparent;
  color: var(--run);
}

.example-save:hover {
  background: var(--run-bg);
}

@media (prefers-reduced-motion: reduce) {
  .example-go {
    transition: none;
  }
}

.earlier {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  align-self: center;
  padding: 4px 10px;
  border: 0;
  border-radius: 6px;
  background: none;
  color: var(--text-link);
  font: inherit;
  font-size: 12px;
}

.gone {
  align-self: center;
  margin: 0;
  padding: 4px 10px;
  text-align: center;
  font-size: 12px;
  color: var(--text-faint);
}

.earlier:hover {
  background: var(--bg-row-hover);
}

.plugin-errors {
  align-self: center;
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 4px 10px;
  border: 0;
  border-radius: 6px;
  background: none;
  color: var(--warn-text);
  font: inherit;
  font-size: 12px;
}

.plugin-errors:hover {
  background: var(--bg-row-hover);
}

.phase {
  display: flex;
  align-items: center;
  gap: 8px;
  min-height: 22px;
  font-size: 12.5px;
  color: var(--claude-text);
}

/* The words at work: dimmed, a band of their full colour sweeping over them from left to right,
   in either theme. Plain under reduced motion.
   The band is the same words in their full colour over the dimmed ones, seen through a window
   that fades at both ends: the window slides across while the words in it slide back as far, so
   they stand still. Only transforms move, which the compositor runs by itself: nothing is drawn
   again while it sweeps. (A gradient clipped to the text and moved by `background-position` drew
   the words anew at every frame: 15 points of a core for one chat at work, measured 17 Nov.)
   The numbers keep that gradient's look: a band 0.9 of the words wide, from wholly before them
   to wholly after them in 2 s.
   Those numbers are shares of the words' box, so the box keeps one width while the words change
   (`turnWords`): WebKit set both slides up again at a new width, the band leapt along and the
   words in it stood apart from those under it for a moment, many times a turn (28 Nov). */
.shimmer {
  position: relative;
  color: color-mix(in srgb, var(--claude-text) 50%, transparent);
}

.band {
  position: absolute;
  inset: 0;
  pointer-events: none;
  -webkit-mask: linear-gradient(90deg, transparent, #000 50%, transparent) 0 0 / 90% 100% no-repeat;
  mask: linear-gradient(90deg, transparent, #000 50%, transparent) 0 0 / 90% 100% no-repeat;
  animation: shimmer-band 2s linear infinite;
}

/* The same box as the band's, so the two slides are the same length to the last part of a pixel
   and the words in the band never creep over those under them. Cut where those are. */
.lit {
  position: absolute;
  inset: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: var(--claude-text);
  animation: shimmer-lit 2s linear infinite;
}

/* Added to the dimmed words instead of drawn over them, the band's words need only the other
   half of the colour: a letter's soft edge then comes out as the one gradient drew it, where
   words drawn twice would thicken it. */
@supports (mix-blend-mode: plus-lighter) {
  .shimmer {
    isolation: isolate;
  }

  .band {
    mix-blend-mode: plus-lighter;
  }

  .lit {
    color: color-mix(in srgb, var(--claude-text) 50%, transparent);
  }
}

@keyframes shimmer-band {
  from {
    transform: translateX(-95%);
  }
  to {
    transform: translateX(105%);
  }
}

@keyframes shimmer-lit {
  from {
    transform: translateX(95%);
  }
  to {
    transform: translateX(-105%);
  }
}

@media (prefers-reduced-motion: reduce) {
  .shimmer {
    color: inherit;
  }

  .band {
    display: none;
  }
}

.phase.stuck {
  color: var(--crash-text);
}

.faint {
  color: var(--text-faint);
  font-variant-numeric: tabular-nums;
}

.state-card {
  padding: 12px 14px;
  border: 1px solid var(--line-strong);
  border-radius: 10px;
  background: var(--bg-panel);
}

.state-head {
  display: flex;
  align-items: center;
  gap: 8px;
  font-weight: 600;
  font-size: 13px;
  color: var(--text-strong);
}

.stderr {
  max-height: 160px;
  margin: 8px 0 0;
  overflow: auto;
  padding: 8px 10px;
  border-radius: 6px;
  background: var(--bg-log);
  font-family: var(--font-mono);
  font-size: 11.5px;
  white-space: pre-wrap;
  color: var(--crash-text);
}

.state-actions {
  display: flex;
  gap: 8px;
  margin-top: 10px;
}

/* As wide as the thread and over it: centred in the room the scroll bar leaves (`--bar`). */
/* Its rows have no gap between them: each holds the room under it, which comes and goes with it as
   its height eases (Collapse), never at once at the start or the end of the ease. */
.foot {
  position: relative;
  display: flex;
  flex-direction: column;
  flex: none;
  width: calc(100% - var(--bar, 0px));
  max-width: 900px;
  box-sizing: border-box;
  margin: 0 auto 0 max(0px, calc((100% - var(--bar, 0px) - 900px) / 2));
  padding: 0 20px 14px;
}

/* The card and the to-do list never take more than about two thirds of the conversation's height;
   what doesn't fit scrolls inside them. */
.foot {
  max-height: 72%;
}

/* The conversation fades into the foot as it goes under it, dark to clear, never cut at a hard edge;
   as strong as there is conversation under the edge (--fade). Over the user's message, which
   stands sticky (2) and would otherwise cover it (the user's word, 16 Nov: "geçiş sıkıntısı"). */
.foot::before {
  content: "";
  position: absolute;
  z-index: 3;
  right: 0;
  bottom: 100%;
  left: 0;
  height: 28px;
  background: linear-gradient(to top, var(--bg-log), transparent);
  opacity: var(--fade, 0);
  pointer-events: none;
}

.foot > :not(.pinned) {
  flex-shrink: 0;
}

.pinned {
  display: flex;
  flex-direction: column;
  flex: 0 1 auto;
  min-height: 0;
  overflow-y: auto;
  overscroll-behavior: contain;
}

/* Short of room, the to-do list gives its up before a question's card does, down to its least
   (TodoList: its head, and one item while open). */
.pinned > :deep(.collapse) {
  flex-shrink: 10000;
}

.todo-room {
  display: flex;
  flex-direction: column;
  min-height: 0;
  padding-bottom: 8px;
}

.pin,
.banner {
  margin-bottom: 8px;
}

/* Claude's plan folded onto the composer: one row, Claude's colour in its edge and head as a card's. */
.plan-bar {
  flex-shrink: 0;
  display: flex;
  align-items: center;
  gap: 10px;
  min-height: 44px;
  box-sizing: border-box;
  padding: 7px 8px 7px 12px;
  border: 1px solid var(--claude-line);
  border-radius: 10px;
  background: var(--bg-panel);
}

.plan-bar-icon {
  flex-shrink: 0;
  color: var(--claude-text);
}

.plan-bar-q {
  flex: 1 1 auto;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 1px;
}

.plan-bar-q b {
  font-size: 13px;
  font-weight: 600;
  color: var(--claude-text);
}

.plan-bar-q span {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 12px;
  color: var(--text-subtle);
}

.plan-bar-acts {
  flex-shrink: 0;
  display: flex;
  align-items: center;
  gap: 6px;
}

.banner {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 7px 10px;
  border: 1px solid var(--warn-line);
  border-radius: 8px;
  background: var(--warn-bg);
  font-size: 12.5px;
  color: var(--warn-text);
}

.banner.bad {
  border-color: var(--crash-line);
  background: var(--crash-bg);
  color: var(--crash-text);
}

.banner.ask {
  border-color: var(--line-strong);
  background: var(--bg-panel);
  color: var(--text);
}

.grow {
  flex: 1;
  min-width: 0;
}

.x {
  padding: 0 4px;
  border: 0;
  background: none;
  color: inherit;
  font-size: 15px;
  line-height: 1;
}

.control {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 28px;
  padding: 0 11px;
  border: 1px solid var(--line-strong);
  border-radius: var(--radius-control);
  background: var(--bg-control);
  color: var(--text-soft);
  font: inherit;
  font-size: 12.5px;
  white-space: nowrap;
}

.control.small {
  height: 24px;
  padding: 0 9px;
  font-size: 12px;
}

.control:hover:not(:disabled) {
  background: var(--bg-control-hover);
}

.control.primary {
  border-color: var(--btn-primary-line);
  background: var(--btn-primary-bg);
  color: var(--btn-primary-text);
}

.control.primary:hover {
  background: var(--btn-primary-hover);
}

/* ---- the status line and its card ---- */

/* The foot's top row, close over what comes under it; the card stands on it, over the dim (19). */
.status-line {
  position: relative;
  z-index: 20;
  display: flex;
  align-items: center;
  gap: 8px;
  min-height: 26px;
  margin: -2px 0 4px;
}

/* Its words go before the buttons do: cut at the end. */
.status-line .phase {
  min-width: 0;
  padding-left: 2px;
  overflow: hidden;
  white-space: nowrap;
}

.status-line .phase .words {
  display: grid;
  min-width: 0;
  overflow: hidden;
}

/* The words shown and the turn's words under them share one cell, as wide as the widest; each
   one cut at the end as the line narrows, as the band's are. */
.status-line .phase .words > .text,
.status-line .phase .words > .width {
  grid-area: 1 / 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
}

.status-line .phase .words > .width {
  visibility: hidden;
}

.status-line {
  container-type: inline-size;
}

.ghost .num {
  display: none;
}

@container (max-width: 380px) {
  .ghost .word {
    display: none;
  }

  .ghost .num {
    display: inline;
  }
}

/* Always at the right end; the last one's frame, lit under the pointer, ends where the composer does. */
.ghosts {
  display: flex;
  align-items: center;
  flex: none;
}

/* No ground, hovered or pressed (the user's word, 16 Nov): only the words brighten. */
.ghost {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 26px;
  padding: 0 7px;
  border: 0;
  border-radius: var(--radius-control);
  background: none;
  color: var(--text-muted);
  font: inherit;
  font-size: 12px;
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
  /* Lit and dimmed again gently, never at once (the user's word, 16 Nov: "pat diye renk değişiyor"). */
  transition: color 0.18s ease;
}

.ghost .lead {
  color: var(--text-faint);
  transition: color 0.18s ease;
}

.ghost:hover,
.ghost.on {
  color: var(--text-strong);
}

.ghost:hover .lead,
.ghost.on .lead {
  color: var(--text-soft);
}

/* At work, its icon blinks as a tool row's does; waiting on the user, in Claude's colour too. */
.ghost .lead.working,
.ghost .lead.waiting {
  animation: ghost-blink 1.6s ease-in-out infinite;
}

.ghost .lead.working {
  color: var(--text-soft);
}

.ghost .lead.waiting {
  color: var(--claude-text);
}

@keyframes ghost-blink {
  0%,
  100% {
    opacity: 1;
  }
  50% {
    opacity: 0.25;
  }
}

@media (prefers-reduced-motion: reduce) {
  .ghost .lead.working,
  .ghost .lead.waiting {
    animation: none;
  }
}

.ghost:focus-visible {
  outline: 2px solid var(--focus-ring);
  outline-offset: -2px;
}

.card {
  position: absolute;
  left: 0;
  right: 0;
  bottom: calc(100% + 6px);
}

@media (prefers-reduced-motion: reduce) {
  .scrim-enter-active,
  .scrim-leave-active {
    transition: none;
  }
}

/* Over the whole view, the composer too; under the line (20) and its card. */
.scrim {
  position: absolute;
  inset: 0;
  z-index: 19;
  background: var(--scrim-soft);
}

.scrim-enter-active,
.scrim-leave-active {
  transition: opacity 0.22s ease;
}

.scrim-enter-from,
.scrim-leave-to {
  opacity: 0;
}
/* ---- the HUD kit (lib/hud: `h-gl` on the root) ----
   While the kit draws, the chat stands on its screen's glass (the terminal panel's pane), as the
   canvas's does, rather than on the terminals' solid ground: the kit draws under the page, so a
   solid ground would hide every pane, plate and light of it here. The fades that were drawn in
   that ground are masks now (the conversation's edges, and under the stuck message: ChatTurn's M1,
   `underStuck`). The
   cards, notices, buttons and rows are the kit's (data-h): their own grounds, frames and round
   corners step back, the words keep their colours. Without the kit (CSS glass) nothing changes. */
/* The code's own ground (lib/codeThemes), the one its colours read on at 4.5:1 at least
   (ChatMarkdown's code blocks): a command or an output shown in the chat stands on it too. */
.chat-view {
  --chat-code: #080a0e;
}

:root[data-theme="light"] .chat-view {
  --chat-code: #fbfbfc;
}

:root.h-gl .chat-view {
  --bg-panel: transparent;
  --chat-frost: rgba(9, 12, 17, 0.95);
  background: transparent;
}

/* The ground is the glass's tone as it is drawn at the conversation's top (measured off the dusk
   panel; the kit's own `--shade` is a step lighter, a band there). */
:root.h-gl[data-theme="light"] .chat-view {
  --chat-frost: rgba(246, 247, 249, 0.96);
}

/* The conversation fades out at its top, under the sticky message's edge, and into the foot as far
   as there is conversation under it (--chat-fade, the scroller's own: `measureUnder`), under the
   button that goes to its end too. */
:root.h-gl .scroll {
  -webkit-mask-image: linear-gradient(to bottom, transparent 0, #000 10px, #000 calc(100% - 44px), rgb(0 0 0 / calc(1 - var(--chat-fade, 0))) 100%);
  mask-image: linear-gradient(to bottom, transparent 0, #000 10px, #000 calc(100% - 44px), rgb(0 0 0 / calc(1 - var(--chat-fade, 0))) 100%);
}

:root.h-gl .foot::before {
  display: none;
}

:root.h-gl :is(.state-card, .plan-bar, .banner, .banner.bad, .banner.ask, .example, .example.editing)[data-h] {
  border-color: transparent;
  border-radius: 0;
  background: transparent;
}

:root.h-gl .example:hover {
  background: transparent;
}

:root.h-gl .examples {
  gap: 2px;
}

:root.h-gl .stderr {
  border-radius: 0;
  box-shadow: inset 0 0 0 1px var(--line);
}

:root.h-gl :is(.control, .control.small, .control.primary, .earlier, .example-tool, .example-save, .x, .cc-btn)[data-h],
:root.h-gl :is(.control, .control.primary, .earlier, .example-save, .cc-btn)[data-h]:hover:not(:disabled) {
  border-color: transparent;
  border-radius: 0;
  background: transparent;
}

:root.h-gl .control.primary[data-h] {
  color: var(--strong);
}

:root.h-gl .x[data-h] {
  width: 22px;
  height: 22px;
}

/* The status line's buttons and the small ones in the thread are the kit's quiet ones, words and
   an icon with no frame, lit only under the pointer or the keyboard (the user's word, 29 Nov:
   "çerçevesi olmasın"); the kit's quiet width is an icon's, so theirs is their words'. */
:is(.ghost, .earlier, .example-tool)[data-h] {
  width: auto;
}

:root.h-gl :is(.ghost, .earlier, .example-tool)[data-h] {
  border-radius: 0;
}
</style>

<!-- The search's marks (lib/chat/find: the CSS Custom Highlight API), in the terminal search's
     colours, and the scroller's fade registered. Not scoped: highlights and registered properties
     are named for the whole page. -->
<style>
/* The scroller's fade into the foot (`measureUnder`): never inherited, so a change of it restyles the
   scroller alone, not every turn it holds. */
@property --chat-fade {
  syntax: "<number>";
  inherits: false;
  initial-value: 0;
}

/* Where the stuck message ends over its turn's box (`underStuck`, ChatTurn's `.flow[data-under]`
   mask): never inherited either. It moves each time the view does under a message that grows, and
   inherited it restyled the whole turn, every step of a long one, over a tenth of a second each time
   (measured 11 Dec). */
@property --under {
  syntax: "<length>";
  inherits: false;
  initial-value: 0px;
}

::highlight(chat-find) {
  background-color: var(--find-bg);
}

::highlight(chat-find-now) {
  background-color: var(--find-on-bg);
  color: var(--find-on-text);
}
</style>
