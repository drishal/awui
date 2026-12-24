import type { FallbackEntry, FallbackSettings } from "../shared/protocol.js";

export const FALLBACK_PROMPT = "Continue the task.";

type Destination = Pick<FallbackEntry, "harness" | "model">;

export interface FallbackLineage {
  hops: number;
  entry: Destination;
  visited: Destination[];
}

export function fallbackChoices(settings: FallbackSettings, current: Destination, lineage?: FallbackLineage): FallbackEntry[] {
  if ((lineage?.hops ?? 0) >= settings.max_hops) return [];
  const { chain } = settings;
  const cursor = lineage?.entry;
  const last = cursor
    ? chain.findIndex((entry) => entry.harness === cursor.harness && entry.model === cursor.model)
    : -1;
  const visited = [...(lineage?.visited ?? []), current];
  return chain.slice(last + 1).filter((entry) =>
    !visited.some((agent) => entry.harness === agent.harness && (entry.model === undefined || entry.model === agent.model)),
  );
}

export function fallbackHop(current: Destination, entry: Destination, lineage?: FallbackLineage): FallbackLineage {
  return { entry, hops: (lineage?.hops ?? 0) + 1, visited: [...(lineage?.visited ?? []), current] };
}

export function fallbackDestination(harness: string, model: string | null): Destination {
  return model ? { harness, model } : { harness };
}
