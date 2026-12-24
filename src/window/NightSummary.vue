<script setup lang="ts">
import { computed, onMounted, ref } from "vue";

import AgentMark from "../components/AgentMark.vue";
import Icon from "../components/Icon.vue";
import { useBackdropClose } from "../lib/dialog";
import { openUnfocused, useReturnFocus } from "../lib/dialogFocus";
import { clockText, percentText } from "../lib/fuel";
import { language, t } from "../lib/i18n";
import { agentName, agentsOf, answerNight, askSentence, cardOf, itemLook, projectName, reviewing, showCard, titleOf, waitsOnUser, type NightItem, type NightShift } from "../lib/nightShift";
import { now, snapshot } from "../lib/store";
import { agentOf } from "../lib/types";

/**
 * What came of the night: what waits on the user first, then the cards to review, and those that
 * never started with why. It follows the board as it stands now, so its numbers are the board's.
 * Shown once when the window is up after a shift, and from the board's Night shift again.
 */
const props = defineProps<{ shift: NightShift }>();
const emit = defineEmits<{ close: []; board: [] }>();

const dialog = ref<HTMLDialogElement | null>(null);
const main = ref<HTMLButtonElement | null>(null);
const backdrop = useBackdropClose(dialog);
useReturnFocus();
onMounted(() => openUnfocused(dialog.value, () => main.value));

const clock = (at: number): string => clockText(at, language.value);
/** The hour it ended says good morning; one ended at night, or looked at again, says it is over. */
const title = computed(() => {
  const hour = new Date(props.shift.ended ?? 0).getHours();
  return t(!props.shift.seen && hour >= 4 && hour < 12 ? "night.morning" : "night.over");
});

const here = computed(() => props.shift.items.filter((item) => cardOf(item.card)));
const waits = computed(() => here.value.filter(waitsOnUser));
const review = computed(() => here.value.filter((item) => cardOf(item.card)?.column === "review"));
const working = computed(() => here.value.filter((item) => cardOf(item.card)?.column === "claude" && !waits.value.includes(item)));
const idle = computed(() => here.value.filter((item) => cardOf(item.card)?.column === "queued" && (item.stage === "waiting" || item.stage === "back")));

const totals = computed(() => [
  { key: "review", label: t("night.total.review"), text: String(review.value.length), wait: false },
  { key: "waits", label: t("night.total.waits"), text: String(waits.value.length), wait: waits.value.length > 0 },
  ...agentsOf(props.shift.items.filter((item) => item.givenAt !== null)).flatMap((agent) => {
    const spent = props.shift.spent[agent];
    return spent === undefined ? [] : [{ key: agent, label: agentName(agent), text: t("night.total.spent", { share: percentText(spent, language.value, spent < 10 ? 1 : 0) }), wait: false }];
  }),
]);

/** What a project has uncommitted now: its cards' changes, and any there before. */
function changes(item: NightItem): string {
  const count = snapshot.value?.projects.find((project) => project.path === item.path)?.git?.changes;
  return count ? t("flag.changes", { count }) : "";
}

function open(id: string): void {
  emit("board");
  showCard(id);
  dialog.value?.close();
}

function answer(item: NightItem): void {
  answerNight(item);
  dialog.value?.close();
}

/** One after another: as a card leaves review, the next is picked (lib/nightShift `reviewing`). */
function reviewAll(): void {
  reviewing.value = review.value.map((item) => item.card);
  open(reviewing.value[0]);
}

function showBoard(): void {
  emit("board");
  dialog.value?.close();
}
</script>

