// A project's icon: a person's pick kept for every device, the repository's own raster logo (never an SVG, never a
// file outside the project), and the glyph of what the folder holds, read from one marker file or from where it is.
import { mkdirSync, symlinkSync, writeFileSync } from "node:fs";
import path from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import { detectKind, findLogo, ProjectIcons, rasterType } from "../../src/server/project-icons.js";
import { makeTestApp, signedIn, tempDir, type TestApp } from "../helpers/app.js";

const PNG = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13, 73, 72, 68, 82]);

let t: TestApp | null = null;
afterEach(async () => {
  await t?.close();
  t = null;
});

describe("what a folder holds", () => {
  it("reads its place first, then its first marker file", async () => {
    const home = tempDir("awui-home-");
    expect(await detectKind(home, home)).toBe("home");
    const pi = path.join(home, ".pi");
    mkdirSync(pi);
    expect(await detectKind(pi, home)).toBe("pi");
    const flake = tempDir("awui-flake-");
    writeFileSync(path.join(flake, "flake.nix"), "{}");
    writeFileSync(path.join(flake, "package.json"), "{}");
    // A flake with a package.json beside it is a Nix project first.
    expect(await detectKind(flake, home)).toBe("nix");
    const node = tempDir("awui-node-");
    writeFileSync(path.join(node, "package.json"), "{}");
    expect(await detectKind(node, home)).toBe("braces");
    expect(await detectKind(tempDir("awui-empty-"), home)).toBeNull();
  });
});

describe("a repository's own logo", () => {
  it("is a raster file by its bytes, inside the project, under the size bound", async () => {
    const root = tempDir("awui-logo-");
    // An SVG named .png is not a raster file.
    writeFileSync(path.join(root, "icon.png"), "<svg xmlns='http://www.w3.org/2000/svg'><script>alert(1)</script></svg>");
    expect(await findLogo(root)).toBeNull();
    writeFileSync(path.join(root, "logo.png"), PNG);
    expect(await findLogo(root)).toEqual({ file: path.join(root, "logo.png"), type: "image/png" });
    expect(rasterType(Buffer.from("GIF89a"))).toBeNull();
  });

  it("never follows a link out of the project", async () => {
    const outside = tempDir("awui-outside-");
    writeFileSync(path.join(outside, "secret.png"), PNG);
    const root = tempDir("awui-linked-");
    symlinkSync(path.join(outside, "secret.png"), path.join(root, "icon.png"));
    expect(await findLogo(root)).toBeNull();
  });
});

describe("a person's pick", () => {
  it("is kept across a restart, cleaned, and cleared", async () => {
    const dir = tempDir("awui-icons-");
    const store = await ProjectIcons.open(dir, "");
    expect(await store.setPick("w1", { text: "🦀🦀🦀", hue: 5 })).toEqual({ text: "🦀🦀", hue: 5 });
    const again = await ProjectIcons.open(dir, "");
    expect((await again.iconOf({ id: "w1", path: tempDir("awui-p-") }))?.pick).toEqual({ text: "🦀🦀", hue: 5 });
    await again.setPick("w1", null);
    expect(await (await ProjectIcons.open(dir, "")).iconOf({ id: "w1", path: tempDir("awui-p-") })).toBeNull();
  });

  it("is set and cleared through the routes, rides on the session list, and the logo is served by workspace", async () => {
    t = await makeTestApp();
    const agent = await signedIn(t);
    writeFileSync(path.join(t.project, "flake.nix"), "{}");
    const ws = (await agent.post("/api/workspaces/open").send({ path: t.project })).body.id as string;
    const listed = async () => ((await agent.get("/api/sessions").query({ path: t!.project })).body.icons ?? {})[ws];
    expect(await listed()).toEqual({ kind: "nix" });
    expect((await agent.get(`/api/workspaces/${ws}/logo`)).status).toBe(404);

    const put = await agent.put(`/api/workspaces/${ws}/icon`).send({ glyph: "flask", hue: 2 });
    expect(put.status).toBe(200);
    expect(put.body.icon).toEqual({ kind: "nix", pick: { glyph: "flask", hue: 2 } });
    expect(await listed()).toEqual({ kind: "nix", pick: { glyph: "flask", hue: 2 } });
    // A glyph outside the set, or a glyph and text at once, is refused.
    expect((await agent.put(`/api/workspaces/${ws}/icon`).send({ glyph: "skull" })).status).toBe(400);
    expect((await agent.put(`/api/workspaces/${ws}/icon`).send({ glyph: "nix", text: "A" })).status).toBe(400);
    expect((await agent.delete(`/api/workspaces/${ws}/icon`)).body.icon).toEqual({ kind: "nix" });
  });

  it("serves a logo as the type its bytes say, with nosniff", async () => {
    t = await makeTestApp();
    const agent = await signedIn(t);
    writeFileSync(path.join(t.project, "logo.png"), PNG);
    const ws = (await agent.post("/api/workspaces/open").send({ path: t.project })).body.id as string;
    const res = await agent.get(`/api/workspaces/${ws}/logo`);
    expect(res.status).toBe(200);
    expect(res.headers["content-type"]).toBe("image/png");
    expect(res.headers["x-content-type-options"]).toBe("nosniff");
  });
});
