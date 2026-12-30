// The last context figure an agent reported (Codex, Grok, DeepSeek Harness, ACP agents: they say it with an
// answer, and cannot be asked), kept true across a model change. The tokens stay, since the conversation did; the
// window is the new model's own: the one it reported earlier in this chat, else the one its catalog states, else
// unknown until the agent answers again. The old model's window is never shown for the new one.
// Also here: what a reading without its parts keeps of the last one (`carryParts`).
import type { ContextUsage } from "../../shared/protocol.js";

export class ContextReading {
  private used: number | null = null;
  private size: number | null = null;
  private model: string | null = null;
  private readonly known = new Map<string, number>();
  /** The agent itself has spoken, so its store need not be read. */
  heard = false;
  private lastStored = "";

  /** What the agent just said, under `model`. */
  report(used: number, size: number, model: string | null): void {
    this.heard = true;
    this.take(used, size, model);
  }

  /** The figure in the agent's own store, for one that has not reported. Taken only when it says something new: read again after a model change, it still names the old model's window. */
  stored(used: number, size: number, model: string | null): void {
    const said = `${used}/${size}`;
    if (this.heard || said === this.lastStored) return;
    this.lastStored = said;
    this.take(used, size, model);
  }

  private take(used: number, size: number, model: string | null): void {
    this.model ??= model;
    this.used = used;
    this.size = size;
  }

  /** The chat runs on `model` from here on. Called before the agent is asked to switch, so a figure it sends with its answer counts for the new model. */
  on(model: string | null, stated?: number | null): void {
    if (model === null || model === this.model) return;
    if (this.model !== null) {
      if (this.size !== null) this.known.set(this.model, this.size);
      this.size = this.known.get(model) ?? (stated || null);
    }
    this.model = model;
  }

  /** True once there is any figure, even where the window is unknown now. */
  get reported(): boolean {
    return this.used !== null;
  }

  usage(): ContextUsage | null {
    if (this.used === null || this.size === null || this.size <= 0) return null;
    return { tokens: this.used, window: this.size, percent: (100 * this.used) / this.size };
  }
}

/** The same figure in whole percents, as the ACP agents' own meters write it. */
export function wholePercent(usage: ContextUsage | null): ContextUsage | null {
  return usage && { ...usage, percent: usage.percent === null ? null : Math.round(usage.percent) };
}

/** A reading without its parts (one from the middle of a run) keeps the last ones: what a run adds is messages, until the harness counts again. */
export function carryParts(before: ContextUsage | null, now: ContextUsage | null): ContextUsage | null {
  if (!now || now.categories || !before?.categories) return now;
  const grown = Math.max(0, (now.tokens ?? 0) - (before.tokens ?? 0));
  return { ...now, categories: before.categories.map((part) => (part.id === "messages" ? { ...part, tokens: part.tokens + grown } : part)) };
}
