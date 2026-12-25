<script setup lang="ts">
import { computed } from "vue";

import Icon from "../../../components/Icon.vue";
import KitDate from "../../../components/KitDate.vue";
import KitSelect, { type KitOption } from "../../../components/KitSelect.vue";
import { dueText, priorityKey } from "../../../lib/clickup";
import { dayMoment, isDone, isLate, personName, taskApi, type OpenTask, type TaskChange, type TaskField, type TaskView } from "../../../lib/clickupTask";
import { dayName } from "../../../lib/day";
import { t } from "../../../lib/i18n";

/** The task's status, people, due day, priority, tags, points and custom fields, each written as it
 * is picked. The first four can be taken back for a while (`offerUndo`). */
const props = defineProps<{ open: OpenTask; task: TaskView }>();

const choices = computed(() => props.open.choices.value);
const me = computed(() => choices.value?.me);
const NONE = "none";

function change(what: TaskChange, guess: (task: TaskView) => TaskView): void {
  const id = props.task.id;
  void props.open.run(() => taskApi.change(id, what), { guess });
}

/* ---------- status ---------- */

const statuses = computed<KitOption[]>(() => (choices.value?.statuses ?? [props.task.status]).map((status) => ({ value: status.name, label: status.name })));

function setStatus(to: string, undoable = true): void {
  const was = props.task.status.name;
  const kind = choices.value?.statuses.find((status) => status.name === to)?.kind ?? props.task.status.kind;
  change({ kind: "status", to }, (task) => ({ ...task, status: { name: to, kind } }));
  if (undoable) props.open.offerUndo(t("clickup.task.undo.status", { status: to }), () => setStatus(was, false));
}

/* ---------- people ---------- */

/** Those it has first, then the list's others; a pick puts one on or takes one off. */
const people = computed<KitOption[]>(() => {
  const has = new Set(props.task.people.map((person) => person.id));
  const others = (choices.value?.people ?? []).filter((person) => !has.has(person.id)).sort((a, b) => Number(b.id === me.value) - Number(a.id === me.value));
  return [...props.task.people, ...others].map((person) => ({
    value: String(person.id),
    label: personName(person, me.value),
    ...(has.has(person.id) ? { detail: t("clickup.task.assigned") } : {}),
  }));
});
const assigned = computed(() => props.task.people.map((person) => personName(person, me.value)).join(", ") || t("clickup.task.nobody"));

function togglePerson(value: string, undoable = true): void {
  const id = Number(value);
  const person = [...props.task.people, ...(choices.value?.people ?? [])].find((known) => known.id === id);
  if (!person) return;
  const on = !props.task.people.some((known) => known.id === id);
  change({ kind: "people", add: on ? [id] : [], rem: on ? [] : [id] }, (task) => ({ ...task, people: on ? [...task.people, person] : task.people.filter((known) => known.id !== id) }));
  if (undoable) props.open.offerUndo(t(on ? "clickup.task.undo.on" : "clickup.task.undo.off", { who: personName(person, me.value) }), () => togglePerson(value, false));
}

/* ---------- due, priority, points ---------- */

const due = computed(() => (props.task.due ? dayName(props.task.due) : null));

function setDue(day: string | null, undoable = true): void {
  const was = due.value;
  const to = day ? dayMoment(day) : null;
  change({ kind: "due", to }, (task) => ({ ...task, due: to }));
  if (undoable) props.open.offerUndo(to ? t("clickup.task.undo.due", { day: dueText(to) }) : t("clickup.task.undo.noDue"), () => setDue(was, false));
}

const priorities = computed<KitOption[]>(() => [
  ...[1, 2, 3, 4].map((value) => ({ value: String(value), label: t(priorityKey(value)!) })),
  { value: NONE, label: t("clickup.task.noPriority"), quiet: true },
]);

