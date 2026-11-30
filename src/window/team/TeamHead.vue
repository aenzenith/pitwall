<script setup lang="ts">
import { computed } from "vue";

import Icon from "../../components/Icon.vue";
import Spinner from "../../components/Spinner.vue";
import { t } from "../../lib/i18n";
import { startTeam, stopTeam } from "../../lib/teams";
import type { Team } from "../../lib/types";

/**
 * A team's head in the project list, as the canvas has it: no band, no frame and no line of its own,
 * the name in small capitals and how many of its projects run beside it. Under the pointer anywhere
 * on the team (`lit`), while it is selected or holds the keyboard, the team's start or stop (a quiet
 * kit button) shows at the far right, over the rows' own.
 *
 * `team` null: the place where the projects in no team begin. It draws nothing and takes no
 * keyboard; it is there so a row dragged below it leaves its team (lib/groupReorder counts the
 * heads to tell a row's group).
 *
 * A click anywhere on the head selects the team (`select`); the list drags it by the same place.
 * `busy`: a start or a stop of the team is under way, and the button spins until the servers are
 * really up or down. `tabStop`: this head is the list's Tab stop. The head itself takes the
 * keyboard, as a row does, never its button: WebKit's Tab passes buttons by unless the system's
 * keyboard navigation is on. Return and Space on it select the team.
 */
const props = defineProps<{ team: Team | null; total: number; running: number; busy: boolean; selected: boolean; lit: boolean; tabStop: boolean }>();
const emit = defineEmits<{ select: [] }>();

const name = computed(() => props.team?.name ?? "");
const count = computed(() => `${props.running}/${props.total}`);

function toggle(): void {
  if (!props.team) return;
  if (props.running) stopTeam(props.team.id);
  else startTeam(props.team.id);
}
</script>

<template>
  <div v-if="!team" class="ghead loose" data-group="" role="presentation"></div>
  <div
    v-else
    :class="['ghead', { selected, lit, busy }]"
    role="row"
    :tabindex="tabStop ? 0 : -1"
    :data-group="team.id"
    :aria-selected="selected"
    @click="emit('select')"
    @keydown.enter.self.prevent="emit('select')"
    @keydown.space.self.prevent="emit('select')"
  >
    <div class="ghead-box" role="gridcell" aria-colspan="5">
      <span class="pill" :title="name">
        <span class="pill-name">{{ name }}</span>
        <span :class="['pill-count', { live: running > 0 }]" :aria-label="t('team.runningOf', { running, total })">{{ count }}</span>
      </span>
      <!-- At the line's far end, over the rows' own start and stop. Reached with ←/→ from the
           head, like a row's buttons. -->
      <button
        type="button"
        class="act"
        data-h="btn"
        data-quiet
        data-no-drag
        tabindex="-1"
        :disabled="busy || !total"
        :aria-busy="busy"
        :aria-label="t(running ? 'team.stopName' : 'team.startName', { name })"
        :title="t(running ? 'team.stop' : 'team.start')"
        @click.stop="toggle"
      >
        <Spinner v-if="busy" />
        <Icon v-else :name="running ? 'stop' : 'play'" :size="14" />
      </button>
    </div>
  </div>
</template>

<style scoped>
.ghead {
  position: relative;
  height: 40px;
  padding-top: 10px;
  box-sizing: border-box;
  cursor: pointer;
}

/* The projects in no team begin here: the room between groups, and nothing drawn. */
.ghead.loose {
  height: 10px;
  padding: 0;
  cursor: default;
}

.ghead:focus-visible {
  outline: none;
}

/* The name stands over the rows' ticks. */
.ghead-box {
  height: 30px;
  display: flex;
  align-items: center;
  padding-left: 16px;
}

.pill {
  position: relative;
  min-width: 0;
  height: 22px;
  box-sizing: border-box;
  display: inline-flex;
  align-items: center;
  gap: 8px;
  padding: 0 9px;
  border-radius: 6px;
}

/* A long name gives way; the count never does. */
.pill-name {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 10.5px;
  font-weight: 600;
  letter-spacing: 0.14em;
  text-transform: uppercase;
  color: var(--muted);
}

:lang(zh) .pill-name,
:lang(ja) .pill-name {
  letter-spacing: 0;
}

.ghead.lit .pill-name {
  color: var(--ink);
}

.ghead.selected .pill-name {
  color: var(--strong);
}

.pill-count {
  flex-shrink: 0;
  font-size: 10.5px;
  font-weight: 500;
  letter-spacing: 0.04em;
  font-variant-numeric: tabular-nums;
  color: var(--faint);
  white-space: nowrap;
}

.ghead.lit .pill-count {
  color: var(--soft);
}

.pill-count.live {
  color: var(--run-text);
}

/* The team's start or stop at the far right, centred over the rows' own (a row's is 30px, its
   middle 25px from the row's right edge): only while the team is under the pointer, selected,
   holds the keyboard or is starting or stopping. */
.act {
  position: absolute;
  right: 10px;
  top: 10px;
  width: 30px;
  height: 30px;
  display: none;
  align-items: center;
  justify-content: center;
  padding: 0;
  border: 0;
  border-radius: 7px;
  background: transparent;
  color: var(--muted);
}

.ghead:is(.lit, .selected, .busy, :focus-within) .act {
  display: inline-flex;
}

.act:hover:not(:disabled) {
  color: var(--strong);
}

/* The CSS glass: the button's own plate under the pointer (the kit draws it while it draws). */
:root:not(.h-gl) .act:hover:not(:disabled) {
  background: var(--bg-icon-hover);
}

/* Nothing to start: dimmed. Spinning, it keeps its colour. */
.act:disabled:not([aria-busy="true"]) {
  opacity: 0.4;
}

/* The keyboard's place is the whole head; the ring goes round the name. */
.ghead:focus-visible .pill {
  outline: 2px solid var(--focus-ring);
  outline-offset: 1px;
}

/* In hand: the name lifts on a plate of its own, the shadow below only. */
.ghead.dragging .pill {
  background: var(--bg-selected-solid);
  box-shadow: 0 10px 18px -10px var(--shade-drag);
}
</style>
