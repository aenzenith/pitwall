import { FitAddon } from "@xterm/addon-fit";
import { SearchAddon, type ISearchOptions } from "@xterm/addon-search";
import { SerializeAddon } from "@xterm/addon-serialize";
import { WebLinksAddon } from "@xterm/addon-web-links";
import { listen } from "@tauri-apps/api/event";
import { Terminal, type ITheme, type IWindowsPty } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import { computed, reactive, ref, watch, type Ref } from "vue";

import { accountByIdOf, accountName, codexAccounts } from "./accounts";
import { t } from "./i18n";
import { isLinux, isMac, isWindows, keys, primary, terminalChord, windowsBuild } from "./platform";
import { api, panelPlaces } from "./store";
import { resolvedTheme, themeAt, type ResolvedTheme } from "./theme";
import { tabAgent } from "./chat/agent";
import type { ClaudeAccount, TerminalView } from "./types";
import { agentKey } from "./format";

/**
 * The window's terminal views. Each open project terminal gets one xterm, made the first time
 * it is shown and kept while the shell lives: switching tabs or projects, or hiding the panel,
 * only moves its element in and out of the panel. One out of the page for a while sleeps (see
 * `Asleep`) and wakes, whole, when it is shown again.
 */

/**
 * What a terminal is drawn with in each theme. xterm paints by itself and takes its colours as
 * text, so these are written out here rather than read from the tokens: the ground, the text and
 * the scrollbar are the tokens' (--bg-log, --scroll-thumb…), the sixteen colours a shell's own.
 * On the light ground each of them is dark enough to read as text; its "white" is a grey.
 */
const THEMES: Record<ResolvedTheme, ITheme> = {
  dark: {
    background: "#0b0c0f",
    foreground: "#c9ced6",
    cursor: "#e6e8eb",
    cursorAccent: "#0b0c0f",
    selectionBackground: "rgba(115, 201, 145, 0.28)",
    scrollbarSliderBackground: "rgba(255, 255, 255, 0.13)",
    scrollbarSliderHoverBackground: "rgba(255, 255, 255, 0.24)",
    scrollbarSliderActiveBackground: "rgba(255, 255, 255, 0.32)",
    overviewRulerBorder: "rgba(0, 0, 0, 0)",
    black: "#1c1f25",
    red: "#f28b8b",
    green: "#73c991",
    yellow: "#e5c07b",
    blue: "#7aa2f7",
    magenta: "#c49ef0",
    cyan: "#6fc6d9",
    white: "#c7ccd3",
    brightBlack: "#5c626c",
    brightRed: "#ff9e9e",
    brightGreen: "#8fdcaa",
    brightYellow: "#f0d08e",
    brightBlue: "#94b6ff",
    brightMagenta: "#d6b4ff",
    brightCyan: "#8ad9e8",
    brightWhite: "#f2f3f5",
  },
  light: {
    background: "#ffffff",
    foreground: "#2a2f37",
    cursor: "#1b1e24",
    cursorAccent: "#ffffff",
    selectionBackground: "rgba(23, 117, 62, 0.2)",
    scrollbarSliderBackground: "rgba(15, 17, 20, 0.2)",
    scrollbarSliderHoverBackground: "rgba(15, 17, 20, 0.34)",
    scrollbarSliderActiveBackground: "rgba(15, 17, 20, 0.46)",
    overviewRulerBorder: "rgba(0, 0, 0, 0)",
    black: "#1b1e24",
    red: "#b42a2a",
    green: "#17753e",
    yellow: "#8a6a00",
    blue: "#2f5fc4",
    magenta: "#8447c4",
    cyan: "#0f7f96",
    white: "#646b76",
    brightBlack: "#6f7680",
    brightRed: "#d13b3b",
    brightGreen: "#1f8a4c",
    brightYellow: "#9c7000",
    brightBlue: "#3b6fd9",
    brightMagenta: "#8d5bd1",
    brightCyan: "#178299",
    brightWhite: "#8a909a",
  },
};

/** The main window's dark set stands on the night's road (styles/night.css), whose `--bg-log` is a
 *  deeper night than the other windows'; its terminals take that ground with it, and so do the
 *  terminals' window's, the same panel on the HUD kit's night. */
const NIGHT_LOG = "#06080b";

/** What a terminal of this window is drawn with in `theme`: THEMES, on the night's ground in the
 *  dark set of the main window and the terminals' window. */
function palette(theme: ResolvedTheme): ITheme {
  const base = THEMES[theme];
  const surface = document.documentElement.dataset.surface;
  return theme === "dark" && (surface === "main" || surface === "terminals") ? { ...base, background: NIGHT_LOG, cursorAccent: NIGHT_LOG } : base;
}

/**
 * The least contrast text keeps with the terminal's ground. A program that colours its output
 * for a dark terminal (true colour, near white) would vanish on the light one: there xterm
 * darkens whatever falls short. On the dark ground every colour is drawn as sent.
 */
const CONTRAST: Record<ResolvedTheme, number> = { dark: 1, light: 4.5 };

/**
 * What a search marks in a terminal, in each theme: every match and the one it stands on, in the
 * output's own find colours (tokens.css: --find-bg, --find-on-bg), written out as xterm takes
 * them (#RRGGBB); beside the scrollbar, the same marks in its ruler.
 */
const FIND: Record<ResolvedTheme, NonNullable<ISearchOptions["decorations"]>> = {
  dark: { matchBackground: "#3d3718", matchOverviewRuler: "#7a6a1c", activeMatchBackground: "#7a6a1c", activeMatchColorOverviewRuler: "#f0d08e" },
  light: { matchBackground: "#fbeeb0", matchOverviewRuler: "#e0b400", activeMatchBackground: "#f2c200", activeMatchColorOverviewRuler: "#8a6a00" },
};

