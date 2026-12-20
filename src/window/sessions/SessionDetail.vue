<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, ref, shallowRef, watch } from "vue";

import AgentMark from "../../components/AgentMark.vue";
import ClaudeSpark from "../../components/ClaudeSpark.vue";
import Icon from "../../components/Icon.vue";
import Markdown from "../../components/Markdown.vue";
import Spinner from "../../components/Spinner.vue";
import { agentName } from "../../lib/agents";
import { clock, duration } from "../../lib/day";
import { partOf } from "../../lib/agentParts";
import { agentKey, agentsKey, ago, editorName, homePath, namesAgent } from "../../lib/format";
import type { Shot } from "../../lib/cardImages";
import { compactText, moneyText } from "../../lib/fuel";
import { KIT } from "../../lib/hud/kit";
import { language, t, type Key } from "../../lib/i18n";
import { revealTab } from "../../lib/panel";
import { stamp, type Period } from "../../lib/period";
import { dragRegion, isMac, isWindows } from "../../lib/platform";
import { bringKeys, endedAt, finishedWaits, lastActive, modelsText, runsElsewhere, sessionTerminal, sessionTitle, unlinkedEditor } from "../../lib/sessions";
import { panelPlaces, snapshot } from "../../lib/store";
import { agentOf, type Agent, type CardClickUp as CardTask, type ClickUpOpening, type SessionRow, type TerminalView } from "../../lib/types";
import CardClickUp from "../board/CardClickUp.vue";
import CardImages from "../board/CardImages.vue";
import OriginLabel from "./OriginLabel.vue";
import RadioCalls from "./RadioCalls.vue";
import SessionDay from "./SessionDay.vue";
import SessionNotice from "./SessionNotice.vue";

/**
 * One session: what it is doing, its day and its tokens, what Claude last said in it, and when it
 * runs in one of Pitwall's terminals, a button that shows that tab in the terminal panel
 * (TerminalPanel). The Sessions page's details, and a board card's once it has a session.
 * Claude's state reads as a project's Claude card does (detail/ClaudeCard), its one button the
 * same; bringing it up and opening its project are the list's (double-click, Enter, the
 * context menu). `others`: the other sessions of its project that wait on you (seen is kept per
 * project); `terminal`: the Pitwall terminal it runs in, as
 * the caller knows it (a board card's; null: none), left out: the one its origin names; `note`:
 * a board card's note, shown once its work is over, with `images`, the images it names; `card`
 * and `clickup`: a board card's id and its ClickUp task, shown as the card's own details show it;
 * `lastMessage`: what Claude last said in it (Markdown); `period`: the days the page shows (left
 * out: today), whose hours its day is, and looking back its tokens, today's alone, are left out.
 * A Codex session's reads the same, under Codex's name and mark, in Codex's words. `chat`: it
 * can be continued in a chat (a Claude session that runs nowhere), "Sohbette aç" beside its other
 * ways (`chatBusy` while that chat opens).
 */
const props = defineProps<{
  row: SessionRow;
  /** The sessions as listed: a finished turn held back by an open question isn't offered. */
  rows: SessionRow[];
  now: number;
  others: number;
  terminal?: TerminalView | null;
  note?: string;
  images?: Shot[];
  card?: string;
  clickup?: CardTask | null;
  /** A task being opened from that card, and whether it may open one (`offerTask`). */
  clickupOpening?: ClickUpOpening | null;
  offerTask?: boolean;
  lastMessage?: string;
  period?: Period;
  chat?: boolean;
  chatBusy?: boolean;
  /** The Sessions page's row of ways under the card: bring it up (or open it again) and its project,
   * as the row's menu does (`bringBusy` while it comes up). The board shows its own. */
  actions?: boolean;
  bringBusy?: boolean;
  /** Nothing selected on the Sessions page: the sheet stays, its face blank (`row`: the session it
   * showed last), so that it turns over as one sheet, as the canvas's does. */
  blank?: boolean;
}>();
const emit = defineEmits<{ markSeen: []; chat: []; bring: []; project: [] }>();

/* ---------- the sheet turning over (the canvas's pages/sessions.js: pick, goDay) ---------- */

/** What the sheet shows: the props as they were until the sheet stands edge on. Another session (or
 * other days) picked on the Sessions page turns the sheet over its middle (KIT.fold, 0.3 s; 0.42 s for
 * the days), the old face fading as it turns and the new one put in at the half; the day's track and
 * the fuel's split then draw in again from that moment (`sweep`, the kit's clock). Anything else
 * (a tick of the clock, the session's own state) goes straight in. The board's details don't turn. */
