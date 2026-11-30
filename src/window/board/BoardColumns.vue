<script setup lang="ts">
import { computed, ref } from "vue";

import AgentMark from "../../components/AgentMark.vue";
import Icon from "../../components/Icon.vue";
import { agentsOn, multiAgent } from "../../lib/agents";
import { COLUMN_ICONS, columnCards, columnLabel, COLUMNS, type BoardLayout, type CardStatus } from "../../lib/board";
import type { DropTarget, Ghost } from "../../lib/cardDrag";
import { language, t } from "../../lib/i18n";
import { ALL, dayShort, shiftDay, type Period } from "../../lib/period";
import { useSlide } from "../../lib/slide";
import { today } from "../../lib/store";
import type { BoardColumn, Card, SessionRow } from "../../lib/types";
import BoardCard from "./BoardCard.vue";
import type { CardBusy } from "./context";

/**
 * One project's board: up next, with Claude, to review, done in the days shown (`period`: today,
 * an earlier day, or every day). `layout`: the four side by side, a lane each (`columns`), or one
 * under the other, a card a row (`list`). While a card is
 * dragged (`dragging`), the column under the pointer shows where it would land (`target`), and its
 * cards slide aside to make that room; a card that changes places any other way has its
 * neighbours slide too.
 */
const props = defineProps<{
  path: string;
  layout: BoardLayout;
  cards: Card[];
  period: Period;
  selected: string | null;
  statuses: Map<string, CardStatus | null>;
  rowOf: (card: Card) => SessionRow | null;
  busy: Record<string, CardBusy>;
  errors: Record<string, string>;
  dragging: string | null;
  target: DropTarget | null;
  ghost: Ghost | null;
}>();
const emit = defineEmits<{ add: [] }>();

type Entry = { key: string; card: Card | null };

/**
 * The dragged card's place among `cards`, a column's (the card itself left out); -1 when it isn't
 * over that column. Where the pointer is, in every column; only a card given to Claude (one from
 * another column) joins the end of Claude's, as the core puts it.
 */
function slotIndex(column: BoardColumn, cards: Card[]): number {
  if (!props.dragging || props.target?.column !== column) return -1;
  if (column === "claude" && !cards.some((card) => card.id === props.dragging)) return cards.length;
  return props.target.index;
}

/** A column's cards, with the empty place a dragged card would take. */
const columns = computed(() =>
  COLUMNS.map((column) => {
    const cards = columnCards(props.cards, props.path, column);
    const entries: Entry[] = [];
    const slotAt = slotIndex(column, cards);
    let at = 0;
    for (const card of cards) {
      if (card.id !== props.dragging) {
        if (at === slotAt) entries.push({ key: "slot", card: null });
        at++;
      }
      entries.push({ key: card.id, card });
    }
    if (slotAt >= at) entries.push({ key: "slot", card: null });
    return { column, cards, entries, count: cards.filter((card) => card.id !== props.dragging).length };
  }),
);

/** The done column says whose days it holds: `Done · today`, `Done · yesterday`, `Done · 2 Oct`;
 * just `Done` for every day's. */
function label(column: BoardColumn): string {
  const period = props.period;
  if (column !== "done" || period === ALL) return t(columnLabel(column, agentsOn.value));
  if (period === null) return t("board.doneToday");
  return t("board.doneOn", { when: period === shiftDay(today.value, -1) ? t("day.yesterday").toLocaleLowerCase(language.value) : dayShort(period) });
}

/**
 * The dragged card's room where it would land: its own height to the fraction, so nothing shifts
 * as it is picked up or takes that place. A card from another column gets a done row's room in
 * the done column (the style's own: no height given).
 */
function slotHeight(column: BoardColumn, cards: Card[]): string | undefined {
  if (column === "done" && !cards.some((card) => card.id === props.dragging)) return undefined;
  return `${props.ghost?.height ?? 40}px`;
}

/* ---------- cards slide ---------- */

const root = ref<HTMLElement | null>(null);

/** Every column's cards and the place shown, in their order. A card is known by its column too:
 * it slides within its column, and just takes its place in a new one (a column cuts off what
 * leaves it). In a list the column's own box grows and shrinks with them (`data-slide-box`). */
