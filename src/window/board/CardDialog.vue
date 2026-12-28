<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, shallowRef, watch } from "vue";

import AgentMark from "../../components/AgentMark.vue";
import Icon from "../../components/Icon.vue";
import KitSelect from "../../components/KitSelect.vue";
import Spinner from "../../components/Spinner.vue";
import { agentName, agentsOn } from "../../lib/agents";
import { cardAgent, columnLabel } from "../../lib/board";
import { useCardImages, useNoteImages } from "../../lib/cardImages";
import { pageAsked } from "../../lib/checkpoint";
import { canOpenTask, clickup, clickupOf, clickupReady, failureText, isTaskLink, matches, type TaskRow } from "../../lib/clickup";
import { taskAsked } from "../../lib/clickupTask";
import { useBackdropClose } from "../../lib/dialog";
import { useReturnFocus } from "../../lib/dialogFocus";
import { language, t } from "../../lib/i18n";
import { mailOn, mailPick } from "../../lib/mail";
import { createNoteEditor, type NoteBlock, type NoteEditor, type SlashAt } from "../../lib/noteEditor";
import { stamp } from "../../lib/period";
import { noteSaves } from "../../lib/cardNote";
import { composing, keys, primary } from "../../lib/platform";
import { partOf } from "../../lib/agentParts";
import { agentKey } from "../../lib/format";
import { choiceFor, modeLabel, modelLabel, projectAgent } from "../../lib/start";
import { api, board, snapshot } from "../../lib/store";
import type { Card } from "../../lib/types";
import NoteBlockMenu, { type BlockItem } from "./NoteBlockMenu.vue";
import ClickUpMark from "../settings/ClickUpMark.vue";

/**
 * Writes a card, or edits one (`card`), as a page: its title large and unboxed, what the card is
 * (its agent, who added it, its images) under it, and its note, drawn as Markdown and written where
 * it is clicked (lib/noteEditor). A new card goes to `path`; without one it asks which of
 * `projects` (`suggested` first chosen), and it never goes to a folder that isn't one of them.
 * Return in the title or ⌘↵ anywhere saves. Esc, Cancel or a click outside closes; with changes
 * not saved, the first Esc or click outside asks in the footer, and a second Esc closes without
 * saving. `prefill`: what a new card starts from (an error of the output), to be changed or saved
 * as it is.
 *
 * An image pasted into the note becomes `[Image #n]` at the caret, as in Claude Code's prompt, and
 * is drawn there as its picture; it goes to the agent with the card's text. It stays the card's
 * while the note names it.
 */
const props = defineProps<{ card: Card | null; path: string | null; suggested?: string | null; projects: Array<{ path: string; name: string }>; prefill?: { title: string; note: string } }>();
const emit = defineEmits<{ added: [card: Card]; close: [] }>();

const dialog = ref<HTMLDialogElement | null>(null);
const backdrop = useBackdropClose(dialog, () => leave());
useReturnFocus();
const titleInput = ref<HTMLTextAreaElement | null>(null);
const noteHost = ref<HTMLDivElement | null>(null);
const editor = shallowRef<NoteEditor | null>(null);

const initial = { title: props.card?.title ?? props.prefill?.title ?? "", note: props.card?.note ?? props.prefill?.note ?? "" };
const draft = ref({ ...initial, path: props.card?.path ?? props.path ?? props.suggested ?? props.projects[0]?.path ?? "" });
const error = ref("");
const titleMissing = ref(false);
const saving = ref(false);
/** Esc or a click outside with changes not saved: the footer asks. */
const asking = ref(false);

const heading = computed(() => t(props.card ? "board.dialog.editTitle" : "board.dialog.newTitle"));
const projectName = computed(() => props.projects.find((p) => p.path === draft.value.path)?.name ?? draft.value.path);
const project = computed(() => snapshot.value?.projects.find((p) => p.path === draft.value.path));
/** A new card on every project's board picks its project; one project's board knows it. */
const picksProject = computed(() => !props.card && props.path === null && props.projects.length > 1);
/** Where the card is: its project and its column (a new one goes to Up next). */
const where = computed(() => ({ project: picksProject.value ? t("board.allProjects") : projectName.value, column: t(columnLabel(props.card?.column ?? "queued", agentsOn.value)) }));

/** The agent the card goes to: the one it went to last, else its project's; and the model and
 * mode its last session started with, the parts that were chosen. */
const agent = computed(() => (props.card?.start ? cardAgent(props.card) : projectAgent(project.value)));
const notePlaceholder = computed(() => t(agentKey("board.dialog.notePlaceholder", agent.value)));
const agentStart = computed(() => {
  const start = props.card?.start;
  if (!start) return [];
  const which = agent.value;
  const choice = choiceFor(which, partOf(which).kept(start));
  return [choice.model ? modelLabel(which, choice.model) : null, choice.mode !== "normal" ? modeLabel(which, choice.mode) : null].filter((part): part is string => !!part);
});

