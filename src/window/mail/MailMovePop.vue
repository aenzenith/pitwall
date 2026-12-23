<script setup lang="ts">
// "Taşı": the folders of the mail's account in the kit's menu pane, lifted over the page under the
// button that asked (the bulk bar's, the read pane's). The folder moved to last comes first (↵ takes
// it); typing narrows the list; ↑/↓ walk it. A press outside or Esc lets it go. Nothing of it is kept
// but the last folder, in the page's memory.
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";

import { composing } from "../../lib/platform";
import Icon from "../../components/Icon.vue";
import { lift, liftAttr } from "../../lib/hud/lift";
import { t } from "../../lib/i18n";
import type { MailFolder } from "../../lib/types";

const props = defineProps<{
  anchor: HTMLElement | null;
  /** The account's folders, as the column lists them. */
  folders: MailFolder[];
  /** The account's name, for the heading. */
  account: string;
  count: number;
  /** The folder the mail is in: not offered. */
  here?: string;
  /** The folder moved to last in this account. */
  last?: string | null;
}>();
const emit = defineEmits<{ pick: [path: string]; close: [] }>();

const pop = ref<HTMLElement | null>(null);
const field = ref<HTMLInputElement | null>(null);
const place = ref<Record<string, string>>({ left: "0px", top: "0px" });
const query = ref("");
const at = ref(0);

/** What a mail may be moved to: no Drafts, no Sent, not Gmail's whole mail, not where it is. */
const offered = computed(() => props.folders.filter((folder) => folder.selectable && folder.role !== "drafts" && folder.role !== "sent" && folder.role !== "all" && folder.role !== "flagged" && folder.path !== props.here));
const lastFolder = computed(() => (query.value ? null : (offered.value.find((folder) => folder.path === props.last) ?? null)));
const matches = computed(() => {
  const typed = query.value.trim().toLocaleLowerCase();
  return offered.value.filter((folder) => !typed || nameOf(folder).toLocaleLowerCase().includes(typed));
});
/** Every row in its order, for ↑/↓ and ↵. */
const rows = computed(() => [...(lastFolder.value ? [lastFolder.value] : []), ...matches.value]);
watch(query, () => (at.value = 0));

function nameOf(folder: MailFolder): string {
  return folder.role === "inbox" ? t("mail.move.inbox") : folder.name;
}

function iconOf(folder: MailFolder): "inbox" | "archive" | "trash" | "shield" | "folder" {
  if (folder.role === "inbox") return "inbox";
  if (folder.role === "archive") return "archive";
  if (folder.role === "trash") return "trash";
  if (folder.role === "junk") return "shield";
  return "folder";
}

function onFieldKey(event: KeyboardEvent): void {
  if (composing(event)) return;
  if (event.key === "ArrowDown" || event.key === "ArrowUp") {
    event.preventDefault();
    at.value = Math.max(0, Math.min(rows.value.length - 1, at.value + (event.key === "ArrowDown" ? 1 : -1)));
  } else if (event.key === "Enter") {
    event.preventDefault();
    const row = rows.value[at.value];
    if (row) emit("pick", row.path);
  }
}

function onDown(event: PointerEvent): void {
  const target = event.target as Node | null;
  if (pop.value && target && !pop.value.contains(target) && !props.anchor?.contains(target)) emit("close");
}

function onKey(event: KeyboardEvent): void {
  if (composing(event)) return;
  if (event.key === "Escape" && !event.defaultPrevented) {
    event.preventDefault();
    emit("close");
    props.anchor?.focus({ preventScroll: true });
  }
}

onMounted(async () => {
  const box = props.anchor?.getBoundingClientRect();
  if (box) {
    const width = 280;
    const tall = 320;
    const left = Math.max(8, Math.min(box.right - width, window.innerWidth - width - 8));
    const below = box.bottom + 6;
    place.value =
      below + tall > window.innerHeight ? { left: `${left}px`, bottom: `${Math.round(window.innerHeight - box.top + 6)}px` } : { left: `${left}px`, top: `${Math.round(below)}px` };
  }
  await nextTick();
  lift(pop.value);
  field.value?.focus({ preventScroll: true });
  document.addEventListener("pointerdown", onDown, true);
  window.addEventListener("keydown", onKey);
});