function setPriority(value: string, undoable = true): void {
  const was = props.task.priority ? String(props.task.priority) : NONE;
  const to = value === NONE ? null : Number(value);
  change({ kind: "priority", to }, (task) => ({ ...task, priority: to }));
  if (undoable) props.open.offerUndo(to ? t("clickup.task.undo.priority", { priority: t(priorityKey(to)!) }) : t("clickup.task.undo.noPriority"), () => setPriority(was, false));
}

/** Story points as teams give them, with the one it has. */
const points = computed<KitOption[]>(() => {
  const known = new Set([1, 2, 3, 5, 8, 13, 21, ...(props.task.points === null ? [] : [props.task.points])]);
  return [...[...known].sort((a, b) => a - b).map((value) => ({ value: String(value), label: String(value) })), { value: NONE, label: t("clickup.task.noPoints"), quiet: true }];
});

function setPoints(value: string): void {
  const to = value === NONE ? null : Number(value);
  change({ kind: "points", to }, (task) => ({ ...task, points: to }));
}

/* ---------- tags ---------- */

const tagsLeft = computed<KitOption[]>(() => (choices.value?.tags ?? []).filter((tag) => !props.task.tags.includes(tag)).map((tag) => ({ value: tag, label: tag })));

function setTag(name: string, on: boolean): void {
  change({ kind: "tag", name, on }, (task) => ({ ...task, tags: on ? [...task.tags, name] : task.tags.filter((tag) => tag !== name) }));
}

/* ---------- custom fields ---------- */

function setField(field: TaskField, to: unknown): void {
  change({ kind: "field", id: field.id, to }, (task) => ({ ...task, fields: task.fields.map((known) => (known.id === field.id ? { ...known, value: to } : known)) }));
}

function fieldWords(field: TaskField): string {
  return field.value === null || field.value === undefined ? "" : String(field.value);
}

/** Written as the box is left (or ↵ in one line) and only when it changed. */
function leaveField(event: Event, field: TaskField): void {
  const text = (event.target as HTMLInputElement).value.trim();
  if (text !== fieldWords(field).trim()) setField(field, text || null);
}

function fieldOptions(field: TaskField): KitOption[] {
  return [...field.options.map((option) => ({ value: option.id, label: option.name })), { value: NONE, label: t("clickup.task.noValue"), quiet: true }];
}

const fieldDay = (field: TaskField): string | null => (Number(field.value) ? dayName(Number(field.value)) : null);
const blur = (event: Event): void => (event.target as HTMLElement).blur();
</script>

