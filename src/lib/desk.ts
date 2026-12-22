// What a Linux desktop lets Pitwall do (desk.rs), for Settings and the first run: whether a window
// can stay on every workspace, and how the global shortcuts go under Wayland, where the desktop
// gives their keys. Nothing is asked elsewhere.
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { onBeforeUnmount, onMounted, ref } from "vue";

import { shortcutLabel } from "./format";
import { isLinux } from "./platform";
import { api } from "./store";
import type { DeskView } from "./types";

/** A shortcut by the name the desktop's portal knows it by (shortcuts/portal.rs). */
export type PortalShortcut = "quick-switcher" | "mini-tower" | "open-waiting";

export const desk = ref<DeskView | null>(null);

/** Keeps `desk` as the core has it while the component is up. */
export function useDesk(): void {
  if (!isLinux) return;
  let unlisten: UnlistenFn | null = null;
  let gone = false;
  const load = async (): Promise<void> => {
    desk.value = await api.deskView().catch(() => null);
  };
  onMounted(async () => {
    void load();
    const stop = await listen("desk", () => void load());
    if (gone) stop();
    else unlisten = stop;
  });
  onBeforeUnmount(() => {
    gone = true;
    unlisten?.();
  });
}

/** The desktop gives the keys: Pitwall records none. */
export function deskGivesKeys(): boolean {
  return !!desk.value?.shortcuts?.portal;
}

/** The keys a shortcut has: those the desktop gave it (empty: it gave none), else Pitwall's own. */
export function shortcutShown(id: PortalShortcut, own: string): string {
  return desk.value?.shortcuts?.keys[id] ?? shortcutLabel(own);
}