type Chunk = { data: string | Uint8Array; answers: boolean; quiet: boolean; done?: () => void };

/** Keep query ownership with the bytes xterm is parsing, including writes queued before degradation. */
export class TerminalWrites {
  answers = false;
  quiet = false;
  private chunks: Chunk[] = [];

  constructor(private term: Terminal) {
    const held = () => this.answers || this.quiet;
    const parser = term.parser;
    parser.registerCsiHandler({ final: "n" }, held);
    parser.registerCsiHandler({ prefix: "?", final: "n" }, held);
    parser.registerCsiHandler({ final: "c" }, held);
    parser.registerCsiHandler({ prefix: ">", final: "c" }, held);
    parser.registerCsiHandler({ intermediates: "$", final: "p" }, held);
    parser.registerCsiHandler({ prefix: "?", intermediates: "$", final: "p" }, held);
    parser.registerDcsHandler({ intermediates: "$", final: "q" }, held);
  }

  get pending(): number { return this.chunks.length; }

  write(data: string | Uint8Array, answers: boolean, quiet = false, done?: () => void): void {
    this.chunks.push({ data, answers, quiet, done });
    if (this.chunks.length === 1) this.next();
  }

  private next(): void {
    const chunk = this.chunks[0];
    if (!chunk) return;
    this.answers = chunk.answers;
    this.quiet = chunk.quiet;
    this.term.write(chunk.data, () => {
      this.chunks.shift();
      this.quiet = false;
      chunk.done?.();
      this.next();
    });
  }
}

type View = {
  id: number;
  term: Terminal;
  fit: FitAddon;
  search: SearchAddon;
  /** What its search last asked xterm for (lib: `asked`), while its bar is open. */
  asked: string | null;
  element: HTMLElement;
  /** The theme it is drawn in. */
  theme: ResolvedTheme;
  /** Chunks up to this number are already drawn (or in the history being drawn). */
  seq: number;
  /** Chunks that arrive while the history is still loading. */
  queue: Array<{ seq: number; data: string; answers: boolean }> | null;
  cols: number;
  rows: number;
  /** Ordered writes and their query ownership; replay never sends stale answers. */
  output: TerminalWrites;
  /** While what it held asleep is drawn again, at the size it had: a fit waits for its end
   *  (`refit`: whether the shell is to hear it; null, none asked). */
  waking: boolean;
  refit: boolean | null;
  /** The Overview's call follows its screen (`followScreen`): it doesn't sleep meanwhile. */
  follows: number;
  /** Since when it has been out of the page (0: in it, or not looked at since). */
  hidden: number;
};

const views = new Map<number, View>();

/**
 * A terminal out of the page for `SLEEP_AFTER_MS` sleeps. Its xterm holds every cell of its
 * scrollback at twelve bytes each, a wide tab's full scrollback near 20 MB, and kept that for
 * every tab ever shown, so many tabs took hundreds of MB. Asleep, it is written down as the
 * sequences that draw it again (`SerializeAddon`, kept as UTF-8, a tenth of that or less) and let
 * go; the output that comes meanwhile waits beside it. Shown again, or its screen read, a new
 * xterm of the same size draws both, and nothing of it is lost: its lines, colours, cursor and
 * modes. A tab that couldn't be drawn again whole (another screen, a scroll region, a selection,
 * scrolled up, a search open) stays awake until it can.
 */
type Asleep = {
  snapshot: Uint8Array;
  /** The output that came since, as it came, and its length in characters. */
  pending: string[];
  size: number;
  seq: number;
  /** The xterm's size, which the snapshot is drawn at, and the size its shell last heard. */
  cols: number;
  rows: number;
  told: { cols: number; rows: number };
  answers: boolean;
};
const asleep = new Map<number, Asleep>();
const SLEEP_AFTER_MS = 2 * 60_000;
const SWEEP_MS = 30_000;
/** Output waiting beside a sleeping terminal past this many characters is drawn into it (`fold`). */
const PENDING_MAX = 512 * 1024;
const encoder = new TextEncoder();

void listen<{ id: number; seq: number; data: string; answers: boolean }>("terminal", (event) => {
  const { id, seq, data, answers } = event.payload;
  const sleeping = asleep.get(id);
  if (sleeping) {
    if (seq <= sleeping.seq) return;
    sleeping.seq = seq;
    sleeping.answers = answers;
    sleeping.pending.push(data);
    sleeping.size += data.length;
    if (sleeping.size > PENDING_MAX) fold(id);
    return;
  }
  const view = views.get(id);
  if (!view) return;
  if (view.queue) view.queue.push(event.payload);
  else if (seq > view.seq) {
    view.seq = seq;
    put(view, fromConpty(data), answers);
  }
});

/** Hands xterm what the terminal is to draw, counted until it is parsed; `done` after it. */
function put(view: View, data: string | Uint8Array, answers: boolean, quiet = false, done?: () => void): void {
  view.output.write(data, answers, quiet, done);
}

void listen<number>("terminal-exit", (event) => dispose(event.payload));

/**
 * Draws `view` in the theme of where it stands: the app's, or the dark one inside a night
 * (lib/theme: `themeAt`; no terminal stands in one today: they follow the theme).
 * Set only when it changes: xterm draws everything anew.
 */
function paint(view: View): void {
  const theme = themeAt(view.element);
  if (view.theme === theme) return;
  view.theme = theme;
  view.term.options.theme = colours(view);
  view.term.options.minimumContrastRatio = CONTRAST[theme];
  relook(view.id);
}

