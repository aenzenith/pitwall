<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, useId, watch } from "vue";

import Icon from "../../components/Icon.vue";
import { useBackdropClose } from "../../lib/dialog";
import { openUnfocused, useReturnFocus } from "../../lib/dialogFocus";
import { KIT } from "../../lib/hud/kit";
import { t } from "../../lib/i18n";
import { keys } from "../../lib/platform";
import { useReorder } from "../../lib/reorder";
import { looseProjects, membersOf, nudgeTeam, orderTeams, teamAsk, teams, teamState } from "../../lib/teams";

/**
 * The teams in one place, opened from the projects page's top right (the sidebar had them until
 * the user's word, 2026-12-08): each team with its projects and how many of them run, dragged (or
 * moved with ⌥↑ and ⌥↓) into the order the list shows them in, renamed and deleted in the
 * window's own dialogs over this one (lib/teams: teamAsk), and a new one made. The projects in no
 * team close the list, counted. Esc, Close or a click outside closes it.
 *
 * `covered`: one of those small dialogs is up over it. It stays open, and modal, under that one,
 * but out of sight: its rows would read through the smaller pane. It comes back as that one goes.
 */
defineProps<{ covered: boolean }>();
const emit = defineEmits<{ close: [] }>();

const dialog = ref<HTMLDialogElement | null>(null);
const backdrop = useBackdropClose(dialog);
useReturnFocus();
const keysId = useId();

onMounted(() => openUnfocused(dialog.value));

const rows = computed(() =>
  teams.value.map((team) => {
    const state = teamState(team);
    return { team, members: membersOf(team).map((project) => project.name), running: state.running, total: state.total };
  }),
);

/* ---------- the order ---------- */

const list = ref<HTMLElement | null>(null);
const drag = useReorder(list, (moved, beside, after) => {
  const ids = teams.value.map((team) => team.id).filter((id) => id !== moved);
  const at = ids.indexOf(beside);
  if (at < 0) return;
  ids.splice(after ? at + 1 : at, 0, moved);
  orderTeams(ids);
});
// A dragged row moves by a transform the kit can't hear: it measures each frame while the drag
// goes, and for the slide into place after it.
const dragFrames = () => KIT.touch(250);
watch(drag.dragging, (key) => {
  if (key !== null) addEventListener("pointermove", dragFrames, { passive: true });
  else {
    removeEventListener("pointermove", dragFrames);
    KIT.touch(400);
  }
});
onBeforeUnmount(() => removeEventListener("pointermove", dragFrames));

/** ⌥↑ and ⌥↓ on a team move it one place, the keyboard staying on it. */
function onRowKey(event: KeyboardEvent, id: string): void {
  if (!event.altKey || (event.key !== "ArrowUp" && event.key !== "ArrowDown")) return;
  event.preventDefault();
  nudgeTeam(id, event.key === "ArrowUp" ? -1 : 1);
  void nextTick(() => Array.from(list.value?.querySelectorAll<HTMLElement>("[data-path]") ?? []).find((row) => row.dataset.path === id)?.focus());
}
</script>

