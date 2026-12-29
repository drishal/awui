// Group 8: settings, catalog, sessions, search, files and git routes.
// The generated sweep asserts the recorded status/error of each remaining
// route in these areas; the cases after it assert real happy-path shapes.
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import { client } from "../../scripts/contract/http.mjs";
import { cover } from "./support.js";
import { assertResponse, driveRoute, responses, setupSweep, sweepOrder, type SweepContext } from "./sweep.js";
import { routes } from "./support.js";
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

const api = () => client(target.baseUrl);
const core = (path: string) => /(settings|harness|session|search|file|git|workspace|usage|limits|presets|prompts|theme|push|awui|github|race|worktree|pr-stack|devices|mcp\/inventory|chats\/link)/.test(path);
const sweep = sweepOrder(routes().filter((r) => core(r.path) && responses()[`${r.method} ${r.path}`]));

describe("generated core-route answers", () => {
  for (const route of sweep) {
    it(`${route.method} ${route.path} answers the recorded status and error`, async () => {
      assertResponse(await driveRoute(target.baseUrl, route, ctx), route);
    });
  }
});

describe("happy paths", () => {
  it("serves settings, theme and the harness catalog", async () => {
    const settings = await api().get("/api/settings");
    expect(settings.status).toBe(200);
    // The launch sets PORT and AWUI_HERDR, so both beat config.yml: the dialog names them,
    // and neither waits for a restart the environment would undo anyway.
    const view = settings.json<{ launchEditable: boolean; restartPending: string[]; envOverrides: string[] }>();
    expect(view.launchEditable).toBe(true);
    expect(view.envOverrides).toEqual(expect.arrayContaining(["port", "herdr"]));
    expect(view.restartPending).not.toContain("port");
    const theme = await api().get("/api/theme");
    expect(theme.status).toBe(200);
    expect(typeof theme.json<{ source: string }>().source).toBe("string");
    const harnesses = await api().get("/api/harnesses");
    expect(harnesses.status).toBe(200);
    expect(harnesses.json<Array<{ id: string }>>().some((h) => h.id === "fake")).toBe(true);
    const status = await api().get("/api/harnesses/fake/status");
    expect(status.status).toBe(200);
    expect(status.json<{ id: string; available: boolean }>()).toMatchObject({ id: "fake", available: true });
    const models = await api().get(`/api/harnesses/fake/models?workspaceId=${encodeURIComponent(ctx.workspaceId)}`);
    expect(models.status).toBe(200);
    const sessions = await api().get(`/api/harnesses/fake/sessions?workspaceId=${encodeURIComponent(ctx.workspaceId)}`);
    expect(sessions.status).toBe(200);
    cover("GET", "/api/harnesses/:id/models");
    cover("GET", "/api/harnesses/:id/sessions");
  });

  it("searches and previews sessions without starting a harness", async () => {
    const search = await api().get("/api/sessions/search?q=probe");
    expect(search.status).toBe(200);
    expect(search.json<{ results: unknown[] }>().results.length).toBeGreaterThan(0);
    const browse = await api().get("/api/sessions/browse");
    expect(browse.status).toBe(200);
    const query = `harnessId=fake&workspaceId=${encodeURIComponent(ctx.workspaceId)}&sessionId=${encodeURIComponent(`fake:${ctx.nativeId}`)}`;
    const preview = await api().get(`/api/sessions/preview?${query}`);
    expect(preview.status).toBe(200);
    expect(preview.json<{ answer: string }>().answer).toContain("probe");
    const resume = await api().get(`/api/sessions/resume-command?${query}`);
    expect(resume.status).toBe(200);
    expect(resume.json<{ command: string }>().command).toContain("fake --resume");
    cover("GET", "/api/sessions/preview");
    cover("GET", "/api/sessions/resume-command");
  });

  it("lists, reads and searches project files", async () => {
    const files = await api().get(`/api/workspaces/${ctx.workspaceId}/files`);
    expect(files.status).toBe(200);
    expect(files.json<{ files: string[] }>().files).toContain("README.md");
    const file = await api().get(`/api/workspaces/${ctx.workspaceId}/file?path=README.md`);
    expect(file.status).toBe(200);
    expect(file.json<{ text: string }>().text).toBe("contract fixture\n");
    const search = await api().get(`/api/workspaces/${ctx.workspaceId}/search?q=contract`);
    expect(search.status).toBe(200);
    expect(search.json<{ matches: unknown[] }>().matches.length).toBeGreaterThan(0);
    const browse = await api().get("/api/workspaces/browse");
    expect(browse.status).toBe(200);
  });

  it("reads git status, usage and limits", async () => {
    const git = await api().get(`/api/chats/${ctx.chatId}/git`);
    expect(git.status).toBe(200);
    expect(typeof git.json<{ status: { branch: string } }>().status.branch).toBe("string");
    const usage = await api().get("/api/usage?days=7");
    expect(usage.status).toBe(200);
    expect(usage.json<{ days: number }>().days).toBe(7);
    // The setting is off here, so nothing is downloaded and nothing is scored.
    const scores = await api().get("/api/model-scores");
    cover("GET", "/api/model-scores");
    expect([scores.status, scores.json()]).toEqual([200, { enabled: false, models: [] }]);
    const limits = await api().get("/api/limits");
    expect(limits.status).toBe(200);
    expect(Array.isArray(limits.json<{ accounts: unknown[] }>().accounts)).toBe(true);
  });

  it("uploads one new file into the opened project", async () => {
    const uploaded = await api().post(`/api/workspaces/${ctx.workspaceId}/upload?name=note.txt`, Buffer.from("a new file\n"));
    expect(uploaded.status).toBe(201);
    const read = await api().get(`/api/workspaces/${ctx.workspaceId}/file?path=note.txt`);
    expect(read.json<{ text: string }>().text).toBe("a new file\n");
    cover("POST", "/api/workspaces/:id/upload");
  });

  it("refuses a recording in a format it does not take, before any provider is asked", async () => {
    const refused = await api().post("/api/voice/transcribe?mime=text/plain&durationMs=1000", Buffer.from("not audio"), { headers: { "Content-Type": "text/plain" } });
    expect(refused.status).toBe(415);
    expect(refused.json<{ code: string }>().code).toBe("unsupported_audio");
    cover("POST", "/api/voice/transcribe");
  });

  it("refuses to read a reply aloud before a speak model is configured", async () => {
    const refused = await api().post("/api/voice/speak", { text: "hello" });
    expect(refused.status).toBe(409);
    expect(refused.json<{ code: string }>().code).toBe("voice_off");
    const empty = await api().post("/api/voice/speak", { text: "   " });
    expect(empty.status).toBe(400);
    cover("POST", "/api/voice/speak");
  });

  it("adds and deletes a saved prompt", async () => {
    const made = await api().post("/api/prompts", { name: "contract", text: "hello" });
    expect(made.status).toBe(200);
    const id = made.json<{ id: string }>().id;
    expect(id).toBeTruthy();
    const list = await api().get("/api/prompts");
    expect(list.json<{ prompts: unknown[] }>().prompts.length).toBeGreaterThan(0);
    const removed = await api().delete(`/api/prompts/${id}`);
    expect(removed.status).toBe(200);
    cover("POST", "/api/prompts");
    cover("DELETE", "/api/prompts/:id");
  });

  it("saves a benign settings patch", async () => {
    const res = await api().put("/api/settings", { textScale: 1 });
    expect(res.status).toBe(200);
    expect(res.json<{ values: { textScale: number } }>().values.textScale).toBe(1);
  });
});
