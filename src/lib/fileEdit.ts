// What the Files window's editor holds of each file a user changes (window/files/CodeEditor): its
// text as typed, what the disk held when it was read, whether it changed since, and what the disk
// holds now when that moved meanwhile. All of it in this page's memory only: never written down,
// in no backup, gone when the app quits; a file is written only by a save (core/explorer_write.rs),
// and a quit with changes not saved asks first (unsaved.rs).

import { Transaction, type EditorState, type Text } from "@codemirror/state";
import { markRaw, reactive, ref, shallowReactive, watch } from "vue";

import { editorState, eolOf, fromDisk, guessIndent, indentExtension, indentation, plainText, textOf, type Eol } from "./codeEditor";
import { closeFilesNow, dropTab, loadFolder, loadMarks, peekFiles, readFile, type FileView, type ProjectFiles } from "./explorer";
import { api, snapshot } from "./store";
import type { DiffLine } from "./unifiedDiff";

export type Refusal = "outside" | "name" | "exists" | "notText" | "tooLarge" | "readOnly" | "failed";
export type Saved = { kind: "saved"; version: string; stamp: string } | { kind: "changed" } | { kind: "refused"; reason: Refusal };
type TextView = Extract<FileView, { kind: "text" }>;

/** What the disk holds now, when it isn't what the editor's text came from. */
export type Disk = { version: string; stamp: string; text: string; bom: boolean } | { gone: true };

export type Buffer = {
  project: string;
  file: string;
  /** The editor's state: its text, caret, undo history. */
  state: EditorState;
  /** The text as the disk held it when it was read or last saved, and its line ending. */
  saved: Text;
  savedEol: Eol;
  /** The line ending it is saved with (the status bar's LF/CRLF). */
  eol: Eol;
  /** The indentation the editor uses (the status bar's Spaces/Tab). */
  indent: string;
  bom: boolean;
  /** The version (`explorer_write::version_of`) the text came from: a save writes only over it. */
  base: string;
  stamp: string;
  dirty: boolean;
  /** Read again with changes not saved: what the disk holds now. */
  disk: Disk | null;
  /** The strip over the editor: the file changed on the disk (`changed`), or a save found that it
   * had (`save`); `ignored` once the user kept theirs (⌘S then writes over the disk's). */
  conflict: "changed" | "save" | null;
  /** The disk's text and the editor's side by side (the strip's Compare). */
  compare: boolean;
  saving: boolean;
  /** Why the last save didn't write, other than a change on the disk. */
  error: Refusal | null;
  /** Written in by the user at least once while its tab is open (a Markdown file's preview then
   * stands beside its text). */
  touched: boolean;
  /** The disk no longer holds the file and the user kept theirs: the next save makes it again. */
  remake: boolean;
  /** Where its view stood when another file was shown. */
  scroll: { top: number; left: number } | null;
};

const buffers = shallowReactive(new Map<string, Buffer>());
const key = (project: string, file: string) => `${project}\n${file}`;

export function bufferOf(project: string, file: string): Buffer | null {
  return buffers.get(key(project, file)) ?? null;
}

export function isDirty(project: string, file: string): boolean {
  return buffers.get(key(project, file))?.dirty ?? false;
}

/** The files with changes not saved, of one project or of all. */
export function dirtyFiles(project?: string): Buffer[] {
  return [...buffers.values()].filter((buffer) => buffer.dirty && (!project || buffer.project === project));
}

/** Can this file be written from the window: text the window read whole, as UTF-8. */
export function editable(view: FileView | null | undefined): view is TextView {
  return !!view && view.kind === "text" && !view.lossy;
}

/** The file's buffer, made from what was read when there is none yet. */
export function openBuffer(project: string, file: string, view: TextView): Buffer {
  const had = buffers.get(key(project, file));
  if (had) return had;
  const eol = eolOf(view.text);
  const text = plainText(view.text);
  const indent = guessIndent(text);
  const state = editorState(file, text, indent);
  const buffer: Buffer = shallowReactive({
    project,
    file,
    state: markRaw(state),
    saved: markRaw(state.doc),
    savedEol: eol,
    eol,
    indent,
    bom: view.bom,
    base: view.version,
    stamp: view.stamp,
    dirty: false,
    disk: null,
    conflict: null,
    compare: false,
    saving: false,
    error: null,
    touched: false,
    remake: false,
    scroll: null,
  });
  buffers.set(key(project, file), buffer);
  return buffer;
}

