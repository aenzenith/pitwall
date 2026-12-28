<script setup lang="ts">
// The checkpoint (Kontrol noktası): every listed project's pull request, the reviews asked of the
// user and each branch's newest CI run, read from Bitbucket and GitHub (core/hosts.rs), in groups
// (reviews asked, red, those that couldn't be read, waiting on a person, running, green, pull
// requests without a run), each newest first, each run's jobs as sectors. The
// row picked opens on the right whole, its red step's log with it (detail/CodeBlock). The green runs
// of the last day stand open, the older ones folded under "Older". A red row's right-click hides it
// until the user shows it again: it waits folded at the foot, under "Hidden".
import { computed, onMounted, ref, watch } from "vue";

import Icon from "../components/Icon.vue";
import SectorBar from "../components/SectorBar.vue";
import Spinner from "../components/Spinner.vue";
import { HOST_NAMES, codes, checkpointPick, isHidden, isRed, refreshCodes, reviewLine, runSub, runWhen } from "../lib/checkpoint";
import { ago } from "../lib/format";
import { t } from "../lib/i18n";
import { showProjectMenu, type ProjectMenuEntry } from "../lib/projectMenu";
import { api, now, snapshot } from "../lib/store";
import type { CodeView, Host, RunStep } from "../lib/types";
import CodeBlock from "./detail/CodeBlock.vue";

type Tone = "ask" | "bad" | "unread" | "hold" | "live" | "ok" | "pr";
/** `at`: when it happened (a run its end, else its start; a review when it was asked), newest first. */
type Row = { at: number; key: string; path: string; name: string; host: Host; line: string; sub: string; tone: Tone; when: string; steps: RunStep[] | null; stopped?: boolean; hidden?: boolean };

const nameOf = (path: string): string => snapshot.value?.projects.find((p) => p.path === path)?.name ?? path.split("/").pop() ?? path;

const rows = computed<Row[]>(() => {
  const out: Row[] = [];
  for (const code of codes.value) {
    const name = nameOf(code.path);
    const host = code.host;
    for (const ask of code.asks) {
      out.push({ at: ask.at, key: `${code.path}#ask${ask.id}`, path: code.path, name, host, line: `#${ask.id} ${ask.title}`, sub: t("checkpoint.ask.line", { who: ask.author }), tone: "ask", when: ago(ask.at, now.value), steps: null });
    }
    const run = code.run;
    if (!run) {
      // No run to show: why it couldn't be read, else its open pull request, which has none.
      const line = code.pr ? `#${code.pr.id} ${code.pr.title}` : code.branch;
      const bare = { at: 0, key: `${code.path}#run`, path: code.path, name, host, line, when: "", steps: null };
      if (code.problem) out.push({ ...bare, sub: t(`checkpoint.problem.${code.problem}`), tone: "unread" });
      else if (code.pr) out.push({ ...bare, sub: reviewLine(code), tone: "pr" });
      continue;
    }
    const tone: Tone = isRed(run) ? "bad" : run.state === "running" ? "live" : run.state === "waiting" ? "hold" : "ok";
    out.push({
      at: run.ended ?? run.started,
      key: `${code.path}#run`,
      path: code.path,
      name,
      host,
      line: code.pr ? `#${code.pr.id} ${code.pr.title}` : `${run.label} · ${code.branch}`,
      sub: code.pr ? `${run.label} · ${runSub(run, now.value)}` : runSub(run, now.value),
      tone,
      when: runWhen(run, now.value),
      steps: run.steps,
      stopped: run.state === "stopped",
      hidden: isHidden(code),
    });
  }
  return out;
});

const GROUPS = [
  { id: "ask", label: "checkpoint.group.ask" },
  { id: "bad", label: "checkpoint.group.red" },
  { id: "unread", label: "checkpoint.group.unread" },
  { id: "hold", label: "checkpoint.group.waiting" },
  { id: "live", label: "checkpoint.group.running" },
  { id: "ok", label: "checkpoint.group.green" },
  { id: "pr", label: "checkpoint.group.pr" },
] as const;

