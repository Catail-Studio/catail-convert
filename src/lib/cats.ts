// The looks to pick from: Catail's cats, and none.
export const CAT_THEMES = ["orange", "gray", "white", "calico", "black", "plain"] as const;
export type CatTheme = (typeof CAT_THEMES)[number];

export const isCatTheme = (value: string): value is CatTheme => (CAT_THEMES as readonly string[]).includes(value);

/** Dresses the window for the cat: theme.css and cat-art.css do the rest from `data-cat`. */
export function wearCat(cat: string) {
  document.documentElement.dataset.cat = isCatTheme(cat) ? cat : "orange";
}
