<script setup lang="ts">
import { computed, ref } from "vue";
import { encode } from "uqr";

import Icon from "../../../components/Icon.vue";
import Spinner from "../../../components/Spinner.vue";
import { useReturnFocus } from "../../../lib/dialogFocus";
import { t } from "../../../lib/i18n";
import { chatSettings } from "../../../lib/chat/open";
import { peekChat } from "../../../lib/chat/store";
import { api } from "../../../lib/store";
import { useTeleportTarget } from "../../../lib/teleport";
import NotAnswered from "./NotAnswered.vue";
import { send, useChipMenu, type DialogProps } from "./shared";

const teleportTo = useTeleportTarget();

/**
 * Remote Control (RC Y1), as a menu over the composer's phone chip, as the mode's opens: its switch,
 * and while it is on the session's address on claude.ai as a QR code drawn here (nothing fetched),
 * written out, opened in the browser on a click (`open_url`) or copied. Its first switch on this
 * Mac says what it does and asks (`settings.chat.remoteAsked`); an account that can't have it
 * (`info.remoteAvailable` false) has its switch off with why. Pitwall never turns it on by itself.
 */
const props = defineProps<DialogProps>();
const emit = defineEmits<{ close: [] }>();
defineOptions({ inheritAttrs: false });

const menu = ref<HTMLElement | null>(null);
const box = ref<HTMLInputElement | null>(null);
useReturnFocus();

const WIDTH = 320;
function close(): void {
  emit("close");
}
const place = useChipMenu({
  anchor: () => document.querySelector<HTMLElement>(`[data-chat-remote-chip="${props.id}"]`),
  width: WIDTH,
  menu,
  focus: () => box.value,
  close,
});

const remote = computed(() => peekChat(props.id)?.remote ?? null);
const unavailable = computed(() => props.info?.remoteAvailable === false);
const exited = computed(() => props.state === "exited");

const busy = ref(false);
const error = ref<string | null>(null);
/** The first switch on this Mac, waiting for its yes. */
const asking = ref(false);
const copied = ref(false);

async function turn(on: boolean): Promise<void> {
  if (busy.value) return;
  busy.value = true;
  error.value = null;
  error.value = await send(props.id, { kind: "remoteControl", on });
  busy.value = false;
}

function onSwitch(event: Event): void {
  const input = event.target as HTMLInputElement;
  const on = input.checked;
  input.checked = !!remote.value;
  if (on && !chatSettings.value.remoteAsked) {
    asking.value = true;
    return;
  }
  void turn(on);
}

async function agree(): Promise<void> {
  asking.value = false;
  await api.setChatSettings({ remoteAsked: true }).catch(() => undefined);
  await turn(true);
}

/** The QR code's dark modules as one path, a unit square each. */
const qr = computed(() => {
  const url = remote.value?.url;
  if (!url) return null;
  const code = encode(url, { ecc: "M", border: 2 });
  let d = "";
  code.data.forEach((row, y) => row.forEach((dark, x) => dark && (d += `M${x} ${y}h1v1h-1z`)));
  return { size: code.size, d };
});