const sheet = ref<HTMLElement | null>(null);
const scroller = ref<HTMLElement | null>(null);
const take = () => ({ ...props });
const face = shallowRef(take());
/** When the sheet last turned, on the kit's clock (-9: never, the sheet's own entrance reveals). */
const sweep = ref(-9);
let folding = false;
let swapped = false;
let again = false;
let alive = true;
/** The sheet turns with the page's days (`turnDays`) and hasn't reached its half. */
let following = false;

function swap(): void {
  swapped = true;
  const turned = face.value.row.id !== props.row.id || !!face.value.blank !== !!props.blank;
  face.value = take();
  sweep.value = KIT.time;
  if (turned) void nextTick(() => scroller.value?.scrollTo({ top: 0 }));
}

function ended(): void {
  folding = false;
  following = false;
  if (again && alive) {
    again = false;
    swap();
  }
}

watch(take, (next) => {
  const was = face.value;
  // Another session, or none: the sheet turns as for a pick.
  const other = next.row.id !== was.row.id || !!next.blank !== !!was.blank;
  const turn = other || next.period !== was.period;
  if (folding) {
    // Turning with the page's days, the new ones go straight in: the page puts them in at the
    // list's half, while this face stands faded (the canvas's goDay draws the details with the list).
    if (following) {
      face.value = next;
      if (turn) sweep.value = KIT.time;
      if (other) void nextTick(() => scroller.value?.scrollTo({ top: 0 }));
      return;
    }
    // Before the half the swap takes the latest; after it, a new pick is put in when the turn ends.
    if (swapped) {
      if (turn) again = true;
      else face.value = next;
    }
    return;
  }
  const el = sheet.value;
  if (!turn || !props.actions || !el || !KIT.started) {
    face.value = next;
    return;
  }
  folding = true;
  swapped = false;
  KIT.fold(el, swap, { dur: other ? 0.3 : 0.42, done: ended });
});
onBeforeUnmount(() => (alive = false));

/** The Sessions page turning over to other days (the canvas's goDay): this sheet turns with the
 * list's, over `dur`, and takes the days as the page puts them in. A sheet turning already goes on
 * as it is, and takes them as any turn does. */
function turnDays(dur: number): void {
  const el = sheet.value;
  if (folding || !props.actions || !el || !KIT.started) return;
  folding = true;
  swapped = false;
  following = true;
  KIT.fold(
    el,
    () => {
      swapped = true;
      following = false;
    },
    { dur, done: ended },
  );
}
defineExpose({ turnDays });

/* ---------- the fuel's split (the canvas's splitPainter) ---------- */

const out3 = (x: number): number => 1 - (1 - Math.min(1, Math.max(0, x))) ** 3;

/** Input, output, cache written, cache read: their shares as the fuel's split, each a step fainter. */
const parts = computed(() => {
  const s = face.value.row.spend;
  if (!s || s.tokens.total <= 0) return [];
  return [s.tokens.input, s.tokens.output, s.tokens.cacheWrite, s.tokens.cacheRead].map((v, k) => ({ k, v: Math.max(0, v) })).filter((p) => p.v > 0);
});
const SHADE = [0.95, 0.75, 0.5, 0.26];

const split = ref<HTMLElement | null>(null);
/** The split grows from the left, a quarter second after the sheet turned or came in, over 0.6 s. */
// eslint-disable-next-line @typescript-eslint/no-explicit-any
function paintSplit(g: any): void {
  const list = parts.value;
  if (!list.length) return;
  const { put, R, ent, time, still } = g;
  const total = list.reduce((n, p) => n + p.v, 0);
  const rev = still ? 1 : out3((time - Math.max(g.born, sweep.value) - 0.25) / 0.6);
  if (rev < 1) g.animate();
  const cy = R.y + R.h / 2;
  const gap = 2;
  let x = R.x;
  for (const p of list) {
    const w = Math.max(2, (p.v / total) * R.w * rev);
    put(0, x + w / 2, cy, Math.max(0.6, w / 2 - gap / 2), R.h / 2, face.value.row.agent, SHADE[p.k] * 0.62 * ent, 0, 0, 0.4, 0, 0, 3);
    x += w;
  }
}
watch(split, (now, was) => {
  if (was) KIT.paint(was, null);
  if (now) KIT.paint(now, paintSplit);
});
onBeforeUnmount(() => split.value && KIT.paint(split.value, null));

