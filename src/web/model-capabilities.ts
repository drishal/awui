// What the picker may say about a model, and its favorites. Only facts the
// harness reported (ModelInfo) are worded here: a flag or level list the
// harness did not send is never inferred from a model's name, and price or
// context size are not said at all — the catalogue carries neither, so there
// is no "Not reported" row either. Favorites are a UI preference kept in
// browser storage (load/save, the awui. prefix), bounded per harness.
import type { ModelInfo } from "../shared/protocol.js";
import { levelTitle } from "./config-summary.js";
import { load, save } from "./storage.js";

/** The most a harness's favorite list may hold; the oldest fall off. */
export const MAX_FAVORITES = 12;

/**
 * The model's declared facts, worded for a compare row: its reasoning levels
 * when the harness lists them (that line already says the model reasons), else
 * the bare reasoning flag, then vision. Nothing else — no name-derived guesses,
 * no placeholder for a field the harness does not report.
 */
export function capabilityLines(model: ModelInfo): string[] {
  const lines: string[] = [];
  if (model.levels?.length) lines.push(`Reasoning levels: ${model.levels.map(levelTitle).join(" · ")}`);
  else if (model.reasoning) lines.push("Reasoning");
  if (model.vision) lines.push("Vision");
  return lines;
}

const isStringList = (value: unknown): value is string[] =>
  Array.isArray(value) && value.every((k) => typeof k === "string");

/** The harness's favorite model keys, in saved order, bounded. */
export function loadFavorites(harnessId: string): string[] {
  const list = load<unknown>(`favoriteModels.${harnessId}`, []);
  return isStringList(list) ? list.slice(0, MAX_FAVORITES) : [];
}

/** Replace the harness's favorites (deduplicated, bounded) and save them. */
export function saveFavorites(harnessId: string, keys: string[]): string[] {
  const next = [...new Set(keys)].slice(0, MAX_FAVORITES);
  save(`favoriteModels.${harnessId}`, next);
  return next;
}

/** Favorite or unfavorite one model; returns the saved list. */
export function toggleFavorite(harnessId: string, key: string): string[] {
  const current = loadFavorites(harnessId);
  return saveFavorites(harnessId, current.includes(key) ? current.filter((k) => k !== key) : [key, ...current]);
}