<template>
  <dialog
    ref="dialog"
    data-h="pane"
    data-hroot="dialog"
    data-modal
    data-cut="8 8 8 8"
    class="dialog"
    :hidden="covered"
    :aria-label="t('team.section')"
    @close="emit('close')"
    @pointerdown="backdrop.down"
    @click="backdrop.click"
  >
    <div class="body">
      <div class="title">{{ t("team.section") }}</div>
      <span :id="keysId" class="sr-only">{{ t("team.moveKeys", { up: keys("Alt+ArrowUp"), down: keys("Alt+ArrowDown") }) }}</span>
      <div v-if="rows.length" ref="list" :class="['list', drag.listClass()]" role="list" data-hclip>
        <div
          v-for="row in rows"
          :key="row.team.id"
          :data-path="row.team.id"
          :class="['row', drag.rowClass(row.team.id)]"
          :style="drag.rowStyle(row.team.id)"
          data-h="row"
          role="listitem"
          tabindex="0"
          :aria-label="row.team.name"
          :aria-describedby="keysId"
          aria-keyshortcuts="Alt+ArrowUp Alt+ArrowDown"
          @pointerdown="drag.down($event, row.team.id)"
          @keydown="onRowKey($event, row.team.id)"
        >
          <Icon name="grip" :size="14" class="mark grip" />
          <span class="words">
            <span class="name">{{ row.team.name }}</span>
            <span class="members" :title="row.members.join(', ')">{{ row.members.length ? row.members.join(", ") : t("team.noMembers") }}</span>
          </span>
          <span :class="['count', { live: row.running > 0 }]" :aria-label="t('team.runningOf', { running: row.running, total: row.total })">{{ row.running }}/{{ row.total }}</span>
          <button
            type="button"
            class="act"
            data-h="btn"
            data-quiet
            data-no-drag
            :aria-label="t('team.renameName', { name: row.team.name })"
            :title="t('team.rename')"
            @click="teamAsk = { kind: 'rename', team: row.team }"
          >
            <Icon name="pencil" :size="13" />
          </button>
          <button
            type="button"
            class="act"
            data-h="btn"
            data-quiet
            data-no-drag
            :aria-label="t('team.deleteName', { name: row.team.name })"
            :title="t('team.delete')"
            @click="teamAsk = { kind: 'delete', team: row.team }"
          >
            <Icon name="trash" :size="13" />
          </button>
        </div>
      </div>
      <p v-else class="none">{{ t("team.none") }}</p>
      <!-- The projects in no team, counted under the teams: never dragged among them. -->
      <div v-if="rows.length && looseProjects.length" class="row loose">
        <Icon name="user" :size="14" class="mark" />
        <span class="words">
          <span class="name">{{ t("team.loose") }}</span>
          <span class="members">{{ looseProjects.map((project) => project.name).join(", ") }}</span>
        </span>
        <span class="count" :aria-label="t('team.projects', { count: looseProjects.length })">{{ looseProjects.length }}</span>
      </div>
      <div class="actions">
        <button type="button" data-h="btn" class="control" @click="teamAsk = { kind: 'create', projects: [] }">
          <Icon name="plus" :size="13" />
          {{ t("team.new") }}
        </button>
        <button type="button" data-h="btn" class="control" @click="dialog?.close()">{{ t("common.close") }}</button>
      </div>
    </div>
  </dialog>
</template>

<style scoped src="../dialog.css"></style>
<style scoped>
.dialog {
  width: 460px;
  max-width: calc(100vw - 32px);
  padding: 0;
  color: var(--ink);
  font-size: 13px;
}

.body {
  padding: 18px 20px 16px;
  display: flex;
  flex-direction: column;
  gap: 12px;
}

.title {
  font-size: 15px;
  font-weight: 600;
}

/* The teams, a list that scrolls inside when it is long; the dialog never does. */
.list {
  max-height: 360px;
  overflow-y: auto;
  margin: 0 -8px;
  display: flex;
  flex-direction: column;
  gap: 2px;
}

/* A team: dragged by any part of it but its buttons (lib/reorder). */
.row {
  flex-shrink: 0;
  display: flex;
  align-items: center;
  gap: 10px;
  height: 48px;
  padding: 0 8px;
  border-radius: 6px;
  cursor: grab;
}

.row:focus-visible {
  outline: none;
}

/* Drag to reorder, as the list's rows: the row lifts and follows the pointer, the others slide
   aside, and on release it slides into place. */
.list.reordering .row {
  transition: transform 180ms cubic-bezier(0.2, 0.8, 0.2, 1);
}

.row.dragging {
  position: relative;
  z-index: 2;
  background: var(--bg-lit-solid);
  box-shadow: 0 10px 18px -12px var(--shade-drag);
  transition: none;
  cursor: grabbing;
}

.list.reordering .row.dragging.settling {
  transition: transform 160ms ease-out;
}

.list.frozen .row {
  transition: none !important;
}

@media (prefers-reduced-motion: reduce) {
  .list.reordering .row,
  .list.reordering .row.dragging.settling {
    transition: none;
  }
}

/* The projects in no team: a line of their own under the teams, never dragged. */
.row.loose {
  height: 54px;
  margin: -6px -8px 0;
  padding-top: 6px;
  border-top: 1px solid var(--line);
  border-radius: 0;
  cursor: default;
}

.mark {
  flex-shrink: 0;
  color: var(--text-subtle);
}

.words {
  flex-grow: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.name {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: var(--text-strong);
  font-weight: 500;
}

.loose .name {
  color: var(--text-nav);
  font-weight: 400;
}

.members {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 11.5px;
  color: var(--text-subtle);
}

/* How many of the team's projects run, of how many: green once one does. */
.count {
  flex-shrink: 0;
  font-family: var(--font-mono);
  font-size: 12px;
  color: var(--text-subtle);
  white-space: nowrap;
}

.count.live {
  color: var(--run);
}

.act {
  flex-shrink: 0;
  cursor: pointer;
}

.none {
  margin: 4px 0;
  color: var(--text-subtle);
}

.actions {
  display: flex;
  justify-content: space-between;
  gap: 8px;
  margin-top: 4px;
}
</style>
