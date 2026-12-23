<script setup lang="ts">
// "Commitle" (K6): beside a finished session's Reply and at the left of a chat's status line, while
// its project has changes Git holds no commit of. Pressed, the session's agent is told so in one
// sentence; Pitwall runs no Git of its own. Its arrow offers the longer sentences (and push, open a
// pull request), which go into the box and wait there for the user's Return. With the branch's pull
// request open and nothing left to commit or push, it closes the tab instead (`closes`: only where
// there is a tab to close).
import { computed, ref } from "vue";

import { codeOf } from "../lib/checkpoint";
import { t } from "../lib/i18n";
import { lanes } from "../lib/overview";
import { keys } from "../lib/platform";
import { api, snapshot } from "../lib/store";
import ContextMenu, { type ContextEntry } from "./ContextMenu.vue";
import Icon from "./Icon.vue";
import Spinner from "./Spinner.vue";

const props = defineProps<{
  path: string | null;
  /** Its session, left out of those told to be at work beside it. */
  session: string | null;
  /** Its tab may be closed from here. */
  closes?: boolean;
  /** Its message is on its way. */
  busy?: boolean;
  /** The menu opens over the button (a foot's). */
  above?: boolean;
  /** With no frame, as the buttons across from it on a chat's status line. */
  quiet?: boolean;
}>();
const emit = defineEmits<{ say: [text: string]; draft: [text: string]; close: [] }>();

const git = computed(() => snapshot.value?.projects.find((project) => project.path === props.path)?.git ?? null);
const pr = computed(() => {
  const code = codeOf(props.path);
  return code && code.branch === git.value?.branch ? code.pr : null;
});
const mode = computed<"commit" | "close" | null>(() => {
  if (!git.value) return null;
  if (git.value.changes > 0) return "commit";
  return props.closes && pr.value && git.value.ahead === 0 ? "close" : null;
});
defineExpose({ mode });

/** The project's other sessions at work: what is committed may be theirs too. */
const others = computed(() => (lanes.value.find((lane) => lane.path === props.path)?.agents ?? []).filter((agent) => agent.state === "working" && agent.session !== props.session).length);

const menu = ref<InstanceType<typeof ContextMenu> | null>(null);
const box = ref<HTMLElement | null>(null);

function main(): void {
  if (props.busy) return;
  if (mode.value === "close") emit("close");
  else emit("say", t("commit.say"));
}

function more(): void {
  const at = box.value?.getBoundingClientRect();
  if (!at || !mode.value) return;
  const path = props.path ?? "";
  const list: ContextEntry[] =
    mode.value === "close"
      ? [
          { kind: "item", key: "close", label: t("commit.closeTab"), icon: "close", run: () => emit("close") },
          { kind: "item", key: "open", label: t("commit.openPr"), icon: "arrow-up-right", run: () => void api.hostsOpen(path, "pr") },
          { kind: "item", key: "copy", label: t("commit.copyPr"), icon: "copy", run: () => void api.hostsCopyPr(path) },
        ]
      : [
          { kind: "item", key: "commit", label: t("commit.commit"), keys: keys("Enter"), run: () => emit("say", t("commit.say")) },
          { kind: "item", key: "push", label: t("commit.push"), run: () => emit("draft", t("commit.sayPush")) },
          ...(pr.value ? [] : [{ kind: "item" as const, key: "pr", label: t("commit.pr"), run: () => emit("draft", t("commit.sayPr")) }]),
        ];
  if (mode.value === "commit" && others.value) list.push({ kind: "sep", key: "line" }, { kind: "note", key: "others", label: t("commit.others", { count: others.value }) });
  menu.value?.show({ clientX: at.left, clientY: props.above ? at.top - 6 : at.bottom + 6 }, list, props.above);
}
</script>

<template>
  <span v-if="mode" ref="box" :class="['commit', { quiet }]" :data-h="quiet ? undefined : 'btn'" :data-tone="mode === 'commit' && !quiet ? 'run' : undefined">
    <button type="button" :data-h="quiet ? 'btn' : undefined" :data-quiet="quiet ? '' : undefined" :class="['main', mode]" :disabled="busy" :aria-busy="busy" @click="main"><Spinner v-if="busy" :size="11" /><Icon v-else-if="quiet" class="lead" name="commit" :size="13" />{{ t(mode === "commit" ? "commit.commit" : "commit.closeTab") }}</button>
    <i v-if="!quiet" class="line" aria-hidden="true"></i>
    <button type="button" :data-h="quiet ? 'btn' : undefined" :data-quiet="quiet ? '' : undefined" :class="['arrow', mode]" :disabled="busy" :aria-label="t('commit.more')" :title="t('commit.more')" aria-haspopup="menu" @click="more"><Icon name="chevron-down" :size="10" /></button>
  </span>
  <ContextMenu ref="menu" />
</template>

<style scoped>
.commit {
  height: 24px;
  flex-shrink: 0;
  display: inline-flex;
  align-items: stretch;
  gap: 0;
  padding: 0;
  border: 1px solid var(--line-strong);
  border-radius: 6px;
  color: var(--text-soft);
}

.main,
.arrow {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding: 0 9px;
  border: 0;
  background: transparent;
  color: inherit;
  font: inherit;
  font-size: 12px;
  white-space: nowrap;
  cursor: pointer;
}

.arrow {
  padding: 0 7px;
}

.commit .commit,
.main.commit,
.arrow.commit {
  color: var(--run-text);
}

.main:hover:not(:disabled),
.arrow:hover:not(:disabled) {
  filter: brightness(1.2);
}

.main:disabled,
.arrow:disabled {
  opacity: 0.6;
  cursor: default;
}

.line {
  width: 1px;
  margin: 6px 0;
  background: currentColor;
  opacity: 0.22;
}

/* The HUD kit draws the one frame round both (lib/hud). */
:root.h-gl .commit {
  border-color: transparent;
  border-radius: 0;
}

/* On a chat's status line: words and an icon alone, as the line's other buttons (ChatView's
   `.ghost`), its frame, lit under the pointer, beginning where the composer does. */
.commit.quiet {
  height: 26px;
  border: 0;
}

.quiet .main,
.quiet .arrow {
  width: auto;
  height: 26px;
  border-radius: var(--radius-control);
  color: var(--text-muted);
  transition: color 0.18s ease;
}

.quiet .main {
  gap: 6px;
  padding: 0 7px;
}

.quiet .arrow {
  padding: 0 5px;
}

.quiet .lead {
  color: var(--text-faint);
  transition: color 0.18s ease;
}

.quiet .main:hover:not(:disabled),
.quiet .arrow:hover:not(:disabled) {
  color: var(--text-strong);
  filter: none;
}

.quiet .main:hover:not(:disabled) .lead {
  color: var(--text-soft);
}

.quiet :is(.main, .arrow):focus-visible {
  outline: 2px solid var(--focus-ring);
  outline-offset: -2px;
}

:root.h-gl .quiet :is(.main, .arrow) {
  border-radius: 0;
}
</style>