/** A new card's project, one of `projects`: the chosen one, else the board's, the suggested one or
 * the first; empty when there is none. */
function listedPath(): string {
  const listed = (path: string | null | undefined): path is string => !!path && props.projects.some((p) => p.path === path);
  return [draft.value.path, props.path, props.suggested].find(listed) ?? props.projects[0]?.path ?? "";
}

// The chosen project left the list while the dialog was open: a listed one takes its place, in
// sight, so the card isn't written for a folder the board no longer shows.
watch(
  () => props.projects,
  () => {
    if (!props.card) draft.value.path = listedPath();
  },
);

/* ---------- ClickUp (Y3, lib/clickup): the card's task, found by its name or its link ---------- */

/** The task the card is bound to as the dialog has it: the card's own, one picked, or none. */
type Bond = { id: string; status: string; listName: string };
const initialTask: Bond | null = props.card?.clickup ? { id: props.card.clickup.id, status: props.card.clickup.status, listName: props.card.clickup.listName } : null;
const task = ref<Bond | null>(initialTask);
/** The row shows while ClickUp is on with a token, for a project bound to a list or a card bound
 * to a task; a project bound to none only shows the card's task, and lets it go. */
const cuBound = computed(() => (project.value ? (clickupOf(snapshot.value, project.value) ?? null) : null));
const cuShown = computed(() => clickupReady(snapshot.value) && (!!cuBound.value || !!task.value));
const cuQuery = ref("");
const cuTasks = ref<TaskRow[] | null>(null);
/** The list's tasks are on their way; a task picked, or a pasted link, is read. */
const cuLoading = ref(false);
const cuPicking = ref(false);
const cuOn = ref(0);
/** The list's tasks that hold what was typed, those on the board after the others. */
const cuResults = computed(() => {
  const text = cuQuery.value.trim();
  if (!text || isTaskLink(text) || !cuTasks.value) return [];
  return cuTasks.value.filter((row) => matches(row.name, text)).sort((a, b) => Number(a.board) - Number(b.board)).slice(0, 6);
});

/** Counts the new card's project (or its list) changing: an answer asked for before is that
 * project's, and is let go. */
let cuEpoch = 0;

/** The list's open tasks, read once, as the search begins. */
async function cuLoad(): Promise<void> {
  if (cuTasks.value || cuLoading.value || !cuBound.value) return;
  const epoch = cuEpoch;
  cuLoading.value = true;
  try {
    const rows = await clickup.tasks(draft.value.path);
    if (epoch === cuEpoch) cuTasks.value = rows;
  } catch (reason) {
    if (epoch === cuEpoch) error.value = failureText(reason);
  } finally {
    if (epoch === cuEpoch) cuLoading.value = false;
  }
}

/** The task being read, and the count of those asked for: only the last one binds the card. */
let cuReading: Promise<void> | null = null;
let cuAsked = 0;

/** What is being read is wanted no more: another text, a new task or another project. */
function cuForget(): void {
  cuAsked++;
  cuReading = null;
  cuPicking.value = false;
}

/** What the dialog itself put into the title and the note from the task picked: a field that
 * still holds it is the task's, and the next task picked writes over it; one the user wrote is
 * theirs and stays. */
const filled = { title: "", note: "" };

/** Task `id` (a result) or a pasted link: read whole, it binds the card and fills its title and
 * note with its name and description, where they are empty or still a task's. One a card holds
 * already is refused. The list may still be on its way: neither waits for the other. */
function cuPick(id: string): Promise<void> {
  cuForget();
  return (cuReading = cuRead(id, cuAsked));
}

async function cuRead(id: string, asked: number): Promise<void> {
  cuPicking.value = true;
  error.value = "";
  try {
    const picked = await clickup.task(id);
    if (asked !== cuAsked) return;
    if (picked.board && picked.id !== props.card?.clickup?.id) {
      error.value = t("clickup.error.onBoard");
      return;
    }
    task.value = { id: picked.id, status: picked.status, listName: picked.listName };
    cuQuery.value = "";
    const title = draft.value.title.trim();
    if (!title || title === filled.title) {
      draft.value.title = picked.name;
      filled.title = picked.name.trim();
      void nextTick(fitTitle);
    }
    const note = draft.value.note.trim();
    if (!note || note === filled.note) {
      draft.value.note = picked.note;
      filled.note = picked.note.trim();
      editor.value?.setText(picked.note);
    }
  } catch (reason) {
    if (asked === cuAsked) error.value = failureText(reason);
  } finally {
    if (asked === cuAsked) cuForget();
  }
}

/** A link in the search that bound nothing yet: a save reads it first. */
const cuLink = computed(() => (cuShown.value && cuBound.value && !task.value && !newOn.value && isTaskLink(cuQuery.value) ? cuQuery.value.trim() : ""));