/** What bringing it up does, in the menu's words, and the mark beside them. */
const bring = computed(() => bringKeys(face.value.row));
const bringIcon = computed(() => (bring.value.label === "sessions.action.reopenTerminal" ? "terminal" : bring.value.label === "common.openInEditor" ? "editor" : "arrow-up-right"));

const title = computed(() => sessionTitle(face.value.row));
/** Only Pitwall's own terminals are shown from here; a session running anywhere else stays a summary. */
const ownTerminal = computed(() => (face.value.terminal === undefined ? sessionTerminal(face.value.row, panelPlaces.value) : face.value.terminal));

/** Its tab in the terminal panel, open, the keyboard in it. */
function showTerminal(): void {
  const id = ownTerminal.value?.id;
  if (id === undefined) return;
  const project = panelPlaces.value.find((p) => p.terminals.some((term) => term.id === id));
  revealTab(project?.path ?? face.value.row.path ?? face.value.row.folder, id);
}
const waiting = computed(() => face.value.row.phase === "waiting");
const permission = computed(() => waiting.value && face.value.row.turn?.kind === "permission");
const elsewhere = computed(() => runsElsewhere(face.value.row));
/** Where it runs isn't known, and it isn't ended (an ended one reopens either way): with no
 * process running it, it opens again in a Pitwall terminal. */
const unknown = computed(() => face.value.row.origin.kind === "unknown" && face.value.row.phase !== "ended");
/** Where an ended one ran, when that is known, as its row says it: of an earlier day's it isn't. */
const placed = computed(() => face.value.row.phase !== "ended" || face.value.row.origin.kind !== "unknown");

const spark = computed(() => (waiting.value ? "waiting" : face.value.row.phase === "working" ? "working" : "quiet"));

const agent = computed<Agent>(() => agentOf(face.value.row.agent));
/** Its agent's section: Claude's as it always was, another's by its name. */
const section = computed(() => (partOf(agent.value).bare ? t("window.col.claude") : agentName(agent.value)));

/** The card's head while its agent works or waits, in each agent's words. */
type CardWords = { permissionTool: Key; permission: Key; asking: Key; finished: Key; working: Key };
const CARD_WORDS: Record<Agent, CardWords> = {
  claude: { permissionTool: "sessions.card.permissionTool", permission: "detail.claudePermission", asking: "detail.claudeAsking", finished: "detail.claudeFinished", working: "detail.claudeWorking" },
  codex: {
    permissionTool: "sessions.card.permissionTool.codex",
    permission: "sessions.card.permission.codex",
    asking: "sessions.card.asking.codex",
    finished: "sessions.card.finished.codex",
    working: "sessions.card.working.codex",
  },
};

const cardTitle = computed(() => {
  const row = face.value.row;
  const words = CARD_WORDS[agent.value];
  switch (row.phase) {
    case "waiting": {
      const kind = row.turn?.kind;
      if (kind === "permission") return row.tool ? t(words.permissionTool, { tool: row.tool }) : t(words.permission);
      if (kind === "asking") return t(words.asking);
      return kind === "finished" ? t(words.finished) : t("sessions.status.waiting");
    }
    case "working":
      return t(words.working);
    case "idle":
      return t("sessions.card.idle");
    case "ended":
      return t("sessions.card.ended");
  }
});

const cardSub = computed(() => {
  const row = face.value.row;
  const now = face.value.now;
  switch (row.phase) {
    case "waiting": {
      const at = row.turn?.at ?? row.since;
      if (!row.turn || !at) return "";
      return row.turn.kind === "finished" ? t("detail.notLookedAt", { ago: ago(at, now) }) : t("sessions.card.waitingFor", { duration: duration(Math.max(now - at, 1)) });
    }
    case "working":
      return row.since ? t("sessions.card.workingFor", { duration: duration(Math.max(now - row.since, 1)) }) : t("detail.workingHint");
    case "idle": {
      const at = lastActive(row);
      return at ? t("sessions.card.lastActive", { ago: ago(at, now) }) : "";
    }
    case "ended": {
      const at = endedAt(row);
      if (!at) return "";
      // On another day, the day goes with the time.
      const when = stamp(at, now);
      return when === clock(at) ? t("sessions.card.endedAt", { time: when }) : t("sessions.status.ended", { time: when });
    }
  }
});

