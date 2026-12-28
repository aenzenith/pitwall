<script setup lang="ts">
import { computed, onMounted, ref } from "vue";

import AgentMark from "../../components/AgentMark.vue";
import Collapse from "../../components/Collapse.vue";
import Icon from "../../components/Icon.vue";
import Spinner from "../../components/Spinner.vue";
import { clockText, percentText } from "../../lib/fuel";
import { language, t } from "../../lib/i18n";
import { agentLeft, agentName, agentsOf, answerNight, coming, estimateOf, eventText, itemLook, loadEstimates, night, nightOpen, projectName, showCard, titleOf, waitsOnUser, type NightShift } from "../../lib/nightShift";
import { dragRegion, isMac } from "../../lib/platform";
import { useSlide } from "../../lib/slide";
import { api, now } from "../../lib/store";
import { agentOf, type Agent } from "../../lib/types";
import NightTracks, { type NightBlock } from "./NightTracks.vue";

/**
 * The night shift set or under way: where it stands, the night's tracks with the moment it is, each
 * card's state, what is left of the agents' weeks and what happened so far. It stops after the
 * cards at work, or ends at once; those cards go on either way.
 */
const props = defineProps<{ shift: NightShift }>();

onMounted(() => void loadEstimates());

const clock = (at: number): string => clockText(at, language.value);
const share = (value: number): string => percentText(value, language.value, value < 10 ? 1 : 0);

const slots = computed(() => new Map(coming.value.map((slot) => [slot.id, slot])));
const rows = computed(() =>
  props.shift.items.map((item) => {
    const agent = agentOf(item.start.agent);
    const slot = slots.value.get(item.card);
    const guessed = item.stage === "waiting" ? estimateOf(item.path, slot?.agent ?? agent).share : null;
    const look = itemLook(item, now.value);
    return {
      item,
      agent,
      title: titleOf(item.card),
      project: projectName(item.path),
      look,
      // A card that only waits its turn says when it is expected.
      when: item.stage === "waiting" && slot?.start && item.why !== "refill" ? `≈ ${clock(slot.start)}` : "",
      cost: item.share !== null ? share(item.share) : guessed !== null ? `≈ ${share(guessed)}` : "",
      waits: waitsOnUser(item),
    };
  }),
);

// A card taken out: those after it slide up into its place.
const list = ref<HTMLElement | null>(null);
useSlide(list, () => rows.value.map((row) => row.item.card).join(), "top");

const sub = computed(() => {
  const { items, begun, starts, ends } = props.shift;
  if (!begun) return [t("night.sub", { count: items.length }), `${clock(starts)} – ${clock(ends)}`].join(" · ");
  const done = items.filter((item) => item.stage === "done").length;
  const waits = rows.value.filter((row) => row.waits).length;
  const queued = items.filter((item) => item.stage === "waiting").length;
  return [clock(now.value), t("night.live.done", { count: done }), waits ? t("night.live.waits", { count: waits }) : "", queued ? t("night.live.queued", { count: queued }) : ""].filter(Boolean).join(" · ");
});

const agents = computed<Agent[]>(() => agentsOf(props.shift.items));

const blocks = computed<NightBlock[]>(() =>
  rows.value.flatMap<NightBlock>(({ item, agent, title }) => {
    const slot = slots.value.get(item.card);
    if (item.stage === "waiting") return slot?.start && slot.end ? [{ id: item.card, agent: slot.agent, title, start: slot.start, end: slot.end, state: slot.known ? "coming" : "guess" }] : [];
    if (item.givenAt === null || item.stage === "back") return [];
    const state = item.stage === "done" ? "over" : item.ask ? "wait" : "live";
    return [{ id: item.card, agent, title, start: item.givenAt, end: item.endedAt ?? (item.ask ? (item.askedAt ?? now.value) : now.value), state }];
  }),
);
const refills = computed(() =>
  agents.value.flatMap((agent) => {
    const at = agentLeft(agent, now.value).refill;
    return at ? [{ agent, at }] : [];
  }),
);
const weeks = computed(() => agents.value.map((agent) => ({ agent, week: agentLeft(agent, now.value).week })));
const events = computed(() => [...props.shift.events].reverse());

/** Another Pitwall runs it: what shows here is how the file had it, and nothing of it is changed here. */
const elsewhere = computed(() => !!night.value?.elsewhere);

const busy = ref<string | null>(null);
async function act(what: string, run: () => Promise<unknown>): Promise<void> {
  if (busy.value) return;
  busy.value = what;
  try {
    await run();
  } catch {
    // The state says what came of it.
  } finally {
    busy.value = null;
  }
}
</script>

