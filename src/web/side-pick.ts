// Who answers a new side question, the pure side: the harness, model and level the form shows, and the part of them
// the request carries. What was left as the parent's is not sent, so the server copies it (and an untouched form is
// the plain `/btw`).
import type { ChatConfig, ModelInfo, sideThreadSchema } from "../shared/protocol.js";
import type { z } from "zod";

/** What an agent offers in this project, as `/api/harnesses/:id/models` answers. */
export interface RunCatalog {
  models: ModelInfo[];
  thinkingLevels: string[];
  defaultModel: { model: string; thinkingLevel: string | null } | null;
}

export interface SidePick {
  harnessId: string;
  /** Null: the harness's own default. */
  model: string | null;
  /** "" is the model's own default. */
  thinkingLevel: string;
}

export type SidePickBody = Pick<z.infer<typeof sideThreadSchema>, "harnessId" | "model" | "thinkingLevel">;

/** The form as it opens: the parent's own. */
export function parentPick(parent: { harnessId: string; config: Pick<ChatConfig, "model" | "thinkingLevel"> }): SidePick {
  return { harnessId: parent.harnessId, model: parent.config.model, thinkingLevel: parent.config.thinkingLevel ?? "" };
}

/** A model's own levels when it lists them, else the harness's. */
export function levelsFor(models: ModelInfo[], key: string | null, harnessLevels: string[]): string[] {
  const own = models.find((m) => m.key === key)?.levels;
  return own?.length ? own : harnessLevels;
}

export function sidePickBody(parent: SidePick, pick: SidePick): SidePickBody {
  if (pick.harnessId !== parent.harnessId) {
    return { harnessId: pick.harnessId, ...(pick.model ? { model: pick.model } : {}), ...(pick.thinkingLevel ? { thinkingLevel: pick.thinkingLevel } : {}) };
  }
  const model = pick.model !== null && pick.model !== parent.model;
  // A changed model starts on its own level, so the one shown beside it is said too.
  const level = pick.thinkingLevel !== parent.thinkingLevel || (model && pick.thinkingLevel !== "");
  return { ...(model ? { model: pick.model as string } : {}), ...(level ? { thinkingLevel: pick.thinkingLevel } : {}) };
}
