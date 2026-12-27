<script setup lang="ts">
// The chats agents reach and what they may do there. In Settings › Integrations › Google Chat each
// chat once: its word for every project, and under it the projects that have one of their own. In a
// project's own settings (`path`) the chats that project's agents reach, those of every project
// among them: another choice made there is that project's own. New ones are bound on a dialog
// (`GoogleChatBindDialog.vue`).
import { computed, ref } from "vue";

import Icon from "../../components/Icon.vue";
import KitSelect from "../../components/KitSelect.vue";
import { problemOf, problemText, side, view } from "../../lib/gchat/store";
import { t } from "../../lib/i18n";
import { api, snapshot } from "../../lib/store";
import type { GChatBound, GChatRight, GChatRow } from "../../lib/types";
import GAva from "../gchat/GAva.vue";
import GoogleChatBindDialog from "./GoogleChatBindDialog.vue";

const props = defineProps<{ path?: string }>();

/** Every project, as the core names it (`bonds.rs`, `EVERYWHERE`). */
const ALL = "*";
const RIGHTS: GChatRight[] = ["none", "read", "ask", "send"];
const rights = computed(() => RIGHTS.map((value) => ({ value, label: t(`gchat.right.${value}`), hint: t(`gchat.right.${value}.hint`) })));
const every = computed(() => view.value?.bound ?? []);
const byName = (a: GChatBound, b: GChatBound): number => a.name.localeCompare(b.name) || a.space.localeCompare(b.space);
const rowOf = (space: string): GChatRow | null => side.value.rows.find((row) => row.space === space) ?? null;

type Group = { space: string; name: string; all: boolean; bonds: GChatBound[] };
/** Each chat with its bonds, the one for every project first. */
const groups = computed<Group[]>(() => {
  const out = new Map<string, Group>();
  for (const each of [...every.value].sort(byName)) {
    const group = out.get(each.space) ?? { space: each.space, name: each.name, all: false, bonds: [] };
    if (each.path === ALL) {
      group.all = true;
      group.bonds.unshift(each);
    } else group.bonds.push(each);
    out.set(each.space, group);
  }
  return [...out.values()];
});
/** What holds for the one project: its own word on a chat, else that for every project. */
const holds = computed(() => {
  const own = every.value.filter((each) => each.path === props.path);
  return [...own, ...every.value.filter((each) => each.path === ALL && !own.some((mine) => mine.space === each.space))].sort(byName);
});
const forAll = (space: string): boolean => every.value.some((each) => each.space === space && each.path === ALL);
const scope = (each: GChatBound): string => (each.path === ALL ? t("board.allProjects") : each.project);

const error = ref("");
async function put(act: () => Promise<typeof view.value>): Promise<boolean> {
  error.value = "";
  try {
    view.value = await act();
    return true;
  } catch (reason) {
    error.value = problemText(problemOf(reason));
    return false;
  }
}
const change = (space: string, path: string, agents: string): Promise<boolean> => put(() => api.gchatBind(space, path, agents as GChatRight));
/** Bound to one more project: with what the chat lets every project's agents do, so that nothing
 * widens before the user picks. */
const also = (group: Group, path: string): Promise<boolean> => change(group.space, path, (group.all && group.bonds[0]?.agents) || "ask");
const drop = (each: GChatBound): Promise<boolean> => put(() => api.gchatUnbind(each.space, each.path));
const dropTitle = (each: GChatBound): string => t(each.path !== ALL && forAll(each.space) ? "gchat.reach.back" : "gchat.settings.unbind");

const projects = computed(() => (snapshot.value?.projects ?? []).map((project) => ({ value: project.path, label: project.name })));
const everyProject = computed(() => ({ value: ALL, label: t("board.allProjects") }));
/** Where a chat isn't bound yet. */
const places = (group: Group): { value: string; label: string }[] => [...(group.all ? [] : [everyProject.value]), ...projects.value.filter((project) => !group.bonds.some((each) => each.path === project.value))];

const adding = ref(false);
</script>

