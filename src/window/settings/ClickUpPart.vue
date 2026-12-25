<script setup lang="ts">
import { computed, onMounted, ref, watch } from "vue";

import Icon from "../../components/Icon.vue";
import KitSelect, { type KitOption } from "../../components/KitSelect.vue";
import Spinner from "../../components/Spinner.vue";
import {
  CLICKUP_COLUMNS,
  CLICKUP_SITE,
  clickup,
  clickupBindAsked,
  clickupConnecting,
  clickupOn,
  clickupReady,
  clickupView,
  failureText,
  forgetClickUpLists,
  listPath,
  loadClickUpView,
  readClickUpLists,
  teamClickUp,
  teamOf,
} from "../../lib/clickup";
import { t } from "../../lib/i18n";
import { projectSettings } from "../../lib/projectSettings";
import { api, snapshot } from "../../lib/store";
import ClickUpMark from "./ClickUpMark.vue";
import ClickUpProject from "./ClickUpProject.vue";

/**
 * Settings › Integrations › ClickUp, the picked integration's part (as an agent's part on the
 * Agents tab): its head, then the account's token, then the teams and projects bound to a list, a
 * row each with where its list is and the statuses its columns write (a team's, with the projects
 * that work with its list: those without one of their own), opening its own choices over Settings
 * (ClickUpProject), and "Bind" by the section's name for a team or a project bound to none. The
 * token is typed here and never comes back: the core shows its head only. Everything goes to the
 * core by ClickUp's own commands (lib/clickup) and the project's own settings, never with
 * Settings' form. The token's lists are read as this shows (`seen`), so that a project's pick has
 * them at hand, and kept until Settings closes.
 */
const props = withDefaults(defineProps<{ seen?: boolean }>(), { seen: true });

const token = ref("");
const error = ref("");
/** "Change token": the token's field again, over the one kept. */
const changing = ref(false);

const on = computed(() => clickupOn(snapshot.value));
const connected = computed(() => !!clickupView.value?.connected);
const refused = computed(() => !!snapshot.value?.clickup?.refused);

/** `empty`: no token yet (or one being changed); `checking`: ClickUp is asked; `off`: turned off by
 * the user; `bad`: ClickUp turned the token down; `ok`. */
const state = computed(() => {
  if (clickupConnecting.value) return "checking";
  if (!connected.value || changing.value) return "empty";
  if (!on.value) return "off";
  return refused.value ? "bad" : "ok";
});

const headLine = computed(() => {
  const view = clickupView.value;
  if (state.value === "empty" || state.value === "checking" || !view) return t("clickup.state.none");
  const user = view.user ?? "";
  if (state.value === "off") return [t("clickup.state.off"), user].filter(Boolean).join(" · ");
  return [user, view.teams.join(", ")].filter(Boolean).join(" · ");
});

/** ClickUp can be asked (on, a token kept): a project's choices open and one can be bound. */
const ready = computed(() => clickupReady(snapshot.value));

/** "Tell me of new comments" on the tasks of the board's cards. */
const news = computed(() => snapshot.value?.settings.integrations?.clickup?.news === true);

function setNews(event: Event): void {
  void clickup.setNews((event.target as HTMLInputElement).checked);
}

/** The lists, read ahead while this shows and ClickUp can be asked: once read, they stand until
 * Settings closes. A failure is told by the project's pick, which asks again. */
function readAhead(): void {
  if (props.seen && ready.value) readClickUpLists().catch(() => undefined);
}
watch(() => props.seen && ready.value, readAhead, { immediate: true });
/** A team's value where a project's path would be (a path never begins so). */
const TEAM = "team:";
/** Whose choices are open over Settings, bound to a list or being bound: a project's path, or a
 * team's id after `TEAM`. */
const open = ref<string | null>(null);
const openProject = computed(() => (open.value && !open.value.startsWith(TEAM) ? snapshot.value?.projects.find((project) => project.path === open.value) : undefined));
const openTeam = computed(() => (open.value?.startsWith(TEAM) ? teams.value.find((team) => TEAM + team.id === open.value) : undefined));

/** The teams that have projects: one can be bound for all of them at once. */
const teams = computed(() => (snapshot.value?.settings.teams ?? []).filter((team) => team.projects.length));
/** The listed projects by path, for a team's members. */
const byPath = computed(() => new Map((snapshot.value?.projects ?? []).map((project) => [project.path, project])));

