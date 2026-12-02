// The routine proposal store's transitions: a record moves pending -> creating -> created (or declined), and a
// finished one is never rewritten by a late caller (a failed save after a successful one must not hide a routine).
import { mkdtempSync, rmSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import { RoutineProposalStore } from "../../src/server/orchestration/routine-propose.js";

const dirs: string[] = [];
afterEach(() => {
  for (const dir of dirs.splice(0)) rmSync(dir, { recursive: true, force: true });
});

function store(): RoutineProposalStore {
  const dir = mkdtempSync(path.join(os.tmpdir(), "awui-rtn-"));
  dirs.push(dir);
  return new RoutineProposalStore(path.join(dir, "routine-proposals.json"));
}

const input = { id: "p1", name: "Morning", prompt: "Check PRs", cadence: { kind: "daily", hour: 9, minute: 0 } as never, botId: null, roomId: null, harnessId: "fake", workspaceId: "w", chatId: "c", sessionId: null, createdAt: Date.now() };

describe("routine proposal transitions", () => {
  it("creates only what was claimed, and keeps a created record created", async () => {
    const s = store();
    await s.add(input);
    // Not claimed yet: nothing to mark created.
    expect(await s.markCreated("p1", "r1", true)).toBeUndefined();
    expect(await s.claim("p1")).toBe(true);
    expect(await s.claim("p1")).toBe(false);
    expect((await s.markCreated("p1", "r1", true))?.state).toBe("created");
    // A late failure path cannot turn it into a decline, or create it again.
    expect(await s.markDeclined("p1")).toBeUndefined();
    expect(await s.markCreated("p1", "r2", false)).toBeUndefined();
    expect(await s.get("p1")).toMatchObject({ state: "created", routineId: "r1", routineEnabled: true });
  });

  it("declines a waiting or claimed card, once", async () => {
    const s = store();
    await s.add(input);
    expect((await s.markDeclined("p1"))?.state).toBe("declined");
    expect(await s.markDeclined("p1")).toBeUndefined();
    await s.add({ ...input, id: "p2" });
    await s.claim("p2");
    expect((await s.markDeclined("p2"))?.state).toBe("declined");
  });
});
