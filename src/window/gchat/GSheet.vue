<script setup lang="ts">
// The small dialogs of Google Chat: a name asked for, a message as a card, one forwarded, a picture
// large, the company's emojis. Which one it is comes as `sheet`.
import { computed, onMounted, ref } from "vue";

import AgentMark from "../../components/AgentMark.vue";
import Icon from "../../components/Icon.vue";
import KitSelect from "../../components/KitSelect.vue";
import Spinner from "../../components/Spinner.vue";
import { useBackdropClose } from "../../lib/dialog";
import { useReturnFocus } from "../../lib/dialogFocus";
import { agentsFor } from "../../lib/agents";
import { imageToken } from "../../lib/cardImages";
import { agentKey } from "../../lib/format";
import { cardWords, gaveCard, projectOf } from "../../lib/gchat/acts";
import { customs, lineOf, loadCustoms, nameOf, problemOf, problemText, say, side, tried, type Sheet } from "../../lib/gchat/store";
import { t } from "../../lib/i18n";
import { composing } from "../../lib/platform";
import { projectAgent } from "../../lib/start";
import { api, snapshot } from "../../lib/store";
import type { GChatHeld, NewImage } from "../../lib/types";
import GAva from "./GAva.vue";

const props = defineProps<{ sheet: Exclude<Sheet, { kind: "new" } | { kind: "confirm" }> }>();
const emit = defineEmits<{ close: [] }>();

const dialog = ref<HTMLDialogElement | null>(null);
const backdrop = useBackdropClose(dialog);
useReturnFocus();
const first = ref<HTMLInputElement | HTMLTextAreaElement | null>(null);
const busy = ref(false);
const problem = ref("");

/** Runs `act`; the dialog goes once it went, and says why when it didn't. */
async function run(act: () => Promise<unknown>): Promise<void> {
  if (busy.value) return;
  busy.value = true;
  problem.value = "";
  try {
    await act();
    dialog.value?.close();
  } catch (error) {
    problem.value = problemText(problemOf(error));
  } finally {
    busy.value = false;
  }
}

/* A name. */
const value = ref(props.sheet.kind === "name" ? props.sheet.value : "");
function saveName(): void {
  const sheet = props.sheet;
  if (sheet.kind === "name" && value.value.trim()) void run(() => sheet.run(value.value.trim()));
}

/* A card. */
const path = ref<string | null>(null);
const title = ref("");
const note = ref("");
const shots = computed(() => (props.sheet.kind === "card" ? props.sheet.msg.files.map((file, at) => ({ at, kind: file.kind, link: file.link })).filter((file) => !file.link && /^image\/(png|jpe?g|gif|webp)$/i.test(file.kind)).slice(0, 6) : []));
const withShots = ref(true);
const projects = computed(() => (snapshot.value?.projects ?? []).map((project) => ({ value: project.path, label: project.name })));
const agent = computed(() => projectAgent(snapshot.value?.projects.find((project) => project.path === path.value) ?? null));
const canGive = computed(() => agentsFor("cards").includes(agent.value));
async function makeCard(give: boolean): Promise<void> {
  const sheet = props.sheet;
  const where = path.value;
  if (sheet.kind !== "card" || !where || !title.value.trim()) return;
  await run(async () => {
    const images: NewImage[] = [];
    if (withShots.value) for (const shot of shots.value) images.push({ n: images.length + 1, data: await api.gchatMedia(sheet.msg.name, shot.at) });
    const marks = images.map((image) => imageToken(image.n)).join(" ");
    const card = await api.boardAdd(where, title.value.trim(), [note.value.trim(), marks].filter(Boolean).join("\n\n"), images);
    if (give) void gaveCard(card, agent.value);
    else say(t("gchat.card.made"));
  });
}

/* A forward. */
const query = ref("");
const to = ref<string | null>(null);
const words = ref("");
const chats = computed(() => {
  const word = query.value.trim().toLocaleLowerCase();
  return side.value.rows.filter((row) => row.kind !== "app" && (!word || row.title.toLocaleLowerCase().includes(word))).slice(0, 60);
});
async function forward(): Promise<void> {
  const sheet = props.sheet;
  const space = to.value;
  if (sheet.kind !== "forward" || !space) return;
  await run(async () => {
    await api.gchatSend({ id: crypto.randomUUID(), space, text: words.value.trim(), files: [], quote: sheet.msg.name, forward: true });
    say(t("gchat.forward.done"));
  });
}

