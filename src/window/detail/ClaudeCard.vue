<script setup lang="ts">
import { computed } from "vue";

import ClaudeSpark from "../../components/ClaudeSpark.vue";
import { agentOn } from "../../lib/agents";
import { agentKey, ago, namesAgent, rowAgent } from "../../lib/format";
import { t } from "../../lib/i18n";
import { PROMPT_LEAD_MS } from "../../lib/sessions";
import { api, now } from "../../lib/store";
import type { Agent, Project } from "../../lib/types";
import { isAgent } from "../../lib/types";

const props = defineProps<{ project: Project }>();

/** "Mark as seen" marks what Claude finished: offered while a finished turn waits, not for an open
 * question or permission prompt alone, which keeps waiting until it is answered. */
const finished = computed(() => {
  const sessions = props.project.claudeSessions;
  // A turn that ended after a question or permission opened stays unseen through a look too.
  const asks = sessions.flatMap((session) => (session.phase === "waiting" && session.turn && session.turn.kind !== "finished" ? [session.turn.at - PROMPT_LEAD_MS] : []));
  const seeable = (at: number) => asks.every((from) => at <= from);
  const turn = props.project.claude;
  return (turn?.kind === "finished" && seeable(turn.at)) || sessions.some((session) => session.phase === "waiting" && session.turn?.kind === "finished" && seeable(session.turn.at));
});

/** Whose state the card shows: the most urgent session's agent, as the project's row has it; else
 * the agent the project starts while that one is on, Claude's otherwise. */
const agent = computed<Agent>(() => {
  const chosen = props.project.settings.agent;
  return rowAgent(props.project) ?? (isAgent(chosen) && agentOn(chosen) ? chosen : "claude");
});

const claudeTitle = computed(() => {
  const turn = props.project.claude;
  if (!turn) return props.project.claudeWorking ? t(agentKey("detail.claudeWorking", agent.value)) : t("detail.noSession");
  return t(agentKey(({ finished: "detail.claudeFinished", asking: "detail.claudeAsking", permission: "detail.claudePermission" } as const)[turn.kind], agent.value));
});

/** The spark's state, as the session details show it: waiting on you, a turn under way, quiet. */
const spark = computed(() => (props.project.claude ? "waiting" : props.project.claudeWorking ? "working" : "quiet"));

/** The section's head: "Claude", or "Agent" while more than one agent is on (the list's column). */
const heading = computed(() => t(namesAgent.value ? "window.col.agent" : "window.col.claude"));
</script>

<template>
  <section class="block" :aria-label="heading">
    <div class="section-label">{{ heading }}</div>
    <!-- The session details' card (sessions/SessionDetail): a pane with its agent's spark. -->
    <div :class="['card', agent, { hot: project.claude }]" data-h="pane" data-cut="4 4 4 4" :data-state="project.claude ? 'wait' : 'idle'" :data-agent="agent">
      <ClaudeSpark :agent="agent" :state="spark" :lock="project.claude?.kind === 'permission'" />
      <div class="card-text">
        <span class="card-title">{{ claudeTitle }}</span>
        <span class="card-sub">
          {{
            project.claude
              ? t("detail.notLookedAt", { ago: ago(project.claude.at, now) })
              : t(project.claudeWorking ? "detail.workingHint" : "detail.sessionsHint")
          }}
        </span>
      </div>
      <button v-if="finished" type="button" class="seen" data-h="btn" @click="api.markSeen(project.path)">{{ t("detail.markSeen") }}</button>
    </div>
  </section>
</template>

<style scoped src="./detail.css"></style>
<style scoped>
/* The session details' card (sessions/SessionDetail): a pane of the kit's, its agent's spark beside the words. */
.card {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 12px 14px;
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

/* Waiting on you: the title in the agent's colour. */
.card.hot .card-title {
  font-weight: 600;
  color: var(--claude-text);
}

.card.hot.codex .card-title {
  color: var(--codex-text);
}
.card.hot.antigravity .card-title {
  color: var(--antigravity-text);
}

.card-sub {
  font-size: 12px;
  color: var(--text-muted);
}

.card.hot .card-sub {
  color: var(--claude-muted);
}

.card.hot.codex .card-sub {
  color: var(--text-muted);
}
.card.hot.antigravity .card-sub {
  color: var(--text-muted);
}

/* A HUD button lit in the agent's colour, as the session details' "Mark as seen". */
.seen {
  flex-shrink: 0;
  height: 28px;
  padding: 0 12px;
  border: 0;
  font-size: 12px;
  font-weight: 600;
  color: var(--claude-text);
}

.card.codex .seen {
  color: var(--codex-text);
}
.card.antigravity .seen {
  color: var(--antigravity-text);
}

:root.h-gl .seen {
  background: transparent;
}
</style>
