<script setup lang="ts">
// People picked by name or address, as chips in one field, and those that fit what is typed under
// it: a new chat's, a space's, those added to one. An address outside the company is typed whole.
import { onBeforeUnmount, ref, watch } from "vue";

import Icon from "../../components/Icon.vue";
import Spinner from "../../components/Spinner.vue";
import { me, problemOf, problemText } from "../../lib/gchat/store";
import { t } from "../../lib/i18n";
import { composing } from "../../lib/platform";
import { api } from "../../lib/store";
import type { GChatPerson } from "../../lib/types";
import GAva from "./GAva.vue";

const picked = defineModel<GChatPerson[]>({ required: true });
const props = withDefaults(defineProps<{ /** Those already there, not offered. */ there?: string[]; placeholder: string; tall?: boolean }>(), { there: () => [], tall: false });

const field = ref<HTMLInputElement | null>(null);
const query = ref("");
const found = ref<GChatPerson[]>([]);
const at = ref(0);
const busy = ref(false);
const problem = ref("");
let timer: ReturnType<typeof setTimeout> | undefined;
let asked = 0;

async function look(): Promise<void> {
  const mine = ++asked;
  busy.value = true;
  try {
    const came = await api.gchatPeople(query.value);
    if (mine !== asked) return;
    const out = new Set([me.value, ...picked.value.map((person) => person.user), ...props.there]);
    found.value = came.filter((person) => !out.has(person.user));
    at.value = 0;
    problem.value = "";
  } catch (error) {
    if (mine === asked) problem.value = problemText(problemOf(error));
  } finally {
    if (mine === asked) busy.value = false;
  }
}
watch(
  query,
  () => {
    clearTimeout(timer);
    timer = setTimeout(() => void look(), query.value.trim() ? 220 : 0);
  },
  { immediate: true },
);
onBeforeUnmount(() => clearTimeout(timer));

function take(person: GChatPerson | undefined): void {
  if (!person) return;
  picked.value = [...picked.value, person];
  query.value = "";
  found.value = found.value.filter((each) => each.user !== person.user);
  field.value?.focus();
}
function drop(person: GChatPerson): void {
  picked.value = picked.value.filter((each) => each.user !== person.user);
}
function onKey(event: KeyboardEvent): void {
  if (composing(event)) return;
  if (event.key === "ArrowDown" || event.key === "ArrowUp") {
    event.preventDefault();
    at.value = Math.max(0, Math.min(found.value.length - 1, at.value + (event.key === "ArrowDown" ? 1 : -1)));
  } else if (event.key === "Enter" && !event.metaKey && !event.ctrlKey && query.value.trim()) {
    event.preventDefault();
    take(found.value[at.value]);
  } else if (event.key === "Backspace" && !query.value && picked.value.length) {
    picked.value = picked.value.slice(0, -1);
  }
}
defineExpose({ focus: () => field.value?.focus() });
</script>

<template>
  <div class="pp">
    <div class="to" data-h="field" @click="field?.focus()">
      <span v-for="person in picked" :key="person.user" class="tk" data-h="card" data-cut="3">
        <GAva :user="person.user" :size="18" />{{ person.name || person.email }}
        <button type="button" class="x" data-h="btn" data-quiet :aria-label="t('gchat.people.drop', { name: person.name || person.email || '' })" @click.stop="drop(person)"><Icon name="close" :size="9" /></button>
      </span>
      <input ref="field" v-model="query" type="text" spellcheck="false" autocomplete="off" :placeholder="picked.length ? '' : placeholder" :aria-label="placeholder" @keydown="onKey" />
      <Spinner v-if="busy" :size="11" />
    </div>
    <div data-h="list" :class="['ls', { tall }]" role="listbox">
      <div v-for="(person, index) in found" :key="person.user" class="r" data-h="row" role="option" :aria-selected="index === at" :data-on="index === at ? '1' : undefined" @mouseenter="at = index" @click="take(person)">
        <GAva :user="person.user" :size="26" /><span class="tx"><b>{{ person.name || person.email }}</b><small v-if="person.name && person.email">{{ person.email }}</small></span>
      </div>
      <p v-if="problem || (!found.length && !busy && query.trim())" class="none">{{ problem || t("gchat.people.none") }}</p>
    </div>
  </div>
</template>

<style scoped src="../mail/reset.css"></style>
<style scoped>
.pp {
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.to {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 6px;
  min-height: 36px;
  height: auto;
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
  font-size: 13px;
  -webkit-user-select: text;
  user-select: text;
}
.tk {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 26px;
  padding: 0 4px 0 6px;
  font-size: 12.5px;
  color: var(--text-strong);
}
.x {
  width: 18px;
  height: 18px;
  display: grid;
  place-items: center;
  padding: 0;
  color: var(--text-faint);
}
.ls {
  display: flex;
  flex-direction: column;
  gap: 1px;
  max-height: 168px;
  overflow: auto;
}
.ls.tall {
  height: 224px;
  max-height: none;
}
.r {
  flex-shrink: 0;
  display: flex;
  align-items: center;
  gap: 11px;
  height: 40px;
  padding: 0 12px;
  cursor: pointer;
}
.tx {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
}
.tx b {
  font-size: 13px;
  font-weight: 500;
  color: var(--text-strong);
}
.tx small {
  font-size: 11.5px;
  color: var(--text-faint);
}
.none {
  margin: 8px 12px;
  font-size: 12px;
  color: var(--text-faint);
}
</style>
