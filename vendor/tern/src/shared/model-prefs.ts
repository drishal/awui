// A harness's model prefs (config.yml's `models.<harness>`) laid over the models it lists, for every model menu: the
// web's picker, atui's and the Tern client's. The harness's own list is never changed on the server (a chat's config,
// the start screen's catalog and delegation all read it as the harness said it); each menu applies the prefs here when
// it draws, so one rule holds everywhere. Favorites come first in their saved order; a hidden model leaves the list
// unless it is the one in use or the default (a menu must always be able to say what is chosen); a custom model is one
// the person added by key, which the harness takes but does not list.
import type { CustomModel, ModelInfo, ModelPrefs } from "./protocol.js";
import { MAX_CUSTOM_MODELS, MAX_FAVORITE_MODELS, MAX_HIDDEN_MODELS, MODEL_KEY_PATTERN } from "./protocol.js";

export const NO_MODEL_PREFS: ModelPrefs = { favorites: [], hidden: [], custom: [] };

/** Whether `key` reads as a model key (`provider/id`, no spaces): what a custom model must be. */
export function isModelKey(key: string): boolean {
  return key.length >= 3 && key.length <= 256 && MODEL_KEY_PATTERN.test(key);
}

/** A custom model as a menu row: its provider and id from its key, its name or else its id. */
export function customModelInfo(model: CustomModel): ModelInfo {
  const at = model.key.indexOf("/");
  const provider = model.key.slice(0, at);
  const id = model.key.slice(at + 1);
  return { key: model.key, provider, id, name: model.name ?? id, custom: true };
}

/**
 * The menu's models: the harness's, then the custom ones it does not list, favorites first in saved order (each marked),
 * and the hidden ones apart, but for any key in `keep` (the current and default model), which always shows.
 */
export function applyModelPrefs(models: readonly ModelInfo[], prefs: ModelPrefs | undefined, keep: ReadonlyArray<string | null | undefined> = []): { shown: ModelInfo[]; hidden: ModelInfo[] } {
  if (!prefs || (prefs.favorites.length === 0 && prefs.hidden.length === 0 && prefs.custom.length === 0)) return { shown: [...models], hidden: [] };
  const listed = new Set(models.map((m) => m.key));
  const all = [...models, ...prefs.custom.filter((c) => !listed.has(c.key)).map(customModelInfo)];
  const custom = new Set(prefs.custom.map((c) => c.key));
  const rank = new Map(prefs.favorites.map((key, i) => [key, i]));
  const hidden = new Set(prefs.hidden);
  const kept = new Set(keep.filter((k): k is string => typeof k === "string"));
  const marked = all.map((m) => ({ ...m, ...(rank.has(m.key) ? { favorite: true as const } : {}), ...(custom.has(m.key) ? { custom: true as const } : {}) }));
  const favorites = marked.filter((m) => m.favorite).sort((a, b) => (rank.get(a.key) ?? 0) - (rank.get(b.key) ?? 0));
  const ordered = [...favorites, ...marked.filter((m) => !m.favorite)];
  return { shown: ordered.filter((m) => !hidden.has(m.key) || kept.has(m.key)), hidden: ordered.filter((m) => hidden.has(m.key) && !kept.has(m.key)) };
}

const bounded = (prefs: ModelPrefs): ModelPrefs => ({
  favorites: [...new Set(prefs.favorites)].slice(0, MAX_FAVORITE_MODELS),
  hidden: [...new Set(prefs.hidden)].slice(0, MAX_HIDDEN_MODELS),
  custom: prefs.custom.filter((c, i, list) => list.findIndex((o) => o.key === c.key) === i).slice(0, MAX_CUSTOM_MODELS),
});

/** Favorite or unfavorite one model (a new favorite goes first); a favorite is never hidden. */
export function toggleFavoriteModel(prefs: ModelPrefs, key: string): ModelPrefs {
  const on = prefs.favorites.includes(key);
  return bounded({ ...prefs, favorites: on ? prefs.favorites.filter((k) => k !== key) : [key, ...prefs.favorites], hidden: on ? prefs.hidden : prefs.hidden.filter((k) => k !== key) });
}

/** Hide or show one model again; a hidden model stops being a favorite. */
export function toggleHiddenModel(prefs: ModelPrefs, key: string): ModelPrefs {
  const on = prefs.hidden.includes(key);
  return bounded({ ...prefs, hidden: on ? prefs.hidden.filter((k) => k !== key) : [...prefs.hidden, key], favorites: on ? prefs.favorites : prefs.favorites.filter((k) => k !== key) });
}

/** Add a custom model by key (a no-op for one already there), or remove one along with its favorite and hidden marks. */
export function addCustomModel(prefs: ModelPrefs, model: CustomModel): ModelPrefs {
  return bounded({ ...prefs, custom: [...prefs.custom.filter((c) => c.key !== model.key), model], hidden: prefs.hidden.filter((k) => k !== model.key) });
}

export function removeCustomModel(prefs: ModelPrefs, key: string): ModelPrefs {
  return bounded({ favorites: prefs.favorites.filter((k) => k !== key), hidden: prefs.hidden.filter((k) => k !== key), custom: prefs.custom.filter((c) => c.key !== key) });
}
