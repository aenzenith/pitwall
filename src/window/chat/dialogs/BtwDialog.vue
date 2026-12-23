<script setup lang="ts">
import { computed, inject, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";

import { composing } from "../../../lib/platform";
import Icon from "../../../components/Icon.vue";
import Markdown from "../../../components/Markdown.vue";
import Spinner from "../../../components/Spinner.vue";
import { chatModel, type SideQuestion, type SideQuestions } from "../../../lib/chat/store";
import { useReturnFocus } from "../../../lib/dialogFocus";
import { follow } from "../../../lib/hud/follow";
import { KIT } from "../../../lib/hud/kit";
import { canLift, lift, liftAttr } from "../../../lib/hud/lift";
import { t } from "../../../lib/i18n";
import { PANEL_HELD } from "../../../lib/panel";
import { api } from "../../../lib/store";
import { finds } from "../../../lib/terminals";
import NotAnswered from "./NotAnswered.vue";
import { errorText, type DialogProps } from "./shared";

/**
 * A side question (B11, Claude Code's `/btw`): asked of the session beside its turn
 * (`side_question`), with what the conversation already holds and no tools; the answer is shown
 * here and never goes into the conversation. "Add to the chat" puts it into the composer, where
 * the user sends it or not. A question that came with the command (`/btw why…`) is asked at once.
 *
 * A panel from the chat's right edge, over the conversation and never narrowing it, the
 * conversation dimmed under it (the user's word, 16 Nov: "dialog gibi değil, sağdan açılan
 * drawer", "oturum ekranını daraltmayacak", "zemin gene bu renk", "overlay basılınca kapansın",
 * then "dışarı tıklayınca kapatmaz, sadece küçültür"). It is the HUD kit's pane and a root of its
 * own in the top layer (lib/hud/lift), so the conversation's words are masked under its glass
 * rather than hidden by a ground of its own (17 Dec). Its questions and answers follow
 * one another and live in the chat's page memory (`ChatUi.btw`): × closes it and drops them; folded
 * away (–, Esc, a press on the dim) it keeps them, an answer still coming in too, and the status
 * line offers it again ("1 ara soru"). Its box is the composer's.
 */
const props = defineProps<DialogProps>();
const emit = defineEmits<{ close: []; insert: [text: string] }>();

// Not when the keyboard has gone on: the composer with the answer added, the search, a card.
useReturnFocus(() => document.activeElement === document.body);

const ui = computed(() => chatModel(props.id).ui);
if (!ui.value.btw) ui.value.btw = { items: [], draft: "", count: 0 };
/** This chat's side questions; the panel opens on them as they were left. */
const panel = computed<SideQuestions>(() => ui.value.btw ?? { items: [], draft: "", count: 0 });
const items = computed(() => panel.value.items);
const question = computed({
  get: () => panel.value.draft,
  set: (text: string) => {
    if (ui.value.btw) ui.value.btw.draft = text;
  },
});
const arg = (props.arg ?? "").trim();
if (arg) question.value = arg;

const shown = ref(true);
const busy = computed(() => items.value.some((item) => item.busy));
/** A card of the conversation behind waits on the user: the head says so and leads to it. */
const waiting = computed(() => chatModel(props.id).pending.length > 0);
const aside = ref<HTMLElement | null>(null);
const log = ref<HTMLElement | null>(null);
const field = ref<HTMLTextAreaElement | null>(null);

function toEnd(): void {
  void nextTick(() => {
    const box = log.value;
    if (box) box.scrollTop = box.scrollHeight;
  });
}

async function ask(): Promise<void> {
  const text = question.value.trim();
  const btw = ui.value.btw;
  if (!text || busy.value || !btw) return;
  btw.items.push({ n: ++btw.count, question: text, answer: null, none: false, failed: null, busy: true });
  // The list's own (reactive) row: written when the answer comes, whether the panel shows or not.
  const item: SideQuestion = btw.items[btw.items.length - 1];
  question.value = "";
  void nextTick(() => fit());
  toEnd();
  try {
    const reply = await api.chatControl<{ response?: string | null } | null>(props.id, { kind: "sideQuestion", text });
    const response = typeof reply?.response === "string" ? reply.response.trim() : "";
    if (response) item.answer = response;
    else item.none = true;
  } catch (reason) {
    item.failed = errorText(reason);
  } finally {
    item.busy = false;
    toEnd();
  }
}

/** The field grows with what is typed, easing as the composer's does (its `fit`), up to its
 * max-height; `still`, at once. */
function fit(still = false): void {
  const el = field.value;
  if (!el) return;
  const style = getComputedStyle(el);
  const from = el.offsetHeight;
  el.style.transition = "none";
  el.style.height = "auto";
  const to = Math.min(parseFloat(style.maxHeight) || Infinity, Math.max(parseFloat(style.minHeight) || 0, el.scrollHeight));
  el.style.height = `${still ? to : from}px`;
  void el.offsetHeight;
  el.style.transition = "";
  if (!still && to !== from) el.style.height = `${to}px`;
}

/** Return asks, Shift+Return breaks the line, as in the composer; nothing while a word is composed. */
function onFieldKey(event: KeyboardEvent): void {
  if (event.key !== "Enter" || composing(event) || event.shiftKey || event.altKey) return;
  event.preventDefault();
  void ask();
}

/** Esc anywhere in the panel folds it away, as a press outside it does, before the chat or the
 * panel hear it; after a press on its words too, which leaves the keyboard on the panel itself. */
function onKey(event: KeyboardEvent): void {
  if (event.key !== "Escape" || composing(event)) return;
  event.preventDefault();
  event.stopPropagation();
  fold();
}

/** Its answer into the composer, and the panel folded away so the composer is in sight (the user's
 * word, 16 Nov: "sohbete ekle diyince minify etsin"). */
function add(item: SideQuestion): void {
  if (!item.answer) return;
  emit("insert", item.answer);
  fold();
}

/** Closed: its questions and answers go. */
function close(): void {
  ui.value.btw = null;
  leave();
}

/** Folded away into the status line, all of it kept, even with nothing asked yet (the user's word,
 * 16 Nov: a press outside folds it, never closes it). */
function fold(): void {
  leave();
}

/* A key still held as the panel goes (Esc, Return on "Add to the chat") repeats into what the
 * keyboard comes to next: it would stop the turn, send the message, answer the card or fold the
 * plan. Its repeats end here until it is let go; a new press always goes on. */
let pressed: string | null = null;
function onPress(event: KeyboardEvent): void {
  if (/^(Shift|Control|Alt|Meta)/.test(event.code)) return;
  if (event.type === "keyup" && event.code !== pressed) return;
  if (shown.value) pressed = event.type === "keydown" ? event.code : null;
  else if (event.repeat) {
    event.preventDefault();
    event.stopImmediatePropagation();
  } else release();
}
/** Let go, or the window lost the keyboard: once the panel is gone nothing is listened to. */
function release(): void {
  pressed = null;
  if (shown.value) return;
  window.removeEventListener("keydown", onPress, true);
  window.removeEventListener("keyup", onPress, true);
  window.removeEventListener("blur", release);
}
function leave(): void {
  shown.value = false;
  if (!pressed) release();
}

/* In the top layer, placed over the chat it stands in (lib/hud/follow). While the terminal panel is
 * folded or on its way, whose fade doesn't reach the top layer, it stands in the chat again, on a
 * ground of its own, and fades with it. */
const held = inject(PANEL_HELD, null);
let unfollow = (): void => {};
watch(
  () => !!held?.value,
  (down) => {
    const el = aside.value;
    if (!el || !canLift) return;
    if (!down) lift(el);
    else if (el.matches(":popover-open")) el.hidePopover();
  },
);

/** ⌘F looks through the conversation behind, its bar where the panel's head is: the panel folds. */
watch(
  () => finds.get(props.id)?.focus,
  (asked) => {
    if (asked) fold();
  },
  { flush: "sync" },
);

/** On its way out its glass, its words and its place over the conversation fade as one, through the
 * kit; without the kit's drawing its CSS fades it. */
function goOut(el: Element): void {
  if (KIT.gl && el instanceof HTMLElement && !matchMedia("(prefers-reduced-motion: reduce)").matches) KIT.fade(el, 0, 0.22);
}

onMounted(() => {
  window.addEventListener("keydown", onPress, true);
  window.addEventListener("keyup", onPress, true);
  window.addEventListener("blur", release);
  const el = aside.value;
  if (el) {
    if (!held?.value) lift(el);
    unfollow = follow(el, () => el.parentElement);
  }
  field.value?.focus({ preventScroll: true });
  fit(true);
  toEnd();
  if (arg) void ask();
});
onBeforeUnmount(() => {
  unfollow();
  // Gone with its chat rather than folded: a key held (⌃⇥ through the tabs) goes on.
  if (shown.value) {
    shown.value = false;
    release();
  }
});

const placeholder = computed(() => (items.value.length ? t("chatDialog.btw.again") : t("chatDialog.btw.placeholder")));
</script>

<template>
  <Transition name="btw-dim" appear>
    <div v-if="shown" class="dim" aria-hidden="true" @pointerdown="fold"></div>
  </Transition>
  <Transition name="btw" appear @leave="goOut" @after-leave="emit('close')">
    <aside
      v-if="shown"
      ref="aside"
      class="btw"
      :popover="liftAttr"
      data-hroot="window"
      data-z="50"
      data-h="pane"
      data-plain
      data-cut="9 9 9 9"
      tabindex="-1"
      :aria-label="t('chatDialog.btw.title')"
      @keydown="onKey"
    >
      <header class="head">
        <!-- Its name alone: the chat it stands in is the project's (the user's word, 16 Nov). -->
        <div class="title">{{ t("chatDialog.btw.title") }}</div>
        <button v-if="waiting" type="button" class="waiting" data-h="btn" data-ghostbtn data-tone="claude" @click="fold">{{ t("popover.claudeWaiting") }}</button>
        <button type="button" data-h="btn" data-quiet :aria-label="t('chatDialog.btw.minimize')" :title="t('chatDialog.btw.minimize')" @click="fold">
          <Icon name="minus" :size="13" />
        </button>
        <button type="button" data-h="btn" data-quiet :aria-label="t('common.close')" :title="t('common.close')" @click="close">
          <Icon name="close" :size="12" />
        </button>
      </header>
      <i class="rule" data-h="rule" aria-hidden="true"></i>

      <div ref="log" class="log">
        <p class="note">{{ t("chatDialog.btw.note") }}</p>
        <section v-for="item in items" :key="item.n" class="item">
          <p class="asked selectable" data-h="card" data-primary data-cut="8">{{ item.question }}</p>
          <div v-if="item.busy" class="state" role="status"><Spinner :size="14" /></div>
          <NotAnswered v-else-if="item.failed" :id="id" :state="props.state" :error="item.failed" @done="close" />
          <p v-else-if="item.none" class="state">{{ t("chatDialog.btw.noAnswer") }}</p>
          <template v-else-if="item.answer">
            <div class="answer selectable"><Markdown :text="item.answer" /></div>
            <div class="tools">
              <button type="button" data-h="btn" data-ghostbtn @click="add(item)"><Icon name="enter" :size="12" />{{ t("chatDialog.btw.add") }}</button>
            </div>
          </template>
        </section>
      </div>

      <div class="foot">
        <div class="box" data-h="pane" data-plain data-cut="7 7 7 7">
          <textarea
            ref="field"
            v-model="question"
            class="input"
            rows="1"
            spellcheck="true"
            :placeholder="placeholder"
            :aria-label="t('chatDialog.btw.title')"
            @input="fit()"
            @keydown="onFieldKey"
          ></textarea>
          <div class="row">
            <button type="button" class="send" data-h="btn" data-primary data-tone="claude" :disabled="!question.trim() || busy" :aria-busy="busy" :title="t('chatDialog.btw.ask')" :aria-label="t('chatDialog.btw.ask')" @click="ask">
              <Spinner v-if="busy" :size="12" />
              <svg v-else width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 19V5M5.5 11.5 12 5l6.5 6.5" /></svg>
            </button>
          </div>
        </div>
      </div>
    </aside>
  </Transition>
