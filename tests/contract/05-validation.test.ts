// Group 5: every body route in the generated table gets the same malformed
// body (a JSON array where an object is required), and the exact error shape is
// asserted. A few routes check a token, guest or record before the body; those
// expected answers are stated here rather than treated as validation.
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import { launchServer, type ContractTarget } from "../../scripts/contract/launch.mjs";
import { client } from "../../scripts/contract/http.mjs";
import { coverRoute, type Route, routes } from "./support.js";

const project = mkdtempSync(path.join(tmpdir(), "awui-contract-project-"));
let target: ContractTarget;
let workspaceId = "";
let chatId = "";
let nativeId = "";
let terminalId = "";
beforeAll(async () => {
  target = await launchServer({ env: { WORKSPACE_ROOTS: project } });
  const api = client(target.baseUrl);
  workspaceId = (await api.post("/api/workspaces/open", { path: project })).json<{ id: string }>().id;
  const chat = (await api.post("/api/chats", { harnessId: "fake", workspaceId })).json<{ chatId: string; sessionId: string }>();
  chatId = chat.chatId;
  nativeId = chat.sessionId.split(":")[1] ?? "";
  await api.post(`/api/chats/${chatId}/messages`, { text: "contract validation" });
  for (let i = 0; i < 100; i++) {
    const status = (await api.get(`/api/chats/${chatId}`)).json<{ status: string }>().status;
    if (status === "idle") break;
    await new Promise((r) => setTimeout(r, 50));
  }
  terminalId = (await api.post(`/api/workspaces/${workspaceId}/terminal`, { cols: 80, rows: 24 })).json<{ id: string }>().id;
});
afterAll(async () => {
  await target?.stop();
});

/** A guard that runs before Zod on this route; everything else must be invalid_request. */
const beforeValidation: Record<string, { status: number; code: string }> = {
  "POST /api/guests/:harnessId/:nativeId": { status: 400, code: "invalid_target" },
  "POST /api/orchestration/call": { status: 401, code: "bad_orch_token" },
  "POST /api/guest/messages": { status: 401, code: "guest_required" },
  "POST /api/render": { status: 403, code: "bad_render_token" },
  "POST /api/render/action": { status: 403, code: "bad_render_token" },
  "POST /api/herdr/focus": { status: 404, code: "herdr_off" },
  "POST /api/hooks/:id": { status: 404, code: "no_hook" },
  "POST /api/races/:id/cleanup": { status: 404, code: "no_race" },
  "POST /api/login": { status: 404, code: "not_found" },
  "POST /api/pages/:kind/:ownerId/:renderId/guests": { status: 404, code: "page_not_pinned" },
  "POST /api/chats/:id/html-render/:renderId/preview": { status: 404, code: "render_missing" },
  "POST /api/guests/redeem": { status: 410, code: "guest_expired" },
  "POST /api/page-guest/redeem": { status: 410, code: "guest_expired" },
  "POST /api/mesh/approvals/:id": { status: 409, code: "mesh_off" },
  "POST /api/mesh/invites": { status: 409, code: "mesh_off" },
  "POST /api/mesh/join": { status: 409, code: "mesh_off" },
  "POST /api/mesh/peers": { status: 409, code: "mesh_off" },
  "POST /api/mesh/pending/:nodeId/accept": { status: 409, code: "mesh_off" },
  "POST /api/mesh/tasks/:remoteTaskId/answer": { status: 409, code: "mesh_off" },
};

/** Read the current ids at call time: beforeAll fills them after this module loads. */
function valueOf(name: string): string {
  if (name === "workspaceId") return workspaceId;
  if (name === "chatId") return chatId;
  if (name === "nativeId") return nativeId;
  if (name === "termId") return terminalId;
  return ({ harnessId: "fake", requestId: "r1", taskId: "t1", remoteTaskId: "t1", turn: "1", renderId: "a".repeat(32), messageId: "m1", threadId: "t1", treeId: "t1", stackId: "s1", pasteId: "p1", ownerId: "missing", nodeId: "n1", action: "write", kind: "bot" } as Record<string, string>)[name] ?? "missing";
}

function fill(route: Route): string {
  return route.path.replace(/:([A-Za-z_][A-Za-z0-9_]*)/g, (_, name: string) => {
    if (name === "id") {
      if (route.path.startsWith("/api/chats/")) return chatId;
      if (route.path.startsWith("/api/workspaces/")) return workspaceId;
    }
    return valueOf(name);
  });
}

const bodyRoutes = routes().filter((route) => route.body);
describe("malformed bodies", () => {
  expect(bodyRoutes.length).toBeGreaterThan(90);

  for (const route of bodyRoutes) {
    const key = `${route.method} ${route.path}`;
    const expected = beforeValidation[key] ?? { status: 400, code: "invalid_request" };
    it(`${key} answers ${expected.status} ${expected.code} for a JSON array body`, async () => {
      const res = await client(target.baseUrl).request(fill(route), { method: route.method, body: [] });
      expect(res.status).toBe(expected.status);
      const error = res.json<{ error: string; code: string }>();
      expect(error.code).toBe(expected.code);
      // The orchestration surface answers JSON-RPC shape (`message`), not the
      // usual `{ error }`; its code is still the contract being checked here.
      if (error.error !== undefined) {
        expect(typeof error.error).toBe("string");
        expect(error.error.length).toBeGreaterThan(0);
      }
      coverRoute(route);
    });
  }

  it("caps a JSON body with the 413 bad_request shape", async () => {
    const res = await client(target.baseUrl).post("/api/chats", { harnessId: "fake", workspaceId, model: "x".repeat(2_000_000) }, { timeout: 30_000 });
    expect(res.status).toBe(413);
    expect(res.json()).toEqual({ error: "Request too large", code: "bad_request" });
  });

  it("caps a raw upload at 8 MB with the same shape", async () => {
    const res = await client(target.baseUrl).post(`/api/workspaces/${workspaceId}/upload?name=big.txt`, Buffer.alloc(9 * 1024 * 1024, 1), { headers: { "Content-Type": "application/octet-stream" }, timeout: 30_000 });
    expect(res.status).toBe(413);
    expect(res.json()).toEqual({ error: "Request too large", code: "bad_request" });
  });
});
