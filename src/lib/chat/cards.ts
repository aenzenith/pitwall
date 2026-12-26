// What a chat's permission card may offer as "Yes, and don't ask again" (docs/SOHBET.md,
// Permissions): only entries the CLI suggested for that request (`permission_suggestions`), to
// the place the user picks. The core copies the entries named by index and sets the destination
// on each, so the choice of indices and places here decides what lands in a settings file.

import type { Key } from "../i18n";
import { agentOf } from "../types";
import { partOf } from "../agentParts";
import type { CanUseToolRequest, FormSpec, PermissionDestination } from "./wire";

/** Where a rule can be kept, as the card offers them: this project for me, shared with the team,
 * every project, this session alone. */
export const RULE_PLACES: PermissionDestination[] = ["localSettings", "projectSettings", "userSettings", "session"];

export type AlwaysOffer = {
  /** Indices into the request's `permission_suggestions`: what the answer names. */
  suggestions: number[];
  /** Where it may be kept; the first one the card opens on is `initial`. */
  places: PermissionDestination[];
  initial: PermissionDestination;
  /** What would be allowed, to show: `Bash(git status:*)`, folders, a mode. */
  rules: string[];
  directories: string[];
  mode: string | null;
};

/**
 * The "always" offer of a request, or null when there is none (no suggestions, or the CLI said
 * not to offer one). Rules and folders the CLI suggests to allow can go to any of the four
 * places. A suggested mode (Write's "allow all edits") is kept to this session alone: sent with
 * a settings file as its place, it would become that file's default mode. A suggestion that
 * denies, asks, replaces or removes is never offered.
 */
export function alwaysOffer(request: CanUseToolRequest): AlwaysOffer | null {
  // An allow of a call auto mode couldn't check covers that call alone.
  if (request.suppress_always_allow_rule || request.auto_mode_unchecked) return null;
  // A Codex chat's card names where "always" may be kept: the chat alone, or Codex's own rules.
  const named = Array.isArray(request.places) ? request.places.filter((place) => RULE_PLACES.includes(place)) : null;
  const ruleOffer = (offer: AlwaysOffer | null): AlwaysOffer | null => {
    if (!offer || !named) return offer;
    if (!named.length) return null;
    return { ...offer, places: named, initial: named.includes(offer.initial) ? offer.initial : named[0] };
  };
  return ruleOffer(alwaysOfferOf(request));
}

function alwaysOfferOf(request: CanUseToolRequest): AlwaysOffer | null {
  const all = Array.isArray(request.permission_suggestions) ? request.permission_suggestions : [];
  const rules: number[] = [];
  const modes: number[] = [];
  all.forEach((entry, at) => {
    if (!entry || typeof entry !== "object") return;
    if (entry.type === "addRules" && entry.behavior === "allow" && Array.isArray(entry.rules) && entry.rules.length) rules.push(at);
    else if (entry.type === "addDirectories" && Array.isArray(entry.directories) && entry.directories.length) rules.push(at);
    else if (entry.type === "setMode" && typeof entry.mode === "string" && entry.mode !== "bypassPermissions") modes.push(at);
  });

  if (rules.length) {
    const named = rules.map((at) => all[at]);
    const first = named[0].destination;
    return {
      suggestions: rules,
      places: RULE_PLACES,
      initial: RULE_PLACES.includes(first) ? first : "localSettings",
      rules: named.flatMap((entry) => (entry.type === "addRules" ? entry.rules.map((rule) => (rule.ruleContent ? `${rule.toolName}(${rule.ruleContent})` : rule.toolName)) : [])),
      directories: named.flatMap((entry) => (entry.type === "addDirectories" ? entry.directories : [])),
      mode: null,
    };
  }
  if (modes.length) {
    const entry = all[modes[0]];
    return { suggestions: [modes[0]], places: ["session"], initial: "session", rules: [], directories: [], mode: entry.type === "setMode" ? entry.mode : null };
  }
  return null;
}

/* ---------- what a card shows ---------- */

export type DiffRow = { kind: "ctx" | "add" | "del"; text: string };

/** A Codex chat's file change in its card (`ApplyPatch`): where, how, and its lines. */
export type PatchChange = { path: string; kind: "add" | "delete" | "update"; moved: string | null; rows: DiffRow[] };

/** The rows of a change as a card draws them: a new file's text every line added, a deleted
 * one's every line taken out, else the hunks' own lines, a gap between two hunks. Codex gives a
 * new or deleted file as its content (`format_file_change_diff`), whatever it begins with: YAML's
 * `---` is a line of it, not a diff's head. */
