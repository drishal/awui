// Shared setup for the generated happy/error sweep over the routes that do not
// appear in an earlier group. It builds a small real git project, one fake chat,
// one room and one terminal so each route can be driven over HTTP without a
// harness CLI or a model call.
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { expect } from "vitest";
import { launchServer, type ContractTarget } from "../../scripts/contract/launch.mjs";
import { client, type Reply } from "../../scripts/contract/http.mjs";
import { coverRoute, type Route } from "./support.js";

export interface SweepContext {
  project: string;
  workspaceId: string;
  chatId: string;
  nativeId: string;
  botId: string;
  roomId: string;
  terminalId: string;
}

export interface ExpectedRoute {
  status: number;
  code?: string;
}

export function responses(): Record<string, ExpectedRoute> {
  const file = path.resolve(import.meta.dirname, "route-responses.json");
  return JSON.parse(readFileSync(file, "utf8")) as Record<string, ExpectedRoute>;
}

export async function setupSweep(): Promise<{ target: ContractTarget; ctx: SweepContext }> {
  const project = mkdtempSync(path.join(tmpdir(), "awui-contract-project-"));
  const git = (...args: string[]) => {
    const result = spawnSync("git", ["-C", project, ...args], { encoding: "utf8" });
    expect(result.status, `git ${args.join(" ")}: ${result.stderr}`).toBe(0);
  };
  git("init", "-q");
  git("config", "user.email", "contract@example.test");
  git("config", "user.name", "Contract");
  writeFileSync(path.join(project, "README.md"), "contract fixture\n");
  git("add", "README.md");
  git("commit", "-qm", "fixture");
  const target = await launchServer({ env: { WORKSPACE_ROOTS: project } });
  const api = client(target.baseUrl);
  const workspaceId = (await api.post("/api/workspaces/open", { path: project })).json<{ id: string }>().id;
  const chat = (await api.post("/api/chats", { harnessId: "fake", workspaceId })).json<{ chatId: string; sessionId: string }>();
  await api.post(`/api/chats/${chat.chatId}/messages`, { text: "probe" });
  for (let i = 0; i < 100; i++) {
    if ((await api.get(`/api/chats/${chat.chatId}`)).json<{ status: string }>().status === "idle") break;
    await new Promise((r) => setTimeout(r, 50));
  }
  const botId = (await api.post("/api/bots", { name: "Contract Bot", harnessId: "fake" })).json<{ id: string }>().id;
  const room = await api.post("/api/rooms", {
    name: "Contract room",
    workspaceId,
    members: [{ botId, handle: "lead", rank: 0, canLead: true, consultable: false, consultants: [] }],
  });
  expect(room.status).toBe(201);
  const roomId = room.json<{ room: { id: string } }>().room.id;
  const terminalId = (await api.post(`/api/workspaces/${workspaceId}/terminal`, { cols: 80, rows: 24 })).json<{ id: string }>().id;
  return { target, ctx: { project, workspaceId, chatId: chat.chatId, nativeId: chat.sessionId.split(":")[1] ?? "", botId, roomId, terminalId } };
}

/** Fill named params with the ids of this fixture; unknown ids stay missing on purpose. */
export function fillSweep(route: string, ctx: SweepContext): string {
  const values: Record<string, string> = {
    harnessId: "fake", nativeId: ctx.nativeId, workspaceId: ctx.workspaceId, chatId: ctx.chatId,
    termId: ctx.terminalId, requestId: "r1", taskId: "t1", turnId: "t1", turn: "1",
    renderId: "a".repeat(32), messageId: "m1", threadId: "t1", changeId: "c1",
    pasteId: "p1", stackId: "s1", ownerId: ctx.botId, kind: "bot", name: "p1",
    memberId: "m1", sideId: "s1", guestId: "g1", key: "k1", toolId: "t1", runId: "r1",
  };
  return route.replace(/:([A-Za-z_][A-Za-z0-9_]*)/g, (_, name: string) => {
    if (name === "id") {
      if (route.startsWith("/api/chats/")) return ctx.chatId;
      if (route.startsWith("/api/workspaces/")) return ctx.workspaceId;
      if (route.startsWith("/api/rooms/")) return ctx.roomId;
      if (route.startsWith("/api/bots/")) return ctx.botId;
    }
    return values[name] ?? "missing";
  });
}

/** GETs first; routes that dispose or rename state run last so earlier cases see the fixture. */
export function sweepOrder(routes: Route[]): Route[] {
  const risk = (route: Route) => (/dispose|restart|handoff|\/side|worktrees|upload|icon|prompts/.test(route.path) ? 2 : route.method === "GET" ? 0 : 1);
  return [...routes].sort((a, b) => risk(a) - risk(b) || a.path.localeCompare(b.path) || a.method.localeCompare(b.method));
}

export async function driveRoute(baseUrl: string, route: Route, ctx: SweepContext): Promise<Reply> {
  return client(baseUrl).request(fillSweep(route.path, ctx), { method: route.method, body: route.method === "GET" ? undefined : {} });
}

export function assertResponse(res: Reply, route: Route): void {
  const expected = responses()[`${route.method} ${route.path}`];
  if (!expected) throw new Error(`no recorded answer for ${route.method} ${route.path}`);
  expect(res.status, `${route.method} ${route.path}`).toBe(expected.status);
  if (expected.code !== undefined) {
    let code: string | undefined;
    try { code = res.json<{ code?: string }>().code; } catch { /* non-JSON answer */ }
    expect(code, `${route.method} ${route.path}`).toBe(expected.code);
  }
  coverRoute(route);
}
