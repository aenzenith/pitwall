// Settings › Integrations' list (window/settings/IntegrationList.vue): one row an integration, as
// the Agents tab has one an agent. Each integration's part is its own component; SettingsView makes
// the rows and shows the part of the one picked.

import type { Component } from "vue";

/** A row of the list: its mark (drawn colourless), its name, the line under it (`warn`: in the
 * warning's colour, in words), `faded` while it is off, and its switch (`on`; none while there is
 * nothing to switch, before a token is given). */
export type IntegrationRow = {
  id: string;
  name: string;
  mark: Component;
  line: string;
  warn?: boolean;
  faded?: boolean;
  on?: boolean | null;
};

/** An integration of the list, by its id: what Settings › Integrations shows the part of (a row of
 * the first run's step "Asistan ve entegrasyonlar" opens one's part alone, IntegrationDialog). The
 * calendar is macOS's alone. */
export type IntegrationId = "bitbucket" | "github" | "clickup" | "calendar" | "mail";

const INTEGRATIONS: readonly string[] = ["bitbucket", "github", "clickup", "calendar", "mail"] satisfies IntegrationId[];

export function isIntegration(value: unknown): value is IntegrationId {
  return typeof value === "string" && INTEGRATIONS.includes(value);
}
