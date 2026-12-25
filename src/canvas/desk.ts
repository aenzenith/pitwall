// The state of the canvases shown: the canvases open as tabs, what was picked and written for each
// (this page's memory alone, until the core takes it), and what passes between a canvas's frame and
// the window. A frame holds a page nobody read: what it says is only ever a board clicked, a link
// pressed, a key meant for the window or how far it scrolled, each checked here, and none of it
// sends anything.

import { computed, reactive, ref, watch } from "vue";

import { openCanvases, waitsOnUser } from "../lib/canvas";
import { api, snapshot, visible } from "../lib/store";
import type { CanvasDecision, CanvasOption, CanvasPage, CanvasPick, CanvasQuestion, CanvasRefusal, CanvasView } from "../lib/types";

/** What the user decided for one canvas. It stays while the core keeps the canvas, its tab closed or not. */
export type Draft = {
  picks: Record<string, CanvasPick>;
  notes: Record<string, string>;
  /** The questions whose note is open. */
  noting: Record<string, boolean>;
  free: string;
  /** An answer that went, being changed. */
  editing: boolean;
  error: string;
  /** Being sent, taken back or its session started. */
  busy: boolean;
};

export type Tab = {
  key: number;
  /** The canvas an agent put up. */
  canvas: string;
  file: string;
  title: string;
  questions: CanvasQuestion[];
  page: CanvasPage | null;
  refusal: CanvasRefusal | null;
  /** The address its frame loads: the page's, and the file's time once it changed. */
  src: string;
  /** Its frame has drawn. */
  ready: boolean;
  /** Its file changed a moment ago. */
  fresh: boolean;
  /** How far it is scrolled, kept over a reload. */
  y: number;
  /** When the core last put it up, as read. */
  at: number;
};

export const tabs = reactive<Tab[]>([]);
export const current = ref<number | null>(null);
export const tab = computed(() => tabs.find((each) => each.key === current.value) ?? null);
const drafts = reactive(new Map<string, Draft>());
/** The link pressed in the canvas shown, waiting for the user's word; another canvas has none of it. */
export const link = ref<string | null>(null);
/** The tab closed with something decided in it and not sent: the user is asked first. */
export const asking = ref<number | null>(null);
watch(current, (key) => {
  link.value = null;
  if (asking.value !== key) asking.value = null;
});

let keys = 0;

const views = computed(() => snapshot.value?.canvases ?? []);

export function viewOf(each: Tab | null): CanvasView | null {
  return each ? (views.value.find((view) => view.id === each.canvas) ?? null) : null;
}

export function draftOf(id: string): Draft {
  let draft = drafts.get(id);
  if (!draft) {
    drafts.set(id, { picks: {}, notes: {}, noting: {}, free: "", editing: false, error: "", busy: false });
    draft = drafts.get(id)!;
  }
  return draft;
}

/** Its decisions can be made or changed now: nothing of it is on its way. */
export function open(view: CanvasView, draft: Draft): boolean {
  return view.stand === "waiting" || view.stand === "failed" || view.stand === "closed" || (draft.editing && view.stand === "sent");
}

/* ---------- the tabs ---------- */

/** Shows canvas `id`, in its tab or a new one; `behind` the one shown, when there is one. */
export async function showCanvas(id: string, behind = false): Promise<void> {
  const known = tabs.find((each) => each.canvas === id);
  if (known) {
    front(known.key, behind);
    return;
  }
  const at = views.value.find((view) => view.id === id)?.at ?? 0;
  const opened = await api.canvasOpen(id);
  if (!opened) return;
  // Asked for twice before the first came: one tab.
  const twin = tabs.find((each) => each.canvas === id);
  if (twin) {
    if (opened.page) void api.canvasPageClose(opened.page.id);
    front(twin.key, behind);
    return;
  }
  add({ ...opened, canvas: id, at }, behind);
}

function front(key: number, behind: boolean): void {
  if (!behind || current.value === null) current.value = key;
}

