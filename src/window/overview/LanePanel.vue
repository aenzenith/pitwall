<script setup lang="ts">
import { computed } from "vue";

import AgentMark from "../../components/AgentMark.vue";
import Icon from "../../components/Icon.vue";
import Marquee from "../../components/Marquee.vue";
import { agentOf } from "../../lib/agents";
import { cardAgent } from "../../lib/board";
import { serverLines, useAddress } from "../../lib/address";
import { filesShown, toggleFiles } from "../../lib/explorer";
import { editorName, gitLine, heldLine } from "../../lib/format";
import { t } from "../../lib/i18n";
import { resultLabel } from "../../lib/laps";
import { fuels, isWait, lapList, lapOn, tower, tray, trayAgent, unreadRun, waiting, type Lane, type LaneAgent } from "../../lib/overview";
import { cockpitGive } from "../../lib/night/cockpit";
import { isMac, isWindows, keys } from "../../lib/platform";
import { api, now, sessions, snapshot } from "../../lib/store";
import type { Card } from "../../lib/types";
import AddressLine from "../detail/AddressLine.vue";
import { answersHere, bring, editCard, fly, focusLane, giveAtRefill, giveNow, giveWaiting, lapOpen, openProject, review, runHeld, sending, showCrash, skipHeld, unschedule } from "./acts";
import { length, moment, stateOf } from "./words";

/**
 * The lane looked at, in the right column in place of what is ahead: its project (the way to it,
 * its editor and its files, its server and address, the commands held for the go-ahead, each
 * agent's session with the way to bring it up), then its cards on the board and its laps. The
 * projects folder's lane (`Lane.root`) has no server, Git line, board or Files window: Finder, its
 * agents and its laps.
 */
const props = defineProps<{ lane: Lane }>();

const project = computed(() => props.lane.project);

/** The server's light (the kit's dot): its state's tone. */
const DOT_TONE: Record<string, string> = { running: "run", crashed: "bad", busy: "warn", stopped: "idle" };
/** Its place in the tower, the number its key (1–9) has there. */
const index = computed(() => tower.value.findIndex((lane) => lane.path === props.lane.path));

const editorLabel = computed(() => t("detail.openInEditorName", { editor: editorName(snapshot.value?.settings.editor) }));
const revealLabel = computed(() => t(isMac ? "files.reveal.mac" : isWindows ? "files.reveal.windows" : "files.reveal.linux"));

/** The projects folder's own button: the folder in Finder. */
function reveal(): void {
  void api.revealFolder(props.lane.path).catch(() => undefined);
}

const address = useAddress(() => project.value);
const server = computed(() => serverLines(project.value, address.value, now.value));

/** The commands that started with the server and wait for the user: a box each, under it. */
const held = computed(() => project.value.commands.flatMap((command) => (command.held ? [{ ...command, why: heldLine(command.held) }] : [])));

/** A session's name, as the Sessions page lists it. */
function titleOf(agent: LaneAgent): string {
  if (!agent.session) return "";
  return sessions.value?.sessions.find((row) => row.id === agent.session)?.title ?? "";
}

/** The cards of the lane on the board: in review, up next, waiting for a refill. */
const reviews = computed(() => props.lane.reviews);
const next = computed(() => tray.value.filter((card) => card.path === props.lane.path && !sending.value.has(card.id)));
const parked = computed(() => waiting.value.filter((card) => card.path === props.lane.path && !sending.value.has(card.id)));

/** The refill a card up next can wait for: its agent's, when that refill is known. */
function refillOf(card: Card): number | null {
  const agent = trayAgent(card);
  return fuels.value.find((fuel) => fuel.agent === agent && fuel.schedulable && fuel.refill !== null)?.refill ?? null;
}

/** The refill's button is a mark, as the card's title needs the row: its words, with the refill's
 * time, are its name and tooltip. */
function refillLabel(card: Card): string {
  const at = refillOf(card);
  return at === null ? "" : t("overview.road.giveAtRefill", { time: moment(at, now.value) });
}

/** Ver: in the cockpit it charges, and the card goes down to its lane as a light while it is
 * given; else it is given at once. */
function give(event: MouseEvent, card: Card): void {
  cockpitGive(event.currentTarget as HTMLElement, () => giveNow(card));
}

function parkedLine(card: Card): string {
  if (!card.schedule) return "";
  if (card.schedule.line) return t("start.waitsTurn");
  return t("overview.lane.waitsRefill", { time: moment(card.schedule.at, now.value) });
}

