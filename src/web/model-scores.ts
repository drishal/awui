// The catalogue's scores for the Compare chart, as one store for the page: asked for each time Compare opens (the server
// answers from its own copy), and the last answer kept so the chart is there at once the next time.
import { useEffect, useSyncExternalStore } from "react";
import type { ModelScore, ModelScoresResponse } from "../shared/protocol.js";
import { api } from "./api.js";

let scores: ModelScore[] = [];
const listeners = new Set<() => void>();
const subscribe = (listener: () => void) => {
  listeners.add(listener);
  return () => listeners.delete(listener);
};

/** The scored models while `on`; empty while the setting is off, or before the first answer. */
export function useModelScores(on: boolean): ModelScore[] {
  useEffect(() => {
    if (!on) return;
    api<ModelScoresResponse>("/api/model-scores").then(
      (answer) => {
        if (JSON.stringify(answer.models) === JSON.stringify(scores)) return;
        scores = answer.models;
        for (const listener of listeners) listener();
      },
      // No chart is the whole effect of a server that cannot say: Compare's list stands on its own.
      () => undefined,
    );
  }, [on]);
  return useSyncExternalStore(subscribe, () => scores);
}
