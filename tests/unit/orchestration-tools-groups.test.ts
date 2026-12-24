// Tool groups, not transport-specific name lists, decide which orchestration tools a caller can see
// and call. A read-only dispatcher keeps its earlier delegation tools; plan/read-only permission modes
// retain reads and approval-card proposals, never an indirect writable worker.
import { describe, expect, it } from "vitest";
import { ORCH_TOOL_GROUPS, ORCH_TOOLS, isReadOnlyPermissionMode, orchToolGroupOf, toolAllowedForCaller, toolsForCaller, type OrchToolGroup } from "../../src/server/orchestration/tools.js";

const LEGACY_DISPATCHER = ["delegate_task", "plan_workers", "task_status", "task_review", "task_cancel", "thread_send", "thread_read", "handoff_read", "thread_wait", "list_profiles", "set_status", "request_decision", "request_decision", "memory_propose", "routine_propose", "pr_read", "ci_logs", "pr_watch", "pr_unwatch"];
/** Joined the dispatcher's catalogue after it was reviewed: it reads and writes notes only. */
const ADDED_SINCE = ["memory"];
/** Web tools through pi-web-access: listed only while memory.web is on and the harness is allowed them. */
const WEB = ["web_search", "fetch_content", "get_search_content"];
const OUTWARD = ["pr_create", "ci_rerun"];

describe("the one orchestration tool group table", () => {
  it("puts every tool in exactly one group", () => {
    const memberships = ORCH_TOOLS.map((tool) => ORCH_TOOL_GROUPS.filter((group) => group.tools.includes(tool.name)));
    for (const [index, groups] of memberships.entries()) expect(groups, ORCH_TOOLS[index]?.name).toHaveLength(1);
    expect(new Set(memberships.flat().map((group) => group.id)).size).toBeGreaterThanOrEqual(6);
    for (const group of ORCH_TOOL_GROUPS) {
      expect(new Set(group.tools).size).toBe(group.tools.length);
      for (const name of group.dispatcher ?? []) expect(group.tools).toContain(name);
      for (const name of group.tools) expect(orchToolGroupOf(name)).toBe(group);
    }
    expect(orchToolGroupOf("rm_rf")).toBeUndefined();
  });

  it("preserves the earlier read-only dispatcher catalogue exactly, and makes no whole outward-write group available in plan mode", () => {
    expect(toolsForCaller(true, "read-only-harness", true, true).map((tool) => tool.name)).toEqual(ORCH_TOOLS.filter((tool) => [...LEGACY_DISPATCHER, ...ADDED_SINCE, ...WEB].includes(tool.name)).map((tool) => tool.name));
    const readOnly = toolsForCaller(false, "read-only-permission").map((tool) => tool.name);
    expect(readOnly).toContain("delegate_task");
    expect(readOnly).toContain("resident_agent");
    expect(readOnly).toContain("routine_propose");
    for (const name of OUTWARD) expect(readOnly).not.toContain(name);
    expect(toolsForCaller(false)).toEqual(ORCH_TOOLS.filter((tool) => !WEB.includes(tool.name)));
    expect(toolsForCaller(false, "normal", true, true)).toEqual(ORCH_TOOLS);
    const groups: OrchToolGroup[] = ["delegation", "threads", "status", "pr-read", "outward-write", "proposals", "memory", "web"];
    for (const group of ORCH_TOOL_GROUPS) expect(groups).toContain(group.id);
    expect(toolAllowedForCaller("unknown_tool", "normal")).toBe(false);
    expect(isReadOnlyPermissionMode("plan")).toBe(true);
    expect(isReadOnlyPermissionMode("read-only")).toBe(true);
    expect(isReadOnlyPermissionMode("read_only")).toBe(true);
    expect(isReadOnlyPermissionMode("acceptEdits")).toBe(false);
    expect(isReadOnlyPermissionMode("default")).toBe(false);
  });
});