<template>
  <div class="night-page">
    <header class="night-bar" data-on-road :data-tauri-drag-region="dragRegion">
      <button type="button" class="night-back" data-h="btn" data-quiet :title="t('night.back')" :aria-label="t('night.back')" @click="nightOpen = false"><Icon name="back" :size="14" /></button>
      <div class="night-heading">
        <h1>{{ t(shift.begun ? "night.live.title" : "night.live.planned") }}</h1>
        <p :title="sub">{{ sub }}</p>
      </div>
      <template v-if="shift.begun">
        <button type="button" class="night-act" data-h="btn" :disabled="!!busy || elsewhere" @click="act('stop', () => api.nightStopping(!shift.stopping))">
          <Spinner v-if="busy === 'stop'" :size="12" />
          <Icon v-else :name="shift.stopping ? 'play' : 'pause'" :size="13" />{{ t(shift.stopping ? "night.goOn" : "night.stopAfter") }}
        </button>
        <button type="button" class="night-act" data-h="btn" data-tone="bad" :disabled="!!busy || elsewhere" @click="act('end', api.nightEnd)">
          <Spinner v-if="busy === 'end'" :size="12" />
          <Icon v-else name="stop" :size="13" />{{ t("night.end") }}
        </button>
      </template>
      <button v-else type="button" class="night-act" data-h="btn" :disabled="!!busy || elsewhere" @click="act('end', api.nightEnd)">
        <Spinner v-if="busy === 'end'" :size="12" />
        <Icon v-else name="close" :size="13" />{{ t("night.cancel") }}
      </button>
    </header>
    <Collapse :show="elsewhere">
      <p class="night-error" role="alert">{{ t("night.elsewhere") }}</p>
    </Collapse>

    <div class="night-cols">
      <div class="night-main">
        <section class="night-tracks" data-h="sheet" data-bend="left" data-cut="4 14 4 14">
          <NightTracks :from="shift.starts" :to="shift.ends" :agents="agents" :blocks="blocks" :refills="refills" :at="shift.begun ? now : null" @pick="showCard" />
        </section>

        <section class="night-cards" data-h="sheet" data-bend="left" data-top="flat" data-cut="4 14 4 14">
          <div class="section-label">{{ t("night.order") }}</div>
          <div class="night-scroll" data-hclip>
            <div ref="list" data-h="list" role="list" :aria-label="t('night.order')">
              <div v-for="row in rows" :key="row.item.card" :data-slide="row.item.card" class="night-row" data-h="row" role="listitem" @dblclick="showCard(row.item.card)">
                <span :class="['place', row.look.tone]"><Icon :name="row.look.icon" :size="13" /></span>
                <span class="mark"><AgentMark :agent="row.agent" :size="14" /></span>
                <span class="words">
                  <b :title="row.title">{{ row.title }}</b>
                  <small>{{ row.project }}<span v-if="row.item.handed" class="chip"> · {{ t("night.handed") }}</span></small>
                </span>
                <span :class="['state', row.look.tone]">{{ row.look.text }}</span>
                <code v-if="row.when">{{ row.when }}</code>
                <code class="cost">{{ row.cost }}</code>
                <button v-if="row.waits" type="button" class="night-act" data-h="btn" :data-tone="row.agent" @click="answerNight(row.item)">{{ t("night.answer") }}</button>
                <button v-else-if="row.item.stage === 'waiting'" type="button" class="icon-btn" data-h="btn" data-quiet :disabled="elsewhere" :title="t('night.remove')" :aria-label="t('night.remove')" @click="api.nightDrop(row.item.card)"><Icon name="close" :size="12" /></button>
                <button v-else type="button" class="icon-btn" data-h="btn" data-quiet :title="t('night.showBoard')" :aria-label="t('night.showBoard')" @click="showCard(row.item.card)"><Icon name="chevron" :size="12" /></button>
              </div>
            </div>
          </div>
        </section>
      </div>

      <section class="night-side" data-h="sheet" data-bend="right" data-cut="14 4 14 4" :aria-label="t('night.week')">
        <div class="night-side-in" data-hclip>
          <div class="section-label">{{ t("night.week") }}</div>
          <div v-for="week in weeks" :key="week.agent" class="night-week">
            <span class="mark" :title="agentName(week.agent)"><AgentMark :agent="week.agent" :size="13" /></span>
            <template v-if="week.week !== null">
              <span data-h="bar" data-max="100" :data-tone="week.agent" :data-v="Math.round(week.week)"></span>
              <code>{{ t("night.weekLeft", { share: percentText(week.week, language) }) }}</code>
            </template>
            <code v-else>{{ t("night.noReadingShort") }}</code>
          </div>
          <p class="night-text faint">{{ t("night.keepLine", { share: percentText(shift.rules.keep, language) }) }}</p>

          <template v-if="events.length">
            <div class="section-label">{{ t("night.log") }}</div>
            <div v-for="(event, i) in events" :key="events.length - i" class="log">
              <code>{{ clock(event.at) }}</code>
              <span>{{ eventText(event) }}</span>
            </div>
          </template>

          <div class="section-label">{{ t(isMac ? "night.machine" : "night.machine.other") }}</div>
          <p class="night-text">{{ t(shift.rules.awake ? "night.awakeLine" : "night.asleepLine") }}</p>
        </div>
      </section>
    </div>
  </div>
</template>

<style scoped src="./reset.css"></style>
<style scoped src="./night-shift.css"></style>
<style scoped>
.night-page {
  flex: 1 1 auto;
  min-width: 0;
  min-height: 0;
  display: flex;
  flex-direction: column;
}

.place {
  display: flex;
  justify-content: center;
}

.place.ok {
  color: var(--run);
}

.place.wait,
.state.wait {
  color: var(--claude-text);
}

.place.live {
  color: var(--text);
}

.state {
  flex-shrink: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 12px;
  color: var(--text-muted);
}

.night-row .cost {
  min-width: 52px;
}

.night-row .night-act {
  height: 24px;
  padding: 0 10px;
  font-size: 12px;
}

/* No room for one line: where the card stands goes under its words. */
@container night-main (max-width: 600px) {
  .night-row {
    flex-wrap: wrap;
    row-gap: 3px;
    height: auto;
    padding-block: 9px;
  }

  .state {
    order: 1;
    width: calc(100% - 56px);
    margin-left: 56px;
  }
}

.log {
  display: flex;
  gap: 12px;
  font-size: 12.5px;
  line-height: 1.5;
  color: var(--text-muted);
}

.log code {
  font-family: var(--font-mono);
  font-size: 11.5px;
  line-height: 19px;
  color: var(--text-subtle);
}

.log span {
  min-width: 0;
  overflow-wrap: anywhere;
}
</style>
