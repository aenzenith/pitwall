<script setup lang="ts">
import { computed } from "vue";

import { agentKey, namesAgent, rowAgent } from "../lib/format";
import { t } from "../lib/i18n";
import type { Project } from "../lib/types";

const props = defineProps<{ project: Project; ring?: string }>();

// Shape as well as colour: filled = running/crashed, ring = stopped, corner dot = Claude.
// On the night's road (styles/night.css) a lit mark glows a little and its corner dot's ring is the
// night's own colour (`--mark-ring`), the grounds round it being see-through.
const kind = computed(() => {
  if (props.project.status === "busy") return "busy";
  if (props.project.status === "running") return props.project.issue ? "warn" : "run";
  if (props.project.status === "crashed") return "crash";
  return "idle";
});

/** What VoiceOver reads: the server's state, and Claude's when its corner dot shows (the agent's
 * whose state it is, once the places name agents). */
const label = computed(() => {
  const status = t(`status.${props.project.status}`);
  const agent = namesAgent.value ? (rowAgent(props.project) ?? "claude") : "claude";
  if (props.project.claude) return t(agentKey("status.claudeWaiting", agent), { status });
  if (props.project.claudeWorking) return t(agentKey("status.claudeWorking", agent), { status });
  return status;
});
</script>

<template>
  <span class="status" role="img" :aria-label="label">
    <span :class="['dot', kind]"></span>
    <span v-if="project.claude" class="claude" :style="{ boxShadow: `0 0 0 2px var(--mark-ring, ${ring ?? 'var(--bg-panel)'}), var(--glow-claude)` }"></span>
    <span v-else-if="project.claudeWorking" class="working" :style="{ boxShadow: `0 0 0 2px var(--mark-ring, ${ring ?? 'var(--bg-panel)'})` }"></span>
  </span>
</template>

<style scoped>
.status {
  position: relative;
  width: 16px;
  height: 16px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  flex-shrink: 0;
}

.dot {
  width: 9px;
  height: 9px;
  border-radius: 50%;
}

.run {
  background: var(--run);
  box-shadow: var(--glow-run);
}

.warn {
  background: var(--warn);
  box-shadow: var(--glow-warn);
}

.crash {
  background: var(--crash);
  box-shadow: var(--glow-crash);
}

.idle {
  width: 7px;
  height: 7px;
  border: 1.5px solid var(--idle-ring);
}

.busy {
  width: 9px;
  height: 9px;
  border: 1.5px solid var(--text-muted);
  border-top-color: transparent;
  animation: spin 0.8s linear infinite;
}

.claude {
  position: absolute;
  top: -1px;
  right: -1px;
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: var(--claude);
}

/* Claude is mid-turn: a hollow ring that breathes; it fills in once Claude waits on you. */
.working {
  position: absolute;
  top: -1px;
  right: -1px;
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: var(--mark-ring, var(--bg-panel));
  border: 1.5px solid var(--claude);
  animation: breathe 1.6s ease-in-out infinite;
}

@keyframes breathe {
  50% {
    opacity: 0.35;
  }
}

@keyframes spin {
  to {
    transform: rotate(360deg);
  }
}
</style>
