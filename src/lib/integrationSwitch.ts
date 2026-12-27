// An integration's own switch, shared by Settings › Integrations' rows (IntegrationList) and the
// first run's dialog of one integration (window/setup/IntegrationDialog.vue): where it stands, and
// the core's command that turns it.

import { calendarSetOn, calendarSettings, calendarView } from "./calendar";
import { HOST_NAMES, hostsView } from "./checkpoint";
import { clickup, clickupOn, clickupView } from "./clickup";
import { t } from "./i18n";
import type { IntegrationId } from "./integrations";
import { gchatSettings, view as gchatView } from "./gchat/store";
import { mailSettings, mailView } from "./mail";
import { api, snapshot } from "./store";

/** An integration's switch: each goes to the core by its own command. */
export const turnIntegration: Record<string, (on: boolean) => Promise<unknown>> = {
  bitbucket: (on) => api.hostsOption("bitbucket", "on", on),
  github: (on) => api.hostsOption("github", "on", on),
  clickup: (on) => clickup.setOn(on),
  calendar: (on) => calendarSetOn(on),
  mail: async (on) => (mailView.value = await api.mailSetOn(on)),
  gchat: async (on) => (gchatView.value = await api.gchatSetOn(on)),
};

/** Where an integration's switch stands, as its row in Settings has it: none while there is nothing
 * to switch (no token kept for Bitbucket or ClickUp, `gh` missing or signed out, macOS not yet
 * asked for the calendars while it is off). Reads only what the window holds already. */
export function integrationSwitch(id: IntegrationId): boolean | null {
  const settings = snapshot.value?.settings.integrations;
  switch (id) {
    case "bitbucket":
      return hostsView.value?.bitbucket?.connected ? !!settings?.bitbucket?.on : null;
    case "github": {
      const gh = hostsView.value?.github;
      return gh?.found && gh.login ? !!settings?.github?.on : null;
    }
    case "clickup":
      return clickupView.value?.connected ? clickupOn(snapshot.value) : null;
    case "calendar": {
      const own = calendarSettings.value;
      return calendarView.value?.access === "allowed" || own.on ? own.on : null;
    }
    case "mail":
      return mailSettings.value.on;
    case "gchat":
      return gchatSettings.value.on;
  }
}

/** An integration's name, as its row says it. */
export function integrationName(id: IntegrationId): string {
  switch (id) {
    case "bitbucket":
    case "github":
      return HOST_NAMES[id];
    case "clickup":
      return t("clickup.name");
    case "calendar":
      return t("calendar.name");
    case "mail":
      return t("mail.nav");
    case "gchat":
      return t("gchat.nav");
  }
}
