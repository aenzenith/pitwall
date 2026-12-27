<script setup lang="ts">
import { computed, ref } from "vue";

import AgentMark from "../../components/AgentMark.vue";
import Icon from "../../components/Icon.vue";
import { agentName, agentsFor } from "../../lib/agents";
import { assistantSettings, useAssistantForm } from "../../lib/assistant";
import { HOST_NAMES } from "../../lib/checkpoint";
import { clickupOn } from "../../lib/clickup";
import { t } from "../../lib/i18n";
import type { IntegrationId } from "../../lib/integrations";
import { gchatSettings } from "../../lib/gchat/store";
import { mailOn, mailSummary, needsUser } from "../../lib/mail";
import { isMac, keys, TERMINAL_MOD } from "../../lib/platform";
import { snapshot } from "../../lib/store";
import type { Agent } from "../../lib/types";
import { agentOf } from "../../lib/types";
import DeltaMark from "../assistant/DeltaMark.vue";
import CalendarMark from "../settings/CalendarMark.vue";
import ClickUpMark from "../settings/ClickUpMark.vue";
import HostMark from "../settings/HostMark.vue";

/**
 * The sixth step: Delta at the left, as Settings › Asistan's head draws it (its face, its name,
 * where it stands and its switch), what it is, and the agent it runs as; the integrations at the
 * right, as Settings › Integrations lists them. The switch takes Settings' own road
 * (`useAssistantForm`, `assistant_set`); nothing else here is set up. An integration's row says
 * how it stands only from what the window holds already (its switch in the settings, what the
 * snapshot says of a token or of Posta's accounts), so the step reads nothing of any of them, and
 * a click opens that integration's part over the step (`openIntegration`, SetupView's
 * IntegrationDialog) as Settings › Integrations shows it, its switch at the top right.
 * `toAgents`: with no agent on, back to the agents' step.
 */
const emit = defineEmits<{ openIntegration: [id: IntegrationId]; toAgents: [] }>();

/* ---------- Delta ---------- */

const saved = assistantSettings;
const { error, put, putSwitch } = useAssistantForm();

/** The agents on that Delta can run as (a chat of Pitwall's). */
const able = computed(() => agentsFor("assistant"));
/** No agent Delta could run as: both off, or not on this computer. */
const noAgent = computed(() => able.value.length === 0);
const on = computed(() => saved.value.on && !noAgent.value);

/** The agent picked while Delta is off, sent with the switch. */
const picked = ref<Agent>(agentOf(saved.value.agent));
/** The agent Delta runs as, or would: the one saved while it is on, else the one picked; one that
 * is off gives way to the first that is on. */
const agent = computed<Agent>(() => {
  const want = saved.value.on ? agentOf(saved.value.agent) : picked.value;
  return able.value.includes(want) ? want : (able.value[0] ?? want);
});

/** While it is on, a pick goes to the core as Settings' does, with that agent's main account. */
function pick(each: Agent): void {
  if (!saved.value.on) picked.value = each;
  else if (each !== saved.value.agent) void put({ agent: each, account: null });
}

/** Turned on with another agent than the one saved: that one, with its main account. */
function setOn(event: Event): void {
  void putSwitch(
    event,
    (turned) => (turned && agent.value !== saved.value.agent ? { on: true, agent: agent.value, account: null } : { on: turned }),
    () => on.value,
  );
}

const callKeys = keys(`${TERMINAL_MOD}+J`);

const heroLine = computed(() => {
  if (noAgent.value) return t("setup.assistant.noAgent");
  return on.value ? t("assistant.settings.heroOn", { keys: callKeys }) : t("assistant.settings.heroOff");
});

/* ---------- the integrations, from what the window holds ---------- */

type Row = { id: IntegrationId; name: string; line: string | null; warn: boolean };