/** The columns' statuses, in the board's order ("—": none). */
function flowOf(statuses: Partial<Record<(typeof CLICKUP_COLUMNS)[number], string>>): string {
  return CLICKUP_COLUMNS.map((column) => statuses[column] || "—").join("  ›  ");
}

/** Where a list is, a folder's current sprint said as such. */
function placeOf(bound: { space: string; folder?: string | null; name: string; sprint?: string | null }): string {
  return bound.sprint ? listPath({ ...bound, name: t("clickup.currentSprint") }) : listPath(bound);
}

/** The teams bound to a list: where it is, its statuses, and the projects that work with it (those
 * of the team without a list of their own). */
const teamRows = computed(() =>
  teams.value.flatMap((team) => {
    const bound = teamClickUp(team);
    if (!bound) return [];
    const following = team.projects.flatMap((path) => {
      const project = byPath.value.get(path);
      return project && !projectSettings(project).clickup ? [project.name] : [];
    });
    return [{ team, list: placeOf(bound), flow: flowOf(bound.statuses), members: following.length ? following.join(" · ") : t("clickup.teamNoneFollow") }];
  }),
);

/** The listed projects bound to a list of their own, by name: where their list is, and the status
 * each of the board's columns writes ("—": none). */
const rows = computed(() =>
  (snapshot.value?.projects ?? []).flatMap((project) => {
    const bound = projectSettings(project).clickup;
    return bound ? [{ project, list: placeOf(bound), flow: flowOf(bound.statuses) }] : [];
  }),
);
/** "Bind"'s menu, searched as the board's project picker is: the teams bound to none, then the
 * projects with no list of their own (one that works with its team's says so). Under headings only
 * once there are teams to offer. */
const unboundOptions = computed<KitOption[]>(() => {
  const free = teams.value.filter((team) => !teamClickUp(team));
  const group = free.length ? t("common.projects") : undefined;
  const projects = (snapshot.value?.projects ?? []).flatMap((project): KitOption[] => {
    if (projectSettings(project).clickup) return [];
    const team = teamOf(snapshot.value, project.path);
    const detail = team && teamClickUp(team) ? t("clickup.teamListDetail", { team: team.name }) : undefined;
    return [{ value: project.path, label: project.name, detail, group }];
  });
  return [...free.map((team): KitOption => ({ value: TEAM + team.id, label: team.name, group: t("team.section"), icon: "users" })), ...projects];
});
/** "Bind"'s words: a team or a project, once a team can be bound. */
const teamsOffered = computed(() => unboundOptions.value.some((option) => option.value.startsWith(TEAM)));
const bindLabel = computed(() => (teamsOffered.value ? t("clickup.bindTeamOrProject") : t("clickup.bindProject")));
/** Its search's words: teams too, once there are teams to offer. */
const bindSearch = computed(() => (teamsOffered.value ? t("clickup.searchBind") : t("common.searchProjects")));
/** Nothing bound yet: no team, no project. */
const noneBound = computed(() => !rows.value.length && !teamRows.value.length);

onMounted(() => {
  void loadClickUpView();
  // The board's picker asked for its project: it opens here, ready to be bound.
  const asked = clickupBindAsked.value;
  clickupBindAsked.value = null;
  if (asked && snapshot.value?.projects.some((project) => project.path === asked)) open.value = asked;
});
// A token taken or turned down elsewhere (a request of the board's): the view follows. Each value
// watched alone: a getter that made an array anew would answer every snapshot, and the lists read
// would go with each one.
watch([() => snapshot.value?.clickup?.connected, () => snapshot.value?.clickup?.refused], () => {
  forgetClickUpLists();
  readAhead();
  void loadClickUpView();
});

async function connect(): Promise<void> {
  const typed = token.value.trim();
  if (!typed || clickupConnecting.value) return;
  error.value = "";
  clickupConnecting.value = true;
  try {
    clickupView.value = await clickup.connect(typed);
    forgetClickUpLists();
    readAhead();
    token.value = "";
    changing.value = false;
  } catch (reason) {
    error.value = failureText(reason);
  } finally {
    clickupConnecting.value = false;
  }
}

async function disconnect(): Promise<void> {
  error.value = "";
  try {
    clickupView.value = await clickup.disconnect();
    forgetClickUpLists();
  } catch (reason) {
    error.value = String(reason);
  }
}

function change(): void {
  error.value = "";
  token.value = "";
  changing.value = true;
}

function cancelChange(): void {
  error.value = "";
  token.value = "";
  changing.value = false;
}
</script>

