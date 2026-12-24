<script setup lang="ts">
import { computed, nextTick, onUnmounted, ref, watch } from "vue";

import Icon from "../../components/Icon.vue";
import Spinner from "../../components/Spinner.vue";
import { install, installEach, isInstalling } from "../../lib/deps";
import { disk, diskRows, diskSize, diskSums, loadDisk, openDisk, picked, toggle, type DiskRow } from "../../lib/disk";
import { language, t } from "../../lib/i18n";
import { rowKeys } from "../../lib/rows";
import { useSlide } from "../../lib/slide";
import { deps, snapshot, visible } from "../../lib/store";

/**
 * The Garage's Disk tab: the disk's free space, and every project's folders that can be made again,
 * the largest first. A row is picked whole; one that can't go is locked and says why. What was
 * cleaned stands over them, with the packages' way back.
 */

/** While the list is on screen, what runs is looked at this often: a row locks and opens with it. */
const LOOK_MS = 15_000;

/* ---------- the head ---------- */

/** The volume in three parts, in hundredths: what the list holds, everything else, free. */
const parts = computed(() => {
  const volume = disk.value?.volume;
  if (!volume?.total) return null;
  const used = Math.max(0, volume.total - volume.free);
  const listed = Math.min(used, diskSums.value.listed);
  const share = (bytes: number): number => (bytes / volume.total) * 100;
  return { ...volume, other: share(used - listed), listed: share(listed) };
});

const percent = (share: number): string => new Intl.NumberFormat(language.value, { style: "percent", maximumFractionDigits: share < 0.1 ? 1 : 0 }).format(share);

const done = computed(() => disk.value?.done ?? null);
/** What the list said of the folders that went. */
const promised = computed(() => (done.value?.ends ?? []).filter((end) => end.end !== "kept" && end.end !== "failed").reduce((all, end) => all + (end.size ?? 0), 0));

/** What the head's right side tells: free space once the picks are gone, what the last clean-up
 * really gave, else what could go in all. */
const outcome = computed(() => {
  const volume = disk.value?.volume;
  if (picked.value.length && volume) return { label: t("deps.disk.after"), value: diskSize(Math.min(volume.total, volume.free + diskSums.value.picked)), hint: t("deps.disk.afterHint"), good: true };
  if (done.value && promised.value) return { label: t("deps.disk.freed"), value: diskSize(done.value.freed), hint: t("deps.disk.freedHint", { size: diskSize(promised.value) }), good: true };
  return { label: t("deps.disk.canClean"), value: diskSize(diskSums.value.free), hint: t("deps.disk.canCleanHint"), good: false };
});

/** What each side of the head may come to say: it stands as wide as the widest from the start, so
 * that the bar between them keeps its place as rows are picked and folders go. */
const widest = computed(() => {
  const volume = disk.value?.volume;
  if (!volume?.total) return { free: [], outcome: [] };
  return {
    free: [t("deps.disk.freeOf", { total: diskSize(volume.total), share: percent(volume.free / volume.total) }), t("deps.disk.before", { size: diskSize(volume.total) })],
    outcome: [t("deps.disk.canCleanHint"), t("deps.disk.afterHint"), t("deps.disk.freedHint", { size: diskSize(volume.total) })],
  };
});

/* ---------- the rows ---------- */

const most = computed(() => Math.max(1, ...diskRows.value.map((row) => row.size ?? 0)));
const level = (row: DiskRow): number => (row.size ? Math.max(1, Math.round((row.size / most.value) * 100)) : 0);

/** The list is one Tab stop: the row last gone to, else the first. */
const at = ref<string | null>(null);
const stop = computed(() => diskRows.value.find((row) => row.key === at.value)?.key ?? diskRows.value[0]?.key);

function press(key: string): void {
  at.value = key;
  const row = diskRows.value.find((each) => each.key === key);
  if (row) toggle(row);
}

function onKey(event: KeyboardEvent): void {
  rowKeys(event, { move: (key) => (at.value = key), enter: press, space: press });
}

const installing = (row: DiskRow): boolean => {
  const report = deps.value?.find((each) => each.path === row.install?.project);
  return !!report && !!row.install?.ecosystems.some((ecosystem) => isInstalling(report, ecosystem));
};

function reinstall(row: DiskRow): void {
  if (!row.install || installing(row)) return;
  const { project, ecosystems } = row.install;
  void (ecosystems.length === 1 ? install(project, ecosystems[0]) : installEach(project, ecosystems));
}

/* ---------- life ---------- */