/** Both hosts, or one of them. */
const seg = ref<"all" | Host>("all");
const hostsShown = computed(() => new Set(codes.value.map((code: CodeView) => code.host)));
/** The one picked; with one host left (the other turned off) its buttons are gone, so all of it. */
const host = computed(() => (hostsShown.value.size > 1 ? seg.value : "all"));
const hostOk = (row: Row) => host.value === "all" || row.host === host.value;
/** How long a green run stands open before it folds under "Older". */
const FRESH_MS = 24 * 60 * 60_000;
/** The older green runs: folded until the user opens them (the page's memory). */
const olderOpen = ref(false);
const shown = computed(() =>
  GROUPS.map((group) => {
    const all = rows.value.filter((row) => row.tone === group.id && !row.hidden && hostOk(row)).sort((a, b) => b.at - a.at);
    const old = (row: Row) => group.id === "ok" && now.value - row.at > FRESH_MS;
    return { ...group, all: all.length, rows: all.filter((row) => !old(row)), older: all.filter(old) };
  }),
);
const empty = computed(() => !rows.value.some(hostOk));
const emptyTitle = computed(() => t(reading.value ? "checkpoint.reading.title" : host.value === "all" ? "checkpoint.empty.title" : `checkpoint.empty.host.${host.value}`));
/** The first round since the start (or since a host was turned on) isn't over: empty means not yet
 * read, and the page says it is reading rather than that there is nothing. */
const reading = computed(() => !!snapshot.value?.hosts?.reading);

/** The red runs hidden, at the foot: folded until the user opens them (the page's memory). */
const hiddenRows = computed(() => rows.value.filter((row) => row.hidden && hostOk(row)));
const hiddenOpen = ref(false);

/** A row's right-click: its project's menu (lib/projectMenu), and under it a red row's hide, or a
 * hidden one's show again. */
function rowMenu(event: MouseEvent, row: Row): void {
  const hide = !row.hidden;
  const extra: ProjectMenuEntry[] =
    row.tone === "bad" ? [{ kind: "item", key: "hide", label: t(hide ? "checkpoint.menu.hide" : "checkpoint.menu.show"), icon: hide ? "minus" : "eye", enabled: true, run: () => void api.hostsHide(row.path, hide) }] : [];
  showProjectMenu(event, { kind: "project", path: row.path }, extra);
}

/** The row picked: a notification's or "Kontrol noktasında aç"'s project, else the first red one,
 * else the first. */
const chosen = ref<string | null>(null);
function pickPath(path: string): void {
  const row = rows.value.find((r) => r.path === path && r.tone !== "ask") ?? rows.value.find((r) => r.path === path);
  if (row) chosen.value = row.key;
}
watch(
  checkpointPick,
  (path) => {
    if (!path) return;
    pickPath(path);
    checkpointPick.value = null;
  },
  { immediate: true },
);
const picked = computed(() => {
  const listed = shown.value.flatMap((group) => [...group.rows, ...(olderOpen.value ? group.older : [])]);
  const folded = hiddenOpen.value ? hiddenRows.value : [];
  return [...listed, ...folded].find((row) => row.key === chosen.value) ?? listed.find((row) => row.tone === "bad") ?? listed[0] ?? folded[0] ?? null;
});

onMounted(refreshCodes);
</script>

