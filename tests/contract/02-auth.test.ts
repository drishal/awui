// Group 2: the trust and auth contract from docs/security.md. Every case drives
// a real socket: Host/Origin/proxy headers and, where possible, a real LAN peer
// are what decide "local" — not a unit-level call into the Security class.
import { existsSync, readFileSync } from "node:fs";
import { networkInterfaces } from "node:os";
import path from "node:path";
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import { launchServer, type ContractTarget, type LaunchOptions } from "../../scripts/contract/launch.mjs";
import { client, CookieJar, send } from "../../scripts/contract/http.mjs";
import { cover } from "./support.js";

const USER = "contract-user";
const PASS = "correct horse battery staple";
const SERVE_HOST = "box.tail.ts.net";
const TAIL_USER = "one@tail.ts.net";
const extra: ContractTarget[] = [];
afterAll(async () => {
  await Promise.all(extra.splice(0).map((t) => t.stop()));
});

async function withTarget(options: LaunchOptions, run: (target: ContractTarget) => Promise<void>): Promise<void> {
  const target = await launchServer(options);
  extra.push(target);
  await run(target);
}

async function withoutTarget(options: LaunchOptions, run: (target: ContractTarget) => Promise<void>): Promise<void> {
  const target = await launchServer(options);
  try {
    await run(target);
  } finally {
    await target.stop();
  }
}

const password = { AUTH_USERNAME: USER, AUTH_PASSWORD: PASS };
const serve = { ...password, ALLOWED_HOSTS: SERVE_HOST, ALLOWED_TAILSCALE_USERS: `${TAIL_USER},two@tail.ts.net` };
const serveHeaders = (target: ContractTarget, user = TAIL_USER) => ({ Host: `${SERVE_HOST}:${target.port}`, "Tailscale-User-Login": user });
const proxy = { "X-Forwarded-For": "10.1.2.3" };
const cookieOf = (res: { headers: Record<string, string | string[] | undefined> }): string => String((res.headers["set-cookie"] as string[] | undefined)?.[0] ?? "");
const nonLoopbackIp = Object.values(networkInterfaces()).flatMap((list) => list ?? []).find((a) => a.family === "IPv4" && !a.internal)?.address;

let local: ContractTarget;
let remote: ContractTarget;
beforeAll(async () => {
  local = await launchServer();
  remote = await launchServer({ env: serve });
});
afterAll(async () => {
  await local?.stop();
  await remote?.stop();
});

describe("the local rule", () => {
  it("lets this machine read owner routes without a login", async () => {
    const res = await client(local.baseUrl).get("/api/bootstrap");
    expect(res.status).toBe(200);
    expect(res.json<{ auth: { mode: string; username: string | null; remoteEnabled: boolean } }>().auth).toEqual({ mode: "local", username: null, remoteEnabled: false });
    cover("GET", "/api/bootstrap");
  });

  it("refuses proxy headers, a foreign Host, a cross-site Origin and a fake local Host from a LAN peer", async () => {
    const proxied = await send(local.baseUrl, "/api/bootstrap", { headers: proxy });
    expect(proxied.status).toBe(403);
    expect(proxied.json()).toMatchObject({ code: "remote_disabled" });
    const foreign = await send(local.baseUrl, "/api/health", { headers: { Host: "evil.example:1234" } });
    expect(foreign.status).toBe(403);
    expect(foreign.json()).toMatchObject({ code: "host_not_allowed" });
    const origin = await send(local.baseUrl, "/api/health", { headers: { Origin: "http://evil.example" } });
    expect(origin.status).toBe(403);
    expect(origin.json()).toMatchObject({ code: "origin_not_allowed" });
    const cross = await send(local.baseUrl, "/api/health", { headers: { "Sec-Fetch-Site": "cross-site" } });
    expect(cross.status).toBe(403);
    expect(cross.json()).toMatchObject({ code: "cross_site" });
    if (!nonLoopbackIp) return;
    // A LAN peer cannot become local by naming a loopback Host. This needs a
    // server bound to 0.0.0.0; the no-password one above only listens on lo.
    await withoutTarget({ host: "0.0.0.0", env: password }, async (target) => {
      const lanBase = `http://${nonLoopbackIp}:${target.port}`;
      const faked = await send(lanBase, "/api/bootstrap", { headers: { Host: `127.0.0.1:${target.port}` } });
      expect(faked.status).toBe(401);
      expect(faked.json()).toMatchObject({ code: "unauthenticated" });
    });
  });
});

