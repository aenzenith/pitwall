<script setup lang="ts">
// A small pane lifted over the page beside what asked for it: the box's menus and pickers, the
// user's status. A press outside or Esc lets it go; it keeps inside the window.
import { inject, nextTick, onBeforeUnmount, onMounted, provide, ref } from "vue";

import { lift, liftAttr } from "../../lib/hud/lift";
import { composing } from "../../lib/platform";

const props = withDefaults(defineProps<{ anchor: HTMLElement | null; w: number; label: string; up?: boolean; end?: boolean; /** Keeps the keyboard where it is (the names under `@`). */ quiet?: boolean }>(), { up: false, end: false, quiet: false });
const emit = defineEmits<{ close: [] }>();

/* One opened from within another (the status' emojis) lies a layer over it: the kit cuts what is under
   a root out of the lower ones alone, and two of one layer show through each other. */
const layer = inject<number>("gpop", 89) + 1;
provide("gpop", layer);

const pop = ref<HTMLElement | null>(null);
const place = ref<Record<string, string>>({ width: `${props.w}px`, left: "0px", top: "0px", visibility: "hidden" });

function lay(): void {
  const box = props.anchor?.getBoundingClientRect();
  const tall = pop.value?.offsetHeight ?? 0;
  if (!box) return;
  const w = Math.min(props.w, innerWidth - 16);
  const left = Math.max(8, Math.min(props.end ? box.right - w : box.left, innerWidth - w - 8));
  const above = box.top - 6 - tall;
  const under = box.bottom + 6;
  const up = props.up ? above >= 8 || under + tall > innerHeight - 8 : under + tall > innerHeight - 8 && above >= 8;
  place.value = up ? { width: `${w}px`, left: `${left}px`, bottom: `${Math.round(innerHeight - box.top + 6)}px`, maxHeight: `${Math.max(120, box.top - 14)}px` } : { width: `${w}px`, left: `${left}px`, top: `${Math.round(under)}px`, maxHeight: `${Math.max(120, innerHeight - under - 8)}px` };
}

function onDown(event: PointerEvent): void {
  const target = event.target as Element | null;
  if (!target || pop.value?.contains(target) || props.anchor?.contains(target)) return;
  // A menu of its own, lifted over it (a kit select's list), is its own ground too.
  if (target.closest("[data-hroot='menu']")) return;
  emit("close");
}

function onKey(event: KeyboardEvent): void {
  if (composing(event) || event.key !== "Escape" || event.defaultPrevented) return;
  event.preventDefault();
  event.stopPropagation();
  emit("close");
}

let size: ResizeObserver | null = null;
onMounted(async () => {
  await nextTick();
  lift(pop.value);
  lay();
  if (!props.quiet) (pop.value?.querySelector<HTMLElement>("[data-first]") ?? pop.value)?.focus({ preventScroll: true });
  size = new ResizeObserver(lay);
  if (pop.value) size.observe(pop.value);
  document.addEventListener("pointerdown", onDown, true);
  window.addEventListener("keydown", onKey, true);
  window.addEventListener("resize", lay);
});
onBeforeUnmount(() => {
  size?.disconnect();
  document.removeEventListener("pointerdown", onDown, true);
  window.removeEventListener("keydown", onKey, true);
  window.removeEventListener("resize", lay);
});
</script>

<template>
  <div ref="pop" :popover="liftAttr" class="gpop" tabindex="-1" data-hroot="menu" :data-z="layer" data-h="pane" data-cut="6 6 6 6" role="dialog" :aria-label="label" :style="place"><slot /></div>
</template>

<style scoped>
.gpop {
  position: fixed;
  inset: auto;
  margin: 0;
  border: 0;
  padding: 6px;
  display: flex;
  flex-direction: column;
  background: transparent;
  color: var(--text);
  overflow: visible;
  outline: none;
}
.gpop:not(:popover-open)[popover] {
  display: none;
}
</style>
