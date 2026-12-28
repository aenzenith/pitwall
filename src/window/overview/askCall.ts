// What a session waits on, in the Overview's call (OverviewCall, kind `session`, and kind `lap` for
// a lap's run in a tab) and in its own look (CallAsk): a permission or a question as a few rows to
// pick from, never the chat or the terminal around it. Two sources give it:
// - a chat tab (Pitwall's own chat over stream-json): its first card waiting on the user, from the
//   chat's store, answered through the chat's own `chat_answer` as its card would answer it
//   (PermissionCard, QuestionCard);
// - a terminal tab (Claude Code's or Codex's TUI; a lap's run in a tab of the laps', lapCall): the
//   dialog its screen shows (lib/screenAsk), read off the xterm the page holds, answered by the
//   keys the user would press in the tab, written to it as typed (`write_terminal`). A screen that
//   can't be read leaves the call to lend the tab itself (`lost`).
// What is read is held here only, while the call is up.

import { computed, onBeforeUnmount, reactive, ref, shallowRef, watch, type ComputedRef, type Ref } from "vue";

import { alwaysOffer, commandExtras, field, mcpArguments, mcpOf, ownWords, placeKey } from "../../lib/chat/cards";
import { relativePath } from "../../lib/chat/composer";
import type { CanUseToolRequest, ChatAnswer, ChatPending } from "../../lib/chat/wire";
import { agentKey } from "../../lib/format";
import { t, type Key } from "../../lib/i18n";
import { panelMeasure } from "../../lib/panel";
import { keysFor, readScreenAsk, type ScreenAsk } from "../../lib/screenAsk";
import { api } from "../../lib/store";
import { followScreen, screenOf } from "../../lib/terminals";
import { partOf } from "../../lib/agentParts";
import { agentOf, type Agent } from "../../lib/types";

export type AskRow = {
  key: string;
  /** Its digit. */
  n: number;
  label: string;
  description: string;
  /** A row that takes words: a question's own answer (`free`), a no with words for Claude (`tell`). */
  input: "free" | "tell" | null;
  deny: boolean;
  /** A multiple choice's box; null for a single choice. */
  checked: boolean | null;
  /** A form's single choice: the answer it holds (a question gone back to), kept apart from the
   * row the keys and the pointer rest on. */
  chosen: boolean;
};

/** A form's question, by its header. */
export type AskTab = { key: string; label: string; done: boolean };

export type Ask = {
  /** Changes when what is asked does (a form's tab shown, too): the rows start again. */
  id: string;
  /** The section's label: "Needs permission · Bash", "Question · Scope". */
  head: string;
  /** A permission's sentence, or the question. */
  lead: string;
  question: boolean;
  command: string;
  notes: string[];
  rows: AskRow[];
  multi: boolean;
  /** The row the keys start on. */
  start: number;
  /** The keys only point: a click answers (`requires_user_interaction`). */
  strict: boolean;
  /** Digits only point, Return answers (`default_to_no`). */
  points?: boolean;
  /** What Esc does, in words. */
  esc: string;
  /** The send button's words (a multiple choice, a form of several questions); null: none. */
  submit: string | null;
  /** It may be pressed: every question has its answer. */
  ready: boolean;
  /** A form's questions (null: a single one), and the one shown. */
  tabs: AskTab[] | null;
  tab: number;
  /** The question a form's Next goes on to (the first one after this one still open, else the
   * next one); null on its last question and outside a form. */
  next: number | null;
  /** The question shown has its answer (a choice, a tick, words typed): Next may be pressed. */
  answered: boolean;
  /** The words a row's field holds as it comes up (a form keeps each question's). */
  draft: string;
  /** A row's field, empty. */
  hint: (row: AskRow) => string;
};

export type AskSource = {
  ask: ComputedRef<Ask | null>;
  pick: (row: AskRow, words?: string) => void;
  toggle: (row: AskRow) => void;
  submit: (words: string) => void;
  esc: () => void;
  /** A form's question shown. */
  go: (tab: number) => void;
  /** The words in a row's field, as they are typed. */
  words: (text: string) => void;
  /** An answer is on its way: the rows wait. */
  sent: Ref<boolean>;
};

