// The Files window's editor (window/files/CodeEditor): CodeMirror 6 over a file's text, with VS
// Code's keys. Its colours are Shiki's, as the code view's (lib/highlight: per line [length,
// palette index, font style] triples), carried through each edit until the worker colours the text
// again; Git's marks stand in the gutter and move with the lines. Everything a file's editor needs
// is in its state (`editorState`), so a tab keeps its undo history and caret while another is shown.

import { closeBrackets, closeBracketsKeymap } from "@codemirror/autocomplete";
import { defaultKeymap, history, historyKeymap, indentWithTab } from "@codemirror/commands";
import { bracketMatching, indentUnit } from "@codemirror/language";
import { highlightSelectionMatches, search, searchKeymap } from "@codemirror/search";
import { Compartment, EditorSelection, EditorState, Prec, RangeSet, StateEffect, StateField, Transaction, type Extension, type Text } from "@codemirror/state";
import {
  Decoration,
  EditorView,
  GutterMarker,
  ViewPlugin,
  drawSelection,
  gutter,
  highlightActiveLine,
  highlightActiveLineGutter,
  highlightSpecialChars,
  keymap,
  lineNumbers,
  rectangularSelection,
  type DecorationSet,
  type ViewUpdate,
} from "@codemirror/view";

import { BOLD, ITALIC, UNDERLINE } from "./highlight";
import type { GutterMark } from "./unifiedDiff";

/** What the window's own bar does with the editor's keys: save, the find bar, the replace row,
 * going to a line. Each editor's own (CodeEditor sets them as it mounts): with two Files windows
 * up, a key acts in the one being typed in. */
export type EditorKeys = { save: () => void; saveAll: () => void; find: () => void; replace: () => void; goto: () => void };
export const editorKeys = new WeakMap<EditorView, EditorKeys>();
const own = (act: keyof EditorKeys) => (view: EditorView) => (editorKeys.get(view)?.[act](), true);

/** A change the window makes, not the user: the file read again from the disk. Never a step of
 * the undo history, never a reason to keep the preview tab. */
export const DISK = "pitwall.disk";
export const fromDisk = Transaction.userEvent.of(DISK);

/* ---------- colours ---------- */

type Tokens = { palette: string[]; lines: Array<number[] | null> | null };

/** The worker's colours of the text as it is now (`lines` null: none, the text plain). */
export const setTokens = StateEffect.define<Tokens>();

/** Each line's colours, a line changed by an edit plain until the next colouring: the lines an
 * edit replaced give way to as many plain ones as it wrote. */
const tokensField = StateField.define<Tokens>({
  create: () => ({ palette: [], lines: null }),
  update(value, tr) {
    for (const effect of tr.effects) if (effect.is(setTokens)) return effect.value;
    if (!tr.docChanged || !value.lines) return value;
    const lines = value.lines.slice();
    const before = tr.startState.doc;
    const after = tr.state.doc;
    // From the end, so that a splice never moves what is still to come.
    const spans: Array<[number, number, number]> = [];
    tr.changes.iterChangedRanges((fromA, toA, fromB, toB) => {
      const first = before.lineAt(fromA).number - 1;
      const last = before.lineAt(toA).number - 1;
      const count = after.lineAt(toB).number - after.lineAt(fromB).number + 1;
      spans.push([first, last - first + 1, count]);
    });
    for (let i = spans.length - 1; i >= 0; i--) {
      const [at, gone, count] = spans[i];
      lines.splice(at, gone, ...Array<null>(count).fill(null));
    }
    return { palette: value.palette, lines };
  },
});

const marks = new Map<string, Decoration>();
function markOf(colour: string, font: number): Decoration {
  const key = `${colour}|${font}`;
  let mark = marks.get(key);
  if (!mark) {
    const style = `${colour ? `color:${colour};` : ""}${font & ITALIC ? "font-style:italic;" : ""}${font & BOLD ? "font-weight:600;" : ""}${font & UNDERLINE ? "text-decoration:underline;" : ""}`;
    mark = Decoration.mark({ attributes: { style } });
    marks.set(key, mark);
  }
  return mark;
}

