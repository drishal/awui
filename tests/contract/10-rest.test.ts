// Group 10: the rest of the generated table. Each route is driven with the
// fixture built by sweep.ts and checked against its recorded status/error.
// The one exception is a GitHub read that the TS server answers with a 500
// when no PR exists; todo.json states why it is not asserted.
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import { client } from "../../scripts/contract/http.mjs";
import { cover, routes } from "./support.js";
import { assertResponse, driveRoute, responses, setupSweep, sweepOrder, type SweepContext } from "./sweep.js";
import type { ContractTarget } from "../../scripts/contract/launch.mjs";

let target: ContractTarget;
let ctx: SweepContext;
beforeAll(async () => {
  const setup = await setupSweep();
  target = setup.target;
  ctx = setup.ctx;
});
afterAll(async () => {
  await target?.stop();
});

const core = /(settings|harness|session|search|file|git|workspace|usage|limits|presets|prompts|theme|push|awui|github|race|worktree|pr-stack|devices|mcp\/inventory|chats\/link)/;
const rest = sweepOrder(routes().filter((r) => !core.test(r.path) && responses()[`${r.method} ${r.path}`]));

describe("remaining generated routes", () => {
  for (const route of rest) {
    it(`${route.method} ${route.path} answers the recorded status and error`, async () => {
      assertResponse(await driveRoute(target.baseUrl, route, ctx), route);
    });
  }
});

describe("remaining happy paths", () => {
  it("lists rooms and routines with bounded shapes", async () => {
    const api = client(target.baseUrl);
    const rooms = await api.get("/api/rooms");
    expect(rooms.status).toBe(200);
    expect(Array.isArray(rooms.json())).toBe(true);
    const room = await api.get(`/api/rooms/${ctx.roomId}`);
    expect(room.status).toBe(200);
    expect(room.json<{ room: { id: string } }>().room.id).toBe(ctx.roomId);
    const routines = await api.get("/api/routines");
    expect(routines.status).toBe(200);
    const runs = await api.get("/api/routines/runs");
    expect(runs.status).toBe(200);
  });

  it("serves the terminal's own document with its wider CSP", async () => {
    const res = await client(target.baseUrl).get("/terminal-shell.html");
    expect(res.status).toBe(200);
    expect(res.headers["cache-control"]).toBe("no-store");
    expect(String(res.headers["content-security-policy"])).toContain("'wasm-unsafe-eval'");
    cover("GET", "/terminal-shell.html");
  });
});
