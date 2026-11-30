// How far the docked terminal panel lies over the page (lib/panel: `panelOver`), written as
// `--panel-over` onto the few elements that make room for it (`v-panel-room`): a list's scroll room
// at its end, a page's body whose sheets end above the panel. Each takes it as the panel slides or is
// dragged, frame by frame, as before.
//
// It used to be set on the page's root and inherited by everything under it: each frame of a slide
// then restyled the whole page (every row of every list) for the few elements that read it, which
// in WebKit cost the slide most of its frames. The property is registered as not inherited
// (styles/night.css: `@property --panel-over`), so only the elements that hold it restyle; a
// scrollbar track that reads it takes it from its element (`--panel-over: inherit`).

import { watch, type Directive } from "vue";

import { panelOver } from "./panel";

const rooms = new Set<HTMLElement>();
let value = `${panelOver.value}px`;

function write(el: HTMLElement): void {
  el.style.setProperty("--panel-over", value);
}

// At once, in the same frame as the panel's new height (its ResizeObserver), as the page's root
// took it before.
watch(
  panelOver,
  (over) => {
    value = `${over}px`;
    for (const el of rooms) write(el);
  },
  { flush: "sync" },
);

/** `v-panel-room` on an element whose CSS reads `var(--panel-over)`. */
export const vPanelRoom: Directive<HTMLElement> = {
  mounted(el) {
    rooms.add(el);
    write(el);
  },
  unmounted(el) {
    rooms.delete(el);
  },
};
