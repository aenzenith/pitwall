<script setup lang="ts">
import { computed, ref } from "vue";

import Icon from "../../components/Icon.vue";
import KitSelect, { type KitOption } from "../../components/KitSelect.vue";
import type { CaptureMeans } from "../../lib/beforeAfter";
import { t, type Key } from "../../lib/i18n";
import { isMac, isWindows } from "../../lib/platform";
import { OPEN_LABELS, OPEN_TARGETS, type OpenFrom } from "../../lib/open";
import { projectSettings, updateProjectSettings } from "../../lib/projectSettings";
import { agentName, agentOf, agentsFor, multiAgent } from "../../lib/agents";
import { partOf } from "../../lib/agentParts";
import { modeLabel, modelLabel, modelsOf, modesOf, projectChoiceOf } from "../../lib/start";
import { api, snapshot } from "../../lib/store";
import { codes } from "../../lib/tower";
import type { Agent, Project } from "../../lib/types";
import { isAgent } from "../../lib/types";
import GoogleChatBonds from "../settings/GoogleChatBonds.vue";
import CapturePages from "./CapturePages.vue";
import { gchatOn, gchatSettings } from "../../lib/gchat/store";

const props = defineProps<{ project: Project }>();
/** `edit`: the command dialog (`null` for a new command); `close`: saved, back to the details. */
const emit = defineEmits<{ edit: [id: string | null]; remove: [id: string]; close: [] }>();

/** The project's own settings, with a change not in the snapshot yet on top (lib/projectSettings). */
const settings = computed(() => projectSettings(props.project));

/** What "Önce / Sonra" can do here; its part shows once that is known. */
const means = ref<CaptureMeans | null>(null);
const picking = ref(false);
api.captureMeans(props.project.path).then(
  (now) => (means.value = now),
  () => undefined,
);

// Dev server fields, as the settings were when the pane opened.
const folder = ref(settings.value.folder ?? "");
const script = ref(settings.value.script ?? "");
/** What the server runs: the package manager's script, or a command line of the project's own. */
const runs = ref<"script" | "command">(settings.value.serverCommand ? "command" : "script");
const command = ref(settings.value.serverCommand ?? "");
const port = ref(settings.value.port ? String(settings.value.port) : "");
const url = ref(settings.value.url ?? "");

/** The line the script runs as, under its field: the project's package manager and the script
 * typed, else the one every project runs. */
const scriptLine = computed(() => `${props.project.manager ?? "npm"} run ${script.value.trim() || (snapshot.value?.settings.script ?? "dev")}`);

/** The port's field says what an empty one means for what runs: a command line keeps its own
 * port, unless it has `{port}` for Pitwall to fill. */
const portPlaceholder = computed(() => {
  if (runs.value === "script" || !command.value.trim()) return t("detail.portPlaceholder");
  return command.value.includes("{port}") ? t("detail.portPlaceholderSlot") : t("detail.portPlaceholderCommand");
});

/** Why the folder typed or picked can't be the one it runs in. */
const folderError = ref<string | null>(null);
/** The port typed is no port: nothing is saved until it is one, or empty. */
const portBad = ref(false);
/** The folder is being looked at, or picked. */
const folderBusy = ref(false);

/** The folder picked in a dialog that opens in the project's; saved with the other fields. */
async function pickFolder(): Promise<void> {
  if (folderBusy.value) return;
  folderBusy.value = true;
  try {
    const picked = await api.pickWorkFolder(props.project.path);
    if (picked !== null) {
      folder.value = picked;
      folderError.value = null;
    }
  } catch (reason) {
    folderError.value = String(reason);
  } finally {
    folderBusy.value = false;
  }
}

/** Only the dev server fields: commands are saved on their own, as they change. A folder typed
 * anew is looked at first, and kept as written from the project's folder. */
