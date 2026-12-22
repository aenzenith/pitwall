// Tauri's `invoke`, and what the canvases' window adds to it. A page nobody read runs in a frame of
// that window, and on Windows Tauri's own key is in the frame too: so its commands show a word this
// page asked for before it opened any canvas, when no frame could (canvas.rs, `pass`).

import { invoke as call, type InvokeArgs } from "@tauri-apps/api/core";

let word: Promise<string> | null = null;

export function invoke<T>(command: string, args?: InvokeArgs): Promise<T> {
  // main.ts names the window on the page before anything is asked.
  if (typeof document === "undefined" || document.documentElement.dataset.surface !== "canvas") return call<T>(command, args);
  word ??= call<string>("canvas_pass");
  return word.then((pass) => call<T>(command, args, { headers: { "pitwall-pass": pass } }));
}
