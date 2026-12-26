<script setup lang="ts">
/**
 * What Claude Code offers after a turn, in the Overview's call under what the agent last said (Y1,
 * the user's picks, 15 and 27 Dec): the command auto mode blocked or the path its sandbox keeps
 * closed, as the terminal shows it, why, and the answers it offers there (lib/blockedOffer), each
 * only where it offers it. `sent`: the one on its way; all wait meanwhile.
 */
import Icon from "../../components/Icon.vue";
import Spinner from "../../components/Spinner.vue";
import type { Answer, Offer } from "../../lib/blockedOffer";
import { t } from "../../lib/i18n";

defineProps<{ offer: Offer; sent: Answer | null }>();
const emit = defineEmits<{ allow: [which: Answer] }>();
</script>

<template>
  <section class="offer" data-h="pane" data-plain data-cut="7 7 7 7" data-warm=".04 .12 .5 150" data-warm-tone="warn" :aria-label="t(offer.kind === 'path' ? 'overview.call.pathHead' : 'overview.call.blockedHead')">
    <div class="oh">
      <Icon name="shield" :size="13" class="oi" />
      <span class="ot">{{ t(offer.kind === "path" ? "overview.call.pathHead" : "overview.call.blockedHead") }}</span>
      <span class="or" :lang="offer.kind === 'path' ? undefined : 'en'" :title="offer.reason">{{ offer.reason }}</span>
    </div>
    <pre class="oc selectable">{{ offer.kind === "path" ? offer.path : offer.command }}</pre>
    <div class="oa">
      <button type="button" class="ob cl" data-h="btn" data-primary data-tone="claude" :disabled="sent !== null" :aria-busy="sent === 'once'" @click="emit('allow', 'once')">
        <Spinner v-if="sent === 'once'" :size="11" />{{ t(offer.kind === "path" ? "overview.call.pathSession" : "overview.call.allowOnce") }}<kbd>1</kbd>
      </button>
      <button v-if="offer.always" type="button" class="ob" data-h="btn" :disabled="sent !== null" :aria-busy="sent === 'always'" :title="t(offer.kind === 'path' ? 'overview.call.pathAlwaysTitle' : 'overview.call.allowAlwaysTitle')" @click="emit('allow', 'always')">
        <Spinner v-if="sent === 'always'" :size="11" />{{ t("chatInput.perm.always") }}<kbd>2</kbd>
      </button>
      <button v-if="offer.kind === 'path' && offer.deny" type="button" class="ob" data-h="btn" :disabled="sent !== null" :aria-busy="sent === 'deny'" @click="emit('allow', 'deny')">
        <Spinner v-if="sent === 'deny'" :size="11" />{{ t("chatInput.perm.denyNow") }}<kbd>3</kbd>
      </button>
      <span v-if="offer.kind === 'command' || offer.writes" class="on">{{ t(offer.kind === "path" ? "overview.call.pathNote" : "overview.call.allowOnceNote") }}</span>
    </div>
  </section>
</template>

<style scoped>
.offer {
  display: flex;
  flex-direction: column;
  margin-top: 14px;
  padding: 0 12px 12px;
  border: 1px solid var(--fl-cmd-line);
  border-radius: 8px;
}

.oh {
  height: 36px;
  display: flex;
  align-items: center;
  gap: 8px;
}

.oi {
  flex-shrink: 0;
  color: var(--warn-text);
}

.ot {
  flex-shrink: 0;
  font-size: 12.5px;
  font-weight: 600;
  color: var(--warn-text);
}

.or {
  min-width: 0;
  margin-left: auto;
  padding-left: 12px;
  font-size: 11.5px;
  color: var(--fl-label);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.oc {
  max-height: 120px;
  margin: 0;
  padding: 8px 11px;
  overflow: auto;
  border: 1px solid var(--fl-cmd-line);
  background: var(--fl-cmd);
  font-family: var(--font-mono);
  font-size: 12px;
  line-height: 1.55;
  color: var(--fl-ink);
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}

/* The note goes under the buttons where a language leaves it no room beside them. */
.oa {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px 6px;
  margin-top: 10px;
}

.on {
  margin-left: auto;
  font-size: 11.5px;
  color: var(--fl-label);
}

.ob {
  height: 26px;
  flex-shrink: 0;
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 0 10px;
  border: 1px solid var(--fl-send-line);
  border-radius: 7px;
  background: var(--fl-send);
  color: var(--fl-ink);
  font: inherit;
  font-size: 12px;
  white-space: nowrap;
  cursor: pointer;
}

.ob.cl {
  color: var(--claude-text);
}

.ob:disabled {
  opacity: 0.5;
  cursor: default;
}

.ob kbd {
  font: inherit;
  font-size: 11px;
  opacity: 0.65;
}

:root.h-gl .offer,
:root.h-gl .ob {
  border-color: transparent;
  border-radius: 0;
  background: transparent;
}
</style>