// A new card's project changed (on every project's board), or its list: the tasks found are
// the other one's, and so is a task picked from them.
watch(
  () => `${draft.value.path}\n${cuBound.value?.list ?? ""}`,
  () => {
    cuEpoch++;
    cuTasks.value = null;
    cuLoading.value = false;
    cuForget();
    cuOn.value = 0;
    newTask.value = false;
    if (!props.card) task.value = null;
  },
);

function cuKey(event: KeyboardEvent): void {
  if (composing(event)) return;
  if (event.key === "ArrowDown" || event.key === "ArrowUp") {
    event.preventDefault();
    const count = cuResults.value.length;
    if (count) cuOn.value = (cuOn.value + (event.key === "ArrowDown" ? 1 : count - 1)) % count;
    return;
  }
  // ⌘↵ / Ctrl+↵ saves the card, as everywhere in the dialog: only a plain Return picks here.
  if (event.key !== "Enter" || event.metaKey || event.ctrlKey || event.altKey) return;
  event.preventDefault();
  const text = cuQuery.value.trim();
  if (isTaskLink(text)) {
    void cuPick(text);
    return;
  }
  const row = cuResults.value[cuOn.value];
  if (row && !row.board) void cuPick(row.id);
  // Nothing found: the one row offered is the new task, lit as the keys' pick.
  else if (!cuResults.value.length && text && cuTasks.value && newOffered.value) cuNew();
}

watch(cuQuery, (text) => {
  cuOn.value = 0;
  cuForget();
  // A link pasted whole is read at once.
  if (isTaskLink(text) && /\/t\/[A-Za-z0-9]+\/?$/.test(text.trim())) void cuPick(text.trim());
});

const cuChanged = computed(() => task.value?.id !== initialTask?.id);

/* A new task in the list, opened as the card is saved (lib/clickup `create`): offered while the
 * card has no task and none is on its way to ClickUp. What goes is ticked here as in the sheet;
 * its status is the column's, else the list's first open one. */
const newTask = ref(false);
const newNote = ref(true);
const newImages = ref(true);
const newAssign = ref(true);
const newOffered = computed(() => !!cuBound.value && !task.value && (!props.card || canOpenTask(props.card)));
const newOn = computed(() => newTask.value && newOffered.value);

function cuNew(): void {
  newTask.value = true;
  cuQuery.value = "";
}

// The search goes as a task is bound, and the keyboard was in it: outside the dialog no key of it
// works (⌘↵, Esc), so the title takes it.
watch(
  [task, newOn],
  () => {
    if (dialog.value?.open && !dialog.value.contains(document.activeElement)) titleInput.value?.focus();
  },
  { flush: "post" },
);

const dirty = computed(() => draft.value.title.trim() !== initial.title.trim() || draft.value.note.trim() !== initial.note.trim() || cuChanged.value || newOn.value);

// Writing on puts the question away.
watch(
  () => [draft.value.title, draft.value.note],
  () => {
    asking.value = false;
    if (draft.value.title.trim()) titleMissing.value = false;
  },
);

/* ---------- the title ---------- */

/** As tall as its lines: a long title wraps, as a page's does. */
function fitTitle(): void {
  const field = titleInput.value;
  if (!field) return;
  field.style.height = "auto";
  field.style.height = `${field.scrollHeight}px`;
}

/** One line of text: a line break pasted in is a space. */
function onTitleInput(): void {
  if (/[\r\n]/.test(draft.value.title)) draft.value.title = draft.value.title.replace(/[\r\n]+/g, " ");
  fitTitle();
}

/** Return saves, as the title field always did; ↓ at its end goes on to the note. */
function onTitleKey(event: KeyboardEvent): void {
  if (composing(event)) return;
  if (event.key === "Enter" && !event.shiftKey && !primary(event)) {
    event.preventDefault();
    void submit();
  } else if (event.key === "ArrowDown" && titleInput.value?.selectionStart === draft.value.title.length) {
    event.preventDefault();
    editor.value?.focus();
  }
}

/* ---------- the note ---------- */

/** The card's saved images, and those pasted here: the note draws the ones it names. */
const saved = useCardImages(() => props.card);
const note = computed({ get: () => draft.value.note, set: (text: string) => (draft.value.note = text) });
const { shots, onPaste, remove: removeImage, settled, taken } = useNoteImages(
  note,
  () => editor.value?.field ?? null,
  (message) => (error.value = message),
  () => saved.value,
);

// The note changed from outside the editor (an image taken out by its button): the editor follows.
watch(note, (text) => editor.value?.setText(text));
// Another project picked, whose agent is another: the empty note names it.
watch(notePlaceholder, (text) => editor.value?.setPlaceholder(text));
watch(
  [shots, editor],
  () => editor.value?.setImages(new Map(shots.value.map((shot) => [shot.n, shot.src]))),
  { deep: true },
);

/* ---------- the block menu ---------- */

type BlockDef = BlockItem & { words: string[] };