/** The address without its scheme, for the line under the code. */
const shownUrl = computed(() => remote.value?.url.replace(/^https:\/\//, "") ?? "");

async function copy(): Promise<void> {
  if (!remote.value) return;
  await api.copyText(remote.value.url);
  copied.value = true;
  window.setTimeout(() => (copied.value = false), 1600);
}

function onKey(event: KeyboardEvent): void {
  if (event.key !== "Escape") return;
  event.preventDefault();
  event.stopPropagation();
  if (asking.value) asking.value = false;
  else close();
}
</script>

<template>
  <Teleport :to="teleportTo()">
    <div ref="menu" class="chip-menu remote" data-hroot="menu" data-h="pane" data-cut="6 6 6 6" tabindex="-1" :style="{ width: `${WIDTH}px`, ...place }" role="dialog" :aria-label="t('chatDialog.remote.title')" @keydown="onKey">
      <div class="cap">{{ t("chatDialog.remote.title") }}</div>

      <label :class="['switch-row', { off: unavailable || exited }]">
        <span class="text">
          <span class="name">{{ t("chatDialog.remote.switch") }}</span>
          <span v-if="remote" :class="['said', { up: remote.connected }]">
            <span class="dot"></span>{{ remote.connected ? t("chatDialog.remote.connected") : t("chatDialog.remote.connecting") }}
          </span>
        </span>
        <Spinner v-if="busy" :size="12" />
        <input
          ref="box"
          type="checkbox"
          role="switch"
          data-h="switch"
          :aria-label="t('chatDialog.remote.switch')"
          :checked="!!remote"
          :disabled="busy || exited || (unavailable && !remote)"
          @change="onSwitch"
        />
      </label>

      <!-- S1: the first switch on this Mac says what it does and waits for a yes. -->
      <div v-if="asking" class="ask" role="alertdialog" :aria-label="t('chatDialog.remote.askTitle')">
        <p class="say">{{ t("chatDialog.remote.ask") }}</p>
        <div class="buttons">
          <button type="button" data-h="btn" data-ghostbtn class="control small" @click="asking = false">{{ t("chatDialog.remote.cancel") }}</button>
          <button type="button" data-h="btn" data-primary class="control small primary" @click="agree">{{ t("chatDialog.remote.turnOn") }}</button>
        </div>
      </div>

      <p v-else-if="unavailable && !remote" class="note warn">{{ t("chatDialog.remote.unavailable") }}</p>
      <p v-else-if="!remote" class="note">{{ t("chatDialog.remote.offNote") }}</p>

      <!-- S2: on. The code and the address, opened or copied only on a click. -->
      <div v-if="remote && qr" class="on">
        <svg class="qr" :viewBox="`0 0 ${qr.size} ${qr.size}`" shape-rendering="crispEdges" role="img" :aria-label="t('chatDialog.remote.qr')">
          <rect :width="qr.size" :height="qr.size" fill="#fff" />
          <path :d="qr.d" fill="#000" />
        </svg>
        <div class="url mono" :title="remote.url">{{ shownUrl }}</div>
        <div class="buttons">
          <button type="button" data-h="btn" data-ghostbtn class="control small" @click="api.openUrl(remote.url)">
            <Icon name="external" :size="12" />
            {{ t("chatDialog.remote.open") }}
          </button>
          <button type="button" data-h="btn" data-ghostbtn class="control small" @click="copy">
            <Icon :name="copied ? 'check' : 'copy'" :size="12" />
            {{ copied ? t("chatDialog.remote.copied") : t("chatDialog.remote.copy") }}
          </button>
        </div>
        <p class="note">{{ t("chatDialog.remote.onNote") }}</p>
      </div>

      <NotAnswered v-if="error" :id="id" :state="state" :error="error" @done="close" />
    </div>
  </Teleport>
</template>

<style scoped src="./dialog.css"></style>
<style scoped src="./menu.css"></style>

<style scoped>
.remote {
  gap: 4px;
}

.switch-row {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 6px 10px;
  border-radius: 6px;
  cursor: default;
}

.switch-row.off .name {
  color: var(--text-subtle);
}

.switch-row .text {
  flex: 1 1 auto;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.switch-row .name {
  font-weight: 500;
}

.said {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  font-size: 11.5px;
  color: var(--text-subtle);
}

.said .dot {
  width: 7px;
  height: 7px;
  border-radius: 50%;
  background: var(--warn);
}

.said.up .dot {
  background: var(--run);
}

.note {
  margin: 0;
  padding: 2px 10px 6px;
  font-size: 11.5px;
  line-height: 1.45;
  color: var(--text-subtle);
}

.note.warn {
  color: var(--warn-text);
}

.ask {
  display: flex;
  flex-direction: column;
  gap: 8px;
  margin: 2px 4px 4px;
  padding: 10px 12px;
  border-radius: 8px;
  background: var(--bg-well);
  box-shadow: inset 0 0 0 1px var(--line-soft);
}

.ask .say {
  margin: 0;
  font-size: 12px;
  line-height: 1.45;
}

.buttons {
  display: flex;
  flex-wrap: wrap;
  justify-content: flex-end;
  gap: 8px;
}

.on {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 8px;
  padding: 4px 6px 0;
}

/* The code stays black on white whatever the theme: a phone's camera reads it so. */
.qr {
  width: 168px;
  height: 168px;
  border-radius: 6px;
}

.url {
  max-width: 100%;
  font-size: 11.5px;
  color: var(--text-subtle);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.on .buttons {
  justify-content: center;
}

.on .note {
  align-self: stretch;
}
</style>
