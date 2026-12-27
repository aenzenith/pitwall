<script setup lang="ts">
// A message: who wrote it and when, what it answers, its words, pictures, files, a meeting, an app's
// card, its reactions and its thread. Its buttons come with the pointer or the keyboard over it; its
// menu with a right click too. A link opens in the browser at a click and nothing opens by itself.
import { computed, onMounted, ref, watch, type CSSProperties } from "vue";

import ContextMenu from "../../components/ContextMenu.vue";
import Icon from "../../components/Icon.vue";
import Spinner from "../../components/Spinner.vue";
import { clock } from "../../lib/day";
import { agentKey } from "../../lib/format";
import { menuOf, react, type PaneActs } from "../../lib/gchat/acts";
import { lately } from "../../lib/gchat/emoji";
import { showLarge } from "../../lib/gchat/light";
import { customPicture, nameOf, namingOf, personOf, problemOf, problemText, say, sheet } from "../../lib/gchat/store";
import { messageHtml, plainWords } from "../../lib/gchat/text";
import { t } from "../../lib/i18n";
import { longWhen, shortWhen } from "../../lib/mail";
import { api, now } from "../../lib/store";
import type { GChatLink, GChatMsg } from "../../lib/types";
import GAva from "./GAva.vue";
import GEmoji from "./GEmoji.vue";
import GPop from "./GPop.vue";

const props = defineProps<{
  msg: GChatMsg;
  space: string;
  /** Under the one before, by the same hand: no face, no name. */
  cont?: boolean;
  small?: boolean;
  /** In a chat or a thread: the user's own on the right, everyone else's on the left. */
  sided?: boolean;
  acts: PaneActs;
  /** Its thread: how many answers, the last one's moment, who wrote them, whether one is new. */
  thread?: { count: number; last: number; users: string[]; fresh: boolean } | null;
  /** An answer whose thread's first message isn't here. */
  loose?: boolean;
  find?: string;
}>();
const emit = defineEmits<{ jump: [name: string] }>();

const root = ref<HTMLElement | null>(null);
const smile = ref<HTMLElement | null>(null);
const picking = ref(false);
const menu = ref<InstanceType<typeof ContextMenu> | null>(null);
/* Its buttons are made as the pointer or the keyboard comes, never shown by `:hover` alone: the kit
   draws their glass, and it looks at the page again only when the page itself changes. */
const over = ref(false);
const held = ref(false);
const open = computed(() => picking.value || !!menu.value?.open);
function onFocusOut(event: FocusEvent): void {
  held.value = !!root.value?.contains(event.relatedTarget as Node | null);
}

/* In a chat its buttons stand beside its first plate, on the side the row leaves empty; where that is
   too narrow for them they stand over its edge. */
const bar = ref<HTMLElement | null>(null);
const barAt = ref<CSSProperties>({});
const barred = computed(() => !props.msg.deleted && !props.msg.private && (over.value || held.value || open.value));
/** Between a plate and its buttons; the user's own later ones have their time there. */
const GAP = 8;
const TIME = 46;
watch(
  barred,
  (on) => {
    const row = root.value;
    const plate = row?.querySelector(".mb :is(.bb, .shot, .file, .appc)")?.getBoundingClientRect();
    if (!on || !props.sided || !row || !bar.value || !plate) return;
    const box = row.getBoundingClientRect();
    const room = (row.closest("[role=log]") ?? row).getBoundingClientRect();
    const wide = bar.value.offsetWidth;
    const left = props.msg.mine ? plate.left - (props.cont ? TIME : GAP) - wide : plate.right + GAP;
    const fits = left >= room.left + GAP && left + wide <= room.right - GAP;
    barAt.value = fits ? { left: `${left - box.left}px`, right: "auto", top: `${plate.top - box.top}px` } : {};
  },
  { flush: "post" },
);