/** What "Mark as seen" does to the project's other waiting sessions: said only beside that button. */
/** "Mark as seen" is offered on a finished turn only: an open question or permission prompt keeps
 * waiting through it. */
const seeable = computed(() => finishedWaits(face.value.row, face.value.rows));
const seenHint = computed(() => (seeable.value && face.value.others > 0 ? t("sessions.seenOthers", { count: face.value.others, project: face.value.row.project }) : ""));

/** Why it can't be brought up: an editor window without the extension, or another app. Codex's
 * (never by its name: where it runs is known only in Pitwall's own tabs) opens in a new tab here
 * all the same. */
const elsewhereNotice = computed(() => {
  const origin = face.value.row.origin;
  if (!partOf(agent.value).seenElsewhere) return { tag: t("sessions.elsewhere.tag"), title: t("sessions.elsewhere.titleUnnamed"), body: t(agentKey("sessions.elsewhere.body", agent.value)) };
  if (unlinkedEditor(origin)) {
    return { tag: t("sessions.unlinked.tag"), title: t("sessions.unlinked.title", { editor: editorName(snapshot.value?.settings.editor) }), body: t("sessions.unlinked.body") };
  }
  const title = origin.kind === "terminal" && origin.app ? t("sessions.elsewhere.title", { app: origin.app }) : t("sessions.elsewhere.titleUnnamed");
  return { tag: t("sessions.elsewhere.tag"), title, body: t("sessions.elsewhere.body") };
});

const system = isWindows ? "Windows" : "Linux";

/* ---------- fuel ---------- */

const spend = computed(() => (face.value.row.spend && face.value.row.spend.tokens.total > 0 ? face.value.row.spend : null));

const fuel = computed(() => {
  const s = spend.value;
  if (!s) return null;
  const lang = language.value;
  const count = (n: number): string => compactText(n, lang);
  return {
    models: modelsText(s) || "—",
    total: s.costUsd > 0 || s.priced ? t("sessions.fuel.total", { tokens: count(s.tokens.total), cost: moneyText(s.costUsd, "USD", lang) }) : t("sessions.fuel.tokens", { value: count(s.tokens.total) }),
    // Codex's words name no cache write: it has none.
    breakdown: t(agentKey("sessions.fuel.breakdown", agent.value), { input: count(s.tokens.input), output: count(s.tokens.output), write: count(s.tokens.cacheWrite), read: count(s.tokens.cacheRead) }),
  };
});
</script>

