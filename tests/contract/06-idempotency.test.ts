// Group 6: Idempotency-Key is a client's retry receipt, not a second command.
// One route creates a chat, one answers more than the 64 KB it may keep, and a
// cheap route walks the 1000-entry store.
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import { launchServer, type ContractTarget } from "../../scripts/contract/launch.mjs";
import { client } from "../../scripts/contract/http.mjs";
import { cover } from "./support.js";

const project = mkdtempSync(path.join(tmpdir(), "awui-contract-project-"));
let target: ContractTarget;
let workspaceId = "";
let chatId = "";
beforeAll(async () => {
  target = await launchServer({ env: { WORKSPACE_ROOTS: project } });
  const api = client(target.baseUrl);
  workspaceId = (await api.post("/api/workspaces/open", { path: project })).json<{ id: string }>().id;
  chatId = (await api.post("/api/chats", { harnessId: "fake", workspaceId })).json<{ chatId: string }>().chatId;
  await api.post(`/api/chats/${chatId}/messages`, { text: "x".repeat(90_000) });
  for (let i = 0; i < 100; i++) {
    if ((await api.get(`/api/chats/${chatId}`)).json<{ status: string }>().status === "idle") break;
    await new Promise((r) => setTimeout(r, 50));
  }
});
afterAll(async () => {
  await target?.stop();
});

const keyOf = (name: string) => `contract.${name}`;
const presence = (n: number) => ({ clientId: `idem-client-${n}`, visible: true, focused: true });
describe("Idempotency-Key", () => {
  it("replays the same answer and does not create a second chat", async () => {
    const api = client(target.baseUrl);
    const before = (await api.get("/api/sessions")).json<{ sessions?: unknown[] }>();
    const input = { harnessId: "fake", workspaceId };
    const first = await api.post("/api/chats", input, { headers: { "Idempotency-Key": keyOf("create") } });
    expect(first.status).toBe(201);
    expect(first.headers["idempotent-replay"]).toBeUndefined();
    const created = first.json<{ chatId: string }>();
    cover("POST", "/api/chats");

    const again = await api.post("/api/chats", input, { headers: { "Idempotency-Key": keyOf("create") } });
    expect(again.status).toBe(201);
    expect(again.headers["idempotent-replay"]).toBe("true");
    expect(again.json()).toEqual(created);
    const after = (await api.get("/api/sessions")).json<{ sessions: unknown[] }>();
    expect(after.sessions.length).toBe(((before.sessions as unknown[]) ?? []).length + 1);
  });

  it("refuses the same key with another body or another route", async () => {
    const api = client(target.baseUrl);
    const different = await api.post("/api/chats", { harnessId: "fake", workspaceId, model: "some/model" }, { headers: { "Idempotency-Key": keyOf("create") } });
    expect(different.status).toBe(422);
    expect(different.json()).toMatchObject({ code: "idempotency_key_reused" });
    const otherRoute = await api.post("/api/presence", presence(0), { headers: { "Idempotency-Key": keyOf("create") } });
    expect(otherRoute.status).toBe(422);
    expect(otherRoute.json()).toMatchObject({ code: "idempotency_key_reused" });
  });

  it("refuses a key of the wrong shape", async () => {
    const bad = await client(target.baseUrl).post("/api/presence", presence(0), { headers: { "Idempotency-Key": "short" } });
    expect(bad.status).toBe(400);
    expect(bad.json()).toMatchObject({ code: "invalid_idempotency_key" });
  });

  it("keeps a spent key for an answer past 64 KB but never runs it twice", async () => {
    const api = client(target.baseUrl);
    const first = await api.post(`/api/chats/${chatId}/fork`, { through: 1 }, { headers: { "Idempotency-Key": keyOf("big") }, timeout: 30_000 });
    expect(first.status).toBe(201);
    expect(first.bytes.length).toBeGreaterThan(64 * 1024);
    cover("POST", "/api/chats/:id/fork");
    const again = await api.post(`/api/chats/${chatId}/fork`, { through: 1 }, { headers: { "Idempotency-Key": keyOf("big") }, timeout: 30_000 });
    expect(again.status).toBe(409);
    expect(again.json()).toMatchObject({ code: "idempotency_answer_not_kept" });
  });

  it("forgets the oldest answer after 1000 entries", async () => {
    const api = client(target.baseUrl);
    const oldest = keyOf("oldest");
    const first = await api.post("/api/presence", presence(0), { headers: { "Idempotency-Key": oldest } });
    expect(first.status).toBe(200);
    for (let i = 0; i < 1000; i++) {
      const res = await api.post("/api/presence", presence(i + 1), { headers: { "Idempotency-Key": keyOf(`fill.${i}`) } });
      expect(res.status).toBe(200);
    }
    const replay = await api.post("/api/presence", presence(0), { headers: { "Idempotency-Key": oldest } });
    expect(replay.status).toBe(200);
    expect(replay.headers["idempotent-replay"]).toBeUndefined();
    cover("POST", "/api/presence");
  });
});
