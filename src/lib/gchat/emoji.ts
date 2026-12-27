// The emojis of the picker: the standard ones with their names in the app's language (made by
// tools/emoji from Unicode's and CLDR's own lists, read as the picker first opens) and those used
// lately, in the page's memory alone.
import { ref, shallowRef } from "vue";

import { fold } from "../fuzzy";
import { language } from "../i18n";

/** One emoji: itself, its name, and the words it is found by. */
export type Emoji = [emoji: string, name: string, words: string];

const FILES = import.meta.glob<{ default: Emoji[][] }>("./emoji/*.json");

/** The tabs in their order: smileys, people, animals, food, travel, activities, objects, symbols, flags. */
export const emojiTabs = shallowRef<Emoji[][]>([]);
export const TAB_FACES = ["😀", "👋", "🐻", "🍔", "✈️", "⚽", "💡", "❤️", "🏁"];
export const TAB_KEYS = ["smileys", "people", "animals", "food", "travel", "activities", "objects", "symbols", "flags"] as const;

let loaded = "";

export async function loadEmojis(): Promise<void> {
  const wanted = language.value;
  if (loaded === wanted) return;
  const file = FILES[`./emoji/${wanted}.json`] ?? FILES["./emoji/en.json"];
  const found = await file();
  if (language.value !== wanted) return loadEmojis();
  emojiTabs.value = found.default;
  loaded = wanted;
}

export function searchEmojis(query: string): Emoji[] {
  const words = fold(query.replace(/:/g, " ")).split(/\s+/).filter(Boolean);
  if (!words.length) return [];
  const first: Emoji[] = [];
  const rest: Emoji[] = [];
  for (const each of emojiTabs.value.flat()) {
    const name = fold(each[1]);
    const all = `${name} ${fold(each[2])}`;
    if (!words.every((word) => all.includes(word))) continue;
    if (name.startsWith(words[0])) first.push(each);
    else rest.push(each);
  }
  return [...first, ...rest].slice(0, 96);
}

export const lately = ref<string[]>(["👍", "✅", "👀", "❤️", "😂", "🎉", "🙏", "🚀", "😅", "💯", "🔥", "👏"]);

export function usedEmoji(emoji: string): void {
  lately.value = [emoji, ...lately.value.filter((each) => each !== emoji)].slice(0, 24);
}
