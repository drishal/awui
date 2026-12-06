// Group 3: guest links are not logins. One link, one browser, a text-only
// history, owner-released messages, and no owner route with a guest cookie.
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import { launchServer, type ContractTarget } from "../../scripts/contract/launch.mjs";
import { client, CookieJar, send } from "../../scripts/contract/http.mjs";
import { cover } from "./support.js";

const project = mkdtempSync(path.join(tmpdir(), "awui-contract-project-"));
let target: ContractTarget;
const owner = () => client(target.baseUrl);
beforeAll(async () => {
  target = await launchServer({ env: { WORKSPACE_ROOTS: project } });
});
afterAll(async () => {
  await target?.stop();
});

async function waitUntil(check: () => Promise<boolean>, timeoutMs = 5_000): Promise<void> {
  const until = Date.now() + timeoutMs;
  while (Date.now() < until) {
    if (await check()) return;
    await new Promise((r) => setTimeout(r, 50));
  }
  throw new Error("condition did not become true");
}

let workspaceId = "";
let chatId = "";
let nativeId = "";
let guestId = "";
let token = "";
const guestA = new CookieJar();

beforeAll(async () => {
  workspaceId = (await owner().post("/api/workspaces/open", { path: project })).json<{ id: string }>().id;
  chatId = (await owner().post("/api/chats", { harnessId: "fake", workspaceId })).json<{ chatId: string }>().chatId;
  await owner().post(`/api/chats/${chatId}/messages`, { text: "a guest can read this answer" });
  await waitUntil(async () => {
    const snap = (await owner().get(`/api/chats/${chatId}`)).json<{ status: string; items: Array<{ kind: string; text?: string }> }>();
    return snap.status === "idle" && snap.items.some((i) => i.kind === "assistant" && (i.text ?? "").length > 0);
  });
  nativeId = String((await owner().get(`/api/chats/${chatId}`)).json<{ sessionId: string }>().sessionId).split(":")[1] ?? "";
});

describe("create and redeem", () => {
  it("mints a 24-hour link whose token is shown only in the create response", async () => {
    const res = await owner().post(`/api/guests/fake/${encodeURIComponent(nativeId)}`, { workspaceId });
    expect(res.status).toBe(200);
    const body = res.json<{ guest: { id: string; title: string; harnessId: string; workspaceName: string; expiresAt: number; browserSession: string }; url: string }>();
    expect(body.guest.id).toMatch(/^[0-9a-f]{32}$/);
    expect(body.guest.harnessId).toBe("fake");
    expect(body.guest.browserSession).toBe("unused");
    expect(body.guest.expiresAt - Date.now()).toBeGreaterThan(23 * 60 * 60_000);
    expect(body.guest.expiresAt - Date.now()).toBeLessThanOrEqual(24 * 60 * 60_000);
    guestId = body.guest.id;
    token = body.url.split("/").at(-1) ?? "";
    expect(token.length).toBeGreaterThan(20);
    const list = await owner().get(`/api/guests/fake/${encodeURIComponent(nativeId)}`);
    expect(list.status).toBe(200);
    expect(list.json<{ guests: Array<{ id: string }> }>().guests.some((g) => g.id === guestId)).toBe(true);
    cover("POST", "/api/guests/:harnessId/:nativeId");
    cover("GET", "/api/guests/:harnessId/:nativeId");
  });

  it("binds one browser and refuses a second", async () => {
    const browser = client(target.baseUrl, guestA);
    const redeem = await browser.post("/api/guests/redeem", { token });
    expect(redeem.status).toBe(200);
    expect(redeem.json<{ guest: { browserSession: string } }>().guest.browserSession).toBe("bound");
    const cookie = String((redeem.headers["set-cookie"] as string[] | undefined)?.[0] ?? "");
    expect(cookie).toMatch(/HttpOnly/);
    expect(cookie).toMatch(/SameSite=Strict/);
    expect(cookie).toMatch(/Max-Age=86400/);
    cover("POST", "/api/guests/redeem");

    const other = await client(target.baseUrl).post("/api/guests/redeem", { token });
    expect(other.status).toBe(403);
    expect(other.json()).toMatchObject({ code: "guest_in_use" });
    const bad = await client(target.baseUrl).post("/api/guests/redeem", { token: "not-a-real-token" });
    expect(bad.status).toBe(410);
    expect(bad.json()).toMatchObject({ code: "guest_expired" });
  });

  it("serves the guest shell", async () => {
    const res = await send(target.baseUrl, `/page-guest/${token}`);
    expect(res.status).toBe(200);
    expect(res.headers["cache-control"]).toBe("no-store");
    expect(res.text).toContain("<html");
    cover("GET", "/page-guest/:token");
  });
});