async function saveSettings(): Promise<void> {
  if (folderBusy.value) return;
  const typedPort = port.value.trim();
  const parsed = Number(typedPort);
  portBad.value = typedPort !== "" && !(Number.isInteger(parsed) && parsed > 0 && parsed < 65536);
  if (portBad.value) return;
  let kept = settings.value.folder;
  if (folder.value.trim() !== (kept ?? "")) {
    folderBusy.value = true;
    try {
      kept = (await api.workFolder(props.project.path, folder.value)) || undefined;
    } catch (reason) {
      folderError.value = String(reason);
      return;
    } finally {
      folderBusy.value = false;
    }
  }
  const server = {
    folder: kept,
    script: script.value.trim() || undefined,
    // A command left empty runs the script.
    serverCommand: runs.value === "command" ? command.value.trim() || undefined : undefined,
    port: typedPort ? parsed : undefined,
    url: url.value.trim() || undefined,
  };
  void updateProjectSettings(props.project.path, (s) => ({ ...s, ...server }));
  emit("close");
}

/** With more than one agent on, the project's own: which starts here unless another is picked (a
 * board card given, the terminal panel's `+` at a click), and that one's model and mode. Claude,
 * every project's before there were agents, is kept as no word at all, and is the one shown while
 * no other is on. */
const agent = computed<Agent>(() => agentOf(projectSettings(props.project).agent));
const shown = computed<Agent>(() => (multiAgent.value ? agent.value : "claude"));
/** The word of a newer Pitwall's agent the settings name, which this version doesn't know: no
 * agent is shown picked, nothing starts by the project's agent (the core refuses it) and the word
 * stays in the settings until one is picked. */
const foreign = computed<string | null>(() => {
  const word = projectSettings(props.project).agent;
  return word && !isAgent(word) ? word : null;
});

/** How a session of the agent shown starts in this project unless something else is picked for
 * it: a board card given, "New Claude". Kept as it is picked, as the commands are. */
const start = computed(() => projectChoiceOf(props.project, shown.value));

const agentPicks = computed<KitOption[]>(() => agentsFor("cards").map((known) => ({ value: known, label: agentName(known) })));
const modelPicks = computed<KitOption[]>(() => [
  { value: "", label: modelLabel(shown.value, null) },
  ...modelsOf(shown.value).map((model) => ({ value: model, label: modelLabel(shown.value, model) })),
]);
const modePicks = computed<KitOption[]>(() => modesOf(shown.value).map((mode) => ({ value: mode, label: modeLabel(shown.value, mode) })));

function setAgent(value: string): void {
  const picked = agentsFor("cards").find((known) => known === value);
  if (!picked) return;
  void updateProjectSettings(props.project.path, (s) => ({ ...s, agent: partOf(picked).bare ? undefined : picked }));
}

/** The agent's own choice is left out of the settings: no model, the normal mode. */
function setModel(value: string): void {
  const which = shown.value;
  const model = modelsOf(which).find((known) => known === value);
  void updateProjectSettings(props.project.path, (s) => partOf(which).withProjectStart(s, { ...partOf(which).projectStart(s), model }));
}

function setMode(value: string): void {
  const which = shown.value;
  const mode = modesOf(which).find((known) => known === value && known !== "normal");
  void updateProjectSettings(props.project.path, (s) => partOf(which).withProjectStart(s, { ...partOf(which).projectStart(s), mode }));
}

function setSecondEye(on: boolean): void {
  void updateProjectSettings(props.project.path, (s) => ({ ...s, secondEye: on || undefined }));
}

/** The three letters the mini tower writes for the project when none is set: told from its name,
 * beside the others' (lib/tower). */
const nameCode = computed(() => {
  const projects = (snapshot.value?.projects ?? []).map((project) => (project.path === props.project.path ? { ...project, settings: { ...project.settings, code: undefined } } : project));
  return codes(projects).get(props.project.path) ?? "";
});

/** The code as typed: letters and digits in capitals, three at most, as the core keeps it. */
const code = ref(settings.value.code ?? "");
/** The project that has the typed code set already. */
const codeTakenBy = ref<string | null>(null);

