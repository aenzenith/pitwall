<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from "vue";

/** A take's meter (SM1's row), the chat's and Delta's bar alike: as many bars as the room it is
 * given holds, the newest level at the right and the row filled from there as the take begins,
 * its first bars fading in from the left. Grey (`muted`) once letting go would send nothing. */
const props = defineProps<{ levels: readonly number[]; muted?: boolean }>();

/** A bar and the gap after it (px), as `i` draws them. */
const BAR_STEP = 5;
/** The row's first bars fade in from its left. */
const FADE_BARS = 8;
/** How much a level adds to a bar's 3 px (a level is 0..1). */
const MOST = 17;

const row = ref<HTMLElement | null>(null);
const count = ref(36);
let watcher: ResizeObserver | null = null;
watch(row, (el) => {
  watcher?.disconnect();
  watcher = null;
  if (!el) return;
  watcher = new ResizeObserver(() => (count.value = Math.max(1, Math.floor((el.clientWidth + 2) / BAR_STEP))));
  watcher.observe(el);
});
onBeforeUnmount(() => watcher?.disconnect());

const bars = computed(() => {
  const shown = props.levels.slice(-count.value);
  return [...Array<number>(count.value - shown.length).fill(0), ...shown];
});

function bar(level: number, i: number): Record<string, string> {
  const height = `${3 + Math.round(level * MOST)}px`;
  return i < FADE_BARS ? { height, opacity: String(0.35 + (0.65 * i) / FADE_BARS) } : { height };
}
</script>

<template>
  <span ref="row" :class="['wave', { muted }]" aria-hidden="true"><i v-for="(level, i) in bars" :key="i" :style="bar(level, i)"></i></span>
</template>

<style scoped>
.wave {
  flex: 1 1 0;
  min-width: 0;
  display: flex;
  align-items: center;
  gap: 2px;
  height: 22px;
  overflow: hidden;
}

.wave i {
  display: block;
  flex-shrink: 0;
  width: 3px;
  border-radius: 2px;
  background: var(--text-soft);
  transition: height 0.08s linear;
}

.wave.muted i {
  background: var(--text-faint);
}

@media (prefers-reduced-motion: reduce) {
  .wave i {
    transition: none;
  }
}
</style>
