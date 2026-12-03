<script setup lang="ts">
import { computed, onMounted, ref } from "vue";

import AgentMark from "../../components/AgentMark.vue";
import Icon from "../../components/Icon.vue";
import KitSelect, { type KitOption } from "../../components/KitSelect.vue";
import { agentsOn } from "../../lib/agents";
import { COLUMN_ICONS, columnLabel } from "../../lib/board";
import {
  bindTo,
  CLICKUP_COLUMNS,
  clickup,
  clickupLists,
  currentSprint,
  failureText,
  listPath,
  readClickUpLists,
  teamClickUp,
  teamOf,
  updateTeamClickUp,
  type ListPlace,
  type ListStatuses,
} from "../../lib/clickup";
import { useBackdropClose } from "../../lib/dialog";
import { useReturnFocus } from "../../lib/dialogFocus";
import { t } from "../../lib/i18n";
import { projectSettings, updateProjectSettings } from "../../lib/projectSettings";
import { snapshot } from "../../lib/store";
import type { Project, ProjectClickUp, Team } from "../../lib/types";

/**
 * One project's or one team's ClickUp, over Settings › Integrations › ClickUp (ClickUpPart opens it
 * from the row, or for one to bind): the list it is bound to (or its folder's current
 * sprint, for a folder that opens a list each sprint), the status each of the board's columns
 * writes, side by side as the board has them, whether a move writes it, and "Unlink", which asks first.
 * The picks are the kit's (components/KitSelect), never the system's menus. The token's lists are
 * read as Settings › Integrations › ClickUp shows, or as this opens, and every project's pick takes
 * them until Settings closes (lib/clickup); a list's statuses are asked for when one is picked or
 * this opens on one. Written as the project's own
 * settings (lib/projectSettings), or as the team's list (`updateTeamClickUp`), never with Settings'
 * form; one closed before a list is picked keeps nothing. A team's list is that of each of its
 * projects without one of their own: the dialog names them, and a project's says when its team's
 * list is the one it works with, or the one it goes back to once unbound.
 */
const props = defineProps<{ project?: Project; team?: Team }>();
const emit = defineEmits<{ close: [] }>();

const dialog = ref<HTMLDialogElement | null>(null);
const backdrop = useBackdropClose(dialog);
useReturnFocus();

/** Whose list it is: the team's name, else the project's. */
const name = computed(() => props.team?.name ?? props.project?.name ?? "");
const bound = computed(() => (props.team ? teamClickUp(props.team) : props.project ? projectSettings(props.project).clickup : undefined));
/** A project's team bound to a list, whose list it works with when it has none of its own. */
const teamBound = computed(() => {
  if (!props.project) return undefined;
  const team = teamOf(snapshot.value, props.project.path);
  return team && teamClickUp(team) ? team : undefined;
});
/** A team's projects, those with a list of their own marked: they keep it. */
const members = computed(() =>
  (props.team?.projects ?? []).flatMap((path) => {
    const project = snapshot.value?.projects.find((known) => known.path === path);
    return project ? [{ path, name: project.name, own: !!projectSettings(project).clickup }] : [];
  }),
);

/** A change of the list, on the newest one: the team's, else the project's own settings. */
function save(change: (now: ProjectClickUp | undefined) => ProjectClickUp | undefined): void {
  if (props.team) updateTeamClickUp(props.team.id, change);
  else if (props.project) void updateProjectSettings(props.project.path, (s) => ({ ...s, clickup: change(s.clickup) }));
}
/** The token's lists, read once while Settings is open (lib/clickup's `readClickUpLists`). */
const lists = clickupLists;
const listsBusy = ref(false);
const listStatuses = ref<ListStatuses | null>(null);
const error = ref<string | null>(null);
/** "Unlink" pressed: the foot asks before the bond goes. */
const asking = ref(false);

/** The lists as already read, or read now: "Loading lists" while there are none to show. */
async function loadLists(): Promise<void> {
  if (listsBusy.value || lists.value) return;
  listsBusy.value = true;
  error.value = null;
  try {
    await readClickUpLists();
  } catch (reason) {
    error.value = failureText(reason);
  } finally {
    listsBusy.value = false;
  }
}

