import { createApp, watchEffect } from "vue";
import { getCurrentWindow } from "@tauri-apps/api/window";

import "@fontsource-variable/geist";
import "@fontsource-variable/geist-mono";
import "./styles/tokens.css";
import "./styles/night.css";
import "./styles/hud.css";

import { freeAnimations } from "./lib/animationsFreed";
import { followGlass } from "./lib/glass";
import { holdWhileWindowMoves } from "./lib/holding";
import { mountBare } from "./lib/hud/bare";
import { language, spoken } from "./lib/i18n";
import { isWindows, platform } from "./lib/platform";
import { connect, visible } from "./lib/store";
import { followGround, followLook, followTheme } from "./lib/theme";

// Every window loads the same page; the window label picks the surface, and only that surface's
// code is loaded (each one a chunk of its own: the popover never carries the main window's pages,
// the terminals or the editor).
const label = getCurrentWindow().label;

document.documentElement.dataset.surface = label;

// WebKit keeps every animation it handed the page, and its element: let go once over.
freeAnimations();

// mac | windows | linux: the styles that differ by system (title bar room, scrollbars, a
// borderless window's ground) branch on it.
document.documentElement.dataset.platform = platform;

// data-opaque: a window whose see-through parts would be black.
followGlass();

// dark | light: the token set every surface is drawn with (tokens.css), from Settings › Appearance
// or the system, and again whenever either changes.
followTheme();

// quality | performance: how every surface is drawn (lib/hud/kit, window/night/NightGround,
// styles/hud.css), from Settings › Appearance, and again whenever it changes.
followLook();

// scene | frozen | plain: what the main window stands on in the dark theme (styles/night.css,
// window/night/NightGround).
if (label === "main") followGround();

// WebView2 answers browser keys a desktop app doesn't have: reload, print, find, save, view
// source, caret browsing. Keys the page uses itself (the switcher's Ctrl+P, a terminal's Ctrl+R)
// are handled before this sees them, or prevented again here harmlessly.
const BROWSER_KEYS = new Set(["KeyR", "KeyP", "KeyF", "KeyG", "KeyS", "KeyU", "KeyJ", "KeyH", "KeyO"]);
if (isWindows) {
  window.addEventListener("keydown", (event) => {
    const browserKey =
      event.key === "F5" ||
      event.key === "F7" ||
      event.key === "BrowserBack" ||
      event.key === "BrowserForward" ||
      (event.altKey && (event.key === "ArrowLeft" || event.key === "ArrowRight") && !event.ctrlKey) ||
      (event.ctrlKey && !event.altKey && BROWSER_KEYS.has(event.code));
    if (browserKey) event.preventDefault();
  });
}

// A window dragged by its bar selects no text on the way, nor after it while the page still thinks
// the button is down.
holdWhileWindowMoves();

// Screen readers, hyphenation and `text-transform` (the Turkish İ) follow the page language.
watchEffect(() => (document.documentElement.lang = language.value));

// Off screen, every CSS animation stands still and no transition starts (tokens.css: html.paused).
watchEffect(() => document.documentElement.classList.toggle("paused", !visible.value));

// No browser context menu but a text field's (Paste…) and selected text's in selectable output
// (Copy, Look Up; a right-click on a word selects it first). So never Reload, which WebKit offers
// wherever nothing is selected, nor a link's Open and Download.
document.addEventListener("contextmenu", (event) => {
  const target = event.target instanceof Element ? event.target : null;
  const field = target?.closest("input, textarea, [contenteditable]:not([contenteditable='false'])");
  const selected = !!target?.closest(".selectable") && !target.closest("a") && !(getSelection()?.isCollapsed ?? true);
  if (!field && !selected) event.preventDefault();
});
const surfaces = {
  popover: () => import("./popover/Popover.vue"),
  switcher: () => import("./switcher/Switcher.vue"),
  tower: () => import("./tower/Tower.vue"),
  terminals: () => import("./terminals/TerminalsApp.vue"),
  canvas: () => import("./canvas/CanvasApp.vue"),
} as const;
const surface = surfaces[label as keyof typeof surfaces] ?? (() => import("./window/WindowApp.vue"));

// The popover, the quick switcher, the terminals' window and the canvases' draw the HUD kit on a canvas of their own
// (no road): made before their page mounts, so its first show finds the light ready (lib/hud/bare).
if (label === "popover" || label === "switcher" || label === "terminals" || label === "canvas") mountBare(label === "terminals" || label === "canvas");

// The state is asked for while the surface's code comes in, and the page mounts once both are in
// and the language the state names is read, so its first frame speaks it. A state that is slow
// to come holds it a moment at most; the page then starts in English and turns when it comes.
const told = Promise.race([connect().then(spoken), new Promise<void>((done) => window.setTimeout(done, 400))]).catch(
  () => undefined,
);
void Promise.all([surface(), told]).then(([module]) => createApp(module.default).mount("#app"));
