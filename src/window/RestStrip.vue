<script setup lang="ts">
// The strip along the bottom of a terminal whose agent's session rests (core/rest.rs): what it
// showed stays above it, and the first key typed into it, or a click here, starts the session
// again; while it does, a spinner. Nothing shows for any other tab.
import Spinner from "../components/Spinner.vue";
import { t } from "../lib/i18n";
import { api } from "../lib/store";
import type { TerminalView } from "../lib/types";

const props = defineProps<{ view: TerminalView }>();

function wake(): void {
  if (props.view.rest === "resting") void api.wakeRest(props.view.id);
}
</script>

<template>
  <div v-if="view.rest" :class="['rest-strip', view.rest]" role="status" @mousedown.prevent @click="wake">
    <template v-if="view.rest === 'resting'">
      <span>{{ t("terminal.rest.strip") }}</span>
      <kbd>⏎</kbd>
    </template>
    <template v-else>
      <Spinner :size="11" />
      <span>{{ t("terminal.rest.waking") }}</span>
    </template>
  </div>
</template>

<style scoped>
/* Along the terminal's bottom edge, over its last row: the shell's prompt, which waits. */
.rest-strip {
  position: absolute;
  z-index: 9;
  left: 0;
  right: 0;
  bottom: 0;
  height: 30px;
  box-sizing: border-box;
  padding: 0 12px;
  display: flex;
  align-items: center;
  gap: 8px;
  border-top: 1px solid var(--line);
  background: var(--bg-pane-head);
  font-size: 12px;
  color: var(--text-subtle);
  cursor: default;
  user-select: none;
  -webkit-user-select: none;
}

.rest-strip.resting:hover {
  color: var(--text);
}

kbd {
  margin-left: auto;
  min-width: 16px;
  height: 16px;
  padding: 0 4px;
  border-radius: 4px;
  background: var(--bg-key);
  font-family: var(--font-mono);
  font-size: 10.5px;
  line-height: 16px;
  text-align: center;
  color: var(--text-muted);
}
</style>
