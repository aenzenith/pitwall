<script setup lang="ts">
// The canvases there are to open, in the side's place: those agents put up, then the HTML files of
// the Downloads folder (read as the list opens: names and dates alone), found by name.
import { computed, onMounted, ref } from "vue";

import AgentMark from "../components/AgentMark.vue";
import Icon from "../components/Icon.vue";
import { canvasTip, waitsOnUser } from "../lib/canvas";
import { clock, dayName } from "../lib/day";
import { fold } from "../lib/fuzzy";
import { language, t } from "../lib/i18n";
import { api, now, snapshot } from "../lib/store";
import type { CanvasFile } from "../lib/types";
import { titleOf } from "./desk";

const emit = defineEmits<{ canvas: [id: string]; file: [name: string] }>();

const search = ref("");
const field = ref<HTMLInputElement | null>(null);
const files = ref<CanvasFile[]>([]);

onMounted(async () => {
  field.value?.focus();
  files.value = await api.canvasFiles().catch(() => []);
});

const asked = computed(() => fold(search.value.trim()));
const canvases = computed(() => [...(snapshot.value?.canvases ?? [])].reverse().filter((view) => fold(`${view.title} ${view.projectName}`).includes(asked.value)));
const pages = computed(() => files.value.map((file) => ({ ...file, title: titleOf(file.name) })).filter((file) => fold(file.title).includes(asked.value)));

/** Today's by its hour, an older one by its day. */
function when(at: number): string {
  if (dayName(at) === dayName(now.value)) return clock(at);
  return new Date(at).toLocaleDateString(language.value, { day: "numeric", month: "short" });
}
</script>

<template>
  <aside class="list-side" :aria-label="t('canvas.title')">
    <label class="find" data-h="field">
      <Icon name="search" :size="13" />
      <input ref="field" v-model="search" type="text" spellcheck="false" autocomplete="off" :placeholder="t('canvas.search')" :aria-label="t('canvas.search')" />
    </label>
    <div class="rows">
      <template v-if="canvases.length">
        <div class="group">{{ t("canvas.shownGroup") }}</div>
        <div data-h="list">
          <div v-for="view in canvases" :key="view.id" data-h="row" class="entry">
            <button type="button" class="pick" :title="view.stand === 'sent' ? view.title : canvasTip(view)" @click="emit('canvas', view.id)">
              <AgentMark :agent="view.agent" :size="12" />
              <span class="name">{{ view.title }}</span>
              <span v-if="waitsOnUser(view)" class="ring" aria-hidden="true"></span>
              <Icon v-else-if="view.stand === 'sent'" name="check" :size="12" />
              <span class="at">{{ when(view.at) }}</span>
            </button>
            <button type="button" class="x" :aria-label="t('canvas.dismiss')" :title="t('canvas.dismiss')" @click="api.canvasDismiss(view.id)">×</button>
          </div>
        </div>
      </template>
      <template v-if="pages.length">
        <div class="group">{{ t("canvas.filesGroup") }}</div>
        <div data-h="list">
          <button v-for="file in pages" :key="file.name" type="button" data-h="row" class="entry pick" :title="file.name" @click="emit('file', file.name)">
            <span class="name">{{ file.title }}</span>
            <span class="at">{{ when(file.at) }}</span>
          </button>
        </div>
      </template>
      <p v-if="asked && !canvases.length && !pages.length" class="none">{{ t("canvas.noneFound") }}</p>
    </div>
  </aside>
</template>

<style scoped>
.list-side {
  min-height: 0;
  display: flex;
  flex-direction: column;
  padding: 10px 0 0;
}

.find {
  flex-shrink: 0;
  margin: 0 12px 6px;
}

.rows {
  flex: 1 1 auto;
  min-height: 0;
  overflow-y: auto;
  padding: 0 12px 12px;
}

.group {
  padding: 10px 9px 5px;
  font-size: 11.5px;
  font-weight: 600;
  color: var(--text-subtle);
}

.entry {
  width: 100%;
  height: 32px;
  color: var(--text-muted);
}

.entry:hover {
  color: var(--text-strong);
}

.pick:not(.entry) {
  color: inherit;
}

.pick {
  min-width: 0;
  flex: 1 1 auto;
  height: 32px;
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 0 9px;
  border: 0;
  background: transparent;
  font: inherit;
  font-size: 12.5px;
  text-align: left;
}

.name {
  flex: 1 1 auto;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.at {
  flex-shrink: 0;
  font-size: 11.5px;
  font-variant-numeric: tabular-nums;
  color: var(--text-faint);
}

.ring {
  flex-shrink: 0;
  width: 7px;
  height: 7px;
  box-sizing: border-box;
  border: 1.5px solid var(--claude);
  border-radius: 50%;
}

.x {
  flex-shrink: 0;
  width: 24px;
  height: 24px;
  margin-right: 4px;
  padding: 0;
  border: 0;
  background: transparent;
  font-size: 14px;
  line-height: 1;
  color: var(--text-faint);
}

.x:hover {
  color: var(--text-strong);
}

.none {
  margin: 14px 9px;
  color: var(--text-muted);
}
</style>
