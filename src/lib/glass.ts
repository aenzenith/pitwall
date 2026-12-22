// Whether a see-through window shows what is behind it. Always on macOS and Windows; on Linux only
// where the desktop composites its windows (an X11 desktop may not: what is see-through is black
// there), and only the quick switcher's window is made see-through at all (windows.rs). The core
// says so as that window is made (`__PITWALL_GLASS__`, which no other page has) and again whenever
// that changes (`glass`), heard there alone: an event sent to one window reaches every `listen`.
// A page that isn't is marked `<html data-opaque>`: it paints its window whole, its corners square.
import { listen } from "@tauri-apps/api/event";
import { ref, watchEffect } from "vue";

import { isLinux } from "./platform";

const told = (globalThis as { __PITWALL_GLASS__?: boolean }).__PITWALL_GLASS__;

export const glass = ref(!isLinux || told === true);

/** Marks the page and follows the desktop; each window calls it once, before it draws. */
export function followGlass(): void {
  watchEffect(() => document.documentElement.toggleAttribute("data-opaque", !glass.value));
  if (isLinux && told !== undefined) void listen<boolean>("glass", ({ payload }) => (glass.value = payload));
}
