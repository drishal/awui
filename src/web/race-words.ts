// The words a comparison (race) uses for a member's state and for what a cleanup did,
// shared by the web's Race panel and atui's comparison sheet so both say the same thing.
import type { RaceMemberView } from "../shared/protocol.js";

export const STATUS_WORD: Record<RaceMemberView["status"], string> = { running: "running", settled: "finished", failed: "failed", closed: "chat closed" };

/** Why a cleanup would keep this loser, in the panel's words. */
export function loserState(member: RaceMemberView): string {
  if (member.status === "running") return "still running";
  if (member.dirty) return "has uncommitted work";
  if ((member.unmerged ?? 0) > 0) return `${member.unmerged} unmerged commit${member.unmerged === 1 ? "" : "s"}`;
  if (member.status === "closed") return "clean, chat closed";
  return "clean";
}

/** What a cleanup did to one member (its `reason`, when it kept something). */
export const CLEANUP_WORD: Record<string, string> = {
  running: "kept: still running",
  uncommitted: "kept: uncommitted work",
  moved: "kept: its HEAD moved off the branch",
  unmerged: "kept: unmerged commits",
  branch_kept: "worktree removed, branch kept",
  worktree_gone: "worktree was already gone",
  worktree_refused: "kept: git refused to remove it",
  outside_project: "kept: its worktree is outside the project",
};

/** The part of a model id a person reads: what follows the provider. */
const shortModel = (model: string): string => model.split("/").pop() || model;

/**
 * What tells a comparison's members apart, in their order. An agent that runs once is its name; one that runs again
 * adds its model, then its level when the model repeats, then a number when nothing else differs. `names` is each
 * member's agent as the app calls it.
 */
export function memberLabels(members: Pick<RaceMemberView, "harnessId" | "model" | "thinkingLevel">[], names: string[]): string[] {
  const labels = members.map((member, i) => {
    const name = names[i] ?? member.harnessId;
    const same = members.filter((other) => other.harnessId === member.harnessId);
    if (same.length === 1) return name;
    const short = member.model === null ? "default model" : shortModel(member.model);
    // Two providers' ids for one model read the same once cut, so those keep the whole id.
    const clash = same.some((other) => other.model !== null && other.model !== member.model && shortModel(other.model) === short);
    const word = clash && member.model !== null ? member.model : short;
    const levels = same.filter((other) => other.model === member.model).some((other) => other.thinkingLevel !== member.thinkingLevel);
    return `${name} · ${word}${levels ? ` · ${member.thinkingLevel ?? "default effort"}` : ""}`;
  });
  return labels.map((label, i) => {
    if (labels.filter((other) => other === label).length === 1) return label;
    return `${label} #${labels.slice(0, i + 1).filter((other) => other === label).length}`;
  });
}
