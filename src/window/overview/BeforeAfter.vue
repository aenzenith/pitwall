<script setup lang="ts">
import { computed, reactive, ref, watch } from "vue";

import AgentMark from "../../components/AgentMark.vue";
import Icon from "../../components/Icon.vue";
import Spinner from "../../components/Spinner.vue";
import { captures, compares, drawMarks, isNew, notesText, whyText, type CapturePair, type CaptureSide, type CaptureView, type Mark } from "../../lib/beforeAfter";
import { composing } from "../../lib/platform";
import { clock } from "../../lib/day";
import { agentKey, ago } from "../../lib/format";
import { t } from "../../lib/i18n";
import { api, now } from "../../lib/store";
import { useGrow } from "../../lib/slide";
import { skipWhy } from "../../lib/terminalSend";
import type { Agent } from "../../lib/types";

/**
 * "Önce / Sonra": the pages of a card's project as they were when the card was given and as they
 * are now that its work is done, in the card's call (OverviewCall). Three ways to look at one page:
 * side by side (what changed framed on the later one), one over the other behind a line that is
 * dragged, and the later one with all but its changes dimmed. A drag on the later picture marks a
 * place, each mark with a note; "Send" gives the card's session that part of the picture with the
 * marks drawn on it and the notes (`capture_send`: never to a shell nor under a dialog). A page
 * that couldn't be taken says why, and nothing is compared then.
 * The pictures are the page's memory while the call is up; so are the marks.
 */
/** `drawn`: each picture's marks, by its name; the call's own, so they outlive this while a second
 * look's findings take its place. */
const props = defineProps<{ view: CaptureView; drawn: Map<string, Mark[]>; agent: Agent; finishedAt: number; busy: boolean; canFinish: boolean; canShowChanges: boolean }>();
const emit = defineEmits<{ sent: []; changes: []; finish: [] }>();

type Look = "side" | "slide" | "diff";
const look = ref<Look>("side");
const LOOKS: Look[] = ["side", "slide", "diff"];

/* ---------- the page shown, and its width ---------- */

const widths = computed(() => [...new Set(props.view.pairs.map((pair) => pair.width))]);
/** Some page has both its pictures: only then does the line on top say so. */
const taken = computed(() => props.view.pairs.some((each) => each.before?.size && each.after?.size));
const pages = computed(() => [...new Set(props.view.pairs.map((pair) => pair.page))]);
const width = ref(widths.value[0]);
/** The agent picked the pages itself. */
const own = computed(() => props.view.pairs.some((each) => each.named));
/** The first page that changed, else the first. */
const page = ref(props.view.pairs.find((pair) => pair.changed?.length)?.page ?? pages.value[0]);
// One taken off the project's list is gone.
watch(pages, (left) => {
  if (!left.includes(page.value)) page.value = left[0];
});

const find = (of: string, wide: number): number => props.view.pairs.findIndex((pair) => pair.page === of && pair.width === wide);
const at = computed(() => Math.max(0, find(page.value, width.value)));
const pair = computed(() => props.view.pairs[at.value]);
const both = computed(() => compares(pair.value));
const shown = computed<Look>(() => (both.value ? look.value : "side"));

/** What became of a page, in a word beside its name. */
function word(of: string): string {
  const found: CapturePair | undefined = props.view.pairs[find(of, width.value)];
  if (!found?.after) return "";
  if (isNew(found)) return t("beforeAfter.new");
  if (!compares(found)) return t("beforeAfter.missed");
  if (!found.changed) return "";
  return found.changed.length ? t("beforeAfter.changes", { count: found.changed.length }) : t("beforeAfter.same");
}

/* ---------- the pictures ---------- */

const pictures = reactive(new Map<string, string>());
/** A picture's name, by its page (a page taken off the list moves the others up): a new one after
 * each capture. */
const nameOf = (index: number, which: "before" | "after"): string => `${props.view.pairs[index].page} ${props.view.pairs[index].width} ${which} ${which === "before" ? (props.view.pairs[index].beforeAt ?? props.view.beforeAt) : props.view.afterAt}`;
const picture = (which: "before" | "after"): string | undefined => pictures.get(nameOf(at.value, which));

