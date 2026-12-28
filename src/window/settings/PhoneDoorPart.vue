<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";
import KitSelect from "../../components/KitSelect.vue";
import { siteUrl } from "../../lib/format";
import { t } from "../../lib/i18n";
import { isWindows } from "../../lib/platform";
import { api, snapshot, visible } from "../../lib/store";
import type { PhoneDoor, PhoneStatus } from "../../lib/types";
import PhonePairDialog from "./PhonePairDialog.vue";
import PhoneRights from "./PhoneRights.vue";
import PhoneSheet from "./PhoneSheet.vue";
const props = defineProps<{ seen: boolean }>();
const defaults: PhoneDoor = { on: false, lan: true, tailscale: true, port: 47631, shells: true, grantIdle: 5, grantMax: 30 };
const door = ref<PhoneDoor>({ ...defaults, ...snapshot.value?.settings.phoneDoor });
watch(() => snapshot.value?.settings.phoneDoor, value => { if (value) door.value = { ...value }; });
const status = ref<PhoneStatus | null>(null);
const busy = ref(false);
const error = ref("");
const pair = ref(false);
const now = ref(Date.now());
const confirmation = ref<{ id?: string; name?: string } | null>(null);
const options = computed(() => [2, 5, 10, 15, 30, 60].map(value => ({ value: String(value), label: t("phoneDoor.minutes", { count: value }) })).concat([{ value: "unlimited", label: t("phoneDoor.unlimited") }]));
let timer: ReturnType<typeof setTimeout> | undefined;
// Visibility changes invalidate pending reads; commands invalidate older status replies.
let generation = 0;
let revision = 0;
let alive = true;
let inFlight: Promise<void> | null = null;
async function refresh(): Promise<void> {
  if (!alive || !props.seen || !visible.value || document.hidden) return;
  if (inFlight) return inFlight;
  const turn = generation;
  const asked = revision;
  inFlight = (async () => {
    try { const value = await api.phoneStatus(); if (alive && turn === generation && asked === revision) status.value = value; }
    catch { if (alive && turn === generation && asked === revision) error.value = t("phoneDoor.error"); }
  })().finally(() => { inFlight = null; });
  return inFlight;
}
function poll(): void {
  clearTimeout(timer);
  const turn = ++generation;
  if (!props.seen || !visible.value || document.hidden) { pair.value = false; return; }
  const tick = async (): Promise<void> => {
    now.value = Date.now();
    await refresh();
    if (alive && turn === generation) timer = setTimeout(() => void tick(), pair.value ? 500 : 1000);
  };
  void tick();
}
watch(() => [props.seen, pair.value, visible.value], poll);
onMounted(() => { document.addEventListener("visibilitychange", poll); poll(); });
onBeforeUnmount(() => { alive = false; generation++; clearTimeout(timer); document.removeEventListener("visibilitychange", poll); });
async function run(action: () => Promise<unknown>): Promise<boolean> {
  if (busy.value) return false;
  busy.value = true; error.value = "";
  try { revision++; await action(); revision++; await inFlight; await refresh(); return true; }
  catch { error.value = t("phoneDoor.error"); return false; }
  finally { busy.value = false; }
}
async function save(patch: Partial<PhoneDoor>): Promise<void> {
  const before = { ...door.value };
  const next = { ...before, ...patch };
  if (!Number.isInteger(next.port) || next.port < 1024 || next.port > 65535) { error.value = t("phoneDoor.portInvalid"); return; }
  if (await run(() => api.phoneDoorSet(next))) door.value = next;
}
function check(key: "on" | "lan" | "tailscale" | "shells", event: Event): void {
  const input = event.target as HTMLInputElement;
  const next = input.checked; input.checked = door.value[key];
  void save({ [key]: next });
}
/** The port as it is typed: the status read every second redraws the part, and would put the saved
 * one back in the field. */
