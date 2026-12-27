// A picture of a chat shown large, as Sohbet's in the terminal panel are (board/ImageLightbox): it
// grows out of the message's own small one, and ← → step through every picture of the pane it was
// clicked in. What it shows is the page's memory alone.
import { shallowRef } from "vue";

import type { Shot } from "../cardImages";

export interface Light {
  shots: Shot[];
  start: number;
  /** The small picture of `n`, while it is still drawn. */
  thumb: (n: number) => HTMLElement | null;
}
export const light = shallowRef<Light | null>(null);

/** Shows `small` large, with the others drawn in its pane (`data-shots`), in their order. */
export function showLarge(small: HTMLImageElement): void {
  const all = [...(small.closest("[data-shots]")?.querySelectorAll<HTMLImageElement>("img[data-shot]") ?? [])];
  const list = all.includes(small) ? all : [small];
  light.value = {
    shots: list.map((each, at) => ({ n: at + 1, src: each.src })),
    start: list.indexOf(small) + 1,
    thumb: (n) => (list[n - 1]?.isConnected ? list[n - 1] : null),
  };
}
