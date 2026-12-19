// Only a pending native operation owns the branch. A visual transition never locks navigation.
export type ConfigBranch = "settings" | "agent" | "handoff";

export function branchChange(from: ConfigBranch, to: ConfigBranch, busy: boolean) {
  if (busy || from === to) return null;
  if (to === "settings") return "back";
  return from === "settings" ? "push" : null;
}
