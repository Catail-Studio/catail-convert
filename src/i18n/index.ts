// UI strings in Turkish and English; Turkish is the source. A missing English string falls
// back to Turkish, a missing key shows the key itself.
import en from "./en.json";
import tr from "./tr.json";

export type Lang = "tr" | "en";
type Dict = { [key: string]: string | Dict };

export const LANGUAGES: [Lang, string][] = [
  ["tr", "Türkçe"],
  ["en", "English"],
];

const dicts: Record<Lang, Dict> = { tr, en };

const find = (dict: Dict, key: string) =>
  key
    .split(".")
    .reduce<string | Dict | undefined>((node, part) => (typeof node === "object" ? node[part] : undefined), dict);

export function translate(lang: Lang, key: string, vars: Record<string, string | number> = {}): string {
  let value = find(dicts[lang], key);
  if (typeof value !== "string") value = find(dicts.tr, key);
  if (typeof value !== "string") return key;
  return value.replace(/\{(\w+)\}/g, (match, name: string) => (name in vars ? String(vars[name]) : match));
}

/** The language to start in: Turkish for a Turkish Windows, English otherwise. */
export function systemLanguage(): Lang {
  return typeof navigator !== "undefined" && navigator.language?.toLowerCase().startsWith("tr") ? "tr" : "en";
}

/** Every key path in a dictionary, for the consistency test. */
export function keysOf(dict: Dict, prefix = ""): string[] {
  return Object.entries(dict).flatMap(([k, v]) => (typeof v === "string" ? [prefix + k] : keysOf(v, `${prefix}${k}.`)));
}

export const allDicts = dicts;