function add(made: Pick<Tab, "canvas" | "file" | "title" | "questions" | "page" | "refusal" | "at">, behind: boolean): void {
  const key = ++keys;
  tabs.push({ key, canvas: made.canvas, file: made.file, title: made.title, questions: made.questions, page: made.page, refusal: made.refusal, at: made.at, src: made.page?.url ?? "", ready: false, fresh: false, y: 0 });
  front(key, behind);
}

/** Closes a tab; what was picked for its canvas stays, and so does the canvas. True when none is left. */
export function closeTab(key: number): boolean {
  const at = tabs.findIndex((each) => each.key === key);
  if (at < 0) return !tabs.length;
  const [gone] = tabs.splice(at, 1);
  frames.delete(key);
  if (gone.page) void api.canvasPageClose(gone.page.id);
  if (current.value === key) current.value = (tabs[at] ?? tabs[at - 1])?.key ?? null;
  return !tabs.length;
}

/** Puts what the canvases stand in away: their own window, else the floating one (CanvasWin). */
export const shell = { hide: (): void => void api.canvasHide() };

/** Closes a tab and leaves its canvas (an answer that went, or is on its way): the last one closed
 * puts the window away. */
export function close(key: number): void {
  if (tabs.some((each) => each.key === key) && closeTab(key)) shell.hide();
}

/** ⌘W and a tab's ×: a canvas that still waits on the user waits no more and goes into the past ones;
 * one with decisions not sent asks first, and closes once told so again (a second ⌘W). An
 * answer on its way or gone keeps its canvas as it is. */
export function shut(key: number): void {
  const each = tabs.find((one) => one.key === key);
  if (!each) return;
  const stand = viewOf(each)?.stand;
  const draft = draftOf(each.canvas);
  if (draft.busy || (stand !== "waiting" && stand !== "failed" && stand !== "ended")) close(key);
  else if (asking.value !== key && decided(draft)) {
    current.value = key;
    asking.value = key;
  } else drop(key);
}

/** Closes a tab and puts its canvas away, whatever was decided in it: the picks stay in this page. */
export function drop(key: number): void {
  const each = tabs.find((one) => one.key === key);
  if (!each) return;
  asking.value = null;
  void api.canvasPutAway(each.canvas);
  close(key);
}

function decided(draft: Draft): boolean {
  return Object.keys(draft.picks).length > 0 || [draft.free, ...Object.values(draft.notes)].some((text) => text.trim() !== "");
}

/* ---------- which is shown ---------- */

/** The side shows the list of canvases in place of the decisions. */
export const listing = ref(false);
export const failed = ref("");
/** Canvases on their way up: the one asked for is what the window comes up with. */
let coming = 0;

/** Shows canvas `id`; `behind`: an agent put it up while the user looks at another, so that one, the
 * list and what the window says stay as they are. */
export async function show(id: string, behind = false): Promise<void> {
  if (!behind) {
    listing.value = false;
    failed.value = "";
  }
  coming++;
  await showCanvas(id, behind)
    .catch((reason) => (failed.value = String(reason)))
    .finally(() => coming--);
}

/** Nothing open as the window comes up: the canvas that waits longest at the top of the list. */
export function first(): void {
  if (tabs.length || coming) return;
  const waiting = openCanvases.value.find(waitsOnUser) ?? openCanvases.value[0];
  if (waiting) void show(waiting.id);
}

export function pickTab(key: number): void {
  current.value = key;
}

/** What the core says of the canvases open: one taken off the list closes, one put up again has its
 * questions read anew, the picks that still answer one kept. */
watch(views, (now) => {
  for (const each of [...tabs]) {
    const view = now.find((one) => one.id === each.canvas);
    if (!view) closeTab(each.key);
    else {
      each.title = view.title;
      if (view.at !== each.at) void again(each, view.at);
    }
  }
  for (const id of [...drafts.keys()]) if (!now.some((view) => view.id === id)) drafts.delete(id);
});

