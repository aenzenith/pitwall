// A ClickUp task open in Pitwall (window/board/task/TaskWindow): what the core reads of it, what is
// written to it, and the task as the window holds it. Nothing here is kept but in the page's memory:
// the task goes as the window closes; a comment or a description being written stays until it is sent.

import { listen } from "@tauri-apps/api/event";
import { onBeforeUnmount, onMounted, reactive, ref, shallowRef, watch, type Ref } from "vue";

import { pageAsked } from "./checkpoint";
import { failureOf, failureText, type ClickUpFailure } from "./clickup";
import { dayName } from "./day";
import { t } from "./i18n";
import { invoke } from "./invoke";
import { cardRequest } from "./panel";
import { board, loadBoard } from "./store";

export type Person = { id: number; name: string };
export type StatusInfo = { name: string; kind: string };
export type TaskRef = { id: string; name: string };
/** `card`: the board's card that holds it. */
export type SubTask = { id: string; name: string; status: StatusInfo; people: Person[]; due: number | null; card: string | null };
export type CheckItem = { id: string; name: string; done: boolean; depth: number };
export type Checklist = { id: string; name: string; items: CheckItem[] };
export type TaskFile = { id: string; name: string; size: number | null; image: boolean; url: string };
/** A custom field: `kind` ClickUp's word for its type, `edit` whether Pitwall writes that type. */
export type TaskField = { id: string; name: string; kind: string; value: unknown; options: TaskRef[]; edit: boolean };

/** `nests`: it takes subtasks of its own. */
export type TaskView = {
  id: string;
  name: string;
  status: StatusInfo;
  list: string;
  listName: string;
  space: string;
  parent: TaskRef | null;
  description: string;
  people: Person[];
  due: number | null;
  priority: number | null;
  tags: string[];
  points: number | null;
  subtasks: SubTask[];
  checklists: Checklist[];
  files: TaskFile[];
  fields: TaskField[];
  card: string | null;
  nests: boolean;
};

/** What a task can be given; `me` the token's account. */
export type TaskChoices = { statuses: StatusInfo[]; people: Person[]; tags: string[]; me: number | null };

/** A comment: `named` whom it names (as `@Name` in its text), `whole` said here in full, so it can be
 * edited, `given` whom it is assigned to, `mine` the account's own. */
export type Said = {
  id: string;
  who: string;
  mine: boolean;
  at: number | null;
  text: string;
  named: Person[];
  whole: boolean;
  given: Person | null;
  resolved: boolean;
  replies: Said[];
  replyCount: number;
};
export type TalkFrom = { at: number; id: string };
/** A page of a task's comments, the oldest first; `before`: where the page before it begins. */
export type Talk = { comments: Said[]; before: TalkFrom | null };

export type TaskChange =
  | { kind: "name" | "description"; to: string; was: string }
  | { kind: "status"; to: string }
  | { kind: "people"; add: number[]; rem: number[] }
  | { kind: "due" | "priority" | "points"; to: number | null }
  | { kind: "tag"; name: string; on: boolean }
  | { kind: "field"; id: string; to: unknown };

export type CheckChange =
  | { kind: "addList"; name: string }
  | { kind: "nameList"; list: string; name: string }
  | { kind: "dropList"; list: string }
  | { kind: "add"; list: string; name: string }
  | { kind: "name"; list: string; item: string; name: string }
  | { kind: "tick"; list: string; item: string; on: boolean }
  | { kind: "drop"; list: string; item: string };

/** A change's answer: the task as it stands after it, none when it was written and couldn't be read. */
type After = Promise<TaskView | null>;

export const taskApi = {
  view: (task: string) => invoke<TaskView>("clickup_view_task", { task }),
  choices: (list: string, space: string) => invoke<TaskChoices>("clickup_choices", { list, space }),
  change: (task: string, change: TaskChange): After => invoke("clickup_change", { task, change }),
  subtaskAdd: (task: string, name: string): After => invoke("clickup_subtask_add", { task, name }),
  subtaskDelete: (task: string, subtask: string): After => invoke("clickup_subtask_delete", { task, subtask }),
  check: (task: string, change: CheckChange): After => invoke("clickup_check_change", { task, change }),
  talk: (task: string, before: TalkFrom | null = null) => invoke<Talk>("clickup_talk", { task, before }),
  replies: (comment: string) => invoke<Said[]>("clickup_replies", { comment }),
  say: (task: string, under: string | null, text: string, named: Person[]) => invoke("clickup_say", { task, under, text, named }),
  saidEdit: (comment: string, text: string, named: Person[]) => invoke("clickup_said_edit", { comment, text, named }),
  saidDelete: (comment: string) => invoke("clickup_said_delete", { comment }),
  saidResolve: (comment: string, on: boolean) => invoke("clickup_said_resolve", { comment, on }),
  filesPick: (task: string): After => invoke("clickup_files_pick", { task }),
  fileShow: (url: string) => invoke<string>("clickup_file_show", { url }),
  fileOpen: (url: string) => invoke("clickup_file_open", { url }),
  draft: (task: string, card: string | null, words: string) => invoke<string>("clickup_draft", { task, card, words }),
  draftCancel: () => invoke("clickup_draft_cancel"),
};