const BLOCKS = computed<BlockDef[]>(() => [
  { block: "heading", icon: "heading", label: t("board.dialog.block.heading"), markup: "##", words: ["heading", "title", "h"] },
  { block: "bullets", icon: "list", label: t("board.dialog.block.bullets"), markup: "-", words: ["list", "bullet", "-"] },
  { block: "numbers", icon: "list-ordered", label: t("board.dialog.block.numbers"), markup: "1.", words: ["numbered", "ordered", "1"] },
  { block: "todo", icon: "checklist", label: t("board.dialog.block.todo"), markup: "[ ]", words: ["todo", "task", "check", "["] },
  { block: "code", icon: "editor", label: t("board.dialog.block.code"), markup: "```", words: ["code", "`"] },
  { block: "quote", icon: "quote", label: t("board.dialog.block.quote"), markup: ">", words: ["quote", ">"] },
]);

const slash = ref<SlashAt | null>(null);
const slashIndex = ref(0);

/** For matching what was typed: lower case in the app's language, without accents (`bas` finds
 * "Başlık"). */
function folded(text: string): string {
  return text
    .toLocaleLowerCase(language.value)
    .normalize("NFD")
    .replace(/\p{M}/gu, "")
    .replace(/ı/g, "i");
}

/** The blocks what was typed after the `/` matches: by a word of their name, or the English one. */
const blockItems = computed<BlockItem[]>(() => {
  const query = slash.value ? folded(slash.value.query) : "";
  return BLOCKS.value.filter((item) => !query || folded(item.label).split(/\s+/).some((word) => word.startsWith(query)) || folded(item.label).startsWith(query) || item.words.some((word) => word.startsWith(query)));
});

watch(
  () => slash.value?.query,
  () => (slashIndex.value = 0),
);

/** Where the menu stands within the dialog: under the `/`, or over it when the window's bottom is
 * too near. */
const menuPlace = computed(() => {
  const at = slash.value;
  const box = dialog.value?.getBoundingClientRect();
  if (!at || !box) return { left: 0, top: 0 };
  const height = 24 + 10 + blockItems.value.length * 32;
  const below = at.bottom + 6;
  const top = below + height > window.innerHeight - 8 ? at.top - 6 - height : below;
  return { left: Math.max(8, Math.min(at.left - box.left - 10, box.width - 256)), top: top - box.top };
});

function pickBlock(block: NoteBlock): void {
  editor.value?.applyBlock(block);
}

/* ---------- open, save, close ---------- */

onMounted(() => {
  if (noteHost.value) {
    editor.value = createNoteEditor(noteHost.value, {
      doc: initial.note,
      placeholder: notePlaceholder.value,
      label: t("board.dialog.note"),
      imageLabel: (n) => t("board.image", { n }),
      removeLabel: (n) => t("board.dialog.removeImage", { n }),
      onChange: (text) => (draft.value.note = text),
      onSubmit: () => void submit(),
      onPaste,
      onRemoveImage: removeImage,
      onOpenLink: (url) => void api.openUrl(url).catch(() => {}),
      onSlash: (at) => (slash.value = at),
      onSlashMove: (by) => {
        const count = blockItems.value.length;
        if (!count) return false;
        slashIndex.value = (slashIndex.value + by + count) % count;
        return true;
      },
      onSlashPick: () => {
        const item = blockItems.value[slashIndex.value];
        if (!item) return false;
        pickBlock(item.block);
        return true;
      },
    });
  }
  dialog.value?.showModal();
  // The caret after the title's last letter, none of it selected: a key typed adds to it.
  titleInput.value?.focus();
  titleInput.value?.setSelectionRange(draft.value.title.length, draft.value.title.length);
  void nextTick(fitTitle);
  window.addEventListener("resize", fitTitle);
});

onBeforeUnmount(() => {
  window.removeEventListener("resize", fitTitle);
  editor.value?.destroy();
  editor.value = null;
});

const pasteKeys = keys("mod+V");
const saveKeys = keys("mod+Enter");

/** The note's saves: what an agent adds to it meanwhile is kept. */
const saves = noteSaves(initial.note);

