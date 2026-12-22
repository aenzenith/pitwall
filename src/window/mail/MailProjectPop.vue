<script setup lang="ts">
// A project picked for a mail, in a pane under the button that asked (the kit's menu pane, lifted
// over the page): "Projeye bağla" with how far the bond reaches (this conversation, this address,
// this domain), or "Claude'a yazdır": what the user tells the agent of the reply (`note`, a field
// over the pick) and the project it may read, which it may go without (`free`). The listed
// projects are searched as the quick switcher's are. A press outside or Esc lets it go; ⌘↵ in the
// field confirms.
import { computed, nextTick, onBeforeUnmount, onMounted, ref } from "vue";

import AgentMark from "../../components/AgentMark.vue";
import KitSelect, { type KitOption } from "../../components/KitSelect.vue";
import { lift, liftAttr } from "../../lib/hud/lift";
import { t } from "../../lib/i18n";
import { isMac } from "../../lib/platform";
import { projectAgent } from "../../lib/start";
import { snapshot } from "../../lib/store";
import type { Agent } from "../../lib/types";

export type BindScope = "thread" | "from" | "domain";

const props = defineProps<{
  anchor: HTMLElement | null;
  /** Its heading; for an agent's pop, its words for each agent. */
  title: string | ((agent: Agent) => string);
  /** The confirm button's words; for an agent's button, its words for each agent. */
  confirm: string | ((agent: Agent) => string);
  /** The bond's reach is asked too. */
  scopes?: boolean;
  /** The confirm button gives to the picked project's agent, in its colour and with its mark. */
  agent?: boolean;
  /** Only these projects (a mail two projects' rules fit). */
  paths?: string[] | null;
  initial?: string | null;
  /** A field for the user's words to the agent, over the pick. */
  note?: boolean;
  /** The words of the choice of no project; none: a project must be picked. */
  free?: string;
  /** A line under the pick, for each agent. */
  hint?: (agent: Agent) => string;
}>();
/** `path` is "" for no project (only with `free`); `note` the field's words, trimmed. */
const emit = defineEmits<{ pick: [path: string, scope: BindScope, note: string]; close: [] }>();

const pop = ref<HTMLElement | null>(null);
const place = ref<Record<string, string>>({ left: "0px", top: "0px" });
const scope = ref<BindScope>("thread");
const path = ref<string | null>(props.initial ?? (props.free ? "" : null));
const words = ref("");
const noteField = ref<HTMLTextAreaElement | null>(null);

const options = computed<KitOption[]>(() => [
  ...(props.free ? [{ value: "", label: props.free, quiet: true }] : []),
  ...(snapshot.value?.projects ?? []).filter((project) => !props.paths || props.paths.includes(project.path)).map((project) => ({ value: project.path, label: project.name })),
]);

/** The agent of the project picked, when the button gives to one. */
const tone = computed<Agent | null>(() => (props.agent ? projectAgent(snapshot.value?.projects.find((project) => project.path === path.value) ?? null) : null));
const confirmText = computed(() => (typeof props.confirm === "function" ? props.confirm(tone.value ?? "claude") : props.confirm));
const titleText = computed(() => (typeof props.title === "function" ? props.title(tone.value ?? "claude") : props.title));
const ready = computed(() => path.value !== null && (path.value !== "" || !!props.free));

const SCOPES: Array<{ id: BindScope; label: "mail.bind.thread" | "mail.bind.from" | "mail.bind.domain" }> = [
  { id: "thread", label: "mail.bind.thread" },
  { id: "from", label: "mail.bind.from" },
  { id: "domain", label: "mail.bind.domain" },
];

function done(): void {
  if (ready.value) emit("pick", path.value ?? "", scope.value, words.value.trim());
}

function noteKey(event: KeyboardEvent): void {
  if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) {
    event.preventDefault();
    done();
  }
}

function onDown(event: PointerEvent): void {
  const target = event.target as Node | null;
  if (pop.value && target && !pop.value.contains(target) && !props.anchor?.contains(target)) emit("close");
}

function onKey(event: KeyboardEvent): void {
  if (event.key === "Escape" && !event.defaultPrevented) {
    event.preventDefault();
    emit("close");
    props.anchor?.focus({ preventScroll: true });
  }
}

onMounted(async () => {
  const box = props.anchor?.getBoundingClientRect();
  if (box) {
    const width = props.note ? 400 : 340;
    const tall = props.note ? 300 : 230;
    // Under its button, its right edge on the button's when the button stands at a row's end.
    const left = Math.max(8, Math.min(props.note ? box.right - width : box.left, window.innerWidth - width - 8));
    const below = box.bottom + 6;
    place.value =
      below + tall > window.innerHeight ? { left: `${left}px`, bottom: `${Math.round(window.innerHeight - box.top + 6)}px` } : { left: `${left}px`, top: `${Math.round(below)}px` };
  }
  await nextTick();
  lift(pop.value);
  // As wide as its reach's words need (a language's longer ones), still within the window.
  const wide = pop.value?.offsetWidth ?? 0;
  const left = parseFloat(place.value.left ?? "0");
  if (wide && left + wide > window.innerWidth - 8) place.value = { ...place.value, left: `${Math.max(8, window.innerWidth - wide - 8)}px` };
  noteField.value?.focus({ preventScroll: true });
  document.addEventListener("pointerdown", onDown, true);
  window.addEventListener("keydown", onKey);
});

