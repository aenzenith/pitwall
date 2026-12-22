// Antigravity's models, as its own CLI lists them (`agy models`, through the core's
// `antigravity_models`): no list of them is written into Pitwall. Read the first time a picker
// shows them, held while the window runs (the core holds its reading an hour), read again on the
// next picker that asks half a minute after a refusal. Its slugs and names are `agy`'s own words, shown as they come.

import { ref } from "vue";
import { api } from "./store";

export type AgyModel = { slug: string; name: string };

/** Where the reading stands: not asked yet, under way, read, or refused. */
export const agyModels = ref<{ state: "idle" | "reading" | "read" | "failed"; list: AgyModel[] }>({ state: "idle", list: [] });

/** Asks the core for the list, once at a time; a list already read is kept unless `again`. */
export function readAgyModels(again = false): void {
  const now = agyModels.value.state;
  if (now === "reading" || (now === "read" && !again)) return;
  agyModels.value = { state: "reading", list: agyModels.value.list };
  api
    .antigravityModels()
    .then((pairs) => (agyModels.value = { state: "read", list: pairs.map(([slug, name]) => ({ slug, name })) }))
    .catch(() => {
      failedAt = Date.now();
      agyModels.value = { state: "failed", list: [] };
    });
}

/** When the last reading was refused: a picker asks again only half a minute after it. */
let failedAt = 0;
const RETRY_MS = 30_000;

/** The slugs offered: the list's, read when first asked for. */
export function agyModelSlugs(): string[] {
  // Asked after the render that wanted it, never inside it.
  const { state } = agyModels.value;
  if (state === "idle" || (state === "failed" && Date.now() - failedAt > RETRY_MS)) queueMicrotask(() => readAgyModels());
  return agyModels.value.list.map((model) => model.slug);
}

/** A model's name as `agy` gives it; a slug the list doesn't hold (yet) shows as itself. */
export function agyModelName(slug: string): string {
  return agyModels.value.list.find((model) => model.slug === slug)?.name ?? slug;
}