async function submit(): Promise<void> {
  if (saving.value) return;
  // Its task's link is read first: the card is never saved without the task it names. One that
  // can't be read says why, and the card waits.
  if (cuLink.value) {
    saving.value = true;
    await (cuReading ?? cuPick(cuLink.value));
    saving.value = false;
    if (!task.value || !dialog.value?.open) return;
  }
  const title = draft.value.title.trim();
  const text = draft.value.note.trim();
  if (!title) {
    titleMissing.value = true;
    asking.value = false;
    titleInput.value?.focus();
    return;
  }
  if (props.card && title === props.card.title && text === props.card.note && !cuChanged.value && !newOn.value) {
    dialog.value?.close();
    return;
  }
  const path = listedPath();
  if (!props.card && !path) {
    error.value = t("board.noProjects");
    return;
  }

  saving.value = true;
  error.value = "";
  try {
    await settled();
    // An image that couldn't be read took its token out of the note, and says so.
    if (error.value) return;
    const images = taken(text);
    let saved = props.card?.id ?? null;
    if (props.card) {
      const { id, title: was, note: old } = props.card;
      if (title !== was || text !== old || images.length) {
        await api.boardEdit(id, title, saves.next(text, board.value?.find((card) => card.id === id)?.note ?? initial.note), images);
        saves.saved();
      }
      // Its task, bound or let go: nothing of the card but that.
      if (cuChanged.value) await (task.value ? clickup.link(props.card.id, task.value.id) : clickup.unlink(props.card.id));
    } else if (task.value) emit("added", await clickup.add(path, title, text, images, task.value.id));
    else {
      const added = await api.boardAdd(path, title, text, images);
      saved = added.id;
      emit("added", added);
    }
    // The card is saved: its task is asked for once, in the background. One ClickUp turns down
    // here leaves the card as it is, offering it again in its details.
    if (newOn.value && saved) await clickup.create([saved], { note: newNote.value, images: newImages.value, assign: newAssign.value, status: null }).catch(() => 0);
    dialog.value?.close();
  } catch (failure) {
    error.value = typeof failure === "string" ? failure : failureText(failure);
  } finally {
    saving.value = false;
  }
}

/** Esc, Cancel's neighbour and a click outside: closes, but with changes not saved asks first, in
 * the footer; asked already, it closes. */
function leave(): void {
  if (saving.value) return;
  if (dirty.value && !asking.value) {
    asking.value = true;
    return;
  }
  dialog.value?.close();
}

/* ---------- Posta: the mail a card was made from, found again by its Message-ID ---------- */

const mailBusy = ref(false);
const mailGone = ref(false);

/** Opens Posta on the card's mail; with changes not saved, the footer asks first. */
async function openMail(): Promise<void> {
  if (!props.card?.mail || mailBusy.value) return;
  if (dirty.value) {
    leave();
    return;
  }
  mailBusy.value = true;
  try {
    const id = await api.mailCardOpen(props.card.id);
    mailGone.value = !id;
    if (!id) return;
    mailPick.value = id;
    pageAsked.value = "mail";
    dialog.value?.close();
  } catch {
    mailGone.value = true;
  } finally {
    mailBusy.value = false;
  }
}

/** Cancel closes as it says, whatever was written. */
function cancel(): void {
  dialog.value?.close();
}

/** ⌘↵ saves from anywhere; Esc leaves. What the note's editor took (its menu's Esc, its own ⌘↵)
 * comes here already handled. */
function onKey(event: KeyboardEvent): void {
  if (event.defaultPrevented || composing(event)) return;
  if (event.key === "Enter" && primary(event)) {
    event.preventDefault();
    void submit();
  } else if (event.key === "Escape") {
    event.preventDefault();
    leave();
  }
}

/** The dialog's own Esc, when it comes without a key the page saw. */
function onCancel(event: Event): void {
  event.preventDefault();
  leave();
}

/** A click under the note's last line writes at its end. */
function onNoteArea(event: MouseEvent): void {
  if (event.target === noteHost.value) {
    event.preventDefault();
    editor.value?.focus();
  }
}
</script>

