<script setup lang="ts">
import { computed, onBeforeUnmount, ref } from "vue";

import AgentMark from "../../components/AgentMark.vue";
import ClaudeDot from "../../components/ClaudeDot.vue";
import { bounds, clock, clockRange, duration, projectTiles, sessionShare, type Live } from "../../lib/day";
import { turnLine } from "../../lib/format";
import { t } from "../../lib/i18n";
import { dragRegion } from "../../lib/platform";
import { startChat } from "../../lib/chat/open";
import { api, now, snapshot } from "../../lib/store";
import { sessionsOpenInChat } from "../../lib/terminalSettings";
import { liveTick, waitTick } from "../../lib/hud/tick";
import type { DayProject, DaySession, DaySpend } from "../../lib/types";

/** `selected`: the project shown; `spend`: Claude's tokens that day, in all projects, `codexSpend`
 * Codex's, apart; `agents`: the day names its agents (lib/day: namesAgents), each session with its mark. */
const props = defineProps<{ selected: DayProject | null; spend: DaySpend | null; codexSpend?: DaySpend | null; agents?: boolean }>();

/** Claude, live, per session, whatever day is shown: waiting on you or working. */
const liveSessions = computed(() => {
  const found = new Map<string, Live>();
  for (const p of snapshot.value?.projects ?? []) {
    for (const s of p.claudeSessions) {
      found.set(s.id, s.phase === "waiting" ? { phase: "waiting", text: s.turn ? turnLine(s.turn, now.value) : "", done: waitTick(s.turn?.kind) === "review" } : { phase: "working", text: t("claude.working") });
    }
  }
  return found;
});

/** Claude's sessions that run now, by id, idle ones too. */
const running = computed(() => new Set((snapshot.value?.projects ?? []).flatMap((p) => p.claudeSessions.map((s) => s.id))));

/** A session clicked: one of Claude's that runs nowhere goes on in a chat while Settings ›
 * Terminal says so; any other is brought up where it runs, or opened again in the terminal. */
function openSession(path: string, session: DaySession): void {
  const listed = snapshot.value?.projects.some((p) => p.path === path);
  if (listed && !running.value.has(session.id) && sessionsOpenInChat(session.agent)) void startChat(path, { agent: session.agent, session: session.id });
  else void api.revealClaude(path, session.id);
}

const selectedSpan = computed(() => {
  const span = props.selected ? bounds([props.selected]) : null;
  return span ? clockRange(span[0], span[1]) : "";
});

const tiles = computed(() => (props.selected ? projectTiles(props.selected, props.spend, props.codexSpend ?? null, props.agents) : []));

const commits = computed(() => [...(props.selected?.commits ?? [])].reverse());

/** The sessions, commits and commands under the tiles come a frame after the side does, so a busy
 * project's long lists don't hold up the page's first frame. */
const settled = ref(false);
let frame = requestAnimationFrame(() => {
  frame = 0;
  settled.value = true;
});
onBeforeUnmount(() => cancelAnimationFrame(frame));
</script>

<template>
  <aside class="side" data-h="sheet" data-bend="right" data-cut="14 4 14 4" data-grid="0 0 0 0" :aria-label="selected?.name">
    <!-- Full height like the project details; its header line meets the toolbar's. -->
    <!-- Always drawn, so its line doesn't pop in when the day arrives. -->
    <div class="side-head" :data-tauri-drag-region="dragRegion">
      <template v-if="selected">
        <span class="side-name">{{ selected.name }}</span>
        <span class="side-span">{{ selectedSpan }}</span>
      </template>
    </div>

    <template v-if="selected">
      <div class="side-body">
        <div class="tiles">
          <div v-for="tile in tiles" :key="tile.label" class="tile">
            <span class="tile-label">{{ tile.label }}</span>
            <span :class="['tile-value', tile.agent, { none: !tile.value }]">{{ tile.value || "—" }}</span>
            <span v-if="tile.note" class="tile-note">{{ tile.note }}</span>
          </div>
        </div>

        <section v-if="settled && selected.sessions.length" class="group">
          <span class="section-label group-title">{{ t(agents ? "day.sessions.agents" : "day.sessions") }}</span>
          <div
            v-for="session in selected.sessions"
            :key="session.id"
            class="session"
            data-h="row"
            :data-state="liveTick(liveSessions.get(session.id))"
            :data-agent="session.agent ?? 'claude'"
            data-tick="3"
            role="button"
            tabindex="0"
            :title="t('day.sessionTitle')"
            @click="openSession(selected.path, session)"
            @keydown.enter.prevent="openSession(selected.path, session)"
            @keydown.space.prevent="openSession(selected.path, session)"
          >
            <span class="mark"><ClaudeDot :live="liveSessions.get(session.id)" /></span>
            <div class="session-body">
              <div class="session-top">
                <AgentMark v-if="agents" class="session-agent" :agent="session.agent" :size="11" />
                <span :class="['session-name', { untitled: !session.title }]" :title="session.title ?? ''">{{ session.title || t("day.untitled") }}</span>
                <span v-if="session.turns" class="session-turns">{{ t("day.turns", { count: session.turns }) }}</span>
              </div>
              <div class="session-bottom">
                <span class="mini">
                  <i class="mini-work" :style="{ width: sessionShare(session.work, session) }"></i>
                  <i class="mini-wait" :style="{ width: sessionShare(session.wait, session) }"></i>
                </span>
                <span class="mono session-length">{{ duration(session.work + session.wait) }}</span>
              </div>
            </div>
          </div>
        </section>

        <section v-if="settled && commits.length" class="group">
          <span class="section-label group-title">{{ t("day.commits") }}</span>
          <div v-for="commit in commits" :key="commit.at + commit.subject" class="line">
            <span class="mono">{{ clock(commit.at) }}</span>
            <span class="line-text" :title="commit.subject">{{ commit.subject }}</span>
          </div>
        </section>

        <section v-if="settled && selected.commands.length" class="group">
          <span class="section-label group-title">{{ t("day.commands") }}</span>
          <div v-for="command in selected.commands" :key="command.name" class="line">
            <span class="line-text">{{ command.name }}</span>
            <span class="mono">{{ command.runs }}×</span>
            <span v-if="command.failed" class="failed">{{ t("day.failed", { count: command.failed }) }}</span>
          </div>
        </section>
      </div>
    </template>
  </aside>
