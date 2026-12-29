// What the model picker says: a row's mark and facts, the providers down its rail, and the effort slider under its
// list. The facts are the web picker's (src/web/model-rows.ts); the logos are Tern's own, which an older Tern without
// one draws as the initials. Pure: overlays.ts draws it, app.ts keeps the highlight, the provider, and the effort.
import type { HarnessStatus, ModelInfo } from "../shared/protocol.js";
import { levelTitle } from "../web/config-summary.js";
import type { MenuItem } from "./overlays.js";

/** An avatar as Tern's picker takes it: a logo by name, else the initials of `text`. */
export interface Mark {
  text: string;
  icon?: string;
}

/** The maker's logo by a model family's first word. A gateway serves a dozen makers, so the provider does not say it. */
const MAKERS: Record<string, string> = {
  claude: "anthropic",
  gpt: "openai",
  codex: "openai",
  gemini: "google",
  gemma: "google",
  grok: "xai",
  deepseek: "deepseek",
  glm: "zai",
  kimi: "moonshot",
  qwen: "qwen-portal",
  llama: "meta",
  mistral: "mistral",
  devstral: "mistral",
  minimax: "minimax-code",
  mimo: "xiaomi",
};

export function modelMark(name: string): Mark {
  const family = /\p{Letter}+/u.exec(name)?.[0].toLowerCase() ?? "";
  const maker = Object.hasOwn(MAKERS, family) ? MAKERS[family] : undefined;
  return { text: (family || name || "?").slice(0, 1).toUpperCase(), ...(maker ? { icon: `provider:${maker}` } : {}) };
}

const HARNESS_ICONS: Record<string, string> = {
  pi: "pi-mark",
  omp: "app-omp",
  hermes: "app-hermes",
  claude: "app-claude",
  codex: "app-codex",
  opencode: "provider-opencode",
  grok: "provider-xai",
  dsh: "provider-deepseek",
};

/** The harness's logo by Tern's name for it, an instance's from the built-in it copies; null for one Tern has none of. */
export function harnessIcon(harness: Pick<HarnessStatus, "id" | "baseId">): string | null {
  const id = harness.baseId ?? harness.id;
  return Object.hasOwn(HARNESS_ICONS, id) ? (HARNESS_ICONS[id] ?? null) : null;
}

/** A harness's mark in a picker's row: its logo, else its initial. */
export function harnessRowMark(harness: Pick<HarnessStatus, "id" | "baseId" | "displayName">): Mark {
  const icon = harnessIcon(harness);
  return { text: harness.displayName.slice(0, 1).toUpperCase(), ...(icon ? { icon } : {}) };
}

const FAVORITES = "favorites";
const providerScope = (provider: string) => `provider:${provider}`;

/** One choice of the picker's rail. */
export interface ModelScope {
  id: string;
  label: string;
  count: number;
  icon?: string;
  mark?: Mark;
}

/** The rail: every model, the favorites, then each provider in the list's order. Empty when there is nothing to tell apart. */
export function modelScopes(models: readonly ModelInfo[]): ModelScope[] {
  const providers = new Map<string, ModelScope>();
  for (const m of models) {
    const known = providers.get(m.provider);
    if (known) known.count++;
    else providers.set(m.provider, { id: providerScope(m.provider), label: m.providerName ?? m.provider, count: 1, mark: { text: m.providerName ?? m.provider, icon: `provider:${m.provider}` } });
  }
  const favorites = models.filter((m) => m.favorite).length;
  if (providers.size < 2 && favorites === 0) return [];
  return [
    { id: "all", label: "All models", count: models.length, icon: "grid" },
    ...(favorites > 0 ? [{ id: FAVORITES, label: "Favorites", count: favorites, icon: "pin" }] : []),
    ...providers.values(),
  ];
}

/** The rows of one scope (a scope that is gone shows all), favorites first and each provider's models together. */
export function modelRows(models: readonly ModelInfo[], current: string | null, scope: string): MenuItem[] {
  const inScope = models.filter((m) => (scope === FAVORITES ? m.favorite : scope === providerScope(m.provider)));
  const groups = new Map<string, MenuItem[]>();
  if (models.some((m) => m.favorite)) groups.set("Favorites", []);
  const names = new Map<string, number>();
  for (const m of models) names.set(m.name, (names.get(m.name) ?? 0) + 1);
  for (const m of inScope.length ? inScope : models) {
    const group = m.favorite ? "Favorites" : (m.providerName ?? m.provider);
    const top = m.levels?.at(-1);
    const row: MenuItem = {
      id: m.key,
      label: m.name,
      group,
      current: m.key === current,
      mark: modelMark(m.name),
      title: m.key,
      keywords: m.key,
      // The strongest effort it takes and whether it reads images: each a column, so a fact is in one place down the list.
      facts: { ...(top ? { effort: levelTitle(top) } : {}), ...(m.vision ? { images: "Images" } : {}) },
      ...((names.get(m.name) ?? 0) > 1 ? { detail: m.id } : {}),
    };
    groups.set(group, [...(groups.get(group) ?? []), row]);
  }
  return [...groups.values()].flat();
}

/** The scope `by` steps along the rail, wrapping. */
export function stepScope(scopes: readonly ModelScope[], scope: string, by: number): string {
  if (scopes.length === 0) return "all";
  const at = Math.max(0, scopes.findIndex((s) => s.id === scope));
  return scopes[(at + by + scopes.length) % scopes.length]?.id ?? "all";
}

/** The slider under the list: the highlighted model's efforts and the one it would run at. */
export interface Effort {
  steps: string[];
  value: string;
}

/**
 * The effort a model would run at: the one picked here, else the chat's own, else (the model does not take that one)
 * its strongest, as harnesses clamp. Null for a model without efforts, or while the harness has not said which is in force.
 */
export function effortFor(steps: readonly string[], picked: string | undefined, inForce: string | null): Effort | null {
  const value = [picked, inForce ?? undefined].find((l) => l !== undefined && steps.includes(l)) ?? (inForce === null ? undefined : steps.at(-1));
  return value === undefined ? null : { steps: [...steps], value };
}

/** The effort `by` steps along, stopping at the ends. */
export const stepEffort = (effort: Effort, by: number): string => effort.steps[Math.max(0, Math.min(effort.steps.length - 1, effort.steps.indexOf(effort.value) + by))] ?? effort.value;
