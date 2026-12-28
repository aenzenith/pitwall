// Google Chat as the main window holds it (window/gchat/*, Settings › Integrations › Google Chat):
// the chats' list, the talks on screen, what waits to go, what agents ask to send, what is typed
// and not sent. All of it is the page's memory: nothing here is written down, logged or handed on,
// and it goes as Google Chat is turned off or signed out of.
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { computed, reactive, ref, shallowReactive, shallowRef, watch } from "vue";

import { pageAsked } from "../checkpoint";
import { language, t, type Key } from "../i18n";
import { api, snapshot } from "../store";
import type { Agent, GChatAsk, GChatEmoji, GChatHeld, GChatKind, GChatMsg, GChatOut, GChatPeople, GChatPerson, GChatProblem, GChatRow, GChatSettings, GChatSide, GChatTalk, GChatView } from "../types";
import { plainWords, type Naming } from "./text";

/** The core's own, as it has them when none are stored. */
const DEFAULTS: GChatSettings = { on: false, ownClient: false, notify: "mentions", notifyText: true, overview: true, bar: false };

export const gchatSettings = computed<GChatSettings>(() => ({ ...DEFAULTS, ...snapshot.value?.settings.integrations?.gchat }));
/** On: its sidebar row, its page and the counts are there. */
export const gchatOn = computed(() => gchatSettings.value.on);
export const gchatSummary = computed(() => (gchatOn.value ? (snapshot.value?.gchat ?? null) : null));
/** Unread messages that want the user (direct ones, and those that name them). */
export const gchatFresh = computed(() => gchatSummary.value?.fresh ?? 0);

const EMPTY: GChatSide = { stand: "connecting", rows: [], listed: false, sections: [], people: {} };
export const side = shallowRef<GChatSide>(EMPTY);
export const view = ref<GChatView | null>(null);
export const outbox = ref<GChatOut[]>([]);
export const asks = ref<GChatAsk[]>([]);
/** An ask's words as the user corrected them, kept while it waits. */
export const askWords = new Map<string, string>();
/** Everyone met so far, by `users/…`. */
export const people = shallowReactive<GChatPeople>({});

export async function loadView(): Promise<void> {
  try {
    view.value = await api.gchatView();
  } catch {
    // Kept as it was.
  }
}

function meet(found: GChatPeople | undefined): void {
  for (const [user, person] of Object.entries(found ?? {})) {
    const known = people[user];
    if (!known || known.name !== person.name || known.photo !== person.photo || known.email !== person.email) people[user] = person;
  }
}
export { meet };

let sideAsked = false;
let sideAgain = false;

export async function loadSide(): Promise<void> {
  if (sideAsked) {
    sideAgain = true;
    return;
  }
  sideAsked = true;
  try {
    const next = await api.gchatSide();
    meet(next.people);
    if (next.me) meet({ [next.me.user]: next.me });
    side.value = next;
  } catch {
    // The list stays as it was; its stand says why nothing new comes.
  } finally {
    sideAsked = false;
    if (sideAgain) {
      sideAgain = false;
      void loadSide();
    }
  }
}

export function rowOf(space: string | null | undefined): GChatRow | null {
  return side.value.rows.find((row) => row.space === space) ?? null;
}

export const me = computed(() => side.value.me?.user ?? "");

export function personOf(user: string): GChatPerson | null {
  return people[user] ?? null;
}

export function nameOf(user: string): string {
  return people[user]?.name || t("gchat.someone");
}

/** The names a message's words are drawn with: those it carries itself first. */
export function namingOf(msg?: Pick<GChatMsg, "named"> | null): Naming {
  return { nameOf: (user) => people[user]?.name || msg?.named[user] || null, me: me.value, picture: customPicture };
}

/** A chat's initials: of a name's first two words. */
export function initials(name: string): string {
  const words = name.replace(/[^\p{L}\p{N}\s]/gu, " ").trim().split(/\s+/).filter(Boolean);
  if (!words.length) return "·";
  const letters = words.length > 1 ? [...words[0]][0] + [...words[words.length - 1]][0] : [...words[0]].slice(0, 2).join("");
  return letters.toLocaleUpperCase(language.value);
}

export function hueOf(id: string): number {
  let sum = 7;
  for (const letter of id) sum = (sum * 31 + (letter.codePointAt(0) ?? 0)) % 360;
  return sum;
}

