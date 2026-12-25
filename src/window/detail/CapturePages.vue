<script setup lang="ts">
import { computed, onMounted, reactive, ref } from "vue";

import Icon from "../../components/Icon.vue";
import Spinner from "../../components/Spinner.vue";
import { captureOf, pageOf, PAGES_MAX, whyText, type CaptureMeans, type CaptureTry } from "../../lib/beforeAfter";
import { partOf } from "../../lib/agentParts";
import { useBackdropClose } from "../../lib/dialog";
import { useReturnFocus } from "../../lib/dialogFocus";
import { agentKey } from "../../lib/format";
import { t } from "../../lib/i18n";
import { projectSettings, updateProjectSettings } from "../../lib/projectSettings";
import { useGrow } from "../../lib/slide";
import { api, snapshot } from "../../lib/store";
import { agentOf, type Project } from "../../lib/types";

/**
 * A project's "Önce / Sonra": whether pages are taken before and after a card's work, at which widths
 * and how long each is left to settle. Which ones is the card's agent's to pick (`page_shots`); the
 * list here is for the ones wanted with every card besides, and may stay empty. Kept by Save alone, with the
 * project's settings (lib/projectSettings). "Try now" opens each page once as the dialog has them
 * and says what it gave; a page that asks to sign in is signed in to in a window of its own
 * (`capture_sign_in`), whose session only this project's captures use, until it is forgotten here.
 */
const props = defineProps<{ project: Project; means: CaptureMeans }>();
const emit = defineEmits<{ close: []; signedIn: [now: boolean] }>();

const dialog = ref<HTMLDialogElement | null>(null);
const backdrop = useBackdropClose(dialog);
useReturnFocus();
onMounted(() => dialog.value?.showModal());

const draft = reactive(captureOf(projectSettings(props.project).capture));
const error = ref("");

/** The project's agent can't be asked for the pages: its radio, or the tool, is off. */
const agent = computed(() => agentOf(projectSettings(props.project).agent));
const mute = computed(() => !partOf(agent.value).radioOn(snapshot.value?.settings) || snapshot.value?.settings.radio?.tools.page_shots === false);

/* ---------- the pages ---------- */

const typed = ref("");
function add(): void {
  if (!typed.value.trim()) return;
  const page = pageOf(typed.value);
  if (!page) return void (error.value = t("beforeAfter.badPage"));
  error.value = "";
  if (!draft.pages.includes(page)) {
    if (draft.pages.length >= PAGES_MAX) return void (error.value = t("beforeAfter.full", { count: PAGES_MAX }));
    draft.pages.push(page);
  }
  typed.value = "";
}
function remove(page: string): void {
  draft.pages = draft.pages.filter((each) => each !== page);
  error.value = "";
}

/* ---------- how they open now ---------- */

const tried = reactive(new Map<string, CaptureTry>());
const trying = ref<string[]>([]);

async function tryPages(pages: string[]): Promise<void> {
  if (trying.value.length || !pages.length) return;
  trying.value = pages;
  pages.forEach((page) => tried.delete(page));
  error.value = "";
  try {
    for (const each of await api.captureTry(props.project.path, { ...draft, on: true, pages })) tried.set(each.page, each);
  } catch (failure) {
    error.value = String(failure);
  } finally {
    trying.value = [];
  }
}

const signsIn = ref<string | null>(null);
/** Every page is tried again once the user closed the window: one sign-in opens them all. */
async function signIn(page: string): Promise<void> {
  if (signsIn.value) return;
  signsIn.value = page;
  error.value = "";
  try {
    const missed = await api.captureSignIn(props.project.path, page);
    if (missed) error.value = whyText(missed);
    else emit("signedIn", true);
  } catch (failure) {
    error.value = String(failure);
  } finally {
    signsIn.value = null;
  }
  if (!error.value) await tryPages([...draft.pages]);
}

const forgetting = ref(false);
async function forget(): Promise<void> {
  if (forgetting.value) return;
  forgetting.value = true;
  error.value = "";
  try {
    // Used no more, whether or not the system let go of all of it.
    if (!(await api.captureForget(props.project.path))) error.value = t("beforeAfter.forgetFailed");
    emit("signedIn", false);
    tried.clear();
  } catch (failure) {
    error.value = String(failure);
  } finally {
    forgetting.value = false;
  }
}

/** A page that asks to sign in, on a Mac that can't keep one apart. */
const tooOld = computed(() => !props.means.signsIn && [...tried.values()].some((each) => each.missed?.why === "signIn"));