const typedPort = ref<string | null>(null);
function port(event: Event): void {
  const input = event.target as HTMLInputElement;
  const next = Number(input.value); typedPort.value = null;
  void save({ port: next });
}
async function confirm(): Promise<void> {
  const ask = confirmation.value;
  if (!ask) return;
  if (await run(() => ask.id ? api.phoneDeviceRemove(ask.id) : api.phoneRekey())) confirmation.value = null;
}
function names(id: string, event: Event): void {
  const input = event.target as HTMLInputElement;
  const next = input.checked; input.checked = !next;
  void run(() => api.phoneDeviceNames(id, next));
}
// The phone channel's boxes and the canvases', a phone's alone, in the words its `push.set` names
// them (`relay::is_box`).
const BOXES = ["asked", "permission", "finished", "crashed", "fuel", "card", "lapDone", "lapFailed", "night", "code", "mail", "canvas"] as const;
type Box = (typeof BOXES)[number];
function wakeLine(device: PhoneStatus["devices"][number]): string {
  if (!device.wake) return t("phoneDoor.wakeNone");
  const boxes = device.wakeEvents.filter((word): word is Box => (BOXES as readonly string[]).includes(word));
  if (!boxes.length) return t("phoneDoor.wakeNoEvents");
  return boxes.map(word => t(`phoneDoor.box.${word}`)).join(" · ");
}
function seen(at: number | null): string {
  return at === null ? t("phoneDoor.never") : new Date(at).toLocaleString(snapshot.value?.language ?? "en", { dateStyle: "medium", timeStyle: "short" });
}
</script>
<template>
  <div class="phone-door" @change.stop>
    <label data-h="row" class="row">
      <span class="name"><span>{{ t("phoneDoor.enable") }}</span><small>{{ t("phoneDoor.explain") }}</small><small v-if="isWindows">{{ t("phoneDoor.firewall") }}</small><button type="button" class="link" @click.prevent="api.openUrl(siteUrl('mobile'))">{{ t("phoneDoor.getApp") }}</button></span>
      <input type="checkbox" role="switch" data-h="switch" :checked="door.on" :disabled="busy" @change="check('on', $event)" />
    </label>

    <div id="ph-paths" class="section section-label">{{ t("phoneDoor.paths") }}</div>
    <div class="rows" role="group" aria-labelledby="ph-paths">
      <label v-for="path in (['lan', 'tailscale'] as const)" :key="path" data-h="row" class="row host">
        <input type="checkbox" data-h="check" :checked="door[path]" :disabled="busy" @change="check(path, $event)" />
        <span class="name">
          <span>{{ t(`phoneDoor.${path}`) }}</span>
          <small v-for="host in status?.hosts.filter(host => host.path === path)" :key="host.address" class="address selectable">{{ host.address }}</small>
        </span>
      </label>
      <div class="row">
        <span id="ph-port" class="name"><span>{{ t("phoneDoor.port") }}</span></span>
        <input data-h="field" class="num" type="number" min="1024" max="65535" aria-labelledby="ph-port" :value="typedPort ?? door.port" :disabled="busy" @input="typedPort = ($event.target as HTMLInputElement).value" @change="port" @blur="typedPort = null" />
      </div>
      <label data-h="row" class="row">
        <input type="checkbox" data-h="check" :checked="door.shells" :disabled="busy" @change="check('shells', $event)" />
        <span class="name"><span>{{ t("phoneDoor.shells") }}</span></span>
      </label>
    </div>
    <p v-if="status?.problem" class="error" role="alert">{{ t(`phoneDoor.problem.${status.problem}`) }}</p>

    <div id="ph-grant" class="section section-label">{{ t("phoneDoor.grant") }}</div>
    <div class="rows" role="group" aria-labelledby="ph-grant">
      <div v-for="key in (['grantIdle', 'grantMax'] as const)" :key="key" class="row">
        <span class="name"><span>{{ t(`phoneDoor.${key}`) }}</span></span>
        <KitSelect class="pick" :label="t(`phoneDoor.${key}`)" :value="String(door[key] ?? 'unlimited')" :options="options" align="end" :disabled="busy" @pick="value => save({ [key]: value === 'unlimited' ? null : Number(value) })" />
      </div>
    </div>
    <p class="note">{{ t("phoneDoor.grantHint") }}</p>

    <div id="ph-devices" class="section section-label">{{ t("phoneDoor.devices") }}</div>
    <div class="row" role="group" aria-labelledby="ph-devices">
      <span class="name"><small v-if="status && !status.devices.length">{{ t("phoneDoor.empty") }}</small></span>
      <button type="button" data-h="btn" class="control" :disabled="busy || !status?.listening" @click="pair = true">{{ t("phoneDoor.pair") }}</button>
    </div>
    <article v-for="device in status?.devices" :key="device.id" data-h="card" data-cut="8" class="device">
      <div class="head">
        <span class="name">
          <strong>{{ device.name }}</strong>
          <small>{{ t("phoneDoor.lastSeen", { when: seen(device.seen) }) }}</small>
          <small class="fingerprint selectable">{{ device.key }}</small>
        </span>
        <span v-if="device.connected" class="badge on">{{ t("phoneDoor.connected") }}</span>
      </div>
      <PhoneRights :level="device.level" :terminal="device.terminal" :voice="device.voice" :disabled="busy" @change="patch => run(() => patch.voice === undefined ? api.phoneDeviceSet(device.id, patch) : api.phoneDeviceVoice(device.id, patch.voice))" />
      <div class="row">
        <span class="name"><span>{{ t("phoneDoor.wake") }}</span><small>{{ wakeLine(device) }}</small></span>
      </div>
      <label data-h="row" class="row">
        <span class="name">
          <span>{{ t("phoneDoor.names") }}</span>
          <small>{{ t("phoneDoor.namesHint") }}</small>
          <small v-if="device.names && !device.news">{{ t("phoneDoor.namesWaiting") }}</small>
        </span>
        <input type="checkbox" role="switch" data-h="switch" :checked="device.names" :disabled="busy" @change="names(device.id, $event)" />
      </label>
      <div class="actions">
        <button type="button" data-h="btn" class="control" :disabled="busy || !device.connected" @click="run(() => api.phoneCut(device.id))">{{ t("phoneDoor.cut") }}</button>
        <button type="button" data-h="btn" class="control" :disabled="busy" @click="confirmation = { id: device.id, name: device.name }">{{ t("phoneDoor.remove") }}</button>
      </div>
    </article>

    <div class="section section-label">{{ t("phoneDoor.keyTitle") }}</div>
    <div class="row">
      <span class="name"><small v-if="status?.key" class="fingerprint selectable">{{ status.key }}</small></span>
      <button type="button" data-h="btn" class="control" :disabled="busy || !status" @click="confirmation = {}">{{ t("phoneDoor.rekey") }}</button>
    </div>
    <p v-if="error" class="error" role="alert">{{ error }}</p>

    <PhonePairDialog v-if="pair" :status="status" :now="now" @close="pair = false" @refresh="refresh" @status="value => { revision++; status = value; }" />
    <PhoneSheet v-if="confirmation" :title="t(confirmation.id ? 'phoneDoor.remove' : 'phoneDoor.rekey')" @close="confirmation = null">
      <p class="text">{{ confirmation.id ? t("phoneDoor.removeConfirm", { name: confirmation.name ?? '' }) : t("phoneDoor.rekeyConfirm") }}</p>
      <p v-if="error" class="error" role="alert">{{ error }}</p>
      <div class="actions">
        <button type="button" data-h="btn" class="control" :disabled="busy" @click="confirmation = null">{{ t("common.cancel") }}</button>
        <button type="button" data-h="btn" class="control" :data-tone="confirmation.id ? 'bad' : undefined" :disabled="busy" @click="confirm">{{ t(confirmation.id ? "phoneDoor.remove" : "phoneDoor.rekey") }}</button>
      </div>
    </PhoneSheet>
  </div>
