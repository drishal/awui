// What a model picker's row, filter strip and foot say, worked out once and drawn by the web's picker and Rune's
// (crates/awui-view/src/model_rows.rs is the same file in Rust, held to this one by the view-golden fixtures).
//
// A catalogue of 150 models is read by family first ("the Claude ones"), so each row leads with its family's mark: the
// name's first word, not the provider (one provider serves a dozen makers) and not the id (whose prefix is often only
// the provider's own). Everything else is a fact the harness declared; nothing here rates a model.
import type { ModelInfo } from "../shared/protocol.js";
import { levelTitle } from "./config-summary.js";
import { groupModels, normalize } from "./model-search.js";

/** The theme's own colours a mark may take, as token names. */
export const MARK_HUES = ["info", "thinking", "orange", "link", "accent"] as const;
export type MarkHue = (typeof MARK_HUES)[number];

export interface ModelMark {
  /** The family's initial, for a family without a drawn mark. */
  letter: string;
  hue: MarkHue;
  /** A harness whose own mark is this family's (`/harness-marks/<id>.png`). */
  art?: string;
}

/** The families whose maker's mark awui already ships for its harness, and the hue each reads in. */
const KNOWN: Record<string, { art?: string; hue: MarkHue }> = {
  claude: { art: "claude", hue: "orange" },
  gpt: { art: "codex", hue: "info" },
  grok: { art: "grok", hue: "thinking" },
  deepseek: { art: "dsh", hue: "link" },
};

/** The first word of a model's name, lowercased: "GPT-5.5 Mini" and "GPT-6" are both `gpt`. */
export function modelFamily(name: string): string {
  return /\p{Letter}+/u.exec(name)?.[0].toLowerCase() ?? "";
}

/** A row's leading mark. An unknown family keeps one hue for good: it is worked out from its letters. */
export function modelMark(name: string): ModelMark {
  const family = modelFamily(name);
  const letter = (/[\p{Letter}\p{Number}]/u.exec(family || name)?.[0] ?? "?").toUpperCase();
  const known = Object.hasOwn(KNOWN, family) ? KNOWN[family] : undefined;
  if (known) return { letter, ...known };
  let sum = 0;
  for (const c of family) sum += c.codePointAt(0)!;
  return { letter, hue: MARK_HUES[sum % MARK_HUES.length]! };
}

/** One choice of the filter strip: `all`, `favorites`, `recent`, or `provider:<id>`. */
export interface ModelFilter {
  id: string;
  label: string;
  count: number;
}

/**
 * The filter strip: All, then the person's own lists, then each provider in the list's own order. Empty when there is
 * nothing to tell apart (one provider and no list of one's own), so a small catalogue has no strip.
 */
export function modelFilters(models: ModelInfo[], favorites: number, recent: number, current: string | null): ModelFilter[] {
  const groups = groupModels(models, "", current);
  if (groups.length < 2 && favorites === 0 && recent === 0) return [];
  return [
    { id: "all", label: "All", count: models.length },
    ...(favorites > 0 ? [{ id: "favorites", label: "Favorites", count: favorites }] : []),
    ...(recent > 0 ? [{ id: "recent", label: "Recent", count: recent }] : []),
    ...groups.map((g) => ({ id: `provider:${g.provider}`, label: g.models[0]?.providerName ?? g.provider, count: g.models.length })),
  ];
}

/** The strongest level a model takes, in one short word for a narrow column; empty when it lists none. */
export function levelWord(model: Pick<ModelInfo, "levels">): string {
  const top = model.levels?.[model.levels.length - 1];
  if (!top) return "";
  return top === "xhigh" ? "X-high" : levelTitle(top);
}

/**
 * What tells apart models of the same name within one list, by key: the provider when they come from different ones,
 * else the id. A name that is alone in its list needs nothing.
 */
export function sameNames(models: ModelInfo[]): Record<string, string> {
  const byName = new Map<string, ModelInfo[]>();
  for (const model of models) byName.set(model.name, [...(byName.get(model.name) ?? []), model]);
  const out: Record<string, string> = {};
  for (const twins of byName.values()) {
    if (twins.length < 2) continue;
    const providers = new Set(twins.map((m) => m.provider)).size;
    for (const m of twins) out[m.key] = providers === twins.length ? (m.providerName ?? m.provider) : m.id;
  }
  return out;
}

/** The parts of a name, in order, and which of them the search matched. */
export interface NamePart {
  text: string;
  hit: boolean;
}

/** Mark what the search found in a name, the way matching reads it: "gpt55" lights all of "GPT-5.5", "glm flash" both words. */
export function nameParts(name: string, query: string): NamePart[] {
  const words = normalize(query).split(" ").filter(Boolean);
  // The name's letters and digits only, each with its place in the name.
  const chars = [...name];
  const kept: number[] = [];
  let packed = "";
  chars.forEach((c, i) => {
    const low = c.toLowerCase();
    if ([...low].length !== 1 || !/[\p{Letter}\p{Number}]/u.test(low)) return;
    kept.push(i);
    packed += low;
  });
  const packedChars = [...packed];
  const hit = new Array<boolean>(chars.length).fill(false);
  const light = (needle: string): boolean => {
    const want = [...needle];
    if (want.length === 0) return false;
    for (let at = 0; at + want.length <= packedChars.length; at++) {
      if (!want.every((c, i) => packedChars[at + i] === c)) continue;
      // Everything between the first and last letter, so a dash inside a match is not a hole in it.
      for (let i = kept[at]!; i <= kept[at + want.length - 1]!; i++) hit[i] = true;
      return true;
    }
    return false;
  };
  if (!light(words.join(""))) for (const word of words) light(word);
  const parts: NamePart[] = [];
  chars.forEach((c, i) => {
    const last = parts[parts.length - 1];
    if (last && last.hit === hit[i]) last.text += c;
    else parts.push({ text: c, hit: hit[i]! });
  });
  return parts;
}
