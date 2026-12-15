<script setup lang="ts">
import Icon from "../../components/Icon.vue";
import type { Take } from "../../lib/chat/voice";
import { t, type Key } from "../../lib/i18n";
import VoiceWave from "./VoiceWave.vue";

/**
 * A take in the field's place (SM1's row), tapped or held, and while it is written down (SMD); red
 * once letting go would send nothing. Over its field (`position: relative`), the field kept there
 * unseen. Delta's bar holds it as the chat's box does (lib/chat/voiceInput); a narrow one drops the
 * hint first, then the word, and keeps the wave.
 */
defineProps<{
  take: Take;
  /** The take's length, `0:07`. */
  clock: string;
  /** Every hint the row's end can say, the one in force (`hint`) alone seen. */
  hints: Key[];
  hint: Key | null;
}>();
</script>

<template>
  <div :class="['takerow', { cancel: take.cancelArmed }]" role="status">
    <template v-if="take.phase === 'recording'">
      <span class="rmark"><Icon v-if="take.cancelArmed" name="close" :size="12" class="rx" /><span v-else class="rdot"></span></span>
      <span class="rlab">{{ t("chatInput.voice.listening") }}</span>
      <span class="rtm">{{ clock }}</span>
      <VoiceWave :levels="take.levels" :muted="take.cancelArmed" />
      <span class="rhint"><span v-for="each in hints" :key="each" :class="{ on: each === hint }">{{ t(each) }}</span></span>
    </template>
    <span v-else class="shim">{{ t("chatInput.voice.writing") }}</span>
  </div>
</template>

<style scoped>
.takerow {
  position: absolute;
  inset: 0;
  display: flex;
  align-items: center;
  gap: 10px;
  min-height: 22px;
  padding: 0 2px;
  container: voice-row / inline-size;
}

/* The dot and the cancel's × in a box of one width. */
.rmark {
  flex-shrink: 0;
  display: grid;
  place-items: center;
  width: 12px;
}

.rdot {
  flex-shrink: 0;
  width: 9px;
  height: 9px;
  border-radius: 50%;
  background: var(--crash);
  animation: rec-pulse 1.4s ease-in-out infinite;
}

@keyframes rec-pulse {
  0%,
  100% {
    box-shadow: 0 0 0 0 color-mix(in srgb, var(--crash) 45%, transparent);
  }
  50% {
    box-shadow: 0 0 0 5px color-mix(in srgb, var(--crash) 0%, transparent);
  }
}

.rlab {
  flex-shrink: 0;
  font-size: 12.5px;
  color: var(--crash-text);
}

.rtm {
  flex-shrink: 0;
  font-family: var(--font-mono);
  font-size: 12px;
  font-variant-numeric: tabular-nums;
  color: var(--text);
}

.rhint {
  flex-shrink: 0;
  display: grid;
  justify-items: end;
  font-size: 11.5px;
  color: var(--text-faint);
}

/* Every hint in the one cell, the widest giving its width; the one in force alone seen. */
.rhint > span {
  grid-area: 1 / 1;
  visibility: hidden;
  white-space: nowrap;
}

.rhint > span.on {
  visibility: visible;
}

/* A hold that letting go would cancel: the row says so in red, its wave greyed. */
.rx {
  color: var(--crash-text);
}

.takerow.cancel .rhint {
  color: var(--crash-text);
}

/* A narrow row keeps its wave: the hint goes first, then the word. */
@container voice-row (max-width: 360px) {
  .rhint {
    display: none;
  }
}

@container voice-row (max-width: 230px) {
  .rlab {
    display: none;
  }
}

.shim {
  font-size: 13.5px;
  background: linear-gradient(90deg, var(--text-faint) 0%, var(--text-faint) 40%, var(--text) 50%, var(--text-faint) 60%, var(--text-faint) 100%);
  background-size: 200% 100%;
  -webkit-background-clip: text;
  background-clip: text;
  color: transparent;
  animation: shim 1.6s linear infinite;
}

@keyframes shim {
  to {
    background-position: -200% 0;
  }
}

@media (prefers-reduced-motion: reduce) {
  .rdot,
  .shim {
    animation: none;
  }

  .shim {
    color: var(--text-faint);
  }
}
</style>