<template>
  <dialog ref="dialog" data-hroot="dialog" data-modal data-h="pane" data-cut="10 10 10 10" class="night-summary" :aria-label="title" @close="emit('close')" @pointerdown="backdrop.down" @click="backdrop.click">
    <header class="head">
      <Icon name="sun" :size="14" />
      <b>{{ title }}</b>
      <span class="faint">{{ clock(shift.starts) }} – {{ clock(shift.ended ?? shift.ends) }}</span>
      <span class="gap"></span>
      <button type="button" class="shut" data-h="btn" data-quiet :title="t('common.close')" :aria-label="t('common.close')" @click="dialog?.close()"><Icon name="close" :size="12" /></button>
    </header>

    <div class="body">
      <dl class="totals">
        <div v-for="total in totals" :key="total.key">
          <dt class="section-label">{{ total.label }}</dt>
          <dd :class="{ wait: total.wait }">{{ total.text }}</dd>
        </div>
      </dl>

      <div class="scroll" data-hclip>
        <template v-if="waits.length">
          <div class="section-label">{{ t("night.first") }}</div>
          <div v-for="item in waits" :key="item.card" class="wait-row">
            <Icon name="bell" :size="14" class="bell" />
            <div class="words">
              <b>{{ titleOf(item.card) }}</b>
              <p>{{ askSentence(item) }}</p>
            </div>
            <button type="button" class="control" data-h="btn" :data-tone="agentOf(item.start.agent)" @click="answer(item)">{{ t(item.ask === "question" || item.ask === "permission" ? "night.answer" : "night.bringUp") }}</button>
          </div>
        </template>

        <template v-if="review.length">
          <div class="section-label">{{ t("night.total.review") }}</div>
          <div data-h="list" role="list">
            <div v-for="item in review" :key="item.card" class="line" data-h="row" role="listitem" @click="open(item.card)">
              <AgentMark :agent="agentOf(item.start.agent)" :size="13" />
              <span class="name" :title="titleOf(item.card)">{{ titleOf(item.card) }}</span>
              <span class="faint project">{{ projectName(item.path) }}</span>
              <span v-if="item.half" class="faint">{{ t("night.half") }}</span>
              <span class="faint">{{ changes(item) }}</span>
              <button type="button" class="go" data-h="btn" data-quiet :aria-label="titleOf(item.card)" @click.stop="open(item.card)"><Icon name="chevron" :size="12" /></button>
            </div>
          </div>
        </template>

        <template v-for="part in [{ key: 'working', label: t('night.stillWorking'), items: working }, { key: 'idle', label: t('night.notGiven'), items: idle }]" :key="part.key">
          <template v-if="part.items.length">
            <div class="section-label">{{ part.label }}</div>
            <div data-h="list" role="list">
              <div v-for="item in part.items" :key="item.card" class="line" data-h="row" role="listitem" @click="open(item.card)">
                <AgentMark :agent="agentOf(item.start.agent)" :size="13" />
                <span class="name" :title="titleOf(item.card)">{{ titleOf(item.card) }}</span>
                <span class="faint why">{{ itemLook(item, now).text }}</span>
                <button type="button" class="go" data-h="btn" data-quiet :aria-label="titleOf(item.card)" @click.stop="open(item.card)"><Icon name="chevron" :size="12" /></button>
              </div>
            </div>
          </template>
        </template>

        <p v-if="!waits.length && !review.length && !working.length && !idle.length" class="nothing">{{ t("night.nothing") }}</p>
      </div>

      <div class="acts">
        <button v-if="review.length" ref="main" type="button" class="control" data-h="btn" data-primary @click="reviewAll"><Icon name="eye" :size="12" />{{ t("night.reviewAll") }}</button>
        <button type="button" class="control" data-h="btn" @click="showBoard"><Icon name="board" :size="12" />{{ t("night.showBoard") }}</button>
      </div>
    </div>
  </dialog>
</template>

<style scoped src="./dialog.css"></style>
<style scoped>
.night-summary {
  width: 700px;
  max-width: calc(100vw - 40px);
  max-height: calc(100vh - 60px);
  padding: 0;
  font-size: 13px;
}

.night-summary[open] {
  display: flex;
  flex-direction: column;
}

.head {
  flex-shrink: 0;
  height: 40px;
  display: flex;
  align-items: center;
  gap: 9px;
  padding: 0 10px 0 18px;
  border-bottom: 1px solid var(--line);
}

.head b {
  font-size: 13.5px;
  font-weight: 600;
}

.gap {
  flex: 1;
}

.shut,
.go {
  width: 24px;
  height: 24px;
  display: grid;
  place-items: center;
  flex-shrink: 0;
}

.faint {
  font-size: 12px;
  color: var(--text-subtle);
  white-space: nowrap;
}

.body {
  min-height: 0;
  display: flex;
  flex-direction: column;
  padding: 18px 18px 17px;
}

.totals {
  flex-shrink: 0;
  display: flex;
  flex-wrap: wrap;
  gap: 14px 34px;
  margin: 0 0 4px;
}

.totals dd {
  margin: 5px 0 0;
  font-size: 20px;
  font-weight: 600;
  font-variant-numeric: tabular-nums;
}

.wait {
  color: var(--claude-text);
}

.scroll {
  min-height: 0;
  overflow-y: auto;
}

.scroll > .section-label {
  margin: 18px 0 7px;
}

.wait-row {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 9px 0;
  border-top: 1px solid var(--line);
}

.bell {
  flex-shrink: 0;
  align-self: flex-start;
  margin-top: 2px;
  color: var(--claude-text);
}

.words {
  flex: 1;
  min-width: 0;
}

.words b {
  font-weight: 550;
  overflow-wrap: anywhere;
}

.words p,
.nothing {
  margin: 3px 0 0;
  font-size: 12.5px;
  line-height: 1.45;
  color: var(--text-muted);
}

.nothing {
  margin-top: 18px;
}

.line {
  display: flex;
  align-items: center;
  gap: 10px;
  height: 36px;
  padding: 0 8px 0 10px;
}

.name {
  flex: 1 1 auto;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.project,
.why {
  overflow: hidden;
  text-overflow: ellipsis;
}

.acts {
  flex-shrink: 0;
  display: flex;
  gap: 8px;
  margin-top: 16px;
}

.acts .control,
.wait-row .control {
  display: inline-flex;
  align-items: center;
  gap: 7px;
  height: 28px;
  padding: 0 12px;
}
</style>