/** A mode Claude offers to switch to, in the chat's words for it (PermissionCard's). */
const MODE_KEYS: Record<string, Key> = {
  acceptEdits: "chatInput.mode.acceptEdits",
  plan: "chatInput.mode.plan",
  auto: "chatInput.mode.auto",
  default: "chatInput.mode.default",
  dontAsk: "chatInput.mode.dontAsk",
};

const permissionHead = (tool: string | null): string => (tool ? t("overview.call.askPermission", { tool }) : t("overview.road.permission"));
const questionHead = (header: string): string => (header ? t("overview.call.askQuestion", { header }) : t("overview.road.asking"));

/** Where a form's Next goes from question `at` of `count`: the first one after it still open
 * (`open`), else the one after it; none from the last. */
function nextOf(at: number, count: number, open: (at: number) => boolean): number | null {
  if (at >= count - 1) return null;
  for (let to = at + 1; to < count; to++) if (open(to)) return to;
  return at + 1;
}

/* ---------- a chat's card ---------- */

type Question = { question: string; header: string; options: { label: string; description: string }[]; multi: boolean };

/** AskUserQuestion's questions, as QuestionCard reads them. */
function questionsOf(request: CanUseToolRequest): Question[] {
  const list = request.input?.questions;
  if (!Array.isArray(list)) return [];
  return list.flatMap((raw) => {
    if (!raw || typeof raw !== "object") return [];
    const each = raw as Record<string, unknown>;
    if (typeof each.question !== "string") return [];
    const options = Array.isArray(each.options)
      ? each.options.flatMap((option) => {
          if (!option || typeof option !== "object") return [];
          const one = option as Record<string, unknown>;
          return typeof one.label === "string" ? [{ label: one.label, description: typeof one.description === "string" ? one.description : "" }] : [];
        })
      : [];
    return [{ question: each.question, header: typeof each.header === "string" ? each.header : "", options, multi: each.multiSelect === true }];
  });
}

/** What a permission is for, in one line or block: the command, the file, the address. */
function permissionTarget(request: CanUseToolRequest, path: string): string {
  const input = request.input && typeof request.input === "object" ? request.input : {};
  switch (request.tool_name) {
    case "Bash":
      return field(input, "command");
    case "Edit":
    case "Write":
    case "MultiEdit":
    case "NotebookEdit":
      return relativePath(field(input, "file_path") || field(input, "notebook_path"), path);
    case "WebFetch":
      return field(input, "url");
    case "WebSearch":
      return field(input, "query");
  }
  for (const key of ["file_path", "path", "notebook_path", "url", "pattern", "query", "command", "skill", "description"]) {
    const value = field(input, key);
    if (value) return key.endsWith("path") ? relativePath(value, path) : value;
  }
  return "";
}

/** Whether the rows here show all a chat's card asks for: a shim's request for file changes, more
 * access or a tool Pitwall has no view of is answered in the chat, which shows it whole. */
export function shownHere(request: CanUseToolRequest): boolean {
  if (request.tool_name === "ExitPlanMode") return false;
  if (!partOf(agentOf(request.agent)).shimChat || request.tool_name === "AskUserQuestion" || mcpOf(request)) return true;
  if (request.tool_name === "Bash") return !!field(request.input ?? {}, "command") && !commandExtras(request);
  return ["Edit", "Write", "WebFetch", "WebSearch"].includes(request.tool_name) && !!permissionTarget(request, "");
}

