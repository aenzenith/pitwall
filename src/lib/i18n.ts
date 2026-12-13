import { computed, effectScope, ref, watch } from "vue";

import en from "../locales/en.json";
import { snapshot } from "./store";

export type Key = keyof typeof en;

/** A text that changes with `count`: the forms `Intl.PluralRules` picks from. */
type Plural = Partial<Record<Intl.LDMLPluralRule, string>> & { other: string };

/** Every key English has, so a catalog missing one fails the type check. */
type Catalog = { [K in Key]: (typeof en)[K] extends string ? string : Plural };

/** Every language Pitwall speaks, each under its own name, in the order Settings lists them. */
export const LANGUAGES = [
  { code: "en", name: "English" },
  { code: "tr", name: "Türkçe" },
  { code: "de", name: "Deutsch" },
  { code: "es", name: "Español" },
  { code: "ru", name: "Русский" },
  { code: "ja", name: "日本語" },
  { code: "zh-Hans", name: "简体中文" },
] as const;

export type Language = (typeof LANGUAGES)[number]["code"];

/** A catalog's loader, typed by its file: one that misses a key English has fails the type check,
 * as when every catalog was imported by name. */
const catalog = <T extends Catalog>(load: () => Promise<{ default: T }>): (() => Promise<{ default: Catalog }>) => load;

/** English is in every window (the language before the core answers, and every key's fallback);
 * each other one is a chunk of its own, read only by a window that speaks it. */
const loaders: Record<Exclude<Language, "en">, () => Promise<{ default: Catalog }>> = {
  tr: catalog(() => import("../locales/tr.json")),
  de: catalog(() => import("../locales/de.json")),
  es: catalog(() => import("../locales/es.json")),
  ru: catalog(() => import("../locales/ru.json")),
  ja: catalog(() => import("../locales/ja.json")),
  "zh-Hans": catalog(() => import("../locales/zh-Hans.json")),
};

const english: Catalog = en;
const catalogs: Partial<Record<Language, Catalog>> = { en: english };

/** What the core resolved (Settings' choice, else the system's); English until it answers. */
const asked = computed<Language>(() => snapshot.value?.language ?? "en");

/** The language the window speaks: the one asked for once its catalog is in, the one before it
 * until then, so a change never shows a moment of another language. */
const shown = ref<Language>("en");

/** Reads `code`'s catalog once and speaks it, if it is still the one asked for by then. One that
 * can't be read leaves the window in the language it speaks, and a later change asks again. */
function load(code: Language): Promise<void> {
  if (catalogs[code] || code === "en") {
    if (asked.value === code) shown.value = code;
    return Promise.resolve();
  }
  return loaders[code]().then(
    (module) => {
      catalogs[code] = module.default;
      if (asked.value === code) shown.value = code;
    },
    () => undefined,
  );
}

/** The language asked for is followed from the first text read, not as this module is read: the
 * store and this module import each other, and the store's snapshot may not be there yet then. In
 * a scope of its own, so no page that read first takes it along when it goes. */
let following = false;
function follow(): void {
  if (following) return;
  following = true;
  effectScope(true).run(() => watch(asked, (code) => void load(code), { immediate: true }));
}

/** Done once the language the core asked for is spoken: a page mounted after it draws its first
 * frame in it, never in English for a moment. */
export function spoken(): Promise<void> {
  follow();
  return load(asked.value);
}

export const language = computed<Language>(() => {
  follow();
  return shown.value;
});

const rules = new Map<Language, Intl.PluralRules>();

function pluralForm(count: number): Intl.LDMLPluralRule {
  let rule = rules.get(language.value);
  if (!rule) {
    rule = new Intl.PluralRules(language.value);
    rules.set(language.value, rule);
  }
  return rule.select(count);
}

/** The text for `key`; `{name}` placeholders are filled from `params`, and `count` picks the plural form. */
export function t(key: Key, params: Record<string, string | number> = {}): string {
  const entry = (catalogs[language.value] ?? english)[key] ?? english[key];
  const text = typeof entry === "string" ? entry : (entry[pluralForm(Number(params.count ?? 0))] ?? entry.other);
  return text.replace(/\{(\w+)\}/g, (whole, name: string) => (name in params ? String(params[name]) : whole));
}

export function languageName(code: Language): string {
  return LANGUAGES.find((l) => l.code === code)?.name ?? code;
}