const html = computed(() => (props.msg.text ? messageHtml(props.msg.text, namingOf(props.msg), props.find) : ""));
const quoteLine = computed(() => (props.msg.quote ? plainWords(props.msg.quote.text, namingOf(props.msg)).replace(/\s+/g, " ") : ""));
const isPicture = (kind: string): boolean => /^image\/(png|jpe?g|gif|webp|avif|bmp)$/i.test(kind);
const files = computed(() => props.msg.files.map((file, at) => ({ ...file, at, picture: !file.link && isPicture(file.kind) })));
const shots = computed(() => files.value.filter((file) => file.picture));
const docs = computed(() => files.value.filter((file) => !file.picture));
const links = computed(() => props.msg.links.map((link, at) => ({ ...link, at })).filter((link) => link.kind === "meet" || link.kind === "gif" || link.kind === "drive" || link.kind === "calendar"));
/** How many pictures it shows. Google tells no picture's size, so each has a place of one height from
 * the start: nothing in the chat moves as they come in. */
const shown = computed(() => shots.value.length + links.value.filter((link) => link.kind === "gif").length);

/* Its pictures: read as it is drawn, the core holding them. */
const pictures = ref<Record<string, string | null>>({});
async function readPictures(): Promise<void> {
  const name = props.msg.name;
  for (const file of shots.value) {
    const key = `f${file.at}`;
    if (key in pictures.value) continue;
    pictures.value[key] = "";
    void api.gchatMedia(name, file.at).then((src) => (pictures.value[key] = src), () => (pictures.value[key] = null));
  }
  for (const link of links.value.filter((each) => each.kind === "gif")) {
    const key = `g${link.at}`;
    if (key in pictures.value) continue;
    pictures.value[key] = "";
    void api.gchatGif(name, link.at).then((src) => (pictures.value[key] = src), () => (pictures.value[key] = null));
  }
}
onMounted(() => void readPictures());
watch(() => props.msg.files.length + props.msg.links.length, () => void readPictures());

function onClick(event: MouseEvent): void {
  const link = (event.target as HTMLElement).closest("a");
  if (!link) return;
  event.preventDefault();
  const href = link.getAttribute("href");
  if (href) void api.openUrl(href);
}

const saving = ref(-1);
async function save(at: number): Promise<void> {
  if (saving.value >= 0) return;
  saving.value = at;
  try {
    if (await api.gchatFileSave(props.msg.name, at)) say(t("gchat.file.saved"), { label: t("gchat.file.show"), run: () => void api.gchatFileReveal() });
  } catch (error) {
    say(problemText(problemOf(error)));
  } finally {
    saving.value = -1;
  }
}

function openLink(link: GChatLink): void {
  void api.openUrl(link.url);
}

function linkIcon(kind: GChatLink["kind"]): "video" | "folder" | "calendar" | "link" {
  return kind === "meet" ? "video" : kind === "drive" ? "folder" : kind === "calendar" ? "calendar" : "link";
}
const linkName = (link: GChatLink): string => link.title || (link.kind === "meet" ? "Google Meet" : link.kind === "drive" ? "Google Drive" : link.kind === "calendar" ? "Google Calendar" : link.url);
const bare = (url: string): string => url.replace(/^https:\/\/(www\.)?/, "").replace(/\?.*$/, "");

/* Who put what: asked for as the pointer rests on a reaction. */
const who = ref<Record<string, string>>({});
let whoFor = "";
async function reactors(): Promise<void> {
  const stands = props.msg.reactions.map((each) => each.emoji + each.count).join();
  if (whoFor === stands) return;
  whoFor = stands;
  try {
    const list = await api.gchatReactors(props.msg.name);
    const by: Record<string, string[]> = {};
    for (const [emoji, person] of list) (by[emoji] ??= []).push(person.name || nameOf(person.user));
    who.value = Object.fromEntries(Object.entries(by).map(([emoji, names]) => [emoji, names.join(", ")]));
  } catch {
    whoFor = "";
  }
}

function openMenu(at: { clientX: number; clientY: number }): void {
  if (props.msg.deleted) return;
  menu.value?.show(at, menuOf(props.msg, props.space, props.acts));
}
function moreClick(event: MouseEvent): void {
  const box = (event.currentTarget as HTMLElement).getBoundingClientRect();
  openMenu({ clientX: box.left, clientY: box.bottom + 4 });
}
function onContext(event: MouseEvent): void {
  // The words picked are copied by the system's own menu.
  if (document.getSelection()?.toString() && root.value?.contains(document.getSelection()?.anchorNode ?? null)) return;
  event.preventDefault();
  openMenu(event);
}
function pick(emoji: string): void {
  picking.value = false;
  react(props.msg, emoji);
}
function zoom(event: MouseEvent): void {
  const small = (event.currentTarget as HTMLElement).querySelector("img");
  if (small) showLarge(small);
}
const agentLine = computed(() => (props.msg.agent ? t(agentKey("gchat.msg.byAgent", props.msg.agent)) : ""));
</script>

