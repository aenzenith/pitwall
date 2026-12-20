<script setup lang="ts">
import { computed } from "vue";

import Icon from "../../components/Icon.vue";
import Markdown from "../../components/Markdown.vue";
import { agentName, agentsOn } from "../../lib/agents";
import { cardAgent, columnLabel, type CardStatus } from "../../lib/board";
import type { Shot } from "../../lib/cardImages";
import { partOf } from "../../lib/agentParts";
import { agentKey, homePath } from "../../lib/format";
import { t } from "../../lib/i18n";
import { revealTab } from "../../lib/panel";
import { dragRegion } from "../../lib/platform";
import type { Card, TerminalView } from "../../lib/types";
import CardClickUp from "./CardClickUp.vue";
import CardImages from "./CardImages.vue";

/**
 * The board's details for a card with no session in the list (not given yet, or its session only
 * starting): what the card says, and once it has a Pitwall terminal, a button that shows that tab
 * in the terminal panel (TerminalPanel). A card with a session shows that session's details
 * instead (sessions/SessionDetail). `project`: its project's name; `images`: the images its note
 * names; `lastMessage`: what Claude last said in its session (Markdown), for a card whose session
 * isn't in the list (yet, or any more); `offerTask`: bound to no ClickUp task while its project
 * could open one, its ClickUp part offers to. A card given to Codex says so, under Codex's name.
 */
const props = defineProps<{ card: Card; project: string; status: CardStatus | null; terminal: TerminalView | null; images: Shot[]; lastMessage: string; offerTask?: boolean }>();

const agent = computed(() => cardAgent(props.card));
/** Its agent's section: Claude's as it always was, Codex's by its name. */
const section = computed(() => (partOf(agent.value).bare ? t("window.col.claude") : agentName(agent.value)));

/** Its tab in the terminal panel, open, the keyboard in it. */
function showTerminal(): void {
  if (props.terminal) revealTab(props.card.path, props.terminal.id);
}
</script>

<template>
  <section class="detail" :aria-label="card.title" data-h="sheet" data-bend="right" data-cut="14 4 14 4" data-grid="0 0 0 0" data-delay=".12">
    <!-- The name and lines under it drag the window. -->
    <header class="head" :data-tauri-drag-region="dragRegion">
      <div class="name" :title="card.title">{{ card.title }}</div>
      <div class="where">
        <span class="project">{{ project }}</span>
        <span class="dot" aria-hidden="true">·</span>
        <span class="column">{{ t(columnLabel(card.column, agentsOn)) }}</span>
      </div>
      <div class="path" :title="card.path">{{ homePath(card.path) }}</div>
    </header>

    <div class="body" data-hclip>
      <section v-if="status || terminal" class="block" :aria-label="section">
        <div class="section-label">{{ section }}</div>
        <span v-if="status" :class="['state', status.tone]">{{ status.text }}</span>
        <button v-if="terminal" type="button" class="text-button to-terminal" data-h="btn" @click="showTerminal"><Icon name="terminal" :size="12" />{{ t("sessions.showTerminal") }}</button>
      </section>

      <CardClickUp v-if="card.clickup || card.clickupOpening || offerTask" :card="card.id" :bond="card.clickup" :opening="card.clickupOpening" :offer="offerTask" />

      <section v-if="card.note" class="block" :aria-label="t('board.dialog.note')">
        <div class="section-label">{{ t("board.dialog.note") }}</div>
        <Markdown :text="card.note" />
        <CardImages v-if="images.length" :images="images" />
      </section>

      <!-- What Claude last said. A terminal shows the conversation itself, so the line on what is
           shown of it goes. -->
      <section v-if="lastMessage" class="block" :aria-label="t('sessions.lastMessage')">
        <div class="section-label">{{ t("sessions.lastMessage") }}</div>
        <Markdown :text="lastMessage" />
        <span v-if="!terminal" class="said-note">{{ t(agentKey("sessions.privacy", agent)) }}</span>
      </section>
    </div>
  </section>
</template>

<style scoped src="./reset.css"></style>
<style scoped src="../detail/detail.css"></style>
<style scoped src="../sessions/panel.css"></style>
<style scoped>
/* The HUD's details sheet, as the Sessions page's (SessionDetail): its glass, rim and cuts are the
   kit's, so the shared panel's ground, line and fixed head give way here. */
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

.to-terminal {
  height: 30px;
  padding: 0 12px;
}

.column {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
}

/* Its session's state, in the card's own colours: Claude's while it waits on you. */
.state {
  font-size: 13px;
  color: var(--text-subtle);
}

.state.hot {
  color: var(--claude-text);
}

.state.live {
  color: var(--text-muted);
}

.said-note {
  font-size: 12px;
  line-height: 1.5;
  color: var(--text-subtle);
}
</style>