</template>

<style scoped>
/* The browser's own ground and edge step off the kit's buttons, so they show the kit's plate (WebGL)
   or, without it, hud.css's glass, whose :where() rules this layer never outweighs (as dialog.css
   does). The send button keeps the composer's own look there, below. */
@layer hud-reset {
  button[data-h] {
    border: 0;
    background-color: transparent;
  }
}

/* The conversation dimmed under the panel; a press on it folds the panel away. */
.dim {
  position: absolute;
  inset: 0;
  z-index: 29;
  background: var(--scrim-soft);
}

.btw-dim-enter-active,
.btw-dim-leave-active {
  transition: opacity 0.22s ease;
}

.btw-dim-enter-from,
.btw-dim-leave-to {
  opacity: 0;
}

/* Over the conversation at its right edge, as far in from it on every side; the conversation keeps
   its width under it. Over the status line (20) and its card. Its own ground is the conversation's:
   what is seen without the kit's drawing, and while it stands in the chat rather than in the top
   layer. */
.btw {
  --btw-in: 8px;
  --btw-w: min(400px, calc(100% - 40px));
  position: absolute;
  inset: var(--btw-in) var(--btw-in) var(--btw-in) auto;
  z-index: 30;
  box-sizing: border-box;
  display: flex;
  flex-direction: column;
  width: var(--btw-w);
  border: 1px solid var(--line-dialog);
  border-radius: 10px;
  background: var(--bg-log);
  box-shadow: var(--shadow-dialog);
  overflow: hidden;
  outline: none;
  user-select: none;
  -webkit-user-select: none;
}