/* The company's emojis. */
const held = ref<GChatHeld | null>(null);
const heldPicture = ref<string | null>(null);
const emojiName = ref("");
async function pickEmoji(): Promise<void> {
  problem.value = "";
  try {
    const [file] = await api.gchatAttachPick();
    if (!file) return;
    if (!file.kind.startsWith("image/") || file.size > 256 * 1024) {
      void api.gchatAttachDrop(file.token);
      problem.value = t("gchat.emojis.tooBig");
      return;
    }
    held.value = file;
    heldPicture.value = await api.gchatAttachPicture(file.token);
    emojiName.value ||= file.name.replace(/\.[^.]+$/, "").toLowerCase().replace(/[^a-z0-9_-]+/g, "-").slice(0, 60);
  } catch (error) {
    problem.value = problemText(problemOf(error));
  }
}
async function addEmoji(): Promise<void> {
  const file = held.value;
  const name = emojiName.value.trim().replace(/:/g, "");
  if (!file || busy.value) return;
  if (!/^[a-z0-9_-]+$/.test(name)) {
    problem.value = t("gchat.emojis.badName");
    return;
  }
  busy.value = true;
  try {
    await api.gchatEmojiNew(name, file.token);
    held.value = null;
    heldPicture.value = null;
    emojiName.value = "";
    problem.value = "";
    await loadCustoms(true);
  } catch (error) {
    problem.value = problemText(problemOf(error));
  } finally {
    busy.value = false;
  }
}
const sure = ref("");
async function dropEmoji(name: string): Promise<void> {
  if (sure.value !== name) {
    sure.value = name;
    return;
  }
  sure.value = "";
  if (await tried(() => api.gchatEmojiRemove(name))) await loadCustoms(true);
}

const heading = computed(() => (props.sheet.kind === "name" ? props.sheet.title : props.sheet.kind === "card" ? t("gchat.card.title") : props.sheet.kind === "forward" ? t("gchat.forward.title") : props.sheet.kind === "emojis" ? t("gchat.emojis.title") : props.sheet.name));

onMounted(async () => {
  const sheet = props.sheet;
  if (sheet.kind === "card") {
    path.value = projectOf(sheet.space)?.path ?? snapshot.value?.projects[0]?.path ?? null;
    const made = await cardWords(sheet.msg, sheet.space);
    title.value = made.title;
    note.value = made.note;
  }
  if (sheet.kind === "emojis") void loadCustoms(true);
  dialog.value?.showModal();
  first.value?.focus();
  if (sheet.kind === "name") (first.value as HTMLInputElement | null)?.select();
});
</script>