/** Pages that come and go and what they gave: the dialog eases to its new height. */
useGrow(dialog, () => `${draft.pages.join("\n")} ${[...tried.keys()].join("\n")} ${signsIn.value} ${tooOld.value} ${error.value} ${draft.on && mute.value}`);

/* ---------- the choices ---------- */

const WIDTHS = [
  { id: "1280", widths: [1280] },
  { id: "390", widths: [390] },
  { id: "both", widths: [1280, 390] },
];
const widthOn = computed(() => (draft.widths.length > 1 ? "both" : String(draft.widths[0])));

/** A page still in the field is meant too. */
function save(): void {
  if (typed.value.trim()) {
    add();
    if (error.value) return;
  }
  const kept = { ...draft };
  void updateProjectSettings(props.project.path, (settings) => ({ ...settings, capture: kept.on || kept.pages.length ? kept : undefined }));
  dialog.value?.close();
}
</script>

<template>
  <dialog
    ref="dialog"
    class="pages-dialog"
    data-h="pane"
    data-hroot="dialog"
    data-modal
    data-z="84"
    :aria-label="`${project.name} · ${t('beforeAfter.title')}`"
    @close="emit('close')"
    @pointerdown="backdrop.down"
    @click="backdrop.click"
  >
    <div class="head">
      <Icon name="image" :size="13" />
      <span class="title">{{ t("beforeAfter.title") }}</span>
      <span class="of">{{ project.name }}</span>
      <button type="button" class="x" data-h="btn" data-quiet :aria-label="t('common.close')" @click="dialog?.close()"><Icon name="close" :size="12" /></button>
    </div>

    <label class="line">
      <span class="name">
        {{ t("beforeAfter.switch") }}
        <small>{{ t("beforeAfter.switchNote") }}</small>
      </span>
      <input v-model="draft.on" type="checkbox" role="switch" data-h="switch" />
    </label>
    <p v-if="draft.on && mute" class="hint warn">{{ t(agentKey("beforeAfter.radioOff", agent)) }}</p>

    <div class="label">{{ t("beforeAfter.always") }}</div>
    <p v-if="!draft.pages.length" class="hint">{{ t("beforeAfter.none") }}</p>
    <div v-for="page in draft.pages" :key="page" class="page" data-h="row" data-tick="0">
      <span class="path" :title="page">{{ page }}</span>
      <Spinner v-if="trying.includes(page)" :size="11" />
      <template v-else-if="tried.get(page)">
        <span v-if="tried.get(page)!.missed" class="gave bad" :title="whyText(tried.get(page)!.missed!)">{{ whyText(tried.get(page)!.missed!) }}</span>
        <span v-else class="gave">{{ t("beforeAfter.opens", { code: tried.get(page)!.status ?? 200 }) }}</span>
        <button v-if="tried.get(page)!.missed?.why === 'signIn' && means.signsIn" type="button" class="k-btn" data-h="btn" :disabled="!!signsIn" :aria-busy="signsIn === page" @click="signIn(page)">
          <Spinner v-if="signsIn === page" :size="11" />
          <Icon v-else name="lock" :size="11" />{{ t("beforeAfter.signIn") }}
        </button>
      </template>
      <button type="button" class="k-icon" data-h="btn" data-quiet :aria-label="t('beforeAfter.remove', { page })" :title="t('beforeAfter.remove', { page })" @click="remove(page)"><Icon name="close" :size="11" /></button>
    </div>
    <form class="new" @submit.prevent="add">
      <input v-model="typed" type="text" data-h="field" spellcheck="false" autocomplete="off" autocapitalize="off" :placeholder="t('beforeAfter.placeholder')" :aria-label="t('beforeAfter.placeholder')" />
      <button type="submit" class="k-btn" data-h="btn" :disabled="!typed.trim()"><Icon name="plus" :size="11" />{{ t("beforeAfter.add") }}</button>
    </form>

    <div class="choices">
      <span id="capture-width">{{ t("beforeAfter.width") }}</span>
      <div data-h="seg" class="seg" role="radiogroup" aria-labelledby="capture-width">
        <button v-for="each in WIDTHS" :key="each.id" type="button" role="radio" :class="{ on: widthOn === each.id }" :aria-checked="widthOn === each.id" @click="draft.widths = [...each.widths]">{{ each.id === "both" ? t("beforeAfter.both") : each.id }}</button>
      </div>
      <span id="capture-wait" class="next">{{ t("beforeAfter.wait") }}</span>
      <div data-h="seg" class="seg" role="radiogroup" aria-labelledby="capture-wait">
        <button v-for="each in [1, 3]" :key="each" type="button" role="radio" :class="{ on: draft.wait === each }" :aria-checked="draft.wait === each" @click="draft.wait = each">{{ t("beforeAfter.seconds", { count: each }) }}</button>
      </div>
    </div>

    <p v-if="signsIn" class="hint">{{ t("beforeAfter.signInOpen") }}</p>
    <p v-else-if="tooOld" class="hint">{{ t("beforeAfter.signInOld") }}</p>
    <p class="hint">{{ t("beforeAfter.kept") }}</p>
    <p v-if="error" class="error" role="alert">{{ error }}</p>

    <div class="foot">
      <button type="button" class="k-btn" data-h="btn" :disabled="!draft.pages.length || !!trying.length || !!signsIn" :aria-busy="!!trying.length" @click="tryPages([...draft.pages])"><Icon name="eye" :size="12" />{{ t("beforeAfter.try") }}</button>
      <button v-if="means.signedIn" type="button" class="k-btn quiet" data-h="btn" data-ghostbtn :disabled="forgetting || !!signsIn" :aria-busy="forgetting" @click="forget">{{ t("beforeAfter.forget") }}</button>
      <span class="grow"></span>
      <button type="button" class="k-btn" data-h="btn" @click="dialog?.close()">{{ t("common.cancel") }}</button>
      <button type="button" class="k-btn" data-h="btn" data-primary @click="save">{{ t("common.save") }}</button>
    </div>
  </dialog>