/** The lane's laps that run, are to come or ended with a result not opened yet; with that run
 * (`unread`) while none goes: its row says how it ended and opens it. */
const laps = computed(() =>
  lapList.value
    .filter((lap) => lapOn(lap.place, props.lane))
    .map((lap) => ({ lap, unread: lap.running ? null : unreadRun(lap) }))
    .filter(({ lap, unread }) => lap.running || unread || (lap.on && !lap.paused && lap.nextAt !== null)),
);
</script>

<template>
  <div class="proj">
    <div class="gh">
      <span>{{ t("overview.lane", { n: index + 1 }) }}</span>
      <button type="button" class="xb" data-h="btn" data-quiet :aria-label="t('common.close')" :title="t('common.close')" @click="focusLane(null)"><Icon name="close" :size="12" /></button>
    </div>
    <i class="ghr" data-h="rule" data-fade="right" aria-hidden="true"></i>
    <div class="pscroll" data-hclip>
      <div class="pn">
        <span class="pname">{{ lane.name }}</span>
        <span v-if="lane.root" class="picons">
          <button type="button" class="ib" data-h="btn" data-quiet :aria-label="revealLabel" :title="revealLabel" @click="reveal"><Icon name="folder-open" :size="14" /></button>
        </span>
        <span v-else class="picons">
          <button type="button" class="ib" data-h="btn" data-quiet :aria-label="t('switcher.goToProject')" :title="t('switcher.goToProject')" @click="openProject(lane.path)"><Icon name="arrow-up-right" :size="14" /></button>
          <button type="button" class="ib" data-h="btn" data-quiet :aria-label="editorLabel" :title="editorLabel" @click="api.openEditor(lane.path)"><Icon name="editor" :size="14" /></button>
          <button
            type="button"
            data-h="btn"
            data-quiet
            data-sel
            :class="['ib', { on: filesShown(lane.path) }]"
            :aria-pressed="filesShown(lane.path)"
            data-files-toggle
            :aria-label="t('files.title')"
            :title="t('files.toggle', { keys: keys('mod+Shift+E') })"
            @click="toggleFiles(lane.path)"
          >
            <Icon name="folder" :size="14" />
          </button>
        </span>
      </div>
      <div v-if="project.git" class="pgit num"><Icon name="source-control" :size="12" />{{ gitLine(project.git) }}</div>

      <div v-if="!lane.root" class="psec">
        <div class="pl"><span>{{ t("overview.lane.server") }}</span><i data-h="rule" data-fade="right" aria-hidden="true"></i></div>
        <div class="prow">
          <i :class="['dot', project.status]" data-h="dot" data-ring :data-tone="DOT_TONE[project.status] ?? 'idle'" aria-hidden="true"></i>
          <span class="pt"><b>{{ server.title }}</b><small :class="{ bad: project.status === 'crashed' }"><Marquee :text="server.sub" /></small></span>
          <button v-if="project.status === 'crashed'" type="button" data-h="btn" class="mb" @click="showCrash(lane.path)"><Icon name="terminal" :size="11" />{{ t("detail.output") }}</button>
        </div>
        <!-- The address, and the server's own buttons (start, stop, restart) at its end. -->
        <div class="paddr"><AddressLine :project="project" :address="address" compact /></div>
        <!-- A command that started with the server and waits: what it is and why in its tooltip, the
             way to run it or let it be. -->
        <div v-for="command in held" :key="command.id" class="prow held" role="group" :aria-label="t('detail.held.name', { name: command.name })" :title="`${command.command} · ${command.why}`">
          <Icon name="clock" :size="12" />
          <span class="pt"><b>{{ t("detail.held.name", { name: command.name }) }}</b></span>
          <button type="button" data-h="btn" class="mb" @click="skipHeld(lane.path, command.id)">{{ t("detail.skip") }}</button>
          <button type="button" data-h="btn" :data-tone="command.held === 'user' ? 'run' : undefined" :class="['mb', { rn: command.held === 'user' }]" @click="runHeld(lane.path, command.id)">{{ t("common.run") }}</button>
        </div>
      </div>

      <div v-if="lane.agents.length" class="psec">
        <div class="pl"><span>{{ t("settings.agents") }}</span><i data-h="rule" data-fade="right" aria-hidden="true"></i></div>
        <div v-for="agent in lane.agents" :key="agent.key" :class="['prow', 'agent', agent.agent, agent.state]">
          <AgentMark :agent="agent.agent" :size="12" />
          <span class="pt"><b>{{ stateOf(agent) }}</b><small v-if="titleOf(agent)">{{ titleOf(agent) }}</small></span>
          <span v-if="agent.since !== null" class="num pm">{{ length(now - agent.since) }}</span>
          <button v-if="!agent.session && agent.state === 'finished'" type="button" data-h="btn" class="mb" @click="api.markSeen(lane.path)">{{ t("detail.markSeen") }}</button>
          <button v-else-if="agent.session || isWait(agent.state)" type="button" data-h="btn" :class="['mb', { cl: isWait(agent.state) }]" :data-tone="isWait(agent.state) ? agent.agent : undefined" :title="answersHere(agent) ? t('overview.call.openTitle') : agent.session ? t('sessions.action.bringUpTitle') : undefined" @click="bring(lane, agent)">
            {{ agent.state === "finished" && answersHere(agent) ? t("overview.radio.read") : t("sessions.action.bringUp") }}
          </button>
        </div>
      </div>

      <div v-if="reviews.length || next.length || parked.length" class="psec">
        <div class="pl"><span>{{ t("board.nav") }}</span><i data-h="rule" data-fade="right" aria-hidden="true"></i></div>
        <div v-for="card in reviews" :key="card.id" class="prow card" :data-strip="cardAgent(card)" @dblclick="editCard($event, card)">
          <Icon name="board" :size="12" />
          <span class="pt" :title="t('board.cardTitle')"><b>{{ card.title }}</b><small>{{ t("board.column.review") }}</small></span>
          <button type="button" data-h="btn" class="mb" @click="review(card)">{{ t("overview.road.review") }}</button>
        </div>
        <div v-for="card in next" :key="card.id" class="prow card" :data-strip="trayAgent(card)" @dblclick="editCard($event, card)">
          <AgentMark :agent="trayAgent(card)" :size="12" />
          <span class="pt" :title="t('board.cardTitle')"><b>{{ card.title }}</b><small>{{ t("board.column.queued") }}</small></span>
          <button type="button" data-h="btn" class="mb cl" :data-tone="trayAgent(card)" data-hold @hfire="give($event, card)">{{ t("overview.lane.give") }}</button>
          <button v-if="refillOf(card) !== null" type="button" data-h="btn" class="mb only" :aria-label="refillLabel(card)" :title="refillLabel(card)" @click="giveAtRefill(card)"><Icon name="fuel" :size="12" /></button>
        </div>
        <div v-for="card in parked" :key="card.id" class="prow card" :data-strip="agentOf(card.schedule?.start.agent)" @dblclick="editCard($event, card)">
          <AgentMark :agent="agentOf(card.schedule?.start.agent)" :size="12" />
          <span class="pt" :title="t('board.cardTitle')"><b>{{ card.title }}</b><small>{{ parkedLine(card) }}</small></span>
          <button type="button" data-h="btn" class="mb cl" :data-tone="agentOf(card.schedule?.start.agent)" :title="t('start.giveNow')" @click="giveWaiting(card)">{{ t("overview.lane.give") }}</button>
          <button type="button" data-h="btn" class="mb only" :aria-label="t('common.cancel')" :title="t('common.cancel')" @click="unschedule(card)"><Icon name="close" :size="11" /></button>
        </div>
      </div>

      <div v-if="laps.length" class="psec">
        <div class="pl"><span>{{ t("laps.nav") }}</span><i data-h="rule" data-fade="right" aria-hidden="true"></i></div>
        <div v-for="{ lap, unread } in laps" :key="lap.id" class="prow">
          <Icon name="laps" :size="12" />
          <span class="pt"><b>{{ lap.name }}</b><small>{{ lap.running ? t("overview.road.lapRunning") : unread ? resultLabel(unread.result) : moment(lap.nextAt ?? 0, now) }}</small></span>
          <button v-if="unread" type="button" data-h="btn" class="mb" @click="lapOpen(lap.id)">{{ t("laps.result.tabResult") }}</button>
          <button v-else type="button" data-h="btn" class="mb" @click="fly(`lap:${lap.id}`)">{{ t("overview.lane.show") }}</button>
        </div>
      </div>
    </div>
  </div>
</template>
