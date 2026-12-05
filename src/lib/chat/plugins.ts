// A chat's Plugins dialog (window/chat/dialogs/PluginsDialog.vue) and the core's commands it calls
// (`src-tauri/src/core/plugins.rs`): Claude Code's own CLI, run as the chat's account in its
// project. Nothing here is kept beyond the dialog: what the marketplaces offer is the core's,
// dropped when the dialog closes (`pluginsForget`).
import { invoke } from "@tauri-apps/api/core";

/** Where a plugin is installed or switched. `managed` is the organisation's: listed, never changed. */
export type PluginScope = "user" | "project" | "local";
export const PLUGIN_SCOPES: PluginScope[] = ["user", "project", "local"];

export type InstalledPlugin = {
  id: string;
  name: string;
  marketplace: string;
  displayName: string | null;
  summary: string | null;
  version: string | null;
  scope: PluginScope | "managed" | string;
  enabled: boolean;
  /** One of Claude Code's own (`@builtin`): switched, never removed. */
  builtin: boolean;
  /** It has options to set. */
  options: boolean;
};

export type OfferedPlugin = {
  id: string;
  name: string;
  marketplace: string;
  description: string | null;
  version: string | null;
  installs: number | null;
};

export type OfferPage = { total: number; items: OfferedPlugin[] };

export type PluginPart = { kind: "skills" | "agents" | "commands" | "hooks" | "mcp" | "lsp"; count: number };
export type PluginDetails = { parts: PluginPart[]; alwaysOn: string | null };

/** A command a marketplace declares, waiting for the user's yes: its text and the hash it is
 * accepted by. */
export type ShownCommand = { command: string; sha: string };

export type PluginOutcome = {
  ok: boolean;
  /** The CLI's failure code (`not_found`, `git_missing`…). */
  code: string | null;
  detail: string | null;
  command: ShownCommand | null;
  /** An update: `up_to_date` or `updated`. */
  update: string | null;
};

export type PluginAct =
  | { kind: "install"; plugin: string; scope: PluginScope; accept?: string | null }
  | { kind: "enable"; plugin: string; scope: PluginScope }
  | { kind: "disable"; plugin: string; scope: PluginScope }
  | { kind: "update"; plugin: string; scope: PluginScope; accept?: string | null }
  | { kind: "uninstall"; plugin: string; scope: PluginScope };

export type PluginOption = {
  key: string;
  title: string | null;
  description: string | null;
  kind: "string" | "number" | "boolean" | string;
  choices: string[];
  required: boolean;
  /** Drawn masked, never shown; left empty, it keeps what it holds. */
  secret: boolean;
  multiple: boolean;
  value: string | null;
  set: boolean;
};

export type OptionsSaved = { ok: boolean; option: string | null; detail: string | null };

export type Marketplace = { name: string; source: string };
export type MarketAct = { kind: "add"; source: string } | { kind: "update"; name: string } | { kind: "remove"; name: string };

export const plugins = {
  installed: (id: number) => invoke<InstalledPlugin[]>("plugins_installed", { id }),
  find: (id: number, query: string, offset: number) => invoke<OfferPage>("plugins_find", { id, query, offset }),
  forget: () => invoke<void>("plugins_forget"),
  details: (id: number, plugin: string) => invoke<PluginDetails>("plugin_details", { id, plugin }),
  act: (id: number, act: PluginAct) => invoke<PluginOutcome>("plugin_act", { id, act }),
  options: (id: number, plugin: string) => invoke<PluginOption[]>("plugin_options", { id, plugin }),
  saveOptions: (id: number, plugin: string, values: Record<string, string>) => invoke<OptionsSaved>("plugin_save_options", { id, plugin, values }),
  marketplaces: (id: number) => invoke<Marketplace[]>("marketplaces", { id }),
  market: (id: number, act: MarketAct) => invoke<PluginOutcome>("marketplace_act", { id, act }),
};

/** How many installed it, short: 1.2k, 34k, 1.1M (999,500 and up round to 1M, never "1000k"). */
export function installCount(count: number): string {
  if (count >= 999_500) return `${(count / 1_000_000).toFixed(1).replace(/\.0$/, "")}M`;
  if (count >= 10_000) return `${Math.round(count / 1000)}k`;
  if (count >= 1000) return `${(count / 1000).toFixed(1).replace(/\.0$/, "")}k`;
  return String(count);
}
