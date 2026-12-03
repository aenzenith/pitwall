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