<template>
  <main class="checkpoint">
    <header class="checkpoint-bar" data-on-road data-tauri-drag-region>
      <div class="heading">
        <span class="title">{{ t("checkpoint.title") }}</span>
        <span class="subtitle">{{ t("checkpoint.subtitle") }}</span>
      </div>
      <span class="grow"></span>
      <div v-if="hostsShown.size > 1" class="seg" data-h="seg" role="group" :aria-label="t('checkpoint.hosts')">
        <button type="button" data-h="btn" :data-sel="host === 'all' ? '1' : '0'" :class="{ on: host === 'all' }" @click="seg = 'all'">{{ t("checkpoint.all") }}</button>
        <button v-for="one in ['bitbucket', 'github'] as Host[]" :key="one" type="button" data-h="btn" lang="en" :data-sel="host === one ? '1' : '0'" :class="{ on: host === one }" @click="seg = one">{{ HOST_NAMES[one] }}</button>
      </div>
    </header>
    <div :class="['body', { solo: empty }]">
      <section class="col" data-h="sheet" data-bend="left" data-cut="4 14 4 14" data-grid="0 0 0 0">
        <div v-if="empty" class="empty">
          <Spinner v-if="reading" :size="18" />
          <svg v-else width="22" height="22" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><circle cx="18" cy="18" r="3" /><circle cx="6" cy="6" r="3" /><path d="M13 6h3a2 2 0 0 1 2 2v7M6 9v12" /></svg>
          <b>{{ emptyTitle }}</b>
          <span>{{ t(reading ? "checkpoint.reading.body" : "checkpoint.empty.body") }}</span>
        </div>
        <template v-for="group in shown" :key="group.id">
          <div v-if="group.all" class="gl section-label">{{ t(group.label) }} <span class="n">{{ group.all }}</span></div>
          <button
            v-for="row in group.rows"
            :key="row.key"
            type="button"
            data-h="row"
            :data-on="picked?.key === row.key ? '1' : undefined"
            :class="['row', row.tone, { on: picked?.key === row.key, stopped: row.stopped }]"
            @click="chosen = row.key"
            @contextmenu.prevent="rowMenu($event, row)"
          >
            <span class="sg">
              <Spinner v-if="row.tone === 'live'" :size="10" />
              <svg v-else-if="row.tone === 'bad'" width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.6" stroke-linecap="round"><path d="M18 6 6 18M6 6l12 12" /></svg>
              <svg v-else-if="row.tone === 'ask'" width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M2 12s3.6-7 10-7 10 7 10 7-3.6 7-10 7S2 12 2 12z" /><circle cx="12" cy="12" r="3" /></svg>
              <Icon v-else-if="row.tone === 'hold'" name="clock" :size="12" />
              <Icon v-else-if="row.tone === 'pr'" name="pull-request" :size="12" />
              <svg v-else-if="row.tone === 'unread'" width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.6" stroke-linecap="round"><path d="M12 5v9M12 19v.01" /></svg>
              <svg v-else-if="row.stopped" width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.6" stroke-linecap="round"><path d="M6 12h12" /></svg>
              <svg v-else width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.6" stroke-linecap="round" stroke-linejoin="round"><path d="M20 6 9 17l-5-5" /></svg>
            </span>
            <span class="tx">
              <span class="l1"><b>{{ row.name }}</b><span class="ln">{{ row.line }}</span></span>
              <span class="l2"><span lang="en">{{ HOST_NAMES[row.host] }}</span> · {{ row.sub }}</span>
            </span>
            <SectorBar v-if="row.steps" class="rsb" :steps="row.steps" labels />
            <span class="when">{{ row.when }}</span>
          </button>
          <button v-if="group.older.length" type="button" :class="['gl', 'section-label', 'hid-head', 'older', { open: olderOpen }]" :aria-expanded="olderOpen" @click="olderOpen = !olderOpen">
            <Icon class="fold" name="chevron" :size="10" />{{ t("checkpoint.group.older") }} <span class="n">{{ group.older.length }}</span>
          </button>
          <button
            v-for="row in olderOpen ? group.older : []"
            :key="row.key"
            type="button"
            data-h="row"
            :data-on="picked?.key === row.key ? '1' : undefined"
            :class="['row', row.tone, { on: picked?.key === row.key, stopped: row.stopped }]"
            @click="chosen = row.key"
            @contextmenu.prevent="rowMenu($event, row)"
          >
            <span class="sg">
              <Spinner v-if="row.tone === 'live'" :size="10" />
              <svg v-else-if="row.tone === 'bad'" width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.6" stroke-linecap="round"><path d="M18 6 6 18M6 6l12 12" /></svg>
              <svg v-else-if="row.tone === 'ask'" width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M2 12s3.6-7 10-7 10 7 10 7-3.6 7-10 7S2 12 2 12z" /><circle cx="12" cy="12" r="3" /></svg>
              <svg v-else-if="row.stopped" width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.6" stroke-linecap="round"><path d="M6 12h12" /></svg>
              <svg v-else width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.6" stroke-linecap="round" stroke-linejoin="round"><path d="M20 6 9 17l-5-5" /></svg>
            </span>
            <span class="tx">
              <span class="l1"><b>{{ row.name }}</b><span class="ln">{{ row.line }}</span></span>
              <span class="l2"><span lang="en">{{ HOST_NAMES[row.host] }}</span> · {{ row.sub }}</span>
            </span>
            <SectorBar v-if="row.steps" class="rsb" :steps="row.steps" labels />
            <span class="when">{{ row.when }}</span>
          </button>
        </template>
        <template v-if="hiddenRows.length">
          <button type="button" :class="['gl', 'section-label', 'hid-head', { open: hiddenOpen }]" :aria-expanded="hiddenOpen" @click="hiddenOpen = !hiddenOpen">
            <Icon class="fold" name="chevron" :size="10" />{{ t("checkpoint.group.hidden") }} <span class="n">{{ hiddenRows.length }}</span>
          </button>
          <template v-if="hiddenOpen">
            <button
              v-for="row in hiddenRows"
              :key="row.key"
              type="button"
              data-h="row"
              :data-on="picked?.key === row.key ? '1' : undefined"
              :class="['row', 'bad', 'hid', { on: picked?.key === row.key }]"
              @click="chosen = row.key"
              @contextmenu.prevent="rowMenu($event, row)"
            >
              <span class="sg"><svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.6" stroke-linecap="round"><path d="M18 6 6 18M6 6l12 12" /></svg></span>
              <span class="tx">
                <span class="l1"><b>{{ row.name }}</b><span class="ln">{{ row.line }}</span></span>
                <span class="l2"><span lang="en">{{ HOST_NAMES[row.host] }}</span> · {{ row.sub }}</span>
              </span>
              <SectorBar v-if="row.steps" class="rsb" :steps="row.steps" labels />
              <span class="when">{{ row.when }}</span>
            </button>
          </template>
        </template>
      </section>
      <section v-if="!empty && picked" class="side" data-h="sheet" data-bend="right" data-cut="14 4 14 4" data-grid="0 0 0 0">
        <div class="side-head">
          <span class="sh-name">{{ picked.name }}</span>
        </div>
        <CodeBlock :key="picked.path" :path="picked.path" full />
      </section>
    </div>
  </main>