/** The statuses of the list the project is bound to, as this opens on it. */
async function loadStatuses(list: string): Promise<void> {
  error.value = null;
  try {
    const statuses = await clickup.statuses(list);
    if (bound.value?.list === list) listStatuses.value = statuses;
  } catch (reason) {
    if (bound.value?.list === list) error.value = failureText(reason);
  }
}

/** Opens over Settings once its tab shows (asked from the board, Settings may still be on its
 * way): a dialog in a hidden tab would stand open unseen. */
function showWhenSeen(tries = 0): void {
  const el = dialog.value;
  if (!el || el.open) return;
  if (el.parentElement && el.parentElement.getClientRects().length > 0) {
    el.showModal();
    if (!el.hasAttribute("tabindex")) el.tabIndex = -1;
    el.focus({ preventScroll: true });
  } else if (tries < 120) {
    requestAnimationFrame(() => showWhenSeen(tries + 1));
  } else {
    emit("close");
  }
}

// The lists are at hand as it opens (read once, for every project), and a bound list's statuses.
onMounted(() => {
  showWhenSeen();
  if (bound.value) void loadStatuses(bound.value.list);
  void loadLists();
});

/** Counts the list's picks: the statuses of a list picked before another one come too late, and
 * bind nothing. */
let picks = 0;

/** "Güncel sprint"'s value in the pick: its folder's id after this. */
const SPRINT = "sprint:";

/** The pick's value: the folder whose current sprint it follows, else the list. */
const picked = computed(() => (bound.value?.sprint ? SPRINT + bound.value.sprint : (bound.value?.list ?? "")));

/** The list picked, or a folder's current sprint: bound with the statuses offered for its columns. */
async function pickList(value: string): Promise<void> {
  const pick = ++picks;
  if (!value || value === picked.value) return;
  const sprint = value.startsWith(SPRINT) ? value.slice(SPRINT.length) : undefined;
  const list = sprint ? currentSprint(lists.value?.filter((known) => known.folderId === sprint) ?? [], Date.now()) : lists.value?.find((known) => known.id === value);
  if (!list) return;
  error.value = null;
  let statuses: ListStatuses;
  try {
    statuses = await clickup.statuses(list.id);
  } catch (reason) {
    if (pick === picks) error.value = failureText(reason);
    return;
  }
  if (pick !== picks) return;
  listStatuses.value = statuses;
  save((now) => bindTo(list, statuses.suggested, now, sprint));
}

/** "Unlink", once asked: bound to no list (a project then works with its team's, if bound); the
 * cards keep their tasks. */
function unlink(): void {
  picks++;
  listStatuses.value = null;
  save(() => undefined);
  dialog.value?.close();
}

/** The statuses a column's pick offers: the list's, else the one kept (the list not read yet). */
function statusChoices(column: (typeof CLICKUP_COLUMNS)[number]): string[] {
  const known = listStatuses.value?.statuses.map((status) => status.name) ?? [];
  const kept = bound.value?.statuses[column];
  return kept && !known.includes(kept) ? [...known, kept] : known;
}

function setStatus(column: (typeof CLICKUP_COLUMNS)[number], value: string): void {
  save((now) => (now ? { ...now, statuses: { ...now.statuses, [column]: value || undefined } } : now));
}

function setWrite(on: boolean): void {
  save((now) => (now ? { ...now, write: on } : now));
}

/** The lists under where they are (their space and folder, and their workspace once there is
 * more than one), each by its own name, the heading over them saying where. A folder whose lists
 * have start dates (a sprint's each) offers its current sprint first, with the sprint it is now. */
const listOptions = computed<KitOption[]>(() => {
  const teams = new Set((lists.value ?? []).map((list) => list.team)).size;
  const groups = new Map<string, ListPlace[]>();
  for (const list of lists.value ?? []) {
    const name = [teams > 1 ? list.teamName : null, list.space, list.folder].filter(Boolean).join(" › ");
    groups.set(name, [...(groups.get(name) ?? []), list]);
  }
  const now = Date.now();
  return [...groups].flatMap(([group, members]) => {
    const folder = members[0]?.folderId;
    const current = folder && members.some((list) => typeof list.start === "number") ? currentSprint(members, now) : undefined;
    const sprint: KitOption[] = folder && current ? [{ value: SPRINT + folder, label: t("clickup.currentSprint"), detail: current.name, group, icon: "calendar" }] : [];
    return [...sprint, ...members.map((list): KitOption => ({ value: list.id, label: list.name, group, icon: "list" }))];
  });
});