</template>

<style scoped>
/* The HUD's side sheet (the canvas's Today): its glass is the kit's, so no ground or line here. */
.side {
  position: relative;
  width: clamp(268px, calc((100vw - 232px) * 0.25), 330px);
  flex-shrink: 0;
  display: flex;
  flex-direction: column;
}

.side-head {
  min-height: 62px;
  flex-shrink: 0;
  box-sizing: border-box;
  display: flex;
  flex-direction: column;
  justify-content: center;
  gap: 1px;
  min-width: 0;
  padding: 16px 20px 4px 22px;
}

.side-body {
  flex: 1 1 auto;
  min-height: 0;
  display: flex;
  flex-direction: column;
  gap: 18px;
  padding: 10px 20px 16px 22px;
  overflow-y: auto;
}


.side-name {
  min-width: 0;
  font-family: var(--font-mono);
  font-size: 15px;
  font-weight: 500;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.side-span,
.mono {
  font-family: var(--font-mono);
  font-size: 12px;
  color: var(--text-subtle);
  white-space: nowrap;
}

.tiles {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 8px;
}

.tile {
  display: flex;
  flex-direction: column;
  gap: 3px;
  /* Flat figures on the glass, as the canvas has them. */
  padding: 4px 0;
}

.tile-label {
  font-size: 11px;
  color: var(--text-subtle);
}

.tile-value {
  font-size: 18px;
  font-weight: 600;
  color: var(--text-strong);
}

.tile-value.none {
  color: var(--text-faint);
}

.tile-value.claude {
  color: var(--claude-text);
}

.tile-value.codex {
  color: var(--codex-text);
}
.tile-value.antigravity {
  color: var(--antigravity-text);
}

.tile-note {
  font-size: 11px;
  color: var(--crash-text);
}

.group {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.group-title {
  display: inline-flex;
  align-items: center;
  gap: 6px;
}

/* Claude's dot centred on the session's two lines, spaced as the project list spaces its status:
   in a 16px slot, 10 from the row's edge and 10 from the name. Clickable as a whole: the hover
   background reaches past the dot to the row's edge. */
.session {
  display: flex;
  align-items: center;
  gap: 10px;
  margin: 0 -10px;
  padding: 5px 10px;
}

.session:focus-visible {
  outline-offset: 0;
}

.mark {
  width: 16px;
  flex-shrink: 0;
  display: inline-flex;
  justify-content: center;
}

.session-body {
  flex-grow: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 5px;
}

.session-top {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}

.session-agent {
  flex-shrink: 0;
}

.session-name {
  flex-grow: 1;
  min-width: 0;
  font-size: 13px;
  color: var(--text);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.session-name.untitled {
  color: var(--text-muted);
  font-style: italic;
}

.session-turns {
  flex-shrink: 0;
  font-size: 12px;
  color: var(--text-subtle);
}

.session-bottom {
  display: flex;
  align-items: center;
  gap: 8px;
}

.session-bottom .mono {
  font-size: 11px;
}

/* Same width on every row, so the bars line up at both ends. */
.session-length {
  flex-shrink: 0;
  min-width: 6ch;
  text-align: right;
}

.mini {
  flex-grow: 1;
  height: 6px;
  display: flex;
  border-radius: 3px;
  overflow: hidden;
  background: var(--bg-well);
}

.mini-work {
  background: var(--work);
}

.mini-wait {
  background: repeating-linear-gradient(135deg, color-mix(in srgb, var(--claude) 55%, transparent) 0 2px, transparent 2px 4px);
}

.line {
  display: flex;
  align-items: baseline;
  gap: 8px;
  min-width: 0;
  font-size: 12px;
}

.line-text {
  flex-grow: 1;
  min-width: 0;
  color: var(--text-soft);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.line .mono {
  flex-shrink: 0;
}

.failed {
  flex-shrink: 0;
  color: var(--crash-text);
}
</style>
