<script setup lang="ts">
// A new chat with one person or a few, or a new space: made in Google Chat once, however often it
// is asked for (its id is this dialog's own).
import { computed, onMounted, ref, watch } from "vue";

import Icon from "../../components/Icon.vue";
import KitSelect from "../../components/KitSelect.vue";
import Spinner from "../../components/Spinner.vue";
import { useBackdropClose } from "../../lib/dialog";
import { useReturnFocus } from "../../lib/dialogFocus";
import { openChat, problemOf, problemText, tried, view } from "../../lib/gchat/store";
import { t } from "../../lib/i18n";
import { api, snapshot } from "../../lib/store";
import type { GChatPerson } from "../../lib/types";
import GEmoji from "./GEmoji.vue";
import GPeople from "./GPeople.vue";
import GPop from "./GPop.vue";

const props = defineProps<{ tab: "chat" | "space" }>();
const emit = defineEmits<{ close: [] }>();

const dialog = ref<HTMLDialogElement | null>(null);
const backdrop = useBackdropClose(dialog);
useReturnFocus();

const tab = ref(props.tab);
const picked = ref<GChatPerson[]>([]);
const name = ref("");
const about = ref("");
const emoji = ref("");
const outside = ref(false);
const only = ref(false);
const path = ref("");
const face = ref<HTMLElement | null>(null);
const picking = ref(false);
const nameField = ref<HTMLInputElement | null>(null);
const peopleField = ref<InstanceType<typeof GPeople> | null>(null);
const busy = ref(false);
const problem = ref("");
const id = crypto.randomUUID();
const projects = computed(() => [{ value: "", label: t("gchat.new.noProject"), quiet: true }, { value: "*", label: t("board.allProjects") }, ...(snapshot.value?.projects ?? []).map((project) => ({ value: project.path, label: project.name }))]);
const can = computed(() => !busy.value && (tab.value === "chat" ? picked.value.length > 0 : !!name.value.trim()));

onMounted(() => {
  dialog.value?.showModal();
  land();
});
watch(tab, () => setTimeout(land));
function land(): void {
  if (tab.value === "chat") peopleField.value?.focus();
  else nameField.value?.focus();
}

async function make(): Promise<void> {
  if (!can.value) return;
  busy.value = true;
  problem.value = "";
  try {
    const people = picked.value.map((person) => person.user);
    const space =
      tab.value === "chat"
        ? await api.gchatTalkWith(people, id)
        : await api.gchatSpaceNew({ id, name: name.value.trim(), description: about.value.trim(), ...(emoji.value ? { emoji: emoji.value } : {}), outside: outside.value, announcements: only.value, people });
    if (tab.value === "space" && path.value) await tried(async () => (view.value = await api.gchatBind(space, path.value, "ask")));
    openChat(space);
    dialog.value?.close();
  } catch (error) {
    problem.value = problemText(problemOf(error));
  } finally {
    busy.value = false;
  }
}
</script>

