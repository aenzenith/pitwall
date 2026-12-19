<script setup lang="ts">
import { t } from "../../lib/i18n";
import type { PhoneLevel, PhoneTerminal } from "../../lib/types";
// `voice`: a paired phone's own switch for typing by voice (Yanıtlar and up), shown on its card.
// An absent `voice` stays undefined (Vue would read a boolean prop left out as `false`), so the
// pairing dialog, which gives none, shows no voice row.
const props = withDefaults(defineProps<{ level: PhoneLevel; terminal: PhoneTerminal; voice?: boolean; disabled?: boolean }>(), { voice: undefined, disabled: false });
const emit = defineEmits<{ change: [patch: { level?: PhoneLevel; terminal?: PhoneTerminal; voice?: boolean }] }>();
const levels: PhoneLevel[] = ["watch", "answer", "manage"];
const terminals: PhoneTerminal[] = ["off", "watch", "write"];
function pickLevel(next: PhoneLevel): void {
  emit("change", { level: next, terminal: next !== "manage" && props.terminal === "write" ? "watch" : props.terminal });
}
</script>
<template>
  <div class="row">
    <span id="ph-level" class="name"><span>{{ t("phoneDoor.level") }}</span></span>
    <span data-h="seg" class="seg" role="group" aria-labelledby="ph-level">
      <button v-for="item in levels" :key="item" type="button" :aria-pressed="props.level === item" :disabled="disabled" @click="pickLevel(item)">{{ t(`phoneDoor.level.${item}`) }}</button>
    </span>
  </div>
  <div class="row">
    <span id="ph-terminal" class="name"><span>{{ t("phoneDoor.terminal") }}</span></span>
    <span data-h="seg" class="seg" role="group" aria-labelledby="ph-terminal">
      <button v-for="item in terminals" :key="item" type="button" :aria-pressed="terminal === item" :disabled="disabled || (item === 'write' && props.level !== 'manage')" @click="emit('change', { terminal: item })">{{ t(`phoneDoor.terminal.${item}`) }}</button>
    </span>
  </div>
  <label v-if="props.voice !== undefined" class="row">
    <span class="name">
      <span>{{ t("phoneDoor.voice") }}</span>
      <small>{{ t("phoneDoor.voiceHint") }}</small>
    </span>
    <input type="checkbox" role="switch" data-h="switch" :checked="props.voice && props.level !== 'watch'" :disabled="disabled || props.level === 'watch'" @change="emit('change', { voice: ($event.target as HTMLInputElement).checked })" />
  </label>
</template>
<style scoped src="./settings.css"></style>
<style scoped>
.row { min-height: 40px; padding: 4px 0; }
.name { display: flex; flex-direction: column; gap: 3px; }
.name small { font-size: 12px; line-height: 1.45; color: var(--muted); }
</style>