/**
 * A terminal's colours in its theme. While its search is open, the match it stands on (xterm's
 * selection, which xterm paints over a search's own marks) wears the find's colour as long as the
 * keyboard is out of the terminal, in the search's field.
 */
function colours(view: View): ITheme {
  const theme = palette(view.theme);
  return finds.has(view.id) ? { ...theme, selectionInactiveBackground: FIND[view.theme].activeMatchBackground } : theme;
}

// The theme changed (Settings, or the system's while it is followed): every open terminal with it.
watch(resolvedTheme, () => views.forEach(paint));

const options = {
  // Geist Mono is bundled; past it (box drawing, symbols), each system's own terminal font.
  fontFamily: isMac ? '"Geist Mono Variable", ui-monospace, Menlo, monospace' : '"Geist Mono Variable", "Cascadia Mono", Consolas, "DejaVu Sans Mono", monospace',
  fontSize: 12,
  lineHeight: 1.25,
  cursorBlink: true,
  scrollback: 5000,
  macOptionIsMeta: true,
  // The search's marks are decorations, still proposed API in xterm 6.
  allowProposedApi: true,
  // Where they show beside the scrollbar: as wide as xterm's scrollbar is anyway, so nothing moves.
  overviewRuler: { width: 14 },
};

/**
 * Windows 10's own ConPTY has no Shift In or Shift Out (SI, SO), which Windows 11's has: it keeps
 * each as a character in a cell, its cursor a column on, and passes it through, where xterm takes
 * it as a control that moves nothing. The two cursors part by a column and ConPTY's next move ends
 * a column short: Claude Code writes SI before the first key after a pause (since 2.1.152), and
 * that key's letter lands on the space after its `❯`, where nothing paints over it again. There
 * each is written as the space ConPTY counts it as; not before the build is known, as on Windows 11
 * that space would part them the other way, and never on the ConPTY bundled with the app, which
 * has them (`windowsPty` below).
 */
let shiftsAsCells = false;
const WINDOWS_11 = 22000;
const SHIFTS = /[\u000e\u000f]/g;

/** What a terminal's output is drawn as: as it came, but for the shifts above. */
function fromConpty(data: string): string {
  return shiftsAsCells ? data.replace(SHIFTS, " ") : data;
}

/**
 * Windows: the terminals run on ConPTY, which keeps a screen of its own and sends only what changed
 * on it. xterm is told so, or the two drift apart: a terminal that grows takes lines back from its
 * scrollback where ConPTY adds empty rows, and a letter left in a cell ConPTY takes for blank is
 * never painted over, one the program running there can't delete. Below build 21376 ConPTY doesn't
 * reflow wrapped lines and xterm mustn't either, which xterm reads from the build (lib/platform:
 * `windowsBuild`). Until the build is known, or without it, ConPTY alone; a terminal made before
 * it hears it then.
 *
 * The app brings a ConPTY of its own (`src-tauri/windows/conpty`), Windows Terminal's, which the
 * core's terminals run on whenever it lies beside the app (`conpty_bundled`): Windows 10's own
 * passes no mouse to a program, so Claude Code's fullscreen view couldn't be scrolled with the
 * wheel. Newer than Windows 11's, it reflows and has SI and SO on any Windows, so xterm goes by
 * Windows 11's build for it; Windows' own only where it is missing (a dev build without it).
 */
let windowsPty: IWindowsPty | undefined = isWindows ? { backend: "conpty" } : undefined;
if (isWindows) {
  void Promise.all([api.conptyBundled().catch(() => false), windowsBuild()]).then(([bundled, build]) => {
    const buildNumber = bundled ? WINDOWS_11 : build;
    if (buildNumber === null) return;
    windowsPty = { backend: "conpty", buildNumber };
    shiftsAsCells = buildNumber < WINDOWS_11;
    for (const view of views.values()) view.term.options.windowsPty = windowsPty;
  });
}

/** How many columns and rows a terminal in `host` would have, before any shell starts. */
export function measure(host: HTMLElement): { cols: number; rows: number } | null {
  const probe = document.createElement("div");
  probe.style.cssText = "position: absolute; inset: 0; visibility: hidden";
  host.appendChild(probe);
  const term = new Terminal(options);
  const fit = new FitAddon();
  term.loadAddon(fit);
  term.open(probe);
  const size = fit.proposeDimensions();
  term.dispose();
  probe.remove();
  return size && size.cols > 0 && size.rows > 0 ? { cols: size.cols, rows: size.rows } : null;
}

/** Windows and Linux: the terminal's selection to the clipboard (the core's, as the web view's
 * own copy needs a copy event these keys don't make), and the selection goes. */
function copySelection(term: Terminal, event: KeyboardEvent): void {
  event.preventDefault();
  if (!term.hasSelection()) return;
  void api.copyText(term.getSelection());
  term.clearSelection();
}

/**
 * A web address in a terminal: one it printed (`WebLinksAddon`) or a program's own link (OSC 8),
 * http and https only. ⌘-click (Ctrl-click on Windows and Linux) opens it in the browser through
 * the core (`open_url`), as Terminal.app, iTerm and VS Code do; a plain click stays the
 * terminal's, so selecting the address (a double-click too) never opens it. Over it, a tooltip
 * says so.
 */
