// Side chats' durable store: what a restart keeps, what a cap refuses, and the hidden list that
// keeps a discarded native session out of every ordinary surface for good.
import { mkdtempSync } from "node:fs";
import { rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { describe, expect, it } from "vitest";
import { MAX_SIDE_CHATS, MAX_SIDE_CHATS_PER_PARENT, SideChats, type SideChatRecord } from "../../src/server/side-chats.js";

const record = (over: Partial<SideChatRecord> = {}): SideChatRecord => {
  const at = Date.now();
  return {
    id: "side-1",
    parentSessionId: "fake:parent-1",
    parentWorkspaceId: "ws-1",
    sessionId: "fake:child-1",
    harnessId: "fake",
    workspaceId: "ws-1",
    title: "why is it slow?",
    anchorTurn: null,
    throughTurn: 2,
    inheritedTurns: 2,
    contextMode: "fork",
    readOnly: false,
    toolActivity: false,
    lastStatus: "done",
    interrupted: false,
    createdAt: at,
    updatedAt: at,
    lastOpenedAt: at,
    ...over,
  };
};

async function store() {
  const dir = mkdtempSync(path.join(tmpdir(), "awui-side-chats-"));
  return { dir, chats: await SideChats.open(dir), reopen: () => SideChats.open(dir) };
}

describe("the side-chat store", () => {
  it("keeps a record across a reload, and lists a parent's children by most recent use", async () => {
    const { dir, chats, reopen } = await store();
    try {
      await chats.add(record({ id: "a", sessionId: "fake:a", lastOpenedAt: 10 }));
      await chats.add(record({ id: "b", sessionId: "fake:b", lastOpenedAt: 20 }));
      await chats.add(record({ id: "other-parent", sessionId: "fake:c", parentSessionId: "fake:parent-2", lastOpenedAt: 30 }));
      const again = await reopen();
      expect(again.of("fake:parent-1").map((r) => r.id)).toEqual(["b", "a"]);
      expect(again.of("fake:parent-2").map((r) => r.id)).toEqual(["other-parent"]);
      expect(again.get("a")?.contextMode).toBe("fork");
      expect(again.summary(again.get("a")!, null).inheritedTurns).toBe(2);
    } finally {
      await rm(dir, { recursive: true, force: true });
    }
  });

  it("keeps a pending record in memory only until the harness names a session", async () => {
    const { dir, chats, reopen } = await store();
    try {
      await chats.add(record({ id: "pending", sessionId: "" }));
      expect(chats.get("pending")).toBeDefined();
      // Nothing durable to orphan yet, so nothing is written: a crash leaves no half-record.
      expect((await reopen()).get("pending")).toBeUndefined();
      await chats.assignSession("pending", "fake:child-9");
      expect((await reopen()).get("pending")?.sessionId).toBe("fake:child-9");
    } finally {
      await rm(dir, { recursive: true, force: true });
    }
  });

  it("turns a run interrupted by a restart into needs attention, and writes that down", async () => {
    const { dir, chats, reopen } = await store();
    try {
      await chats.add(record({ id: "run", sessionId: "fake:run", lastStatus: "running" }));
      const again = await reopen();
      expect(again.get("run")).toMatchObject({ lastStatus: "needs_attention", interrupted: true });
      // A second load reads what the first reconciled; a new turn clears it.
      await again.update("run", { interrupted: false, lastStatus: "running" });
      await again.update("run", { lastStatus: "done" });
      expect((await reopen()).get("run")).toMatchObject({ lastStatus: "done", interrupted: false });
    } finally {
      await rm(dir, { recursive: true, force: true });
    }
  });

  it("hides a discarded session for good, and its record is gone", async () => {
    const { dir, chats, reopen } = await store();
    try {
      await chats.add(record({ id: "gone", sessionId: "fake:gone" }));
      expect(chats.ownsSession("fake:gone")).toBe(true);
      expect(await chats.discard("gone")).toBe(true);
      const again = await reopen();
      expect(again.get("gone")).toBeUndefined();
      expect(again.of("fake:parent-1")).toEqual([]);
      // The native session stays hidden, so it cannot come back as an ordinary chat.
      expect(again.ownsSession("fake:gone")).toBe(true);
    } finally {
      await rm(dir, { recursive: true, force: true });
    }
  });

  it("keeps a replaced session hidden and follows the new one", async () => {
    const { dir, chats } = await store();
    try {
      await chats.add(record({ id: "rekeyed", sessionId: "fake:before" }));
      expect(await chats.rekey("rekeyed", "fake:after")).toBe(true);
      expect(chats.get("rekeyed")?.sessionId).toBe("fake:after");
      expect(chats.ownsSession("fake:before")).toBe(true);
      expect(chats.forSession("fake:after")?.id).toBe("rekeyed");
    } finally {
      await rm(dir, { recursive: true, force: true });
    }
  });

  it("moves a parent's children when the parent's own session id changes", async () => {
    const { dir, chats } = await store();
    try {
      await chats.add(record({ id: "a", sessionId: "fake:a" }));
      expect(await chats.reparent("fake:parent-1", "fake:parent-new")).toBe(true);
      expect(chats.of("fake:parent-1")).toEqual([]);
      expect(chats.of("fake:parent-new").map((r) => r.id)).toEqual(["a"]);
    } finally {
      await rm(dir, { recursive: true, force: true });
    }
  });

  it("refuses past the parent's cap and past the global one, rather than dropping one", async () => {
    const { dir, chats } = await store();
    try {
      for (let i = 0; i < MAX_SIDE_CHATS_PER_PARENT; i += 1) await chats.add(record({ id: `p${i}`, sessionId: `fake:p${i}` }));
      expect(chats.limitProblem("fake:parent-1")).toBe("parent");
      expect(chats.limitProblem("fake:parent-2")).toBeNull();
      // The global cap is reached by other parents' children, and the message says it is global.
      for (let i = chats.of("fake:parent-1").length; i < MAX_SIDE_CHATS; i += 1) await chats.add(record({ id: `g${i}`, sessionId: `fake:g${i}`, parentSessionId: "fake:parent-2" }));
      expect(chats.limitProblem("fake:parent-3")).toBe("total");
      expect(chats.of("fake:parent-2")).toHaveLength(MAX_SIDE_CHATS - MAX_SIDE_CHATS_PER_PARENT);
    } finally {
      await rm(dir, { recursive: true, force: true });
    }
  });

  it("names only prompt-only children that could have touched the worktree", async () => {
    const { dir, chats } = await store();
    try {
      await chats.add(record({ id: "running", sessionId: "fake:r", lastStatus: "running" }));
      await chats.add(record({ id: "used-tool", sessionId: "fake:t", lastStatus: "done", toolActivity: true }));
      await chats.add(record({ id: "read-only", sessionId: "fake:ro", lastStatus: "done", toolActivity: true, readOnly: true }));
      await chats.add(record({ id: "quiet", sessionId: "fake:q", lastStatus: "done" }));
      expect(chats.untrackedFor("fake:parent-1").map((r) => r.id).sort()).toEqual(["running", "used-tool"]);
      // Discard releases only that child.
      await chats.discard("used-tool");
      expect(chats.untrackedFor("fake:parent-1").map((r) => r.id)).toEqual(["running"]);
    } finally {
      await rm(dir, { recursive: true, force: true });
    }
  });

  it("ignores a malformed record and keeps the ones that still read", async () => {
    const dir = mkdtempSync(path.join(tmpdir(), "awui-side-chats-"));
    try {
      const { writeFile } = await import("node:fs/promises");
      await writeFile(
        path.join(dir, "side-chats.json"),
        JSON.stringify({ records: [record({ id: "good" }), { id: "no-session", harnessId: "fake" }, null, "x"], hidden: ["fake:hidden", 7] }),
      );
      const chats = await SideChats.open(dir);
      expect(chats.of("fake:parent-1").map((r) => r.id)).toEqual(["good"]);
      expect(chats.ownsSession("fake:hidden")).toBe(true);
    } finally {
      await rm(dir, { recursive: true, force: true });
    }
  });
});