<template>
  <dialog
    ref="dialog"
    data-h="pane"
    data-hroot="dialog"
    data-modal
    :data-z="sheet.kind === 'picture' ? 88 : 86"
    :class="['dlg', sheet.kind]"
    :aria-label="heading"
    @close="emit('close')"
    @cancel="busy && $event.preventDefault()"
    @pointerdown="backdrop.down"
    @click="!busy && backdrop.click($event)"
  >
    <template v-if="sheet.kind === 'picture'">
      <div class="ph"><span>{{ sheet.name }}</span><button type="button" class="ib" data-h="btn" data-quiet :title="t('common.close')" :aria-label="t('common.close')" @click="dialog?.close()"><Icon name="close" :size="14" /></button></div>
      <img class="pic" :src="sheet.src" :alt="sheet.name" draggable="false" />
    </template>
    <template v-else>
      <h2>{{ heading }}</h2>
      <template v-if="sheet.kind === 'name'">
        <label class="fd"><span>{{ sheet.label }}</span><input ref="first" v-model="value" data-h="field" type="text" maxlength="128" @keydown.enter="!composing($event) && saveName()" /></label>
      </template>

      <template v-else-if="sheet.kind === 'card'">
        <div class="fd"><span>{{ t("gchat.card.project") }}</span><KitSelect :options="projects" :value="path" :label="t('gchat.card.project')" :search="t('gchat.info.findProject')" @pick="path = $event" /></div>
        <label class="fd"><span>{{ t("gchat.card.name") }}</span><input ref="first" v-model="title" data-h="field" type="text" maxlength="200" /></label>
        <label class="fd"><span>{{ t("gchat.card.note") }}</span><textarea v-model="note" data-h="field" rows="7"></textarea></label>
        <label v-if="shots.length" class="ck"><input v-model="withShots" type="checkbox" data-h="check" /><span>{{ t("gchat.card.pictures", { count: shots.length }) }}</span></label>
      </template>

      <template v-else-if="sheet.kind === 'forward'">
        <div class="qt" data-h="row" data-state="off" data-tick="2"><b>{{ nameOf(sheet.msg.user) }}</b><span>{{ lineOf(sheet.msg) }}</span></div>
        <label class="es" data-h="field"><Icon name="search" :size="13" /><input ref="first" v-model="query" type="text" spellcheck="false" :placeholder="t('gchat.search.findChat')" :aria-label="t('gchat.search.findChat')" @keydown.enter.prevent="to = chats[0]?.space ?? to" /></label>
        <div data-h="list" class="ls"><button v-for="row in chats" :key="row.space" type="button" class="r" data-h="row" :data-on="to === row.space ? '1' : undefined" :aria-pressed="to === row.space" @click="to = row.space"><GAva :row="row" :size="22" /><span>{{ row.title }}</span><Icon v-if="to === row.space" name="check" :size="13" /></button></div>
        <textarea v-model="words" data-h="field" rows="2" :placeholder="t('gchat.forward.words')" :aria-label="t('gchat.forward.words')"></textarea>
      </template>

      <template v-else>
        <p class="hint">{{ t("gchat.emojis.hint") }}</p>
        <div data-h="list" class="ls em"><div v-for="each in customs" :key="each.name" class="r" data-h="row"><img v-if="each.picture" :src="each.picture" alt="" /><Icon v-else name="smile" :size="16" /><span class="mono">{{ each.title }}</span><button type="button" class="ab s" data-h="btn" :data-quiet="sure === each.name ? undefined : ''" :data-tone="sure === each.name ? 'bad' : undefined" data-cut="3" @click="dropEmoji(each.name)">{{ t(sure === each.name ? "gchat.emojis.sure" : "gchat.emojis.remove") }}</button></div><p v-if="!customs.length" class="hint c">{{ t("gchat.emojis.none") }}</p></div>
        <div class="add"><button type="button" class="ab" data-h="btn" data-cut="4" @click="pickEmoji"><img v-if="heldPicture" :src="heldPicture" alt="" /><Icon v-else name="image" :size="14" />{{ t("gchat.emojis.pick") }}</button><input ref="first" v-model="emojiName" data-h="field" type="text" spellcheck="false" maxlength="64" :placeholder="t('gchat.emojis.name')" :aria-label="t('gchat.emojis.name')" @keydown.enter="!composing($event) && addEmoji()" /><button type="button" class="ab" data-h="btn" data-primary data-cut="4" :disabled="!held || !emojiName.trim() || busy" @click="addEmoji"><Spinner v-if="busy" :size="11" />{{ t("gchat.emojis.add") }}</button></div>
      </template>

      <p v-if="problem" class="bad" role="alert">{{ problem }}</p>
      <div class="ft">
        <button type="button" class="ab" data-h="btn" data-cut="5" :disabled="busy" @click="dialog?.close()">{{ t(sheet.kind === "emojis" ? "common.close" : "common.cancel") }}</button>
        <button v-if="sheet.kind === 'name'" type="button" class="ab" data-h="btn" data-primary data-cut="5" :disabled="busy || !value.trim()" @click="saveName"><Spinner v-if="busy" :size="11" />{{ sheet.yes }}</button>
        <template v-else-if="sheet.kind === 'card'">
          <button type="button" class="ab" data-h="btn" :data-primary="sheet.give ? undefined : ''" data-cut="5" :disabled="busy || !path || !title.trim()" @click="makeCard(false)"><Spinner v-if="busy && !sheet.give" :size="11" />{{ t("gchat.card.make") }}</button>
          <button v-if="canGive" type="button" class="ab" data-h="btn" :data-primary="sheet.give ? '' : undefined" data-cut="5" :disabled="busy || !path || !title.trim()" @click="makeCard(true)"><AgentMark :agent="agent" :size="12" />{{ t(agentKey("gchat.card.give", agent)) }}</button>
        </template>
        <button v-else-if="sheet.kind === 'forward'" type="button" class="ab" data-h="btn" data-primary data-cut="5" :disabled="busy || !to" @click="forward"><Icon name="send" :size="12" />{{ t("gchat.forward.send") }}</button>
      </div>
    </template>
  </dialog>