</template>

<style scoped>
.checkpoint {
  position: relative;
  flex-grow: 1;
  min-width: 0;
  min-height: 0;
  display: flex;
  flex-direction: column;
  overflow: clip;
  container-type: inline-size;
}
.checkpoint-bar {
  height: 56px;
  flex-shrink: 0;
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 0 18px 0 22px;
}
.heading {
  display: flex;
  flex-direction: column;
}
.title {
  font-size: 15px;
  font-weight: 600;
  color: var(--text-strong);
}
.subtitle {
  font-size: 12px;
  color: var(--text-subtle);
}
.grow {
  flex: 1;
}
.seg {
  display: inline-flex;
  gap: 2px;
  padding: 2px;
}
.seg button {
  height: 24px;
  padding: 0 10px;
  border: 0;
  background: transparent;
  font-size: 12px;
  color: var(--text-muted);
}
.seg button.on {
  color: var(--text-strong);
}
.body {
  flex: 1;
  min-height: 0;
  display: grid;
  grid-template-columns: minmax(0, 1fr) 560px;
  gap: 14px;
  padding: 20px 14px 14px;
}
.body.solo {
  grid-template-columns: minmax(0, 1fr);
}
.col {
  padding: 14px 10px;
  display: flex;
  flex-direction: column;
  gap: 2px;
  overflow: auto;
}
.side {
  padding: 6px 0;
  overflow: auto;
}
.side-head {
  padding: 14px 20px 4px;
}
.sh-name {
  font-size: 17px;
  font-weight: 600;
  color: var(--text-strong);
}
.gl {
  padding: 14px 12px 6px;
  display: flex;
  gap: 8px;
}
.gl:first-child {
  padding-top: 4px;
}
.gl .n {
  color: var(--text-muted);
  font-family: var(--font-mono);
}
.row {
  display: grid;
  grid-template-columns: 22px minmax(0, 1fr) auto auto;
  align-items: center;
  gap: 10px;
  padding: 9px 12px;
  border: 0;
  background: transparent;
  text-align: left;
  color: var(--text-soft);
}
/* The hidden red runs: a fold at the foot, its rows quiet. */
.hid-head {
  margin-top: 10px;
  border: 0;
  background: transparent;
  align-items: center;
  text-align: left;
  color: var(--text-subtle);
}
/* The older green runs' fold, inside the green group. */
.hid-head.older {
  margin-top: 2px;
  padding-left: 22px;
}
.hid-head .fold {
  transition: transform 0.15s;
}
.hid-head.open .fold {
  transform: rotate(90deg);
}
.row.hid {
  opacity: 0.55;
}
.row.bad.hid .sg,
.row.bad.hid .l2 {
  color: var(--text-subtle);
}
.row .sg {
  display: inline-flex;
  justify-content: center;
  color: var(--run-text);
}
.row.bad .sg {
  color: var(--bad-text);
}
.row.live .sg,
.row.hold .sg,
.row.pr .sg,
.row.stopped .sg {
  color: var(--text-muted);
}
.row.ask .sg,
.row.unread .sg,
.row.unread .l2 {
  color: var(--warn-text);
}
.tx {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
}
.l1 {
  display: flex;
  gap: 10px;
  align-items: baseline;
  min-width: 0;
  white-space: nowrap;
}
.l1 b {
  font-family: var(--font-mono);
  font-weight: 500;
  color: var(--text-strong);
  flex-shrink: 0;
}
.ln {
  overflow: hidden;
  text-overflow: ellipsis;
}
.l2 {
  font-family: var(--font-mono);
  font-size: 12px;
  color: var(--text-subtle);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.row.bad .l2 {
  color: var(--bad-text);
}
.rsb {
  width: 150px;
  margin-right: 14px;
}
.when {
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--text-subtle);
  min-width: 78px;
  text-align: right;
}
/* A narrow page: the list and the picked row's details share it, and the list gives up its jobs'
   bar, which the details show, before its words. */
@container (max-width: 1120px) {
  .body {
    grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
  }
  .body.solo {
    grid-template-columns: minmax(0, 1fr);
  }
  .rsb {
    width: 84px;
    margin-right: 4px;
  }
}
@container (max-width: 940px) {
  .rsb {
    display: none;
  }
  .row {
    grid-template-columns: 22px minmax(0, 1fr) auto;
  }
  .when {
    min-width: 0;
  }
}
@container (max-width: 760px) {
  .body {
    gap: 10px;
    padding: 20px 10px 10px;
  }
  .row {
    gap: 8px;
    padding: 9px 8px;
  }
}
.empty {
  margin: auto;
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 8px;
  text-align: center;
  max-width: 380px;
  color: var(--text-subtle);
  font-size: 12.5px;
  line-height: 1.5;
}
.empty svg {
  color: var(--text-faint);
  margin-bottom: 4px;
}
.empty b {
  font-weight: 500;
  color: var(--text-soft);
  font-size: 13px;
}
</style>
