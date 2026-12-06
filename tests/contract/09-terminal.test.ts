// Group 9: terminal routes with real PTYs. The output generator is a shell
// command in the project — no harness CLI and no model call — and the replay
// arrives on the terminal's own SSE stream.
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import { launchServer, type ContractTarget } from "../../scripts/contract/launch.mjs";
import { client, stream, type SseEvent } from "../../scripts/contract/http.mjs";
import { cover } from "./support.js";

const project = mkdtempSync(path.join(tmpdir(), "awui-contract-project-"));
let target: ContractTarget;
let workspaceId = "";
beforeAll(async () => {
  target = await launchServer({ env: { WORKSPACE_ROOTS: project }, heartbeatMs: 150 });
  workspaceId = (await client(target.baseUrl).post("/api/workspaces/open", { path: project })).json<{ id: string }>().id;
});
afterAll(async () => {
  await target?.stop();
});

const api = () => client(target.baseUrl);
const textOf = (event: SseEvent): string => String((JSON.parse(event.data) as { text: string }).text);

describe("terminal lifecycle", () => {
  it("opens a shell only with valid bounds", async () => {
    const bad = await api().post(`/api/workspaces/${workspaceId}/terminal`, { cols: 9, rows: 30 });
    expect(bad.status).toBe(400);
    expect(bad.json()).toMatchObject({ code: "invalid_request" });
    const created = await api().post(`/api/workspaces/${workspaceId}/terminal`, { cols: 100, rows: 30 });
    expect(created.status).toBe(201);
    const session = created.json<{ id: string; createdAt: number }>();
    expect(session.id).toMatch(/^[0-9a-f-]{36}$/);
    expect(session.createdAt).toBeGreaterThan(0);
    cover("POST", "/api/workspaces/:id/terminal");
  });

  it("writes bounded input and resizes, then closes the shell", async () => {
    const id = (await api().post(`/api/workspaces/${workspaceId}/terminal`, {})).json<{ id: string }>().id;
    const ok = await api().post(`/api/workspaces/${workspaceId}/terminal/${id}/write`, { data: "echo contract-terminal\r" });
    expect(ok.status).toBe(200);
    expect(ok.json()).toEqual({ ok: true });
    const tooBig = await api().post(`/api/workspaces/${workspaceId}/terminal/${id}/write`, { data: "x".repeat(16_385) });
    expect(tooBig.status).toBe(400);
    expect(tooBig.json()).toMatchObject({ code: "invalid_request" });
    const badResize = await api().post(`/api/workspaces/${workspaceId}/terminal/${id}/resize`, { cols: 9, rows: 30 });
    expect(badResize.status).toBe(400);
    const resized = await api().post(`/api/workspaces/${workspaceId}/terminal/${id}/resize`, { cols: 120, rows: 40 });
    expect(resized.status).toBe(200);
    expect(resized.json()).toEqual({ ok: true });
    cover("POST", "/api/workspaces/:id/terminal/:termId/resize");
    const closed = await api().delete(`/api/workspaces/${workspaceId}/terminal/${id}`);
    expect(closed.status).toBe(200);
    expect(closed.json()).toEqual({ ok: true });
    cover("DELETE", "/api/workspaces/:id/terminal/:termId");
  });

  it("keeps at most 1 MiB of replay, in pieces of at most 64 KiB", async () => {
    const id = (await api().post(`/api/workspaces/${workspaceId}/terminal`, {})).json<{ id: string }>().id;
    const wrote = await api().post(`/api/workspaces/${workspaceId}/terminal/${id}/write`, { data: "head -c 1100000 /dev/zero | tr '\\0' y\r" });
    expect(wrote.status).toBe(200);
    await new Promise((r) => setTimeout(r, 800));
    const res = await stream(target.baseUrl, `/api/workspaces/${workspaceId}/terminal/${id}/events`, {
      headers: { Accept: "text/event-stream" }, timeout: 10_000, maxEvents: 40, maxBytes: 8 * 1024 * 1024,
      onEvent: (e) => (e.event === "heartbeat" ? "stop" : undefined),
    });
    const replay = res.events.filter((e) => e.event === "replay");
    expect(replay.length).toBeGreaterThan(0);
    expect(replay.every((e) => textOf(e).length <= 64 * 1024)).toBe(true);
    const total = replay.reduce((n, e) => n + textOf(e).length, 0);
    expect(total).toBeLessThanOrEqual(1024 * 1024);
    expect(total).toBeGreaterThan(900_000);
  });
});
