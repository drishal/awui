import { describe, expect, it } from "vitest";
import type { ChatItem, DelegatedTaskView, SubagentRun } from "../../src/shared/protocol.js";
import { trayCaption, trayCards, trayNodes, type TrayCard } from "../../vendor/tern/src/tern/tray.js";

const NOW = 1_000_000;
const user = (id: string, at: number) => ({ kind: "user", id, text: "go", at }) as unknown as ChatItem;
const agents = (id: string, runs: Partial<SubagentRun>[], over: object = {}) =>
  ({ kind: "tool", id, name: "task", category: "other", status: "running", at: NOW - 5_000, subagents: { runs: runs.map((r, i) => ({ id: `r${i}`, agent: "scout", task: `# Look at **part ${i}**`, status: "running", ...r })), ...over } }) as unknown as ChatItem;
const cards = (items: ChatItem[], status = "running", delegated: Partial<DelegatedTaskView>[] = []) =>
  trayCards({ items, status, delegated } as Parameters<typeof trayCards>[0], NOW, (id) => id.toUpperCase());

describe("Tern's tray", () => {
  it("puts what failed first, then what runs, then what is done", () => {
    const got = cards([user("u", NOW - 9_000), agents("t", [{ status: "done", output: "{\n  All good\n}", durationMs: 1200 }, { model: "go/flash", tokens: 8000, activity: ["read a", "bash sleep"] }, { status: "failed", error: "No key" }])]);
    expect(got.map((c) => c.status)).toEqual(["failed", "running", "done"]);
    expect(got[0]).toMatchObject({ why: "No key" });
    expect(got[1]).toMatchObject({ name: "Look at part 1", line: "bash sleep", model: "flash", startedAt: NOW - 5_000, target: { kind: "tool", toolId: "t" } });
    // The first line with a word in it, not the answer's opening brace.
    expect(got[2]).toMatchObject({ line: "All good", took: 1200 });
  });

  it("keeps the latest turn's work, and what an earlier turn left in the background", () => {
    const before = [user("u1", NOW - 90_000), agents("old", [{ status: "done" }, { id: "lost" }]), agents("bg", [{ id: "far", ref: "x" }], { background: true })];
    // A run still "running" in a turn that ended lost its report: it is not live.
    expect(cards([...before, user("u2", NOW - 1_000)], "idle").map((c) => c.ref)).toEqual(["run:x:far"]);
    expect(cards([user("u1", NOW - 90_000), agents("old", [{ status: "running" }])], "idle")).toEqual([]);
  });

  it("has no news of work that finished long ago", () => {
    const later = (ms: number, run: Partial<SubagentRun>) => trayCards({ items: [user("u", NOW - 9_000), agents("t", [run])], status: "idle", delegated: [] } as unknown as Parameters<typeof trayCards>[0], NOW + ms, (id) => id);
    expect(later(60_000, { status: "done" })).toHaveLength(1);
    expect(later(3 * 3600_000, { status: "done" })).toEqual([]);
    // Work that has only just ended is news, though its call began long ago.
    expect(later(3 * 3600_000, { status: "done", durationMs: 3 * 3600_000 - 60_000 })).toHaveLength(1);
  });

  it("shows a delegated worker until the next prompt", () => {
    const task = { id: "d1", title: "Fix it", harnessId: "pi", model: null, role: "implementation", state: "result_available", outcome: "failed", createdAt: NOW - 8_000, endedAt: NOW - 2_000, result: { finalText: "", error: "Out of credit", usage: null } } as unknown as DelegatedTaskView;
    expect(cards([user("u", NOW - 9_000)], "idle", [task])[0]).toMatchObject({ ref: "task:d1", status: "failed", why: "Out of credit", took: 6_000, target: { kind: "task", taskId: "d1" } });
    expect(cards([user("u", NOW - 1_000)], "idle", [task])).toEqual([]);
  });

  it("says in the folded row what the dots stand for", () => {
    const card = (item: TrayCard["item"], status: TrayCard["status"]) => ({ item, status }) as TrayCard;
    expect(trayCaption([card("agent", "running"), card("agent", "queued"), card("job", "running"), card("agent", "done")])).toBe("2 agents, 1 job running");
    expect(trayCaption([card("agent", "failed"), card("agent", "done")])).toBe("1 agent failed · 1 agent finished");
    expect(trayCaption([])).toBe("");
  });

  it("folds when nothing runs, and steps aside with no cards or under the workers' sheet", () => {
    const props = (list: TrayCard[], away = false) => trayNodes({ cards: list, away, asks: 0, age: () => 0, open: () => {}, openAll: () => {} })[1]?.props as Record<string, unknown>;
    const [live] = cards([user("u", NOW - 9_000), agents("t", [{}])]);
    const done = { ...(live as TrayCard), status: "done" as const };
    expect(props([live as TrayCard])).not.toHaveProperty("quiet");
    expect(props([done])).toMatchObject({ quiet: true });
    expect(props([])).toMatchObject({ hidden: true });
    expect(props([done], true)).toMatchObject({ hidden: true });
  });
});
