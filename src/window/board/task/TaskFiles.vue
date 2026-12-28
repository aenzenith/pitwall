<script setup lang="ts">
import { ref } from "vue";

import Icon from "../../../components/Icon.vue";
import Spinner from "../../../components/Spinner.vue";
import { failureText } from "../../../lib/clickup";
import { taskApi, type OpenTask, type TaskFile, type TaskView } from "../../../lib/clickupTask";
import { sizeText } from "../../../lib/explorer";
import { t } from "../../../lib/i18n";
import ImageLightbox from "../ImageLightbox.vue";

/** The task's files: a picture opens large over the window (read by the core, held while it shows),
 * any other in the browser, which downloads it. "Add files" sends those picked in the system's
 * dialog. */
const props = defineProps<{ open: OpenTask; task: TaskView }>();

const adding = ref(false);
const reading = ref<string | null>(null);
const picture = ref<string | null>(null);
const tiles = new Map<string, HTMLElement>();
let from: string | null = null;

async function add(): Promise<void> {
  if (adding.value) return;
  adding.value = true;
  const id = props.task.id;
  await props.open.run(() => taskApi.filesPick(id));
  adding.value = false;
}

async function look(file: TaskFile): Promise<void> {
  if (reading.value) return;
  reading.value = file.id;
  props.open.notice.value = "";
  try {
    if (file.image) {
      const src = await taskApi.fileShow(file.url);
      from = file.id;
      picture.value = src;
    } else await taskApi.fileOpen(file.url);
  } catch (reason) {
    props.open.notice.value = failureText(reason);
  } finally {
    reading.value = null;
  }
}
</script>

<template>
  <section class="part">
    <div class="lab">
      <span>{{ t("clickup.task.files") }}</span
      ><em v-if="task.files.length">{{ task.files.length }}</em
      ><i />
      <button type="button" data-h="btn" class="t small" :disabled="adding" @click="add"><Spinner v-if="adding" :size="11" />{{ t("clickup.task.fileAdd") }}</button>
    </div>
    <div v-if="task.files.length" class="files">
      <button v-for="file in task.files" :key="file.id" :ref="(el) => (el ? tiles.set(file.id, el as HTMLElement) : tiles.delete(file.id))" type="button" data-h="btn" class="file" :title="file.name" @click="look(file)">
        <Spinner v-if="reading === file.id" :size="12" /><Icon v-else :name="file.image ? 'image' : 'file'" :size="13" /><span class="fname">{{ file.name }}</span
        ><span class="meta">{{ file.size === null ? "" : sizeText(file.size) }}</span>
      </button>
    </div>
    <ImageLightbox v-if="picture" :images="[{ n: 1, src: picture }]" :start="1" :thumb="() => (from ? (tiles.get(from) ?? null) : null)" @close="picture = null" />
  </section>
</template>

<style scoped src="../reset.css"></style>
<style scoped src="./task.css"></style>
<style scoped>
.files {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
}

.file {
  max-width: 100%;
  height: 30px;
  padding: 0 11px;
  display: inline-flex;
  align-items: center;
  gap: 8px;
  font-size: 12.5px;
  color: var(--soft);
}

.fname {
  min-width: 0;
  max-width: 260px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
</style>