<template>
  <section ref="sheet" class="detail" data-h="sheet" data-bend="right" data-cut="14 4 14 4" data-grid="0 0 0 0" :aria-label="t('sessions.details')">
    <!-- 100px: its line meets the line under the list's filter bar.
         The name and lines under it drag the window. Blank (nothing selected), the head and the body
         stay, empty: a turning sheet's fold styles its children, and new ones would show unturned. -->
    <header class="head" :data-tauri-drag-region="dragRegion">
      <template v-if="!face.blank">
      <div class="name" :title="title">{{ title }}</div>
      <div class="where">
        <span class="project">{{ face.row.project }}</span>
        <span v-if="!face.row.path" class="outside">{{ t("sessions.outside") }}</span>
        <template v-if="namesAgent">
          <span class="dot" aria-hidden="true">·</span>
          <span class="agent"><AgentMark :agent="face.row.agent" :size="12" />{{ agentName(face.row.agent) }}</span>
        </template>
        <template v-if="placed">
          <span class="dot" aria-hidden="true">·</span>
          <OriginLabel :origin="face.row.origin" :project="face.row.project" :agent="face.row.agent" long />
        </template>
      </div>
      <div class="path" :title="face.row.folder">{{ homePath(face.row.folder) }}</div>
      </template>
    </header>

    <div ref="scroller" class="body">
      <template v-if="!face.blank">
      <section class="block" :aria-label="section">
        <div class="section-label">{{ section }}</div>
        <div :class="['card', { hot: waiting }]" data-h="pane" data-cut="4 4 4 4" :data-state="waiting ? 'wait' : 'idle'" :data-agent="face.row.agent">
          <ClaudeSpark :agent="face.row.agent" :state="spark" :lock="permission" />
          <div class="card-text">
            <span class="card-title">{{ cardTitle }}</span>
            <span v-if="cardSub" class="card-sub">{{ cardSub }}</span>
          </div>
          <button
            v-if="seeable"
            type="button"
            class="seen"
            data-h="btn"
            :title="t(agentsKey('sessions.seenTitle'), { project: face.row.project })"
            :aria-describedby="seenHint ? 'session-seen-hint' : undefined"
            @click="emit('markSeen')"
          >
            {{ t("detail.markSeen") }}
          </button>
        </div>
        <p v-if="seenHint" id="session-seen-hint" class="hint">{{ seenHint }}</p>
        <!-- Its ways, as the row's menu has them: its own tab, else up where it runs (or open again);
             a chat; its project. -->
        <div v-if="ownTerminal || face.chat || face.actions" class="acts">
          <button v-if="ownTerminal" type="button" class="act" data-h="btn" @click="showTerminal"><Icon name="terminal" :size="13" />{{ t("sessions.showTerminal") }}</button>
          <button v-else-if="face.actions" type="button" class="act" data-h="btn" data-primary :disabled="face.bringBusy" :aria-busy="face.bringBusy" :title="t(bring.title)" @click="emit('bring')">
            <Spinner v-if="face.bringBusy" :size="12" /><Icon v-else :name="bringIcon" :size="13" />{{ t(bring.label) }}
          </button>
          <button v-if="face.chat" type="button" class="act" data-h="btn" :disabled="face.chatBusy" :aria-busy="face.chatBusy" :title="t('chatSurface.openInChatTitle')" @click="emit('chat')">
            <Spinner v-if="face.chatBusy" :size="12" /><Icon v-else name="chat" :size="13" />{{ t("chatSurface.openInChat") }}
          </button>
          <button v-if="face.actions && face.row.path" type="button" class="act" data-h="btn" @click="emit('project')"><Icon name="folder-open" :size="13" />{{ t("sessions.openProject") }}</button>
        </div>

        <SessionNotice v-if="elsewhere" compact icon="info" :tag="elsewhereNotice.tag" :title="elsewhereNotice.title">{{ elsewhereNotice.body }}</SessionNotice>
        <template v-else-if="unknown">
          <SessionNotice v-if="!isMac" compact icon="info" :tag="t('sessions.limits.tag', { system })" :title="t('sessions.limits.title')">{{ t("sessions.limits.body") }}</SessionNotice>
          <SessionNotice v-else compact icon="info" :tag="t('sessions.unknown.tag')" :title="t('sessions.unknown.title')">{{ t("sessions.unknown.body") }}</SessionNotice>
        </template>
      </section>

      <CardClickUp v-if="face.card && (face.clickup || face.clickupOpening || face.offerTask)" :card="face.card" :bond="face.clickup" :opening="face.clickupOpening" :offer="face.offerTask" />

      <section v-if="face.note" class="block" :aria-label="t('board.dialog.note')">
        <div class="section-label">{{ t("board.dialog.note") }}</div>
        <Markdown :text="face.note" />
        <CardImages v-if="face.images?.length" :images="face.images" />
      </section>

      <!-- The hours are kept for the listed projects only. -->
      <SessionDay v-if="face.row.today" :row="face.row" :now="face.now" :period="face.period ?? null" :sweep="sweep" />

      <section v-if="!face.period" class="block" :aria-label="t('fuel.title')">
        <div class="section-label">{{ t("fuel.title") }}</div>
        <template v-if="fuel">
          <div class="fuel-line">
            <span :class="['models', { ids: partOf(agent).monoModels }]" :title="fuel.models">{{ fuel.models }}</span>
            <span class="mono">{{ fuel.total }}</span>
          </div>
          <!-- The canvas's split: the tokens' kinds side by side, drawn by the kit (paintSplit);
               without WebGL, these bars. -->
          <div v-if="parts.length" ref="split" class="split" data-h="spark" aria-hidden="true">
            <i v-for="p in parts" :key="p.k" :class="['part', face.row.agent, `k${p.k}`]" :style="{ flexGrow: p.v }"></i>
          </div>
          <span class="note">{{ fuel.breakdown }}</span>
          <span class="note">{{ t(agentKey("sessions.fuel.api", agent)) }}</span>
          <span v-if="spend && !spend.priced" class="note">{{ t("sessions.fuel.unpriced") }}</span>
        </template>
        <span v-else class="note">{{ t("sessions.fuel.none") }}</span>
      </section>

      <RadioCalls v-if="!face.period" :session="face.row.id" />

      <!-- What Claude last said, with its terminal or without. A terminal shows the conversation
           itself, so the line on what is shown of it goes. -->
      <section v-if="face.lastMessage" class="block" :aria-label="t('sessions.lastMessage')">
        <div class="section-label">{{ t("sessions.lastMessage") }}</div>
        <Markdown :text="face.lastMessage" />
      </section>
      <p v-if="!ownTerminal" class="privacy"><Icon name="lock" :size="12" />{{ t(agentKey("sessions.privacy", agent)) }}</p>
      </template>
    </div>
  </section>