const rows = computed<Row[]>(() => {
  const snap = snapshot.value;
  const own = snap?.settings.integrations;
  const hosts = snap?.hosts;

  // Bitbucket: on until turned off; the snapshot says it is there to be read once a token is kept.
  let bitbucket: string | null = null;
  if (own?.bitbucket?.on === false) bitbucket = t("hosts.state.off");
  else if (hosts) bitbucket = hosts.bitbucket ? t("settings.on") : t("hosts.state.none");

  // GitHub: off until turned on; what gh says of it is asked only in Settings.
  const github = own?.github?.on ? t("settings.on") : t("hosts.state.off");

  // ClickUp: whether a token is kept and ClickUp turned it down, as the snapshot says.
  const cu = snap?.clickup;
  let clickup: string | null = null;
  if (cu && !cu.connected) clickup = t("clickup.state.none");
  else if (cu && !clickupOn(snap)) clickup = t("clickup.state.off");
  else if (cu?.refused) clickup = t("clickup.state.refused");
  else if (cu) clickup = t("settings.on");

  // The calendar: its switch alone; what macOS lets it read is asked only in Settings.
  const calendar = own?.calendar?.on ? t("settings.on") : t("calendar.state.off");

  // Posta: its switch, and its accounts as the snapshot counts them while it is on.
  const accounts = mailSummary.value?.accounts ?? null;
  const missing = (accounts ?? []).filter((account) => needsUser(account.state));
  let mail: string | null = t("mail.settings.off");
  if (mailOn.value && missing.length) mail = missing.every((account) => account.state === "noMailbox") ? t("mail.state.noMailbox") : t("mail.settings.lost");
  else if (mailOn.value) mail = accounts === null ? t("settings.on") : accounts.length ? t("mail.subtitle.accounts", { count: accounts.length }) : t("mail.settings.noAccounts");

  return [
    { id: "bitbucket", name: HOST_NAMES.bitbucket, line: bitbucket, warn: false },
    { id: "github", name: HOST_NAMES.github, line: github, warn: false },
    { id: "clickup", name: t("clickup.name"), line: clickup, warn: !!cu?.connected && clickupOn(snap) && cu.refused },
    ...(isMac ? [{ id: "calendar" as const, name: t("calendar.name"), line: calendar, warn: false }] : []),
    { id: "mail", name: t("mail.nav"), line: mail, warn: mailOn.value && missing.length > 0 },
    { id: "gchat", name: t("gchat.nav"), line: !gchatSettings.value.on ? t("gchat.settings.off") : (gchatSettings.value.account?.address ?? t("gchat.notConnected")), warn: false },
  ];
});

/** The row the keyboard is on: the list's one Tab stop (the first until the arrows move it). */
const focused = ref<IntegrationId | null>(null);
const tabStop = computed(() => (rows.value.some((row) => row.id === focused.value) ? focused.value : (rows.value[0]?.id ?? null)));

/** ↑/↓, Home and End move between rows; ↵ and Space open one. ←/→ stay the steps'. */
function onListKey(event: KeyboardEvent): void {
  if (event.metaKey || event.ctrlKey || event.altKey) return;
  const row = (event.target as HTMLElement).closest<HTMLElement>("[data-id]");
  const at = rows.value.findIndex((each) => each.id === row?.dataset.id);
  if (!row || at < 0) return;
  let next: number | null = null;
  if (event.key === "ArrowDown") next = Math.min(rows.value.length - 1, at + 1);
  else if (event.key === "ArrowUp") next = Math.max(0, at - 1);
  else if (event.key === "Home") next = 0;
  else if (event.key === "End") next = rows.value.length - 1;
  else if (event.key === "Enter" || event.key === " ") {
    event.preventDefault();
    emit("openIntegration", rows.value[at].id);
    return;
  } else return;
  event.preventDefault();
  focused.value = rows.value[next].id;
  row.parentElement?.querySelectorAll<HTMLElement>(":scope > [data-id]")[next]?.focus();
}
</script>