/** The plate's words: the list's name and, fainter, where it is; a sprint followed as such. */
const listShown = computed(() => {
  const at = bound.value;
  if (!at) return null;
  if (at.sprint) return { label: t("clickup.currentSprint"), detail: at.name };
  return { label: at.name, detail: [at.space, at.folder].filter(Boolean).join(" › ") };
});

/** A column's pick: "Don't change", then the list's statuses. */
function statusOptions(column: (typeof CLICKUP_COLUMNS)[number]): KitOption[] {
  return [{ value: "", label: t("clickup.keep"), quiet: true }, ...statusChoices(column).map((status) => ({ value: status, label: status }))];
}
</script>

<template>
  <dialog
    ref="dialog"
    class="cu-project"
    data-h="pane"
    data-hroot="dialog"
    data-modal
    data-z="84"
    :aria-label="`${name} · ${t('clickup.name')}`"
    @close="emit('close')"
    @pointerdown="backdrop.down"
    @click="backdrop.click"
  >
    <div class="head">
      <span class="title">{{ name }}</span>
      <span class="sub">{{ team ? `${t("clickup.name")} · ${t("clickup.teamTag")}` : t("clickup.name") }}</span>
      <button type="button" class="x" data-h="btn" :aria-label="t('common.close')" @click="dialog?.close()">
        <Icon name="close" :size="12" />
      </button>
    </div>

    <div class="row">
      <span class="name">{{ t("clickup.list") }}</span>
      <KitSelect
        class="cu-list"
        :options="listOptions"
        :value="bound ? picked : null"
        :shown="listShown"
        :placeholder="t('clickup.pickList')"
        :label="t('clickup.list')"
        :title="bound ? listPath(bound) : undefined"
        :search="t('clickup.searchLists')"
        :loading="listsBusy ? t('clickup.listLoading') : null"
        :empty="error ?? t('clickup.noLists')"
        :no-match="(query) => t('clickup.noListMatch', { query })"
        @open="loadLists"
        @pick="pickList"
      />
    </div>
    <p v-if="error" class="error" role="alert">{{ error }}</p>
    <template v-if="team">
      <div class="row members-row">
        <span class="name">{{ t("common.projects") }}</span>
        <span class="members">
          <span v-for="member in members" :key="member.path" :class="['member', { own: member.own }]">
            {{ member.name }}<small v-if="member.own"> · {{ t("clickup.ownList") }}</small>
          </span>
        </span>
      </div>
    </template>
    <p v-else-if="teamBound" class="hint">{{ bound ? t("clickup.overTeam", { team: teamBound.name }) : t("clickup.followsTeam", { team: teamBound.name }) }}</p>

    <template v-if="bound">
      <div class="sub-label">{{ t("clickup.whenMoved") }}</div>
      <div class="lanes">
        <div v-for="column in CLICKUP_COLUMNS" :key="column" class="lane">
          <span class="lane-head">
            <span class="lane-mark">
              <template v-if="column === 'claude'">
                <Icon v-if="agentsOn.length > 1" name="sparkles" :size="12" />
                <AgentMark v-else :agent="agentsOn[0] ?? 'claude'" :size="10" />
              </template>
              <Icon v-else :name="COLUMN_ICONS[column]" :size="12" />
            </span>
            <span class="lane-name">{{ t(columnLabel(column, agentsOn)) }}</span>
          </span>
          <span class="lane-rule"></span>
          <KitSelect :options="statusOptions(column)" :value="bound.statuses[column] ?? ''" :label="`${t(columnLabel(column, agentsOn))} · ${t('clickup.status')}`" @pick="setStatus(column, $event)" />
        </div>
      </div>
      <label class="row switch-first">
        <span class="name">{{ t("clickup.write") }}</span>
        <input type="checkbox" role="switch" data-h="switch" :checked="bound.write" @change="setWrite(($event.target as HTMLInputElement).checked)" />
      </label>
    </template>

    <div v-if="asking" class="foot ask">
      <div class="ask-text">
        <span class="ask-title">{{ team ? t("clickup.unlinkTeamAsk", { name }) : t("clickup.unlinkAsk", { name }) }}</span>
        <small>{{ team ? t("clickup.unlinkTeamBody") : teamBound ? t("clickup.unlinkToTeam", { team: teamBound.name }) : t("clickup.unlinkBody") }}</small>
      </div>
      <button type="button" class="control" data-h="btn" @click="asking = false">
        {{ t("common.cancel") }}
      </button>
      <button type="button" class="control" data-h="btn" data-tone="bad" @click="unlink">
        {{ t("clickup.unlinkShort") }}
      </button>
    </div>
    <div v-else class="foot">
      <button v-if="bound" type="button" class="control warn" data-h="btn" @click="asking = true">
        {{ t("clickup.unlinkShort") }}
      </button>
      <span class="grow"></span>
      <button type="button" class="control" data-h="btn" data-primary @click="dialog?.close()">
        {{ bound ? t("clickup.done") : t("common.cancel") }}
      </button>
    </div>
  </dialog>