/** A chat's first card waiting on the user (a permission or a question), and its answers. */
export function useChatAsk(asked: { pending: () => ChatPending | null; path: () => string; answer: (pending: ChatPending, given: ChatAnswer) => Promise<void> }): AskSource {
  const sent = ref(false);
  /** A form's question shown, and of each question what was picked and the words typed for it
   * (QuestionCard's `picks` and "Other"). */
  const tab = ref(0);
  const picks = reactive<Record<number, string[]>>({});
  const drafts = reactive<Record<number, string>>({});

  const request = computed(() => {
    const pending = asked.pending();
    return pending?.request.subtype === "can_use_tool" ? pending.request : null;
  });
  watch(
    () => asked.pending()?.requestId,
    () => {
      sent.value = false;
      tab.value = 0;
      for (const key of Object.keys(picks)) delete picks[Number(key)];
      for (const key of Object.keys(drafts)) delete drafts[Number(key)];
    },
  );

  const questions = computed(() => (request.value?.tool_name === "AskUserQuestion" ? questionsOf(request.value) : []));

  /** A question's answer as the CLI takes it: a choice's label, several joined with ", ", the
   * user's own words (QuestionCard: `answerOf`). */
  function answerOf(at: number): string {
    const q = questions.value[at];
    const words = (drafts[at] ?? "").trim();
    const picked = picks[at] ?? [];
    if (!q) return "";
    return q.multi ? [...picked, ...(words ? [words] : [])].join(", ") : (picked[0] ?? words);
  }
  const ready = computed(() => questions.value.length > 0 && questions.value.every((_, at) => !!answerOf(at)));

  const ask = computed<Ask | null>(() => {
    const pending = asked.pending();
    const r = request.value;
    if (!pending || !r) return null;
    if (r.tool_name === "AskUserQuestion") {
      const all = questions.value;
      const at = Math.min(tab.value, all.length - 1);
      const q = all[at];
      if (!q) return null;
      const picked = picks[at] ?? [];
      // A single choice's answer: the choice picked, else the words typed (`answerOf`).
      const own = !q.multi && !picked.length && !!(drafts[at] ?? "").trim();
      const rows: AskRow[] = q.options.map((option, i) => ({ key: `o${i}`, n: i + 1, label: option.label, description: option.description, input: null, deny: false, checked: q.multi ? picked.includes(option.label) : null, chosen: !q.multi && picked[0] === option.label }));
      rows.push({ key: "other", n: rows.length + 1, label: t("chatInput.question.other"), description: "", input: "free", deny: false, checked: null, chosen: own });
      const form = all.length > 1;
      return {
        id: `${pending.requestId}:${at}`,
        head: questionHead(q.header),
        lead: q.question,
        question: true,
        command: "",
        notes: q.multi ? [t("chatInput.question.multi")] : [],
        rows,
        multi: q.multi,
        start: q.multi ? 0 : Math.max(0, rows.findIndex((row) => row.label === picked[0])),
        strict: false,
        esc: t("chatInput.question.decline"),
        submit: q.multi || form ? t("chatInput.send") : null,
        ready: form ? ready.value : !!answerOf(at),
        tabs: form ? all.map((each, i) => ({ key: `q${i}`, label: each.header || t("chatInput.question.tab", { n: i + 1 }), done: !!answerOf(i) })) : null,
        tab: at,
        next: form ? nextOf(at, all.length, (i) => !answerOf(i)) : null,
        answered: !!answerOf(at),
        draft: drafts[at] ?? "",
        hint: () => t("chatInput.question.otherHint"),
      };
    }
    if (r.tool_name === "ExitPlanMode") return null;
    const mcp = mcpOf(r);
    // A card of Codex's chat, behind the shim: its "always" and its words are the shim's.
    const codex = partOf(agentOf(r.agent)).shimChat;
    const tells = partOf(agentOf(r.agent)).tellsNo;
    const tool = r.display_name || (mcp ? `${mcp.server} · ${mcp.tool}` : r.tool_name);
    const offer = alwaysOffer(r);
    const input = r.input && typeof r.input === "object" ? r.input : {};
    const doing = r.tool_name === "Bash" ? field(input, "description") : (r.description ?? "").trim();
    const notes = [codex ? (r.title ?? "") : "", doing, r.decision_reason ? t("chatInput.perm.reason", { reason: r.decision_reason }) : "", r.blocked_path ? t("chatInput.perm.blocked", { path: r.blocked_path }) : ""].filter(Boolean);
    const rows: AskRow[] = [{ key: "yes", n: 1, label: t("chatInput.perm.yes"), description: "", input: null, deny: false, checked: null, chosen: false }];
    // A Codex chat's "always" answers at once and goes where its row says: to this chat alone, or
    // to what Codex keeps.
    if (offer && codex) {
      for (const place of offer.places) {
        const kept = place === "session" ? [] : [`${t("chatInput.perm.place")}: ${t(placeKey(r, place))}`];
        rows.push({ key: `always:${place}`, n: rows.length + 1, label: t(place === "session" ? "chatInput.perm.alwaysSession" : "chatInput.perm.always"), description: [...kept, ...offer.rules].join(" · "), input: null, deny: false, checked: null, chosen: false });
      }
    } else if (offer) {
      const label = offer.mode === "acceptEdits" ? t("chatInput.perm.alwaysEdits") : offer.mode ? t("chatInput.perm.alwaysMode", { mode: t(MODE_KEYS[offer.mode] ?? "chatInput.mode.default") }) : t("chatInput.perm.always");
      rows.push({ key: "always", n: 2, label, description: [...offer.rules, ...offer.directories.map((dir) => relativePath(dir, asked.path()))].join(", "), input: null, deny: false, checked: null, chosen: false });
    }
    rows.push({ key: "no", n: rows.length + 1, label: t(tells ? "chatInput.perm.deny" : "chatInput.perm.denyNow"), description: "", input: tells ? "tell" : null, deny: true, checked: null, chosen: false });
    return {
      id: pending.requestId,
      head: permissionHead(tool),
      lead: t(agentKey("sessions.card.permissionTool", r.agent ?? "claude"), { tool }),
      question: false,
      command: mcp && codex ? mcpArguments(r) : permissionTarget(r, asked.path()),
      notes: notes.filter((note, at) => notes.indexOf(note) === at),
      rows,
      multi: false,
      start: r.default_to_no ? rows.length - 1 : 0,
      strict: !!r.requires_user_interaction,
      points: !!r.default_to_no,
      esc: t("chatInput.perm.stop"),
      submit: null,
      ready: false,
      tabs: null,
      tab: 0,
      next: null,
      answered: false,
      draft: "",
      hint: () => t(agentKey("chatInput.perm.tell", agentOf(r.agent))),
    };
  });

  function send(given: ChatAnswer): void {
    const pending = asked.pending();
    if (!pending || sent.value) return;
    sent.value = true;
    void asked.answer(pending, given).finally(() => {
      if (asked.pending()?.requestId === pending.requestId) sent.value = false;
    });
  }

  /** Every question's answer, sent together as the CLI takes them (QuestionCard: `submit`). */
  function sendAnswers(): void {
    if (!ready.value) return;
    const answers = Object.fromEntries(questions.value.map((q, at) => [q.question, answerOf(at)]));
    send({ kind: "allow", input: { answers, ...(request.value ? ownWords(request.value, questions.value, (at) => drafts[at] ?? "") : {}) } });
  }

  /** On to the first question after this one still without an answer (none: it stays). */
  function nextOpen(): void {
    const all = questions.value;
    for (let step = 1; step < all.length; step++) {
      const at = (tab.value + step) % all.length;
      if (!answerOf(at)) {
        tab.value = at;
        return;
      }
    }
  }

  /** A question answered (a choice, or the user's own words): a single question is sent at once,
   * a form's goes on to the next question still open. */
  function answered(choice: string | null, words: string): void {
    const at = tab.value;
    const q = questions.value[at];
    if (!q) return;
    if (choice === null && !words.trim()) return;
    picks[at] = choice === null ? [] : [choice];
    drafts[at] = choice === null ? words.trim() : "";
    if (questions.value.length === 1) sendAnswers();
    else nextOpen();
  }

  function pick(row: AskRow, words = ""): void {
    const r = request.value;
    if (!r || sent.value) return;
    if (r.tool_name === "AskUserQuestion") {
      const q = questions.value[tab.value];
      // A multiple choice's own words go with its ticks: Return sends a single question.
      if (q?.multi) {
        drafts[tab.value] = words;
        if (questions.value.length === 1) sendAnswers();
        else nextOpen();
        return;
      }
      return answered(row.input === "free" ? null : row.label, words);
    }
    if (row.key === "yes") return send({ kind: "allow" });
    if (row.key.startsWith("always")) {
      const offer = alwaysOffer(r);
      const place = offer?.places.find((each) => row.key === `always:${each}`) ?? offer?.initial;
      if (offer && place) send({ kind: "allow", always: { suggestions: offer.suggestions, destination: place } });
      return;
    }
    send({ kind: "deny", message: words.trim(), interrupt: false });
  }

  function toggle(row: AskRow): void {
    const at = tab.value;
    const q = questions.value[at];
    if (!q?.multi || row.input) return;
    const now = picks[at] ?? [];
    picks[at] = now.includes(row.label) ? now.filter((each) => each !== row.label) : q.options.map((each) => each.label).filter((each) => each === row.label || now.includes(each));
  }

  function submit(words: string): void {
    if (questions.value[tab.value]?.multi) drafts[tab.value] = words;
    sendAnswers();
  }

  function go(to: number): void {
    if (to >= 0 && to < questions.value.length) tab.value = to;
  }

  /** Words typed for a single choice take the place of the choice picked before them (its mark goes
   * too): what shows in the field is what goes. */
  function words(text: string): void {
    if (request.value?.tool_name !== "AskUserQuestion") return;
    drafts[tab.value] = text;
    if (text.trim() && !questions.value[tab.value]?.multi) picks[tab.value] = [];
  }

  function esc(): void {
    const r = request.value;
    if (!r) return;
    send(r.tool_name === "AskUserQuestion" ? { kind: "deny", message: "", interrupt: false } : { kind: "deny", message: "", interrupt: true });
  }

  return { ask, pick, toggle, submit, esc, go, words, sent };
}

