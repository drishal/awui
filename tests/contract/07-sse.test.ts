// Group 7: the four event streams. Every case opens a real SSE socket and
// reads frames; the launcher sets a short heartbeat interval so the contract
// can assert it without waiting the default 20 seconds.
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
let chatId = "";
let roomId = "";
let terminalId = "";
beforeAll(async () => {
  target = await launchServer({ env: { WORKSPACE_ROOTS: project }, heartbeatMs: 150 });
  const api = client(target.baseUrl);
  workspaceId = (await api.post("/api/workspaces/open", { path: project })).json<{ id: string }>().id;
  chatId = (await api.post("/api/chats", { harnessId: "fake", workspaceId })).json<{ chatId: string }>().chatId;
  const bot = (await api.post("/api/bots", { name: "Contract Bot", harnessId: "fake" })).json<{ id: string }>().id;
  const room = await api.post("/api/rooms", {
    name: "Contract room",
    workspaceId,
    members: [{ botId: bot, handle: "lead", rank: 0, canLead: true, consultable: false, consultants: [] }],
  });
  expect(room.status).toBe(201);
  roomId = room.json<{ room: { id: string } }>().room.id;
  terminalId = (await api.post(`/api/workspaces/${workspaceId}/terminal`, { cols: 80, rows: 24 })).json<{ id: string }>().id;
});
afterAll(async () => {
  await target?.stop();
});

const names = (events: SseEvent[]) => events.map((e) => e.event);
const sseHeaders = { Accept: "text/event-stream" };

describe("overview stream", () => {
  it("sends SSE headers, a live chat event and heartbeats", async () => {
    const timer = setTimeout(() => void client(target.baseUrl).post("/api/chats", { harnessId: "fake", workspaceId }).catch(() => undefined), 120);
    const seen = new Set<string>();
    const res = await stream(target.baseUrl, "/api/overview/events", {
      headers: sseHeaders,
      timeout: 4_000,
      maxEvents: 12,
      onEvent: (e) => {
        seen.add(e.event);
        return seen.has("chat") && seen.has("heartbeat") ? "stop" : undefined;
      },
    });
    expect(res.status).toBe(200);
    expect(String(res.headers["content-type"])).toMatch(/text\/event-stream/);
    expect(res.headers["cache-control"]).toBe("no-cache, no-store, no-transform");
    expect(names(res.events)).toContain("chat");
    expect(names(res.events)).toContain("heartbeat");
    clearTimeout(timer);
    cover("GET", "/api/overview/events");
  });

  it("sends a snapshot marker for a stale Last-Event-ID", async () => {
    // The client answers this marker with a normal list reload. Without it, deltas after an
    // unrecoverable cursor would be applied to metadata the client never received.
    const res = await stream(target.baseUrl, "/api/overview/events", {
      headers: { ...sseHeaders, "Last-Event-ID": "999999999" }, timeout: 4_000, maxEvents: 4,
      onEvent: (e) => {
        if (e.event !== "chat") return undefined;
        return JSON.parse(e.data).type === "snapshot" ? "stop" : undefined;
      },
    });
    expect(res.status).toBe(200);
    expect(String(res.headers["content-type"])).toMatch(/text\/event-stream/);
    expect(res.events.some((e) => e.event === "chat" && JSON.parse(e.data).type === "snapshot")).toBe(true);
    cover("GET", "/api/overview/events");
  });
});

describe("chat stream", () => {
  it("resumes from Last-Event-ID and sends newer chat events", async () => {
    const first = await stream(target.baseUrl, `/api/chats/${chatId}/events`, {
      headers: sseHeaders, timeout: 4_000, maxEvents: 1,
      onEvent: (e) => (e.event === "chat" ? "stop" : undefined),
    });
    expect(first.status).toBe(200);
    expect(String(first.headers["content-type"])).toMatch(/text\/event-stream/);
    expect(names(first.events)).toEqual(["chat"]);
    const lastId = first.events[0]?.id ?? "";
    expect(lastId).toMatch(/^\d+$/);

    const timer = setTimeout(() => void client(target.baseUrl).post(`/api/chats/${chatId}/messages`, { text: "resume me" }).catch(() => undefined), 120);
    const resumed = await stream(target.baseUrl, `/api/chats/${chatId}/events`, {
      headers: { ...sseHeaders, "Last-Event-ID": lastId }, timeout: 6_000, maxEvents: 4,
      onEvent: (e) => (e.event === "chat" && Number(e.id) > Number(lastId) ? "stop" : undefined),
    });
    expect(resumed.events.some((e) => e.event === "chat" && Number(e.id) > Number(lastId))).toBe(true);
    clearTimeout(timer);
    cover("GET", "/api/chats/:id/events");
  });
});