/** The editor's state moved on (a transaction): kept, and whether it differs from the disk's. */
export function setState(buffer: Buffer, state: EditorState): void {
  const changed = state.doc !== buffer.state.doc;
  buffer.state = markRaw(state);
  if (changed) settle(buffer);
}

function settle(buffer: Buffer): void {
  buffer.dirty = buffer.eol !== buffer.savedEol || !buffer.state.doc.eq(buffer.saved);
  // Back to what the disk holds (undone, or the same text from elsewhere): nothing to tell.
  if (!buffer.dirty && buffer.disk && !("gone" in buffer.disk) && buffer.disk.version === buffer.base) clearDisk(buffer);
}

export function setEol(buffer: Buffer, eol: Eol): void {
  buffer.eol = eol;
  settle(buffer);
}

export function setIndent(buffer: Buffer, unit: string): void {
  buffer.indent = unit;
  buffer.state = markRaw(buffer.state.update({ effects: indentation.reconfigure(indentExtension(unit)) }).state);
}

function clearDisk(buffer: Buffer): void {
  buffer.disk = null;
  buffer.conflict = null;
  buffer.compare = false;
}

/** A tab closed, a file gone with nothing unsaved: its buffer let go. */
export function dropBuffer(project: string, file: string): void {
  buffers.delete(key(project, file));
}

/** Every buffer of a folder or a file renamed, under its new path. */
export function moveBuffers(project: string, from: string, to: string): void {
  for (const buffer of [...buffers.values()]) {
    if (buffer.project !== project || (buffer.file !== from && !buffer.file.startsWith(`${from}/`))) continue;
    buffers.delete(key(project, buffer.file));
    buffer.file = to + buffer.file.slice(from.length);
    buffers.set(key(project, buffer.file), buffer);
  }
}

/** The text replaced by the disk's, as a change of its own: the caret and the view stay where
 * they are, and what differs is all that moves. With `undoable` (the strip's "Take the disk's")
 * an undo gives the user's text back. */
function loadText(buffer: Buffer, text: string, undoable: boolean): void {
  const now = buffer.state.doc.toString();
  let start = 0;
  const max = Math.min(now.length, text.length);
  while (start < max && now.charCodeAt(start) === text.charCodeAt(start)) start++;
  let end = 0;
  while (end < max - start && now.charCodeAt(now.length - 1 - end) === text.charCodeAt(text.length - 1 - end)) end++;
  const tr = buffer.state.update({
    changes: { from: start, to: now.length - end, insert: text.slice(start, text.length - end) },
    annotations: undoable ? [] : [fromDisk, Transaction.addToHistory.of(false)],
  });
  buffer.state = markRaw(tr.state);
}

/** What the disk holds, taken in: the text, the version a save writes over, the marks. */
function adopt(buffer: Buffer, view: TextView, undoable = false): void {
  const eol = eolOf(view.text);
  const text = plainText(view.text);
  if (buffer.state.doc.toString() !== text) loadText(buffer, text, undoable);
  buffer.saved = markRaw(buffer.state.doc);
  buffer.savedEol = eol;
  buffer.eol = eol;
  buffer.bom = view.bom;
  buffer.base = view.version;
  buffer.stamp = view.stamp;
  buffer.error = null;
  clearDisk(buffer);
  settle(buffer);
}

/**
 * The file read again (lib/explorer `readFile`: the disk's stamp moved, Git's marks did, the
 * window came back). Nothing unsaved: the disk's text comes in quietly, as VS Code's does.
 * Changes not saved: they stay, and the strip says the disk moved on (`conflict`).
 */
/** The stamp of a file the disk no longer holds. */
const GONE = "gone";