/* ---------- a terminal's dialog ---------- */

/** How long a screen is given to show its dialog before the call lends the tab instead, and how
 * long a dialog shown may be unreadable (its screen changed to one this can't read). */
const READ_MS = 900;
const LOST_MS = 1500;
/** Between the keys of one answer (a choice, its words, Return), so that the TUI takes each alone. */
const KEY_GAP_MS = 120;
/** An answer the screen didn't take: the rows can be picked again. */
const RETRY_MS = 2500;
/** How long the dialog stays off the screen after an answer before the answer counts as taken. */
const GONE_MS = 600;

/**
 * A terminal tab's dialog as its screen shows it (`id`, null: none), for the agent's permission or
 * question (`tool` as the hook names it), with `lost` once it can't be read (the call lends the tab)
 * and `taken` once an answer sent from here took it off the screen: the call is done with, though
 * the agent may still count as waiting (Codex's permission lasts until its tool has run).
 * `size`: the size a tab of no panel is seen at (a lap's run, lapCall), else the panel's; a tab this
 * page has no view of yet is told it, so that its program draws its screen anew at that size.
 */
export function useScreenAsk(asked: {
  id: () => number | null;
  agent: () => Agent;
  tool: () => string | null;
  question: () => boolean;
  size?: () => { cols: number; rows: number } | null;
}): AskSource & { lost: Ref<boolean>; taken: Ref<boolean> } {
  const screen = shallowRef<ScreenAsk | null>(null);
  const lost = ref(false);
  const sent = ref(false);
  const taken = ref(false);
  /** The last read found the dialog on the screen. */
  let showing = false;
  /** Sent from here (a multiple choice's Submit, a form's send): its review is confirmed as it
   * comes up. A form that reaches its review by its last answer shows it, its send button on. */
  let submitted = 0;
  /** The words in the dialog's own-answer field, not in the tab yet, and the dialog they are for. */
  let typing = { ask: "", text: "" };
  let stop: (() => void) | null = null;
  let frame = 0;
  let readTimer: number | undefined;
  let lostTimer: number | undefined;
  let retryTimer: number | undefined;
  let goneTimer: number | undefined;
  const timers = new Set<number>();

  function write(data: string): void {
    const id = asked.id();
    if (id !== null) void api.writeTerminal(id, data).catch(() => undefined);
  }

  function later(ms: number, run: () => void): void {
    const timer = window.setTimeout(() => {
      timers.delete(timer);
      run();
    }, ms);
    timers.add(timer);
  }

  function reread(): void {
    frame = 0;
    const id = asked.id();
    const read = id === null ? null : screenOf(id);
    const found = read ? readScreenAsk(read.lines, asked.question(), read.lit) : null;
    const was = screen.value;
    showing = !!found;
    if (found) {
      window.clearTimeout(lostTimer);
      lostTimer = undefined;
      window.clearTimeout(goneTimer);
      goneTimer = undefined;
      if (found.review && Date.now() - submitted < 4000) {
        submitted = 0;
        write(keysFor.pick(found.rows[0]));
        return;
      }
      if (!was || JSON.stringify(was) !== JSON.stringify(found)) {
        // Another dialog, or this one moved (a box ticked): what was sent has come.
        if (was && (was.question !== found.question || was.command !== found.command || was.rows.length !== found.rows.length || was.review !== found.review || was.tab !== found.tab)) sent.value = false;
        screen.value = found;
      }
    } else if (was && sent.value) {
      // Answered from here and gone from the screen: once it stays gone (the answer's keys all
      // written), the answer was taken, and its rows are never offered again.
      if (goneTimer === undefined) goneTimer = window.setTimeout(gone, GONE_MS);
    } else if (was && !sent.value && lostTimer === undefined) {
      lostTimer = window.setTimeout(() => {
        lostTimer = undefined;
        if (!sent.value) lost.value = true;
      }, LOST_MS);
    }
  }

  function gone(): void {
    goneTimer = undefined;
    if (showing || !sent.value) return;
    if (timers.size) {
      goneTimer = window.setTimeout(gone, GONE_MS);
      return;
    }
    window.clearTimeout(retryTimer);
    taken.value = true;
  }

  function schedule(): void {
    if (!frame) frame = window.requestAnimationFrame(reread);
  }

  watch(
    asked.id,
    (id) => {
      stop?.();
      stop = null;
      screen.value = null;
      lost.value = false;
      taken.value = false;
      window.clearTimeout(readTimer);
      window.clearTimeout(lostTimer);
      window.clearTimeout(goneTimer);
      lostTimer = goneTimer = undefined;
      if (id === null) return;
      const size = asked.size ? asked.size() : panelMeasure.size();
      const fresh = !!asked.size && screenOf(id) === null;
      stop = followScreen(id, size, schedule);
      if (fresh && size) void api.resizeTerminal(id, size.cols, size.rows).catch(() => undefined);
      reread();
      readTimer = window.setTimeout(() => {
        if (!screen.value) lost.value = true;
      }, READ_MS);
    },
    { immediate: true },
  );

  onBeforeUnmount(() => {
    stop?.();
    window.cancelAnimationFrame(frame);
    window.clearTimeout(readTimer);
    window.clearTimeout(lostTimer);
    window.clearTimeout(retryTimer);
    window.clearTimeout(goneTimer);
    for (const timer of timers) window.clearTimeout(timer);
  });

  const ask = computed<Ask | null>(() => {
    const s = screen.value;
    if (!s) return null;
    const agent = asked.agent();
    const tool = asked.tool();
    const question = asked.question() || s.review;
    const form = s.tabs.length > 0;
    // A multiple choice's own words are typed in the tab, not here; a form's review is its answers
    // and the send button, not the TUI's own Submit and Cancel.
    const shown = form && s.review ? [] : s.rows.filter((row) => !(s.multi && row.free));
    const rows = shown.map<AskRow>((row) => ({ key: `r${row.n}`, n: row.n, label: row.free ? t("chatInput.question.other") : row.label, description: row.description, input: row.free ? "free" : null, deny: row.deny, checked: row.checked, chosen: !s.multi && row.chosen }));
    const chosen = s.rows.find((row) => row.chosen) ?? s.rows[s.cursor];
    return {
      id: `${s.tab}|${s.header}|${s.question}|${s.command}|${s.review}|${s.rows.map((row) => row.label).join("|")}`,
      head: form && s.review ? t("chatInput.question.send") : question ? questionHead(s.header) : permissionHead(tool),
      lead: question ? s.question : tool ? t(agentKey("sessions.card.permissionTool", agent), { tool }) : t(agentKey("overview.banner.permission", agent)),
      question,
      command: question ? "" : s.command,
      notes: s.review ? s.answers : s.note ? [s.note] : [],
      rows,
      multi: s.multi,
      start: Math.max(0, rows.findIndex((row) => row.n === chosen?.n)),
      strict: false,
      esc: question ? t("chatInput.question.decline") : t("chatInput.perm.stop"),
      submit: s.multi || form ? t("chatInput.send") : null,
      ready: form ? s.tabs.every((each) => each.done) : s.rows.some((row) => row.checked),
      tabs: form ? s.tabs.map((each, i) => ({ key: `t${i}`, label: each.label, done: each.done })) : null,
      tab: s.tab,
      next: form && !s.review ? nextOf(s.tab, s.tabs.length, (i) => !s.tabs[i].done) : null,
      answered: !!s.tabs[s.tab]?.done || s.rows.some((row) => row.checked === true),
      draft: "",
      hint: () => t("chatInput.question.otherHint"),
    };
  });

  function answering(): void {
    sent.value = true;
    window.clearTimeout(retryTimer);
    retryTimer = window.setTimeout(() => (sent.value = false), RETRY_MS);
  }

  function pick(row: AskRow, words = ""): void {
    const s = screen.value;
    const own = s?.rows.find((each) => each.n === row.n);
    if (!s || !own || sent.value) return;
    const typed = words.replace(/[\r\n]+/g, " ").trim();
    if (row.input === "free" && !typed) return;
    answering();
    write(keysFor.pick(own));
    if (row.input === "free") {
      later(KEY_GAP_MS, () => write(typed));
      later(2 * KEY_GAP_MS, () => write("\r"));
    }
  }

  function toggle(row: AskRow): void {
    const own = screen.value?.rows.find((each) => each.n === row.n);
    if (own && !sent.value) write(keysFor.pick(own));
  }

  /** A form left or sent with words typed and no Return yet: they are that question's answer first, as
   * Return gives them, or the choice picked there before would go in their place. */
  function giveTyped(): boolean {
    const shown = ask.value;
    const free = shown?.rows.find((row) => row.input === "free");
    if (!shown?.tabs || !free || sent.value || typing.ask !== shown.id || !typing.text.trim()) return false;
    const { text } = typing;
    typing = { ask: "", text: "" };
    pick(free, text);
    return true;
  }

  function words(text: string): void {
    typing = { ask: ask.value?.id ?? "", text };
  }

  /** A multiple choice from its Submit line; a form from its Submit tab (its review: "Submit
   * answers", its first choice). The review that comes up is confirmed. */
  function submit(): void {
    const s = screen.value;
    if (!s || sent.value || giveTyped()) return;
    answering();
    if (s.tabs.length && s.review) return write(keysFor.pick(s.rows[0]));
    submitted = Date.now();
    write(s.tabs.length ? keysFor.tab(s, s.tabs.length) : keysFor.submit(s));
  }

  function go(to: number): void {
    const s = screen.value;
    if (giveTyped()) return;
    if (s && !sent.value && to !== s.tab && to >= 0 && to <= s.tabs.length) write(keysFor.tab(s, to));
  }

  function esc(): void {
    if (sent.value) return;
    answering();
    write(keysFor.esc);
  }

  return { ask, pick, toggle, submit, esc, go, words, sent, lost, taken };
}
