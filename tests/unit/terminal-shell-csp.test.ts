// The terminal frame's own Content-Security-Policy: it may compile WebAssembly (its screen engine is wasm) and nothing
// more than the app's own policy allows. In particular no inline style, no eval, nothing from outside this origin.
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import request from "supertest";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { makeTestApp, type TestApp } from "../helpers/app.js";

describe("/terminal-shell.html", () => {
  let web: string;
  let t: TestApp;
  beforeEach(async () => {
    web = mkdtempSync(path.join(os.tmpdir(), "awui-web-"));
    mkdirSync(path.join(web, "assets"));
    writeFileSync(path.join(web, "index.html"), "<!doctype html><title>awui</title>");
    writeFileSync(path.join(web, "terminal-shell.html"), "<!doctype html><title>Terminal</title><div id=terminal></div>");
    t = await makeTestApp({ webDir: web });
  });
  afterEach(async () => {
    await t.close();
    rmSync(web, { recursive: true, force: true });
  });

  it("allows scripts from this origin and WebAssembly, styles from this origin only, and no inline style or eval", async () => {
    const res = await request(t.server).get("/terminal-shell.html");
    expect(res.status).toBe(200);
    const csp = String(res.headers["content-security-policy"]);
    const directive = (name: string) => csp.split(";").map((d) => d.trim()).find((d) => d.startsWith(`${name} `)) ?? "";
    expect(directive("script-src")).toBe("script-src 'self' 'wasm-unsafe-eval'");
    expect(directive("style-src")).toBe("style-src 'self'");
    expect(csp).not.toContain("unsafe-inline");
    expect(csp).not.toMatch(/'unsafe-eval'/);
    expect(directive("default-src")).toBe("default-src 'none'");
    expect(directive("connect-src")).toBe("connect-src 'self'");
    expect(directive("frame-ancestors")).toBe("frame-ancestors 'self'");
  });

  it("is the only page that may compile WebAssembly: the app's own policy does not carry it", async () => {
    const res = await request(t.server).get("/");
    const csp = String(res.headers["content-security-policy"] ?? "");
    expect(csp).not.toContain("wasm-unsafe-eval");
  });
});