/** Not while an input method composes (kana, pinyin): what it holds is put right once it ends. */
function typeCode(event: Event): void {
  if ((event as InputEvent).isComposing) return;
  const input = event.target as HTMLInputElement;
  code.value = [...input.value.toLocaleUpperCase("en").replace(/[^\p{L}\p{N}]/gu, "")].slice(0, 3).join("");
  input.value = code.value;
  codeTakenBy.value = null;
}

/** Kept as it is left, as the picks above are; an empty field goes back to the name's letters. */
function saveCode(): void {
  const value = code.value || undefined;
  if (value === settings.value.code) return;
  const other = value ? snapshot.value?.projects.find((project) => project.path !== props.project.path && project.settings.code === value) : undefined;
  if (other) {
    codeTakenBy.value = other.name;
    return;
  }
  void updateProjectSettings(props.project.path, (s) => ({ ...s, code: value }));
}

/** Where the project opens from each place: Pitwall's choice ("Default", left out of its
 * settings) or one of its own (lib/open). */
const OPEN_FROM: Array<{ from: OpenFrom; label: Key }> = [
  { from: "list", label: "open.from.list" },
  { from: "pages", label: "open.from.pages" },
  { from: "outside", label: isMac ? "open.from.outside" : "open.from.outside.tray" },
];

/** Its own choice for `from`, "" for Pitwall's. */
function ownOpen(from: OpenFrom): string {
  const value = settings.value.open?.[from];
  return OPEN_TARGETS[from].find((target) => target === value) ?? "";
}

const openPicks = (from: OpenFrom): KitOption[] => [{ value: "", label: t("open.default") }, ...OPEN_TARGETS[from].map((target) => ({ value: target, label: t(OPEN_LABELS[target]) }))];

/** Kept as it is picked, as the Claude picks are; with no place of its own left, `open` goes. */
function setOpen(from: OpenFrom, value: string): void {
  const target = OPEN_TARGETS[from].find((known) => known === value);
  void updateProjectSettings(props.project.path, (s) => {
    const open = { ...s.open, [from]: target };
    return { ...s, open: Object.values(open).some(Boolean) ? open : undefined };
  });
}
</script>