function openLink(event: MouseEvent, uri: string): void {
  if (primary(event) && /^https?:\/\//i.test(uri)) void api.openUrl(uri);
}

/** The tooltip over a link of the terminal in `element`. */
function linkHint(element: HTMLElement): { hover: () => void; leave: () => void } {
  return {
    hover() {
      element.title = t("terminal.openLink", { key: keys("mod") });
    },
    leave() {
      element.removeAttribute("title");
    },
  };
}

/** The panel's keys for its panes (lib/panes: `paneAction`), as the panel claims them now: kept
 * from the shell, they bubble to the panel. */
export const paneKeys: { claim: (event: KeyboardEvent) => boolean } = { claim: () => false };

const textContent = Object.getOwnPropertyDescriptor(Node.prototype, "textContent")!;

/** xterm's renderer writes its rows' style sheet again at every resize, the same text each time
 * (`DomRenderer._updateDimensions`). WebKit takes each write as a new sheet and builds the whole
 * window's styles again, so a terminal that follows a sliding column cost each frame of the slide
 * that much. The same text written again is left as it is; a new one (a theme) is written. */
function keepSheets(host: HTMLElement): void {
  for (const sheet of host.querySelectorAll<HTMLStyleElement>(".xterm-screen > style")) {
    Object.defineProperty(sheet, "textContent", {
      configurable: true,
      get(this: Node) {
        return textContent.get!.call(this);
      },
      set(this: Node, text: string | null) {
        if (textContent.get!.call(this) !== text) textContent.set!.call(this, text);
      },
    });
  }
}

/** A new xterm for terminal `id`: one asleep wakes from what it held, any other draws the history
 * the core kept of it. */
function create(id: number): View {
  const sleeping = asleep.get(id);
  asleep.delete(id);
  const element = document.createElement("div");
  element.className = "terminal-host";

  // The app's theme for now; `attach` looks again once it stands in its panel.
  const theme = resolvedTheme.value;
  const hint = linkHint(element);
  const size = sleeping ? { cols: sleeping.cols, rows: sleeping.rows } : {};
  const term = new Terminal({ ...options, ...size, windowsPty, theme: palette(theme), minimumContrastRatio: CONTRAST[theme], linkHandler: { activate: openLink, ...hint } });
  const fit = new FitAddon();
  term.loadAddon(fit);
  term.loadAddon(new WebLinksAddon(openLink, hint));
  const search = new SearchAddon({ highlightLimit: FIND_LIMIT });
  term.loadAddon(search);
  search.onDidChangeResults(({ resultIndex, resultCount }) => {
    const find = finds.get(id);
    if (!find) return;
    find.index = resultIndex;
    find.count = resultCount;
  });
  term.open(element);
  keepSheets(element);

  // The panel's own keys; everything else goes to the shell. Returning false keeps a key from
  // the shell: it bubbles to the window, its default (copy, paste) left to the web view.
  //  - macOS: ⌘T and ⌘W belong to the window (the keyboard into the panel, close tab); ⌘K clears, like Terminal.app;
  //    ⌘C and ⌘V copy and paste through the web view.
  //  - The search's keys (`findKey`) are the search's, here and nowhere else.
  //  - Windows, Linux: Ctrl+letter is the shell's (Ctrl+C, Ctrl+D, Ctrl+K, Ctrl+R, Ctrl+T…), so
  //    the panel's keys take Ctrl+Shift (lib/platform: terminalChord), as Windows Terminal,
  //    GNOME Terminal and Konsole do: Ctrl+Shift+T new tab, Ctrl+Shift+W closes it, Ctrl+Shift+K
  //    clears, Ctrl+Shift+C copies the selection, Ctrl+Shift+V pastes. On Windows also Windows
  //    Terminal's own: Ctrl+C copies while text is selected (^C otherwise), Ctrl+V pastes.
  term.attachCustomKeyEventHandler((event) => {
    if (event.type !== "keydown") return true;
    if (paneKeys.claim(event)) return false;
    const find = findKey(event);
    if (find === "open" || (find && finds.has(id))) {
      event.preventDefault();
      event.stopPropagation();
      if (find === "open") openFind(id);
      else findStep(id, find);
      return false;
    }
    if (isMac) {
      if (!event.metaKey) return true;
      if (event.code === "KeyK") {
        term.clear();
        relook(id);
        return false;
      }
      return event.code !== "KeyT" && event.code !== "KeyW";
    }
    const plainCtrl = event.ctrlKey && !event.shiftKey && !event.altKey && !event.metaKey;
    if (isWindows && plainCtrl && event.code === "KeyC" && term.hasSelection()) {
      copySelection(term, event);
      return false;
    }
    // Ctrl+V: the web view's paste, which xterm takes as typed text.
    if (isWindows && plainCtrl && event.code === "KeyV") return false;
    if (!terminalChord(event)) return true;
    switch (event.code) {
      case "KeyK":
        event.preventDefault();
        term.clear();
        relook(id);
        return false;
      case "KeyC":
        copySelection(term, event);
        return false;
      case "KeyV":
        // WebView2 pastes on Ctrl+Shift+V by itself; WebKitGTK doesn't, so the clipboard is read.
        if (isLinux) {
          event.preventDefault();
          void navigator.clipboard?.readText().then((text) => text && term.paste(text), () => undefined);
        }
        return false;
      case "KeyT":
      case "KeyW":
        return false;
      default:
        return true;
    }
  });
  const view: View = { id, term, fit, search, asked: null, element, theme, seq: 0, queue: [], cols: 0, rows: 0, output: new TerminalWrites(term), waking: false, refit: null, follows: 0, hidden: 0 };
  views.set(id, view);
  term.onData((data) => {
    if (view.output.quiet && data.startsWith("\x1b")) return;
    void api.writeTerminal(id, data);
  });

  if (sleeping) {
    wake(view, sleeping);
    return view;
  }

  // History first; chunks that arrived meanwhile are kept only if they are newer than it.
  void api.terminalBuffer(id).then((buffer) => {
    put(view, fromConpty(buffer.data), buffer.answers, true);
    view.seq = buffer.seq;
    for (const chunk of view.queue ?? []) {
      if (chunk.seq > view.seq) {
        view.seq = chunk.seq;
        put(view, fromConpty(chunk.data), chunk.answers);
      }
    }
    view.queue = null;
  });

  return view;
}

/** Draws what `view`'s terminal held asleep: its snapshot, then the output that came since. A fit
 * asked meanwhile is made at the end, so that the snapshot draws at the size it was taken at. */
function wake(view: View, sleeping: Asleep): void {
  view.seq = sleeping.seq;
  view.cols = sleeping.told.cols;
  view.rows = sleeping.told.rows;
  view.queue = null;
  view.waking = true;
  put(view, sleeping.snapshot, sleeping.answers, true);
  for (const data of sleeping.pending) put(view, fromConpty(data), sleeping.answers, true);
  put(view, "", sleeping.answers, true, () => {
    view.waking = false;
    // The keyboard came before its modes did: a program that asked to hear of it hears it now.
    if (view.term.modes.sendFocusMode && view.element.contains(document.activeElement)) void api.writeTerminal(view.id, "\x1b[I");
    const refit = view.refit;
    view.refit = null;
    if (refit !== null && views.get(view.id) === view) fitView(view.id, refit);
  });
}

/** xterm's own state that the snapshot doesn't hold: read where xterm keeps it, as there is no
 * other way. */
type Inner = {
  coreService?: { isCursorHidden?: unknown; decPrivateModes?: { cursorStyle?: unknown; cursorBlink?: unknown } };
  coreMouseService?: { activeEncoding?: unknown };
  buffer?: { scrollTop?: unknown; scrollBottom?: unknown };
};

/** How a program's mouse reports are written, as it asked for them. */
const ENCODINGS: Record<string, string> = { DEFAULT: "", SGR: "\x1b[?1006h", SGR_PIXELS: "\x1b[?1016h" };
/** The cursor's shapes as DECSCUSR sets them steady (one less blinks). */
const CURSORS: Record<string, number> = { block: 2, underline: 4, bar: 6 };

/**
 * The sequences that set again what `SerializeAddon` leaves out of a snapshot: the mouse reports'
 * encoding, a hidden cursor, the cursor's shape and blinking. Null when the terminal can't be
 * drawn again whole: a scroll region set, or xterm not keeping these where they are looked for
 * (another version), which keeps it awake rather than lose them.
 */
function unserialized(term: Terminal): string | null {
  const inner = (term as unknown as { _core?: Inner })._core;
  const hidden = inner?.coreService?.isCursorHidden;
  const modes = inner?.coreService?.decPrivateModes;
  const encoding = inner?.coreMouseService?.activeEncoding;
  if (typeof hidden !== "boolean" || !modes || typeof encoding !== "string" || !(encoding in ENCODINGS)) return null;
  if (inner?.buffer?.scrollTop !== 0 || inner.buffer.scrollBottom !== term.rows - 1) return null;
  let text = ENCODINGS[encoding] + (hidden ? "\x1b[?25l" : "");
  if (typeof modes.cursorStyle === "string" && modes.cursorStyle in CURSORS) text += `\x1b[${CURSORS[modes.cursorStyle] - (modes.cursorBlink === true ? 1 : 0)} q`;
  if (term.options.cursorBlink !== options.cursorBlink) text += term.options.cursorBlink ? "\x1b[?12h" : "\x1b[?12l";
  return text;
}

/** Puts `view` to sleep (`Asleep`), unless something of it couldn't be drawn again. */
function sleep(view: View): void {
  const { term } = view;
  const buffer = term.buffer.active;
  if (view.output.pending || view.queue || view.waking || view.follows) return;
  if (buffer.type !== "normal" || buffer.viewportY !== buffer.baseY || term.hasSelection() || term.modes.synchronizedOutputMode) return;
  const beyond = unserialized(term);
  if (beyond === null) return;
  const serialize = new SerializeAddon();
  term.loadAddon(serialize);
  const snapshot = encoder.encode(serialize.serialize() + beyond);
  asleep.set(view.id, { snapshot, pending: [], size: 0, seq: view.seq, cols: term.cols, rows: term.rows, told: { cols: view.cols, rows: view.rows }, answers: view.output.answers });
  views.delete(view.id);
  term.dispose();
  view.element.remove();
}

/** A sleeping terminal whose waiting output outgrew `PENDING_MAX`: drawn into a new xterm, which
 * sleeps again at the next sweep. */
function fold(id: number): void {
  create(id).hidden = 1;
}

// Every so often, the terminals out of the page long enough sleep: the panel's, another project's,
// a closed call's. The ones it shows, the one the call holds and one being searched never do.
setInterval(() => {
  const now = Date.now();
  for (const view of [...views.values()]) {
    if (view.element.isConnected || lent.value === view.id || finds.has(view.id)) view.hidden = 0;
    else if (!view.hidden) view.hidden = now;
    else if (now - view.hidden >= SLEEP_AFTER_MS) sleep(view);
  }
}, SWEEP_MS);

/**
 * Puts the terminal into `host` and, unless `focus` is false (the keyboard is picking tabs),
 * focuses it. With `fit` it is also sized to the host; a collapsed panel passes false, so the
 * shell isn't squeezed to its tab row: a view first made there is drawn at `size` (the open panel's,
 * which its program draws at), or its screen would be read wrapped at xterm's own 80 columns
 * (`screenOf`).
 */
export function attach(id: number, host: HTMLElement, fit = true, focus = true, size?: () => { cols: number; rows: number } | null): void {
  // A tab the Overview's call holds stays where the call put it: the panel can't take it back.
  if (lent.value === id && host !== lentHost) return;
  // A chat has no xterm and no PTY: it draws itself (ChatView), and only takes the keyboard.
  if (isChatTab(id)) {
    if (focus) chatHosts.get(id)?.focus();
    return;
  }
  let view = views.get(id);
  if (!view) {
    const woken = asleep.has(id);
    view = create(id);
    const room = fit || woken ? null : size?.();
    if (room) view.term.resize(room.cols, room.rows);
  }
  if (view.element.parentElement !== host) {
    host.replaceChildren(view.element);
  }
  paint(view);
  if (fit) fitView(id);
  if (focus) view.term.focus();
}

/** The tab whose view the Overview's call holds for now (null: none). */
export const lent: Ref<number | null> = ref(null);
let lentHost: HTMLElement | null = null;

/** The tab's view into `host` (fitted to it, the keyboard with it unless `focus` is false): the panel shows nothing of it until it is given back. A chat tab is never lent: it has no view to move, and the call draws nothing of a chat (its ChatView stays in the panel). */
export function lend(id: number, host: HTMLElement | null, focus = true): void {
  if (isChatTab(id)) return;
  lent.value = id;
  lentHost = host;
  if (host && !isChatTab(id)) attach(id, host, true, focus);
}

/** The tab back to the panel (no-op unless it is the one lent): the panel puts its view back where it shows it and fits it again. */
export function giveBack(id: number): void {
  if (lent.value !== id) return;
  lent.value = null;
  lentHost = null;
}

/* ---------- a tab's screen, read (the Overview's call: lib/screenAsk) ---------- */

/** A screen read: its rows, top first, and of a row the text drawn on a ground of its own (a
 * TUI's highlighted tab), every other cell a space. */
export type Screen = { lines: string[]; lit: (row: number) => string };

/** How far over the screen's top a read reaches into the scrollback: a dialog taller than the tab
 * (Claude Code's, for a command of many lines) has its top there. */
const SCREEN_BACK = 60;

/** The rows a terminal tab's screen shows now, with the scrollback's last rows over them: its foot,
 * wherever its view is scrolled; null for a tab with no view in this page (a chat, one not followed
 * yet). Read when asked, kept by no one. */
export function screenOf(id: number): Screen | null {
  const view = views.get(id) ?? (asleep.has(id) ? create(id) : undefined);
  if (!view) return null;
  const buffer = view.term.buffer.active;
  const top = Math.max(0, buffer.baseY - SCREEN_BACK);
  const lines: string[] = [];
  for (let y = top; y < buffer.baseY + view.term.rows; y++) lines.push(buffer.getLine(y)?.translateToString(true) ?? "");
  const lit = (row: number): string => {
    const line = buffer.getLine(top + row);
    if (!line) return "";
    let text = "";
    for (let x = 0; x < line.length; x++) {
      const cell = line.getCell(x);
      if (!cell || cell.getWidth() === 0) continue;
      text += cell.isBgDefault() ? " ".repeat(cell.getWidth()) : cell.getChars() || " ";
    }
    return text;
  };
  return { lines, lit };
}

/** `change` after each write the tab's screen took, until what it returns is called. A tab this
 * page has no view of yet gets one, at `size` (the panel's, which the core gave the tab it
 * opened), so that its history draws as its program drew it. Nothing for a chat. */
export function followScreen(id: number, size: { cols: number; rows: number } | null, change: () => void): () => void {
  if (isChatTab(id)) return () => undefined;
  let view = views.get(id);
  if (!view) {
    // One asleep keeps the size it was drawn at.
    const woken = asleep.has(id);
    view = create(id);
    if (!woken && size && size.cols > 0 && size.rows > 0) view.term.resize(size.cols, size.rows);
  }
  const followed = view;
  followed.follows++;
  const listener = followed.term.onWriteParsed(change);
  let stopped = false;
  return () => {
    if (stopped) return;
    stopped = true;
    followed.follows--;
    listener.dispose();
  };
}

export function focusView(id: number): void {
  const chat = chatHosts.get(id);
  if (chat) chat.focus();
  else views.get(id)?.term.focus();
}

/** Sizes the terminal to its host and tells the shell. */
export function fitView(id: number, tell = true): void {
  if (isChatTab(id)) return;
  const view = views.get(id);
  if (!view || !view.element.isConnected) return;
  if (view.waking) {
    view.refit = !!view.refit || tell;
    return;
  }
  view.fit.fit();
  // A size still on its way (the history sliding in beside it): the view follows it frame by
  // frame, the shell hears only the size it ends at.
  if (!tell) return;
  if (view.term.cols !== view.cols || view.term.rows !== view.rows) {
    view.cols = view.term.cols;
    view.rows = view.term.rows;
    void api.resizeTerminal(id, view.cols, view.rows);
  }
}

export function dispose(id: number): void {
  // A tab that closes while lent leaves nothing to give back.
  if (lent.value === id) giveBack(id);
  if (chatHosts.has(id)) finds.delete(id);
  asleep.delete(id);
  const view = views.get(id);
  if (!view) return;
  finds.delete(id);
  view.term.dispose();
  view.element.remove();
  views.delete(id);
}

/* ---------- the tabs on screen ---------- */

/** What the core was last told of them, in order; null: nothing yet, or the panel is no longer this
 * page's. */
let told: number[] | null = null;
let telling: ReturnType<typeof setTimeout> | undefined;
/** How long the core hears of tabs that only left the screen after they did. */
const LEFT_MS = 300;

/**
 * The panel says which tabs it shows right now (terminals and chats, by their ids), or null: the
 * panel is no longer this page's (it went to the other window), and this page says nothing more.
 * The core hears it (`set_tabs_shown`) only when the tabs changed: it sends a tab that is not
 * among them its output in bigger, rarer batches, and at once what it held when the tab comes in.
 * So a tab that came on screen is told at once; tabs that only went (the panel folded, the window
 * hidden) a moment later, since a tab told as shown too long costs nothing, and a page that goes
 * for good (the terminals' window closing) then says nothing after the page that took the panel.
 * The laps' tabs (LapResultDialog) are not the panel's and never told: the core takes them for
 * shown always.
 */
export function showTabs(ids: readonly number[] | null): void {
  clearTimeout(telling);
  if (ids === null) {
    told = null;
    return;
  }
  const next = [...new Set(ids)].sort((a, b) => a - b);
  if (told && next.length === told.length && next.every((id, i) => id === told![i])) return;
  const tell = (): void => {
    told = next;
    // Not taken: told again at the next look, or a tab on screen would stay hidden to the core.
    void api.setTabsShown(next).catch(() => {
      if (told === next) told = null;
    });
  };
  const before = told;
  if (next.some((id) => !before?.includes(id))) tell();
  else telling = setTimeout(tell, LEFT_MS);
}

/* ---------- chat tabs ---------- */

/**
 * A chat tab (`kind: "chat"`, window/chat/ChatView) has no xterm and no PTY: nothing is sized,
 * written or read for it. Its view registers here while it is up, so the panel's calls (the
 * keyboard, ⌘F and the search bar) reach it as they reach a terminal.
 */
export type ChatHost = {
  focus: () => void;
  /** The text selected in the conversation, on one line, or "". */
  selection: () => string;
  /** Looks for `query`; `step` moves from where the search stands (none: stays). */
  search: (query: string, options: { caseSensitive: boolean; wholeWord: boolean; regex: boolean }, step: FindStep | null) => { index: number; count: number; invalid: boolean };
  clear: () => void;
};
const chatHosts = new Map<number, ChatHost>();

/** The chat tabs the snapshot lists. */
const chatTabs = computed(() => {
  const ids = new Set<number>();
  for (const project of panelPlaces.value) for (const view of project.terminals ?? []) if (view.kind === "chat") ids.add(view.id);
  return ids;
});

export function isChatTab(id: number): boolean {
  return chatHosts.has(id) || chatTabs.value.has(id);
}

/** A chat's view comes up (its host) or goes (null). */
export function hostChat(id: number, host: ChatHost | null, was?: ChatHost): void {
  if (host) chatHosts.set(id, host);
  else {
    // Two views of one chat may swap (the panel's and the call's): only the one that registered
    // last may remove its entry.
    if (was && chatHosts.get(id) !== was) return;
    chatHosts.delete(id);
    finds.delete(id);
  }
}

/* ---------- ⌘F: a terminal's search ---------- */

/** How many matches are marked and counted; past them the count reads "1000+". */
export const FIND_LIMIT = 1000;

/**
 * A terminal's search, while its bar is open: what is looked for, the match it stands on (from 0;
 * -1 with none, or one past the counted ones) of how many, whether the pattern doesn't parse, and
 * whether the bar's field is to take the keyboard.
 */
export type TerminalFind = { query: string; index: number; count: number; invalid: boolean; focus: boolean };

/** The searches open, by terminal. In memory only, as the terminal's lines are. */
export const finds = reactive(new Map<number, TerminalFind>());

/** Match case, whole word, regular expression: one choice for every terminal, until Pitwall quits. */
export const findOptions = reactive({ caseSensitive: false, wholeWord: false, regex: false });

export type FindStep = "next" | "previous";

/**
 * The search's keys, as VS Code's terminal has them: ⌘F opens it (Ctrl+Shift+F on Windows and
 * Linux, where Ctrl+F is the shell's), ⌘G and ⇧⌘G (F3 and Shift+F3) step down and up.
 */
export function findKey(event: KeyboardEvent): "open" | FindStep | null {
  if (isMac) {
    if (!event.metaKey || event.ctrlKey || event.altKey) return null;
    if (event.code === "KeyF") return event.shiftKey ? null : "open";
    return event.code === "KeyG" ? (event.shiftKey ? "previous" : "next") : null;
  }
  if (event.key === "F3" && !event.ctrlKey && !event.altKey && !event.metaKey) return event.shiftKey ? "previous" : "next";
  return terminalChord(event) && event.code === "KeyF" ? "open" : null;
}

/** The characters xterm's search takes for no part of a word, escaped for a character class. */
const WORD_EDGE = " ~!@#$%^&*()+`-=[]{}|\\;:\"',./<>?".replace(/[\\\]^-]/g, "\\$&");