<template>
  <div class="props">
    <span class="k">{{ t("clickup.status") }}</span>
    <KitSelect class="sel" :label="t('clickup.status')" :options="statuses" :value="task.status.name" :shown="{ label: task.status.name }" @pick="setStatus($event)" />
    <span class="k">{{ t("clickup.task.people") }}</span>
    <KitSelect
      class="sel"
      :label="t('clickup.task.people')"
      :options="people"
      value="people"
      :shown="{ label: assigned }"
      :title="assigned"
      :search="people.length > 8 ? t('clickup.task.findPerson') : undefined"
      :no-match="(query) => t('switcher.noMatch', { query })"
      :empty="t('clickup.task.noPeople')"
      @pick="togglePerson($event)"
    />
    <span class="k">{{ t("clickup.due") }}</span>
    <KitDate class="sel" :label="t('clickup.due')" :value="due" :shown="task.due ? dueText(task.due) : t('kitDate.none')" :warm="isLate(task.due) && !isDone(task.status)" @pick="setDue($event)" />
    <span class="k">{{ t("clickup.priority") }}</span>
    <KitSelect class="sel" :label="t('clickup.priority')" :options="priorities" :value="task.priority ? String(task.priority) : NONE" @pick="setPriority($event)" />

    <span class="k">{{ t("clickup.task.tags") }}</span>
    <span class="tags">
      <button v-for="tag in task.tags" :key="tag" type="button" data-h="btn" class="tag" :aria-label="t('clickup.task.tagOff', { tag })" @click="setTag(tag, false)">{{ tag }}<Icon name="close" :size="9" /></button>
      <KitSelect
        v-if="tagsLeft.length"
        :label="t('clickup.task.tagAdd')"
        :options="tagsLeft"
        :value="null"
        :action="{ label: t('clickup.task.tagAdd'), icon: 'plus' }"
        :search="tagsLeft.length > 8 ? t('clickup.task.findTag') : undefined"
        :no-match="(query) => t('switcher.noMatch', { query })"
        @pick="setTag($event, true)"
      />
      <span v-else-if="!task.tags.length" class="none">{{ t("clickup.task.noTags") }}</span>
    </span>
    <span class="k">{{ t("clickup.task.points") }}</span>
    <KitSelect class="sel" :label="t('clickup.task.points')" :options="points" :value="task.points === null ? NONE : String(task.points)" @pick="setPoints" />

    <template v-for="field in task.fields" :key="field.id">
      <span class="k" :title="field.name">{{ field.name }}</span>
      <span v-if="!field.edit" class="said" :title="fieldWords(field)">{{ fieldWords(field) }}</span>
      <KitSelect
        v-else-if="field.kind === 'drop_down'"
        class="sel"
        :label="field.name"
        :options="fieldOptions(field)"
        :value="fieldWords(field) || NONE"
        :search="field.options.length > 10 ? t('clickup.task.findValue') : undefined"
        :no-match="(query) => t('switcher.noMatch', { query })"
        @pick="setField(field, $event === NONE ? null : $event)"
      />
      <span v-else-if="field.kind === 'checkbox'" class="box"><input type="checkbox" data-h="check" :aria-label="field.name" :checked="field.value === true || field.value === 'true'" @change="setField(field, ($event.target as HTMLInputElement).checked)" /></span>
      <KitDate v-else-if="field.kind === 'date'" class="sel" :label="field.name" :value="fieldDay(field)" :shown="fieldDay(field) ? dueText(Number(field.value)) : t('kitDate.none')" @pick="setField(field, $event ? dayMoment($event) : null)" />
      <textarea v-else-if="field.kind === 'text' && fieldWords(field).includes('\n')" data-h="field" class="txt long" rows="3" :aria-label="field.name" :value="fieldWords(field)" @change="leaveField($event, field)" />
      <input v-else data-h="field" class="txt" :aria-label="field.name" :value="fieldWords(field)" spellcheck="false" autocomplete="off" @change="leaveField($event, field)" @keydown.enter.prevent="blur" />
    </template>
  </div>
</template>

<style scoped src="../reset.css"></style>
<style scoped>
.props {
  display: grid;
  grid-template-columns: 64px minmax(0, 1fr) 64px minmax(0, 1fr);
  gap: 8px 12px;
  align-items: center;
}

.k {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 12.5px;
  color: var(--text-faint);
}

.sel {
  width: 100%;
  min-width: 0;
}

.tags {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
  min-height: 28px;
}

.tag {
  height: 24px;
  max-width: 100%;
  padding: 0 8px;
  display: inline-flex;
  align-items: center;
  gap: 6px;
  font-size: 12px;
  color: var(--soft);
}

.none,
.said {
  font-size: 12.5px;
  color: var(--text-muted);
}

.said {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: var(--text-soft);
  -webkit-user-select: text;
  user-select: text;
}

.box {
  display: inline-flex;
  align-items: center;
  height: 28px;
}

.box input {
  margin: 0;
}

.txt {
  width: 100%;
  min-width: 0;
  height: 28px;
  padding: 0 10px;
  font: inherit;
  font-size: 12.5px;
  color: var(--ink);
  outline: none;
  -webkit-user-select: text;
  user-select: text;
}

.txt.long {
  height: auto;
  padding: 6px 10px;
  line-height: 1.5;
  resize: vertical;
}
</style>