/** Each line's colours as the state holds them (the map draws from them). */
export function tokensOf(state: EditorState): Tokens {
  return state.field(tokensField, false) ?? { palette: [], lines: null };
}

/** The colours of the lines in view, drawn again as the view moves or the text changes. */
const colours = ViewPlugin.fromClass(
  class {
    decorations: DecorationSet;
    constructor(view: EditorView) {
      this.decorations = this.build(view);
    }
    update(update: ViewUpdate): void {
      const was = update.startState.field(tokensField);
      if (update.docChanged || update.viewportChanged || update.state.field(tokensField) !== was) this.decorations = this.build(update.view);
    }
    build(view: EditorView): DecorationSet {
      const { palette, lines } = view.state.field(tokensField);
      if (!lines) return Decoration.none;
      const out: Array<ReturnType<Decoration["range"]>> = [];
      const doc = view.state.doc;
      for (const { from, to } of view.visibleRanges) {
        for (let n = doc.lineAt(from).number; n <= doc.lineAt(to).number; n++) {
          const tokens = lines[n - 1];
          if (!tokens) continue;
          const line = doc.line(n);
          let at = line.from;
          for (let i = 0; i < tokens.length && at < line.to; i += 3) {
            const end = Math.min(at + tokens[i], line.to);
            const colour = palette[tokens[i + 1]] ?? "";
            if (end > at && (colour || tokens[i + 2])) out.push(markOf(colour, tokens[i + 2]).range(at, end));
            at = end;
          }
        }
      }
      return Decoration.set(out, true);
    }
  },
  { decorations: (plugin) => plugin.decorations },
);

/* ---------- Git's marks in the gutter ---------- */

class GitMarker extends GutterMarker {
  constructor(readonly mark: GutterMark) {
    super();
    this.elementClass = `cm-git-${mark}`;
  }
  eq(other: GitMarker): boolean {
    return other.mark === this.mark;
  }
}
const GIT: Record<GutterMark, GitMarker> = { add: new GitMarker("add"), mod: new GitMarker("mod"), del: new GitMarker("del") };

/** Git's marks of the file as the disk holds it (line → mark), set as its changes are read. */
export const setGit = StateEffect.define<Map<number, GutterMark>>();

const gitField = StateField.define<RangeSet<GutterMarker>>({
  create: () => RangeSet.empty,
  update(value, tr) {
    for (const effect of tr.effects) {
      if (!effect.is(setGit)) continue;
      const doc = tr.state.doc;
      const ranges = [...effect.value]
        .filter(([line]) => line >= 1 && line <= doc.lines)
        .sort((a, b) => a[0] - b[0])
        .map(([line, mark]) => GIT[mark].range(doc.line(line).from));
      return RangeSet.of(ranges);
    }
    return tr.docChanged ? value.map(tr.changes) : value;
  },
});

/* ---------- what is written: comments by the file's kind ---------- */

type Comments = { line?: string; block?: { open: string; close: string } };
const C: Comments = { line: "//", block: { open: "/*", close: "*/" } };
const HASH: Comments = { line: "#" };
const DASH: Comments = { line: "--" };
const MARKUP: Comments = { block: { open: "<!--", close: "-->" } };
const COMMENTS: Record<string, Comments> = {
  js: C, mjs: C, cjs: C, jsx: C, ts: C, mts: C, cts: C, tsx: C, vue: MARKUP, svelte: MARKUP, php: C, rs: C, go: C, c: C, h: C, cc: C, cpp: C, hpp: C,
  java: C, kt: C, kts: C, swift: C, cs: C, scala: C, dart: C, json5: C, jsonc: C, css: { block: { open: "/*", close: "*/" } }, scss: C, less: C, groovy: C, zig: C,
  py: HASH, rb: HASH, sh: HASH, bash: HASH, zsh: HASH, fish: HASH, yml: HASH, yaml: HASH, toml: HASH, conf: HASH, ini: { line: ";" }, r: HASH, pl: HASH, ex: HASH, exs: HASH,
  dockerfile: HASH, makefile: HASH, env: HASH, gitignore: HASH, sql: DASH, lua: DASH, hs: DASH, elm: DASH,
  html: MARKUP, htm: MARKUP, xml: MARKUP, svg: MARKUP, md: MARKUP, markdown: MARKUP, blade: { block: { open: "{{--", close: "--}}" } },
};