async function again(each: Tab, at: number): Promise<void> {
  each.at = at;
  const id = each.canvas;
  const opened = await api.canvasOpen(id).catch(() => null);
  if (!opened) return;
  // A page that shows stays the one it is: its file's time says when to read it again.
  if (each.page && opened.page) void api.canvasPageClose(opened.page.id);
  else {
    each.page = opened.page;
    each.src = opened.page?.url ?? "";
    each.ready = false;
  }
  each.refusal = opened.refusal && !each.page ? opened.refusal : null;
  each.questions = opened.questions;
  const draft = draftOf(id);
  draft.editing = false;
  for (const key of Object.keys(draft.picks)) {
    const question = opened.questions.find((one) => one.id === key);
    if (!question || !answers(question, draft.picks[key])) delete draft.picks[key];
  }
}

let reloads = 0;

/** ⌘R: the page of the canvas shown is read again from its file, scrolled where it was. What is
 * picked and written beside it stays. One whose file couldn't be read is tried again. */
export function reload(): void {
  const each = tab.value;
  if (!each) return;
  if (!each.page) return void again(each, each.at);
  each.ready = false;
  each.src = `${each.page.url}?${each.page.stamp}-${++reloads}`;
}

/** The pages open, looked at every so often while the window shows: one whose file changed is read again. */
const LOOK_MS = 1500;
const FRESH_MS = 6000;
let looking: number | undefined;

async function look(): Promise<void> {
  const pages = tabs.filter((each) => each.page);
  if (!pages.length) return;
  const stamps = await api.canvasStamps(pages.map((each) => each.page!.id)).catch(() => null);
  if (!stamps) return;
  for (const each of pages) {
    const stamp = each.page && stamps[each.page.id];
    // Gone for a moment (a file is often written by putting another in its place): kept as it shows.
    if (!each.page || !stamp || stamp === each.page.stamp) continue;
    each.page.stamp = stamp;
    each.src = `${each.page.url}?${stamp}`;
    each.fresh = true;
    window.setTimeout(() => (each.fresh = false), FRESH_MS);
  }
}

watch(
  visible,
  (on) => {
    window.clearInterval(looking);
    if (!on) return;
    void look();
    looking = window.setInterval(() => void look(), LOOK_MS);
  },
  { immediate: true },
);

/* ---------- the decisions ---------- */

/** Whether `pick` is an answer to `question` (the core looks at it again, `decided`). */
export function answers(question: CanvasQuestion, pick: CanvasPick | undefined): boolean {
  const known = (id: unknown): boolean => question.options?.some((option) => option.id === id) ?? false;
  switch (question.type) {
    case "single":
      return known(pick);
    case "multi":
      return Array.isArray(pick) && pick.length > 0 && pick.every(known);
    case "yesno":
      return typeof pick === "boolean";
    case "number":
      return typeof pick === "number" && pick >= (question.min ?? -Infinity) && pick <= (question.max ?? Infinity);
    case "text":
      return typeof pick === "string" && pick.trim() !== "";
  }
}

export function picked(question: CanvasQuestion, option: CanvasOption, draft: Draft): boolean {
  const pick = draft.picks[question.id];
  return Array.isArray(pick) ? pick.includes(option.id) : pick === option.id;
}

/** An option pressed, beside the canvas or on it: picked, or let go again. */
export function press(question: CanvasQuestion, option: CanvasOption, draft: Draft): void {
  draft.error = "";
  const on = picked(question, option, draft);
  if (question.type === "multi") {
    const had = Array.isArray(draft.picks[question.id]) ? (draft.picks[question.id] as string[]) : [];
    // In the order they are listed, whatever order they were pressed in.
    const next = (question.options ?? []).map((each) => each.id).filter((id) => (id === option.id ? !on : had.includes(id)));
    if (next.length) draft.picks[question.id] = next;
    else delete draft.picks[question.id];
  } else if (on) delete draft.picks[question.id];
  else draft.picks[question.id] = option.id;
}