/* What the browser gives a popover steps back; in the top layer it is placed over the chat it stands
   in, from that chat's place in the window (lib/hud/follow). */
.btw[popover] {
  height: auto;
  margin: 0;
  padding: 0;
  color: var(--text);
}

.btw:popover-open {
  --btw-w: min(400px, calc(var(--fw) - 40px));
  position: fixed;
  inset: calc(var(--fy) + var(--btw-in)) calc(var(--fr) + var(--btw-in)) calc(var(--fb) + var(--btw-in)) auto;
}

.btw-enter-active,
.btw-leave-active {
  transition:
    transform 0.22s cubic-bezier(0.2, 0, 0, 1),
    opacity 0.22s cubic-bezier(0.2, 0, 0, 1);
}

/* The kit writes the opacity of a pane on its way out each frame (`goOut`), which a transition
   would chase a beat behind. */
:root.h-gl .btw-leave-active {
  transition: transform 0.22s cubic-bezier(0.2, 0, 0, 1);
}

.btw-enter-from,
.btw-leave-to {
  transform: translateX(24px);
  opacity: 0;
}

.head {
  display: flex;
  align-items: center;
  flex: none;
  gap: 2px;
  padding: 8px 9px 8px 16px;
}

.title {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 13px;
  font-weight: 600;
  color: var(--text-strong);
}