export function syncBuffer(project: string, file: string, view: FileView | null): void {
  const buffer = bufferOf(project, file);
  // While it is being saved, the save's answer says what the disk holds (and reads it again).
  if (!buffer || buffer.saving) return;
  if (!editable(view)) {
    // Gone, or no longer text the window can write: let go, unless it holds the user's changes.
    if (!buffer.dirty) return dropBuffer(project, file);
    // Nothing read because the project is off the list says nothing of the file.
    if (view !== null || !snapshot.value?.projects.some((listed) => listed.path === project)) return;
    buffer.stamp = GONE;
    // Said once; and not again once the user kept theirs (the next save makes it again).
    if (!buffer.remake && !(buffer.disk && "gone" in buffer.disk)) {
      buffer.disk = { gone: true };
      buffer.conflict = "changed";
    }
    return;
  }
  buffer.remake = false;
  if (view.version === buffer.base) {
    buffer.stamp = view.stamp;
    if (buffer.disk) clearDisk(buffer);
    return;
  }
  const text = plainText(view.text);
  if (!buffer.dirty || buffer.state.doc.toString() === text) return adopt(buffer, view);
  if (buffer.disk && !("gone" in buffer.disk) && buffer.disk.version === view.version) return;
  buffer.disk = { version: view.version, stamp: view.stamp, text: view.text, bom: view.bom };
  buffer.stamp = view.stamp;
  // Kept by the user before ("keep mine"): the disk moved again, so it is said again.
  buffer.conflict = buffer.conflict === "save" ? "save" : "changed";
}

/* ---------- saving ---------- */

/** What the window shows for a file just written: the text as the disk now holds it. */
function written(files: ProjectFiles, buffer: Buffer, body: string, saved: Extract<Saved, { kind: "saved" }>): void {
  const opened = files.opened.get(buffer.file);
  // `read: 0`, which no read has: one still on its way, sent before the save, is let go.
  if (opened) files.opened.set(buffer.file, { ...opened, read: 0, view: { kind: "text", text: body, size: new TextEncoder().encode(body).length + (buffer.bom ? 3 : 0), lossy: false, version: saved.version, stamp: saved.stamp, bom: buffer.bom } });
}

/**
 * The file saved: written over the version its text came from, or (`force`) over whatever the disk
 * holds. False when it wasn't written: the disk moved on (the strip asks), or the core refused.
 */
export async function saveBuffer(project: string, file: string, force = false): Promise<boolean> {
  const buffer = bufferOf(project, file);
  const files = peekFiles(project);
  if (!buffer || !files) return true;
  if (buffer.saving) return false;
  // The disk moved on and the user hasn't said yet what to do: ⌘S asks (VS Code's way).
  if (!force && buffer.conflict) {
    buffer.conflict = "save";
    return false;
  }
  const doc = buffer.state.doc;
  const eol = buffer.eol;
  const body = textOf(doc, eol);
  buffer.saving = true;
  const result = await api.explorerSave(project, file, body, buffer.bom, buffer.base, force || buffer.remake).catch((): Saved => ({ kind: "refused", reason: "failed" }));
  buffer.saving = false;
  if (result.kind === "saved") {
    buffer.saved = markRaw(doc);
    buffer.savedEol = eol;
    buffer.base = result.version;
    buffer.stamp = result.stamp;
    buffer.error = null;
    buffer.remake = false;
    clearDisk(buffer);
    settle(buffer);
    written(files, buffer, body, result);
    // Its Git marks and changes, at once rather than at the window's next look.
    void loadMarks(files).then(() => readFile(files, file));
    return true;
  }
  if (result.kind === "changed") {
    buffer.conflict = "save";
    // What the disk holds now, for the strip's Compare and "Take the disk's".
    void readFile(files, file);
    return false;
  }
  buffer.error = result.reason;
  return false;
}

/** Every changed file of the list saved, one after the other: those that weren't written. */
export async function saveAll(list: Buffer[]): Promise<Buffer[]> {
  const failed: Buffer[] = [];
  for (const buffer of list) if (buffer.dirty && !(await saveBuffer(buffer.project, buffer.file))) failed.push(buffer);
  return failed;
}