</template>

<style scoped src="../dialog.css"></style>
<style scoped>
.pages-dialog {
  width: 500px;
  max-width: calc(100vw - 32px);
  max-height: calc(100vh - 48px);
  padding: 14px 18px 16px;
  color: var(--ink);
  font-size: 13px;
}

.pages-dialog[open] {
  display: flex;
  flex-direction: column;
  animation: pop 0.16s ease-out;
}

.pages-dialog[data-growing] {
  overflow: hidden;
}

.pages-dialog > * {
  flex-shrink: 0;
}

.head {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-bottom: 14px;
}

.title {
  font-size: 14px;
  font-weight: 600;
  color: var(--strong);
}

.of {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-family: var(--font-mono);
  font-size: 11.5px;
  color: var(--faint);
}

.x {
  display: grid;
  place-items: center;
  width: 24px;
  height: 24px;
  color: var(--muted);
}

.line {
  display: flex;
  align-items: center;
  gap: 18px;
}

.name {
  flex: 1;
  min-width: 0;
  line-height: 1.4;
}

.name small {
  display: block;
  font-size: 12px;
  color: var(--muted);
}

.label {
  margin: 16px 0 6px;
  font-size: 10.5px;
  font-weight: 600;
  letter-spacing: 0.12em;
  text-transform: uppercase;
  color: var(--dim);
}

/* A page: its path, how it opened when tried, and out. */
.page {
  display: flex;
  align-items: center;
  gap: 8px;
  min-height: 34px;
  margin: 0 -8px;
  padding: 2px 4px 2px 8px;
}

.path {
  flex: 1 1 90px;
  min-width: 90px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-family: var(--font-mono);
  font-size: 12px;
}

.gave {
  flex: 0 1 auto;
  min-width: 0;
  overflow-wrap: anywhere;
  text-align: right;
  font-size: 12px;
  line-height: 1.35;
  color: var(--muted);
}

.gave.bad {
  color: var(--warn-text);
}

.new {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-top: 8px;
}

.new input {
  flex: 1;
  min-width: 0;
  height: 30px;
  padding: 0 10px;
  outline: none;
  color: var(--ink);
  font-family: var(--font-mono);
  font-size: 12px;
}

.choices {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px 10px;
  margin-top: 14px;
  font-size: 12.5px;
  color: var(--text-muted);
}

.next {
  margin-left: 12px;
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

.hint {
  margin: 12px 0 0;
  font-size: 12px;
  line-height: 1.5;
  color: var(--muted);
}

.hint.warn {
  color: var(--warn-text);
}

.label + .hint {
  margin-top: 0;
}

.error {
  margin: 10px 0 0;
  font-size: 12px;
  color: var(--crash-text);
}

.foot {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-top: 16px;
}

.grow {
  flex: 1;
}

.k-btn {
  display: inline-flex;
  align-items: center;
  gap: 6px;
}

.quiet {
  color: var(--muted);
}
</style>