const list = ref<HTMLElement | null>(null);
// A row that stays slides to its new place, as the sizes are in or a folder went.
useSlide(list, () => diskRows.value.map((row) => row.key).join(), "top");
// What the clean-up did stands at the top.
watch(done, (now, before) => now && now.at !== before?.at && void nextTick(() => list.value?.scrollTo({ top: 0 })));

watch(visible, (on) => on && void openDisk(), { immediate: true });
const timer = window.setInterval(() => visible.value && void loadDisk(), LOOK_MS);
onUnmounted(() => window.clearInterval(timer));

// A server or a command that starts or ends locks a row, or opens it: asked for as it happens.
const running = computed(() => (snapshot.value?.projects ?? []).map((project) => `${project.path} ${project.status} ${project.commands.map((command) => command.status).join()}`).join("\n"));
watch(running, () => void loadDisk());
</script>

<template>
  <div class="disk">
    <section class="disk-head" data-h="sheet" data-bend="left" data-cut="4 14 4 14">
      <div class="fact">
        <span class="section-label">{{ t("deps.disk.free") }}</span>
        <b class="big" :class="{ low: parts && parts.free / parts.total < 0.05 }">{{ parts ? diskSize(parts.free) : "–" }}</b>
        <span class="hint">{{ !parts ? "" : done && promised && !picked.length ? t("deps.disk.before", { size: diskSize(done.before) }) : t("deps.disk.freeOf", { total: diskSize(parts.total), share: percent(parts.free / parts.total) }) }}</span>
        <span v-for="text in widest.free" :key="text" class="hint sizer" aria-hidden="true">{{ text }}</span>
      </div>
      <div class="room">
        <div class="stack" aria-hidden="true">
          <i class="other" :style="{ width: `${parts?.other ?? 0}%` }"></i>
          <i class="listed" :style="{ width: `${parts?.listed ?? 0}%` }"></i>
        </div>
        <div class="legend">
          <span><i class="other"></i>{{ t("deps.disk.legend.other") }}</span>
          <span><i class="listed"></i>{{ t("deps.disk.legend.listed") }}<template v-if="diskSums.listed"> · {{ diskSize(diskSums.listed) }}</template></span>
          <span><i class="empty"></i>{{ t("deps.disk.legend.free") }}</span>
        </div>
      </div>
      <div class="fact">
        <span class="section-label">{{ outcome.label }}</span>
        <b class="big" :class="{ good: outcome.good }">{{ outcome.value }}</b>
        <span class="hint">{{ outcome.hint }}</span>
        <span v-for="text in widest.outcome" :key="text" class="hint sizer" aria-hidden="true">{{ text }}</span>
        <span class="section-label sizer" aria-hidden="true">{{ t("deps.disk.after") }}</span>
      </div>
    </section>

    <section class="disk-body" data-h="sheet" data-bend="left" data-top="flat" data-cut="4 14 4 14">
      <p v-if="!diskRows.length" class="none" role="status">
        <template v-if="disk?.measuring || !disk?.measuredAt"><Spinner />{{ t("deps.disk.measuring") }}</template>
        <template v-else>{{ t("deps.disk.empty") }}</template>
      </p>
      <div v-else ref="list" class="rows" role="group" data-hclip :aria-label="t('deps.tab.disk')" @keydown="onKey">
        <div
          v-for="row in diskRows"
          :key="row.key"
          data-h="row"
          :class="['row', { free: row.free, on: row.on }]"
          :data-path="row.key"
          :data-slide="row.key"
          :role="row.free ? 'checkbox' : 'group'"
          :aria-checked="row.free ? row.on : undefined"
          :aria-label="[row.title, row.what, row.size === null ? '' : diskSize(row.size), row.text].filter(Boolean).join(', ')"
          :tabindex="row.key === stop ? 0 : -1"
          @click="press(row.key)"
        >
          <span class="mark">
            <Spinner v-if="row.mark === 'busy'" />
            <span v-else-if="row.mark === 'check'" data-h="check" aria-hidden="true"></span>
            <Icon v-else-if="row.mark === 'lock'" name="lock" :size="13" />
            <Icon v-else-if="row.mark === 'done'" name="check" :size="13" class="ok" />
          </span>
          <span class="words what">
            <b>{{ row.title }}</b>
            <span :title="row.where">{{ [row.what, row.where].filter(Boolean).join(" · ") }}</span>
          </span>
          <i class="bar" data-h="bar" data-max="100" :data-v="level(row)" :data-tone="row.on ? 'claude' : 'idle'" aria-hidden="true"></i>
          <span class="size">{{ row.size === null ? "" : diskSize(row.size) }}</span>
          <span class="words why">
            <span class="lead" :title="row.text">{{ row.text }}</span>
            <span :title="row.note">{{ row.note }}</span>
          </span>
          <button v-if="row.install" type="button" class="again" data-h="btn" tabindex="-1" :title="row.install.commands" :aria-label="t('deps.installName', { command: row.install.commands, name: row.title })" :aria-busy="installing(row)" :disabled="installing(row) || !!disk?.cleaning" @click.stop="reinstall(row)">
            <Spinner v-if="installing(row)" :size="11" />
            <Icon v-else name="download" :size="12" />
            {{ t(installing(row) ? "deps.disk.reinstalling" : "deps.disk.reinstall") }}
          </button>
        </div>
      </div>
    </section>
  </div>