/** What the agent would pick, for every question still open. */
export function pickRecommended(questions: CanvasQuestion[], draft: Draft): void {
  draft.error = "";
  for (const question of questions) {
    if (question.recommended === undefined || answers(question, draft.picks[question.id])) continue;
    const pick = question.recommended;
    draft.picks[question.id] = Array.isArray(pick) ? [...pick] : pick;
  }
}

export function decision(draft: Draft): CanvasDecision {
  return { picks: { ...draft.picks }, notes: { ...draft.notes }, free: draft.free };
}

/* ---------- what passes to and from the frames ---------- */

const frames = new Map<number, HTMLIFrameElement>();

export function holdFrame(key: number, frame: Element | null): void {
  if (frame) frames.set(key, frame as HTMLIFrameElement);
}

function tell(key: number, message: Record<string, unknown>): void {
  // The frame has no origin of its own to name.
  frames.get(key)?.contentWindow?.postMessage(message, "*");
}

/** The canvas's view goes to the element an option is shown by. */
export function goTo(anchor: string | undefined): void {
  if (!anchor || current.value === null) return;
  tell(current.value, { t: "go", id: anchor, still: matchMedia("(prefers-reduced-motion: reduce)").matches });
}

/** The options' elements, for the frame to mark: which can be picked, and which are. */
const marks = computed(() => {
  const each = tab.value;
  const view = viewOf(each);
  if (!each || !view) return [];
  const draft = draftOf(each.canvas);
  const pick = open(view, draft);
  return each.questions.flatMap((question) => (question.options ?? []).filter((option) => option.anchor).map((option) => ({ q: question.id, o: option.id, id: option.anchor!, pick, on: picked(question, option, draft) })));
});
watch([marks, current], () => mark());

function mark(): void {
  if (current.value !== null) tell(current.value, { t: "anchors", list: marks.value.map((each) => ({ ...each })) });
}

/** Presses in the canvas shown, as its frame tells them: the user is at it, not only its page's script. */
export const pressed = ref(0);

export type FrameKey = "escape" | "send" | "toggle" | "close" | "reload";

/** The keyboard is in the canvas shown: a key it tells of was pressed there, not made up while the
 * user types beside it. */
export function atFrame(): boolean {
  return current.value !== null && !!document.activeElement && frames.get(current.value) === document.activeElement;
}

/** A message of a frame's: null when it is none, or one this window does itself; else the key
 * pressed in the canvas shown, or the question a board of it was picked for. */
export function heard(event: MessageEvent): { key: FrameKey } | { question: string } | null {
  const each = tabs.find((one) => frames.get(one.key)?.contentWindow === event.source);
  const said = event.data as Record<string, unknown> | null;
  if (!each || typeof said !== "object" || said?.canvas !== 1) return null;
  if (said.t === "ready") {
    drawn(each);
    return null;
  }
  if (said.t === "scroll") {
    if (typeof said.y === "number" && Number.isFinite(said.y)) each.y = Math.max(0, said.y);
    return null;
  }
  // A canvas behind another has nobody at it.
  if (each !== tab.value) return null;
  if (said.t === "press") {
    pressed.value++;
    return null;
  }
  if (said.t === "link") {
    if (typeof said.url === "string" && /^https?:\/\//i.test(said.url)) link.value = said.url.slice(0, 2000);
    return null;
  }
  if (said.t === "key") return said.key === "escape" || said.key === "send" || said.key === "toggle" || said.key === "close" || said.key === "reload" ? { key: said.key } : null;
  if (said.t !== "pick") return null;
  const view = viewOf(each);
  const question = each.questions.find((one) => one.id === said.q);
  const option = question?.options?.find((one) => one.id === said.o);
  if (!view || !question || !option || !open(view, draftOf(each.canvas))) return null;
  press(question, option, draftOf(each.canvas));
  return { question: question.id };
}

/** A frame has its page: shown, marked, and where it was scrolled to before its file changed. */
export function drawn(each: Tab): void {
  each.ready = true;
  if (each === tab.value) mark();
  if (each.y) tell(each.key, { t: "scroll", y: each.y });
}