/** The strip's × ("keep mine"): the disk's version is the one a save now writes over. */
export function keepMine(buffer: Buffer): void {
  if (buffer.disk && !("gone" in buffer.disk)) {
    buffer.base = buffer.disk.version;
    buffer.stamp = buffer.disk.stamp;
  } else if (buffer.disk) buffer.remake = true;
  buffer.disk = null;
  buffer.conflict = null;
  buffer.compare = false;
}

/** The strip's "Take the disk's": the user's changes let go (an undo brings them back). */
export function takeDisk(buffer: Buffer): void {
  const disk = buffer.disk;
  if (!disk || "gone" in disk) return;
  adopt(buffer, { kind: "text", text: disk.text, size: 0, lossy: false, version: disk.version, stamp: disk.stamp, bom: disk.bom }, true);
}

/** The user's changes let go without a save ("Don't save"): the file as the disk holds it. */
export function discard(buffer: Buffer): void {
  dropBuffer(buffer.project, buffer.file);
}

/* ---------- the disk's text against the editor's, for Compare ---------- */

/** The lines of the disk's text (removed) against the editor's (added), as the diff view draws
 * Git's: Myers' walk over the lines both differ in, a few lines of context round each change. */
export function compareLines(before: string, after: string): DiffLine[] {
  const a = plainText(before).split("\n");
  const b = after.split("\n");
  let head = 0;
  while (head < a.length && head < b.length && a[head] === b[head]) head++;
  let tail = 0;
  while (tail < a.length - head && tail < b.length - head && a[a.length - 1 - tail] === b[b.length - 1 - tail]) tail++;
  const midA = a.slice(head, a.length - tail);
  const midB = b.slice(head, b.length - tail);
  const ops = myers(midA, midB);
  const all: DiffLine[] = [];
  let i = 0;
  let j = 0;
  for (let n = 0; n < head; n++) all.push({ kind: "context", text: a[n], old: n + 1, new: n + 1 });
  for (const op of ops) {
    if (op === "=") {
      all.push({ kind: "context", text: midA[i], old: head + i + 1, new: head + j + 1 });
      i++;
      j++;
    } else if (op === "-") all.push({ kind: "del", text: midA[i], old: head + ++i, new: null });
    else all.push({ kind: "add", text: midB[j], old: null, new: head + ++j });
  }
  for (let n = 0; n < tail; n++) all.push({ kind: "context", text: a[a.length - tail + n], old: a.length - tail + n + 1, new: b.length - tail + n + 1 });
  return hunks(all);
}

/** Context cut to three lines round each change, a hunk's head where lines were left out. */
function hunks(all: DiffLine[]): DiffLine[] {
  const keep = new Array<boolean>(all.length).fill(false);
  all.forEach((line, n) => {
    if (line.kind === "context") return;
    for (let k = Math.max(0, n - 3); k <= Math.min(all.length - 1, n + 3); k++) keep[k] = true;
  });
  const out: DiffLine[] = [];
  for (let n = 0; n < all.length; n++) {
    if (!keep[n]) continue;
    // A hunk's head as Git writes it: where it starts on each side and how many lines it holds.
    let end = n;
    while (end < all.length && keep[end]) end++;
    const run = all.slice(n, end);
    const olds = run.filter((line) => line.old !== null);
    const news = run.filter((line) => line.new !== null);
    const side = (lines: DiffLine[], at: (line: DiffLine) => number | null, before: number) => (lines.length ? `${at(lines[0])},${lines.length}` : `${before},0`);
    const before = (pick: (line: DiffLine) => number | null) => all.slice(0, n).reduce((last, line) => pick(line) ?? last, 0);
    out.push({ kind: "hunk", text: `@@ -${side(olds, (l) => l.old, before((l) => l.old))} +${side(news, (l) => l.new, before((l) => l.new))} @@`, old: null, new: null });
    out.push(...run);
    n = end - 1;
  }
  return out;
}