/** Whether this WebKit has lookbehind (Safari 16.4 and later). */
const LOOKBEHIND = (() => {
  try {
    return new RegExp("(?<!a)b").test("b");
  } catch {
    return false;
  }
})();

/**
 * What xterm is asked to look for: the query, and as a regular expression the choices make it.
 * Whole word goes as the word between lookarounds of xterm's own word edges, since xterm's own
 * whole-word search tests only a line's first match (`laps … {lap}` finds no `lap`); without
 * lookbehind, xterm's own. Null for a regular expression that doesn't parse (xterm would throw).
 * `edged`: asked with those lookarounds.
 */
function asked(query: string): { term: string; options: ISearchOptions; edged: boolean } | null {
  const { caseSensitive, wholeWord, regex } = findOptions;
  let term = query;
  let options: ISearchOptions = { caseSensitive, wholeWord, regex };
  const edged = wholeWord && LOOKBEHIND;
  if (edged) {
    const body = regex ? query : query.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
    term = `(?<![^${WORD_EDGE}])(?:${body})(?![^${WORD_EDGE}])`;
    options = { caseSensitive, wholeWord: false, regex: true };
  }
  if (options.regex) {
    try {
      new RegExp(term, "g");
    } catch {
      return null;
    }
  }
  return { term, options, edged };
}

