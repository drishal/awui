// The mesh's HTTP surface is retired: every old `/api/mesh` path answers 410 with
// the replacement's route, after the same sign-in and settings.manage gate as the
// routes it replaces. The config.yml block is kept opaque and preserved, and the
// rest of the retained TypeScript server (health, harnesses, ordinary chats) still
// serves. Nothing here starts a harness link or a mesh module.
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import request from "supertest";
import { afterEach, describe, expect, it } from "vitest";
import { readUserConfig } from "../../src/server/user-config.js";
import { makeTestApp, signedIn, type TestApp } from "../helpers/app.js";

let t: TestApp | null = null;
afterEach(async () => {
  await t?.close();
  t = null;
});

function settingsDir(text: string): string {
  const dir = mkdtempSync(path.join(tmpdir(), "awui-retired-mesh-"));
  writeFileSync(path.join(dir, "config.yml"), text);
  return dir;
}

describe("the retired /api/mesh surface", () => {
  it("refuses an unauthenticated remote before it says anything about the mesh", async () => {
    t = await makeTestApp({ withPassword: true, allowedHosts: ["box.tail.ts.net"] });
    const res = await request(t.server).get("/api/mesh").set("Host", "box.tail.ts.net");
    expect(res.status).toBe(401);
    expect(res.body.code).toBe("unauthenticated");
  });

  it("answers 410 mesh_retired on the base and every nested path, and points at /api/computers", async () => {
    t = await makeTestApp();
    for (const res of [
      await request(t.server).get("/api/mesh"),
      await request(t.server).get("/api/mesh/tasks"),
      await request(t.server).post("/api/mesh/peers").send({ name: "lab", tls: "lab.internal:4784" }),
    ]) {
      expect(res.status).toBe(410);
      expect(res.body).toEqual({ error: "Retired mesh API; use /api/computers", code: "mesh_retired" });
    }
  });

  it("leaves health, the harness list, and an ordinary chat working", async () => {
    t = await makeTestApp();
    expect((await request(t.server).get("/api/health")).status).toBe(200);
    expect((await request(t.server).get("/api/harnesses")).status).toBe(200);

    const agent = await signedIn(t);
    const ws = (await agent.post("/api/workspaces/open").send({ path: t.project }).expect(200)).body as { id: string };
    const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id }).expect(201)).body as { chatId: string };
    expect(typeof chat.chatId).toBe("string");
    expect((await agent.get(`/api/chats/${chat.chatId}`).expect(200)).body).toMatchObject({ chatId: chat.chatId });
  });
});

describe("the retired mesh config block", () => {
  it("accepts and preserves an old block through an unrelated settings save", async () => {
    const configDir = settingsDir(
      [
        "mesh:",
        "  enabled: true",
        "  name: old-box",
        "  peers:",
        "    - name: lab",
        "      tls: lab.internal:4784",
        "  legacy_alias: keep-me",
        "normalizer:",
        "  enabled: false",
        "show_status_bar: true",
        "",
      ].join("\n"),
    );
    t = await makeTestApp({ withSettings: true, configDir });
    const saved = await signedIn(t).then((agent) => agent.put("/api/settings").send({ showStatusBar: false }).expect(200));
    expect((saved.body as { values: { showStatusBar: boolean } }).values.showStatusBar).toBe(false);
    const text = readFileSync(path.join(configDir, "config.yml"), "utf8");
    expect(text).toContain("mesh:");
    expect(text).toContain("legacy_alias: keep-me");
    expect(text).toContain("lab.internal:4784");
    expect(text).toContain("normalizer:");
    expect(readUserConfig(configDir)?.config.mesh).toBeDefined();
  });

  it("tolerates a scalar alias and keeps it when another setting changes", async () => {
    const configDir = settingsDir("mesh: off\nshow_status_bar: true\n");
    t = await makeTestApp({ withSettings: true, configDir });
    await signedIn(t).then((agent) => agent.put("/api/settings").send({ showStatusBar: false }).expect(200));
    expect(readFileSync(path.join(configDir, "config.yml"), "utf8")).toContain("mesh: off");
  });
});
