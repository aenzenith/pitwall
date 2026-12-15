<script setup lang="ts">
// "Seni bekleyenler" (the user's pick, 14 Dec: Y1 with Y3's tick): what waits on the user now, one
// row each, pinned under Delta's talk the way the watch box stands. Drawn by the window from what it
// holds (./waiting), never from Delta's words, so it stays live while it shows: a row that is done
// stays a moment ticked, then leaves. A row's click goes where its own click on the Overview goes and
// folds the talk; the bar taken again brings the list back as things stand then.
import { computed, nextTick, onBeforeUnmount, ref, watch } from "vue";

import Icon from "../../components/Icon.vue";
import { delta } from "../../lib/assistant";
import { pageAsked } from "../../lib/checkpoint";
import { t } from "../../lib/i18n";
import { now } from "../../lib/store";
import { waitAge, waitingRows, type WaitRow } from "./waiting";

const props = defineProps<{ takeKeys: boolean }>();
const emit = defineEmits<{ leave: []; took: [] }>();

/** How long a row that is done stays, ticked, before it leaves (ms). */
const DONE_MS = 3000;

type Shown = { row: WaitRow; done: boolean };

/** The rows that just left the list, where they stood, ticked until they go. */
const gone = ref(new Map<string, { row: WaitRow; index: number }>());
const timers = new Map<string, ReturnType<typeof setTimeout>>();
let last: WaitRow[] = [];

watch(
  waitingRows,
  (rows) => {
    const live = new Set(rows.map((row) => row.key));
    const next = new Map(gone.value);
    last.forEach((row, index) => {
      if (live.has(row.key) || next.has(row.key)) return;
      next.set(row.key, { row, index });
      timers.set(
        row.key,
        setTimeout(() => {
          timers.delete(row.key);
          const left = new Map(gone.value);
          left.delete(row.key);
          gone.value = left;
        }, DONE_MS),
      );
    });
    // One back meanwhile is live again.
    for (const key of [...next.keys()]) {
      if (!live.has(key)) continue;
      next.delete(key);
      clearTimeout(timers.get(key));
      timers.delete(key);
    }
    gone.value = next;
    last = rows;
  },
  { immediate: true },
);

onBeforeUnmount(() => {
  for (const timer of timers.values()) clearTimeout(timer);
  timers.clear();
});

const shown = computed<Shown[]>(() => {
  const out: Shown[] = waitingRows.value.map((row) => ({ row, done: false }));
  const left = [...gone.value.values()].sort((a, b) => a.index - b.index);
  for (const each of left) out.splice(Math.min(each.index, out.length), 0, { row: each.row, done: true });
  return out;
});

const count = computed(() => waitingRows.value.length);

/** The row picked, by the pointer or ↑ ↓; the first one until then. */
const sel = ref(0);
watch(
  () => shown.value.length,
  (n) => {
    if (sel.value >= n) sel.value = Math.max(0, n - 1);
  },
);

/** A row's click: the window turns to the Overview first when its click opens there (a call, a
 * lane), the talk folds, and the row goes where it goes. */
function go(item: Shown): void {
  if (item.done) return;
  const row = item.row;
  if (row.overview) pageAsked.value = "overview";
  delta.open = false;
  void nextTick(() => row.go());
}

/** The word on the row picked: a meeting's joins it, as its "Katıl" does on the Overview (the row
 * itself only goes to it on the road); any other is the row's own click. */
function act(item: Shown): void {
  const join = item.row.join;
  if (!join) return go(item);
  if (item.done) return;
  delta.open = false;
  join();
}

const root = ref<HTMLElement | null>(null);
const focused = ref(false);

function onKey(event: KeyboardEvent): void {
  const n = shown.value.length;
  if (event.key === "ArrowDown" || event.key === "ArrowUp") {
    if (!n) return;
    event.preventDefault();
    sel.value = event.key === "ArrowDown" ? (sel.value + 1) % n : sel.value <= 0 ? n - 1 : sel.value - 1;
    root.value?.querySelectorAll<HTMLElement>(".wc-row")[sel.value]?.scrollIntoView({ block: "nearest" });
  } else if (event.key === "Enter" && event.target === root.value) {
    // Return on its × is the button's own.
    event.preventDefault();
    const item = shown.value[sel.value];
    if (item) go(item);
  } else if (event.key === "Escape") {
    event.preventDefault();
    event.stopPropagation();
    emit("leave");
  }
}

// The keyboard to the list as it comes up, when its suggestion was picked with ↵.
watch(
  () => props.takeKeys,
  async (take) => {
    if (!take) return;
    await nextTick();
    sel.value = 0;
    root.value?.focus();
    emit("took");
  },
  { immediate: true },
);
</script>