</template>

<style scoped src="../dialog.css"></style>
<style scoped src="./settings.css"></style>
<style scoped>
/* Over Settings, as wide as the board's four columns need: the list, then the columns side by side
   with the status each writes, the switches, the line the agent is given, and the foot. */
.cu-project {
  width: 640px;
  max-width: calc(100vw - 32px);
  padding: 18px 22px 16px;
  color: var(--ink);
  font-size: 13px;
}

.cu-project[open] {
  animation: pop 0.16s ease-out;
}

.head {
  display: flex;
  align-items: baseline;
  gap: 10px;
  margin-bottom: 8px;
}

.title {
  min-width: 0;
  font-size: 15px;
  font-weight: 600;
  color: var(--strong);
  overflow-wrap: anywhere;
}

.sub {
  flex: 1;
  font-family: var(--font-mono);
  font-size: 11.5px;
  color: var(--faint);
}

.x {
  display: grid;
  place-items: center;
  align-self: center;
  width: 24px;
  height: 24px;
  color: var(--muted);
}

.cu-project .row {
  min-height: 38px;
  padding: 4px 0;
  font-size: 13px;
}

/* The list's pick takes a sprint's whole name and where it is. */
.cu-list {
  flex-shrink: 0;
  width: 330px;
}

.sub-label {
  margin: 12px 0 8px;
  font-size: 10.5px;
  font-weight: 600;
  letter-spacing: 0.12em;
  text-transform: uppercase;
  color: var(--dim);
}

/* The board's columns, each with its mark and name over the status it writes. */
.lanes {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: 10px;
}

.lane {
  display: flex;
  flex-direction: column;
  gap: 8px;
  min-width: 0;
}

.lane-head {
  display: flex;
  align-items: center;
  gap: 7px;
  min-width: 0;
  font-size: 10.5px;
  font-weight: 600;
  letter-spacing: 0.12em;
  text-transform: uppercase;
  color: var(--text-subtle, var(--muted));
}

.lane-mark {
  display: grid;
  flex-shrink: 0;
  place-items: center;
  width: 13px;
  color: var(--faint);
}

.lane-name {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.lane-rule {
  height: 1px;
  background: linear-gradient(90deg, var(--line), transparent);
}

.switch-first {
  margin-top: 10px;
}

/* A team's projects, those keeping a list of their own marked, and what its list is to them. */
.members-row {
  align-items: flex-start;
}

.members {
  display: flex;
  flex-wrap: wrap;
  justify-content: flex-end;
  gap: 4px 0;
  max-width: 400px;
  color: var(--text);
  font-size: 12.5px;
  text-align: right;
}

.member + .member::before {
  content: "·";
  margin: 0 8px;
  color: var(--faint);
}

.member small {
  font-size: 11px;
  color: var(--faint);
}

.hint {
  margin: 4px 0 0;
  font-size: 11.5px;
  line-height: 1.5;
  color: var(--muted);
}

.error {
  margin: 4px 0 0;
  font-size: 12px;
}

.foot {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-top: 14px;
}

.grow {
  flex: 1;
}

.control {
  display: inline-flex;
  align-items: center;
  gap: 6px;
}

.control.warn {
  color: var(--warn-text);
}

.ask-text {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.ask-title {
  font-size: 13px;
  color: var(--ink);
}

.ask-text small {
  font-size: 11.5px;
  line-height: 1.5;
  color: var(--muted);
}
</style>