<template>
  <div class="settings-pane" data-hclip>
    <!-- Project settings, grouped: each per-project setting has its own fieldset. -->
    <form class="group" :aria-label="t('detail.serverSettings')" @submit.prevent="saveSettings">
      <div class="section-label">{{ t("common.devServer") }}</div>
      <div class="field">
        <label for="project-folder">{{ t("detail.folder") }}</label>
        <div class="folder">
          <input
            id="project-folder"
            v-model="folder"
            class="mono"
            data-h="field"
            :placeholder="t('detail.folderPlaceholder')"
            spellcheck="false"
            autocomplete="off"
            :aria-invalid="folderError !== null"
            @input="folderError = null"
          />
          <button type="button" class="k-btn pick-folder" data-h="btn" :disabled="folderBusy" @click="pickFolder">{{ t("settings.choose") }}</button>
        </div>
        <p v-if="folderError" class="error" role="alert">{{ folderError }}</p>
        <p class="hint">{{ t("detail.folderHint") }}</p>
      </div>
      <div class="pick run-row">
        <span id="project-runs" class="pick-name">{{ t("detail.run") }}</span>
        <div data-h="seg" class="seg" role="radiogroup" aria-labelledby="project-runs">
          <button type="button" role="radio" :class="{ on: runs === 'script' }" :aria-checked="runs === 'script'" @click="runs = 'script'">{{ t("common.script") }}</button>
          <button type="button" role="radio" :class="{ on: runs === 'command' }" :aria-checked="runs === 'command'" @click="runs = 'command'">{{ t("detail.runCommand") }}</button>
        </div>
      </div>
      <label v-if="runs === 'script'" class="field">
        {{ t("common.script") }} <input v-model="script" class="mono" data-h="field" :placeholder="project.script" spellcheck="false" />
        <span class="script-line">{{ scriptLine }}</span>
      </label>
      <div v-else class="field">
        <label for="project-command">{{ t("detail.runCommand") }}</label>
        <input id="project-command" v-model="command" class="mono" data-h="field" :placeholder="t('detail.commandPlaceholder')" spellcheck="false" autocomplete="off" />
        <p class="hint">{{ t("detail.commandHint") }} {{ t("detail.commandVsCode") }}</p>
      </div>
      <label class="field">
        {{ t("detail.port") }} <input v-model="port" class="mono" data-h="field" inputmode="numeric" :placeholder="portPlaceholder" :aria-invalid="portBad" @input="portBad = false" />
        <span v-if="portBad" class="error" role="alert">{{ t("detail.portInvalid") }}</span>
      </label>
      <label class="field">{{ t("detail.address") }} <input v-model="url" class="mono" data-h="field" :placeholder="t('detail.addressPlaceholder')" spellcheck="false" /></label>
      <p class="hint">{{ t("detail.settingsHint") }}</p>
      <div class="form-actions">
        <button type="submit" class="k-btn save" data-h="btn" data-primary :disabled="folderBusy">{{ t("common.save") }}</button>
      </div>
    </form>

    <!-- More than one agent on: the agent this project starts, then its model and mode. -->
    <section class="group" :aria-label="t(multiAgent ? 'settings.agents.agent' : 'settings.claude')">
      <div class="section-label">{{ t(multiAgent ? "settings.agents.agent" : "settings.claude") }}</div>
      <div class="picks">
        <div v-if="multiAgent || foreign" class="pick">
          <span class="pick-name">{{ t("settings.agents.agent") }}</span>
          <KitSelect class="pick-list" align="end" :label="t('settings.agents.agent')" :value="foreign ? null : agent" :placeholder="foreign ?? ''" :options="agentPicks" @pick="setAgent" />
        </div>
        <div class="pick">
          <span class="pick-name">{{ t("start.model") }}</span>
          <KitSelect class="pick-list" align="end" :label="t('start.model')" :value="start.model ?? ''" :options="modelPicks" @pick="setModel" />
        </div>
        <div class="pick">
          <span class="pick-name">{{ t("start.mode") }}</span>
          <KitSelect class="pick-list" align="end" :label="t('start.mode')" :value="start.mode" :options="modePicks" @pick="setMode" />
        </div>
      </div>
      <p v-if="foreign" class="hint">{{ t("detail.agentForeign", { agent: foreign }) }}</p>
    </section>

    <!-- Another agent reads what a card changed ("İkinci göz"). -->
    <section v-if="agentsFor('background').length" class="group" :aria-label="t('secondEye.title')">
      <div class="section-label">{{ t("secondEye.title") }}</div>
      <label class="eye-auto">
        <span>{{ t("secondEye.auto") }}</span>
        <input type="checkbox" role="switch" data-h="switch" :checked="projectSettings(project).secondEye === true" @change="setSecondEye(($event.target as HTMLInputElement).checked)" />
      </label>
      <p class="hint">{{ t("secondEye.autoHint") }}</p>
    </section>

    <!-- The Google Chat chats bound to it, and what its agents may do there. -->
    <section v-if="gchatOn && gchatSettings.account" class="group" :aria-label="t('gchat.nav')" @change.stop>
      <div class="section-label">{{ t("gchat.nav") }}</div>
      <p class="hint">{{ t("gchat.settings.projectHint") }}</p>
      <GoogleChatBonds :path="project.path" />
    </section>

    <section class="group" :aria-label="t('detail.codeHeading')">
      <div class="section-label">{{ t("detail.codeHeading") }}</div>
      <div class="picks">
        <label class="pick">
          <span class="pick-name">{{ t("detail.code") }}</span>
          <input
            class="code"
            data-h="field"
            :value="code"
            :placeholder="nameCode"
            maxlength="3"
            spellcheck="false"
            autocomplete="off"
            :aria-invalid="codeTakenBy !== null"
            @input="typeCode"
            @compositionend="typeCode"
            @change="saveCode"
          />
        </label>
      </div>
      <p v-if="codeTakenBy" class="error" role="alert">{{ t("detail.codeTaken", { name: codeTakenBy }) }}</p>
    </section>

    <section class="group" :aria-label="t('open.title')">
      <div class="section-label">{{ t("open.title") }}</div>
      <div class="picks">
        <div v-for="place in OPEN_FROM" :key="place.from" class="pick">
          <span class="pick-name">{{ t(place.label) }}</span>
          <KitSelect class="pick-list" align="end" :label="t(place.label)" :value="ownOpen(place.from)" :options="openPicks(place.from)" @pick="setOpen(place.from, $event)" />
        </div>
      </div>
    </section>

    <!-- The pages a card changes, taken before and after its work (CapturePages). -->
    <section v-if="means?.supported" class="group" :aria-label="t('beforeAfter.title')">
      <div class="section-label">{{ t("beforeAfter.title") }}</div>
      <div class="pick">
        <span class="pick-name">{{ t(settings.capture?.on ? "beforeAfter.on" : "beforeAfter.off") }}</span>
        <button type="button" class="k-btn" data-h="btn" @click="picking = true">{{ t("beforeAfter.pick") }}</button>
      </div>
      <p class="hint">{{ t("beforeAfter.about") }}</p>
      <CapturePages v-if="picking" :project="project" :means="means" @signed-in="means = { ...means, signedIn: $event }" @close="picking = false" />
    </section>

    <section class="group" :aria-label="t('common.commands')">
      <div class="section-label">{{ t("common.commands") }}</div>

      <div v-for="c in settings.commands ?? []" :key="c.id" class="cmd-item" data-h="row" data-tick="0">
        <div class="cmd-text">
          <span class="cmd-name">{{ c.name }}</span>
          <span class="cmd-line">{{ c.command }}</span>
        </div>
        <span v-if="c.keepRunning" class="tag run">{{ t("detail.tagKeepsRunning") }}</span>
        <span v-if="c.confirm" class="tag ask">{{ t("detail.tagAsksFirst") }}</span>
        <span v-if="c.withServer" class="tag">{{ t("detail.tagWithServer") }}</span>
        <button type="button" class="k-icon" data-h="btn" data-quiet :aria-label="t('common.editName', { name: c.name })" :title="t('common.edit')" @click="emit('edit', c.id)">
          <Icon name="pencil" :size="13" />
        </button>
        <button type="button" class="k-icon" data-h="btn" data-quiet :aria-label="t('common.deleteName', { name: c.name })" :title="t('common.delete')" @click="emit('remove', c.id)">
          <Icon name="close" :size="12" />
        </button>
      </div>

      <button type="button" class="k-btn k-add add" data-h="btn" data-ghostbtn data-cut="3" @click="emit('edit', null)">{{ t("detail.addCommand") }}</button>

      <p class="hint">{{ t(isWindows ? "detail.commandsHint.windows" : "detail.commandsHint") }}</p>
    </section>
  </div>