<template>
  <div v-if="path && holds.length" class="rows" role="group" :aria-label="t('gchat.settings.bound')">
    <div v-for="each in holds" :key="each.space" class="row slim" data-h="row">
      <GAva :row="rowOf(each.space)" :size="24" />
      <span class="name">{{ each.name }}<small v-if="forAll(each.space)" class="hint">{{ t(each.path === ALL ? "board.allProjects" : "gchat.reach.own") }}</small></span>
      <KitSelect class="nsel" :options="rights" :value="each.agents" :label="`${each.name}: ${t('gchat.right.title')}`" align="end" @pick="change(each.space, path, $event)" />
      <button v-if="each.path !== ALL" type="button" data-h="btn" data-quiet class="x" :title="dropTitle(each)" :aria-label="`${each.name}: ${dropTitle(each)}`" @click="drop(each)"><Icon name="close" :size="12" /></button>
      <small class="hint">{{ t(`gchat.right.${each.agents}.hint`) }}</small>
    </div>
  </div>
  <div v-else-if="!path && groups.length" class="rows">
    <div v-for="group in groups" :key="group.space" class="chat" role="group" :aria-label="group.name">
      <div v-for="(each, at) in group.bonds" :key="each.path" :class="['row', { under: at > 0 }]" data-h="row">
        <GAva v-if="!at" :row="rowOf(group.space)" :size="24" />
        <span class="name"><template v-if="!at">{{ group.name }}<small class="hint">{{ scope(each) }}</small></template><template v-else>{{ scope(each) }}</template></span>
        <KitSelect v-if="!at && places(group).length" :options="places(group)" :value="null" :label="`${group.name}: ${t(group.all ? 'gchat.reach.except' : 'gchat.info.bind')}`" :title="t(group.all ? 'gchat.reach.except' : 'gchat.info.bind')" :action="{ label: '', icon: 'plus' }" :search="t('gchat.info.findProject')" align="end" @pick="also(group, $event)" />
        <KitSelect class="nsel" :options="rights" :value="each.agents" :label="`${group.name}, ${scope(each)}: ${t('gchat.right.title')}`" align="end" @pick="change(group.space, each.path, $event)" />
        <button type="button" data-h="btn" data-quiet class="x" :title="dropTitle(each)" :aria-label="`${group.name}, ${scope(each)}: ${dropTitle(each)}`" @click="drop(each)"><Icon name="close" :size="12" /></button>
      </div>
    </div>
  </div>
  <p v-else class="none">{{ t("gchat.settings.noBound") }}</p>
  <div class="buttons"><button type="button" data-h="btn" class="control" :disabled="!side.rows.length" @click="adding = true"><Icon name="plus" :size="12" />{{ t("gchat.settings.bind") }}</button></div>
  <p v-if="error" class="error" role="alert">{{ error }}</p>
  <GoogleChatBindDialog v-if="adding" :path="path" :all="ALL" :rights="rights" @close="adding = false" />
</template>

<style scoped src="./settings.css"></style>
<style scoped>
.row {
  gap: 12px;
}
/* In a project's own settings the column is narrow: what its agents may do stands under its name. */
.row.slim {
  flex-wrap: wrap;
  height: auto;
  row-gap: 8px;
  padding-block: 8px;
}
.slim .name {
  flex: 1;
}
.slim .nsel,
.slim > .hint {
  order: 1;
  width: calc(100% - 36px);
  margin-left: 36px;
}
/* A project with its own word stands under its chat, level with the chat's name. */
.row.under {
  min-height: 36px;
  padding-block: 4px;
  padding-left: 36px;
  color: var(--text-muted);
}
.under .name {
  color: inherit;
}
.name .hint {
  display: block;
  margin-top: 1px;
}
.hint {
  font-size: 11.5px;
  color: var(--text-muted);
}
.nsel {
  width: 190px;
  flex-shrink: 0;
}
.x {
  width: 26px;
  height: 26px;
  flex-shrink: 0;
  display: grid;
  place-items: center;
  padding: 0;
  color: var(--text-muted);
}
.buttons {
  margin-top: 10px;
}
.control {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  white-space: nowrap;
}
.none {
  margin: 6px 0 0;
  font-size: 12px;
  color: var(--text-muted);
}
.error {
  margin: 8px 0 0;
  font-size: 12px;
}
</style>