/** The shortest edit from `a` to `b`, line by line: "=" kept, "-" removed, "+" added. Past a
 * bound of work, whatever differs is taken as removed and added whole. */
function myers(a: string[], b: string[]): Array<"=" | "-" | "+"> {
  const n = a.length;
  const m = b.length;
  const max = n + m;
  if (!n || !m || max > 40_000) return [...Array<"-">(n).fill("-"), ...Array<"+">(m).fill("+")];
  const mid = max + 1;
  const v = new Int32Array(2 * mid + 1);
  const trace: Int32Array[] = [];
  let found = false;
  for (let d = 0; d <= max && !found; d++) {
    // Only what this step can read: the whole array each time was tens of megabytes on a long file.
    trace.push(v.slice(mid - d - 1, mid + d + 2));
    if (d > 2000) return [...Array<"-">(n).fill("-"), ...Array<"+">(m).fill("+")];
    for (let k = -d; k <= d; k += 2) {
      let x = k === -d || (k !== d && v[mid + k - 1] < v[mid + k + 1]) ? v[mid + k + 1] : v[mid + k - 1] + 1;
      let y = x - k;
      while (x < n && y < m && a[x] === b[y]) {
        x++;
        y++;
      }
      v[mid + k] = x;
      if (x >= n && y >= m) {
        found = true;
        break;
      }
    }
  }
  const ops: Array<"=" | "-" | "+"> = [];
  let x = n;
  let y = m;
  for (let d = trace.length - 1; d >= 0 && (x > 0 || y > 0); d--) {
    const vd = trace[d]; // diagonal k at k + d + 1
    const k = x - y;
    const down = k === -d || (k !== d && vd[k + d] < vd[k + d + 2]);
    const prevK = down ? k + 1 : k - 1;
    const prevX = vd[prevK + d + 1];
    const prevY = prevX - prevK;
    while (x > prevX && y > prevY) {
      ops.push("=");
      x--;
      y--;
    }
    if (d > 0) {
      if (down) {
        ops.push("+");
        y--;
      } else {
        ops.push("-");
        x--;
      }
    }
  }
  return ops.reverse();
}

/* ---------- asking before changes are lost ---------- */

export type AskReason = "tab" | "window" | "quit" | "update";
export type Ask = { reason: AskReason; list: Buffer[]; done: (go: boolean) => void };

/** The dialog that asks (window/files/UnsavedDialog), one at a time. */
export const asking = shallowReactive<{ ask: Ask | null }>({ ask: null });
const waiting: Ask[] = [];

/**
 * Asked before the files of `list` with changes not saved are let go: true once they were saved or
 * the user let them go, false at Cancel. Nothing changed: true at once.
 */
export function askUnsaved(reason: AskReason, list: Buffer[]): Promise<boolean> {
  const changed = list.filter((buffer) => buffer.dirty);
  if (!changed.length) return Promise.resolve(true);
  return new Promise((resolve) => {
    const ask: Ask = {
      reason,
      list: changed,
      done: (go) => {
        if (asking.ask === ask) asking.ask = waiting.shift() ?? null;
        resolve(go);
      },
    };
    if (asking.ask) waiting.push(ask);
    else asking.ask = ask;
  });
}

/** A tab's file closed, asked about first when it holds changes not saved. */
export async function closeTabAsking(files: ProjectFiles, tabs: string[]): Promise<boolean> {
  const list = tabs.map((tab) => bufferOf(files.path, tab)).filter((buffer): buffer is Buffer => !!buffer?.dirty);
  if (!(await askUnsaved("tab", list))) return false;
  for (const tab of tabs) dropTab(files, tab);
  return true;
}

/** A Files window closed, its files with changes not saved asked about in one dialog first. */
export async function closeWindowAsking(path: string): Promise<void> {
  const list = dirtyFiles(path);
  if (!(await askUnsaved("window", list))) return;
  for (const buffer of list) if (buffer.dirty) discard(buffer);
  closeFilesNow(path);
}