const order = computed(() => columns.value.map((col) => col.entries.map((entry) => entry.key).join(" ")).join("\n"));
const slideKey = (column: BoardColumn, id: string): string => `${column} ${id}`;

useSlide(root, order);
</script>

<template>
  <!-- As a list the whole board scrolls; as columns each of them does. -->
  <!-- The HUD (lib/hud): as columns, each one a sheet (the first one's top free to rise toward the
       sidebar) in one list, so the selection's light glides from card to card across them; as a
       list, one sheet that scrolls, each column's cards a list of rows. -->
  <div
    ref="root"
    :class="['bcols', layout]"
    :data-column-body="layout === 'list' ? '' : undefined"
    :data-h="layout === 'list' ? 'sheet' : 'list'"
    :data-bend="layout === 'list' ? 'left' : undefined"
    :data-cut="layout === 'list' ? '4 12 4 12' : undefined"
    :data-hclip="layout === 'list' ? '' : undefined"
  >
    <section
      v-for="(col, x) in columns"
      :key="col.column"
      :class="['bcol', col.column]"
      :data-column="col.column"
      :data-colx="x"
      :aria-labelledby="`bcol-${col.column}`"
      :data-h="layout === 'list' ? undefined : 'sheet'"
      :data-bend="layout === 'list' ? undefined : x === 0 ? 'left' : 'none'"
      :data-cut="layout === 'list' ? undefined : x === 0 ? '4 12 4 12' : '12 12 4 4'"
      :data-grid="layout === 'list' ? undefined : x === 0 ? '0 0 48 40' : '0 0 0 0'"
      :data-delay="layout === 'list' ? undefined : (x * 0.05).toFixed(2)"
    >
      <div v-if="layout === 'list' && x > 0" class="bcol-rule" data-h="rule" data-fade="both" data-k=".7"></div>
      <div class="bcol-top">
        <h2 :id="`bcol-${col.column}`" class="bcol-head">
          <span class="bcol-mark">
            <template v-if="col.column === 'claude'">
              <Icon v-if="multiAgent" name="sparkles" :size="14" />
              <AgentMark v-else :agent="agentsOn[0] ?? 'claude'" :size="12" />
            </template>
            <Icon v-else :name="COLUMN_ICONS[col.column]" :size="14" />
          </span>
          <span class="bcol-name">{{ label(col.column) }}</span>
          <span class="bcol-count">{{ col.count }}</span>
        </h2>
        <button v-if="col.column === 'queued'" type="button" class="badd" :title="t('board.addShortTitle')" :aria-label="t('board.addShortTitle')" data-h="btn" data-ghostbtn @click="emit('add')">
          <Icon name="plus" :size="12" />
          <span class="badd-text">{{ t("board.addShort") }}</span>
        </button>
      </div>
      <div v-if="layout === 'columns'" class="bcol-rule" data-h="rule" data-fade="right" data-k=".8"></div>
      <div :class="['bcol-body', { none: !col.entries.length }]" :data-column-body="layout === 'columns' ? '' : undefined" :data-hclip="layout === 'columns' ? '' : undefined" data-slide-box>
        <div class="bcol-list" role="list" :aria-labelledby="`bcol-${col.column}`" :data-h="layout === 'list' ? 'list' : undefined">
          <template v-for="entry in col.entries" :key="entry.key">
            <div v-if="!entry.card" :class="['bslot', col.column]" :style="{ height: slotHeight(col.column, col.cards) }" data-slot aria-hidden="true" data-h="btn" data-ghostbtn data-alpha=".9" :data-cut="col.column === 'done' || layout === 'list' ? '4' : '6'"></div>
            <BoardCard
              v-else
              :data-slide="slideKey(col.column, entry.card.id)"
              :card="entry.card"
              :variant="col.column === 'done' ? 'done' : layout === 'list' ? 'row' : 'full'"
              :status="statuses.get(entry.card.id) ?? null"
              :row="rowOf(entry.card)"
              :selected="entry.card.id === selected"
              :busy="busy[entry.card.id] ?? null"
              :error="errors[entry.card.id] ?? ''"
              :lifted="entry.card.id === dragging"
              :dated="period === ALL"
              draggable
            />
          </template>
        </div>
      </div>
    </section>
  </div>