/* ---------- pictures: a person's, asked for once and held while the page lives ---------- */

const photos = shallowReactive(new Map<string, string | null>());
const PHOTOS = 400;

export function photoOf(user: string): string | null {
  if (!people[user]?.photo) return null;
  const held = photos.get(user);
  if (held !== undefined) return held;
  photos.set(user, null);
  if (photos.size > PHOTOS) photos.delete(photos.keys().next().value as string);
  void api.gchatPhoto(user).then((src) => photos.set(user, src), () => undefined);
  return null;
}

/** The company's own emojis, asked for as the picker or a message first wants one. */
export const customs = ref<GChatEmoji[]>([]);
let customsAsked = false;
export async function loadCustoms(again = false): Promise<void> {
  if (customsAsked && !again) return;
  customsAsked = true;
  try {
    customs.value = await api.gchatEmojis();
  } catch {
    customs.value = [];
  }
}
export function customPicture(emoji: string): string | null {
  if (!emoji) return null;
  if (!customsAsked) queueMicrotask(() => void loadCustoms());
  return customs.value.find((each) => each.name === emoji || each.title === emoji)?.picture ?? null;
}

/* ---------- the talks on screen ---------- */

export type TalkState = { talk: GChatTalk | null; loading: boolean; older: boolean; problem: GChatProblem | null; /** What was read up to as it was opened: the "New" line stands there. */ mark: number };
export const talks = reactive(new Map<string, TalkState>());
/** How many panes show a talk; one nobody shows is let go of. */
const shown = new Map<string, number>();

export function problemOf(error: unknown): GChatProblem {
  const word = String(error).replace(/^Error:\s*/, "");
  return (PROBLEMS as readonly string[]).includes(word) ? (word as GChatProblem) : "server";
}
const PROBLEMS = ["off", "signedOut", "expired", "token", "setup", "notEnabled", "scope", "auth", "denied", "limited", "notFound", "offline", "timeout", "server", "tooLong", "tooBig", "keyring", "noClient", "cancelled", "busy", "refused", "unsure", "agent"] as const;

export function problemText(problem: GChatProblem): string {
  return t(`gchat.problem.${problem}` as Key);
}

/** A pane shows `space`: its talk is read, and let go of when the last pane leaves it. */
export async function openTalk(space: string): Promise<void> {
  shown.set(space, (shown.get(space) ?? 0) + 1);
  const before = talks.get(space);
  if (before?.talk) before.mark = before.talk.readAt;
  if (!before) talks.set(space, { talk: null, loading: true, older: false, problem: null, mark: 0 });
  await readTalk(space, true);
}

export async function readTalk(space: string, opening = false): Promise<void> {
  const state = talks.get(space);
  if (!state) return;
  state.loading = !state.talk;
  try {
    const talk = await api.gchatOpen(space);
    meet(talk.people);
    if (talks.get(space) !== state) return;
    state.talk = talk;
    state.problem = null;
    if (opening) state.mark = talk.readAt;
  } catch (error) {
    state.problem = problemOf(error);
  } finally {
    state.loading = false;
  }
}

export function leaveTalk(space: string): void {
  const left = (shown.get(space) ?? 1) - 1;
  if (left > 0) shown.set(space, left);
  else {
    shown.delete(space);
    talks.delete(space);
  }
}

async function talkMoved(space: string): Promise<void> {
  for (const each of space ? [space] : [...talks.keys()]) {
    const state = talks.get(each);
    if (!state?.talk) continue;
    try {
      const talk = await api.gchatTalk(each);
      meet(talk.people);
      if (talks.get(each) === state) state.talk = talk;
    } catch {
      // The next round says why.
    }
  }
}

/** A page of older messages. True when it brought some, or the chat's beginning. */
export async function olderTalk(space: string): Promise<boolean> {
  const state = talks.get(space);
  if (!state?.talk || state.older || state.talk.end) return false;
  const before = state.talk.msgs.length;
  state.older = true;
  try {
    const talk = await api.gchatOlder(space);
    meet(talk.people);
    state.talk = talk;
    return talk.end || talk.msgs.length > before;
  } catch (error) {
    say(problemText(problemOf(error)));
    return false;
  } finally {
    state.older = false;
  }
}