</template>
<style scoped src="./settings.css"></style>
<style scoped src="../dialog.css"></style>
<style scoped>
.phone-door { display: flex; flex-direction: column; font-size: 13px; user-select: none; }
.name { display: flex; flex-direction: column; gap: 3px; }
.name small, .note { font-size: 12px; line-height: 1.45; color: var(--muted); }
.note { margin: 2px 0 0; }
/* The phone app's page on the site, under the switch's words: a link, never the switch. */
.link { align-self: flex-start; margin-top: 3px; padding: 0; border: 0; background: transparent; font: inherit; font-size: 12px; color: var(--soft); text-decoration: underline; text-decoration-color: var(--line); text-underline-offset: 3px; }
.link::after { content: " ↗"; }
.link:hover { color: var(--lit); text-decoration-color: currentColor; }
.error { margin: 6px 0 0; }
.num { width: 100px; font-variant-numeric: tabular-nums; }
.host { align-items: flex-start; }
.host input { margin-top: 2px; }
.pick { width: 140px; flex-shrink: 0; }
.address, .fingerprint { font-family: var(--font-mono); font-size: 11.5px; overflow-wrap: anywhere; user-select: all; }
.fingerprint { color: var(--faint); }
.device { display: flex; flex-direction: column; gap: 4px; padding: 14px 16px 12px; margin-top: 10px; }
.device:first-of-type { margin-top: 4px; }
.device .head { display: flex; align-items: flex-start; justify-content: space-between; gap: 14px; }
.device strong { font-size: 13px; font-weight: 600; color: var(--strong); }
.actions { display: flex; justify-content: flex-end; gap: 8px; margin-top: 6px; }
</style>