watch(
  () => [pair.value.before.size ? nameOf(at.value, "before") : null, pair.value.after?.size ? nameOf(at.value, "after") : null],
  (names) => {
    (["before", "after"] as const).forEach((which, i) => {
      const name = names[i];
      if (!name || pictures.has(name)) return;
      const { card } = props.view;
      api.capturePicture(card, at.value, which).then(
        (data) => data && pictures.set(name, data),
        () => undefined,
      );
    });
  },
  { immediate: true },
);

type Pane = { which: "before" | "after"; side: CaptureSide | null };
const panes = computed<Pane[]>(() => [
  { which: "before", side: pair.value.before },
  { which: "after", side: props.view.taking === "after" || props.view.waiting ? null : pair.value.after },
]);
/** Drawn at most as wide as the page is itself: a phone's isn't blown up. */
const stageStyle = computed(() => ({ maxWidth: width.value < 600 ? `${width.value}px` : undefined }));
/** Drawn from its first frame at the height its picture will have. */
const ratio = (...sizes: ([number, number] | undefined)[]): string | undefined => {
  const known = sizes.filter((size) => !!size);
  return known.length ? `${known[0][0]} / ${Math.max(...known.map((size) => size[1]))}` : undefined;
};
const part = (value: number, of: number): string => `${(value / of) * 100}%`;
function box(region: { x: number; y: number; w: number; h: number }, size: [number, number]): Record<string, string> {
  return { left: part(region.x, size[0]), top: part(region.y, size[1]), width: part(region.w, size[0]), height: part(region.h, size[1]) };
}
/** Everything but the changes, for the veil over them. */
const veil = computed(() => {
  const size = pair.value.after?.size;
  if (!size) return "";
  const holes = (pair.value.changed ?? []).map(({ x, y, w, h }) => `M${x} ${y}h${w}v${h}h${-w}z`).join("");
  return `M0 0H${size[0]}V${size[1]}H0z${holes}`;
});

/** The two panes scroll as one. */
const frames = ref<HTMLElement[]>([]);
function follow(event: Event): void {
  const from = event.target as HTMLElement;
  for (const other of frames.value) if (other !== from && Math.abs(other.scrollTop - from.scrollTop) > 1) other.scrollTop = from.scrollTop;
}

/* ---------- the line between the two ---------- */

