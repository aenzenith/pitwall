<script setup lang="ts">
import { computed, ref, watch } from "vue";

import Rich from "../../components/Rich.vue";
import Spinner from "../../components/Spinner.vue";
import { FUEL_IN_BAR } from "../../lib/barWords";
import { t } from "../../lib/i18n";
import { isLinux, isMac } from "../../lib/platform";
import { api, snapshot } from "../../lib/store";
import type { AgentDetail, AgentInfo } from "../../lib/types";
import AgentHead from "./AgentHead.vue";
import RadioSection from "./RadioSection.vue";

/**
 * Antigravity's part of Settings › Agents. Not on this computer: where it was looked for, and that
 * it turns on by itself once it is (unless the user turned it off). Off by the user's word: what that
 * means, and the way to take out what Pitwall put into it (its plugin, the radio's entry), which
 * stays. On: the hook (Pitwall's plugin, which `agy` runs with no approval of its own), and the team
 * radio, and where its fuel shows, which Pitwall asks `agy` for (`agy usage`). It has no accounts.
 * Everything here goes to the core by its own command.
 */
const props = defineProps<{ info: AgentInfo; detail: AgentDetail | null }>();

const hook = computed(() => props.info.hook);
const radioOn = computed(() => !!snapshot.value?.settings.agents?.antigravity?.radio);
/** Turned off by the user: not found, it doesn't turn on by itself. */
const saidOff = computed(() => snapshot.value?.settings.agents?.antigravity?.on === false);
/** Off, the hook's state isn't read again: once "Remove hook" did its work there, it is gone. */
const hookTakenOut = ref(false);
watch(
  () => props.info.on,
  (on) => {
    if (on) hookTakenOut.value = false;
  },
);

const busy = ref<"hook" | "radio" | null>(null);
const error = ref("");

async function run(what: "hook" | "radio", act: () => Promise<unknown>): Promise<void> {
  if (busy.value) return;
  busy.value = what;
  error.value = "";
  try {
    await act();
  } catch (reason) {
    error.value = String(reason);
  } finally {
    busy.value = null;
  }
}

const installHook = () => run("hook", () => api.installAntigravityHook());
const removeHook = () => run("hook", () => api.uninstallAntigravityHook());
const removeOffHook = () =>
  run("hook", async () => {
    await api.uninstallAntigravityHook();
    hookTakenOut.value = true;
  });
const removeRadio = () => run("radio", () => api.agentRadioSet("antigravity", false));

/** Where its fuel shows: on until the user unticks it. */
const fuelInBar = computed(() => snapshot.value?.settings.agents?.antigravity?.fuelInBar !== false);
const fuelInPopover = computed(() => snapshot.value?.settings.agents?.antigravity?.fuelInPopover !== false);
const fuelInOverview = computed(() => snapshot.value?.settings.agents?.antigravity?.fuelInOverview !== false);

/** A box of its fuel ticked or not: at once, by its own command. */
function setFuel(where: { bar?: boolean; popover?: boolean; overview?: boolean }): void {
  error.value = "";
  api.agentSetFuel("antigravity", where).catch((reason) => (error.value = String(reason)));
}
</script>

