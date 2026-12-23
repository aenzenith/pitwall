// Tauri's `invoke`, and what the window the canvases stand in adds to it. A page nobody read runs in
// a frame of that window: so its commands show a word this page asked for before it opened any
// canvas, when no frame could (canvas.rs, `pass`). Every command of Pitwall's goes through here.

import { invoke as call, type InvokeArgs } from "@tauri-apps/api/core";

import { isWindows } from "./platform";

/** The window the canvases stand in (canvas.rs: `HOST`): Pitwall's own, but on Windows one of theirs.
 * Asked as it is needed: this module is read before lib/platform, which comes back to it. */
export function canvasHost(): "canvas" | "main" {
  return isWindows ? "canvas" : "main";
}

let word: Promise<string> | null = null;

export function invoke<T>(command: string, args?: InvokeArgs): Promise<T> {
  // main.ts names the window on the page before anything is asked.
  const surface = typeof document === "undefined" ? undefined : document.documentElement.dataset.surface;
  if (!surface || surface !== canvasHost()) return call<T>(command, args);
  word ??= call<string>("canvas_pass");
  return word.then((pass) => call<T>(command, args, { headers: { "pitwall-pass": pass } }));
}
