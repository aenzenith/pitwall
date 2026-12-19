<script setup lang="ts">
import { computed, onBeforeUnmount, ref } from "vue";
import { encode } from "uqr";
import { t } from "../../lib/i18n";
import { api } from "../../lib/store";
import type { PhoneLevel, PhoneStatus, PhoneTerminal } from "../../lib/types";
import PhoneRights from "./PhoneRights.vue";
import PhoneSheet from "./PhoneSheet.vue";
const props = defineProps<{ status: PhoneStatus | null; now: number }>();
const emit = defineEmits<{ close: []; refresh: []; status: [value: PhoneStatus] }>();
const level = ref<PhoneLevel>("watch");
const terminal = ref<PhoneTerminal>("off");
const started = ref(false);
const busy = ref(false);
const error = ref("");
let alive = true;
const pairing = computed(() => started.value ? props.status?.pairing : null);
const stage = computed(() => pairing.value?.stage ?? "failed");
const seconds = computed(() => Math.max(0, Math.ceil(((pairing.value?.until ?? 0) - props.now) / 1000)));
const sas = computed(() => (pairing.value?.sas ?? "").replace(/^(\d{3})(\d{3})$/, "$1 $2"));
const qr = computed(() => {
  if (stage.value !== "waiting" || !pairing.value?.qr) return null;
  const code = encode(pairing.value.qr, { ecc: "M", border: 4 });
  let d = "";
  code.data.forEach((row, y) => row.forEach((dark, x) => { if (dark) d += `M${x} ${y}h1v1h-1z`; }));
  return { size: code.size, d };
});
async function start(): Promise<void> {
  if (busy.value) return;
  busy.value = true; error.value = "";
  try {
    const status = await api.phonePairStart(level.value, terminal.value);
    if (alive) { started.value = true; emit("status", status); }
    else await api.phonePairCancel();
  } catch { if (alive) error.value = t("phoneDoor.error"); }
  finally { busy.value = false; }
}
async function answer(yes: boolean): Promise<void> {
  if (busy.value) return;
  busy.value = true; error.value = "";
  try { await api.phonePairAnswer(yes); emit("refresh"); }
  catch { error.value = t("phoneDoor.error"); }
  finally { busy.value = false; }
}
onBeforeUnmount(() => { alive = false; void api.phonePairCancel().catch(() => undefined); });
</script>
<template>
  <PhoneSheet :title="t('phoneDoor.pair')" @close="emit('close')">
    <template v-if="!started">
      <div class="rows" role="group"><PhoneRights :level="level" :terminal="terminal" :disabled="busy" @change="patch => { level = patch.level ?? level; terminal = patch.terminal ?? terminal; }" /></div>
      <p v-if="error" class="error" role="alert">{{ error }}</p>
      <div class="actions">
        <button type="button" data-h="btn" class="control" @click="emit('close')">{{ t("common.cancel") }}</button>
        <button type="button" data-h="btn" data-primary class="control" :disabled="busy" @click="start">{{ t("phoneDoor.showCode") }}</button>
      </div>
    </template>
    <template v-else-if="stage === 'waiting'">
      <p class="text">{{ t("phoneDoor.scan") }}</p>
      <div v-if="qr" class="qr-box"><svg class="qr" :viewBox="`0 0 ${qr.size} ${qr.size}`" shape-rendering="crispEdges" role="img" :aria-label="t('phoneDoor.qr')"><rect width="100%" height="100%" fill="white" /><path :d="qr.d" fill="black" /></svg></div>
      <p class="text countdown">{{ t("phoneDoor.countdown", { seconds }) }}</p>
      <div class="actions"><button type="button" data-h="btn" class="control" @click="emit('close')">{{ t("common.cancel") }}</button></div>
    </template>
    <template v-else-if="stage === 'confirm'">
      <div class="device">{{ pairing?.name }}</div>
      <div class="sas">{{ sas }}</div>
      <p class="text mid">{{ t("phoneDoor.compare") }}</p>
      <div class="actions">
        <button type="button" data-h="btn" class="control" :disabled="busy" @click="answer(false)">{{ t("phoneDoor.refuse") }}</button>
        <button type="button" data-h="btn" data-primary class="control" :disabled="busy" @click="answer(true)">{{ t("phoneDoor.confirmPair") }}</button>
      </div>
    </template>
    <template v-else>
      <p class="text" role="status">{{ t(`phoneDoor.stage.${stage}`) }}</p>
      <div class="actions">
        <button type="button" data-h="btn" class="control" @click="emit('close')">{{ t("common.close") }}</button>
        <button v-if="stage !== 'paired'" type="button" data-h="btn" data-primary class="control" :disabled="busy" @click="start">{{ t("phoneDoor.retry") }}</button>
      </div>
    </template>
    <p v-if="error && started" class="error" role="alert">{{ error }}</p>
  </PhoneSheet>
</template>
<style scoped src="./settings.css"></style>
<style scoped src="../dialog.css"></style>
<style scoped>
.row { min-height: 40px; }
.qr-box { align-self: center; padding: 2px; }
.qr { display: block; width: 232px; height: 232px; max-width: 100%; }
.device { font-size: 13px; font-weight: 600; color: var(--strong); text-align: center; overflow-wrap: anywhere; }
.sas { font-family: var(--font-mono); font-size: 38px; letter-spacing: 0.04em; text-align: center; padding: 6px 0 8px; color: var(--strong); font-variant-numeric: tabular-nums; }
.mid, .countdown { text-align: center; font-variant-numeric: tabular-nums; }
.actions { display: flex; justify-content: flex-end; gap: 8px; }
</style>