/** Looks for the query from the match the search stands on (the selection), up (`previous`, to
 * older lines) or down, round at the ends; with none, from the newest line up. */
function look(id: number, step: FindStep | null): void {
  const chat = chatHosts.get(id);
  const find = finds.get(id);
  if (chat && find) {
    const found = chat.search(find.query, findOptions, step);
    find.index = found.index;
    find.count = found.count;
    find.invalid = found.invalid;
    return;
  }
  const view = views.get(id);
  if (!view || !find) return;
  const ask = find.query ? asked(find.query) : null;
  find.invalid = !!find.query && !ask;
  if (!ask) {
    view.asked = null;
    view.search.clearDecorations();
    view.term.clearSelection();
    find.index = -1;
    find.count = 0;
    return;
  }
  // xterm hands a regular expression the part of a line from the selection on, or up to it, so
  // whole word's lookarounds take the cut for a word's edge: asked anew, it starts from the newest
  // line rather than from the selection another query made. Stepping from a match it found cuts at
  // that match's own edges, which are a word's.
  const key = `${ask.term}\u0000${ask.options.caseSensitive}`;
  if (ask.edged && key !== view.asked) view.term.clearSelection();
  view.asked = key;
  const options: ISearchOptions = { ...ask.options, decorations: FIND[view.theme] };
  if (step === "next") view.search.findNext(ask.term, options);
  else view.search.findPrevious(ask.term, options);
}