<template>
  <article ref="root" :class="['m', { cont, small, open, sided, mine: sided && msg.mine }]" :data-msg="msg.name" @contextmenu="onContext" @mouseenter="over = true" @mouseleave="over = false" @focusin="held = true" @focusout="onFocusOut">
    <span class="av"><GAva v-if="!cont" :user="msg.user" :size="small ? 26 : 32" /><time v-else>{{ clock(msg.at) }}</time></span>
    <div class="mb">
      <div v-if="!cont" class="mh">
        <b :title="personOf(msg.user)?.email">{{ nameOf(msg.user) }}</b>
        <span v-if="msg.app" class="ed">{{ t("gchat.msg.app") }}</span>
        <time :title="longWhen(msg.at, now)">{{ clock(msg.at) }}</time>
        <span v-if="msg.edited" class="ed">{{ t("gchat.msg.edited") }}</span>
        <span v-if="agentLine" class="ed ag" :data-agent="msg.agent">{{ agentLine }}</span>
        <span v-if="msg.private" class="ed">{{ t("gchat.msg.private") }}</span>
      </div>
      <p v-if="msg.deleted" class="gone">{{ t("gchat.msg.gone") }}</p>
      <template v-else>
        <button v-if="loose && acts.thread" type="button" class="loose" @click="acts.thread(msg)"><Icon name="reply" :size="12" />{{ t("gchat.msg.loose") }}</button>
        <div v-if="msg.quote || html" class="bb" :data-h="sided ? 'card' : undefined" :data-primary="sided && msg.mine ? '' : undefined" data-cut="7">
          <time v-if="sided && msg.mine && cont" class="bt">{{ clock(msg.at) }}</time>
          <button v-if="msg.quote" type="button" class="q" data-h="row" data-press data-state="off" data-tick="2" @click="emit('jump', msg.quote.name)">
            <b>{{ msg.quote.from !== undefined ? (msg.quote.from ? t("gchat.msg.forwardedFrom", { chat: msg.quote.from }) : t("gchat.msg.forwarded")) : nameOf(msg.quote.user) }}</b>
            <span>{{ quoteLine || (msg.quote.files ? t("gchat.msg.files", { count: msg.quote.files }) : "…") }}</span>
          </button>
          <!-- eslint-disable-next-line vue/no-v-html -- cleaned with DOMPurify (lib/gchat/text) -->
          <div v-if="html" class="mt" @click="onClick" v-html="html"></div>
        </div>
        <div v-if="shown" :class="['shots', { many: shown > 1 }]">
          <button v-for="file in shots" :key="file.at" type="button" class="shot" data-h="card" data-press data-cut="6" :title="file.name" :aria-label="file.name" @click="pictures[`f${file.at}`] === null ? save(file.at) : zoom($event)">
            <img v-if="pictures[`f${file.at}`]" :src="pictures[`f${file.at}`] ?? ''" :alt="file.name" data-shot draggable="false" />
            <span v-else class="wait"><Spinner v-if="pictures[`f${file.at}`] === ''" :size="14" /><template v-else><Icon name="image" :size="14" />{{ file.name }}</template></span>
          </button>
          <template v-for="link in links" :key="`g${link.at}`">
            <button v-if="link.kind === 'gif'" type="button" class="shot" data-h="card" data-press data-cut="6" aria-label="GIF" @click="pictures[`g${link.at}`] ? zoom($event) : openLink(link)">
              <img v-if="pictures[`g${link.at}`]" :src="pictures[`g${link.at}`] ?? ''" alt="GIF" data-shot draggable="false" /><span v-else class="wait"><Spinner v-if="pictures[`g${link.at}`] === ''" :size="14" /><template v-else>GIF</template></span>
            </button>
          </template>
        </div>
        <div v-if="docs.length || links.some((link) => link.kind !== 'gif')" class="files">
          <div v-for="file in docs" :key="file.at" class="file" data-h="card" data-cut="5">
            <Icon :name="file.link ? 'folder' : 'file'" :size="16" /><span class="ft"><b :title="file.name">{{ file.name || t("gchat.file.unnamed") }}</b><small>{{ file.link ? "Google Drive" : (file.name.split(".").pop() ?? "").toUpperCase() }}</small></span>
            <button v-if="file.link" type="button" class="ib" data-h="btn" data-quiet :title="t('gchat.file.open')" :aria-label="t('gchat.file.open')" @click="api.openUrl(file.link)"><Icon name="external" :size="14" /></button>
            <button v-else type="button" class="ib" data-h="btn" data-quiet :title="t('gchat.file.save')" :aria-label="t('gchat.file.save')" :disabled="saving === file.at" @click="save(file.at)"><Spinner v-if="saving === file.at" :size="12" /><Icon v-else name="download" :size="14" /></button>
          </div>
          <template v-for="link in links" :key="`l${link.at}`">
            <div v-if="link.kind !== 'gif'" class="file" data-h="card" data-cut="5">
              <Icon :name="linkIcon(link.kind)" :size="16" /><span class="ft"><b>{{ linkName(link) }}</b><small class="mono">{{ bare(link.url) }}</small></span>
              <button v-if="link.kind === 'meet'" type="button" class="ab" data-h="btn" data-primary data-cut="3" @click="openLink(link)">{{ t("gchat.meet.join") }}</button>
              <button v-else type="button" class="ib" data-h="btn" data-quiet :title="t('gchat.file.open')" :aria-label="t('gchat.file.open')" @click="openLink(link)"><Icon name="external" :size="14" /></button>
            </div>
          </template>
        </div>
        <div v-if="msg.cards.length" class="appc" data-h="card" data-cut="6">
          <template v-for="(part, at) in msg.cards" :key="at">
            <div v-if="part.kind === 'title'" class="ct"><b>{{ part.text }}</b><small v-if="part.sub">{{ part.sub }}</small></div>
            <p v-else-if="part.kind === 'text'">{{ part.text }}</p>
            <div v-else-if="part.kind === 'row'" class="cr"><small v-if="part.label">{{ part.label }}</small><button v-if="part.link" type="button" class="lk" @click="api.openUrl(part.link)">{{ part.text }}</button><span v-else>{{ part.text }}</span><small v-if="part.note">{{ part.note }}</small></div>
            <button v-else-if="part.kind === 'link'" type="button" class="ab" data-h="btn" data-cut="3" :title="part.url" @click="api.openUrl(part.url)">{{ part.text || bare(part.url) }}<Icon name="external" :size="11" /></button>
            <button v-else-if="part.kind === 'picture'" type="button" class="lk" @click="api.openUrl(part.url)">{{ part.alt || t("gchat.card.picture") }}</button>
            <i v-else data-h="rule" class="hr"></i>
          </template>
          <small class="cf">{{ t("gchat.card.readOnly") }}</small>
        </div>
        <div v-if="msg.reactions.length" class="res" @mouseenter="reactors">
          <button v-for="each in msg.reactions" :key="each.emoji" type="button" class="re" data-h="btn" data-cut="3" :data-sel="each.mine ? '1' : undefined" :aria-pressed="each.mine" :title="who[each.emoji] || each.title" @click="react(msg, each.emoji)">
            <img v-if="each.custom && (customPicture(each.emoji) || customPicture(each.title ?? ''))" :src="customPicture(each.emoji) ?? customPicture(each.title ?? '') ?? ''" :alt="each.title" /><span v-else :class="each.custom ? 'word' : 'em'">{{ each.custom ? each.title : each.emoji }}</span>{{ each.count }}
          </button>
        </div>
        <button v-if="thread" type="button" :class="['th', { fresh: thread.fresh }]" data-h="btn" data-cut="4" @click="acts.thread?.(msg)">
          <GAva v-for="user in thread.users.slice(0, 4)" :key="user" :user="user" :size="18" /><span>{{ t("gchat.thread.count", { count: thread.count }) }}</span><small>{{ t("gchat.thread.last", { when: shortWhen(thread.last, now) }) }}</small>
        </button>
      </template>
    </div>
    <div v-if="barred" ref="bar" class="acts" :style="barAt" data-hsteady data-h="pane" data-plain data-cut="4 4 4 4">
      <button v-for="emoji in small ? [] : lately.slice(0, 3)" :key="emoji" type="button" class="ib em" data-h="btn" data-quiet :aria-label="t('gchat.msg.reactWith', { emoji })" @click="pick(emoji)">{{ emoji }}</button>
      <button ref="smile" type="button" class="ib" data-h="btn" data-quiet :data-sel="picking ? '1' : undefined" :title="t('gchat.msg.react')" :aria-label="t('gchat.msg.react')" @click="picking = !picking"><Icon name="smile" :size="15" /></button>
      <button v-if="acts.thread" type="button" class="ib" data-h="btn" data-quiet :title="t('gchat.msg.thread')" :aria-label="t('gchat.msg.thread')" @click="acts.thread(msg)"><Icon name="reply" :size="15" /></button>
      <button v-if="acts.quote" type="button" class="ib" data-h="btn" data-quiet :title="t('gchat.msg.quote')" :aria-label="t('gchat.msg.quote')" @click="acts.quote(msg)"><Icon name="quote" :size="15" /></button>
      <button v-if="!small" type="button" class="ib" data-h="btn" data-quiet :title="t('gchat.msg.card.make')" :aria-label="t('gchat.msg.card.make')" @click="sheet = { kind: 'card', msg, space, give: null }"><Icon name="board" :size="15" /></button>
      <button type="button" class="ib" data-h="btn" data-quiet :title="t('gchat.more')" :aria-label="t('gchat.more')" aria-haspopup="menu" @click="moreClick"><Icon name="more" :size="15" /></button>
    </div>
    <GPop v-if="picking" :anchor="smile" :w="372" end :label="t('gchat.msg.react')" @close="picking = false"><GEmoji @pick="(emoji) => pick(emoji)" /></GPop>
    <ContextMenu ref="menu" />
  </article>