/** Bumped as something moved in a talk ("" in all of them): a thread or an info pane reads again. */
export const moved = ref<{ space: string; n: number }>({ space: "", n: 0 });

/* ---------- which chat the user looks at ---------- */

/** The page's own chat, and what its middle column shows. */
export type Place = "talk" | "home" | "mentions" | "search";
export const place = ref<Place>("home");
export const picked = ref<string | null>(null);
/** The panes that show a talk now, the one used last at the end. */
const looking = reactive<string[]>([]);
const focused = ref(typeof document === "undefined" ? true : document.hasFocus());

export function lookAt(space: string): void {
  const at = looking.indexOf(space);
  if (at >= 0) looking.splice(at, 1);
  looking.push(space);
}
export function lookAway(space: string): void {
  const at = looking.indexOf(space);
  if (at >= 0) looking.splice(at, 1);
}
export const windowFocused = focused;

/** The chats that can be seen now, by the pane that draws each: an agent's ask shows there, and in a
 * dialog for every other chat. A thread or a chat's details (`aside`) show it only while the talk
 * itself isn't there to. */
const drawn = reactive(new Map<symbol, { space: string; aside: boolean }>());
export function talkSeen(pane: symbol, space: string | null, aside = false): void {
  if (space) drawn.set(pane, { space, aside });
  else drawn.delete(pane);
}
export const talksSeen = computed(() => new Set([...drawn.values()].map((each) => each.space)));
export const talksDrawn = computed(() => new Set([...drawn.values()].filter((each) => !each.aside).map((each) => each.space)));

export function openChat(space: string): void {
  picked.value = space;
  place.value = "talk";
  pageAsked.value = "gchat";
}

/** The settings' part is asked for from the page. */
export const gchatSettingsAsked = ref(false);

/* ---------- what is typed and not sent, by the box it stands in ---------- */

export type Box = {
  text: string;
  files: GChatHeld[];
  quote: GChatMsg | null;
  /** The quoted one is forwarded: it came back as it couldn't go, and may go without a word. */
  forward: boolean;
  /** The message being changed; what the box held before comes back after. */
  edit: GChatMsg | null;
  before: string;
};
const boxes = reactive(new Map<string, Box>());

export function boxOf(space: string, thread?: string | null): Box {
  const key = thread || space;
  const held = boxes.get(key);
  if (held) return held;
  boxes.set(key, { text: "", files: [], quote: null, forward: false, edit: null, before: "" });
  return boxes.get(key) as Box;
}

/** A space's description or guidelines as they are typed, until Google took them. */
export const infoWords = new Map<string, string>();

/** The files held in every box are kept from going stale in the core. */
function keepFiles(): void {
  const tokens = [...boxes.values()].flatMap((box) => box.files.map((file) => file.token));
  if (tokens.length) void api.gchatAttachKeep(tokens);
}

/* ---------- a word at the foot of the page ---------- */

export const said = ref<{ text: string; action?: { label: string; run: () => void }; n: number } | null>(null);
let saidTimer: ReturnType<typeof setTimeout> | undefined;
export function say(text: string, action?: { label: string; run: () => void }): void {
  said.value = { text, action, n: (said.value?.n ?? 0) + 1 };
  clearTimeout(saidTimer);
  saidTimer = setTimeout(() => (said.value = null), action ? 9000 : 5000);
}

/** Runs `act`, and says why when it fails. True when it went. */
export async function tried(act: () => Promise<unknown>): Promise<boolean> {
  try {
    await act();
    return true;
  } catch (error) {
    say(problemText(problemOf(error)));
    return false;
  }
}

/* ---------- the floating window ---------- */

export const floatOpen = ref(false);
/** The chats it has a tab for, and the one it shows. */
export const floatTabs = ref<string[]>([]);
export const floatAt = ref<string | null>(null);
export const floatAsked = ref(0);

export function floatChat(space: string): void {
  if (!floatTabs.value.includes(space)) floatTabs.value = [...floatTabs.value, space].slice(-6);
  floatAt.value = space;
  floatOpen.value = true;
  floatAsked.value += 1;
}

export function closeFloatTab(space: string): void {
  const at = floatTabs.value.indexOf(space);
  floatTabs.value = floatTabs.value.filter((each) => each !== space);
  if (floatAt.value === space) floatAt.value = floatTabs.value[Math.min(at, floatTabs.value.length - 1)] ?? null;
  if (!floatTabs.value.length) floatOpen.value = false;
}

