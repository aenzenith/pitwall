<script setup lang="ts">
// Settings › General: the shortcut that brings Pitwall up on the first thing that waits on you
// (the Overview's call, walk.ts). Saved by its own commands, never with the form.
import { computed, ref } from "vue";

import { desk, deskGivesKeys, shortcutShown, useDesk } from "../../lib/desk";
import { shortcutLabel } from "../../lib/format";
import { t } from "../../lib/i18n";
import { useKeyRecorder } from "../../lib/keyRecorder";
import { keys, shortcutModifiers } from "../../lib/platform";
import { api, snapshot } from "../../lib/store";

const on = computed(() => snapshot.value?.settings.waitingShortcut ?? false);
const combo = computed(() => snapshot.value?.settings.waitingShortcutKeys ?? "");

useDesk();
const root = ref<HTMLElement | null>(null);
const { recording, held, error, toggle } = useKeyRecorder(root, api.waitingShortcut);

/** Off again where the core refuses it: another app holds the keys, or one of Pitwall's own. */
async function flip(event: Event): Promise<void> {
  const box = event.target as HTMLInputElement;
  error.value = "";
  try {
    await api.waitingShortcutOn(box.checked);
  } catch (reason) {
    box.checked = on.value;
    error.value = String(reason);
  }
}
</script>

<template>
  <div ref="root" class="lines">
    <label data-h="row" class="check">
      <input type="checkbox" role="switch" data-h="switch" :checked="on" @change="flip" />
      <span>{{ t("settings.waitingShortcutToggle") }}</span>
    </label>
    <div class="shortcut">
      <span class="shortcut-label">{{ t("settings.shortcut") }}</span>
      <!-- Under Wayland the desktop gives the keys: only shown here. -->
      <kbd v-if="deskGivesKeys()" data-h="field" class="recorder">{{ shortcutShown("open-waiting", combo) || t("settings.shortcutNoKeys") }}</kbd>
      <button v-else type="button" data-h="field" :class="['recorder', { live: recording }]" :aria-label="t(recording ? 'settings.shortcutRecording' : 'settings.shortcutChange')" @click="toggle">
        <template v-if="recording">{{ held || t("settings.shortcutPress") }}</template>
        <template v-else>{{ shortcutLabel(combo) }}</template>
      </button>
      <small v-if="recording">{{ t("settings.shortcutHint", { ...shortcutModifiers(), esc: keys("Escape") }) }}</small>
      <small v-else-if="desk?.shortcuts">{{ t(desk.shortcuts.asking ? "settings.shortcutAsking" : desk.shortcuts.portal ? "settings.shortcutSystem" : "settings.shortcutXwayland") }}</small>
    </div>
    <p v-if="error" class="error">{{ error }}</p>
  </div>
</template>

<style scoped src="./settings.css"></style>
<style scoped>
/* As the form's own lines over it (SettingsView). */
.lines {
  display: flex;
  flex-direction: column;
  gap: inherit;
}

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

.shortcut {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  column-gap: 18px;
  row-gap: 3px;
  min-height: 46px;
  padding: 8px 0;
  font-size: 13px;
}

.shortcut-label {
  flex: 1;
  min-width: 0;
}

.shortcut small {
  flex-basis: 100%;
  font-size: 11.5px;
  color: var(--muted);
}
</style>