const split = ref(50);
const stage = ref<HTMLElement | null>(null);
const grip = ref<HTMLElement | null>(null);
function slideTo(event: PointerEvent): void {
  const place = stage.value?.getBoundingClientRect();
  if (place?.width) split.value = Math.min(100, Math.max(0, ((event.clientX - place.left) / place.width) * 100));
}
function slideFrom(event: PointerEvent): void {
  if (event.button !== 0) return;
  (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
  slideTo(event);
  // The arrows go on with the line from here, not with the next card.
  grip.value?.focus({ preventScroll: true });
}
function slideDrag(event: PointerEvent): void {
  if ((event.currentTarget as HTMLElement).hasPointerCapture(event.pointerId)) slideTo(event);
}
function slideKey(event: KeyboardEvent): void {
  const step = event.key === "ArrowLeft" ? -5 : event.key === "ArrowRight" ? 5 : 0;
  if (!step) return;
  // The call's own arrows go to the next card.
  event.preventDefault();
  event.stopPropagation();
  split.value = Math.min(100, Math.max(0, split.value + step));
}

/* ---------- marks ---------- */

const MARKS_MAX = 5;
const marks = computed(() => props.drawn.get(nameOf(at.value, "after")) ?? []);
/** The one being drawn: where it began, and where it is now. */
const drawing = ref<{ x: number; y: number; w: number; h: number } | null>(null);
let from: { x: number; y: number } | null = null;

/** A point of the picture under the pointer, in its pixels. */
function point(event: PointerEvent): { x: number; y: number } | null {
  const size = pair.value.after?.size;
  const place = (event.currentTarget as HTMLElement).getBoundingClientRect();
  if (!size || !place.width) return null;
  const within = (value: number, most: number): number => Math.min(most, Math.max(0, value));
  return { x: within(((event.clientX - place.left) / place.width) * size[0], size[0]), y: within(((event.clientY - place.top) / place.height) * size[1], size[1]) };
}
function markFrom(event: PointerEvent): void {
  if (event.button !== 0 || marks.value.length >= MARKS_MAX) return;
  from = point(event);
  if (from) (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
}
function markDrag(event: PointerEvent): void {
  const to = from && point(event);
  if (from && to) drawing.value = { x: Math.min(from.x, to.x), y: Math.min(from.y, to.y), w: Math.abs(to.x - from.x), h: Math.abs(to.y - from.y) };
}
const notes = ref<HTMLInputElement[]>([]);
function markEnd(): void {
  const mark = drawing.value;
  from = null;
  drawing.value = null;
  const least = 12 * ((pair.value.after?.size?.[0] ?? width.value) / width.value);
  // A click, or a hand that shook.
  if (!mark || mark.w < least || mark.h < least) return;
  const name = nameOf(at.value, "after");
  props.drawn.set(name, [...marks.value, { ...mark, note: "" }]);
  requestAnimationFrame(() => notes.value[notes.value.length - 1]?.focus({ preventScroll: true }));
}
function unmark(index: number): void {
  props.drawn.set(
    nameOf(at.value, "after"),
    marks.value.filter((_, i) => i !== index),
  );
}

/** A mark's number stays in the picture: at its edge it comes inside. */
function edge(mark: Mark, size: [number, number]): Record<string, boolean> {
  const px = size[0] / width.value;
  return { low: mark.y < 24 * px, in: size[0] - mark.x - mark.w < 12 * px };
}

/* ---------- what is done with it ---------- */

const sending = ref(false);
const error = ref("");

/** Another page, view or width, a note more: its room eases to what it now holds. */
const root = ref<HTMLElement | null>(null);
const holds = computed(() => `${shown.value} ${at.value} ${props.view.taking} ${props.view.waiting} ${props.view.others} ${pair.value.late} ${!!pair.value.after?.size} ${marks.value.length} ${error.value}`);
useGrow(root, holds);
// What had the keyboard went with it: the call's own keys go on.
watch(holds, () => document.activeElement === document.body && root.value?.closest("dialog")?.focus({ preventScroll: true }), { flush: "post" });
watch(at, () => (error.value = ""));

async function send(): Promise<void> {
  const image = picture("after");
  if (!image || !marks.value.length || sending.value) return;
  sending.value = true;
  error.value = "";
  try {
    const { skipped, typed } = await api.captureSend(props.view.card, at.value, await drawMarks(image, marks.value, width.value), notesText(marks.value));
    if (!skipped) emit("sent");
    else error.value = typed ? t(agentKey("beforeAfter.typed", props.agent)) : t("beforeAfter.unsent", { why: skipWhy(skipped, props.agent) });
  } catch (failure) {
    error.value = String(failure);
  } finally {
    sending.value = false;
  }
}

/** Return in a mark's note sends, but for the one that ends a word being composed. */
function noted(event: KeyboardEvent): void {
  if (composing(event)) return;
  event.preventDefault();
  void send();
}

async function openPage(): Promise<void> {
  error.value = "";
  const missed = await api.captureOpen(props.view.card, at.value).catch((failure) => String(failure));
  if (missed) error.value = typeof missed === "string" ? missed : whyText(missed);
}

/** A page that asked to sign in: the user signs in here, in a window of its own, and the pages are
 * taken again once it is closed. */
const signsIn = ref(false);
void api.captureMeans(props.view.path).then(
  (means) => (signsIn.value = means.signsIn),
  () => undefined,
);
const signing = ref(false);
async function signIn(): Promise<void> {
  if (signing.value) return;
  signing.value = true;
  error.value = "";
  const missed = await api.captureSignIn(props.view.path, pair.value.page).catch((failure) => String(failure));
  signing.value = false;
  if (missed) error.value = typeof missed === "string" ? missed : whyText(missed);
  else again();
}

function again(): void {
  // Shown at once: the core's word follows within a second.
  captures.value = captures.value.map((view) => (view.card === props.view.card ? { ...view, waiting: true } : view));
  void api.captureAgain(props.view.card);
}
</script>

<template>
  <div ref="root" class="ba">
    <p v-if="taken" class="line"><AgentMark :agent="agent" :size="13" />{{ t(agentKey(own ? "beforeAfter.own" : "beforeAfter.line", agent), { ago: ago(finishedAt, now) }) }}</p>
    <p v-if="view.others" class="others">{{ t("beforeAfter.others") }}</p>
    <p v-if="pair.late" class="others">{{ t("beforeAfter.late") }}</p>

    <div class="bar">
      <div data-h="seg" class="seg" role="radiogroup" :aria-label="t('beforeAfter.views')">
        <button v-for="each in LOOKS" :key="each" type="button" role="radio" :class="{ on: shown === each }" :aria-checked="shown === each" :disabled="each !== 'side' && !both" @click="look = each">{{ t(`beforeAfter.${each}`) }}</button>
      </div>
      <div data-h="seg" class="seg pages" role="radiogroup" :aria-label="t('beforeAfter.pages')">
        <button v-for="each in pages" :key="each" type="button" role="radio" :class="{ on: page === each }" :aria-checked="page === each" @click="page = each">
          <span class="path">{{ each }}</span><small v-if="word(each)">{{ word(each) }}</small>
        </button>
      </div>
      <span class="sp"></span>
      <div v-if="widths.length > 1" data-h="seg" class="seg" role="radiogroup" :aria-label="t('beforeAfter.width')">
        <button v-for="each in widths" :key="each" type="button" role="radio" :class="{ on: width === each }" :aria-checked="width === each" @click="width = each"><Icon :name="each < 600 ? 'phone' : 'monitor'" :size="11" />{{ each }}</button>
      </div>
    </div>

    <!-- Side by side: each with when it was taken; what changed framed on the later one, where the
         marks are drawn. -->
    <div v-if="shown === 'side'" class="panes">
      <section v-for="pane in panes" :key="pane.which" class="pane">
        <div class="ph">
          <b>{{ t(`beforeAfter.${pane.which}`) }}</b>
          <span v-if="pane.which === 'before'">{{ clock(pair.beforeAt ?? view.beforeAt) }} · {{ t(pair.named ? "beforeAfter.named" : "beforeAfter.atStart") }}</span>
          <span v-else-if="view.afterAt && pane.side">{{ clock(view.afterAt) }} · {{ t("beforeAfter.atEnd") }}</span>
        </div>
        <div ref="frames" class="frame" @scroll.passive="follow">
          <div v-if="pane.side?.size" class="stage" :style="{ ...stageStyle, aspectRatio: ratio(pane.side.size) }">
            <img v-if="picture(pane.which)" :src="picture(pane.which)" :alt="t('beforeAfter.alt', { page, side: t(`beforeAfter.${pane.which}`) })" draggable="false" />
            <p v-else class="none"><Spinner :size="13" /></p>
            <template v-if="pane.which === 'after' && picture('after')">
              <i v-for="(region, i) in pair.changed ?? []" :key="i" class="changed" :style="box(region, pane.side.size)" aria-hidden="true"></i>
              <div :class="['draw', { full: marks.length >= MARKS_MAX }]" @pointerdown="markFrom" @pointermove="markDrag" @pointerup="markEnd" @pointercancel="markEnd">
                <i v-for="(mark, i) in marks" :key="i" :class="['mark', edge(mark, pane.side.size)]" :style="box(mark, pane.side.size)"
                  ><b class="num">{{ i + 1 }}</b></i
                >
                <i v-if="drawing" class="mark" :style="box(drawing, pane.side.size)"></i>
              </div>
            </template>
          </div>
          <div v-else class="none">
            <template v-if="pane.side?.missed">
              <Icon name="info" :size="14" />
              <p>{{ whyText(pane.side.missed) }}</p>
              <button v-if="pane.which === 'after' && pane.side.missed.why === 'signIn' && signsIn" type="button" class="mb" data-h="btn" :disabled="signing" :aria-busy="signing" @click="signIn">
                <Spinner v-if="signing" :size="11" />
                <Icon v-else name="lock" :size="11" />{{ t("beforeAfter.signIn") }}
              </button>
            </template>
            <template v-else-if="view.taking === 'after'">
              <Spinner :size="13" />
              <p>{{ t("beforeAfter.taking") }}</p>
            </template>
            <p v-else-if="view.waiting">{{ t("beforeAfter.waiting") }}</p>
            <p v-else>{{ t("beforeAfter.notTaken") }}</p>
            <button v-if="pane.which === 'after' && !view.waiting && view.taking !== 'after'" type="button" class="mb" data-h="btn" @click="again"><Icon name="restart" :size="11" />{{ t("beforeAfter.again") }}</button>
          </div>
        </div>
      </section>
    </div>

    <!-- One over the other, the earlier one up to the line. -->
    <div v-else-if="shown === 'slide'" class="solo">
      <div class="frame">
        <div ref="stage" class="stage over" :style="{ ...stageStyle, aspectRatio: ratio(pair.before.size, pair.after?.size) }" @mousedown.prevent @pointerdown="slideFrom" @pointermove="slideDrag">
          <p v-if="!picture('after') || !picture('before')" class="none"><Spinner :size="13" /></p>
          <img v-if="picture('after')" :src="picture('after')" :alt="t('beforeAfter.alt', { page, side: t('beforeAfter.after') })" draggable="false" />
          <img v-if="picture('before')" class="first" :src="picture('before')" :alt="t('beforeAfter.alt', { page, side: t('beforeAfter.before') })" :style="{ clipPath: `inset(0 ${100 - split}% 0 0)` }" draggable="false" />
          <div class="split" :style="{ left: `${split}%` }">
            <i ref="grip" class="grip" role="slider" tabindex="0" :aria-label="t('beforeAfter.handle')" aria-valuemin="0" aria-valuemax="100" :aria-valuenow="Math.round(split)" @keydown="slideKey"></i>
          </div>
        </div>
      </div>
      <span class="tag">{{ t("beforeAfter.before") }}</span>
      <span class="tag right">{{ t("beforeAfter.after") }}</span>
    </div>

    <!-- The later one, all but its changes dimmed. -->
    <div v-else class="solo">
      <div class="frame">
        <div class="stage" :style="{ ...stageStyle, aspectRatio: ratio(pair.after?.size) }">
          <p v-if="!picture('after')" class="none"><Spinner :size="13" /></p>
          <img v-else :src="picture('after')" :alt="t('beforeAfter.alt', { page, side: t('beforeAfter.after') })" draggable="false" />
          <template v-if="pair.after?.size && picture('after')">
            <svg class="veil" :viewBox="`0 0 ${pair.after.size[0]} ${pair.after.size[1]}`" aria-hidden="true"><path :d="veil" fill-rule="evenodd" /></svg>
            <i v-for="(region, i) in pair.changed ?? []" :key="i" class="changed" :style="box(region, pair.after.size)" aria-hidden="true"></i>
          </template>
        </div>
      </div>
      <p v-if="pair.changed && !pair.changed.length" class="unchanged">{{ t("beforeAfter.noChange") }}</p>
    </div>

    <template v-if="shown === 'side' && pair.after?.size">
      <p v-if="!marks.length" class="hint">{{ t("beforeAfter.markHint") }}</p>
      <div v-for="(mark, i) in marks" :key="i" class="note" data-h="field">
        <b class="num">{{ i + 1 }}</b>
        <input
          ref="notes"
          v-model="mark.note"
          type="text"
          maxlength="500"
          spellcheck="false"
          autocomplete="off"
          :placeholder="t('beforeAfter.notePlaceholder')"
          :aria-label="t('beforeAfter.noteLabel', { count: i + 1 })"
          @keydown.enter="noted"
        />
        <button type="button" class="off" data-h="btn" data-quiet :aria-label="t('beforeAfter.unmark', { count: i + 1 })" :title="t('beforeAfter.unmark', { count: i + 1 })" @click="unmark(i)"><Icon name="close" :size="11" /></button>
      </div>
    </template>

    <div class="facts">
      <button v-if="shown === 'side'" type="button" :class="['mb', agent]" data-h="btn" :data-tone="agent" :disabled="!marks.length || !picture('after') || sending" :aria-busy="sending" @click="send">
        <Spinner v-if="sending" :size="11" />
        <AgentMark v-else :agent="agent" :size="11" />{{ t(agentKey("beforeAfter.send", agent)) }}
      </button>
      <button v-else type="button" class="mb" data-h="btn" @click="look = 'side'"><Icon name="pencil" :size="11" />{{ t("beforeAfter.mark") }}</button>
      <button type="button" class="mb" data-h="btn" @click="openPage"><Icon name="external" :size="11" />{{ t("beforeAfter.open") }}</button>
      <button type="button" class="mb" data-h="btn" :disabled="!canShowChanges" @click="emit('changes')"><Icon name="source-control" :size="11" />{{ t("overview.call.changes") }}</button>
      <span class="sp"></span>
      <button type="button" class="mb rn" data-h="btn" data-tone="run" :title="t('beforeAfter.doneTitle')" :disabled="!canFinish || busy" :aria-busy="busy" @click="emit('finish')">
        <Spinner v-if="busy" :size="11" />
        <Icon v-else name="check" :size="11" />{{ t("beforeAfter.done") }}
      </button>
    </div>
    <p v-if="error" class="ferr" role="alert">{{ error }}</p>
  </div>
</template>

<style scoped>
.ba {
  --mark: #f08a3c;
  flex: 0 0 auto;
  display: flex;
  flex-direction: column;
  gap: 12px;
}

/* On its way to a new height (useGrow): what it holds stands, cut by it. */
.ba[data-growing] {
  overflow: hidden;
}

.ba > * {
  flex-shrink: 0;
}

.line {
  margin: 0;
  display: flex;
  align-items: center;
  gap: 8px;
  color: var(--fl-files);
}

.others {
  margin: -6px 0 0;
  font-size: 12px;
  color: var(--warn-text);
}

.bar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
}

.sp {
  flex: 1 1 auto;
}

/* Under every rule of the app: the browser's own ground and edge taken off the kit's elements
   (window/dialog.css). */
@layer hud-reset {
  button[data-h],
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
  display: inline-flex;
  align-items: center;
  gap: 6px;
  color: var(--text-muted);
}

.seg > button:hover:not(.on, :disabled) {
  color: var(--text);
}

.seg > button.on {
  color: var(--text-strong);
}

.seg > button:disabled {
  opacity: 0.45;
}

.pages {
  flex-shrink: 1;
  min-width: 0;
}

.pages > button {
  min-width: 0;
}

.path {
  min-width: 0;
  max-width: 150px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.pages small {
  flex-shrink: 0;
  font-size: 11px;
  color: var(--text-subtle);
}

/* ---------- the pictures ---------- */

.panes {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 12px;
}

.pane {
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.ph {
  display: flex;
  align-items: baseline;
  gap: 8px;
  font-size: 12px;
  color: var(--fl-label);
}

.ph b {
  font-size: 12.5px;
  font-weight: 600;
  color: var(--fl-ink);
}

.frame {
  flex: 1 1 auto;
  display: flex;
  flex-direction: column;
  min-height: 160px;
  max-height: clamp(180px, calc(100vh - var(--call-top, 84px) - 340px), 600px);
  padding: 5px;
  overflow: hidden auto;
  overscroll-behavior: contain;
  border: 1px solid var(--fl-line);
  background: #000;
}

/* No picture in it: nothing to stand on black, and its button's plate shows (the kit's, under the page). */
.frame:has(> .none) {
  background: transparent;
}

.stage {
  position: relative;
  flex-shrink: 0;
  width: 100%;
  margin: 0 auto;
}

.stage img {
  display: block;
  width: 100%;
  -webkit-user-drag: none;
}

.none {
  flex: 1 1 auto;
  min-height: 170px;
  margin: 0;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 8px;
  padding: 0 24px;
  text-align: center;
  color: var(--fl-files);
}

.none p {
  margin: 0;
  overflow-wrap: anywhere;
}

/* What changed, framed a little outside it. */
.changed {
  position: absolute;
  box-sizing: content-box;
  margin: -5px;
  padding: 3px;
  border: 2px solid #22a35a;
  border-radius: 9px;
  pointer-events: none;
}

.draw {
  position: absolute;
  inset: 0;
  overflow: hidden;
  cursor: crosshair;
  touch-action: none;
}

.draw.full {
  cursor: default;
}

.mark {
  position: absolute;
  border: 2px solid var(--mark);
  border-radius: 50%;
  pointer-events: none;
}

.num {
  flex-shrink: 0;
  width: 17px;
  height: 17px;
  display: grid;
  place-items: center;
  border-radius: 50%;
  background: var(--mark);
  color: #101216;
  font: 600 10.5px / 1 var(--font);
}

.mark .num {
  position: absolute;
  top: -9px;
  right: -4px;
}

.mark.low .num {
  top: 2px;
}

.mark.in .num {
  right: 2px;
}

/* One over the other. */
.solo {
  position: relative;
}

.over {
  cursor: ew-resize;
  touch-action: pan-y;
}

.over .first {
  position: absolute;
  top: 0;
  left: 0;
}

.split {
  position: absolute;
  inset: 0 auto;
  width: 2px;
  margin-left: -1px;
  background: var(--mark);
}

.grip {
  position: sticky;
  top: calc(50% - 8px);
  display: block;
  width: 16px;
  height: 16px;
  margin-left: -7px;
  border: 2px solid #fff;
  border-radius: 50%;
  background: var(--mark);
  outline: none;
}

.grip:focus-visible {
  box-shadow: 0 0 0 3px rgba(240, 138, 60, 0.45);
}

.tag {
  position: absolute;
  bottom: 14px;
  left: 14px;
  padding: 3px 8px;
  background: #101216;
  color: #e6e8eb;
  font-size: 12px;
  line-height: 1.3;
  pointer-events: none;
}

.tag.right {
  right: 14px;
  left: auto;
}

.veil {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  fill: rgba(8, 9, 12, 0.72);
  pointer-events: none;
}

.unchanged {
  position: absolute;
  inset: 0;
  margin: 0;
  display: grid;
  place-items: center;
  font-size: 13px;
  color: #e6e8eb;
  pointer-events: none;
}

.stage > .none {
  position: absolute;
  inset: 0;
}

/* ---------- the notes and the buttons ---------- */

.hint {
  margin: 0;
  font-size: 12px;
  color: var(--fl-label);
}

.note {
  display: flex;
  align-items: center;
  gap: 9px;
  min-height: 32px;
  padding: 0 6px 0 9px;
}

.note + .note {
  margin-top: -6px;
}

.note input {
  flex: 1 1 auto;
  min-width: 0;
  height: 30px;
  padding: 0;
  border: 0;
  outline: none;
  background: transparent;
  color: var(--fl-ink);
  font: inherit;
  font-size: 12.5px;
}

.off {
  width: 22px;
  height: 22px;
  display: grid;
  place-items: center;
  padding: 0;
  color: var(--fl-ib);
}

.facts {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
}

.mb {
  height: 24px;
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding: 0 9px;
  color: var(--fl-ink);
  font: inherit;
  font-size: 12px;
  white-space: nowrap;
}

.mb.claude {
  color: var(--claude-text);
}

.mb.codex {
  color: var(--codex-text);
}

.mb.antigravity {
  color: var(--antigravity-text);
}

.mb.rn {
  color: var(--run-text);
}

.mb:disabled {
  opacity: 0.45;
}

.ferr {
  margin: 0;
  font-size: 12px;
  color: var(--crash-text);
}
</style>