</template>

<style scoped>
@layer hud-reset {
  button[data-h] {
    border: 0;
    border-radius: 0;
    background-color: transparent;
    box-shadow: none;
  }
}

.disk {
  flex: 1 1 auto;
  min-height: 0;
  display: flex;
  flex-direction: column;
  gap: 14px;
  padding: 22px 18px 14px;
  container: disk / inline-size;
}

.disk-head {
  flex-shrink: 0;
  display: flex;
  align-items: center;
  gap: 34px;
  padding: 20px 24px;
}

.fact {
  flex-shrink: 0;
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.big {
  font-size: 24px;
  font-weight: 600;
  line-height: 30px;
  color: var(--text-strong);
  font-variant-numeric: tabular-nums;
}

.big.low {
  color: var(--claude-text);
}

.big.good {
  color: var(--run-text);
}

.hint {
  min-height: 16px;
  font-size: 12px;
  line-height: 16px;
  color: var(--text-subtle);
  white-space: nowrap;
}

.sizer {
  height: 0;
  min-height: 0;
  margin-top: -4px;
  overflow: hidden;
  visibility: hidden;
}

.room {
  flex: 1 1 auto;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 11px;
}

.stack {
  height: 12px;
  display: flex;
  gap: 2px;
  background: var(--line-inset);
}

i.other {
  background: var(--text-faint);
}

i.listed {
  background: var(--warn);
}

i.empty {
  background: var(--line-inset);
}

.legend {
  display: flex;
  flex-wrap: wrap;
  gap: 4px 16px;
  font-size: 12px;
  color: var(--text-subtle);
}

.legend span {
  display: flex;
  align-items: center;
  gap: 6px;
  white-space: pre;
}

.legend i {
  width: 9px;
  height: 9px;
}

.disk-body {
  flex: 1 1 auto;
  min-height: 0;
  display: flex;
  flex-direction: column;
  padding: 14px 0 6px;
}

.rows {
  flex: 1 1 auto;
  min-height: 0;
  overflow-x: hidden;
  overflow-y: auto;
  display: flex;
  flex-direction: column;
  gap: 2px;
  padding: 0 12px 10px;
}

.row {
  position: relative;
  flex-shrink: 0;
  height: 56px;
  display: grid;
  grid-template-columns: 16px minmax(0, 260px) minmax(60px, 220px) 66px minmax(0, 1fr) auto;
  align-items: center;
  gap: 16px;
  padding: 0 12px;
}

/* A row far from sight isn't drawn: a long list of projects has well over a hundred. */
.row {
  content-visibility: auto;
  contain-intrinsic-height: 56px;
}

.row.free {
  cursor: pointer;
}

.row:focus-visible {
  outline-offset: -2px;
}

.mark {
  display: flex;
  justify-content: center;
  color: var(--text-faint);
}

.mark .ok {
  color: var(--run-text);
}

.words {
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.words > * {
  min-width: 0;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  font-size: 12px;
  color: var(--text-subtle);
}

.words > b {
  font-size: 13px;
  font-weight: 550;
  color: var(--text);
}

.words > .lead {
  font-size: 12.5px;
  color: var(--text-muted);
}

.size {
  text-align: right;
  font-size: 13px;
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
  color: var(--text-strong);
}

.again {
  height: 26px;
  padding: 0 10px;
  display: inline-flex;
  align-items: center;
  gap: 6px;
  font-size: 12px;
  white-space: nowrap;
}

.none {
  margin: 0;
  padding: 40px 12px;
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 10px;
  color: var(--text-muted);
}

/* In a narrow window the bars go first: the sizes say the same. */
@container disk (max-width: 860px) {
  .disk-head {
    gap: 20px;
    padding: 18px 20px;
  }

  .row {
    grid-template-columns: 16px minmax(0, 0.8fr) 66px minmax(0, 1fr) auto;
    gap: 12px;
  }

  .bar {
    display: none;
  }
}
</style>