describe("room stream", () => {
  it("sends room events and heartbeats", async () => {
    const timer = setTimeout(() => void client(target.baseUrl).patch(`/api/rooms/${roomId}`, { name: "Renamed room" }).catch(() => undefined), 120);
    const seen = new Set<string>();
    const res = await stream(target.baseUrl, `/api/rooms/${roomId}/events`, {
      headers: sseHeaders, timeout: 4_000, maxEvents: 12,
      onEvent: (e) => {
        seen.add(e.event);
        return seen.has("room") && seen.has("heartbeat") ? "stop" : undefined;
      },
    });
    expect(res.status).toBe(200);
    expect(String(res.headers["content-type"])).toMatch(/text\/event-stream/);
    expect(names(res.events)).toContain("room");
    expect(names(res.events)).toContain("heartbeat");
    clearTimeout(timer);
    cover("GET", "/api/rooms/:id/events");
  });
});

describe("terminal stream", () => {
  it("marks missed output as replay in pieces of at most 64 KiB", async () => {
    const written = await client(target.baseUrl).post(`/api/workspaces/${workspaceId}/terminal/${terminalId}/write`, { data: "head -c 70000 /dev/zero | tr '\\0' x\r" });
    expect(written.status).toBe(200);
    expect(written.json()).toEqual({ ok: true });
    cover("POST", "/api/workspaces/:id/terminal/:termId/write");
    await new Promise((r) => setTimeout(r, 400));
    const res = await stream(target.baseUrl, `/api/workspaces/${workspaceId}/terminal/${terminalId}/events`, {
      headers: sseHeaders, timeout: 5_000, maxEvents: 20,
      onEvent: (e) => (e.event === "heartbeat" ? "stop" : undefined),
    });
    expect(res.status).toBe(200);
    expect(String(res.headers["content-type"])).toMatch(/text\/event-stream/);
    const replay = res.events.filter((e) => e.event === "replay");
    expect(replay.length).toBeGreaterThan(0);
    for (const event of replay) {
      const text = String((JSON.parse(event.data) as { text: string }).text);
      expect(text.length).toBeLessThanOrEqual(64 * 1024);
    }
    expect(replay.reduce((n, e) => n + String((JSON.parse(e.data) as { text: string }).text).length, 0)).toBeGreaterThan(64 * 1024);
    expect(names(res.events)).toContain("heartbeat");
    cover("GET", "/api/workspaces/:id/terminal/:termId/events");
  });

  it("streams live output as terminal events", async () => {
    // The frame draws `terminal` and starts over on `replay`; output under any other
    // event name never reaches its screen. The write waits for the first heartbeat, so
    // it cannot land in the replay before the stream exists.
    const liveId = (await client(target.baseUrl).post(`/api/workspaces/${workspaceId}/terminal`, { cols: 80, rows: 24 })).json<{ id: string }>().id;
    let wrote = false;
    const res = await stream(target.baseUrl, `/api/workspaces/${workspaceId}/terminal/${liveId}/events`, {
      headers: sseHeaders, timeout: 5_000, maxEvents: 30,
      onEvent: (e) => {
        if (e.event === "heartbeat" && !wrote) {
          wrote = true;
          void client(target.baseUrl).post(`/api/workspaces/${workspaceId}/terminal/${liveId}/write`, { data: "printf 'live-marker\\n'\r" }).catch(() => undefined);
        }
        // A frame this server wrote: `{ text }`, read only after its type is checked.
        const frame = JSON.parse(e.data) as { text?: unknown };
        const text = e.event === "terminal" && typeof frame.text === "string" ? frame.text : "";
        return text.includes("live-marker") ? "stop" : undefined;
      },
    });
    expect(res.status).toBe(200);
    expect(names(res.events)).toContain("terminal");
  });

  it("ends with an exit event when the shell exits", async () => {
    // The first stream's disconnect closes its terminal (last viewer gone), so
    // this case opens its own shell before subscribing.
    const exitId = (await client(target.baseUrl).post(`/api/workspaces/${workspaceId}/terminal`, { cols: 80, rows: 24 })).json<{ id: string }>().id;
    const timer = setTimeout(() => void client(target.baseUrl).post(`/api/workspaces/${workspaceId}/terminal/${exitId}/write`, { data: "exit\r" }).catch(() => undefined), 150);
    const res = await stream(target.baseUrl, `/api/workspaces/${workspaceId}/terminal/${exitId}/events`, {
      headers: sseHeaders, timeout: 5_000, maxEvents: 20,
      onEvent: (e) => (e.event === "exit" ? "stop" : undefined),
    });
    expect(res.status).toBe(200);
    const exit = res.events.find((e) => e.event === "exit");
    expect(exit).toBeTruthy();
    const payload = JSON.parse(exit?.data ?? "{}") as { code: number | null; signal: string | null };
    expect(payload.code).toBe(0);
    expect(payload.signal === null || typeof payload.signal === "number").toBe(true);
    clearTimeout(timer);
    cover("POST", "/api/workspaces/:id/terminal/:termId/write");
  });
});