</template>

<style scoped src="../mail/reset.css"></style>
<style scoped>
.m {
  position: relative;
  display: flex;
  align-items: flex-start;
  gap: 12px;
  padding: 7px 14px 7px 12px;
}
.m.cont {
  padding-top: 1px;
  padding-bottom: 4px;
}
.m.small {
  gap: 10px;
  padding: 6px 8px;
}
.m::before {
  content: "";
  position: absolute;
  inset: 0;
  background: var(--fill);
  opacity: 0;
  pointer-events: none;
}
.m:hover::before,
.m.open::before,
.m:focus-within::before {
  opacity: 0.55;
}
.m.told::before {
  animation: told 1.6s ease-out;
}
@keyframes told {
  0%,
  40% {
    opacity: 1;
  }
}
.m > * {
  position: relative;
}
.av {
  width: 32px;
  flex-shrink: 0;
}
.small .av {
  width: 26px;
}
.av time {
  display: block;
  padding-top: 4px;
  font-family: var(--font-mono);
  font-size: 10px;
  color: var(--text-faint);
  opacity: 0;
}
.m:hover .av time {
  opacity: 1;
}
.mb {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 6px;
}
.mh {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  gap: 2px 8px;
  font-size: 13px;
}
.mh b {
  font-weight: 600;
  color: var(--text-strong);
}
.mh time {
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--text-faint);
}
.ed {
  font-size: 11px;
  color: var(--text-faint);
}
.ag {
  color: var(--claude-text);
}
.ag[data-agent="codex"],
.ag[data-agent="antigravity"] {
  color: var(--text-soft);
}
.gone {
  margin: 0;
  font-size: 12.5px;
  font-style: italic;
  color: var(--text-faint);
}
.loose {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding: 0;
  border: 0;
  background: none;
  font: inherit;
  font-size: 11.5px;
  color: var(--text-subtle);
}
.loose:hover {
  color: var(--text-strong);
}
.mt {
  max-width: 720px;
  font-size: 13.5px;
  line-height: 1.5;
  color: var(--text);
  overflow-wrap: anywhere;
  -webkit-user-select: text;
  user-select: text;
}
.small .mt {
  font-size: 13px;
}
.mt :deep(p) {
  margin: 0;
}
.mt :deep(p + p),
.mt :deep(ul),
.mt :deep(ol),
.mt :deep(blockquote),
.mt :deep(pre) {
  margin: 6px 0 0;
}
.mt > :deep(:first-child) {
  margin-top: 0;
}
.mt :deep(ul),
.mt :deep(ol) {
  padding-left: 22px;
}
.mt :deep(blockquote) {
  padding-left: 11px;
  border-left: 2px solid var(--line);
  color: var(--text-muted);
}
.mt :deep(code) {
  font-family: var(--font-mono);
  font-size: 12px;
  color: var(--text-strong);
  padding: 1px 4px;
  background: var(--fill);
}
.mt :deep(pre) {
  max-height: 340px;
  overflow: auto;
  padding: 8px 10px;
  background: var(--fill);
}
.mt :deep(pre code) {
  padding: 0;
  background: none;
  white-space: pre-wrap;
}
.mt :deep(h1),
.mt :deep(h2),
.mt :deep(h3),
.mt :deep(h4) {
  margin: 6px 0 2px;
  font-size: 14.5px;
  font-weight: 650;
  color: var(--text-strong);
}
.mt :deep(table) {
  border-collapse: collapse;
  margin-top: 6px;
  font-size: 12.5px;
}
.mt :deep(td),
.mt :deep(th) {
  padding: 3px 9px;
  border: 1px solid var(--line);
}
.mt :deep(a) {
  color: var(--text-link);
  text-decoration: underline;
  text-underline-offset: 2px;
  cursor: pointer;
}
.mt :deep(.men) {
  color: var(--run-text);
  font-weight: 500;
}
.mt :deep(.men.me) {
  padding: 0 3px;
  background: color-mix(in srgb, var(--run-text) 16%, transparent);
}
.mt :deep(.cem) {
  width: 20px;
  height: 20px;
  vertical-align: -4px;
  object-fit: contain;
}
.mt :deep(mark) {
  background: color-mix(in srgb, var(--claude-text) 28%, transparent);
  color: var(--text-strong);
}
.q {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 1px;
  max-width: 560px;
  padding: 4px 12px;
  text-align: left;
  font: inherit;
  font-size: 12px;
  color: var(--text-muted);
}
.q b {
  font-weight: 500;
  color: var(--text-soft);
}
.q span {
  max-width: 100%;
  display: -webkit-box;
  -webkit-box-orient: vertical;
  -webkit-line-clamp: 2;
  line-clamp: 2;
  overflow: hidden;
}
.shots,
.files {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  max-width: 100%;
}
.shots {
  container-type: inline-size;
  width: 100%;
}
/* One height, whatever comes into it and before it came. */
.shot {
  --tall: 230px;
  display: grid;
  place-items: center;
  height: var(--tall);
  max-width: 100%;
  padding: 5px;
  line-height: 0;
}
.small .shot {
  --tall: 160px;
}
.shot img {
  height: calc(var(--tall) - 10px);
  max-width: min(420px, calc(100cqw - 10px));
  object-fit: scale-down;
}
.small .shot img {
  max-width: min(260px, calc(100cqw - 10px));
}
/* More than one: tiles of one size, so that their rows stay as they are too. */
.many .shot {
  --tall: 150px;
  width: 200px;
}
.small .many .shot {
  --tall: 104px;
  width: 132px;
}
.many .shot img,
.small .many .shot img {
  width: 100%;
  max-width: none;
  object-fit: cover;
}
.wait {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 8px;
  width: min(320px, calc(100cqw - 10px));
  max-width: 100%;
  padding: 0 12px;
  line-height: 1.3;
  font-size: 12px;
  color: var(--text-faint);
}
.many .wait {
  width: 100%;
}
.file {
  display: flex;
  align-items: center;
  gap: 10px;
  min-width: 232px;
  max-width: 100%;
  padding: 8px 8px 8px 12px;
  color: var(--text-muted);
}
.ft {
  flex: 1;
  min-width: 0;
  max-width: 300px;
  display: flex;
  flex-direction: column;
  gap: 1px;
}
.ft b,
.ft small {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.ft b {
  font-weight: 500;
  font-size: 12.5px;
  color: var(--text-strong);
}
.ft small {
  font-size: 11px;
  color: var(--text-subtle);
}
.mono {
  font-family: var(--font-mono);
}
.appc {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 8px;
  width: min(460px, 100%);
  padding: 12px 14px;
  font-size: 12.5px;
  line-height: 1.5;
}
.appc p {
  margin: 0;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}
.ct,
.cr {
  display: flex;
  flex-direction: column;
}
.ct b {
  font-size: 13.5px;
  font-weight: 600;
  color: var(--text-strong);
}
.appc small {
  font-size: 11.5px;
  color: var(--text-subtle);
}
.appc .cf {
  color: var(--text-faint);
}
.lk {
  padding: 0;
  border: 0;
  background: none;
  font: inherit;
  text-align: left;
  color: var(--text-link);
  text-decoration: underline;
  text-underline-offset: 2px;
}
.hr {
  width: 100%;
  height: 1px;
}
.res {
  display: flex;
  flex-wrap: wrap;
  gap: 5px;
}
.re {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 24px;
  padding: 0 8px;
  font-family: var(--font-mono);
  font-size: 11.5px;
  color: var(--text-soft);
}
.re img {
  width: 15px;
  height: 15px;
  object-fit: contain;
}
.em {
  font-family: "Apple Color Emoji", "Segoe UI Emoji", "Noto Color Emoji", sans-serif;
  font-size: 13px;
}
.th {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 28px;
  padding: 0 11px 0 6px;
  font-size: 12.5px;
  font-weight: 500;
  color: var(--text-strong);
}
.th {
  max-width: 100%;
  overflow: hidden;
  white-space: nowrap;
}
.th small {
  overflow: hidden;
  text-overflow: ellipsis;
  font-size: 11.5px;
  font-weight: 400;
  color: var(--text-faint);
}
.th.fresh span {
  color: var(--run-text);
}
.ib {
  width: 28px;
  height: 28px;
  flex-shrink: 0;
  display: grid;
  place-items: center;
  padding: 0;
  color: var(--text-muted);
}
.ab {
  width: auto;
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 24px;
  padding: 0 12px;
  font-size: 12px;
  color: var(--text-strong);
}
.m > .acts {
  position: absolute;
  right: 14px;
  top: -14px;
  z-index: 2;
  display: flex;
  gap: 1px;
  padding: 3px;
}
/* A ground of its own: the message under it never reads through its glass. */
.m > .acts::before {
  content: "";
  position: absolute;
  inset: 2px;
  z-index: -1;
  background: var(--bg-solid);
  clip-path: polygon(3px 0, calc(100% - 3px) 0, 100% 3px, 100% calc(100% - 3px), calc(100% - 3px) 100%, 3px 100%, 0 calc(100% - 3px), 0 3px);
}
/* What it answers and its words: on a plate of their own where a chat has two sides. */
.bb {
  display: contents;
}
.sided {
  width: 100%;
  max-width: 860px;
  margin-inline: auto;
  padding-top: 8px;
  padding-bottom: 5px;
}
.sided.cont {
  padding-top: 0;
}
.sided.small:not(.cont) {
  padding-top: 7px;
}
.sided .bb {
  position: relative;
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 6px;
  max-width: min(620px, 82%);
  padding: 8px 13px 9px;
}
.sided.small .bb {
  max-width: 88%;
  padding: 7px 11px 8px;
}
/* The plate says which message it is: no wash over the whole row. */
.sided:hover::before,
.sided.open::before,
.sided:focus-within::before {
  opacity: 0;
}
.mine .av,
.mine .mh b {
  display: none;
}
.mine .mb {
  align-items: flex-end;
}
.mine .mh,
.mine .shots,
.mine .files,
.mine .res {
  justify-content: flex-end;
}
.bt {
  position: absolute;
  top: 11px;
  right: calc(100% + 9px);
  font-family: var(--font-mono);
  font-size: 10px;
  color: var(--text-faint);
  opacity: 0;
}
.m:hover .bt {
  opacity: 1;
}
/* Over its own words' edge, never on them or their time. */
.m.mine > .acts {
  top: -31px;
}
</style>