function commentsOf(file: string): Comments | null {
  const name = file.slice(file.lastIndexOf("/") + 1).toLowerCase();
  if (name.endsWith(".blade.php")) return COMMENTS.blade;
  if (name === "dockerfile" || name === "makefile" || name.startsWith(".env")) return HASH;
  const dot = name.lastIndexOf(".");
  return dot < 0 ? null : (COMMENTS[name.slice(dot + 1)] ?? null);
}

/* ---------- the file's own ways: indentation and line endings ---------- */

export type Eol = "\n" | "\r\n";

/** How a file indents: a tab, or the step its space-indented lines take most (2 or 4), as VS
 * Code guesses it; 4 spaces when it says nothing. */
export function guessIndent(text: string): string {
  let tabs = 0;
  const steps = new Map<number, number>();
  let previous = 0;
  let n = 0;
  for (const line of text.split("\n", 2000)) {
    if (!line.trim()) continue;
    n++;
    if (line[0] === "\t") {
      tabs++;
      continue;
    }
    const lead = line.length - line.trimStart().length;
    const step = Math.abs(lead - previous);
    if (step === 2 || step === 4 || step === 8) steps.set(step, (steps.get(step) ?? 0) + 1);
    previous = lead;
  }
  if (tabs && tabs * 2 >= n) return "\t";
  let best = 4;
  let most = 0;
  for (const [step, count] of steps) if (count > most || (count === most && step < best)) [best, most] = [step, count];
  return " ".repeat(best);
}

/** The line ending a file is written with: CRLF when its first one is. */
export function eolOf(text: string): Eol {
  const at = text.indexOf("\n");
  return at > 0 && text[at - 1] === "\r" ? "\r\n" : "\n";
}

/** A file's text as the editor holds it: every line ending a "\n", the odd one of a file that
 * mixes them too. CodeMirror breaks a line at a lone "\r" as well, so one left in would come out as
 * an empty line of its own. */
export function plainText(text: string): string {
  return text.replace(/\r\n?/g, "\n");
}

/** The editor's text as the file holds it: its line endings put back. */
export function textOf(doc: Text, eol: Eol): string {
  return doc.toJSON().join(eol);
}

/* ---------- the editor ---------- */

const theme = EditorView.theme({
  "&": { height: "100%", backgroundColor: "var(--bg-log)", color: "var(--text)", fontSize: "12px" },
  "&.cm-focused": { outline: "none" },
  ".cm-scroller": { fontFamily: "var(--font-mono)", lineHeight: "19px", scrollbarWidth: "thin" },
  ".cm-content": { padding: "6px 0 40px", caretColor: "var(--text-strong)" },
  ".cm-line": { padding: "0 24px 0 2px" },
  ".cm-gutters": { backgroundColor: "var(--bg-log)", border: "0", color: "var(--text-faint)" },
  ".cm-lineNumbers .cm-gutterElement": { padding: "0 10px 0 14px", opacity: "0.75" },
  ".cm-activeLineGutter": { backgroundColor: "var(--bg-code-line)" },
  ".cm-activeLineGutter.cm-gutterElement": { color: "var(--text-soft)", opacity: "1" },
  ".cm-activeLine": { backgroundColor: "var(--bg-code-line)" },
  ".cm-cursor, .cm-dropCursor": { borderLeftColor: "var(--text-strong)", borderLeftWidth: "2px" },
  "&.cm-focused > .cm-scroller > .cm-selectionLayer .cm-selectionBackground, .cm-selectionBackground, ::selection": { backgroundColor: "var(--bg-code-select)" },
  ".cm-searchMatch": { backgroundColor: "var(--bg-code-hit)", borderRadius: "2px" },
  ".cm-searchMatch.cm-searchMatch-selected": { backgroundColor: "var(--bg-code-here)", boxShadow: "0 0 0 1px var(--text-faint)" },
  ".cm-selectionMatch": { backgroundColor: "var(--bg-code-hit)" },
  "&.cm-focused .cm-matchingBracket": { backgroundColor: "var(--bg-code-hit)", outline: "1px solid var(--text-faint)" },
  "&.cm-focused .cm-nonmatchingBracket": { outline: "1px solid var(--crash)" },
  ".cm-git": { width: "3px", marginRight: "9px" },
  ".cm-git .cm-gutterElement": { padding: "0" },
  ".cm-git-add": { background: "var(--g-add)", opacity: "0.75", borderRadius: "1px" },
  ".cm-git-mod": { background: "var(--g-mod)", opacity: "0.7", borderRadius: "1px" },
  ".cm-git-del": { background: "linear-gradient(to bottom, var(--g-del) 0 4px, transparent 4px)" },
  ".cm-panels": { display: "none" },
});

