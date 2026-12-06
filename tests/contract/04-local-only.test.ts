// Group 4: the route generator finds every machine-only route in app.ts and
// this file makes a 403 case for each. A proxy header makes a loopback socket
// non-local; the caller still signs in, so only the machine-only gate can
// refuse the request.
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import { launchServer, type ContractTarget } from "../../scripts/contract/launch.mjs";
import { client, send } from "../../scripts/contract/http.mjs";
import { coverRoute, fill, routes, type Route } from "./support.js";

const USER = "contract-user";
const PASS = "correct horse battery staple";
const proxy = { "X-Forwarded-For": "10.4.5.6" };
let target: ContractTarget;
let cookie = "";
let chatId = "";
const project = mkdtempSync(path.join(tmpdir(), "awui-contract-project-"));

beforeAll(async () => {
  target = await launchServer({ env: { AUTH_USERNAME: USER, AUTH_PASSWORD: PASS, WORKSPACE_ROOTS: project } });
  const login = await client(target.baseUrl).post("/api/login", { username: USER, password: PASS }, { headers: proxy });
  expect(login.status).toBe(200);
  cookie = String((login.headers["set-cookie"] as string[] | undefined)?.[0]?.split(";")[0] ?? "");
  const api = client(target.baseUrl);
  const workspaceId = (await api.post("/api/workspaces/open", { path: project })).json<{ id: string }>().id;
  chatId = (await api.post("/api/chats", { harnessId: "fake", workspaceId })).json<{ chatId: string }>().chatId;
});
afterAll(async () => {
  await target?.stop();
});

/** A body that passes Zod, so the machine-only check is what answers 403. */
function bodyOf(route: Route): unknown {
  if (route.path === "/api/races/:id/winner") return { chatId: "any-chat", mode: "apply" };
  if (route.path.endsWith("/git/stage") || route.path.endsWith("/git/unstage")) return { paths: ["file.txt"] };
  if (route.path.endsWith("/git/commit")) return { message: "contract" };
  if (route.path.endsWith("/tasks/:taskId/review")) return { decision: "apply", workspaceId: "any-workspace" };
  if (route.path === "/api/settings/acp/detect") return { commands: ["node"] };
  if (route.path === "/api/settings") return { harnessLaunch: [{ id: "fake" }] };
  if (route.path.includes("/github/pr")) return { base: "main", title: "contract" };
  if (route.path.includes("/pr-stack") && route.path.endsWith("/merge")) return {};
  if (route.path.includes("/pr-stack")) return { base: "main", title: "contract" };
  if (route.path.endsWith("/checkout-pr")) return { pr: 1, name: "contract" };
  return {};
}

const localOnly = routes().filter((route) => route.localOnly);
describe("machine-only routes", () => {
  expect(localOnly.length).toBeGreaterThan(0);

  for (const route of localOnly) {
    it(`${route.method} ${route.path} answers 403 local_only to a proxied client`, async () => {
      const url = fill(route.path, route.path.includes("/git/") ? { id: chatId } : {});
      const res = await send(target.baseUrl, url, {
        method: route.method,
        headers: { ...proxy, Cookie: cookie },
        body: route.method === "GET" ? undefined : bodyOf(route),
      });
      expect(res.status).toBe(403);
      expect(res.json()).toMatchObject({ code: "local_only" });
      coverRoute(route);
    });
  }

  it("lets this machine use the same ACP command detector", async () => {
    const res = await client(target.baseUrl).post("/api/settings/acp/detect", { commands: ["definitely-not-a-program-98234"] });
    expect(res.status).toBe(200);
    expect(res.json()).toMatchObject({ found: { "definitely-not-a-program-98234": false } });
  });

  it("refuses a proxied client before it can read a machine-only route", async () => {
    const res = await send(target.baseUrl, "/api/settings/acp/registry", { headers: { ...proxy, Cookie: cookie } });
    expect(res.status).toBe(403);
    expect(res.json()).toMatchObject({ code: "local_only" });
  });
});
