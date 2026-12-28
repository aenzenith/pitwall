<script setup lang="ts">
import { computed } from "vue";

import AgentMark from "../../components/AgentMark.vue";
import Collapse from "../../components/Collapse.vue";
import Icon from "../../components/Icon.vue";
import Marquee from "../../components/Marquee.vue";
import SectorBar from "../../components/SectorBar.vue";
import Spinner from "../../components/Spinner.vue";
import { agentOf } from "../../lib/agents";
import { cardAgent } from "../../lib/board";
import { serverLines, useAddress } from "../../lib/address";
import { filesShown, toggleFiles } from "../../lib/explorer";
import { HOST_NAMES, clock, codeOf, delta, failedStep, giveLabel, giveRun, giveRunMenu, hostSettings, isHidden, isRed, reviewLine, runCall, runEnd, runGiving, runRefusal, runSub, runTitle, span } from "../../lib/checkpoint";
import { ago, editorName, gitLine, heldLine } from "../../lib/format";
import { t } from "../../lib/i18n";
import { laneRunText, lapAgent, resultLabel, runWaits } from "../../lib/laps";
import { fuels, isWait, lapList, lapOn, tower, tray, trayAgent, unreadRun, waiting, type Lane, type LaneAgent } from "../../lib/overview";
import { cockpitGive } from "../../lib/night/cockpit";
import { isMac, isWindows, keys } from "../../lib/platform";
import { projectAgent } from "../../lib/start";
import { api, now, sessions, snapshot } from "../../lib/store";
import type { Card } from "../../lib/types";
import AddressLine from "../detail/AddressLine.vue";
import { answersHere, bring, editCard, fly, focusLane, giveAtRefill, giveNow, giveWaiting, lapOpen, openProject, refused, review, runHeld, sending, showCrash, skipHeld, unschedule } from "./acts";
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

/** What Bitbucket or GitHub said of the project (Kontrol noktası): its pull request, the reviews asked
 * of the user and its newest run (none while the user hid its red run), while the host's "Show on
 * the Overview" is on. No log here: the run's row opens its call. */
