import { computed, ref, watchEffect } from "vue";

import { snapshot } from "./store";
import type { Ground, Look, Theme } from "./types";

/**
 * How the app is drawn. Settings › Appearance picks it (`settings.theme`): as the system is, dark, or
 * light. The page's root carries the answer as `data-theme`, which picks the token set
 * (styles/tokens.css); what draws by itself (a terminal, a canvas) reads `resolvedTheme`.
 */
export type ResolvedTheme = "dark" | "light";

/** What is drawn for a dark ground and stays so in the light theme (styles/tokens.css): a picture
 * shown large, a badge laid on a picture. The Overview and the Fuel page are not: they have a day. */
export const NIGHT = "night";

const systemQuery = typeof window.matchMedia === "function" ? window.matchMedia("(prefers-color-scheme: light)") : null;
/** The system's own appearance, followed while it changes. */
const systemLight = ref(systemQuery?.matches ?? false);
systemQuery?.addEventListener("change", (event) => (systemLight.value = event.matches));

/** `theme` as it is drawn. A core that sends none yet, or anything unknown, follows the system. */
export function resolveTheme(theme: Theme | undefined, light: boolean): ResolvedTheme {
  if (theme === "dark" || theme === "light") return theme;
  return light ? "light" : "dark";
}

/** The theme in use. Before the first snapshot arrives it is the system's. */
export const resolvedTheme = computed<ResolvedTheme>(() => resolveTheme(snapshot.value?.settings.theme, systemLight.value));

/** The theme `element` is drawn in: dark inside a night, whatever the app's is. */
export function themeAt(element: Element | null): ResolvedTheme {
  return element?.closest(`.${NIGHT}`) ? "dark" : resolvedTheme.value;
}

/** Keeps the page's root on the theme in use, from now on (main.ts, once for each surface). */
export function followTheme(): void {
  watchEffect(() => (document.documentElement.dataset.theme = resolvedTheme.value));
}

/** `ground` as it is drawn: anything unknown, or none from an older core, is the road in motion. */
export function resolveGround(ground: Ground | undefined): Ground {
  return ground === "frozen" || ground === "plain" ? ground : "scene";
}

/** `look` as it is drawn: anything unknown, or none from an older core, is the full picture. */
export function resolveLook(look: Look | undefined): Look {
  return look === "performance" ? look : "quality";
}

/**
 * How the windows are drawn, Settings › Appearance's Görsel kip and the first run's last step: the
 * full picture, or Performans, the same picture drawn lighter. The page's root carries it as
 * `data-look` (every surface), which the HUD kit (lib/hud/kit) and the road (NightGround) read.
 */
export const look = computed<Look>(() => resolveLook(snapshot.value?.settings.look));

/** Keeps the page's root on the look in use (`data-look`), from now on (main.ts, every surface). */
export function followLook(): void {
  watchEffect(() => (document.documentElement.dataset.look = look.value));
}

/** The ground drawn for `ground` in `look`: Performans never keeps the road moving, so its scene
 * stands as Donmuş's still frame; Donmuş and Sade stay as they are. */
export function groundIn(ground: Ground | undefined, look: Look | undefined): Ground {
  const drawn = resolveGround(ground);
  return drawn === "scene" && resolveLook(look) === "performance" ? "frozen" : drawn;
}

/**
 * What the main window stands on (window/night/NightGround), Settings › Appearance's Zemin: the road
 * in motion, a still frame of it, or a plain night; never in motion while the look is Performans.
 * The dark theme's only: the light one always stands on its own plain ground, and the Overview
 * draws the day's road over it.
 */
export const ground = computed<Ground>(() => groundIn(snapshot.value?.settings.ground, snapshot.value?.settings.look));

/** Keeps the main window's root on the ground in use (`data-ground`), from now on (main.ts). */
export function followGround(): void {
  watchEffect(() => (document.documentElement.dataset.ground = ground.value));
}