.waiting {
  flex: none;
  margin: 0 4px 0 8px;
  font-size: 12px;
  color: var(--claude-text);
}

.rule {
  flex: none;
  margin: 0 12px;
}

.log {
  display: flex;
  flex: 1;
  flex-direction: column;
  gap: 18px;
  min-height: 0;
  padding: 14px 16px 16px;
  overflow-y: auto;
  overscroll-behavior: contain;
}

.note {
  margin: 0;
  font-size: 12px;
  line-height: 1.5;
  color: var(--text-subtle);
}

.item {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

/* The question as the conversation draws the user's message: the kit's plate (ChatTurn's M1). */
.asked {
  margin: 0;
  padding: 8px 12px 9px;
  font-size: 13px;
  line-height: 1.5;
  color: var(--text-strong);
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}

.state {
  display: flex;
  align-items: center;
  justify-content: center;
  min-height: 48px;
  margin: 0;
  font-size: 12.5px;
  color: var(--text-subtle);
  text-align: center;
}

.answer {
  font-size: 13px;
  line-height: 1.55;
  color: var(--text);
}

/* Code on the ground the conversation gives it (ChatMarkdown), seen on the panel's own too. */
.btw .answer :deep(code) {
  background: var(--bg-tag);
}

.tools {
  display: flex;
}

/* The composer's box (Composer.vue's `.box`, `.input` and `.send`): the field, and the send button
   at its foot. */
.foot {
  flex: none;
  padding: 10px 12px 12px;
}

.box {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 10px 10px 8px;
  border: 1px solid var(--line-strong);
  border-radius: 10px;
  background: var(--bg-input);
}

.box:focus-within {
  border-color: var(--line-lit);
}

/* Less tall at its most than the composer's, so that a low panel still holds its button. */
.input {
  box-sizing: border-box;
  display: block;
  width: 100%;
  min-height: 44px;
  max-height: 160px;
  margin: 0;
  padding: 2px 2px 2px 3px;
  border: none;
  outline: none;
  background: none;
  font-family: var(--font);
  font-size: 13.5px;
  line-height: 20px;
  color: var(--text-strong);
  resize: none;
  transition: height 0.2s cubic-bezier(0.2, 0.8, 0.2, 1);
  user-select: text;
  -webkit-user-select: text;
}

/* After every rule that sets one of them, which weighs the same. */
@media (prefers-reduced-motion: reduce) {
  .btw-dim-enter-active,
  .btw-dim-leave-active,
  .btw-enter-active,
  .btw-leave-active,
  :root.h-gl .btw-leave-active,
  .input {
    transition: none;
  }
}

.input::placeholder {
  color: var(--text-faint);
}

.row {
  display: flex;
  justify-content: flex-end;
}

.send {
  flex-shrink: 0;
  width: 28px;
  height: 28px;
  padding: 0;
  border: none;
  border-radius: 50%;
  background: var(--text-strong);
  color: var(--bg-app);
}

.send:hover:not(:disabled) {
  background: var(--text-lit);
}

.send:disabled {
  background: var(--bg-control-hover);
  color: var(--text-faint);
}

/* ---- the HUD kit (lib/hud: `h-gl` on the root) ----
   While the kit draws it in the top layer, the panel is its pane, the question its plate, the box and
   its button the composer's: their own grounds, frames and round corners step back. (A selector that
   ends in `:is(…)` alone never matches here: Vue puts the scope on `:root.h-gl` then.) */
:root.h-gl .btw:popover-open {
  border-color: transparent;
  border-radius: 0;
  background: transparent;
  box-shadow: none;
}

/* Code in an answer as the conversation draws it (ChatMarkdown): square, on a hairline. */
:root.h-gl .answer :deep(code) {
  border-radius: 0;
  background: transparent;
  box-shadow: inset 0 0 0 1px var(--line);
}

:root.h-gl .answer :deep(.md-code) {
  border-color: transparent;
  border-radius: 0;
  background: var(--chat-code);
  box-shadow: inset 0 0 0 1px var(--line);
}

:root.h-gl .btw:popover-open .box,
:root.h-gl .btw:popover-open .box:focus-within {
  border-color: transparent;
  border-radius: 0;
  background: transparent;
}

:root.h-gl .btw:popover-open .send,
:root.h-gl .btw:popover-open .send:hover:not(:disabled),
:root.h-gl .btw:popover-open .send:disabled {
  border-radius: 0;
  background: transparent;
  color: var(--strong);
}

:root.h-gl .btw:popover-open .send:disabled {
  color: var(--text-faint);
}

/* On its own ground (no top layer, or the terminal panel folded) the kit's drawing is behind it: the
   box and its button keep their own look above, and these get one. */
:root.h-gl .btw:not(:popover-open) .asked {
  background: var(--bg-user);
}

:root.h-gl .btw:not(:popover-open) .rule {
  height: 1px;
  background: var(--line);
}

/* Without it the send button keeps its own look, as the composer's: no second frame from the kit's
   CSS glass. */
:root:not(.h-gl) .send[data-h] {
  box-shadow: none;
}
</style>