const code = computed(() => {
  const read = props.lane.root ? null : codeOf(props.lane.path);
  return read && hostSettings(read.host)?.overview !== false && (read.pr || (read.run && !isHidden(read)) || read.asks.length) ? read : null;
});
const run = computed(() => (isHidden(code.value) ? null : (code.value?.run ?? null)));
const red = computed(() => failedStep(run.value));
const codeAgent = computed(() => projectAgent(project.value));
/** The run row's right: when it ends, its pace against the last green run, or its length. */
const runRight = computed(() => {
  const r = run.value;
  if (!r) return "";
  if (r.state === "running") {
    const end = runEnd(r);
    return end ? clock(end) : "";
  }
  if (r.state === "ok") return delta(r) ?? (r.ended ? span(r.ended - r.started) : "");
  return r.ended ? span(r.ended - r.started) : "";
});
const runStrip = computed(() => (isRed(run.value) ? "bad" : run.value?.state === "ok" ? "run" : "white"));
const giving = computed(() => runGiving.value.get(props.lane.path) ?? null);
const refusal = computed(() => runRefusal(props.lane.path));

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
          <button type="button" class="ib" data-h="btn" data-quiet :aria-label="t('sessions.openProject')" :title="t('sessions.openProject')" @click="openProject(lane.path)"><Icon name="arrow-up-right" :size="14" /></button>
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

      <!-- Kontrol noktası: the branch's pull request, the reviews asked of the user, the newest run. -->
      <div v-if="code" class="psec kod">
        <div class="pl"><span>{{ t("checkpoint.section") }} · <span lang="en">{{ HOST_NAMES[code.host] }}</span></span><i data-h="rule" data-fade="right" aria-hidden="true"></i></div>
        <div v-if="code.pr" class="prow">
          <Icon name="pull-request" :size="12" class="kpr" />
          <span class="pt"><b>#{{ code.pr.id }} {{ code.pr.title }}</b><small :class="{ okw: code.pr.approvals > 0 && !code.pr.changes }">{{ reviewLine(code) }}</small></span>
        </div>
        <template v-for="ask in code.asks" :key="ask.id">
          <div class="prow kask">
            <Icon name="eye" :size="12" class="keye" />
            <span class="pt"><b>#{{ ask.id }} {{ ask.title }}</b><small>{{ t("checkpoint.ask.line", { who: ask.author }) }}</small></span>
            <span class="num pm kwt">{{ ago(ask.at, now) }}</span>
          </div>
          <div class="kacts">
            <button type="button" data-h="btn" data-tone="warn" class="mb kw" @click="api.hostsOpen(lane.path, 'ask', ask.id)"><Icon name="arrow-up-right" :size="11" />{{ t("checkpoint.ask.review") }}</button>
            <span class="khint">{{ t(`checkpoint.ask.hint.${code.host}`) }}</span>
          </div>
        </template>
        <div
          v-if="run"
          :class="['prow', 'card', 'krun', run.state]"
          :data-strip="runStrip"
          role="button"
          tabindex="0"
          :title="t('checkpoint.run.openTitle')"
          @click="runCall = lane.path"
          @keydown.enter.prevent="runCall = lane.path"
        >
          <span class="kg">
            <Spinner v-if="run.state === 'running'" :size="10" />
            <Icon v-else-if="isRed(run)" name="close" :size="11" />
            <Icon v-else-if="run.state === 'ok'" name="check" :size="11" />
            <Icon v-else name="minus" :size="11" />
          </span>
          <span class="pt"><b>{{ runTitle(run) }}</b><small :class="{ bad: isRed(run) }">{{ runSub(run, now) }}</small></span>
          <span class="num pm">{{ runRight }}</span>
        </div>
        <div v-if="run" class="ksec"><SectorBar :steps="run.steps" labels /></div>
        <div v-if="run?.state === 'nostart'" class="kacts">
          <button type="button" data-h="btn" class="mb" @click="api.hostsOpen(lane.path, 'run')"><Icon name="arrow-up-right" :size="11" />{{ t(`checkpoint.openHost.${code.host}`) }}</button>
          <span class="khint">{{ t("checkpoint.noLog") }}</span>
        </div>
        <div v-if="red" class="kacts">
          <span class="ksplit">
            <button type="button" data-h="btn" :data-tone="codeAgent" class="mb cl" :disabled="!!giving" :aria-busy="giving === 'give'" @click="giveRun(lane.path)"><Spinner v-if="giving === 'give'" :size="11" /><AgentMark v-else :agent="codeAgent" :size="11" />{{ giveLabel(codeAgent) }}</button>
            <button type="button" data-h="btn" :data-tone="codeAgent" class="mb cl only" :aria-label="t('checkpoint.give.more')" :title="t('checkpoint.give.more')" :disabled="!!giving" :aria-busy="giving === 'more'" @click="giveRunMenu(lane.path)"><Spinner v-if="giving === 'more'" :size="10" /><Icon v-else name="chevron-down" :size="10" /></button>
          </span>
          <button type="button" data-h="btn" class="mb" @click="runCall = lane.path">{{ t("checkpoint.details") }}</button>
        </div>
        <Collapse :show="!!refusal">
          <p class="krefusal" role="alert">{{ refusal }}</p>
        </Collapse>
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
          <span class="pt" :title="t('board.cardTitle')"><b>{{ card.title }}</b><small :class="{ bad: refused.has(card.id) }" :title="refused.get(card.id)">{{ refused.get(card.id) ?? t("board.column.queued") }}</small></span>
          <button type="button" data-h="btn" class="mb cl" :data-tone="trayAgent(card)" data-hold @hfire="give($event, card)">{{ t("overview.lane.give") }}</button>
          <button v-if="refillOf(card) !== null" type="button" data-h="btn" class="mb only" :aria-label="refillLabel(card)" :title="refillLabel(card)" @click="giveAtRefill(card)"><Icon name="fuel" :size="12" /></button>
        </div>
        <div v-for="card in parked" :key="card.id" class="prow card" :data-strip="agentOf(card.schedule?.start.agent)" @dblclick="editCard($event, card)">
          <AgentMark :agent="agentOf(card.schedule?.start.agent)" :size="12" />
          <span class="pt" :title="t('board.cardTitle')"><b>{{ card.title }}</b><small :class="{ bad: refused.has(card.id) }" :title="refused.get(card.id)">{{ refused.get(card.id) ?? parkedLine(card) }}</small></span>
          <button type="button" data-h="btn" class="mb cl" :data-tone="agentOf(card.schedule?.start.agent)" :title="t('start.giveNow')" @click="giveWaiting(card)">{{ t("overview.lane.give") }}</button>
          <button type="button" data-h="btn" class="mb only" :aria-label="t('common.cancel')" :title="t('common.cancel')" @click="unschedule(card)"><Icon name="close" :size="11" /></button>
        </div>
      </div>

      <div v-if="laps.length" class="psec">
        <div class="pl"><span>{{ t("laps.nav") }}</span><i data-h="rule" data-fade="right" aria-hidden="true"></i></div>
        <div v-for="{ lap, unread } in laps" :key="lap.id" class="prow">
          <Icon name="laps" :size="12" />
          <span class="pt"><b>{{ lap.name }}</b><small :class="lap.running && runWaits(lap.running) ? ['waits', lapAgent(lap)] : undefined">{{ lap.running ? laneRunText(lap.running, lap) : unread ? resultLabel(unread.result) : moment(lap.nextAt ?? 0, now) }}</small></span>
          <button v-if="unread" type="button" data-h="btn" class="mb" @click="lapOpen(lap.id)">{{ t("laps.result.tabResult") }}</button>
          <button v-else type="button" data-h="btn" class="mb" @click="fly(`lap:${lap.id}`)">{{ t("overview.lane.show") }}</button>
        </div>
      </div>
    </div>
  </div>
