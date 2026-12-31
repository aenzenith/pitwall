<script setup lang="ts">
/**
 * What it holds opens and shuts by easing its height, never jumping (the user's word, 16 Nov: the
 * chat's rows "pat diye" changed height). Opening, it eases toward what it holds as that grows
 * (a diff drawn a moment after it came), so it never jumps at the end. Its box has no padding of
 * its own, so it eases down to nothing; put the padding on what it holds. At once under reduced
 * motion. `keep`: shut, what it holds is hidden, not dropped (what was typed in it stays).
 * `fit`: it is a flex column that may be given less height than what it holds, which scrolls
 * inside; what it holds then follows the ease, so the ease doesn't follow what it holds.
 * `instant`: it comes and goes at once, as under reduced motion (a view coming up whose rows stand
 * where they are).
 * `fade`: what it holds fades with the ease, in a moment after its room begins to open and out before
 * it is shut (a line of words, which a clipped height alone would cut across).
 */
const props = defineProps<{ show: boolean; keep?: boolean; fit?: boolean; instant?: boolean; fade?: boolean }>();

const EASE = "height 0.2s cubic-bezier(0.2, 0, 0, 1)";
const FADE_IN = "opacity 0.2s linear 0.06s";
const FADE_OUT = "opacity 0.12s linear";

type Run = { done: () => void; opening: boolean; timer: ReturnType<typeof setTimeout>; end: (event: TransitionEvent) => void; watcher: ResizeObserver | null };
const runs = new WeakMap<HTMLElement, Run>();

function finish(box: HTMLElement): void {
  const run = runs.get(box);
  if (!run) return;
  runs.delete(box);
  clearTimeout(run.timer);
  box.removeEventListener("transitionend", run.end);
  run.watcher?.disconnect();
  run.done();
}

function ease(box: HTMLElement, from: number, to: number, done: () => void, inner: HTMLElement | null): void {
  if (from === to || props.instant || matchMedia("(prefers-reduced-motion: reduce)").matches) {
    done();
    return;
  }
  box.style.overflow = "hidden";
  box.style.height = `${from}px`;
  const opening = to > from;
  if (props.fade && opening) box.style.opacity = "0";
  void box.offsetHeight;
  box.style.transition = props.fade ? `${EASE}, ${opening ? FADE_IN : FADE_OUT}` : EASE;
  box.style.height = `${to}px`;
  if (props.fade) box.style.opacity = opening ? "1" : "0";
  // The last to end: an opening's fade, else the height.
  const last = props.fade && opening ? "opacity" : "height";
  const end = (event: TransitionEvent): void => {
    if (event.target === box && event.propertyName === last) finish(box);
  };
  // What it holds grew or shrank on the way: the height eases on toward it.
  const watcher = inner
    ? new ResizeObserver(() => {
        const now = inner.offsetHeight;
        if (`${now}px` !== box.style.height) box.style.height = `${now}px`;
      })
    : null;
  watcher?.observe(inner!);
  // Done all the same should no end come (a box hidden on the way); a new target restarts the
  // ease, so the fallback allows for one.
  runs.set(box, { done, opening, end, watcher, timer: setTimeout(() => finish(box), 450) });
  box.addEventListener("transitionend", end);
}

function enter(el: Element, done: () => void): void {
  const box = el as HTMLElement;
  // A box that comes with its `v-if` is entered twice, by it and by its `v-show`: the second goes on
  // with the first's ease, which it ends. Measured again, a `fit` box's content would have shrunk
  // with the box to nothing, and it would open at once.
  const run = runs.get(box);
  if (run?.opening) {
    run.done = done;
    return;
  }
  const inner = box.firstElementChild as HTMLElement | null;
  ease(box, 0, inner?.offsetHeight ?? box.scrollHeight, done, props.fit ? null : inner);
}

function leave(el: Element, done: () => void): void {
  const box = el as HTMLElement;
  ease(box, box.offsetHeight, 0, done, null);
}

function settle(el: Element): void {
  const box = el as HTMLElement;
  finish(box);
  box.style.height = "";
  box.style.overflow = "";
  box.style.transition = "";
  box.style.opacity = "";
}
</script>

<template>
  <Transition :css="false" @enter="enter" @after-enter="settle" @enter-cancelled="settle" @leave="leave" @after-leave="settle" @leave-cancelled="settle">
    <div v-if="keep || show" v-show="!keep || show" :class="['collapse', { fit }]" :data-hfade="fade ? '' : undefined"><div class="held"><slot /></div></div>
  </Transition>
</template>

<style scoped>
/* Its children's margins stay inside what it holds, eased or not. */
.held {
  display: flow-root;
}

.fit,
.fit > .held {
  display: flex;
  flex-direction: column;
  min-height: 0;
}
</style>
