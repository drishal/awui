// Small orchestration result cards, fed by both a live result marker and an old text-only transcript.
import { describe, expect, it } from "vitest";
import type { ToolItem } from "../../src/shared/protocol.js";
import { orchestrationCard, orchestrationCardOf, orchestrationCardText, orchestrationCardTool } from "../../src/shared/orchestration-card.js";

const item = (over: Partial<ToolItem> = {}): ToolItem => ({ kind: "tool", id: "call-1", name: "pr_read", args: "{}", status: "done", output: "", truncated: false, category: "other", summary: "", paths: [], ...over });
const marked = (tool: string, data: unknown) => orchestrationCard(item({ name: tool, output: orchestrationCardText(tool, data) }));

const pr = {
  number: 42,
  title: "A tighter orchestration tool catalogue",
  state: "OPEN",
  isDraft: true,
  url: "https://example.test/pull/42",
  checks: [{ name: "unit", state: "success" }, { name: "typecheck", state: "failure" }, { name: "UI", state: "pending" }],
};

describe("orchestration tool result summaries", () => {
  it("reads a PR's number, title, state and real check counts, in normal and MCP spellings", () => {
    expect(orchestrationCardOf("pr_read", pr)).toEqual({ heading: "#42 A tighter orchestration tool catalogue", facts: ["OPEN (draft)", "3 checks: 1 failed", "Failed: typecheck"] });
    expect(orchestrationCardOf("pr_read", { ...pr, checks: [] })?.facts).toContain("0 checks");
    expect(orchestrationCardOf("pr_read", { ...pr, state: "MERGED", isDraft: false, checks: [{ name: "unit", state: "success" }] })?.facts).toContain("1 check: all passing");
    for (const name of ["pr_read", "mcp__awui-orchestrate__pr_read", "awui-o-0123456789abcdef_pr_read"]) expect(orchestrationCardTool(name)).toBe("pr_read");
    expect(orchestrationCardTool("mcp__awui-other__pr_read")).toBeUndefined();
    expect(marked("mcp__awui-orchestrate__pr_read", pr)).toEqual(orchestrationCardOf("pr_read", pr));
  });

  it("shows the CI log and preserves its existing clipping notice", () => {
    const log = "runner failed\n[awui: 80 characters of log omitted]\nlast error";
    const summary = marked("ci_logs", { pr: 42, check: "unit", log });
    expect(summary).toEqual({ heading: "CI log: PR #42 / unit", facts: ["Log clipped: head and tail"], log });
    expect(summary?.facts.join()).not.toContain('"reruns"');
  });

  it("summarizes watch and unwatch as one compact inverse pair", () => {
    expect(marked("pr_watch", { url: "https://example.test/pull/42", title: "Short PR", state: "OPEN", deliveredCount: 2 })).toEqual({ heading: "Watching PR #42", facts: ["Short PR", "State: OPEN", "Delivered 2"] });
    expect(marked("pr_unwatch", { removed: { url: "https://example.test/pull/42", title: "Short PR", state: "MERGED", deliveredCount: 2 } })).toEqual({ heading: "Stopped watching PR #42", facts: ["Short PR", "State: MERGED", "Delivered 2"] });
  });

  it("distinguishes created and declined PRs, and requests CI reruns", () => {
    expect(marked("pr_create", { title: "Fix it", url: "https://example.test/pull/99", draft: true })).toEqual({ heading: "Created PR #99: Fix it", facts: ["Draft", "https://example.test/pull/99"] });
    expect(marked("pr_create", { state: "declined" })).toEqual({ heading: "Declined", facts: ["Nothing pushed, re-run, or created"] });
    expect(marked("ci_rerun", { pr: 42, reruns: ["unit: re-run started", "typecheck: re-run started"] })).toEqual({ heading: "Re-run requested on PR #42", facts: ["unit: re-run started", "typecheck: re-run started"] });
  });

  it("reports a routine's name, schedule, and accepted/declined/pending answer", () => {
    expect(marked("routine_propose", { name: "Nightly CI repair", cadence: { kind: "cron", expr: "0 2 * * *" }, state: "created", enabled: true })).toEqual({ heading: "Nightly CI repair", facts: ["cron 0 2 * * *", "Approved: enabled"] });
    expect(marked("routine_propose", { name: "Lint", cadence: { kind: "daily", hour: 9, minute: 30 }, state: "declined" })).toEqual({ heading: "Lint", facts: ["every day at 09:30", "Declined: nothing created"] });
    expect(marked("routine_propose", { name: "Check", cadence: { kind: "weekdays", hour: 10, minute: 0 }, state: "pending" })).toEqual({ heading: "Check", facts: ["weekdays at 10:00", "Waiting for approval"] });
  });

  it("formats old transcripts rather than treating their plain text as raw JSON", () => {
    const old = "#42 A tighter orchestration tool catalogue (draft)\nOPEN main -> feature\nhttps://example.test/pull/42\nunit: success\nUI: failure";
    expect(orchestrationCard(item({ output: old }))).toEqual({ heading: "#42 A tighter orchestration tool catalogue", facts: ["OPEN (draft)", "2 checks: 1 failed", "Failed: UI"] });
    expect(orchestrationCard(item({ name: "ci_rerun", output: "Re-run requested on #42:\nunit: re-run started" }))?.heading).toBe("Re-run requested on PR #42");
    expect(orchestrationCard(item({ name: "pr_create", args: JSON.stringify({ title: "Fix" }), output: "Created https://example.test/pull/99 (draft). Continue." }))?.facts).toContain("Draft");
  });

  it("stays bounded, does not copy raw result JSON, and leaves unknown data to the normal body", () => {
    const huge = "x".repeat(1_000);
    const summary = marked("pr_read", { ...pr, title: huge, checks: [{ name: huge.repeat(20), state: "failure" }] });
    expect(JSON.stringify(summary).length).toBeLessThan(1_000);
    expect(summary?.heading.endsWith("...")).toBe(true);
    expect(marked("pr_read", { unexpected: "result" })).toBeUndefined();
    expect(marked("ci_rerun", { pr: 42, notReruns: "instead" })).toBeUndefined();
    expect(orchestrationCardOf("routine_propose", { proposalId: "x", state: "unexpected" })).toMatchObject({ heading: "Routine" });
    expect(marked("other_tool", { arbitrary: "payload" })).toBeUndefined();
    expect(orchestrationCard(item({ output: "provocateur PR title\nnot a PR answer" }))).toBeUndefined();
  });
});
