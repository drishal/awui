// The /api/mesh surface as the Node server ships it (app.ts): a mounted REST
// router when the app is built with mesh deps (makeTestApp's `mesh:` option),
// and the express default 404 handler when it is not — most tests, and any
// server whose config.yml leaves the mesh unset. The routes themselves are
// covered by tests/unit/mesh-*.test.ts; this file pins only the mounting
// contract: absent deps means no route, present deps means the router answers
// its honest GET and refuses a mutating verb while the mesh is off.
import request from "supertest";
import { afterEach, describe, expect, it } from "vitest";
import { makeTestApp, type TestApp } from "../helpers/app.js";

let t: TestApp | null = null;
afterEach(async () => {
  await t?.close();
  t = null;
});

describe("the /api/mesh mount", () => {
  it("answers 404 without the mesh deps, like every feature this app was built without", async () => {
    t = await makeTestApp();
    expect((await request(t.server).get("/api/mesh")).status).toBe(404);
  });

  it("answers the router's honest GET with the mesh on, and a mutating verb works", async () => {
    t = await makeTestApp({ mesh: { enabled: () => true } });
    const view = (await request(t.server).get("/api/mesh")).body as { enabled: boolean; pending: unknown[]; approvals: unknown[]; listen: unknown };
    expect(view.enabled).toBe(true);
    expect(view.pending).toEqual([]);
    expect(view.approvals).toEqual([]);
    expect(view.listen).toBeNull();
    const added = await request(t.server).post("/api/mesh/peers").send({ name: "lab", tls: "lab.internal:4784" });
    expect(added.status).toBe(200);
    expect(added.body).toEqual({ added: true });
  });

  it("answers the honest GET with the mesh off too, while the mutating verb still refuses", async () => {
    t = await makeTestApp({ mesh: { enabled: () => false } });
    const view = (await request(t.server).get("/api/mesh")).body as { enabled: boolean; listen: unknown };
    expect(view.enabled).toBe(false);
    expect(view.listen).toBeNull();
    const refused = await request(t.server).post("/api/mesh/invites").send({ policy: "worker" });
    expect(refused.status).toBe(409);
    expect(refused.body.code).toBe("mesh_off");
  });
});
