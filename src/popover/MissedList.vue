<script setup lang="ts">
import { computed, ref } from "vue";

import Icon from "../components/Icon.vue";
import { ago } from "../lib/format";
import { t } from "../lib/i18n";
import { missed, missedLine, missedName, missedTone } from "../lib/quiet";
import { rowKeys } from "../lib/rows";
import { api, now } from "../lib/store";
import { partOf } from "../lib/agentParts";
import type { Missed } from "../lib/types";

/**
 * Above the popover's projects: what the user wasn't told while it was quiet (`snapshot.missed`),
 * newest first. A line is its own button: it opens what it is about (the core's `missed_open`:
 * Claude's session where it runs, else Pitwall's window) and goes. Many of them scroll in their
 * own room, which gives way when the popover runs out of it (Popover.vue), down to two lines.
 *
 * `leave`: the keyboard was on something that is gone (the last line, "Clear"), and the popover
 * finds it a place.
 */
const emit = defineEmits<{ leave: [] }>();

/** A line by its kind, project and what it tells of: the list holds one of each (the fuel alert one
 * per agent; a canvas, a lap, a card's task and who wrote in a chat one each: core/signals.rs, `miss`). */
const id = (entry: Missed): string => {
  const told = entry.agent ? partOf(entry.agent).toldBy : null;
  return `${entry.kind}:${entry.path}${told ? `:${told}` : ""}:${entry.detail ?? ""}`;
};

/** The line the keyboard is on: the list's one Tab stop (the first line until the arrows move it). */
const focused = ref<string | null>(null);
const tabStop = computed(() => (missed.value.some((entry) => id(entry) === focused.value) ? focused.value : missed.value[0] ? id(missed.value[0]) : null));

/** The line's dot, in the kit's tones: an agent's by whose it is, a failure red. */
function dotTone(entry: Missed): string {
  const tone = missedTone(entry.kind);
  if (tone === "crash") return "bad";
  // An agent's line is in its own agent's tone.
  return tone === "claude" && entry.agent ? entry.agent : tone;
}

function open(entry: Missed): void {
  void api.missedOpen(entry.path, entry.kind, entry.agent ?? "claude", entry.detail);
}

/** ↑/↓ move between lines; ↵ and Space open one, and the keyboard goes on to the line after it
 * (before it, for the last), which stays. */
function onKey(event: KeyboardEvent): void {
  const act = (line: string): void => {
    const entry = missed.value.find((known) => id(known) === line);
    if (!entry) return;
    const from = event.target as HTMLElement;
    const next = (from.nextElementSibling ?? from.previousElementSibling) as HTMLElement | null;
    if (next) next.focus();
    else emit("leave");
    open(entry);
  };
  rowKeys(event, { move: (line) => (focused.value = line), enter: act, space: act });
}

/** Pressed from the keyboard, the button goes with the list it clears. */
function clear(event: MouseEvent): void {
  if (event.detail === 0) emit("leave");
  void api.missedClear();
}
</script>

<template>
  <section v-if="missed.length" class="missed" :style="{ '--count': missed.length }" :aria-label="t('missed.title', { count: missed.length })">
    <div class="head">
      <span class="section-label">{{ t("missed.title", { count: missed.length }) }}</span>
      <button type="button" class="clear" data-h="btn" data-quiet data-ghostbtn data-cut="4" @click="clear">{{ t("missed.clear") }}</button>
    </div>
    <!-- One Tab stop, as the project list is (lib/rows, which knows a line by its `data-path`). -->
    <div class="lines" data-h="list" data-hclip data-scrolls @keydown="onKey">
      <div
        v-for="entry in missed"
        :key="id(entry)"
        class="line"
        data-h="row"
        role="button"
        :tabindex="id(entry) === tabStop ? 0 : -1"
        :data-path="id(entry)"
        :title="missedLine(entry)"
        @focus="focused = id(entry)"
        @click="open(entry)"
      >
        <span class="mark" aria-hidden="true"><span data-h="dot" :data-tone="dotTone(entry)"></span></span>
        <span class="text">
          <span class="name">{{ missedName(entry) }}</span>
          <span class="what">
            <span class="happened">{{ missedLine(entry) }}</span>
            <span class="when">{{ ` · ${ago(entry.at, now)}` }}</span>
          </span>
        </span>
        <Icon name="chevron" :size="12" class="go" />
      </div>
    </div>
  </section>
</template>

<style scoped>
/* Out of room, the popover has it give way before its other parts (Popover.vue: `.claude`), by
   what is over (`--gives`) and never under its head and two of its lines. `--room`: what its
   lines take when nothing is over. */
.missed {
  --room: min(var(--count) * 46px, 200px);
  display: flex;
  flex-direction: column;
  flex: 0 1e12 auto;
  min-height: calc(33px + max(min(var(--room), 92px), var(--room) - var(--gives, 0px)));
  padding-bottom: 6px;
}

.head .section-label {
  font-size: 10.5px;
  letter-spacing: 0.09em;
  color: var(--faint);
}

.head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  flex-shrink: 0;
  padding: 2px 10px 2px 16px;
}

.clear {
  width: auto;
  height: 22px;
  padding: 0 8px;
  border: 0;
  background: transparent;
  font-size: 12px;
  color: var(--muted);
}

.clear:hover {
  color: var(--lit);
}

/* Four and a half lines show; the rest is a scroll away. */
.lines {
  display: flex;
  flex-direction: column;
  min-height: 0;
  max-height: 200px;
  padding: 0 8px;
  overflow-y: auto;
  overscroll-behavior: contain;
}

.line {
  display: flex;
  align-items: center;
  gap: 10px;
  flex-shrink: 0;
  padding: 6px 8px;
}

/* The keyboard's line: the ring inside, so the room's edge never cuts it. */
.line:focus-visible {
  outline-offset: -2px;
}

/* As wide as a project's status mark in the list under it, so the names line up. */
.mark {
  width: 16px;
  height: 16px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  flex-shrink: 0;
}


.text {
  display: flex;
  flex-direction: column;
  gap: 1px;
  flex-grow: 1;
  min-width: 0;
}

.name {
  font-size: 13px;
  font-weight: 500;
  color: var(--strong);
}

.name,
.happened {
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

/* What happened gives way to when: the time is never cut. */
.what {
  display: flex;
  font-size: 12px;
  color: var(--muted);
}

.when {
  flex-shrink: 0;
  white-space: pre;
}

.go {
  flex-shrink: 0;
  color: var(--dim);
}
</style>