export function patchRows(kind: PatchChange["kind"], diff: string): DiffRow[] {
  const lines = (text: string) => text.replace(/\n$/, "").split("\n");
  if (kind === "add") return diff ? lines(diff).map((text) => ({ kind: "add", text })) : [];
  if (kind === "delete") return diff ? lines(diff).map((text) => ({ kind: "del", text })) : [];
  const rows: DiffRow[] = [];
  let hunks = 0;
  // Before the first hunk is the diff's head (`---`, `+++`); in a hunk such a line is the file's
  // (`++i;` added, `-- note` taken out).
  for (const line of lines(withoutMove(diff))) {
    if (line.startsWith("@@")) {
      if (hunks++ > 0) rows.push({ kind: "ctx", text: "⋯" });
    } else if (!hunks || line.startsWith("\\")) continue;
    else if (line.startsWith("+")) rows.push({ kind: "add", text: line.slice(1) });
    else if (line.startsWith("-")) rows.push({ kind: "del", text: line.slice(1) });
    else rows.push({ kind: "ctx", text: line.startsWith(" ") ? line.slice(1) : line });
  }
  return rows;
}

/** A moved file's diff without the line Codex puts after it (`\n\nMoved to: <path>`; the card
 * names the move itself): no line of a unified diff begins so. */
function withoutMove(diff: string): string {
  const at = diff.lastIndexOf("\n\nMoved to: ");
  return at >= 0 && !diff.slice(at + 2).includes("\n") ? diff.slice(0, at) : diff;
}

/** A Codex card's `changes`, each read leniently: a change without a path is left out. */
export function patchChanges(input: Record<string, unknown>): PatchChange[] {
  const list = Array.isArray(input.changes) ? input.changes : [];
  return list.flatMap((each): PatchChange[] => {
    if (!each || typeof each !== "object") return [];
    const change = each as Record<string, unknown>;
    const path = typeof change.path === "string" ? change.path : "";
    if (!path) return [];
    const said = change.kind && typeof change.kind === "object" ? (change.kind as Record<string, unknown>).type : change.kind;
    const kind = said === "add" || said === "delete" ? said : "update";
    const moved = change.kind && typeof change.kind === "object" && typeof (change.kind as Record<string, unknown>).move_path === "string" ? ((change.kind as Record<string, unknown>).move_path as string) : null;
    return [{ path, kind, moved, rows: patchRows(kind, typeof change.diff === "string" ? change.diff : "") }];
  });
}

/** Above this many line pairs the diff isn't worked out: the old lines go, the new ones come. */
const DIFF_CELLS = 250_000;

/** A text's lines; the empty one after a closing newline is no line of its own. */
function linesOf(text: string): string[] {
  if (!text) return [];
  const lines = text.split("\n");
  if (lines.length > 1 && lines[lines.length - 1] === "") lines.pop();
  return lines;
}

/**
 * The lines an edit changes, as a diff of `before` against `after` (an Edit's `old_string` and
 * `new_string`): the lines both share at the ends kept as context, the middle by its longest
 * common lines.
 */
export function lineDiff(before: string, after: string): DiffRow[] {
  const a = linesOf(before);
  const b = linesOf(after);
  let head = 0;
  while (head < a.length && head < b.length && a[head] === b[head]) head++;
  let tail = 0;
  while (tail < a.length - head && tail < b.length - head && a[a.length - 1 - tail] === b[b.length - 1 - tail]) tail++;
  const midA = a.slice(head, a.length - tail);
  const midB = b.slice(head, b.length - tail);
  const rows: DiffRow[] = a.slice(0, head).map((text) => ({ kind: "ctx", text }));
  if (midA.length * midB.length > DIFF_CELLS) {
    // One at a time: a change this large may hold more lines than a call takes arguments.
    for (const text of midA) rows.push({ kind: "del", text });
    for (const text of midB) rows.push({ kind: "add", text });
  } else {
    // Longest common subsequence, walked from the front.
    const n = midA.length;
    const m = midB.length;
    const table = Array.from({ length: n + 1 }, () => new Uint32Array(m + 1));
    for (let i = n - 1; i >= 0; i--) for (let j = m - 1; j >= 0; j--) table[i][j] = midA[i] === midB[j] ? table[i + 1][j + 1] + 1 : Math.max(table[i + 1][j], table[i][j + 1]);
    let i = 0;
    let j = 0;
    while (i < n || j < m) {
      if (i < n && j < m && midA[i] === midB[j]) {
        rows.push({ kind: "ctx", text: midA[i] });
        i++;
        j++;
      } else if (i < n && (j >= m || table[i + 1][j] >= table[i][j + 1])) rows.push({ kind: "del", text: midA[i++] });
      else rows.push({ kind: "add", text: midB[j++] });
    }
  }
  for (const text of a.slice(a.length - tail)) rows.push({ kind: "ctx", text });
  return rows;
}

/** What a command's request asks beside the command itself (a shim's: another folder, more access, a
 * place on the network), or null: its card shows it whole, and no short form of it may be allowed. */
export function commandExtras(request: CanUseToolRequest): Record<string, unknown> | null {
  if (request.tool_name !== "Bash" || !partOf(agentOf(request.agent)).shimChat) return null;
  const { command: _, description: __, ...rest } = request.input && typeof request.input === "object" ? request.input : {};
  return Object.keys(rest).length ? rest : null;
}