<template>
  <dialog data-hroot="dialog" data-modal data-h="pane" data-cut="8 8 8 8" ref="dialog" class="card-dialog" :aria-label="heading" @close="emit('close')" @cancel="onCancel" @pointerdown="backdrop.down" @click="backdrop.click" @keydown="onKey">
    <form class="cd-body" @submit.prevent="submit">
      <div class="cd-top">
        <Icon name="folder" :size="13" />
        <span class="cd-where">{{ where.project }}</span>
        <Icon name="chevron" :size="11" class="cd-step" />
        <span class="cd-column">{{ where.column }}</span>
      </div>

      <div class="cd-scroll" @scroll="editor?.placeSlash()">
        <textarea
          ref="titleInput"
          v-model="draft.title"
          class="cd-title"
          rows="1"
          maxlength="200"
          :placeholder="t('board.dialog.titlePlaceholder')"
          :aria-label="t('board.dialog.title')"
          :aria-invalid="titleMissing || undefined"
          @input="onTitleInput"
          @keydown="onTitleKey"
        ></textarea>
        <p v-if="titleMissing" class="cd-error cd-title-error" role="alert">{{ t("board.dialog.missing") }}</p>

        <div class="cd-props">
          <div v-if="picksProject" class="cd-prop">
            <span class="cd-label"><Icon name="folder" :size="14" />{{ t("window.col.project") }}</span>
            <span class="cd-value">
              <KitSelect class="cd-select" :label="t('window.col.project')" :value="draft.path" :options="projects.map((p) => ({ value: p.path, label: p.name }))" @pick="draft.path = $event" />
            </span>
          </div>
          <div class="cd-prop">
            <span class="cd-label"><Icon name="sparkles" :size="14" />{{ t("board.dialog.agent") }}</span>
            <span class="cd-value">
              <AgentMark :agent="agent" :size="13" />
              <span>{{ agentName(agent) }}</span>
              <span v-for="part in agentStart" :key="part" class="cd-meta">· {{ part }}</span>
            </span>
          </div>
          <div v-if="card?.by" class="cd-prop" :title="t('board.dialog.byRadioHint')">
            <span class="cd-label"><Icon name="user" :size="14" />{{ t("board.dialog.by") }}</span>
            <span class="cd-value">
              <AgentMark :agent="card.by" :size="13" />
              <span>{{ agentName(card.by) }}</span>
              <span class="cd-meta">· {{ t("board.dialog.byRadio", { when: stamp(card.createdAt, Date.now()) }) }}</span>
            </span>
          </div>
          <div v-if="card?.mail && mailOn" class="cd-prop">
            <span class="cd-label"><Icon name="mail" :size="14" />{{ t("mail.nav") }}</span>
            <span class="cd-value">
              <button type="button" class="cd-mail" data-h="btn" data-quiet :aria-busy="mailBusy" @click="openMail">
                <Spinner v-if="mailBusy" :size="11" />{{ t("mail.card.openMail") }}
              </button>
              <span v-if="mailGone" class="cd-meta">{{ t("mail.card.mailGone") }}</span>
            </span>
          </div>
          <!-- ClickUp (Y3): the card's task, found by its name or its link. -->
          <template v-if="cuShown">
            <div class="cd-prop">
              <span class="cd-label" lang="en"><ClickUpMark :size="14" :stroke="2.1" />{{ t("clickup.name") }}</span>
              <span class="cd-value">
                <template v-if="task">
                  <span class="cu-id">CU-{{ task.id }}</span>
                  <span v-if="task.status || task.listName" class="cd-meta">· {{ [task.status, task.listName].filter(Boolean).join(" · ") }}</span>
                  <!-- Over this dialog: what is written here stays as it is. -->
                  <button type="button" class="cd-mail" data-h="btn" data-quiet @click="taskAsked = { task: task.id, card: props.card?.id ?? null }"><Icon name="maximize" :size="11" />{{ t("clickup.openTask") }}</button>
                  <button type="button" class="cu-unlink" data-h="btn" data-quiet :title="t('clickup.unlinkShort')" :aria-label="t('clickup.unlinkShort')" @click="task = null"><Icon name="close" :size="11" /></button>
                </template>
                <template v-else-if="newOn">
                  <span class="cu-new"><Icon name="plus" :size="11" />{{ t("clickup.create.newTask") }}</span>
                  <span class="cd-meta">· {{ cuBound?.name }}</span>
                  <button type="button" class="cu-unlink" data-h="btn" data-quiet :title="t('clickup.create.drop')" :aria-label="t('clickup.create.drop')" @click="newTask = false"><Icon name="close" :size="11" /></button>
                </template>
                <template v-else-if="cuBound">
                  <input
                    v-model="cuQuery"
                    class="cu-find"
                    data-h="field"
                    :placeholder="t('clickup.find')"
                    :aria-label="t('clickup.find')"
                    spellcheck="false"
                    autocomplete="off"
                    @focus="cuLoad"
                    @keydown="cuKey"
                  />
                  <Spinner v-if="cuLoading || cuPicking" :size="11" />
                  <button v-if="newOffered" type="button" class="cu-chip" data-h="btn" data-quiet @click="cuNew"><Icon name="plus" :size="11" />{{ t("clickup.create.newTask") }}</button>
                </template>
              </span>
            </div>
            <div v-if="newOn" class="cu-new-opts">
              <label v-if="draft.note.trim()" class="cu-check"><input v-model="newNote" type="checkbox" data-h="check" />{{ t("clickup.create.sendNote") }}</label>
              <label v-if="shots.length" class="cu-check"><input v-model="newImages" type="checkbox" data-h="check" />{{ t("clickup.create.sendImages", { count: shots.length }) }}</label>
              <label class="cu-check"><input v-model="newAssign" type="checkbox" data-h="check" />{{ t("clickup.create.assign") }}</label>
            </div>
            <div v-if="!task && cuResults.length" class="cu-results" data-h="list" role="listbox" :aria-label="t('clickup.find')">
              <div
                v-for="(row, at) in cuResults"
                :key="row.id"
                :class="['cu-res', { board: row.board }]"
                data-h="row"
                role="option"
                :aria-selected="at === cuOn && !row.board"
                :aria-disabled="row.board"
                @mousedown.prevent="!row.board && cuPick(row.id)"
                @mouseenter="cuOn = at"
              >
                <span class="cu-res-title">{{ row.name }}</span>
                <span class="cu-res-meta">{{ row.board ? t("clickup.pick.onBoard") : row.status }}</span>
                <span class="cu-res-id">CU-{{ row.id }}</span>
              </div>
            </div>
            <div v-else-if="!task && cuQuery.trim() && !isTaskLink(cuQuery) && cuTasks" class="cu-results" data-h="list" :role="newOffered ? 'listbox' : undefined" :aria-label="t('clickup.find')">
              <p class="cu-nomatch">{{ t("clickup.pick.noMatch") }}</p>
              <div v-if="newOffered" class="cu-res" data-h="row" role="option" aria-selected="true" @mousedown.prevent="cuNew">
                <span class="cu-res-title"><Icon name="plus" :size="11" /> {{ t("clickup.create.newTaskRow") }}</span>
                <span class="cu-res-meta">{{ cuBound?.name }}</span>
              </div>
            </div>
          </template>
          <div v-if="shots.length" class="cd-prop">
            <span class="cd-label"><Icon name="image" :size="14" />{{ t("board.images") }}</span>
            <span class="cd-value">{{ shots.length }}</span>
          </div>
        </div>

        <div class="cd-rule" data-h="rule" data-fade="both" data-k=".7"></div>
        <div ref="noteHost" class="cd-note" @mousedown="onNoteArea"></div>
        <p v-if="error" class="cd-error" role="alert">{{ error }}</p>
      </div>

      <div class="cd-foot-rule" data-h="rule" data-fade="both" data-k=".7"></div>
      <div class="cd-foot">
        <template v-if="asking">
          <span class="cd-ask" role="alert"><span class="cd-ask-dot" aria-hidden="true"></span>{{ t("board.dialog.unsaved") }}</span>
          <button type="button" class="cd-control" data-h="btn" @click="cancel">{{ t("board.dialog.discard") }}</button>
        </template>
        <template v-else>
          <span v-if="newOn" class="cd-hints">{{ t("clickup.create.onSave") }}</span>
          <span v-else class="cd-hints">
            <span class="cd-key">/</span>{{ t("board.dialog.hintBlocks") }}<span class="cd-dot" aria-hidden="true">·</span><span class="cd-key">{{ pasteKeys }}</span>{{ t("board.dialog.hintPaste") }}
          </span>
          <button type="button" class="cd-control" data-h="btn" @click="cancel">{{ t("common.cancel") }}</button>
        </template>
        <button type="submit" class="cd-control primary" data-h="btn" data-primary :disabled="saving">
          <Spinner v-if="saving" :size="11" />
          {{ t(card ? "common.save" : "board.dialog.add") }}
          <span class="cd-keys" aria-hidden="true">{{ saveKeys }}</span>
        </button>
      </div>
    </form>

    <NoteBlockMenu v-if="slash && blockItems.length" :items="blockItems" :active="slashIndex" :left="menuPlace.left" :top="menuPlace.top" @pick="pickBlock" @hover="slashIndex = $event" />
  </dialog>