/* ---------- words ---------- */

export const KIND_ICON: Record<GChatKind, "users" | "user" | "server"> = { space: "users", group: "users", direct: "user", app: "server" };

export function wordsOf(msg: GChatMsg): string {
  return plainWords(msg.text, namingOf(msg));
}

/** A message in a line: its words, else what it holds. */
export function lineOf(msg: GChatMsg): string {
  const words = wordsOf(msg).replace(/\s+/g, " ");
  if (words) return words;
  if (msg.files.length) return msg.files.map((file) => file.name).join(", ");
  return msg.cards.length ? t("gchat.msg.card") : "";
}

/** The page of Google Chat a message or a chat has. */
export async function openInGoogle(name: string): Promise<void> {
  await tried(async () => api.openUrl(await api.gchatPage(name)));
}

/* ---------- what the core tells ---------- */

export function listenGchat(): () => void {
  const stops: Array<Promise<() => void>> = [];
  const own = getCurrentWindow();
  stops.push(own.listen("gchat-changed", () => gchatOn.value && void loadSide().then(loadView)));
  stops.push(
    own.listen<{ space: string }>("gchat-talk", ({ payload }) => {
      void talkMoved(payload.space);
      moved.value = { space: payload.space, n: moved.value.n + 1 };
    }),
  );
  stops.push(own.listen<GChatOut[]>("gchat-outbox", ({ payload }) => (outbox.value = payload)));
  stops.push(own.listen<GChatAsk[]>("gchat-asks", ({ payload }) => {
      asks.value = payload;
      for (const id of askWords.keys()) if (!payload.some((ask) => ask.id === id)) askWords.delete(id);
    }));
  stops.push(listen<{ space: string }>("reveal-gchat", ({ payload }) => gchatOn.value && openChat(payload.space)));
  const focus = (): void => void (focused.value = document.hasFocus());
  addEventListener("focus", focus);
  addEventListener("blur", focus);
  const keep = setInterval(keepFiles, 10 * 60 * 1000);
  const offOn = watch(
    gchatOn,
    (on) => {
      if (on) {
        void loadView();
        void loadSide();
        void api.gchatOutbox().then((list) => (outbox.value = list), () => undefined);
        void api.gchatAsks().then((list) => (asks.value = list), () => undefined);
      } else forget();
    },
    { immediate: true },
  );
  // Signed out, or in as someone else: nothing of the account before stays on the page.
  const offWho = watch(
    () => gchatSettings.value.account?.user ?? "",
    (user, before) => {
      if (before && user !== before) forget();
      if (user) void loadSide();
    },
  );
  const offWatch = watch([() => looking[looking.length - 1] ?? null, focused, gchatOn], ([space, front, on]) => on && void api.gchatWatch(space, front), { immediate: true });
  return () => {
    offOn();
    offWho();
    offWatch();
    clearInterval(keep);
    removeEventListener("focus", focus);
    removeEventListener("blur", focus);
    for (const stop of stops) void stop.then((off) => off());
  };
}

function forget(): void {
  side.value = EMPTY;
  outbox.value = [];
  asks.value = [];
  askWords.clear();
  talks.clear();
  shown.clear();
  boxes.clear();
  infoWords.clear();
  photos.clear();
  for (const user of Object.keys(people)) delete people[user];
  customs.value = [];
  customsAsked = false;
  picked.value = null;
  place.value = "home";
  floatOpen.value = false;
  floatTabs.value = [];
  floatAt.value = null;
}

/* ---------- the dialogs over the page and the floating window (window/gchat/GChatDialogs) ---------- */

export type Sheet =
  | { kind: "new"; tab: "chat" | "space" }
  | { kind: "card"; msg: GChatMsg; space: string; give: Agent | null }
  | { kind: "forward"; msg: GChatMsg }
  | { kind: "confirm"; title: string; text: string; yes: string; danger?: boolean; run: () => Promise<unknown> }
  | { kind: "name"; title: string; label: string; value: string; yes: string; run: (value: string) => Promise<unknown> }
  | { kind: "emojis" };
export const sheet = shallowRef<Sheet | null>(null);
