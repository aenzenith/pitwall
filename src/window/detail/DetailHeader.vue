<script setup lang="ts">
import Icon from "../../components/Icon.vue";
import { filesShown, toggleFiles } from "../../lib/explorer";
import { editorName, gitLine, homePath } from "../../lib/format";
import { t } from "../../lib/i18n";
import { dragRegion, keys } from "../../lib/platform";
import { api, snapshot } from "../../lib/store";
import type { Project } from "../../lib/types";

defineProps<{ project: Project; settingsOpen: boolean }>();
/** The gear (or, in settings, the back button in its place) swaps details and settings. */
const emit = defineEmits<{ toggle: [] }>();
</script>

<template>
  <header v-if="settingsOpen" class="head bar" :data-tauri-drag-region="dragRegion">
    <!-- Settings mode: only the name and a back button; everything else waits for the way back.
         Settings: same height as the list's toolbar, so both bottom lines run as one. -->
    <div class="name">{{ t("detail.settingsHeading") }}</div>
    <!-- Same spot as the settings button, so it toggles in place. -->
    <button type="button" class="k-icon" data-h="btn" data-quiet :aria-label="t('detail.backToDetails')" :title="t('common.back')" @click="emit('toggle')">
      <Icon name="back" :size="15" />
    </button>
  </header>

  <header v-else class="head" :data-tauri-drag-region="dragRegion">
    <!-- Name, path and branch drag the window; the settings button stays clickable. -->
    <div class="title-row">
      <div class="name">{{ project.name }}</div>
      <!-- The project in the editor Settings › Editor names: it opens the project, not its server. -->
      <button
        type="button"
        class="k-icon"
        data-h="btn"
        data-quiet
        :aria-label="t('detail.openInEditorName', { editor: editorName(snapshot?.settings.editor) })"
        :title="t('detail.openInEditorName', { editor: editorName(snapshot?.settings.editor) })"
        @click="api.openEditor(project.path)"
      >
        <Icon name="editor" :size="15" />
      </button>
      <!-- The project's files in their floating window (files/FilesWindow); pressed while it shows them. -->
      <button
        type="button"
        :class="['k-icon', { on: filesShown(project.path) }]"
        data-h="btn"
        data-quiet
        :data-sel="filesShown(project.path) ? '1' : '0'"
        :aria-pressed="filesShown(project.path)"
        data-files-toggle
        :aria-label="t('files.title')"
        :title="t('files.toggle', { keys: keys('mod+Shift+E') })"
        @click="toggleFiles(project.path)"
      >
        <Icon name="folder" :size="15" />
      </button>
      <button type="button" class="k-icon" data-h="btn" data-quiet :aria-label="t('detail.projectSettings')" :title="t('detail.projectSettings')" @click="emit('toggle')">
        <Icon name="settings" :size="15" />
      </button>
    </div>
    <div class="path" :title="project.path">{{ homePath(project.path) }}</div>
    <div v-if="project.git" class="git">{{ gitLine(project.git) }}</div>
  </header>
  <!-- Under the head, the kit's rule fading rightward (the canvas's `.ghr`). -->
  <i class="head-rule" data-h="rule" data-fade="right" aria-hidden="true"></i>
</template>

<style scoped src="./detail.css"></style>
<style scoped>
/* 94px: toolbar (56) + table header (38), so its line meets the table header's line.
   The 13px top puts the gear's centre at 28px, where the settings header's back button sits. */
.head {
  height: 94px;
  flex-shrink: 0;
  padding: 13px 16px 0 20px;
  display: flex;
  flex-direction: column;
  gap: 3px;
}

.head-rule {
  flex-shrink: 0;
  margin: 0 8px;
}

/* Settings header matches the list toolbar (56px with its line), so the two bottom lines meet. */
.head.bar {
  height: 56px;
  flex-direction: row;
  align-items: center;
  gap: 8px;
  padding: 0 16px 0 20px;
}

.title-row {
  display: flex;
  align-items: center;
  gap: 4px;
}

/* The Files window shows this project: the kit keeps the plate lit (`data-sel`); the CSS glass
   draws it here. */
.k-icon.on {
  color: var(--strong);
}

:root:not(.h-gl) .k-icon.on {
  background: var(--fill);
  border-radius: 6px;
}

.name {
  font-size: 17px;
  font-weight: 600;
  flex-grow: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.head.bar .name {
  font-size: 15px;
}

.path {
  font-family: var(--font-mono);
  font-size: 12px;
  color: var(--text-subtle);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.git {
  font-family: var(--font-mono);
  font-size: 12px;
  color: var(--text-soft);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
</style>