/** An MCP tool's name (`mcp__server__tool`) as its server and its tool, or null. */
export function mcpTool(name: string): { server: string; tool: string } | null {
  const match = /^mcp__(.+?)__(.+)$/.exec(name);
  return match ? { server: match[1], tool: match[2] } : null;
}

/** The MCP server and tool a card asks for. As the request names them when it does: a name of
 * either may hold the `__` that joins them, and `mcp__a__b__c` alone can't tell which. */
export function mcpOf(request: CanUseToolRequest): { server: string; tool: string } | null {
  const named = request.mcp_server;
  const parsed = mcpTool(request.tool_name);
  return named?.tool ? { server: named.name, tool: named.tool } : parsed && { server: named?.name ?? parsed.server, tool: parsed.tool };
}

/** An MCP call's arguments, a line each: as Codex words them, else as they are. A value that is no
 * text, or has line breaks of its own, is JSON, so that it can't pass for another argument. */
export function mcpArguments(request: CanUseToolRequest, max = 20_000): string {
  const input = request.input && typeof request.input === "object" ? request.input : {};
  const all = request.shown ?? Object.entries(input).map(([label, value]) => ({ label, value }));
  const line = (value: unknown): string => (typeof value === "string" && !/[\r\n\u2028\u2029]/.test(value) ? value : (JSON.stringify(value) ?? ""));
  const text = all.map(({ label, value }) => `${line(label)}: ${line(value)}`).join("\n");
  return text.length > max ? `${text.slice(0, max)}\n…` : text;
}

const PLACE_KEYS: Record<PermissionDestination, Key> = {
  localSettings: "chatInput.perm.place.localSettings",
  projectSettings: "chatInput.perm.place.projectSettings",
  userSettings: "chatInput.perm.place.userSettings",
  session: "chatInput.perm.place.session",
  cliArg: "chatInput.perm.place.session",
};

/** Where an agent keeps an "always" its chat sends as the user's settings, when the agent keeps it
 * itself: Codex, a command in its own rules, an MCP tool's approval in its settings. None: the
 * user's settings, as named. */
/** A place "always" may be kept in, in words. A Codex chat keeps it in the chat alone, or Codex
 * does: a command in its own rules, an MCP tool's approval in its settings. */
export function placeKey(request: CanUseToolRequest, place: PermissionDestination): Key {
  const own = partOf(agentOf(request.agent)).ownPlaces;
  if (!own || place !== "userSettings") return PLACE_KEYS[place];
  return mcpOf(request) ? own.mcp : own.rule;
}

/** A tool's input, to read folded: JSON, cut to a size the card can hold. */
export function inputText(input: unknown, max = 20_000): string {
  let text: string;
  try {
    text = JSON.stringify(input, null, 2) ?? "";
  } catch {
    text = String(input);
  }
  return text.length > max ? `${text.slice(0, max)}\n…` : text;
}

/** A field of a tool's input when it is a string, else "". */
export function field(input: Record<string, unknown> | undefined, key: string): string {
  const value = input?.[key];
  return typeof value === "string" ? value : "";
}

/** Of an Edit or a Write card: the field that holds the change (`new_string`, `content`), which the
 * card always shows whole, and the one the user may edit before allowing it: none where the agent
 * takes no change edited (an ACP chat's), its change shown all the same. */
export function changeFields(tool: string, takesEdits: boolean): { shown: "new_string" | "content" | null; editable: "new_string" | "content" | null } {
  const shown = tool === "Edit" ? "new_string" : tool === "Write" ? "content" : null;
  return { shown, editable: takesEdits ? shown : null };
}

/** A multiple choice's own words apart from the choices picked, for a shim, which gives each to its
 * agent in a field of its own: said beside the answer they are joined into, so that none of them is
 * taken for a choice. Claude's CLI gets the answer alone. */
export function ownWords(request: CanUseToolRequest, questions: { question: string; multi: boolean }[], words: (at: number) => string): { annotations?: Record<string, { notes: string }> } {
  if (!partOf(agentOf(request.agent)).shimChat) return {};
  const own = questions.flatMap((question, at) => (question.multi && words(at).trim() ? [[question.question, { notes: words(at).trim() }] as const] : []));
  return own.length ? { annotations: Object.fromEntries(own) } : {};
}

export type FormOption = { value: string; label: string };
/** What a form's field may be picked from: bare words (`enum`), titled choices (`oneOf`), or those
 * of a list several may be picked of (`items`). None: a field to type in. */
export function formOptions(spec: FormSpec | undefined): FormOption[] {
  const from = spec?.type === "array" ? spec.items : spec;
  if (Array.isArray(from?.enum)) return from.enum.map((value, at) => ({ value: String(value), label: String(spec?.enumNames?.[at] ?? value) }));
  const titled = from?.oneOf ?? spec?.items?.anyOf;
  if (!Array.isArray(titled)) return [];
  return titled.flatMap((each) => (each && each.const !== undefined ? [{ value: String(each.const), label: String(each.title ?? each.const) }] : []));
}