<template>
  <div class="codex" @change.stop>
    <AgentHead agent="antigravity" :detail="detail" :faded="!info.found" :on="info.on && info.found" />

    <!-- Not on this computer. -->
    <template v-if="!info.found">
      <p class="text">{{ saidOff ? t("settings.agents.missingTextOff.antigravity") : t("settings.agents.missingText.antigravity") }}</p>
      <p class="text">
        <Rich :text="t('settings.agents.lookedIn.antigravity')">
          <template #folder><code>~/.gemini/antigravity-cli</code></template>
        </Rich>
      </p>
    </template>

    <!-- Off by the user's word: nothing of it is read; what Pitwall put into it stays. Its name and
         how it stands, what that means, and under them the ways to take that out. -->
    <template v-else-if="!info.on">
      <div class="hook stack">
        <span class="hook-title wraps">
          {{ t("settings.agents.offTitle.antigravity") }}
          <span class="badge">{{ t("settings.off") }}</span>
        </span>
        <small>{{ t("settings.agents.offText.antigravity") }}</small>
        <div v-if="!hookTakenOut || radioOn" class="buttons">
          <button v-if="!hookTakenOut" type="button" data-h="btn" class="control" :disabled="!!busy" :aria-busy="busy === 'hook'" @click="removeOffHook">
            <span :class="{ hidden: busy === 'hook' }">{{ t("settings.removeHook") }}</span>
            <Spinner v-if="busy === 'hook'" class="over" :size="12" />
          </button>
          <button v-if="radioOn" type="button" data-h="btn" class="control" :disabled="!!busy" :aria-busy="busy === 'radio'" @click="removeRadio">
            <span :class="{ hidden: busy === 'radio' }">{{ t("settings.agents.removeRadio") }}</span>
            <Spinner v-if="busy === 'radio'" class="over" :size="12" />
          </button>
        </div>
      </div>
      <p v-if="error" class="error" role="alert">{{ error }}</p>
    </template>

    <template v-else>
      <!-- Its fuel, as Codex's part has it (the same rows); no interval of its own: it is asked at
           Claude's, and where Claude's has it, a title and what to know, with nothing to set. -->
      <label data-h="row" class="check">
        <input type="checkbox" role="switch" data-h="switch" :checked="fuelInBar" @change="setFuel({ bar: ($event.target as HTMLInputElement).checked })" />
        <span>{{ t(FUEL_IN_BAR) }}</span>
      </label>
      <label v-if="!isLinux" data-h="row" class="check">
        <input type="checkbox" role="switch" data-h="switch" :checked="fuelInPopover" @change="setFuel({ popover: ($event.target as HTMLInputElement).checked })" />
        <span>{{ t(isMac ? "settings.fuelInPopover" : "settings.fuelInPopover.tray") }}</span>
      </label>
      <label data-h="row" class="check">
        <input type="checkbox" role="switch" data-h="switch" :checked="fuelInOverview" @change="setFuel({ overview: ($event.target as HTMLInputElement).checked })" />
        <span>{{ t("settings.fuelInOverview") }}</span>
      </label>
      <div class="hook">
        <div class="hook-text">
          <span>{{ t("settings.agents.fuelTitle") }}</span>
          <small><Rich :text="t('settings.agents.fuelText.antigravity')"><template #agy><code>agy usage</code></template></Rich></small>
        </div>
      </div>

      <!-- The hook under its part's name: Pitwall installs its plugin, which agy runs at once. Its
           name and how it stands, what to know of it, and under them the one thing to do. -->
      <div class="section-label part-label">{{ t("setup.agents.hook") }}</div>
      <div class="hook stack">
        <span class="hook-title wraps">
          {{ t("settings.hookTitle.antigravity") }}
          <span v-if="hook === 'missing'" class="badge">{{ t("settings.agents.hook.missing") }}</span>
          <span v-else class="badge on">{{ t("settings.on") }}</span>
        </span>
        <template v-if="hook === 'missing'">
          <small>{{ t("settings.agents.hook.missingText.antigravity") }}</small>
          <small><Rich :text="t('settings.agents.hook.where.antigravity')"><template #folder><code>~/.gemini/config/plugins/pitwall</code></template></Rich></small>
        </template>
        <template v-else>
          <small>{{ t("settings.agents.hook.workingText.antigravity") }}</small>
          <small v-if="info.hookOutdated">{{ t("settings.agents.hook.outdated.antigravity") }}</small>
        </template>
        <div class="buttons">
          <button v-if="hook === 'missing'" type="button" data-h="btn" data-primary class="control primary" :disabled="!!busy" :aria-busy="busy === 'hook'" @click="installHook">
            <span :class="{ hidden: busy === 'hook' }">{{ t("settings.agents.hook.install") }}</span>
            <Spinner v-if="busy === 'hook'" class="over" :size="12" />
          </button>
          <button v-else-if="info.hookOutdated" type="button" data-h="btn" class="control" :disabled="!!busy" :aria-busy="busy === 'hook'" @click="installHook">
            <span :class="{ hidden: busy === 'hook' }">{{ t("settings.updateHook") }}</span>
            <Spinner v-if="busy === 'hook'" class="over" :size="12" />
          </button>
          <button v-else type="button" data-h="btn" class="control" :disabled="!!busy" :aria-busy="busy === 'hook'" @click="removeHook">
            <span :class="{ hidden: busy === 'hook' }">{{ t("settings.removeHook") }}</span>
            <Spinner v-if="busy === 'hook'" class="over" :size="12" />
          </button>
        </div>
      </div>
      <p v-if="error" class="error" role="alert">{{ error }}</p>

      <template v-if="info.caps.radio">
        <div class="section-label part-label">{{ t("radio.title") }}</div>
        <p class="text shared">{{ t("radio.shared.antigravity") }}</p>
        <RadioSection agent="antigravity" stacked />
      </template>
    </template>
  </div>
