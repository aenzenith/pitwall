<script setup lang="ts">
// Chats bound to a project, or to every one, on a dialog of their own: the chats picked, as many as
// the user wants, as chips in one field with those that fit what is typed under it, where they are
// bound and what the agents may do in them. Opened from a project's own settings (`path`), it binds
// them to that project.
import { computed, onMounted, ref, watch } from "vue";

import Icon from "../../components/Icon.vue";
import KitSelect from "../../components/KitSelect.vue";
import Spinner from "../../components/Spinner.vue";
import { useBackdropClose } from "../../lib/dialog";
import { useReturnFocus } from "../../lib/dialogFocus";
import { problemOf, problemText, side, view } from "../../lib/gchat/store";
import { t } from "../../lib/i18n";
import { composing } from "../../lib/platform";
import { api, snapshot } from "../../lib/store";
import type { GChatRight, GChatRow } from "../../lib/types";
import GAva from "../gchat/GAva.vue";

const props = defineProps<{ path?: string; /** Every project, as the core names it. */ all: string; rights: { value: string; label: string; hint: string }[] }>();
const emit = defineEmits<{ close: [] }>();

const dialog = ref<HTMLDialogElement | null>(null);
const backdrop = useBackdropClose(dialog);
useReturnFocus();
const field = ref<HTMLInputElement | null>(null);

const chosen = ref<string[]>([]);
const where = ref(props.path ?? props.all);
const right = ref<GChatRight>("ask");
const busy = ref(false);
const problem = ref("");

const places = computed(() => [{ value: props.all, label: t("board.allProjects") }, ...(snapshot.value?.projects ?? []).map((project) => ({ value: project.path, label: project.name }))]);
/** Not bound there yet: in a project's own settings, one that reaches it as every project's does
 * is listed there already. */
const isNew = (space: string): boolean => !(view.value?.bound ?? []).some((each) => each.space === space && (each.path === where.value || (!!props.path && each.path === props.all)));
const open = computed(() => side.value.rows.filter((row) => row.kind !== "app" && isNew(row.space)));
const picked = computed(() => chosen.value.map((space) => side.value.rows.find((row) => row.space === space)).filter((row): row is GChatRow => !!row));

const query = ref("");
const at = ref(0);
const found = computed(() => {
  const word = query.value.trim().toLocaleLowerCase();
  return open.value.filter((row) => !chosen.value.includes(row.space) && (!word || row.title.toLocaleLowerCase().includes(word)));
});
watch(query, () => (at.value = 0));

function take(row: GChatRow | undefined): void {
  if (!row || busy.value) return;
  chosen.value = [...chosen.value, row.space];
  query.value = "";
  at.value = 0;
  field.value?.focus();
}
function drop(space: string): void {
  chosen.value = chosen.value.filter((each) => each !== space);
  field.value?.focus();
}
function place(path: string): void {
  where.value = path;
  chosen.value = chosen.value.filter(isNew);
}
function onKey(event: KeyboardEvent): void {
  if (composing(event)) return;
  if (event.key === "ArrowDown" || event.key === "ArrowUp") {
    event.preventDefault();
    at.value = Math.max(0, Math.min(found.value.length - 1, at.value + (event.key === "ArrowDown" ? 1 : -1)));
    document.getElementById(`gchat-bind-${at.value}`)?.scrollIntoView({ block: "nearest" });
  } else if (event.key === "Enter" && !event.metaKey && !event.ctrlKey) {
    event.preventDefault();
    take(found.value[at.value]);
  } else if (event.key === "Backspace" && !query.value && chosen.value.length) {
    chosen.value = chosen.value.slice(0, -1);
  }
}

async function bind(): Promise<void> {
  if (busy.value || !chosen.value.length) return;
  busy.value = true;
  problem.value = "";
  try {
    // One that isn't taken stays picked, with why under it.
    for (const space of [...chosen.value]) {
      view.value = await api.gchatBind(space, where.value, right.value);
      chosen.value = chosen.value.filter((each) => each !== space);
    }
    dialog.value?.close();
  } catch (reason) {
    problem.value = problemText(problemOf(reason));
  } finally {
    busy.value = false;
  }
}

onMounted(() => {
  dialog.value?.showModal();
  field.value?.focus();
});
</script>

