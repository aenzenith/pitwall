<script setup lang="ts">
import { computed } from "vue";

import Marquee from "../../components/Marquee.vue";
import { serverLines } from "../../lib/address";
import { t } from "../../lib/i18n";
import { now } from "../../lib/store";
import type { Project } from "../../lib/types";
import AddressLine from "./AddressLine.vue";

/** `address`: where "Open in browser" goes, shown on its line; `null` while unknown. */
const props = defineProps<{ project: Project; address: string | null }>();

const server = computed(() => serverLines(props.project, props.address, now.value));
/** The state's light, in the kit's tones (the canvas's `.pd-srv .sd`). */
const TONES: Record<string, string> = { running: "run", crashed: "bad", busy: "warn" };
const tone = computed(() => TONES[props.project.status] ?? "idle");
</script>

<template>
  <section class="block" :aria-label="t('common.devServer')">
    <div class="section-label">{{ t("common.devServer") }}</div>
    <div class="server-text">
      <span class="server-title"><span class="state-dot" data-h="dot" data-ring :data-tone="tone"></span>{{ server.title }}</span>
      <span :class="['server-sub', { bad: project.status === 'crashed' }]"><Marquee :text="server.sub" /></span>
    </div>
    <AddressLine :project="project" :address="address" />
  </section>
</template>

<style scoped src="./detail.css"></style>
<style scoped>
/* The kit's state light with its ring; without WebGL, hud.css's round light. */
.state-dot {
  width: 8px;
  height: 8px;
  margin: 0 0.5px;
}

.server-text {
  display: flex;
  flex-direction: column;
  gap: 1px;
  min-width: 0;
}

/* The dot sits on the title's line; the line below lines up with the title text. */
.server-title {
  display: flex;
  align-items: center;
  gap: 10px;
  font-weight: 500;
}

.server-sub {
  padding-left: 19px;
  font-family: var(--font-mono);
  font-size: 12px;
  color: var(--text-subtle);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.server-sub.bad {
  color: var(--crash-text);
}
</style>