</template>

<style scoped src="./settings.css"></style>
<style scoped>
/* A line that turns its switch from end to end: the kit lights it under the pointer, a little wider
   than its words (SettingsView's `.check`). */
.check {
  display: flex;
  flex-direction: row-reverse;
  justify-content: space-between;
  align-items: center;
  gap: 18px;
  min-height: 46px;
  margin: 0 -12px;
  padding: 8px 12px;
  font-size: 13px;
  line-height: 1.35;
  color: var(--ink);
}

/* Its rows one under the other, as Claude's part's are (SettingsView: the pane's room). */
.codex {
  display: flex;
  flex-direction: column;
  font-size: 13px;
}

.codex > * {
  flex-shrink: 0;
}

.text {
  margin: 4px 0 6px;
  font-size: 12.5px;
  line-height: 1.55;
  color: var(--soft);
}

/* A line that turns its switch from end to end: the kit lights it under the pointer, a little wider
   than its words (SettingsView's `.check`). */
.check {
  display: flex;
  flex-direction: row-reverse;
  justify-content: space-between;
  align-items: center;
  gap: 18px;
  min-height: 46px;
  margin: 0 -12px;
  padding: 8px 12px;
  font-size: 13px;
  line-height: 1.35;
  color: var(--ink);
}

/* A part's name in the pane, a little closer to what came before than a tab's. */
.part-label {
  margin: 18px 0 4px;
}

/* The hook under its name: what it is and how it stands, what to know, then the one thing to do
   (SettingsView's `.hook.stack`). */
.hook.stack {
  flex-direction: column;
  align-items: stretch;
  gap: 4px;
  padding: 12px 0 6px;
}

.hook.stack > .hook-title {
  margin-bottom: 2px;
  font-size: 13px;
  color: var(--ink);
}

.hook.stack > small {
  font-size: 11.5px;
  line-height: 1.5;
  color: var(--muted);
}

.hook.stack > small.event {
  font-family: var(--mono, var(--font-mono));
  color: var(--faint);
}

.hook.stack > .buttons {
  margin-top: 12px;
  flex-wrap: wrap;
  align-items: center;
}

.grow {
  flex: 1;
}

/* Waiting for the user's approval in Codex: the warning's colour. */
.badge.waits {
  color: var(--warn-text);
}

.steps {
  display: flex;
  flex-direction: column;
  gap: 2px;
  margin: 8px 0 6px;
  padding: 0;
  list-style: none;
}

.steps li {
  position: relative;
  display: flex;
  align-items: center;
  min-height: 28px;
  padding-left: 30px;
  font-size: 12.5px;
  color: var(--muted);
}

.steps li.now {
  color: var(--strong);
}

.steps li.done {
  color: var(--soft);
}

/* The step's light, and on it its number or its tick. */
.step-dot {
  position: absolute;
  left: 1px;
  top: 50%;
  width: 18px;
  height: 18px;
  margin-top: -9px;
}

.step-mark {
  position: absolute;
  left: 1px;
  top: 50%;
  width: 18px;
  height: 14px;
  margin-top: -7px;
  display: flex;
  align-items: center;
  justify-content: center;
  font-family: var(--mono, var(--font-mono));
  font-size: 10px;
  font-weight: 600;
  /* Dark on the light in both themes: a pale one was lost in its glow. */
  color: var(--bg-app);
  pointer-events: none;
}

:root[data-theme="light"] .step-mark {
  color: var(--strong);
}

.command {
  color: var(--warn-text);
}

.hook.stack > small.not-yet {
  color: var(--warn-text);
}

code {
  font-family: var(--mono, var(--font-mono));
  font-size: 11px;
}
</style>