<template>
  <div :class="['agent-head', { faded: state === 'off' }]">
    <span class="head-mark"><ClickUpMark :size="26" :stroke="2.1" /></span>
    <span class="head-text">
      <span class="agent-name">{{ t("clickup.name") }}</span>
      <span class="agent-line">{{ headLine }}</span>
    </span>
  </div>

  <!-- No token yet: the token, and where it is found. -->
  <template v-if="state === 'empty' || state === 'checking'">
    <div class="hook stack">
      <span class="hook-title">{{ t("clickup.token") }}</span>
      <small>{{ t("clickup.tokenHint") }}</small>
      <form class="token" @submit.prevent="connect">
        <input v-model="token" data-h="field" class="mono" type="password" spellcheck="false" autocomplete="off" placeholder="pk_…" :aria-label="t('clickup.token')" :readonly="state === 'checking'" />
        <button type="submit" data-h="btn" class="control" :disabled="state === 'checking' || !token.trim()">
          <span :class="{ hidden: state === 'checking' }">{{ t("clickup.connect") }}</span>
          <Spinner v-if="state === 'checking'" :size="12" class="spin" />
        </button>
        <button v-if="changing" type="button" data-h="btn" class="control" :disabled="state === 'checking'" @click="cancelChange">
          {{ t("common.cancel") }}
        </button>
        <button v-else type="button" data-h="btn" class="control" @click="api.openUrl(CLICKUP_SITE)"><Icon name="arrow-up-right" :size="12" />{{ t("clickup.openSite") }}</button>
      </form>
    </div>
  </template>

  <!-- Off by the user's word: nothing is read or written; the cards keep their tasks. -->
  <template v-else-if="state === 'off'">
    <div class="hook stack">
      <span class="hook-title">{{ t("clickup.offTitle") }}</span>
      <small>{{ t("clickup.offBody") }}</small>
    </div>
  </template>

  <template v-else>
    <div class="hook">
      <div class="hook-text">
        <span class="hook-title">{{ t("clickup.token") }}</span>
        <small class="tok">{{ clickupView?.token }}</small>
      </div>
      <div class="buttons">
        <button type="button" data-h="btn" class="control" @click="change">
          {{ t("clickup.changeToken") }}
        </button>
        <button type="button" data-h="btn" class="control" @click="disconnect">
          {{ t("clickup.disconnect") }}
        </button>
      </div>
    </div>
    <p v-if="state === 'bad'" class="error" role="alert">
      {{ t("clickup.refusedBody") }}
    </p>
  </template>
  <p v-if="error" class="error" role="alert">{{ error }}</p>

  <label v-if="ready" data-h="row" class="news">
    <span class="news-text">{{ t("clickup.news") }}<small>{{ t("clickup.newsHint") }}</small></span>
    <input type="checkbox" role="switch" data-h="switch" :checked="news" @change="setNews" />
  </label>

  <template v-if="state === 'ok' || state === 'bad' || state === 'off'">
    <div class="part-head">
      <span class="section-label part-label">{{ teams.length ? t("clickup.linkedAll") : t("clickup.projects") }}</span>
      <!-- "Bind": the kit's menu of the teams and projects bound to none, with a search. -->
      <KitSelect
        v-if="ready && unboundOptions.length"
        :options="unboundOptions"
        :value="null"
        :label="bindLabel"
        :action="{ label: bindLabel, icon: 'plus' }"
        align="end"
        :search="bindSearch"
        :no-match="(query) => t('switcher.noMatch', { query })"
        @pick="open = $event"
      />
    </div>
    <component
      :is="ready ? 'button' : 'div'"
      v-for="row in teamRows"
      :key="TEAM + row.team.id"
      :type="ready ? 'button' : undefined"
      class="proj"
      :data-h="ready ? 'row' : undefined"
      @click="ready && (open = TEAM + row.team.id)"
    >
      <span class="proj-text">
        <span class="proj-name">
          {{ row.team.name }}<span class="proj-tag">{{ t("clickup.teamTag") }}</span>
        </span>
        <span class="proj-list">{{ row.list }}</span>
        <span class="proj-flow">{{ row.flow }}</span>
        <span class="proj-members">{{ row.members }}</span>
      </span>
      <Icon v-if="ready" name="chevron" :size="12" class="proj-go" />
    </component>
    <component
      :is="ready ? 'button' : 'div'"
      v-for="row in rows"
      :key="row.project.path"
      :type="ready ? 'button' : undefined"
      class="proj"
      :data-h="ready ? 'row' : undefined"
      @click="ready && (open = row.project.path)"
    >
      <span class="proj-text">
        <span class="proj-name">{{ row.project.name }}</span>
        <span class="proj-list">{{ row.list }}</span>
        <span class="proj-flow">{{ row.flow }}</span>
      </span>
      <Icon v-if="ready" name="chevron" :size="12" class="proj-go" />
    </component>
    <p v-if="noneBound" class="none">{{ teams.length ? t("clickup.noneBound") : t("clickup.noProjects") }}</p>
    <ClickUpProject v-if="ready && openProject" :key="openProject.path" :project="openProject" @close="open = null" />
    <ClickUpProject v-else-if="ready && openTeam" :key="TEAM + openTeam.id" :team="openTeam" @close="open = null" />
  </template>
