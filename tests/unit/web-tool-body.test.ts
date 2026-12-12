// Web tool bodies and atui's neat rows share the small orchestration summary. These same items
// exercise both a live result and its text-only history form (no structured protocol extension).
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { neatRow } from "../../vendor/tern/src/atui/neat.js";
import type { ToolItem } from "../../src/shared/protocol.js";
import { ChatManager } from "../../src/server/chats/manager.js";
import { FakeAdapter } from "../../src/server/harness/fake.js";
import { orchestrationCardText } from "../../src/shared/orchestration-card.js";
import { ToolBody } from "../../src/web/components/ToolBody.js";

const item = (over: Partial<ToolItem> = {}): ToolItem => ({
  kind: "tool", id: "call-1", name: "pr_read", args: "{}", status: "done", output: "", truncated: false, category: "other", summary: "", paths: [], ...over,
});

const pr = { number: 42, title: "Fix tool visibility", state: "OPEN", isDraft: true, url: "https://example.test/pull/42", checks: [{ name: "unit", state: "success" }, { name: "UI", state: "failure" }] };
const routineArgs = JSON.stringify({ name: "Nightly CI repair", prompt: "Inspect failures", schedule: { kind: "cron", expr: "0 2 * * *" } });

describe("orchestration summaries drawn on web and atui", () => {
  it("draws the same PR facts on both surfaces from a marked result and from replayed history text", () => {
    const live = item({ output: `Some prose\n${orchestrationCardText("pr_read", pr)}` });
    const web = renderToStaticMarkup(createElement(ToolBody, { item: live, workspace: "/work" }));
    expect(web).toContain("#42 Fix tool visibility");
    expect(web).toContain("OPEN (draft)");
    expect(web).toContain("2 checks: 1 failed");
    expect(web).toContain("Failed: UI");
    const row = neatRow(live, "/work");
    expect(row.detail).toContain("#42 Fix tool visibility");
    expect(row.facts).toContain("OPEN (draft)");
    expect(row.facts).toContain("Failed: UI");

    const old = item({ output: "#42 Fix tool visibility (draft)\nOPEN feature -> main\nhttps://example.test/pull/42\nunit: success\nUI: failure" });
    expect(renderToStaticMarkup(createElement(ToolBody, { item: old, workspace: "/work" }))).toContain("2 checks: 1 failed");
    expect(neatRow(old, "/work").detail).toBe("#42 Fix tool visibility");
  });

  it("preserves the whole bounded marker before the ordinary 16 KiB output cut", async () => {
    const manager = new ChatManager();
    const chat = await manager.create(new FakeAdapter(), { id: "w", path: "/work", name: "work" });
    try {
      const data = { number: 42, title: "A result that must survive", state: "OPEN", isDraft: false, url: "https://example.test/pull/42", checks: [{ name: "unit", state: "success" }] };
      chat.apply({ type: "tool_start", toolCallId: "large", name: "pr_read", args: {} });
      chat.apply({ type: "tool_end", toolCallId: "large", output: `${orchestrationCardText("pr_read", data)}\n${"long prose\n".repeat(2_000)}`, isError: false, truncated: false });
      const settled = chat.snapshot().items.find((entry): entry is ToolItem => entry.kind === "tool");
      expect(settled?.truncated).toBe(false);
      expect(settled?.output.startsWith("awui-orchestration-card:")).toBe(true);
      expect(renderToStaticMarkup(createElement(ToolBody, { item: settled!, workspace: "/work" }))).toContain("A result that must survive");
    } finally {
      await manager.shutdown();
    }
  });

  it("keeps a CI log's real output, a routine's accepted schedule, and an ordinary JSON fallback", () => {
    const log = item({ name: "ci_logs", output: orchestrationCardText("ci_logs", { pr: 42, check: "unit", log: "real failing line\nuseful context" }) });
    expect(renderToStaticMarkup(createElement(ToolBody, { item: log, workspace: "/work" }))).toContain("real failing line");
    expect(neatRow(log, "/work").facts).toContain("real failing line");

    const routine = item({ name: "routine_propose", args: routineArgs, output: orchestrationCardText("routine_propose", { name: "Nightly CI repair", cadence: { kind: "cron", expr: "0 2 * * *" }, state: "created", enabled: true }) });
    expect(renderToStaticMarkup(createElement(ToolBody, { item: routine, workspace: "/work" }))).toContain("Approved: enabled");
    expect(renderToStaticMarkup(createElement(ToolBody, { item: routine, workspace: "/work" }))).toContain("cron 0 2 * * *");
    expect(neatRow(routine, "/work").facts).toContain("Approved: enabled");

    const generic = item({ name: "pr_read", output: '{"custom":"opaque"}' });
    expect(renderToStaticMarkup(createElement(ToolBody, { item: generic, workspace: "/work" }))).toContain(">custom</span>");
  });
});