<template>
  <dialog ref="dialog" data-h="pane" data-hroot="dialog" data-modal data-z="84" class="dlg" :aria-label="t(tab === 'chat' ? 'gchat.new.chat' : 'gchat.new.space')" @close="emit('close')" @cancel="busy && $event.preventDefault()" @pointerdown="backdrop.down" @click="!busy && backdrop.click($event)" @keydown.enter.meta.prevent="make" @keydown.enter.ctrl.prevent="make">
    <h2>{{ t(tab === "chat" ? "gchat.new.chat" : "gchat.new.space") }}</h2>
    <div class="seg" data-h="seg" role="tablist"><button v-for="each in (['chat', 'space'] as const)" :key="each" type="button" role="tab" :aria-selected="tab === each" :aria-pressed="tab === each" :class="{ on: tab === each }" @click="tab = each">{{ t(each === "chat" ? "gchat.new.people" : "gchat.new.space") }}</button></div>
    <template v-if="tab === 'space'">
      <div class="nm"><button ref="face" type="button" class="eb" data-h="btn" data-cut="4" :title="t('gchat.info.emoji')" :aria-label="t('gchat.info.emoji')" @click="picking = !picking"><template v-if="emoji">{{ emoji }}</template><Icon v-else name="smile" :size="16" /></button><input ref="nameField" v-model="name" data-h="field" class="in" type="text" maxlength="128" :placeholder="t('gchat.new.name')" :aria-label="t('gchat.new.name')" /></div>
      <textarea v-model="about" data-h="field" class="in ta" rows="2" maxlength="4096" :placeholder="t('gchat.new.about')" :aria-label="t('gchat.new.about')"></textarea>
    </template>
    <GPeople ref="peopleField" v-model="picked" :placeholder="t(tab === 'chat' ? 'gchat.people.placeholder' : 'gchat.new.invite')" :tall="tab === 'chat'" />
    <template v-if="tab === 'space'">
      <div class="r2"><span>{{ t("gchat.new.project") }}<small>{{ t("gchat.new.projectHint") }}</small></span><KitSelect :options="projects" :value="path" :label="t('gchat.new.project')" align="end" class="ks" @pick="path = $event" /></div>
      <label class="r2"><span>{{ t("gchat.new.outside") }}<small>{{ t("gchat.new.outsideHint") }}</small></span><input v-model="outside" type="checkbox" role="switch" data-h="switch" /></label>
      <label class="r2"><span>{{ t("gchat.new.only") }}<small>{{ t("gchat.new.onlyHint") }}</small></span><input v-model="only" type="checkbox" role="switch" data-h="switch" /></label>
    </template>
    <p v-if="problem" class="bad" role="alert">{{ problem }}</p>
    <div class="ft">
      <button v-if="tab === 'chat'" type="button" class="ab browse" data-h="btn" data-quiet data-cut="4" @click="api.openUrl('https://chat.google.com/browse')"><Icon name="external" :size="12" />{{ t("gchat.new.browse") }}</button>
      <span class="g"></span>
      <button type="button" class="ab" data-h="btn" data-cut="5" :disabled="busy" @click="dialog?.close()">{{ t("common.cancel") }}</button>
      <button type="button" class="ab" data-h="btn" data-primary data-cut="5" :disabled="!can" @click="make"><Spinner v-if="busy" :size="11" />{{ t(tab === "space" ? "gchat.create" : picked.length > 1 ? "gchat.new.openGroup" : "gchat.new.openChat") }}</button>
    </div>
    <GPop v-if="picking" :anchor="face" :w="372" :label="t('gchat.info.emoji')" @close="picking = false"><GEmoji plain @pick="(each) => ((emoji = each), (picking = false))" /></GPop>
  </dialog>
</template>

<style scoped src="../dialog.css"></style>
<style scoped src="../mail/reset.css"></style>
<style scoped>
.dlg {
  width: 540px;
  max-width: calc(100vw - 32px);
  margin: auto;
  padding: 22px 24px 18px;
  color: var(--text);
  overflow: visible;
}
.dlg[open] {
  display: flex;
  flex-direction: column;
  gap: 13px;
}
h2 {
  margin: 0;
  font-size: 15px;
  font-weight: 600;
  color: var(--text-strong);
}
.seg {
  display: inline-flex;
  align-self: flex-start;
  height: 28px;
}
.seg button {
  padding: 0 13px;
  font-size: 12.5px;
  color: var(--text-muted);
}
.seg button.on {
  color: var(--text-strong);
}
.nm {
  display: flex;
  gap: 10px;
}
.eb {
  width: 38px;
  height: 34px;
  flex-shrink: 0;
  display: grid;
  place-items: center;
  padding: 0;
  font-family: "Apple Color Emoji", "Segoe UI Emoji", "Noto Color Emoji", sans-serif;
  font-size: 18px;
  color: var(--text-muted);
}
input.in,
textarea.in {
  flex: 1;
  min-height: 34px;
  padding: 7px 12px;
  font-size: 13px;
  resize: none;
}
textarea.ta {
  flex: none;
  width: 100%;
  height: 54px;
}
.r2 {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 14px;
  min-height: 38px;
  font-size: 13px;
}
.r2 small {
  display: block;
  margin-top: 1px;
  font-size: 11.5px;
  line-height: 1.45;
  color: var(--text-faint);
}
.ks {
  width: 180px;
  flex-shrink: 0;
}
.bad {
  margin: 0;
  font-size: 12px;
  line-height: 1.5;
  color: var(--bad-text);
}
.ft {
  display: flex;
  align-items: center;
  gap: 8px;
}
.g {
  flex: 1;
}
.ab {
  width: auto;
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 28px;
  padding: 0 13px;
  font-size: 12.5px;
  color: var(--text-strong);
}
.ab.browse {
  margin-left: -9px;
  padding: 0 9px;
  color: var(--text-soft);
}
</style>