describe("password sessions", () => {

  it("rejects wrong credentials and signs the right ones into a host-bound cookie", async () => {
    const bad = await client(remote.baseUrl).post("/api/login", { username: USER, password: "nope" }, { headers: serveHeaders(remote) });
    expect(bad.status).toBe(401);
    expect(bad.json()).toMatchObject({ code: "bad_credentials" });
    expect(bad.headers["set-cookie"]).toBeUndefined();
    const browser = client(remote.baseUrl);
    const ok = await browser.post("/api/login", { username: USER, password: PASS }, { headers: serveHeaders(remote) });
    expect(ok.status).toBe(200);
    expect(ok.json()).toEqual({ ok: true, username: USER });
    const cookie = cookieOf(ok);
    expect(cookie).toMatch(/HttpOnly/);
    expect(cookie).toMatch(/SameSite=Strict/);
    expect(cookie).toMatch(/Path=\//);
    expect(cookie).toMatch(/Max-Age=2592000/);
    expect(cookie).toMatch(/Secure/);
    // The cookie value is `<base64url(JSON)>.<signature>`, and base64url holds no
    // dot, so the last dot is the one delimiter. Decoding the whole value and
    // searching for the JSON's closing brace let a signature byte that happens to
    // decode to `}` move the cut, which made this assertion flaky.
    const value = String(/^[^=]+=([^;]+)/.exec(cookie)?.[1] ?? "");
    const dot = value.lastIndexOf(".");
    expect(dot).toBeGreaterThan(0);
    expect(value.slice(dot + 1)).not.toBe("");
    const payload = JSON.parse(Buffer.from(value.slice(0, dot), "base64url").toString("utf8")) as { v: number; h: string; f: string; n: string };
    expect(payload.v).toBe(2);
    expect(payload.h).toBe(`${SERVE_HOST}:${remote.port}`);
    expect(payload.n.length).toBeGreaterThan(8);
    cover("POST", "/api/login");

    const signed = await browser.get("/api/bootstrap", { headers: serveHeaders(remote) });
    expect(signed.status).toBe(200);
    expect(signed.json<{ auth: { mode: string; username: string; remoteEnabled: boolean } }>().auth).toEqual({ mode: "password", username: USER, remoteEnabled: true });
    // The same cookie cannot be used from another authority.
    const otherHost = await client(remote.baseUrl).get("/api/bootstrap", { headers: { ...proxy, Cookie: cookie.split(";")[0] as string } });
    expect(otherHost.status).toBe(401);
    expect(otherHost.json()).toMatchObject({ code: "unauthenticated", auth: "password" });
    // A password login is still refused when the server has no configured login.
    const none = await launchServer();
    try {
      const missing = await client(none.baseUrl).post("/api/login", { username: USER, password: PASS });
      expect(missing.status).toBe(404);
      expect(missing.json()).toMatchObject({ code: "not_found" });
    } finally {
      await none.stop();
    }
  });

  it("voids a copied cookie after sign-out and remembers it in the state folder", async () => {
    const jar = new CookieJar();
    const signIn = await client(remote.baseUrl, jar).post("/api/login", { username: USER, password: PASS }, { headers: serveHeaders(remote) });
    expect(signIn.status).toBe(200);
    const copy = jar.header();
    const out = await client(remote.baseUrl, jar).post("/api/logout", {}, { headers: serveHeaders(remote) });
    expect(out.status).toBe(200);
    expect(cookieOf(out)).toMatch(/Max-Age=0/);
    expect(out.headers["cache-control"]).toBe("no-store");
    cover("POST", "/api/logout");
    const replay = await send(remote.baseUrl, "/api/bootstrap", { headers: { ...serveHeaders(remote), Cookie: copy } });
    expect(replay.status).toBe(401);
    if (!remote.external) {
      // The state-file writer is fire-and-forget on logout, so the listing may land a tick later.
      const file = path.join(remote.stateDir as string, "signed-out.json");
      for (let i = 0; i < 20 && !existsSync(file); i++) await new Promise((r) => setTimeout(r, 50));
      expect(existsSync(file)).toBe(true);
    }
  });
});

describe("lockout", () => {
  it("locks a peer address after five wrong tries and reports the retry time", async () => {
    await withTarget({ host: "0.0.0.0", env: password }, async (target) => {
      for (let i = 0; i < 5; i++) {
        const bad = await client(target.baseUrl).post("/api/login", { username: USER, password: "wrong" }, { headers: proxy });
        expect(bad.status).toBe(401);
      }
      const locked = await client(target.baseUrl).post("/api/login", { username: USER, password: PASS }, { headers: proxy });
      expect(locked.status).toBe(429);
      expect(locked.json<{ code: string; retryAfter: number }>()).toMatchObject({ code: "locked" });
      expect(Number(locked.headers["retry-after"])).toBeGreaterThan(800);
      expect(locked.json<{ retryAfter: number }>().retryAfter).toBeLessThanOrEqual(900);
      // The lock is per TCP peer. Another peer on this machine is not locked.
      if (nonLoopbackIp) {
        const lanBase = `http://${nonLoopbackIp}:${target.port}`;
        const other = await client(lanBase).post("/api/login", { username: USER, password: PASS }, { headers: { Host: `${nonLoopbackIp}:${target.port}` } });
        expect(other.status).toBe(200);
      }
    });
  });

  it("locks a tailnet login, not every device behind Serve", async () => {
    await withTarget({ env: serve }, async (target) => {
      for (let i = 0; i < 5; i++) {
        const bad = await client(target.baseUrl).post("/api/login", { username: USER, password: "wrong" }, { headers: serveHeaders(target) });
        expect(bad.status).toBe(401);
      }
      const locked = await client(target.baseUrl).post("/api/login", { username: USER, password: PASS }, { headers: serveHeaders(target) });
      expect(locked.status).toBe(429);
      expect(locked.json()).toMatchObject({ code: "locked" });
      const other = await client(target.baseUrl).post("/api/login", { username: USER, password: PASS }, { headers: serveHeaders(target, "two@tail.ts.net") });
      expect(other.status).toBe(200);
    });
  });
});

describe("allowed hosts and tailnet users", () => {
  it("refuses unlisted hosts and tailnet logins", async () => {
    await withTarget({ env: serve }, async (target) => {
      const unknown = await send(target.baseUrl, "/api/health", { headers: { Host: `evil.example:${target.port}` } });
      expect(unknown.status).toBe(403);
      expect(unknown.json()).toMatchObject({ code: "host_not_allowed" });
      const noUser = await send(target.baseUrl, "/api/bootstrap", { headers: { Host: `${SERVE_HOST}:${target.port}` } });
      expect(noUser.status).toBe(403);
      expect(noUser.json()).toMatchObject({ code: "tailscale_user_denied" });
      const denied = await send(target.baseUrl, "/api/bootstrap", { headers: serveHeaders(target, "stranger@tail.ts.net") });
      expect(denied.status).toBe(403);
      expect(denied.json()).toMatchObject({ code: "tailscale_user_denied" });
    });
  });

  it("refuses remote access entirely when no login is configured, even for ALLOWED_HOSTS", async () => {
    // Without a login, remote access is not served at all: the server refuses
    // to start with a host or ALLOWED_HOSTS that would open it to other devices.
    let failure = "";
    try {
      await launchServer({ env: { ALLOWED_HOSTS: SERVE_HOST } });
    } catch (error) {
      failure = String(error);
    }
    expect(failure).toMatch(/server exited/);
    const logFile = /see (\S+)/.exec(failure)?.[1];
    if (logFile) expect(readFileSync(logFile, "utf8")).toContain("need a login");
  });

  it("accepts a real LAN peer when bound to 0.0.0.0 with a password", async () => {
    if (!nonLoopbackIp) return;
    await withoutTarget({ host: "0.0.0.0", env: password }, async (target) => {
      const base = `http://${nonLoopbackIp}:${target.port}`;
      const jar = new CookieJar();
      const anon = await client(base, jar).get("/api/bootstrap", { headers: { Host: `${nonLoopbackIp}:${target.port}` } });
      expect(anon.status).toBe(401);
      const login = await client(base, jar).post("/api/login", { username: USER, password: PASS }, { headers: { Host: `${nonLoopbackIp}:${target.port}` } });
      expect(login.status).toBe(200);
      expect(cookieOf(login)).not.toMatch(/Secure/);
      const me = await client(base, jar).get("/api/bootstrap", { headers: { Host: `${nonLoopbackIp}:${target.port}` } });
      expect(me.status).toBe(200);
      expect(me.json<{ auth: { mode: string } }>().auth.mode).toBe("password");
    });
  });
});

describe("limited invitation sessions", () => {
  it("signs in with the one-time secret and resolves grants on every request", async () => {
    await withTarget({ env: serve }, async (target) => {
      const owner = client(target.baseUrl);
      const headers = serveHeaders(target);
      const signedIn = await owner.post("/api/login", { username: USER, password: PASS }, { headers });
      expect(signedIn.status).toBe(200);
      const created = await owner.post("/api/invites", { name: "Phone", grants: ["chat.read"] }, { headers });
      expect(created.status).toBe(201);
      const { invite, secret, url } = created.json<{ invite: { id: string; grants: string[] }; secret: string; url: string }>();
      expect(invite.grants).toEqual(["chat.read"]);
      expect(secret.length).toBeGreaterThan(20);
      expect(url).toContain(`invite=${invite.id}`);
      cover("POST", "/api/invites");
      const list = await owner.get("/api/invites", { headers });
      expect(list.status).toBe(200);
      expect(JSON.stringify(list.json())).not.toContain(secret);
      cover("GET", "/api/invites");

      const limited = client(target.baseUrl);
      const signIn = await limited.post("/api/login", { invite: invite.id, inviteSecret: secret }, { headers });
      expect(signIn.status).toBe(200);
      expect(signIn.json()).toEqual({ ok: true, limited: true });
      const boot = await limited.get("/api/bootstrap", { headers });
      expect(boot.status).toBe(200);
      expect(boot.json<{ grants: string[] }>().grants).toEqual(["chat.read"]);
      const refused = await limited.get("/api/settings", { headers });
      expect(refused.status).toBe(403);
      expect(refused.json()).toMatchObject({ code: "missing_grant", grant: "settings.manage" });
      cover("GET", "/api/settings");

      await owner.patch(`/api/invites/${invite.id}`, { grants: ["chat.read", "settings.manage"] }, { headers });
      cover("PATCH", "/api/invites/:id");
      expect((await limited.get("/api/settings", { headers })).status).toBe(200);
      expect((await owner.delete(`/api/invites/${invite.id}`, { headers })).status).toBe(200);
      cover("DELETE", "/api/invites/:id");
      const revoked = await limited.get("/api/settings", { headers });
      expect(revoked.status).toBe(403);
      expect(revoked.json()).toMatchObject({ code: "missing_grant" });
    });
  });
});
