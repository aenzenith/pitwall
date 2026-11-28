import { inject, type InjectionKey } from "vue";

/**
 * Where a popup that leaves its component goes: `<body>` unless a page says otherwise. A modal
 * `<dialog>` lives in the browser's top layer, so whatever is teleported to `<body>` draws behind
 * it and takes no click; a dialog that hosts a view with popups (the Overview's call, a chat)
 * provides an element inside itself here, and they land there instead.
 */
export const teleportTarget: InjectionKey<() => HTMLElement | null> = Symbol("teleportTarget");

/** The target for `<Teleport :to>`: the provided element once it is there, else `"body"`. */
export function useTeleportTarget(): () => HTMLElement | string {
  const provided = inject(teleportTarget, null);
  return () => provided?.() ?? "body";
}