/** Marks drawn anew where the search stands: the theme or a choice changed, or the terminal was
 * cleared. */
function relook(id: number): void {
  if (chatHosts.has(id)) return look(id, null);
  const view = views.get(id);
  if (!view || !finds.get(id)?.query) return;
  view.search.clearDecorations();
  look(id, "previous");
}

/** ⌘F: the terminal's search bar, its field taking the keyboard. Text selected in the terminal,
 * on one line, is what it looks for. */
export function openFind(id: number): void {
  const chat = chatHosts.get(id);
  if (chat) {
    const seed = chat.selection() || null;
    const find = finds.get(id);
    if (!find) finds.set(id, { query: seed ?? "", index: -1, count: 0, invalid: false, focus: true });
    else {
      find.focus = true;
      if (seed === null || seed === find.query) return;
      find.query = seed;
    }
    if (seed !== null) look(id, "previous");
    return;
  }
  const view = views.get(id);
  if (!view) return;
  const picked = view.term.hasSelection() ? view.term.getSelection() : "";
  const seed = picked.trim() && !picked.includes("\n") ? picked : null;
  const find = finds.get(id);
  if (!find) {
    finds.set(id, { query: seed ?? "", index: -1, count: 0, invalid: false, focus: true });
    view.term.options.theme = colours(view);
  } else {
    find.focus = true;
    if (seed === null || seed === find.query) return;
    find.query = seed;
  }
  if (seed !== null) look(id, "previous");
}