/* ---------- the window ---------- */

/** A task to open: `card` the one it was opened from, `write` with the keyboard in the comment box. */
export type TaskAsk = { task: string; card: string | null; write?: boolean };

/** The task the window shows (WindowApp mounts it); null while it is closed. */
export const taskAsked = ref<TaskAsk | null>(null);

let listening = false;

/** The notification of a new comment was clicked (core: `reveal-task`): its card on the board, and
 * its task open over it. Heard once for the window's life (WindowApp). */
export async function listenTask(): Promise<void> {
  if (listening) return;
  listening = true;
  await listen<{ card?: string | null }>("reveal-task", async (event) => {
    pageAsked.value = "board";
    // The click made the window: its board may still be on its way.
    if (!board.value) await loadBoard();
    const card = board.value?.find((known) => known.id === event.payload.card);
    if (!card) return;
    cardRequest.value = { id: card.id, path: card.path };
    if (card.clickup) taskAsked.value = { task: card.clickup.id, card: card.id };
  });
}

/* ---------- words being written ---------- */

type Under = { id: string; who: string } | null;
/** One of the account's comments written anew in the box; `kept`, `under`: what stood there before. */
export type SaidEdit = { id: string; named: Person[]; kept: string; under: Under };
/** What is being written to a task and not sent: a comment (under one, `under`; `editing` one that is
 * there already), a description and the one it is written over. The page's memory alone. */
export type TaskDraft = { comment: string; under: Under; editing: SaidEdit | null; description: string | null; was: string };

const drafts = new Map<string, TaskDraft>();

export function draftOf(task: string): TaskDraft {
  const kept = drafts.get(task);
  if (kept) return kept;
  const fresh = reactive<TaskDraft>({ comment: "", under: null, editing: null, description: null, was: "" });
  drafts.set(task, fresh);
  return fresh;
}

/* ---------- the task as the window holds it ---------- */

/** How often the task shown is read again. */
const EVERY_MS = 60_000;
/** The least time between two readings the window's return asks for. */
const RETURN_MS = 5_000;
/** How long "Undo" shows after a change. */
const UNDO_MS = 12_000;

export type OpenTask = ReturnType<typeof useTask>;

/** The task `id` names, read as it changes, once a minute and as the window comes back, and written
 * one change after another: a change shows at once (`guess`), and ClickUp's own answer after it. */