/** The search's own panel: nothing on screen (the window draws its bar, CodeEditor), there only
 * so that CodeMirror marks what the query finds. */
const hiddenPanel = () => ({ dom: document.createElement("div"), top: true });

const isMacKeys = /Mac|iPhone|iPad/.test(navigator.platform);

/** The window's own keys, before CodeMirror's: ⌘S and ⌥⌘S save, ⌘F and ⌥⌘F open its bar, ⌃G
 * (Ctrl+G elsewhere) goes to a line. */
const ownKeys = Prec.highest(
  keymap.of([
    { key: "Mod-s", preventDefault: true, run: own("save") },
    { key: isMacKeys ? "Mod-Alt-s" : "Mod-k s", preventDefault: true, run: own("saveAll") },
    { key: "Mod-f", preventDefault: true, run: own("find") },
    { key: isMacKeys ? "Mod-Alt-f" : "Mod-h", preventDefault: true, run: own("replace") },
    { key: "Ctrl-g", preventDefault: true, run: own("goto") },
  ]),
);

/** The indentation in use, so the status bar's pick changes it in place. */
export const indentation = new Compartment();

export function indentExtension(unit: string): Extension {
  return [indentUnit.of(unit), EditorState.tabSize.of(unit === "\t" ? 4 : unit.length)];
}

/** A new editor state for a file's text (`\n` between its lines). */
export function editorState(file: string, text: string, unit: string, selection?: EditorSelection): EditorState {
  const comments = commentsOf(file);
  return EditorState.create({
    doc: text,
    selection,
    extensions: [
      ownKeys,
      lineNumbers(),
      gutter({ class: "cm-git", markers: (view) => view.state.field(gitField) }),
      highlightActiveLineGutter(),
      highlightSpecialChars(),
      history(),
      drawSelection(),
      EditorState.allowMultipleSelections.of(true),
      // VS Code's: ⌥-click adds a caret, ⇧⌥-drag a column.
      EditorView.clickAddsSelectionRange.of((event) => event.altKey),
      rectangularSelection({ eventFilter: (event) => event.altKey && event.shiftKey }),
      closeBrackets(),
      bracketMatching(),
      highlightActiveLine(),
      highlightSelectionMatches(),
      search({ top: true, createPanel: hiddenPanel }),
      indentation.of(indentExtension(unit)),
      comments ? EditorState.languageData.of(() => [{ commentTokens: comments }]) : [],
      keymap.of([...closeBracketsKeymap, ...defaultKeymap, ...searchKeymap.filter((binding) => binding.key !== "Mod-f" && binding.key !== "Mod-Alt-g"), ...historyKeymap, indentWithTab]),
      tokensField,
      colours,
      gitField,
      theme,
    ],
  });
}