onBeforeUnmount(() => {
  document.removeEventListener("pointerdown", onDown, true);
  window.removeEventListener("keydown", onKey);
});
</script>

<template>
  <div ref="pop" class="mvp" :popover="liftAttr" data-hroot="menu" data-h="pane" data-cut="6 6 6 6" :style="place" role="dialog" :aria-label="t('mail.move.title', { count })">
    <div class="mvh">
      {{ t("mail.move.title", { count }) }} · <span class="mva">{{ account }}</span>
    </div>
    <label class="mvf" data-h="field">
      <Icon name="search" :size="12" />
      <input ref="field" v-model="query" type="text" spellcheck="false" autocomplete="off" :placeholder="t('mail.move.search')" :aria-label="t('mail.move.search')" @keydown="onFieldKey" />
    </label>
    <div class="mvl" data-h="list" role="listbox" :aria-label="t('mail.move.folders')">
      <template v-if="lastFolder">
        <div class="mvg section-label">{{ t("mail.move.last") }}</div>
        <div role="option" data-h="row" :aria-selected="at === 0" :data-on="at === 0 ? '1' : undefined" class="mvr" @click="emit('pick', lastFolder.path)" @mouseenter="at = 0">
          <Icon :name="iconOf(lastFolder)" :size="13" /><span>{{ nameOf(lastFolder) }}</span><kbd class="mvk">↵</kbd>
        </div>
        <div class="mvg section-label">{{ t("mail.move.folders") }}</div>
      </template>
      <div
        v-for="(folder, index) in matches"
        :key="folder.path"
        role="option"
        data-h="row"
        :aria-selected="at === index + (lastFolder ? 1 : 0)"
        :data-on="at === index + (lastFolder ? 1 : 0) ? '1' : undefined"
        class="mvr"
        :style="{ paddingLeft: `${10 + (query ? 0 : folder.depth) * 14}px` }"
        @click="emit('pick', folder.path)"
        @mouseenter="at = index + (lastFolder ? 1 : 0)"
      >
        <Icon :name="iconOf(folder)" :size="13" /><span>{{ nameOf(folder) }}</span>
      </div>
      <p v-if="!matches.length" class="mvn">{{ t("mail.move.none") }}</p>
    </div>
  </div>
</template>

<style scoped src="./reset.css"></style>
<style scoped>
.mvp {
  position: fixed;
  margin: 0;
  inset: auto;
  border: 0;
  background: transparent;
  color: inherit;
  overflow: visible;
  width: 280px;
  padding: 8px;
  display: flex;
  flex-direction: column;
  gap: 4px;
}
.mvh {
  padding: 4px 8px 6px;
  font-size: 12px;
  color: var(--text-subtle);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.mva {
  color: var(--text-soft);
}
.mvf {
  display: flex;
  align-items: center;
  gap: 7px;
  height: 28px;
  padding: 0 9px;
  margin: 0 2px 4px;
  color: var(--text-faint);
}
.mvf input {
  flex: 1;
  min-width: 0;
  border: 0;
  outline: 0;
  background: transparent;
  color: var(--text);
  font: inherit;
  font-size: 12.5px;
  -webkit-user-select: text;
  user-select: text;
}
.mvl {
  display: flex;
  flex-direction: column;
  gap: 2px;
  max-height: 260px;
  overflow: auto;
}
.mvg {
  padding: 8px 8px 4px;
}
.mvr {
  display: flex;
  align-items: center;
  gap: 9px;
  min-height: 28px;
  padding: 0 10px;
  font-size: 12.5px;
  color: var(--text-soft);
  cursor: pointer;
}
.mvr span {
  flex: 1;
  min-width: 0;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.mvr[data-on] {
  color: var(--text-strong);
}
.mvk {
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--text-faint);
}
.mvn {
  margin: 6px 10px;
  font-size: 12px;
  color: var(--text-faint);
}
</style>