export function useTask(id: Ref<string>) {
  const view = shallowRef<TaskView | null>(null);
  const choices = shallowRef<TaskChoices | null>(null);
  /** It couldn't be read at all. */
  const failure = ref<ClickUpFailure | null>(null);
  /** A change that didn't go, said until the next one. */
  const notice = ref("");
  const undo = shallowRef<{ text: string; back: () => void } | null>(null);
  /** The changes on their way. */
  const working = ref(0);
  let queue: Promise<unknown> = Promise.resolve();
  /** The task as ClickUp last had it, before the guesses on the screen now. */
  let known: TaskView | null = null;
  let readAt = 0;
  /** Counts the changes sent and come back: a reading asked for before one shows what was. */
  let turn = 0;
  let choicesOf = "";
  /** A change on the screen didn't go since the task was last shown as ClickUp has it. */
  let missed = false;
  let undoTimer: ReturnType<typeof setTimeout> | undefined;

  function forgetUndo(): void {
    clearTimeout(undoTimer);
    undo.value = null;
  }

  function show(next: TaskView): void {
    view.value = known = next;
    missed = false;
    failure.value = null;
    const place = `${next.list}/${next.space}`;
    if (choicesOf === place) return;
    choicesOf = place;
    taskApi.choices(next.list, next.space).then(
      (read) => choicesOf === place && (choices.value = read),
      () => choicesOf === place && (choicesOf = ""),
    );
  }

  /** False when it couldn't be read. */
  async function read(): Promise<boolean> {
    const task = id.value;
    const asked = turn;
    readAt = Date.now();
    try {
      const next = await taskApi.view(task);
      // One asked for before a change, or while one is on its way, would take it off the screen.
      if (task === id.value && ((!working.value && asked === turn) || !view.value)) show(next);
      return true;
    } catch (reason) {
      if (task !== id.value) return false;
      const failed = failureOf(reason);
      // Gone from ClickUp, or out of the account's reach: what stood here is no longer the task.
      if (!view.value || failed.kind === "notFound") {
        view.value = known = null;
        failure.value = failed;
      }
      return false;
    }
  }

  /** `send`, after those before it. `other`: it answers with another task than the one shown. */
  function run(send: () => Promise<TaskView | null | void>, options: { guess?: (task: TaskView) => TaskView; other?: boolean } = {}): Promise<ClickUpFailure | null> {
    const task = id.value;
    notice.value = "";
    if (options.guess && view.value) view.value = options.guess(view.value);
    working.value += 1;
    turn += 1;
    const sent = queue.then(async (): Promise<ClickUpFailure | null> => {
      let failed: ClickUpFailure | null = null;
      let after: TaskView | null = null;
      try {
        after = (await send()) ?? null;
      } catch (reason) {
        failed = failureOf(reason);
      }
      working.value -= 1;
      turn += 1;
      // A clash is the text's own to say, beside both texts; the rest is said even when another
      // task shows by now.
      if (failed && failed.kind !== "clash") {
        notice.value = failureText(failed);
        forgetUndo();
      }
      if (failed && task === id.value) missed = true;
      if (task !== id.value) return failed;
      // One that went is how ClickUp has the task now, even while others wait behind it.
      if (after && !options.other && after.id === task) known = after;
      if (working.value) return failed;
      if (after && !options.other && after.id === task) show(after);
      // Neither the change went nor the task could be read: what the screen guessed isn't so.
      else if (!(await read()) && missed && known && task === id.value && !working.value) show(known);
      return failed;
    });
    queue = sent;
    return sent;
  }

  /** A change that "Undo" takes back for a while: `text` says what was done. */
  function offerUndo(text: string, back: () => void): void {
    clearTimeout(undoTimer);
    undo.value = {
      text,
      back: () => {
        forgetUndo();
        back();
      },
    };
    undoTimer = setTimeout(forgetUndo, UNDO_MS);
  }

  watch(
    id,
    () => {
      view.value = known = null;
      missed = false;
      failure.value = null;
      notice.value = "";
      forgetUndo();
      void read();
    },
    { immediate: true },
  );

  function onReturn(): void {
    if (!document.hidden && Date.now() - readAt > RETURN_MS && !working.value) void read();
  }

  let timer: ReturnType<typeof setInterval> | undefined;
  onMounted(() => {
    timer = setInterval(() => !document.hidden && !working.value && void read(), EVERY_MS);
    window.addEventListener("focus", onReturn);
  });
  onBeforeUnmount(() => {
    clearInterval(timer);
    clearTimeout(undoTimer);
    window.removeEventListener("focus", onReturn);
  });

  return { id, view, choices, failure, notice, undo, working, read, run, offerUndo };
}

/* ---------- words and small helpers ---------- */

/** A person as the window names them: the account itself is "You". */
export function personName(person: Person, me: number | null | undefined): string {
  return person.id === me ? t("clickup.task.you") : person.name || t("clickup.someone");
}

export function isDone(status: StatusInfo): boolean {
  return status.kind === "done" || status.kind === "closed";
}

/** The status a subtask's box gives it: ticked the list's closed one (else its done one), unticked
 * its first open one. */
export function tickedStatus(statuses: StatusInfo[], done: boolean): string | undefined {
  const of = (kind: string): string | undefined => statuses.find((status) => status.kind === kind)?.name;
  return done ? (of("closed") ?? of("done")) : (of("open") ?? of("custom"));
}

/** Past its day; one due today isn't. */
export function isLate(due: number | null | undefined, now = Date.now()): boolean {
  return !!due && dayName(due) < dayName(now);
}

/** A day picked as ClickUp is given it: its noon, the same day wherever the account's clock is. */
export function dayMoment(day: string): number {
  return new Date(`${day}T12:00:00`).getTime();
}

/** The people of `known` that `text` names as `@Name`; a longer name is never its shorter one. */
export function namedIn(text: string, known: Person[]): Person[] {
  let left = text;
  const found: Person[] = [];
  for (const person of [...known].sort((a, b) => b.name.length - a.name.length)) {
    if (!person.name || !left.includes(`@${person.name}`)) continue;
    found.push(person);
    left = left.split(`@${person.name}`).join(" ");
  }
  return found;
}

/** The name being typed after an `@` before the caret: where the `@` is and what follows it. */
export function namingAt(text: string, caret: number): { at: number; query: string } | null {
  const before = text.slice(0, caret);
  const at = before.lastIndexOf("@");
  if (at < 0 || (at > 0 && !/[\s(]/.test(before[at - 1]!))) return null;
  const query = before.slice(at + 1);
  return /\n/.test(query) || query.length > 40 ? null : { at, query };
}

/** The first page read again under the older ones already shown: each comment once, as last read. */
export function mergeTalk(shown: Said[], fresh: Said[]): Said[] {
  const first = fresh[0]?.at ?? null;
  const ids = new Set(fresh.map((said) => said.id));
  // Older ones alone: one missing from the page read again was deleted.
  const older = first === null ? [] : shown.filter((said) => !ids.has(said.id) && (said.at ?? 0) < first);
  return [...older, ...fresh];
}
