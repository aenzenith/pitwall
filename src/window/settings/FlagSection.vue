<script setup lang="ts">
import { computed } from "vue";

import { t, type Key } from "../../lib/i18n";
import { api, snapshot } from "../../lib/store";
import type { SessionsAtQuit } from "../../lib/types";

/**
 * Settings › General › Quitting: whether a quit from Pitwall's own menus shows what is still open
 * first (window/FlagDialog), and what a quit does to the terminal tabs. The switch is
 * its own: it goes to the core by its own command, never with the form (`@change.stop` around it),
 * and the dialog's box writes the same setting. The sessions' choice is the form's
 * (`sessionsAtQuit`): `sessions` is as the form holds it, and a pick goes back to be saved there.
 */
const props = defineProps<{ sessions: SessionsAtQuit }>();
const emit = defineEmits<{ sessions: [choice: SessionsAtQuit] }>();

/** The terminal tabs at a quit: they end with Pitwall, as before, or run on. */
const SESSIONS: Array<{ id: SessionsAtQuit; label: Key }> = [
  { id: "end", label: "flag.settings.sessionsEnd" },
  { id: "keep", label: "flag.settings.sessionsKeep" },
];

/** Where a tab can't outlive Pitwall (core/hold.rs tries it on Windows) there is nothing to choose. */
const apart = computed(() => snapshot.value?.sessionsApart !== false);

const atQuit = computed(() => snapshot.value?.settings.flag?.atQuit ?? true);

/** A core that refuses it leaves the switch as the setting is. */
function set(event: Event): void {
  const box = event.target as HTMLInputElement;
  void api.flagSet(box.checked).catch(() => (box.checked = atQuit.value));
}

function pick(choice: SessionsAtQuit): void {
  if (props.sessions !== choice) emit("sessions", choice);
}
</script>

<template>
  <div class="section part flag">
    <div id="flag-quit" class="section-label">{{ t("flag.settings.section") }}</div>
    <div class="rows" role="group" aria-labelledby="flag-quit">
      <!-- The whole row is the switch's. -->
      <label data-h="row" class="row">
        <span class="name">{{ t("flag.settings.atQuit") }}</span>
        <input type="checkbox" role="switch" data-h="switch" :checked="atQuit" @change="set" />
      </label>
      <div v-if="apart" class="row boxed">
        <span class="name">
          <span id="flag-sessions">{{ t("flag.settings.sessions") }}</span>
          <small>{{ t("flag.settings.sessionsHint") }}</small>
        </span>
        <span data-h="seg" class="seg" role="group" aria-labelledby="flag-sessions">
          <button v-for="choice in SESSIONS" :key="choice.id" type="button" :aria-pressed="sessions === choice.id" @click="pick(choice.id)">{{ t(choice.label) }}</button>
        </span>
      </div>
    </div>
  </div>
</template>

<style scoped src="./settings.css"></style>
<style scoped>
.flag {
  font-size: 13px;
}

/* With more parts after it in the tab: as far from the next as the tab's own are from each other. */
.flag:not(:last-child) {
  margin-bottom: 16px;
}

/* A name and, under it, what to know of it. */
.name {
  display: flex;
  flex-direction: column;
  gap: 3px;
}

.name small {
  font-size: 12px;
  line-height: 1.45;
  color: var(--muted);
}

/* A line that ends in a boxed control is as tall as the lines that end in a switch. */
.row.boxed {
  padding-top: 6px;
  padding-bottom: 6px;
}
</style>