<template>
  <dialog
    ref="dialog"
    data-h="pane"
    data-hroot="dialog"
    data-modal
    data-z="84"
    class="dlg"
    :aria-label="t('gchat.settings.bind')"
    @close="emit('close')"
    @cancel="busy && $event.preventDefault()"
    @pointerdown="backdrop.down"
    @click="!busy && backdrop.click($event)"
    @keydown.enter.meta.prevent="bind"
    @keydown.enter.ctrl.prevent="bind"
  >
    <h2>{{ t("gchat.settings.bind") }}</h2>
    <div class="chats">
      <div class="to" data-h="field" @click="field?.focus()">
        <span v-for="row in picked" :key="row.space" class="tk" data-h="card" data-cut="3">
          <GAva :row="row" :size="18" /><span class="tn">{{ row.title }}</span>
          <button type="button" class="x" data-h="btn" data-quiet :disabled="busy" :aria-label="t('gchat.people.drop', { name: row.title })" @click.stop="drop(row.space)"><Icon name="close" :size="9" /></button>
        </span>
        <input ref="field" v-model="query" type="text" spellcheck="false" autocomplete="off" role="combobox" aria-expanded="true" aria-controls="gchat-bind-list" :aria-activedescendant="found.length ? `gchat-bind-${at}` : undefined" :disabled="busy" :placeholder="chosen.length ? '' : t('gchat.search.findChat')" :aria-label="t('gchat.search.findChat')" @keydown="onKey" />
      </div>
      <div id="gchat-bind-list" data-h="list" class="ls" role="listbox" :aria-label="t('gchat.search.findChat')">
        <div v-for="(row, index) in found" :id="`gchat-bind-${index}`" :key="row.space" class="r" data-h="row" role="option" :aria-selected="index === at" :data-on="index === at ? '1' : undefined" @mousemove="at = index" @click="take(row)"><GAva :row="row" :size="24" /><span class="tn">{{ row.title }}</span></div>
        <p v-if="!found.length && (query.trim() || !chosen.length)" class="none">{{ t("gchat.search.noChat") }}</p>
      </div>
    </div>
    <div class="two">
      <div v-if="!path" class="f"><span>{{ t("gchat.card.project") }}</span><KitSelect :options="places" :value="where" :label="t('gchat.card.project')" :search="t('gchat.info.findProject')" @pick="place" /></div>
      <div class="f"><span>{{ t("gchat.right.title") }}</span><KitSelect :options="rights" :value="right" :label="t('gchat.right.title')" align="end" @pick="right = $event as GChatRight" /></div>
    </div>
    <p class="hint">{{ t(`gchat.right.${right}.hint`) }}</p>
    <p v-if="problem" class="error" role="alert">{{ problem }}</p>
    <div class="ends">
      <button type="button" data-h="btn" class="control" :disabled="busy" @click="dialog?.close()">{{ t("common.cancel") }}</button>
      <button type="button" data-h="btn" data-primary class="control primary" :disabled="busy || !chosen.length" :aria-busy="busy" @click="bind"><Spinner v-if="busy" :size="11" />{{ t("gchat.settings.bindDo") }}</button>
    </div>
  </dialog>
</template>

<style scoped src="../dialog.css"></style>
<style scoped src="../mail/reset.css"></style>
<style scoped>
.dlg {
  width: 500px;
  max-width: calc(100vw - 32px);
  margin: auto;
  padding: 20px 22px 17px;
  color: var(--text);
  font-size: 13px;
  overflow: visible;
}
.dlg[open] {
  display: flex;
  flex-direction: column;
  gap: 12px;
}
.dlg:focus-visible {
  outline: none;
}
h2 {
  margin: 0;
  font-size: 15px;
  font-weight: 600;
  color: var(--text-strong);
}
/* The field grows into the list's room as chats are picked, so that the dialog keeps its size. */
.chats {
  height: 272px;
  display: flex;
  flex-direction: column;
  gap: 12px;
}
.to {
  flex-shrink: 0;
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 6px;
  height: auto;
  min-height: 36px;
  max-height: 104px;
  overflow-y: auto;
  padding: 5px 10px;
  cursor: text;
}
.to input {
  flex: 1;
  min-width: 120px;
  height: 24px;
  border: 0;
  outline: 0;
  background: transparent;
  color: var(--text);
  font: inherit;
  -webkit-user-select: text;
  user-select: text;
}
.tk {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  max-width: 220px;
  height: 26px;
  padding: 0 4px 0 6px;
  font-size: 12.5px;
  color: var(--text-strong);
}
.tn {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.x {
  width: 18px;
  height: 18px;
  flex-shrink: 0;
  display: grid;
  place-items: center;
  padding: 0;
  color: var(--text-faint);
}
.ls {
  flex: 1;
  min-height: 0;
  display: flex;
  flex-direction: column;
  gap: 1px;
  overflow: auto;
}
.r {
  flex-shrink: 0;
  display: flex;
  align-items: center;
  gap: 11px;
  height: 36px;
  padding: 0 12px;
  cursor: pointer;
}
.none {
  margin: 8px 12px;
  font-size: 12px;
  color: var(--text-faint);
}
.two {
  display: flex;
  gap: 12px;
}
.f {
  flex: 1 1 0;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 6px;
  font-size: 12px;
  color: var(--text-soft);
}
.hint,
.error {
  margin: 0;
  font-size: 12px;
  line-height: 1.5;
}
.hint {
  color: var(--text-muted);
}
.error {
  color: var(--bad-text);
}
.ends {
  display: flex;
  justify-content: flex-end;
  gap: 8px;
}
.control {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  white-space: nowrap;
}
</style>