/** The search closes: its marks go, the match it stood on stays selected (⌘C copies it), and the
 * keyboard goes back to the terminal. */
export function closeFind(id: number): void {
  finds.delete(id);
  const chat = chatHosts.get(id);
  if (chat) {
    chat.clear();
    chat.focus();
    return;
  }
  const view = views.get(id);
  if (!view) return;
  view.asked = null;
  view.search.clearDecorations();
  view.term.options.theme = colours(view);
  view.term.focus();
}

/** Typed: looked for from where the search stands, so each letter narrows the same match (with
 * whole word, from the newest line: `look`). */
export function findQuery(id: number, query: string): void {
  const find = finds.get(id);
  if (!find) return;
  find.query = query;
  look(id, "previous");
}

/** To the match below (`next`) or above. */
export function findStep(id: number, step: FindStep): void {
  if (finds.get(id)?.query) look(id, step);
}

export function toggleFindOption(option: keyof typeof findOptions): void {
  findOptions[option] = !findOptions[option];
  for (const id of finds.keys()) relook(id);
}

/* ---------- Codex's accounts, for its tabs ---------- */

/** Codex's accounts (lib/accounts `codexAccounts`: the Fuel payload's, as the core sends them while
 * Codex is on), the main one first, then each added in the order added, the one new Codex
 * sessions use marked; none sent yet is the main account alone. */
export { codexAccounts };

/** More than Codex's main account: "+"'s Codex account section and a Codex tab's badge show only
 * then. */
export const severalCodexAccounts = computed(() => codexAccounts.value.length > 1);

export function codexAccountName(account: ClaudeAccount): string {
  return accountName(account);
}

/** The name a tab shows beside its own: the account its agent runs with (a Codex tab's or a Codex
 * chat's a Codex account, any other's a Claude account), when it is another than the main one and still listed. */
export function tabAccountLabel(view: TerminalView | undefined): string | null {
  // A shell tab's: Claude's.
  const account = accountByIdOf(tabAgent(view) ?? "claude", view?.account);
  return account && !account.main ? accountName(account) : null;
}

/** A terminal's tooltip, on its tab and its pane's head: what they show short said whole (the
 * account it runs with, an administrator's shield), then how to rename it. */
export function terminalTip(view: TerminalView | undefined): string {
  const account = tabAccountLabel(view);
  const by = view?.by && t(agentKey("terminal.byRadio", view.by));
  return [view?.rest && t("terminal.rest.tip"), by, account && t("terminal.accountTip", { name: account }), view?.elevated && t("terminal.adminTip"), t("terminal.renameHint")]
    .filter(Boolean)
    .join("\n");
}
