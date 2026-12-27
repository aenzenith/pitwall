<script setup lang="ts">
// Something of a project's put into a message: a board card's title, a commit or its open pull
// request with its page. What is listed is what Pitwall has already, read as this opens; only the
// one picked goes into the box, and it goes to nobody until the user sends the message.
import { computed, onMounted, ref, watch } from "vue";

import Icon from "../../components/Icon.vue";
import KitSelect from "../../components/KitSelect.vue";
import Spinner from "../../components/Spinner.vue";
import { codeOf } from "../../lib/checkpoint";
import type { History } from "../../lib/explorer";
import { projectOf } from "../../lib/gchat/acts";
import { t } from "../../lib/i18n";
import { shortWhen } from "../../lib/mail";
import { composing } from "../../lib/platform";
import { api, now, snapshot } from "../../lib/store";
import type { Card } from "../../lib/types";

const props = defineProps<{ space: string; what: "card" | "commit" }>();
const emit = defineEmits<{ pick: [markdown: string] }>();

const path = ref<string | null>(projectOf(props.space)?.path ?? snapshot.value?.projects[0]?.path ?? null);
const projects = computed(() => (snapshot.value?.projects ?? []).map((project) => ({ value: project.path, label: project.name })));
const query = ref("");
const cards = ref<Card[] | null>(null);
const log = ref<History | null | undefined>(undefined);
const field = ref<HTMLInputElement | null>(null);

async function read(): Promise<void> {
  const mine = path.value;
  if (!mine) return;
  if (props.what === "card") cards.value ??= await api.boardState().catch(() => []);
  else {
    log.value = undefined;
    const came = await api.explorerLog(mine, 0, 60).catch(() => null);
    if (path.value === mine) log.value = came;
  }
}
onMounted(() => field.value?.focus());
watch(path, () => void read(), { immediate: true });

/** Words that Markdown would read as marks stand as they are. */
const plain = (text: string): string => text.replace(/([\\`*_[\]<>~])/g, "\\$1");
type Row = { key: string; icon: "board" | "commit" | "pull-request"; label: string; note: string; markdown: string };
const rows = computed<Row[]>(() => {
  const word = query.value.trim().toLocaleLowerCase();
  const out: Row[] = [];
  if (props.what === "card") {
    for (const card of cards.value ?? []) if (card.path === path.value) out.push({ key: card.id, icon: "board", label: card.title, note: t(card.column === "claude" ? "board.column.agents" : `board.column.${card.column}`), markdown: `**${plain(card.title)}**` });
  } else if (log.value) {
    const { remote, commits } = log.value;
    const code = codeOf(path.value);
    if (code?.pr && remote) {
      const base = remote.commitUrl.replace(/\/(-\/)?commits?\/\{id\}.*$/, "");
      const url = `${base}/${code.host === "github" ? "pull" : "pull-requests"}/${code.pr.id}`;
      out.push({ key: "pr", icon: "pull-request", label: code.pr.title, note: `#${code.pr.id}`, markdown: `[#${code.pr.id} ${plain(code.pr.title)}](${url})` });
    }
    for (const commit of commits) {
      const short = commit.id.slice(0, 7);
      out.push({ key: commit.id, icon: "commit", label: commit.subject, note: `${short} · ${shortWhen(commit.time * 1000, now.value)}`, markdown: remote ? `[${short}](${remote.commitUrl.replace("{id}", commit.id)}) ${plain(commit.subject)}` : `\`${short}\` ${plain(commit.subject)}` });
    }
  }
  return out.filter((row) => !word || `${row.label} ${row.note}`.toLocaleLowerCase().includes(word)).slice(0, 60);
});
function takeFirst(event: KeyboardEvent): void {
  if (composing(event)) return;
  event.preventDefault();
  if (rows.value[0]) emit("pick", rows.value[0].markdown);
}
const busy = computed(() => (props.what === "card" ? cards.value === null : log.value === undefined));
</script>

<template>
  <div class="gi">
    <div class="top">
      <label class="es" data-h="field"><Icon name="search" :size="13" /><input ref="field" v-model="query" data-first type="text" spellcheck="false" :placeholder="t(what === 'card' ? 'gchat.insert.findCard' : 'gchat.insert.findCommit')" :aria-label="t(what === 'card' ? 'gchat.insert.findCard' : 'gchat.insert.findCommit')" @keydown.enter="takeFirst" /></label>
      <KitSelect :options="projects" :value="path" :label="t('gchat.insert.project')" align="end" class="pr" @pick="path = $event" />
    </div>
    <div data-h="list" class="ls">
      <button v-for="row in rows" :key="row.key" type="button" class="r" data-h="row" @click="emit('pick', row.markdown)"><Icon :name="row.icon" :size="14" /><span>{{ row.label }}</span><small>{{ row.note }}</small></button>
      <p v-if="busy" class="none"><Spinner :size="12" /></p>
      <p v-else-if="!rows.length" class="none">{{ t(what === "card" ? "gchat.insert.noCard" : "gchat.insert.noCommit") }}</p>
    </div>
  </div>
</template>

<style scoped src="../mail/reset.css"></style>
<style scoped>
.gi {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 6px;
}
.top {
  display: flex;
  gap: 8px;
}
.es {
  flex: 1;
  min-width: 0;
  display: flex;
  align-items: center;
  gap: 8px;
  height: 28px;
  padding: 0 10px;
  color: var(--text-faint);
}
.es input {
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
.pr {
  width: 150px;
}
.ls {
  height: 252px;
  overflow: auto;
  display: flex;
  flex-direction: column;
  gap: 1px;
}
.r {
  flex-shrink: 0;
  display: flex;
  align-items: center;
  gap: 10px;
  height: 32px;
  padding: 0 12px;
  text-align: left;
  font: inherit;
  font-size: 12.5px;
  color: var(--text-muted);
}
.r span {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: var(--text);
}
.r small {
  flex-shrink: 0;
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--text-faint);
}
.none {
  margin: 0;
  padding: 12px;
  font-size: 12.5px;
  color: var(--text-subtle);
}
</style>
