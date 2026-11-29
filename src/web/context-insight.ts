// Only a completed delegated child's own reported SessionUsage supports this
// display; context-window category slices never stand in for child-session usage.
import type { DelegatedTaskView, SessionUsage } from "../shared/protocol.js";

export interface DelegatedUsageReport {
  children: number;
  tokens: number;
  cachedInput: number;
  childSessionIds: string[];
}

export function delegatedUsage(tasks: readonly DelegatedTaskView[]): DelegatedUsageReport | null {
  const children = tasks.filter(t => t.state === "result_available" && t.result?.usage != null);
  if (children.length === 0) return null;
  const usage = children.map(child => child.result?.usage).filter((u): u is SessionUsage => u !== null && u !== undefined && u.steps > 0);
  if (usage.length === 0) return null;
  return {
    children: usage.length,
    tokens: usage.reduce((sum, item) => sum + item.input + item.cachedInput + item.cacheWrite + item.output, 0),
    cachedInput: usage.reduce((sum, item) => sum + item.cachedInput, 0),
    childSessionIds: children.flatMap(child => child.childChatId ?? []),
  };
}
