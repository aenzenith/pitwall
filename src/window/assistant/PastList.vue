<script setup lang="ts">
import { computed, nextTick, onMounted, ref, watch } from "vue";

import Spinner from "../../components/Spinner.vue";
import { clock } from "../../lib/day";
import { pastAt, pastGroups } from "../../lib/deltaPast";
import { t } from "../../lib/i18n";
import type { AssistantPast } from "../../lib/types";

/**
 * Delta's past conversations in the talk's place (the user's pick, 15 Dec: A4 Y1): by the day of
 * each one's last message, its name (or "Adsız konuşma"), "açık" on the one open and the time. A
 * row takes that conversation up (`pick`); ↑ ↓ ↵ and Esc as the waiting list's. `items`: as the core
 * read them as the list opened, null meanwhile; `resuming`: the session being taken up.
 */
const props = defineProps<{ items: AssistantPast[] | null; takeKeys: boolean; resuming: string | null }>();
const emit = defineEmits<{ pick: [item: AssistantPast]; leave: []; took: [] }>();

const groups = computed(() => pastGroups(props.items ?? [], Date.now()));
/** The rows in the order they show, for the keys. */
const flat = computed(() => groups.value.flatMap((group) => group.items));
/** Only the open one, or none: there is nothing else to go back to. */
const alone = computed(() => props.items !== null && !props.items.some((item) => !item.open));

/** The row picked, by the pointer or ↑ ↓; the first until then. */
const sel = ref(0);
watch(
  () => flat.value.length,
  (n) => {
    if (sel.value >= n) sel.value = Math.max(0, n - 1);
  },
);

const root = ref<HTMLElement | null>(null);

function onKey(event: KeyboardEvent): void {
  const n = flat.value.length;
  if (event.key === "ArrowDown" || event.key === "ArrowUp") {
    if (!n) return;
    event.preventDefault();
    sel.value = event.key === "ArrowDown" ? (sel.value + 1) % n : sel.value <= 0 ? n - 1 : sel.value - 1;
    root.value?.querySelectorAll<HTMLElement>(".pl-row")[sel.value]?.scrollIntoView({ block: "nearest" });
  } else if (event.key === "Enter") {
    event.preventDefault();
    const item = flat.value[sel.value];
    if (item && !props.resuming) emit("pick", item);
  } else if (event.key === "Escape") {
    event.preventDefault();
    event.stopPropagation();
    emit("leave");
  }
}

/** The keyboard to the list as it comes up. Not from setup: under the talk's `out-in` the list is
 * set up before the box it replaces has left, and mounted only then. */
async function takeKeys(): Promise<void> {
  await nextTick();
  if (!root.value) return;
  sel.value = 0;
  root.value.focus();
  emit("took");
}
watch(
  () => props.takeKeys,
  (take) => take && void takeKeys(),
);
onMounted(() => props.takeKeys && void takeKeys());
</script>

<template>
  <div ref="root" class="pastlist" tabindex="-1" :aria-label="t('assistant.past.title')" @keydown="onKey">
    <p v-if="items === null" class="pl-wait"><Spinner :size="11" />{{ t("assistant.past.reading") }}</p>
    <div v-else class="pl-list" data-h="list" role="listbox" :aria-label="t('assistant.past.title')">
      <template v-for="group in groups" :key="group.day">
        <div class="pl-day" role="presentation">{{ group.label }}</div>
        <button
          v-for="item in group.items"
          :key="item.session"
          type="button"
          class="pl-row"
          data-h="row"
          role="option"
          tabindex="-1"
          :aria-selected="flat.indexOf(item) === sel"
          :aria-current="item.open ? 'true' : undefined"
          :disabled="!!resuming"
          @mousedown.prevent
          @mouseenter="sel = flat.indexOf(item)"
          @click="emit('pick', item)"
        >
          <span :class="['pl-title', { untitled: !item.title }]">{{ item.title || t("assistant.past.untitled") }}</span>
          <span class="pl-sp"></span>
          <Spinner v-if="resuming === item.session" :size="11" />
          <span v-else-if="item.open" class="pl-open">{{ t("assistant.past.open") }}</span>
          <span class="pl-time">{{ clock(pastAt(item)) }}</span>
        </button>
      </template>
      <p v-if="alone" class="pl-none">{{ t("assistant.past.none") }}</p>
    </div>
  </div>
</template>

<style scoped src="../board/reset.css"></style>
<style scoped>
.pastlist {
  display: flex;
  flex-direction: column;
  min-height: 0;
  outline: none;
  -webkit-user-select: none;
  user-select: none;
}

.pl-list {
  display: flex;
  flex-direction: column;
}

.pl-day {
  padding: 10px 8px 4px;
  font-size: 10px;
  font-weight: 600;
  letter-spacing: 0.14em;
  text-transform: uppercase;
  color: var(--faint);
}

.pl-day:first-child {
  padding-top: 2px;
}

.pl-row {
  height: 32px;
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 0 10px;
  font-size: 13px;
  color: var(--ink);
  text-align: left;
  flex-shrink: 0;
  cursor: pointer;
}

.pl-row:disabled {
  cursor: default;
}

.pl-title {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.pl-title.untitled {
  color: var(--faint);
}

.pl-sp {
  flex: 1;
}

.pl-open {
  flex-shrink: 0;
  white-space: nowrap;
  font-size: 11.5px;
  color: var(--muted);
}

.pl-time {
  flex-shrink: 0;
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--faint);
}

.pl-none,
.pl-wait {
  margin: 10px 8px 0;
  font-size: 12px;
  color: var(--muted);
}

.pl-wait {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-top: 2px;
}
</style>