</template>

<style scoped src="./detail.css">
.eye-auto {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
}
</style>
<style scoped>
.settings-pane {
  flex: 1 1 auto;
  min-height: 0;
  overflow-y: auto;
  padding: 16px 20px 20px;
  display: flex;
  flex-direction: column;
  gap: 18px;
}

.group {
  /* The line between two parts runs the pane's whole width, past its padding: the one line the
     pane draws, so it reads as where a part ends. */
  margin: 0 -20px;
  padding: 0 20px 18px;
  border: 0;
  border-bottom: 1px solid var(--line);
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.group:last-child {
  border-bottom: 0;
}

/* While the kit draws, the parts are told apart by their labels' fading rules, as the details'
   sections are (detail.css). */
:root.h-gl .group {
  border-bottom-color: transparent;
}

.field {
  display: flex;
  flex-direction: column;
  gap: 4px;
  font-size: 12px;
  color: var(--text-muted);
}

/* The kit's fields (`data-h="field"` on the control itself): the kit draws the plate and lights it
   while it has the keyboard; the CSS glass is hud.css's. No ground or border of their own. */
.field input,
.pick input.code {
  height: 28px;
  padding: 0 10px;
  border: 0;
  color: var(--ink);
  font: inherit;
  font-size: 12.5px;
  outline: none;
}

:root.h-gl .field input,
:root.h-gl .pick input.code {
  background-color: transparent;
}

.field input.mono {
  font-family: var(--font-mono);
  font-size: 12px;
}

/* The folder's field, with the button that picks it at its end. */
.folder {
  display: flex;
  gap: 8px;
}

.folder input {
  flex: 1 1 auto;
  min-width: 0;
}

.pick-folder {
  height: 28px;
}

/* What the server runs: the script or a command line of its own, one of two lit (the kit's seg,
   in the kit's own sizes, as Settings draws it). */
.run-row {
  min-height: 32px;
  font-size: 12px;
  color: var(--text-muted);
}

/* The UA's ground and border of a seg's choice step back in a layer, so the kit's light (its CSS
   glass without WebGL, unlayered) shows instead of the browser's button. */
@layer hud-reset {
  [data-h="seg"] > button {
    border: 0;
    border-radius: 0;
    background-color: transparent;
    box-shadow: none;
  }
}

.seg {
  flex-shrink: 0;
}

.seg > button {
  color: var(--text-muted);
}

.seg > button:hover:not(.on) {
  color: var(--text);
}

.seg > button.on {
  color: var(--text-strong);
}

/* The line the script runs as. */
.script-line {
  padding-left: 2px;
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--text-subtle);
}