</template>

<style scoped src="../dialog.css"></style>
<style scoped src="../mail/reset.css"></style>
<style scoped>
.dlg {
  width: 480px;
  max-width: calc(100vw - 32px);
  margin: auto;
  padding: 20px 22px 17px;
  color: var(--text);
  font-size: 13px;
  overflow: visible;
}
.dlg[open] {
  display: flex;
  flex-direction: column;
  gap: 13px;
}
.dlg.name {
  width: 380px;
}
.dlg.picture {
  width: auto;
  max-width: calc(100vw - 48px);
  gap: 8px;
  padding: 8px 12px 12px;
}
h2 {
  margin: 0;
  font-size: 15px;
  font-weight: 600;
  color: var(--text-strong);
}
.fd {
  display: flex;
  flex-direction: column;
  gap: 6px;
  font-size: 12px;
  color: var(--text-soft);
}
textarea {
  line-height: 1.5;
  resize: none;
}
.ck {
  display: flex;
  align-items: center;
  gap: 9px;
  font-size: 12.5px;
  color: var(--text-soft);
}
.qt {
  display: flex;
  flex-direction: column;
  gap: 1px;
  padding: 5px 13px;
  font-size: 12px;
  color: var(--text-muted);
}
.qt b {
  font-weight: 500;
  color: var(--text-soft);
}
.qt span {
  display: -webkit-box;
  -webkit-box-orient: vertical;
  -webkit-line-clamp: 3;
  line-clamp: 3;
  overflow: hidden;
}
.es {
  display: flex;
  align-items: center;
  gap: 8px;
  height: 30px;
  padding: 0 11px;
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
  -webkit-user-select: text;
  user-select: text;
}
.ls {
  height: 218px;
  overflow: auto;
  display: flex;
  flex-direction: column;
  gap: 1px;
}
.r {
  flex-shrink: 0;
  display: flex;
  align-items: center;
  gap: 11px;
  height: 34px;
  padding: 0 12px;
  text-align: left;
  font: inherit;
  color: var(--text);
}
.r > span:not(.ava) {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.r img,
.add img {
  width: 20px;
  height: 20px;
  object-fit: contain;
}
.mono {
  font-family: var(--font-mono);
  font-size: 12px;
}
.add {
  display: flex;
  gap: 8px;
}
.add input {
  flex: 1;
  min-width: 0;
}
.hint {
  margin: 0;
  font-size: 12px;
  line-height: 1.5;
  color: var(--text-subtle);
}
.hint.c {
  margin: auto;
}
.bad {
  margin: 0;
  font-size: 12px;
  line-height: 1.5;
  color: var(--bad-text);
}
.ft {
  display: flex;
  justify-content: flex-end;
  gap: 8px;
}
.ab {
  width: auto;
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 28px;
  padding: 0 13px;
  font-size: 12.5px;
  white-space: nowrap;
  color: var(--text-strong);
}
.ab.s {
  height: 22px;
  padding: 0 9px;
  font-size: 11.5px;
  color: var(--text-subtle);
}
.ph {
  display: flex;
  align-items: center;
  gap: 12px;
  padding-left: 4px;
  font-size: 12px;
  color: var(--text-muted);
}
.ph span {
  flex: 1;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.ib {
  width: 26px;
  height: 26px;
  display: grid;
  place-items: center;
  padding: 0;
  color: var(--text-muted);
}
.pic {
  max-width: calc(100vw - 72px);
  max-height: calc(100vh - 110px);
  object-fit: contain;
}
</style>
