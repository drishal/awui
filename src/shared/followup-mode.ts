// What Enter does while the agent works: the person's setting, narrowed to the
// actions the current harness declares. Every client resolves the same rule.
export type FollowupMode = "steer" | "queue";

export interface FollowupCapabilities {
  supportsSteer: boolean;
  supportsFollowUp: boolean;
}

/** Steer by default, Queue when steering is unsupported, and Steer when queueing is unsupported. */
export function effectiveFollowupMode(preference: FollowupMode | null | undefined, caps: FollowupCapabilities): "steer" | "followUp" {
  if (!caps.supportsSteer) return "followUp";
  if (!caps.supportsFollowUp) return "steer";
  return preference === "queue" ? "followUp" : "steer";
}
