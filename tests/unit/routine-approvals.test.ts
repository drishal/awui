// Routine approvals (GRO-44 Phase 2, commit 4): an approval a routine run raises
// waits in Needs you and never expires silently. A harness timeout fails the
// approval closed ("denied: no answer in N min") and the run history records it.
// Guest links stay read-only: no approving from a guest link.
import { afterEach, describe, expect, it } from "vitest";
import type { InteractionRequest, Routine, RoutineRun, SessionsOverview } from "../../src/shared/protocol.js";
import { denyExpiredRoutineApprovals, expiredApprovalDenial } from "../../src/server/routine-runner.js";
import { makeTestApp, signedIn, type TestApp } from "../helpers/app.js";
import { FakeAdapter } from "../../src/server/harness/fake.js";
import { agent, openProject, waitUntil } from "../helpers/board.js";

let t: TestApp | null = null;
afterEach(async () => {
  await t?.close();
  t = null;
});

async function saveRoutine(a: Awaited<ReturnType<typeof signedIn>>, body: Record<string, unknown>): Promise<Routine> {
  const res = await a.put("/api/routines").send(body);
  if (res.status !== 200) throw new Error(`routine save failed: ${res.status} ${JSON.stringify(res.body)}`);
  return res.body as Routine;
}

describe("routine approvals", () => {
  it("waits in Needs you and does not expire silently", async () => {
    t = await makeTestApp();
    const a = await agent(t);
    const ws = await openProject(t, a);
    const routine = await saveRoutine(a, { name: "Nightly", prompt: "ask to delete the logs", harnessId: "fake", workspaceId: ws.id, cadence: { kind: "daily", hour: 9, minute: 0 } });
    const ran = (await a.post(`/api/routines/${routine.id}/run`).expect(202)).body as { chatId: string };
    const chat = t.manager.get(ran.chatId);
    await waitUntil(() => t?.manager.get(ran.chatId).snapshot().pending.length === 1);
    const request = chat.snapshot().pending[0]!;
    expect(request.kind).toBe("confirm");
    // The waiting routine chat lists with asking: the Needs-you row.
    const listed = async () => (await a.get("/api/sessions").expect(200)).body as SessionsOverview;
    expect((await listed()).sessions.find((s) => s.liveChatId === ran.chatId)).toMatchObject({ asking: true });
    // A long wait changes nothing: no silent expiry, no silent drop.
    await new Promise((resolve) => setTimeout(resolve, 1500));
    expect((await listed()).sessions.find((s) => s.liveChatId === ran.chatId)).toMatchObject({ asking: true });
    expect(t.manager.get(ran.chatId).snapshot().pending).toHaveLength(1);
    // The person denies it; the run settles and says what happened.
    await a.post(`/api/chats/${ran.chatId}/requests/${request.id}`).send({ answer: { kind: "confirm", confirmed: false }, denialReason: "not now" }).expect(200);
    await waitUntil(() => t?.manager.get(ran.chatId).status === "idle");
    const runs = (await a.get(`/api/routines/runs?routineId=${routine.id}`).expect(200)).body.runs as RoutineRun[];
    expect(runs[0]).toMatchObject({ outcome: "posted" });
    expect(String(runs[0]?.detail)).toContain("Denied: ask to delete the logs");
    const item = t.manager.get(ran.chatId).snapshot().items.find((i) => i.kind === "request" && i.request.id === request.id);
    expect(item?.kind === "request" && item.outcome).toBe("Denied");
  });

  it("keeps a waiting routine's late session in Needs you, but its session ownership recorded", async () => {
    const late = new FakeAdapter({ id: "fake-late", lateSessionId: true, chunkDelayMs: 2 });
    t = await makeTestApp({ extraHarnesses: [late] });
    const a = await agent(t);
    const ws = await openProject(t, a);
    const routine = await saveRoutine(a, { name: "Nightly", prompt: "ask", harnessId: "fake-late", workspaceId: ws.id, cadence: { kind: "daily", hour: 9, minute: 0 } });
    const ran = (await a.post(`/api/routines/${routine.id}/run`).expect(202)).body as { chatId: string };
    await waitUntil(() => t?.manager.get(ran.chatId).snapshot().pending.length === 1);
    await waitUntil(() => t?.marks.get(t.manager.get(ran.chatId).sessionId!)?.origin === "routine");
    const listed = (await a.get("/api/sessions").expect(200)).body as SessionsOverview;
    expect(listed.sessions.find((s) => s.liveChatId === ran.chatId)).toMatchObject({ asking: true, origin: "routine" });
    // Early ownership closes the Needs-you exception only once its request settles: the
    // late id must not make the visible routine chat vanish from the native-session filter.
    expect(listed.sessions.find((s) => s.liveChatId === ran.chatId)?.id).toMatch(/^fake-late:/);
  });

  it("denies an expired approval fail-closed and records why in the run history", async () => {
    t = await makeTestApp();
    const a = await agent(t);
    const ws = await openProject(t, a);
    const routine = await saveRoutine(a, { name: "Nightly", prompt: "askexpiry delete the logs", harnessId: "fake", workspaceId: ws.id, cadence: { kind: "daily", hour: 9, minute: 0 } });
    const ran = (await a.post(`/api/routines/${routine.id}/run`).expect(202)).body as { chatId: string };
    const chat = t.manager.get(ran.chatId);
    await waitUntil(() => t?.manager.get(ran.chatId).snapshot().pending.length === 1);
    const request = chat.snapshot().pending[0]!;
    expect(request.kind).toBe("confirm");
    expect(typeof request.expiresAt).toBe("number");
    // The 30 s sweep, driven here: the harness already gave up, so the denial is
    // fail-closed and the agent hears it (the fake resolves its parked ask).
    const denied = await denyExpiredRoutineApprovals(chat, Date.now());
    expect(denied).toEqual(["denied: no answer in 9 min"]);
    await waitUntil(() => t?.manager.get(ran.chatId).status === "idle");
    const runs = (await a.get(`/api/routines/runs?routineId=${routine.id}`).expect(200)).body.runs as RoutineRun[];
    expect(runs[0]).toMatchObject({ outcome: "posted" });
    expect(String(runs[0]?.detail)).toContain("denied: no answer in 9 min");
    const item = t.manager.get(ran.chatId).snapshot().items.find((i) => i.kind === "request" && i.request.id === request.id);
    expect(item?.kind === "request" && item.outcome).toBe("Denied");
  });

  it("records a harness-timed approval as denied, not a silent expiry", async () => {
    t = await makeTestApp();
    const a = await agent(t);
    const ws = await openProject(t, a);
    const routine = await saveRoutine(a, { name: "Nightly", prompt: "asktimeout delete the logs", harnessId: "fake", workspaceId: ws.id, cadence: { kind: "daily", hour: 9, minute: 0 } });
    const ran = (await a.post(`/api/routines/${routine.id}/run`).expect(202)).body as { chatId: string };
    const chat = t.manager.get(ran.chatId);
    // The real DialogTracker emits its own timeout after 200 ms; the 30 s expiry
    // sweep cannot be what saves this card.
    await waitUntil(() => chat.snapshot().pending.length === 1);
    const request = chat.snapshot().pending[0]!;
    await waitUntil(() => chat.status === "idle");
    const item = chat.snapshot().items.find((i) => i.kind === "request" && i.request.id === request.id);
    expect(item).toMatchObject({ kind: "request", outcome: "Timed out", denialReason: "denied: no answer in 1 min" });
    const runs = (await a.get(`/api/routines/runs?routineId=${routine.id}`).expect(200)).body.runs as RoutineRun[];
    expect(runs[0]?.detail).toContain("denied: no answer in 1 min");
  });

  it("only denies expired plain approvals, never anything else", () => {
    const at = (ms: number) => ({ id: "r1", kind: "confirm", title: "Delete?", createdAt: 0, expiresAt: ms }) as InteractionRequest;
    expect(expiredApprovalDenial(at(10 * 60_000), 10 * 60_000 + 1)).toMatchObject({ reason: "denied: no answer in 10 min" });
    expect(expiredApprovalDenial(at(30_000), 30_001)?.reason).toBe("denied: no answer in 1 min");
    expect(expiredApprovalDenial({ ...at(10 * 60_000), kind: "select", options: ["Approve", "Deny"] }, 10 * 60_000 + 1)?.answer).toEqual({ kind: "select", value: "Deny" });
    // Not expired, not an approval, or no timeout: left for the person.
    expect(expiredApprovalDenial(at(10 * 60_000), 9 * 60_000)).toBeNull();
    expect(expiredApprovalDenial({ ...at(1), kind: "select", options: ["A", "B"] }, 2)?.reason ?? null).toBeNull();
    expect(expiredApprovalDenial({ ...at(1), kind: "input" }, 2)).toBeNull();
    expect(expiredApprovalDenial({ id: "r1", kind: "confirm", title: "Delete?", createdAt: 0 }, 10_000)).toBeNull();
  });
});