</template>

<style>
/* Kontrol noktası's section of the lane's panel (the Overview's own words: the rows, buttons and
   labels above it are OverviewView's). */
.overview .psec.kod .kpr {
  color: var(--ov-dim);
  flex-shrink: 0;
}
.overview .psec.kod .okw {
  color: var(--run-text);
}
.overview .psec.kod .kg {
  width: 12px;
  display: inline-flex;
  justify-content: center;
  flex-shrink: 0;
  color: var(--run-text);
}
.overview .psec.kod .krun {
  cursor: pointer;
}
.overview .psec.kod .krun.failed .kg,
.overview .psec.kod .krun.nostart .kg,
.overview .psec.kod .krun.failed .pm,
.overview .psec.kod .krun.nostart .pm {
  color: var(--crash-text);
}
.overview .psec.kod .krun.running .kg,
.overview .psec.kod .krun.waiting .kg,
.overview .psec.kod .krun.stopped .kg {
  color: var(--ov-dim);
}
.overview .psec.kod .krun.ok .pm {
  color: var(--run-text);
}
.overview .psec.kod .ksplit {
  display: inline-flex;
  gap: 2px;
}
.overview .psec.kod .kwt,
.overview .psec.kod .keye,
.overview .psec.kod .kask small,
.overview .psec.kod .mb.kw {
  color: var(--warn-text);
}
.overview .psec.kod .keye {
  flex-shrink: 0;
}
.overview .psec.kod .khint {
  align-self: center;
  margin-left: 4px;
  font-size: 11px;
  color: var(--ov-dim);
}
.overview .psec.kod .ksec {
  padding: 2px 22px 6px 26px;
}
.overview .psec.kod .ksec .sectors {
  width: 100%;
}
.overview .psec.kod .kacts {
  display: flex;
  gap: 6px;
  padding: 0 4px 4px 26px;
}
.overview .psec.kod .krefusal {
  margin: 0;
  padding: 2px 6px 6px 26px;
  font-size: 11.5px;
  line-height: 1.45;
  color: var(--bad-text);
  user-select: text;
}
:root .overview.holo .psec.kod .mb.cl[data-tone="codex"] {
  color: var(--ov-codex-text);
}
:root .overview.holo .psec.kod .mb.cl[data-tone="antigravity"] {
  color: var(--ov-antigravity-text);
}
</style>