</template>

<style scoped src="./reset.css"></style>
<style scoped src="../dialog.css"></style>

<style scoped>
/* A page over the board: wide, its note read as written, one scroll for all of it. */
.card-dialog {
  width: 680px;
  max-width: calc(100vw - 32px);
  max-height: calc(100vh - 64px);
  padding: 0;
  color: var(--text);
  font-size: 13px;
  /* The block menu may reach past the dialog's edge. */
  overflow: visible;
}

.card-dialog[open] {
  display: flex;
  flex-direction: column;
  animation: cd-pop 0.16s ease-out;
}

.cd-body {
  flex: 1 1 auto;
  min-height: 0;
  max-height: calc(100vh - 66px);
  display: flex;
  flex-direction: column;
}

.cd-top {
  height: 42px;
  flex-shrink: 0;
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 0 20px;
  font-size: 12px;
  color: var(--text-subtle);
  white-space: nowrap;
  min-width: 0;
}

.cd-where {
  font-weight: 500;
  color: var(--text-soft);
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
}

.cd-step {
  flex-shrink: 0;
  color: var(--text-faint);
}

.cd-column {
  flex-shrink: 0;
}

.cd-scroll {
  flex: 1 1 auto;
  min-height: 0;
  overflow-y: auto;
  padding: 4px 52px 22px;
}

.cd-title {
  display: block;
  width: 100%;
  min-height: 34px;
  margin: 2px 0 12px;
  padding: 0;
  border: 0;
  outline: none;
  resize: none;
  overflow: hidden;
  background: transparent;
  color: var(--text-strong);
  font: inherit;
  font-size: 24px;
  font-weight: 600;
  line-height: 1.3;
  letter-spacing: -0.012em;
}

.cd-title::placeholder {
  color: var(--text-faint);
  opacity: 0.6;
}

.cd-title-error {
  margin: -8px 0 12px;
}

.cd-props {
  display: flex;
  flex-direction: column;
  gap: 1px;
  margin-bottom: 12px;
}

.cd-prop {
  height: 30px;
  display: flex;
  align-items: center;
  min-width: 0;
  font-size: 13px;
  white-space: nowrap;
}

.cd-label {
  width: 118px;
  flex-shrink: 0;
  display: flex;
  align-items: center;
  gap: 8px;
  color: var(--text-subtle);
  overflow: hidden;
  text-overflow: ellipsis;
}

.cd-label :deep(svg) {
  flex-shrink: 0;
  color: var(--text-faint);
}