</template>

<style scoped src="../detail/detail.css"></style>
<style scoped src="./panel.css"></style>
<style scoped>
/* The HUD's details sheet (the canvas's Sessions): its glass, rim and cuts are the kit's, so the
   shared panel's ground, line and fixed head (detail/panel.css) give way here. */
.detail {
  position: relative;
  width: var(--detail-w, 380px);
  background: transparent;
  border-left: 0;
}
.head {
  height: auto;
  padding: 18px 22px 12px;
  border-bottom: 0;
}
.card {
  padding: 12px 14px;
}
/* The kit's own button sizes, so the three sit on one line as the canvas has them. */
.acts {
  display: flex;
  flex-wrap: wrap;
  gap: 7px;
}
.act {
  height: 28px;
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 0 11px;
  border: 0;
  font-size: 12.5px;
}
.outside {
  flex-shrink: 0;
  padding: 0 6px;
  border-radius: 5px;
  background: var(--bg-control);
  font-size: 11px;
  line-height: 16px;
  color: var(--text-muted);
}

.where .origin {
  overflow: hidden;
}

/* Its agent, while more than one is on. */
.agent {
  flex-shrink: 0;
  display: inline-flex;
  align-items: center;
  gap: 5px;
}

/* ---------- Claude's state ---------- */

.card {
  display: flex;
  align-items: center;
  gap: 12px;
}

.card-text {
  display: flex;
  flex-direction: column;
  gap: 2px;
  flex-grow: 1;
  min-width: 0;
}

.card-title {
  font-size: 13px;
  font-weight: 500;
}

.card.hot .card-title {
  font-weight: 600;
  color: var(--claude-text);
}

.card-sub {
  font-size: 12px;
  color: var(--text-muted);
}

.card.hot .card-sub {
  color: var(--claude-muted);
}

/* Waiting on you: the project card's button (detail/ClaudeCard), filled in Claude's colour. */
/* Waiting on you: a HUD button lit in Claude's colour, as the canvas's "Öne getir". */
.seen {
  flex-shrink: 0;
  height: 28px;
  padding: 0 12px;
  border: 0;
  font-size: 12px;
  font-weight: 600;
  color: var(--claude-text);
}

:root.h-gl .seen,
:root.h-gl .act {
  background: transparent;
}
.hint {
  margin: 0;
  font-size: 12px;
  line-height: 1.5;
  color: var(--text-subtle);
}

/* ---------- fuel ---------- */

.fuel-line {
  display: flex;
  align-items: baseline;
  gap: 12px;
  min-width: 0;
  font-size: 13px;
}

.models {
  flex-grow: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

/* Codex's models, by their ids. */
.models.ids {
  font-family: var(--font-mono);
  font-size: 12.5px;
}

.mono {
  flex-shrink: 0;
  font-family: var(--font-mono);
  font-size: 12px;
  white-space: nowrap;
}

.note {
  font-size: 12px;
  line-height: 1.5;
  color: var(--text-subtle);
}

/* The canvas's split (.dt-split): 5px, between the totals and their breakdown. The kit draws it
   with WebGL; the bars are the fallback, as the canvas's body.nogl has them. */
.split {
  display: flex;
  gap: 2px;
  height: 5px;
  margin: 0 0 -2px;
}

.part {
  flex-basis: 0;
  min-width: 2px;
  border-radius: 1px;
  background: var(--claude);
}

.part.codex {
  background: var(--codex);
}

.part.k1 {
  opacity: 0.75;
}

.part.k2 {
  opacity: 0.5;
}

.part.k3 {
  opacity: 0.28;
}

:root.h-gl .part {
  visibility: hidden;
}

.privacy {
  flex-shrink: 0;
  display: flex;
  align-items: flex-start;
  gap: 6px;
  margin: 14px 20px 0;
  font-size: 12px;
  line-height: 1.5;
  color: var(--text-subtle);
}

.privacy svg {
  flex-shrink: 0;
  margin-top: 3px;
}
</style>