.hint {
  margin: 0;
  font-size: 12px;
  line-height: 1.5;
  color: var(--text-subtle);
}

/* A line each: what it is, and its choice at the line's end; no rule between them. */
.picks {
  display: flex;
  flex-direction: column;
}

.pick {
  display: flex;
  align-items: center;
  gap: 12px;
  min-height: 36px;
  font-size: 13px;
}

.pick-name {
  flex: 1 1 auto;
  min-width: 0;
}

/* A pick from a list (KitSelect) at its line's end. */
.pick-list {
  flex-shrink: 0;
  max-width: 70%;
  min-width: 132px;
}

.form-actions {
  display: flex;
  gap: 8px;
}

/* A saved command: a row of the kit's, as in the details, not a tile. */
.cmd-item {
  display: flex;
  align-items: center;
  gap: 8px;
  min-height: 40px;
  margin: 0 -8px;
  padding: 4px 4px 4px 8px;
}

.cmd-text {
  display: flex;
  flex-direction: column;
  gap: 1px;
  flex-grow: 1;
  min-width: 0;
}

/* What a command does besides running: a small word, in its state's tone where it has one (the
   canvas's `.tag`), with no pill of its own. */
.tag {
  flex-shrink: 0;
  font-size: 11px;
  white-space: nowrap;
  color: var(--faint);
}

.tag.run {
  color: var(--run-text);
}

.tag.ask {
  color: var(--warn-text);
}

.add {
  align-self: flex-start;
}

/* Three capitals, as the tower writes them. */
.pick input.code {
  flex-shrink: 0;
  width: 64px;
  padding: 0 8px;
  font-family: var(--font-mono);
  font-size: 12px;
  font-weight: 600;
  letter-spacing: 0.06em;
  text-align: center;
}

.pick input.code::placeholder {
  color: var(--faint);
  font-weight: 400;
}

.error {
  margin: 0;
  font-size: 12px;
  color: var(--crash-text);
}

.eye-auto {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
}
</style>