<template>
  <section
    ref="root"
    class="waitcard"
    data-h="pane"
    data-cut="7 7 7 7"
    tabindex="-1"
    :aria-label="t('assistant.waiting.head')"
    @keydown="onKey"
    @focus="focused = true"
    @blur="focused = false"
  >
    <header class="wc-head">
      <Icon name="bell" :size="12" :class="['wc-bell', { calm: !count }]" />
      <span class="wc-title">{{ t("assistant.waiting.head") }}</span>
      <span v-if="count" class="wc-count">{{ count }}</span>
      <span class="wc-sp"></span>
      <span class="wc-live"><i class="wc-dot" aria-hidden="true"></i>{{ t("assistant.waiting.live") }}</span>
      <button type="button" class="wc-x" data-h="btn" data-quiet :title="t('common.close')" :aria-label="t('common.close')" @mousedown.prevent @click="delta.waiting = false">
        <Icon name="close" :size="12" />
      </button>
    </header>
    <p v-if="!shown.length" class="wc-none"><Icon name="check" :size="11" class="wc-ok" />{{ t("assistant.waiting.none") }}</p>
    <div v-else class="wc-list" data-h="list" role="listbox" :aria-label="t('assistant.waiting.head')">
      <button
        v-for="(item, at) in shown"
        :key="item.row.key"
        type="button"
        :class="['wc-row', { done: item.done }]"
        data-h="row"
        role="option"
        tabindex="-1"
        :aria-selected="at === sel && !item.done"
        :disabled="item.done"
        @mousedown.prevent
        @mouseenter="sel = at"
        @click="go(item)"
      >
        <Icon :name="item.done ? 'check' : item.row.icon" :size="12" :class="['wc-kind', item.done ? 'ok' : item.row.tone]" />
        <span class="wc-place">{{ item.row.place }}</span>
        <span class="wc-what">
          <span class="wc-label">{{ item.row.what }}</span>
          <span v-if="item.row.sub" class="wc-sub">{{ item.row.sub }}</span>
        </span>
        <span class="wc-age">{{ item.done ? "" : waitAge(item.row, now) }}</span>
        <span v-if="at === sel && !item.done" class="wc-verb" data-h="btn" data-primary @click.stop="act(item)">{{ item.row.verb }}<Icon name="chevron" :size="10" /></span>
        <Icon v-else name="chevron" :size="11" :class="['wc-go', { hidden: item.done }]" />
      </button>
    </div>
    <footer v-if="focused && shown.length" class="wc-foot">
      <span><kbd>↑</kbd><kbd>↓</kbd>{{ t("assistant.waiting.keysPick") }}</span>
      <span><kbd>↵</kbd>{{ t("assistant.waiting.keysGo") }}</span>
      <span><kbd>esc</kbd>{{ t("assistant.waiting.keysBack") }}</span>
    </footer>
  </section>
</template>

<style scoped src="../board/reset.css"></style>
<style scoped>
.waitcard {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 10px 10px 8px;
  color: var(--ink);
  outline: none;
}

.wc-head {
  display: flex;
  align-items: center;
  gap: 7px;
  padding: 0 2px 0 4px;
  font-size: 12.5px;
  font-weight: 600;
}

.wc-bell {
  color: var(--warn);
}

.wc-bell.calm {
  color: var(--faint);
}

.wc-count {
  font-family: var(--font-mono);
  font-size: 11.5px;
  font-weight: 500;
  color: var(--faint);
}

.wc-sp {
  flex: 1;
}

.wc-live {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  font-size: 11.5px;
  font-weight: 400;
  color: var(--faint);
}

.wc-dot {
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: var(--run);
  box-shadow: 0 0 6px var(--run);
}

.wc-x {
  display: inline-grid;
  place-items: center;
  width: 22px;
  height: 22px;
  margin-left: 2px;
}

.wc-none {
  display: flex;
  align-items: center;
  gap: 7px;
  margin: 0;
  padding: 4px 4px 2px;
  font-size: 12.5px;
  color: var(--muted);
}

.wc-ok {
  color: var(--run);
}

.wc-list {
  display: grid;
  grid-template-columns: auto minmax(0, max-content) minmax(0, 1fr) auto auto;
  row-gap: 2px;
  max-height: 264px;
  overflow-y: auto;
}

.wc-row {
  grid-column: 1 / -1;
  display: grid;
  grid-template-columns: subgrid;
  align-items: center;
  column-gap: 10px;
  height: 32px;
  padding: 0 4px 0 8px;
  font-size: 12.5px;
  text-align: left;
  cursor: pointer;
  transition: opacity 0.4s ease;
}

.wc-row.done {
  cursor: default;
  opacity: 0.55;
}

.wc-row.done .wc-label,
.wc-row.done .wc-sub {
  text-decoration: line-through;
  text-decoration-color: var(--faint);
}

.wc-kind {
  color: var(--muted);
}

.wc-kind.warn {
  color: var(--warn);
}

.wc-kind.bad {
  color: var(--bad);
}

.wc-kind.ok {
  color: var(--run);
}

.wc-place {
  max-width: 18ch;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-family: var(--font-mono);
  font-size: 12px;
}

.wc-what {
  display: flex;
  align-items: baseline;
  gap: 8px;
  min-width: 0;
}

.wc-label {
  flex-shrink: 0;
  max-width: 100%;
  color: var(--ink);
}

.wc-label,
.wc-sub {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.wc-sub {
  font-size: 11.5px;
  color: var(--faint);
}

.wc-age {
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--faint);
  white-space: nowrap;
}

.wc-verb {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  height: 24px;
  padding: 0 8px;
  font-size: 12px;
  white-space: nowrap;
}

.wc-go {
  justify-self: end;
  margin-right: 8px;
  color: var(--faint);
}

.wc-go.hidden {
  visibility: hidden;
}

.wc-foot {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 2px 8px 0;
  font-size: 11.5px;
  color: var(--faint);
}

.wc-foot kbd {
  display: inline-block;
  min-width: 16px;
  margin-right: 3px;
  padding: 0 4px;
  border: 1px solid var(--line);
  border-radius: 3px;
  font-family: var(--font-mono);
  font-size: 10.5px;
  line-height: 15px;
  text-align: center;
  color: var(--muted);
}
</style>