/**
 * What else the page holds that a quit or an update's restart would lose, beside the files: Posta's
 * composer and the mails still waiting in its outbox (lib/mail). Counted with the files for the core
 * (a quit is held while there is any), and settled before the files are asked about: false keeps
 * Pitwall as it is.
 */
export const beside = { count: ref(0), settle: null as ((reason: "quit" | "update", stage?: QuitStage) => Promise<boolean>) | null };

/** Which of a quit's two askings this is (unsaved.rs): before the chequered flag, when it may still
 * be called off; past it, with only what waits to go left; or both in one (the system's own quit). */
export type QuitStage = "first" | "last" | "all";

/** Before a restart for an update (UpdateDialog): whatever is unsaved, asked about. */
export async function settleForUpdate(): Promise<boolean> {
  if (beside.settle && !(await beside.settle("update"))) return false;
  return askUnsaved("update", dirtyFiles());
}

/** The files the user let go before the flag, each with the text it held then. */
let letGo = new Map<Buffer, Buffer["state"]["doc"]>();

/** Before a quit the core holds (UnsavedDialog): the mail first, then the files. */
export async function settleForQuit(stage: QuitStage = "all"): Promise<boolean> {
  if (stage !== "last") letGo = new Map();
  if (beside.settle && !(await beside.settle("quit", stage))) return false;
  // Past the flag only what was written since is asked about: the editor stays open while the mail
  // is put into its Drafts.
  const go = await askUnsaved("quit", dirtyFiles().filter((buffer) => !letGo.get(buffer)?.eq(buffer.state.doc)));
  if (go) for (const buffer of dirtyFiles()) letGo.set(buffer, buffer.state.doc);
  return go;
}

/* ---------- the core told how many are unsaved, for a quit ---------- */

watch(
  () => dirtyFiles().length + beside.count.value,
  (count) => void api.filesUnsaved(count).catch(() => undefined),
);

/* ---------- the disk followed: open files whose stamp moved are read again ---------- */

/** The stamps of the window's text tabs asked for: a file changed on the disk (an agent's write,
 * another editor's save) is read again, so its tab, or its strip, shows it. */
export async function followDisk(files: ProjectFiles): Promise<void> {
  const tabs = files.tabs.filter((tab) => files.opened.get(tab)?.view?.kind === "text" || !!bufferOf(files.path, tab));
  if (!tabs.length) return;
  const stamps = await api.explorerStamps(files.path, tabs).catch(() => null);
  if (!stamps) return;
  tabs.forEach((tab, i) => {
    const view = files.opened.get(tab)?.view;
    const buffer = bufferOf(files.path, tab);
    const known = buffer ? (buffer.disk && !("gone" in buffer.disk) ? buffer.disk.stamp : buffer.stamp) : view?.kind === "text" ? view.stamp : null;
    if (known !== null && (stamps[i] ?? GONE) !== known) void readFile(files, tab);
  });
}

/* ---------- the tree's menu: new, rename, duplicate, trash ---------- */

/** A name being written in the tree: a new file's or folder's in `dir`, or a rename of `path`. */
export type TreeEdit = { kind: "file" | "folder"; dir: string } | { kind: "rename"; path: string; dir: boolean };
export const treeEdits = reactive(new Map<string, { edit: TreeEdit; error: Refusal | null; busy: boolean }>());

export function startTreeEdit(files: ProjectFiles, edit: TreeEdit): void {
  treeEdits.set(files.path, { edit, error: null, busy: false });
}

export function endTreeEdit(files: ProjectFiles): void {
  treeEdits.delete(files.path);
}

/** The folder a path is in (`""` the project's). */
export const parentOf = (path: string) => (path.includes("/") ? path.slice(0, path.lastIndexOf("/")) : "");
const joined = (dir: string, name: string) => (dir ? `${dir}/${name}` : name);

/** The name written: made, or renamed. Its path, or null when the core refused (the reason under
 * the box). */
