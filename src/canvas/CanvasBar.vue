<script setup lang="ts">
import { computed } from "vue";

import AgentMark from "../components/AgentMark.vue";
import Icon from "../components/Icon.vue";
import { t } from "../lib/i18n";
import { api } from "../lib/store";
import { failed, listing, tab, viewOf } from "./desk";

/** What stands in the canvases' bar: the canvas shown, whose it is, and the ways to the browser and
 * the list. */
const shown = computed(() => viewOf(tab.value));

function openInBrowser(): void {
  const page = tab.value?.page;
  if (page) void api.canvasBrowser(page.id).catch((reason) => (failed.value = String(reason)));
}
</script>

<template>
  <template v-if="tab">
    <AgentMark v-if="shown" :agent="shown.agent" :size="13" />
    <Icon v-else name="layout" :size="13" />
    <span class="title">{{ tab.title }}</span>
    <span v-if="shown" class="from">{{ shown.projectName }}</span>
    <span v-if="tab.fresh" class="fresh" role="status">{{ t("canvas.updated") }}</span>
  </template>
  <span v-else class="title">{{ t("canvas.title") }}</span>
  <span class="grow"></span>
  <button v-if="tab?.page" type="button" data-h="btn" data-quiet class="tool" :aria-label="t('canvas.browser')" :title="t('canvas.browser')" @click="openInBrowser"><Icon name="external" :size="13" /></button>
  <button type="button" data-h="btn" data-quiet :class="['tool', { on: listing }]" :aria-pressed="listing" :aria-label="t('canvas.title')" :title="t('canvas.title')" @click="listing = !listing"><Icon name="list" :size="13" /></button>
</template>

<style scoped>
.title {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-weight: 600;
  color: var(--text-strong);
}

.from {
  flex-shrink: 0;
  color: var(--text-subtle);
  white-space: nowrap;
}

.fresh {
  flex-shrink: 0;
  color: var(--claude-text);
  white-space: nowrap;
}

.grow {
  flex: 1 1 auto;
}

.tool {
  flex-shrink: 0;
  width: 26px;
  height: 24px;
  border: 0;
  background: transparent;
}

.tool.on {
  color: var(--text-lit);
}
</style>
