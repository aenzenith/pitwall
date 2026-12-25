<script setup lang="ts">
import { computed, nextTick, ref } from "vue";

import Icon from "../../../components/Icon.vue";
import Markdown from "../../../components/Markdown.vue";
import { draftOf, taskApi, type OpenTask, type TaskView } from "../../../lib/clickupTask";
import { t } from "../../../lib/i18n";
import { primary } from "../../../lib/platform";

/** The task's description: drawn, and written in a box over the words it had as writing began. When
 * ClickUp's changed meanwhile nothing goes, and both stand side by side until one is picked. */
const props = defineProps<{ open: OpenTask; task: TaskView }>();

const draft = computed(() => draftOf(props.task.id));
const editing = computed(() => draft.value.description !== null);
const theirs = ref<string | null>(null);
const saving = ref(false);
const box = ref<HTMLTextAreaElement | null>(null);

/** As tall as its words, up to where it scrolls. */
function fit(): void {
  const el = box.value;
  if (!el) return;
  el.style.height = "0";
  el.style.height = `${Math.min(420, Math.max(112, el.scrollHeight + 2))}px`;
}

function edit(): void {
  draft.value.was = props.task.description;
  draft.value.description = props.task.description;
  void nextTick(() => {
    fit();
    box.value?.focus();
  });
}

function leave(): void {
  draft.value.description = null;
  theirs.value = null;
}

async function save(): Promise<void> {
  const text = draft.value.description;
  if (text === null || saving.value) return;
  if (theirs.value === null && text.trim() === draft.value.was.trim()) return leave();
  saving.value = true;
  const id = props.task.id;
  const kept = draft.value;
  const failed = await props.open.run(() => taskApi.change(id, { kind: "description", to: text, was: theirs.value ?? kept.was }));
  saving.value = false;
  if (failed?.kind === "clash") theirs.value = failed.theirs ?? "";
  else if (!failed) {
    kept.description = null;
    theirs.value = null;
  }
}

function onKey(event: KeyboardEvent): void {
  if (event.key === "Enter" && primary(event)) void save();
  else if (event.key === "Escape" && draft.value.description === draft.value.was) leave();
  // Esc never closes the window over words that would be out of sight.
  else if (event.key !== "Escape") return;
  event.preventDefault();
  event.stopPropagation();
}
</script>

<template>
  <section class="part">
    <div class="lab">
      <span>{{ t("clickup.create.description") }}</span
      ><i />
      <button v-if="!editing" type="button" data-h="btn" data-quiet class="mini" :aria-label="t('clickup.task.editText')" :title="t('clickup.task.editText')" @click="edit"><Icon name="pencil" :size="12" /></button>
    </div>
    <template v-if="editing">
      <textarea ref="box" v-model="draft.description" data-h="field" class="edit" :aria-label="t('clickup.create.description')" @vue:mounted="fit" @input="fit" @keydown="onKey" />
      <div v-if="theirs !== null" class="clash" data-h="card" data-cut="6">
        <p class="warn">{{ t("clickup.task.clash") }}</p>
        <div class="cmp">
          <div>
            <span class="k">{{ t("clickup.task.theirs") }}</span
            ><Markdown :text="theirs" />
          </div>
          <div>
            <span class="k">{{ t("clickup.task.yours") }}</span
            ><Markdown :text="draft.description ?? ''" />
          </div>
        </div>
        <div class="acts">
          <button type="button" data-h="btn" class="t" :disabled="saving" @click="leave">{{ t("clickup.task.takeTheirs") }}</button>
          <button type="button" data-h="btn" data-primary class="t" :disabled="saving" @click="save">{{ t("clickup.task.saveYours") }}</button>
        </div>
      </div>
      <div v-else class="acts">
        <button type="button" data-h="btn" class="t" :disabled="saving" @click="leave">{{ t("common.cancel") }}</button>
        <button type="button" data-h="btn" data-primary class="t" :disabled="saving" @click="save">{{ t("common.save") }}</button>
      </div>
    </template>
    <Markdown v-else-if="task.description.trim()" class="words" :text="task.description" />
    <button v-else type="button" data-h="btn" data-quiet class="t empty" @click="edit">{{ t("clickup.task.writeText") }}</button>
  </section>
</template>

<style scoped src="../reset.css"></style>
<style scoped src="./task.css"></style>
<style scoped>
.edit {
  width: 100%;
  padding: 9px 11px;
  font: inherit;
  font-size: 13px;
  line-height: 1.55;
  color: var(--ink);
  outline: none;
  resize: none;
  -webkit-user-select: text;
  user-select: text;
}

.words {
  -webkit-user-select: text;
  user-select: text;
}

.empty {
  align-self: flex-start;
  margin-left: -12px;
  color: var(--text-subtle);
}

.clash {
  display: flex;
  flex-direction: column;
  gap: 11px;
  padding: 13px 14px;
}

.warn {
  margin: 0;
  line-height: 1.5;
  color: var(--warn-text);
}

.cmp {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 20px;
  max-height: 260px;
  overflow-y: auto;
}

.cmp > div {
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 5px;
}

.k {
  font-size: 12.5px;
  color: var(--text-faint);
}
</style>
