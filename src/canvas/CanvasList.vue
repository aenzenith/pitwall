<script setup lang="ts">
// The canvases agents put up, in the side's place, found by name: those that wait over the past ones.
import { computed, onMounted, ref } from "vue";

import AgentMark from "../components/AgentMark.vue";
import Icon from "../components/Icon.vue";
import { canvasTip, pastCanvas, waitsOnUser } from "../lib/canvas";
import { clock, dayName } from "../lib/day";
import { fold } from "../lib/fuzzy";
import { language, t } from "../lib/i18n";
import { api, now, snapshot } from "../lib/store";
import type { CanvasView } from "../lib/types";

const emit = defineEmits<{ canvas: [id: string] }>();

const search = ref("");
const field = ref<HTMLInputElement | null>(null);

onMounted(() => field.value?.focus());

/** Those whose file was moved or deleted, looked at as the list opens. */
const gone = ref<ReadonlySet<string>>(new Set());
onMounted(async () => {
  gone.value = new Set(await api.canvasGone().catch(() => []));
});

const asked = computed(() => fold(search.value.trim()));
const canvases = computed(() => [...(snapshot.value?.canvases ?? [])].sort((a, b) => b.at - a.at).filter((view) => fold(`${view.title} ${view.projectName}`).includes(asked.value)));

const groups = computed(() =>
  [
    { key: "waiting", name: t("canvas.listWaiting"), rows: canvases.value.filter((view) => !pastCanvas(view)) },
    { key: "past", name: t("canvas.past"), rows: canvases.value.filter(pastCanvas) },
  ].filter((group) => group.rows.length),
);

function tip(view: CanvasView): string {
  if (gone.value.has(view.id)) return `${view.title} · ${t("canvas.refusal.gone")}`;
  return pastCanvas(view) ? `${view.title} · ${t(view.answered ? "canvas.answered" : "canvas.notAnswered")}` : canvasTip(view);
}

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
      <template v-if="groups.length">
        <section v-for="group in groups" :key="group.key" :aria-label="group.name">
          <h3>{{ group.name }}</h3>
          <div data-h="list">
            <div v-for="view in group.rows" :key="view.id" data-h="row" data-press :class="['entry', { gone: gone.has(view.id) }]">
              <button type="button" class="pick" :title="tip(view)" @click="emit('canvas', view.id)">
                <AgentMark :agent="view.agent" :size="12" />
                <span class="name">{{ view.title }}</span>
                <span v-if="waitsOnUser(view)" class="ring" aria-hidden="true"></span>
                <Icon v-else-if="view.answered" name="check" :size="12" />
                <span class="at">{{ when(view.at) }}</span>
              </button>
              <button type="button" class="x" :aria-label="t('canvas.dismiss')" :title="t('canvas.dismiss')" @click="api.canvasDismiss(view.id)">×</button>
            </div>
          </div>
        </section>
      </template>
      <p v-else class="none">{{ t(asked ? "canvas.noneFound" : "canvas.empty") }}</p>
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

h3 {
  margin: 0;
  padding: 10px 9px 6px;
  font-size: 11.5px;
  font-weight: 500;
  color: var(--text-subtle);
}

.entry.gone .pick {
  opacity: 0.45;
}

.entry {
  width: 100%;
  height: 32px;
  color: var(--text-muted);
}

.entry:hover {
  color: var(--text-strong);
}

.pick {
  color: inherit;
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