<template>
  <section class="pane">
    <div class="block duo">
      <!-- Delta, as Settings › Asistan's head: its face, its name over where it stands, its switch. -->
      <div class="col">
        <div class="hero">
          <span class="face"><DeltaMark :agent="agent" :size="40" /></span>
          <span class="hero-text">
            <span class="hero-name">{{ t("assistant.name") }}</span>
            <small role="status">{{ heroLine }}</small>
          </span>
          <input type="checkbox" role="switch" data-h="switch" :checked="on" :disabled="noAgent" :aria-label="t('assistant.settings.switch')" @change="setOn" />
        </div>
        <p class="text lead">{{ t("assistant.settings.lead") }}</p>
        <p v-if="error" class="error" role="alert">{{ error }}</p>
        <!-- The agent it runs as, while there is a choice; with none on, the way to the agents' step. -->
        <div v-if="noAgent || able.length > 1" class="runs">
          <span id="setup-delta-agent" class="runs-name">{{ t("assistant.settings.agent") }}</span>
          <button v-if="noAgent" type="button" data-h="btn" class="control" @click="emit('toAgents')">{{ t("setup.step.agents") }}</button>
          <span v-else data-h="seg" class="runs-seg" role="group" aria-labelledby="setup-delta-agent">
            <button v-for="each in able" :key="each" type="button" :aria-pressed="agent === each" @click="pick(each)">
              <AgentMark :agent="each" :size="12" />{{ agentName(each) }}
            </button>
          </span>
        </div>
        <p class="note">{{ t("setup.assistant.note") }}</p>
      </div>

      <span data-h="rule" class="split" aria-hidden="true"></span>

      <!-- The integrations, as Settings › Integrations lists them; each opens Settings there. -->
      <div class="col">
        <div id="setup-integrations" class="part-label">{{ t("settings.integrations") }}<span data-h="rule" data-fade="right" class="part-rule"></span></div>
        <div data-h="list" class="ilist" role="group" aria-labelledby="setup-integrations" @keydown="onListKey">
          <div
            v-for="row in rows"
            :key="row.id"
            data-h="row"
            role="button"
            class="irow"
            :data-id="row.id"
            :tabindex="row.id === tabStop ? 0 : -1"
            @focus="focused = row.id"
            @click="emit('openIntegration', row.id)"
          >
            <span class="imark">
              <HostMark v-if="row.id === 'bitbucket' || row.id === 'github'" :host="row.id" :size="18" />
              <ClickUpMark v-else-if="row.id === 'clickup'" :size="18" />
              <CalendarMark v-else-if="row.id === 'calendar'" :size="18" />
              <Icon v-else :name="row.id === 'gchat' ? 'chat' : 'mail'" :size="18" />
            </span>
            <span class="itext">
              <span class="iname">{{ row.name }}</span>
              <span v-if="row.line" :class="['istate', { warn: row.warn }]">{{ row.line }}</span>
            </span>
            <Icon name="chevron" :size="13" class="igo" />
          </div>
        </div>
        <p class="note">{{ t("setup.integrations.note") }}</p>
      </div>
    </div>
  </section>
</template>

<style scoped src="./setup.css"></style>

<style scoped>
/* Delta at the left, the integrations at the right, a rule between them. */
.duo {
  flex-direction: row;
  gap: 24px;
  padding: 16px 0;
}

.col {
  flex: 1 1 0;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 12px;
}

/* The rule between the two, as tall as they are (the kit's rule is a pixel high by itself). */
.split {
  flex: 0 0 1px;
  align-self: stretch;
  height: auto;
}

.hero {
  display: flex;
  align-items: center;
  gap: 14px;
}

.face {
  width: 44px;
  height: 44px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  flex-shrink: 0;
}

.hero-text {
  flex: 1 1 auto;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.hero-name {
  font-size: 16px;
  font-weight: 600;
  color: var(--strong);
}

.hero-text small {
  font-size: 12px;
  line-height: 1.45;
  color: var(--muted);
  /* The no-agent line takes two lines in some languages: no lone word on the second. */
  text-wrap: pretty;
}

.lead {
  font-size: 12.5px;
  line-height: 1.5;
}

/* The agent it runs as, between two hairlines. */
.runs {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 10px 0;
  border-top: 1px solid var(--line);
  border-bottom: 1px solid var(--line);
}

.runs-name {
  flex: 1 1 auto;
  min-width: 0;
}

.runs-seg {
  flex-shrink: 0;
}

.runs-seg button {
  display: inline-flex;
  align-items: center;
  gap: 6px;
}

.part-rule {
  flex: 1;
  min-width: 24px;
}

/* As Settings › Integrations' list: a mark, the name over how it stands, the way in. Its rows
   reach 10 px out before the marks, so that their light frames them, and end at the block's edge
   with the chevron: a row past that edge would scroll the block sideways as it takes the keyboard
   (setup.css's `.block`). */
.ilist {
  display: flex;
  flex-direction: column;
  gap: 2px;
  margin-left: -10px;
}

.irow {
  height: 44px;
  display: flex;
  align-items: center;
  gap: 11px;
  padding-left: 10px;
}

/* The keyboard's row: the ring inside, so the column's edge never cuts it. */
.irow:focus-visible {
  outline-offset: -2px;
}

.imark {
  width: 22px;
  flex-shrink: 0;
  display: inline-flex;
  justify-content: center;
  color: var(--soft);
}

.itext {
  flex: 1 1 auto;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 1px;
}

.iname {
  font-size: 13px;
  font-weight: 500;
  color: var(--ink);
}

.istate {
  font-family: var(--mono, var(--font-mono));
  font-size: 11px;
  color: var(--faint);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

/* A token turned down, an account to sign in again: the warning's colour, in words. */
.istate.warn {
  font-family: var(--font);
  color: var(--warn-text);
}

.igo {
  flex-shrink: 0;
  color: var(--faint);
}

/* A narrow window: the two one under the other, the rule between them across. */
@container setup-step (max-width: 560px) {
  .duo {
    flex-direction: column;
  }

  .split {
    flex: 0 0 auto;
    height: 1px;
  }
}
</style>