onBeforeUnmount(() => {
  document.removeEventListener("pointerdown", onDown, true);
  window.removeEventListener("keydown", onKey);
});
</script>

<template>
  <div ref="pop" :class="['mpop', { wide: note }]" :popover="liftAttr" data-hroot="menu" data-h="pane" data-cut="6 6 6 6" :style="place" role="dialog" :aria-label="titleText">
    <div class="mpt">
      <AgentMark v-if="tone && note" :agent="tone" :size="12" /><span>{{ titleText }}</span>
    </div>
    <textarea
      v-if="note"
      ref="noteField"
      v-model="words"
      class="mnote"
      data-h="field"
      rows="3"
      maxlength="2000"
      spellcheck="true"
      :aria-label="t('mail.agent.note')"
      :placeholder="t('mail.agent.notePlaceholder')"
      @keydown="noteKey"
    ></textarea>
    <div v-if="scopes" data-h="seg" class="seg" role="radiogroup" :aria-label="t('mail.bind.reach')">
      <button v-for="each in SCOPES" :key="each.id" type="button" role="radio" :aria-checked="scope === each.id" :class="{ on: scope === each.id }" @click="scope = each.id">
        {{ t(each.label) }}
      </button>
    </div>
    <KitSelect
      :options="options"
      :value="path"
      :label="t('mail.bind.project')"
      :placeholder="t('mail.bind.pick')"
      :search="t('mail.bind.search')"
      :empty="t('mail.bind.none')"
      @pick="path = $event"
    />
    <p v-if="hint && tone" class="mph">{{ hint(tone) }}</p>
    <div class="mpa">
      <button type="button" class="ab" data-h="btn" data-cut="4" @click="emit('close')">{{ t("common.cancel") }}</button>
      <span class="grow"></span>
      <kbd v-if="note" class="mpk">{{ isMac ? "⌘↵" : "Ctrl+↵" }}</kbd>
      <button type="button" :class="['ab', { agent: tone }]" data-h="btn" data-primary :data-tone="tone ?? undefined" data-cut="4" :disabled="!ready" @click="done">
        <AgentMark v-if="tone" :agent="tone" :size="12" /><span>{{ confirmText }}</span>
      </button>
    </div>
  </div>
</template>

<style scoped src="./reset.css"></style>
<style scoped>
.mpop {
  position: fixed;
  margin: 0;
  inset: auto;
  border: 0;
  background: transparent;
  color: inherit;
  overflow: visible;
  width: max-content;
  min-width: 340px;
  max-width: calc(100vw - 16px);
  padding: 14px 14px 12px;
  display: flex;
  flex-direction: column;
  gap: 10px;
}
.mpop.wide {
  width: 400px;
}
.mpt {
  display: flex;
  align-items: center;
  gap: 7px;
  font-size: 13.5px;
  font-weight: 600;
  color: var(--text-strong);
}
/* Its outline is the kit's, lit when it has the keyboard: the system's ring stays off. */
.mnote {
  outline: none;
  -webkit-user-select: text;
  user-select: text;
  width: 100%;
  min-height: 70px;
  max-height: 180px;
  padding: 8px 10px;
  resize: vertical;
  font: inherit;
  font-size: 12.5px;
  line-height: 1.45;
  color: var(--text-strong);
}
.mph {
  margin: -4px 0 0;
  font-size: 11.5px;
  line-height: 1.4;
  color: var(--text-muted);
}
.mpk {
  font-family: var(--mono);
  font-size: 11px;
  color: var(--text-muted);
  margin-right: 4px;
}
.seg {
  display: inline-flex;
  padding: 2px;
}
.seg button {
  flex: 1;
  height: 24px;
  padding: 0 8px;
  border: 0;
  background: transparent;
  font-size: 12px;
  color: var(--text-muted);
  white-space: nowrap;
}
.seg button.on {
  color: var(--text-strong);
}
.mpa {
  display: flex;
  align-items: center;
  gap: 6px;
  margin-top: 2px;
}
.grow {
  flex: 1;
}
.ab {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 28px;
  padding: 0 11px 0 10px;
  font-size: 12.5px;
  white-space: nowrap;
  color: var(--text-soft);
}
.ab[data-primary] {
  color: var(--text-strong);
}
.ab.agent {
  color: var(--claude-soft);
}
.ab.agent[data-tone="codex"] {
  color: var(--codex-text);
}
.ab.agent[data-tone="antigravity"] {
  color: var(--antigravity-text);
}
</style>
