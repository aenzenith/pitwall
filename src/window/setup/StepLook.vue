<script setup lang="ts">
import { t, type Key } from "../../lib/i18n";
import { useLook } from "../../lib/setup";
import type { Look } from "../../lib/types";
import performanceShot from "./look-performance.jpg";
import qualityShot from "./look-quality.jpg";

/**
 * The last step: how Pitwall is drawn (Settings › Appearance's Görsel kip), Kalite or Performans, a tile
 * each with the Overview as it is drawn so (its words left out: the same picture in every language).
 * A pick is saved at once, and the window behind is drawn so from then on.
 */

const CHOICES: Array<{ id: Look; name: Key; text: Key; meta: Key; shot: string }> = [
  { id: "quality", name: "settings.look.quality", text: "setup.look.quality.text", meta: "setup.look.quality.meta", shot: qualityShot },
  { id: "performance", name: "settings.look.performance", text: "setup.look.performance.text", meta: "setup.look.performance.meta", shot: performanceShot },
];

const { look, error, set } = useLook();
</script>

<template>
  <section class="pane">
    <div class="block looks" role="group" :aria-label="t('settings.look')">
      <button
        v-for="choice in CHOICES"
        :key="choice.id"
        type="button"
        data-h="row"
        :data-on="look === choice.id ? '1' : '0'"
        :aria-pressed="look === choice.id"
        class="look"
        @click="look !== choice.id && set(choice.id)"
      >
        <img class="shot" :src="choice.shot" alt="" draggable="false" />
        <span class="name">
          <span class="light" data-h="dot" :data-tone="look === choice.id ? 'white' : 'idle'" :data-ring="look === choice.id ? undefined : ''"></span>
          {{ t(choice.name) }}
        </span>
        <span class="text">{{ t(choice.text) }}</span>
        <span class="meta">{{ t(choice.meta) }}</span>
      </button>
    </div>
    <p v-if="error" class="error" role="alert">{{ error }}</p>
    <p class="note">{{ t("setup.look.note") }}</p>
  </section>
</template>

<style scoped src="./setup.css"></style>

<style scoped>
/* Two tiles side by side, as tall as each other: a picture, the name with its light, what it does,
   and a quiet line of what it keeps or leaves out at the foot. */
.looks {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 12px;
}

.look {
  min-width: 0;
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 8px;
  padding: 10px 12px 14px;
  text-align: left;
  white-space: normal;
  background: transparent;
  border: 0;
  color: var(--ink);
  font: inherit;
}

.shot {
  width: 100%;
  aspect-ratio: 640 / 259;
  object-fit: cover;
  border-radius: 3px;
  margin-bottom: 4px;
  pointer-events: none;
  -webkit-user-drag: none;
}

.name {
  display: flex;
  align-items: center;
  gap: 9px;
  font-size: 13.5px;
  font-weight: 500;
  color: var(--strong);
}

.light {
  margin: 0;
}

.text {
  font-size: 12.5px;
  line-height: 1.45;
  color: var(--soft);
}

.meta {
  margin-top: auto;
  font-family: var(--mono);
  font-size: 11px;
  line-height: 1.45;
  color: var(--muted);
}

.note {
  margin: 0;
}
</style>
