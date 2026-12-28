<script setup lang="ts">
import { computed, ref, watch } from "vue";

import { percentText } from "../../lib/fuel";
import { language, t } from "../../lib/i18n";
import { api, snapshot } from "../../lib/store";

/** Settings › Notifications' fuel alert, on the page: shows it and turns it on or off. */

/** What was just picked, shown until the snapshot says the same. */
const pending = ref<boolean | null>(null);
const stored = computed(() => snapshot.value?.settings.fuelAlert ?? true);
const on = computed(() => pending.value ?? stored.value);

watch(stored, (value) => {
  if (value === pending.value) pending.value = null;
});

async function toggle(): Promise<void> {
  const next = !on.value;
  pending.value = next;
  try {
    await api.notifyEvent("fuel", next);
  } catch {
    pending.value = null;
  }
}
</script>

<template>
  <!-- What it does, and the kit's switch: the words turn it too. -->
  <label :class="['alert', { on, off: !snapshot }]" :title="t('settings.fuelAlert')">
    <span class="label">{{ t("fuel.alertChip", { value: percentText(90, language) }) }}</span>
    <input type="checkbox" role="switch" data-h="switch" :checked="on" :disabled="!snapshot" @change="toggle" />
  </label>
</template>

<style scoped>
/* No box of its own: it sits in the footer's line like the facts beside it. */
.alert {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  flex-shrink: 0;
  height: 30px;
  padding: 0 10px 0 12px;
  font-size: 12px;
  color: var(--text-muted);
  white-space: nowrap;
  transition: color 0.15s ease;
}

.alert.on,
.alert:hover {
  color: var(--text);
}

.alert.off {
  opacity: 0.5;
}

@media (prefers-reduced-motion: reduce) {
  .alert {
    transition: none;
  }
}
</style>