describe("the guest's own three routes", () => {
  it("shows only the chat's title, harness, workspace name and text history", async () => {
    const browser = client(target.baseUrl, guestA);
    const view = await browser.get("/api/guest");
    expect(view.status).toBe(200);
    const info = view.json<{ id: string; title: string; harnessId: string; workspaceName: string; expiresAt: number }>();
    expect(info.id).toBe(guestId);
    expect(JSON.stringify(info)).not.toContain(project);
    cover("GET", "/api/guest");

    const history = await browser.get("/api/guest/history");
    expect(history.status).toBe(200);
    const body = history.json<{ title: string; harnessId: string; history: Array<{ kind: string; text: string }> }>();
    expect(body.harnessId).toBe("fake");
    expect(body.history.some((i) => i.kind === "user" && i.text === "a guest can read this answer")).toBe(true);
    expect(body.history.every((i) => i.kind === "user" || i.kind === "assistant")).toBe(true);
    expect(body.history.length).toBeLessThanOrEqual(200);
    cover("GET", "/api/guest/history");
  });

  it("queues a message for owner review and caps the queue at 32", async () => {
    const browser = client(target.baseUrl, guestA);
    const offered = await browser.post("/api/guest/messages", { text: "please do this", requestId: "guestmsg1" });
    expect(offered.status).toBe(202);
    expect(offered.json()).toEqual({ accepted: "owner_review" });
    cover("POST", "/api/guest/messages");
    const duplicate = await browser.post("/api/guest/messages", { text: "please do this", requestId: "guestmsg1" });
    expect(duplicate.status).toBe(202);
    const wrongRetry = await browser.post("/api/guest/messages", { text: "another text", requestId: "guestmsg1" });
    expect(wrongRetry.status).toBe(409);
    expect(wrongRetry.json()).toMatchObject({ code: "request_reused" });
    for (let i = 0; i < 31; i++) {
      const res = await browser.post("/api/guest/messages", { text: `queued ${i}`, requestId: `guestmore${i}` });
      expect(res.status).toBe(202);
    }
    const full = await browser.post("/api/guest/messages", { text: "one too many", requestId: "guestoverflow" });
    expect(full.status).toBe(429);
    expect(full.json()).toMatchObject({ code: "guest_queue_limit" });
    const pending = (await browser.get("/api/guest")).json<{ pending: unknown[] }>();
    expect(pending.pending).toHaveLength(32);
  });

  it("lets the owner release one queued message", async () => {
    const view = (await client(target.baseUrl, guestA).get("/api/guest")).json<{ pending: Array<{ id: string; text: string }> }>();
    const message = view.pending.find((m) => m.text === "please do this");
    expect(message).toBeTruthy();
    const sent = await owner().post(`/api/guests/${guestId}/messages/${message?.id}/send`, {});
    expect(sent.status).toBe(200);
    cover("POST", "/api/guests/:id/messages/:messageId/send");
    await waitUntil(async () => {
      const history = (await client(target.baseUrl, guestA).get("/api/guest/history")).json<{ history: Array<{ text: string }> }>();
      return history.history.some((i) => i.text === "please do this");
    });
    const dismissed = await owner().post(`/api/guests/${guestId}/messages/${view.pending.find((m) => m.text === "queued 1")?.id}/dismiss`, {});
    expect(dismissed.status).toBe(200);
    cover("POST", "/api/guests/:id/messages/:messageId/dismiss");
  });
});

describe("the guest cookie is never an owner session", () => {
  it("refuses owner routes on a local server with 401 guest_required", async () => {
    for (const route of ["/api/bootstrap", "/api/sessions", "/api/settings"]) {
      const res = await send(target.baseUrl, route, { headers: { Cookie: guestA.header() } });
      expect(res.status).toBe(401);
      expect(res.json()).toMatchObject({ code: "guest_required" });
      cover("GET", route);
    }
  });

  it("expires at once when the owner revokes the link", async () => {
    const revoked = await owner().delete(`/api/guests/${guestId}`);
    expect(revoked.status).toBe(200);
    cover("DELETE", "/api/guests/:id");
    const view = await client(target.baseUrl, guestA).get("/api/guest");
    expect(view.status).toBe(410);
    expect(view.json()).toMatchObject({ code: "guest_expired" });
    const redeem = await client(target.baseUrl).post("/api/guests/redeem", { token });
    expect(redeem.status).toBe(410);
  });
});