.cd-value {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
  overflow: hidden;
  color: var(--text);
}

/* A quiet kit button is a 26 px square for an icon; this one carries words. */
.cd-mail {
  width: auto;
  padding: 0 8px;
  gap: 6px;
  white-space: nowrap;
}

.cd-meta {
  color: var(--text-subtle);
  overflow: hidden;
  text-overflow: ellipsis;
}

.cd-select {
  max-width: 320px;
}

.cd-rule {
  height: 1px;
  margin: 2px 0 16px;
}

.cd-note {
  min-height: 132px;
  cursor: text;
}

.cd-error {
  margin: 10px 0 0;
  font-size: 12px;
  color: var(--crash-text);
  overflow-wrap: anywhere;
}

.cd-foot-rule {
  flex-shrink: 0;
  margin: 0 14px;
}

.cd-foot {
  height: 52px;
  flex-shrink: 0;
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 0 14px 0 20px;
  white-space: nowrap;
}

.cd-hints,
.cd-ask {
  flex: 1 1 auto;
  min-width: 0;
  display: flex;
  align-items: center;
  gap: 6px;
  overflow: hidden;
  font-size: 12px;
  color: var(--text-faint);
}

.cd-ask {
  font-size: 12.5px;
  color: var(--text-soft);
}

.cd-ask-dot {
  width: 7px;
  height: 7px;
  flex-shrink: 0;
  border-radius: 50%;
  background: var(--text-soft);
}

.cd-key {
  display: inline-flex;
  align-items: center;
  height: 17px;
  padding: 0 5px;
  flex-shrink: 0;
  border: 1px solid var(--line-dialog);
  border-radius: 4px;
  background: var(--bg-key);
  font-family: var(--font-mono);
  font-size: 10.5px;
  color: var(--text-soft);
}

.cd-dot {
  padding: 0 2px;
}

.cd-control {
  display: inline-flex;
  align-items: center;
  gap: 7px;
  height: 30px;
  flex-shrink: 0;
  padding: 0 12px;
  font-size: 13px;
}

.cd-control.primary {
  color: var(--btn-primary-text);
}

.cd-control:disabled {
  opacity: 0.7;
}

.cd-keys {
  font-family: var(--font-mono);
  font-size: 10.5px;
  opacity: 0.7;
}

@keyframes cd-pop {
  from {
    opacity: 0;
    transform: translateY(6px) scale(0.98);
  }
}

@media (prefers-reduced-motion: reduce) {
  .card-dialog[open] {
    animation: none;
  }
}
</style>
<style scoped>
/* ClickUp's row: the search under the agent's, its results under it, the task's id once bound. */
.cu-find {
  flex: 0 0 260px;
  min-width: 0;
  height: 26px !important;
  padding: 0 9px;
  font-size: 12.5px;
}

.cu-id {
  font-family: var(--font-mono);
  font-size: 12px;
  color: var(--text-soft);
}

.cu-unlink {
  display: grid;
  place-items: center;
  width: 20px;
  height: 20px;
  border: 0;
  background: none;
  color: var(--text-faint);
}

.cu-unlink:hover {
  color: var(--text);
}

/* A new task, opened as the card is saved: the chip beside the search, the row once picked and
 * what goes with it under the row. */
/* A quiet kit button is a 26 px square for an icon; this one carries words, beside the search. */
.cu-chip {
  flex-shrink: 0;
  width: auto;
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 26px;
  padding: 0 9px;
  font-size: 12px;
  white-space: nowrap;
}

.cu-new {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  color: var(--text-strong);
}

.cu-new-opts {
  margin: 0 0 6px 118px;
  display: flex;
  flex-wrap: wrap;
  gap: 6px 16px;
}

.cu-check {
  display: inline-flex;
  align-items: center;
  gap: 7px;
  font-size: 12.5px;
  color: var(--text-soft);
}

.cu-check input {
  margin: 0;
}

/* The kit's list: the row the keys are on carries its light (aria-selected), no hand ground. */
.cu-results {
  margin: 2px 0 6px 118px;
  display: flex;
  flex-direction: column;
  gap: 2px;
  padding: 2px 0;
}

.cu-res {
  display: grid;
  grid-template-columns: minmax(0, 1fr) auto 104px;
  gap: 10px;
  align-items: center;
  height: 30px;
  padding: 0 8px;
  font-size: 12.5px;
  color: var(--text-muted);
  white-space: nowrap;
  cursor: pointer;
}

.cu-res[aria-selected="true"] {
  color: var(--text);
}

.cu-res.board {
  color: var(--text-faint);
  cursor: default;
}

.cu-nomatch {
  margin: 0;
  padding: 6px 8px 4px;
  font-size: 12.5px;
  color: var(--text-faint);
}

.cu-res-title {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
}

.cu-res-meta {
  font-size: 11.5px;
  color: var(--text-faint);
}

.cu-res-id {
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--text-faint);
  text-align: right;
}
</style>