</template>

<style scoped src="./settings.css"></style>
<style scoped>
/* The switch for new comments: its words, and what it does under them. */
.news {
  display: flex;
  align-items: center;
  gap: 18px;
  margin: 10px -10px 0;
  padding: 9px 10px;
}

.news-text {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.news-text small {
  font-size: 12px;
  color: var(--text-subtle);
}

/* As an agent's head (AgentHead): the mark, the name, a line of how it stands. */
.agent-head {
  display: flex;
  align-items: center;
  gap: 14px;
  padding-bottom: 8px;
}

.head-mark {
  width: 30px;
  flex-shrink: 0;
  display: inline-flex;
  justify-content: center;
  color: var(--text-soft);
}

.faded .head-mark,
.faded .agent-name {
  opacity: 0.6;
}

.head-text {
  flex: 1 1 auto;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 3px;
}

.agent-name {
  font-size: 17px;
  font-weight: 600;
  color: var(--strong);
}

.agent-line {
  font-family: var(--mono, var(--font-mono));
  font-size: 11.5px;
  color: var(--faint);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.hook.stack {
  flex-direction: column;
  align-items: stretch;
  gap: 4px;
  padding: 12px 0 6px;
}

.hook.stack > .hook-title {
  margin-bottom: 2px;
  font-size: 13px;
  color: var(--ink);
}

.hook.stack > small {
  font-size: 11.5px;
  line-height: 1.5;
  color: var(--muted);
}

.token {
  display: flex;
  gap: 8px;
  margin-top: 8px;
}

.token input {
  flex: 1;
  min-width: 0;
  height: 28px;
  padding: 0 10px;
  border: 0;
  background: none;
  color: var(--ink);
  font-family: var(--font-mono);
  font-size: 12px;
  outline: none;
}

.token input::placeholder {
  color: var(--faint);
}

.control {
  position: relative;
  display: inline-flex;
  align-items: center;
  gap: 6px;
}

.control .hidden {
  visibility: hidden;
}

.spin {
  position: absolute;
  inset: 0;
  margin: auto;
}

.tok {
  font-family: var(--font-mono);
  font-size: 11.5px;
}

.error {
  margin: 2px 0 0;
  font-size: 12px;
}

/* The section's name and, by it, "Bind a project". */
.part-head {
  display: flex;
  align-items: center;
  gap: 10px;
  margin: 18px 0 4px;
}

.part-label {
  flex: 1 1 auto;
  margin: 0;
}

/* A bound project: its name, where its list is, and the statuses its columns write. */
.proj {
  display: flex;
  align-items: center;
  gap: 12px;
  width: 100%;
  min-height: 52px;
  padding: 8px 8px 8px 0;
  border: 0;
  border-bottom: 1px solid var(--line-soft);
  background: none;
  color: inherit;
  font: inherit;
  text-align: left;
}

.proj-text {
  flex: 1 1 auto;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 3px;
}

.proj-name {
  font-size: 13px;
  color: var(--ink);
}

.proj-name,
.proj-list,
.proj-flow {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.proj-list {
  font-size: 12px;
  color: var(--muted);
}

.proj-flow {
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--faint);
}

.proj-go {
  flex-shrink: 0;
  color: var(--faint);
}

/* A team's row: a tag by its name, and the projects that work with its list. */
.proj-tag {
  margin-left: 8px;
  font-family: var(--font-mono);
  font-size: 10px;
  letter-spacing: 0.08em;
  text-transform: uppercase;
  color: var(--faint);
}

.proj-members {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 11.5px;
  color: var(--muted);
}

/* "Bind a project" under the words that say none is bound yet. */

.none {
  margin: 8px 0 0;
  font-size: 12px;
  line-height: 1.5;
  color: var(--muted);
}
</style>