export async function commitTreeEdit(files: ProjectFiles, name: string): Promise<string | null> {
  const open = treeEdits.get(files.path);
  if (!open || open.busy) return null;
  const { edit } = open;
  // A name the window still holds a file under (a tab, changes not saved of a file gone from the
  // disk) is taken: what it holds would be put under the other file's name.
  const target = edit.kind === "rename" ? joined(parentOf(edit.path), name) : joined(edit.dir, name);
  const held = (path: string) => path === target || path.startsWith(`${target}/`);
  if (target !== (edit.kind === "rename" ? edit.path : null) && (files.tabs.some(held) || [...buffers.values()].some((buffer) => buffer.project === files.path && held(buffer.file)))) {
    open.error = "exists";
    return null;
  }
  open.busy = true;
  open.error = null;
  try {
    if (edit.kind === "rename") {
      const path = await api.explorerRename(files.path, edit.path, name);
      renamed(files, edit.path, path);
      await loadFolder(files, parentOf(edit.path));
      endTreeEdit(files);
      return path;
    }
    const path = await api.explorerCreate(files.path, edit.dir, name, edit.kind === "folder");
    await loadFolder(files, edit.dir);
    endTreeEdit(files);
    return path;
  } catch (reason) {
    open.error = typeof reason === "string" ? (reason as Refusal) : "failed";
    return null;
  } finally {
    open.busy = false;
    void loadMarks(files);
  }
}

/** What the window holds of a path renamed, under its new name: tabs, buffers, open folders (read
 * again there, so an open folder never waits under its new name for a listing nothing asks for). */
function renamed(files: ProjectFiles, from: string, to: string): void {
  const move = (path: string) => (path === from ? to : path.startsWith(`${from}/`) ? to + path.slice(from.length) : path);
  const at = (path: string, dir: string) => path === dir || path.startsWith(`${dir}/`);
  files.tabs = files.tabs.map(move);
  if (files.active) files.active = move(files.active);
  if (files.preview) files.preview = move(files.preview);
  if (files.focus) files.focus = move(files.focus);
  for (const [path, opened] of [...files.opened]) {
    const now = move(path);
    if (now === path) continue;
    files.opened.delete(path);
    files.opened.set(now, opened);
  }
  files.diffOn = new Set([...files.diffOn].map(move));
  const opened = [...files.expanded].filter((dir) => at(dir, from)).map(move);
  files.expanded = new Set([...files.expanded].map(move));
  // The old name's listings, and any left under the new name by what was there before.
  for (const dir of [...files.folders.keys()]) if (at(dir, from) || at(dir, to)) files.folders.delete(dir);
  for (const dir of opened) void loadFolder(files, dir);
  moveBuffers(files.path, from, to);
}

/** The row of the tree whose copy the core refused, and why, by project: said under the row until
 * the tree is used again. */
export const copyRefused = reactive(new Map<string, { path: string; error: Refusal }>());

/** A copy beside the file: its path, or null when the core refused. */
export async function duplicate(files: ProjectFiles, path: string): Promise<string | null> {
  copyRefused.delete(files.path);
  try {
    const copy = await api.explorerDuplicate(files.path, path);
    await loadFolder(files, parentOf(path));
    void loadMarks(files);
    return copy;
  } catch (reason) {
    copyRefused.set(files.path, { path, error: typeof reason === "string" ? (reason as Refusal) : "failed" });
    return null;
  }
}

/** The tree's "Move to Trash", once the user said yes: its tabs closed, unsaved changes and all, and
 * what was read of it let go, so a folder made later by its name opens empty and closed. */
export async function trash(files: ProjectFiles, path: string): Promise<boolean> {
  try {
    await api.explorerTrash(files.path, path);
  } catch {
    return false;
  }
  const under = (each: string) => each === path || each.startsWith(`${path}/`);
  for (const tab of files.tabs.filter(under)) dropTab(files, tab);
  for (const buffer of [...buffers.values()]) if (buffer.project === files.path && under(buffer.file)) discard(buffer);
  for (const dir of [...files.expanded]) if (under(dir)) files.expanded.delete(dir);
  for (const dir of [...files.folders.keys()]) if (under(dir)) files.folders.delete(dir);
  await loadFolder(files, parentOf(path));
  void loadMarks(files);
  return true;
}