</template>

<style scoped src="./reset.css"></style>
<style scoped>
/* Four lanes side by side, each as tall as the board; a long one scrolls on its own. */
.bcols {
  position: relative;
  flex: 1 1 auto;
  min-height: 0;
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  grid-template-rows: minmax(0, 1fr);
  gap: 10px;
}

.bcol {
  min-height: 0;
  min-width: 0;
  display: flex;
  flex-direction: column;
}

.bcol-top {
  container-type: inline-size;
  flex-shrink: 0;
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
  height: 42px;
  padding: 0 8px 0 15px;
}

/* The hairline under a column's head (as a list, over each head but the first). */
.bcol-rule {
  flex-shrink: 0;
  margin: 0 10px;
}

.bcol-head {
  flex: 1 1 auto;
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
  margin: 0;
  font-size: 10.5px;
  font-weight: 600;
  letter-spacing: 0.12em;
  text-transform: uppercase;
  color: var(--text-subtle);
  white-space: nowrap;
}

:lang(zh) .bcol-head,
:lang(ja) .bcol-head {
  letter-spacing: 0;
}

/* One box for every column's mark, so the names start level when the heads sit one under the
   other (a list). */
.bcol-mark {
  flex-shrink: 0;
  display: grid;
  place-items: center;
  width: 14px;
}

.bcol-name {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
}

.bcol-count {
  flex-shrink: 0;
  font-family: var(--font-mono);
  font-weight: 400;
  letter-spacing: 0;
}

/* Only the lane scrolls, never the page. */
.bcol-body {
  flex: 1 1 auto;
  min-height: 0;
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 10px 10px 18px;
  overflow-x: hidden;
  overflow-y: auto;
  scrollbar-width: none;
}


.bcol-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.bcol.done .bcol-list {
  gap: 2px;
}

/* As a list: the same four one under the other, a head's cards right under it and a line the
   board's whole width over each head but the first (the bar's own is over that one); the list
   scrolls as one. */
.bcols.list {
  display: flex;
  flex-direction: column;
  padding: 4px 0 12px;
  overflow-x: hidden;
  overflow-y: auto;
  scrollbar-width: none;
}


.list .bcol {
  flex-shrink: 0;
}

.list .bcol-top {
  padding: 0 20px;
}

.list .bcol-body {
  flex: none;
  gap: 2px;
  padding: 0 12px 8px;
  overflow: visible;
}

/* With no card it takes no room: the next head's line follows this head at once. */
.list .bcol-body.none {
  padding-bottom: 0;
}

.list .bcol-list {
  gap: 2px;
}

/* A done row ends where the rows above it do. */
.list .bcard.done {
  padding-left: 8px;
  padding-right: 8px;
}

/* Where a dragged card would land: a plate of its own, lit (lib/hud). */
.bslot {
  flex-shrink: 0;
  display: block;
  pointer-events: none;
}

/* A done row's room: its padding and one line of its text. */
.bslot.done {
  padding: 8px 6px;
  font-size: 12.5px;
}

.bslot.done::before {
  content: "\200b";
}

/* At the right end of Up next's head, in both layouts: a card is written from there. It looks as
   the "Add" in a project's Links and Commands heads does (detail.css: text-button). */
.badd {
  flex-shrink: 0;
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
  height: 24px;
  padding: 0 8px;
  font-size: 12px;
  color: var(--text-muted);
}

.badd:hover {
  color: var(--text-strong);
}

.badd svg {
  flex-shrink: 0;
}

.badd-text {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
}

/* A head without room for the column's name, its count and "Add" whole in every language (a
   column as narrow as at the window's first size): "Add" is its plus alone (still its tooltip, and
   read out), and the column's name never gives way to it. */
@container (max-width: 239px) {
  .badd {
    width: 24px;
    padding: 0;
    justify-content: center;
  }

  .badd-text {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
}
</style>
