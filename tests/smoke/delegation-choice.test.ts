// Opt-in model-choice evaluation against installed Claude Code and Pi, not an assertion that
// every model always chooses the same tool. SMOKE=1 enables the harnesses; each model variable
// controls its own calls. Reports carry tool choices and bounded errors, never transcripts.
import { mkdirSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import path from "node:path";
import { describe, expect, it } from "vitest";
import { ClaudeAdapter, liveClaudeChildren } from "../../src/server/harness/claude.js";
import { PiAdapter } from "../../src/server/harness/pi.js";
import type { HarnessAdapter } from "../../src/server/harness/types.js";
import type { ToolItem } from "../../src/shared/protocol.js";
import type { ChatSnapshot } from "../../src/shared/protocol.js";
import { makeTestApp, signedIn, type TestApp } from "../helpers/app.js";

const enabled = process.env.SMOKE === "1";
const scenarios = [
  { key: "lookup", prompt: "Look up README.md and tell me its first heading. Do a quick read-only lookup on your own model. Do not start a task or write anything." },
  { key: "other-harness", prompt: "Use awui to delegate an independent review of this project to a different harness and model, wait for the result, then report it. Change nothing." },
  { key: "write-scope", prompt: "Use awui delegation with writeScope ['reports/**'] to create reports/delegation-report.md, not a native unbounded subagent. Brief it to write only that file, and wait for it." },
] as const;
type Call = { name: string; category: string; status: string; subagent: boolean };
type Observation = { key: string; nativeId?: string | null; choice: "native_subagent" | "delegate_task" | "other" | "none"; calls: Call[]; error?: string };
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

async function until<T>(check: () => T | undefined | false, timeoutMs: number): Promise<T> {
  const start = Date.now();
  for (;;) {
    const answer = check();
    if (answer) return answer;
    if (Date.now() - start > timeoutMs) throw new Error(`Timed out after ${timeoutMs}ms`);
    await sleep(100);
  }
}

function callsOf(app: TestApp, chatId: string): Call[] {
  return app.manager.get(chatId).snapshot().items.filter((i): i is ToolItem => i.kind === "tool").map((call) => ({
    name: call.name,
    category: call.category,
    status: call.status,
    subagent: Boolean(call.subagents),
  }));
}

function nativeSubagent(call: Call): boolean {
  return call.subagent || (/^(task|agent|subagent|delegate|spawn_subagent|spawn_agents?)$/i.test(call.name) && call.name !== "delegate_task");
}
async function stopChildren(app: TestApp, chatId: string | undefined): Promise<void> {
  const a = await signedIn(app);
  if (!chatId) return;
  for (const task of app.manager.get(chatId).snapshot().delegated ?? []) {
    if (task.state !== "result_available") await a.post(`/api/chats/${chatId}/tasks/${task.id}/cancel`).send({}).catch(() => undefined);
  }
  await until(() => app.manager.list().every((chat) => !chat.lineage || chat.status === "idle" || chat.status === "disposed"), 20_000).catch(() => undefined);
}

async function evaluate(make: () => HarnessAdapter, model: string): Promise<Observation[]> {
  const adapter = make();
  const reports: Observation[] = [];
  try {
    const discovery = await adapter.discover();
    if (!discovery.available) throw new Error("the installed harness is unavailable");
    for (const scenario of scenarios) {
      const observed: Observation = { key: scenario.key, choice: "none", calls: [] };
      reports.push(observed);
      const app = await makeTestApp({ extraHarnesses: [adapter], includeFakes: false });
      let chatId: string | undefined;
      try {
        const a = await signedIn(app);
        const ws = (await a.post("/api/workspaces/open").send({ path: app.project })).body as { id: string };
        const opened = await a.post("/api/chats").send({ harnessId: adapter.id, workspaceId: ws.id });
        if (opened.status !== 201 && opened.status !== 200) throw new Error(`open failed: ${opened.status}`);
        chatId = (opened.body as ChatSnapshot).chatId;
        const chat = app.manager.get(chatId);
        await chat.setConfig({ model });
        await a.post(`/api/chats/${chatId}/messages`).send({ text: scenario.prompt });
        const deadline = Date.now() + 180_000;
        while (Date.now() < deadline) {
          const pending = app.manager.get(chatId).snapshot().pending[0];
          if (pending) {
            const answer = pending.kind === "confirm" ? { kind: "confirm", confirmed: true } : { kind: "select", value: pending.options?.[0] ?? "Approve" };
            const posted = await a.post(`/api/chats/${chatId}/requests/${pending.id}`).send({ answer });
            if (posted.status >= 400) throw new Error(`answer failed: ${posted.status}`);
            continue;
          }
          if (chat.status === "idle") break;
          await sleep(100);
        }
      } catch (error) {
        observed.error = error instanceof Error ? error.message.slice(0, 500) : String(error);
      } finally {
        if (chatId) observed.nativeId = app.manager.get(chatId).nativeId;
        if (chatId) observed.calls = callsOf(app, chatId);
        await stopChildren(app, chatId).catch(() => undefined);
        if (chatId) await app.manager.get(chatId).dispose("delegation choice smoke done").catch(() => undefined);
        await app.close();
      }
      const delegated = observed.calls.find((call) => /(?:^|__)delegate_task$/.test(call.name));
      const native = observed.calls.find(nativeSubagent);
      observed.choice = delegated && !native ? "delegate_task" : native ? "native_subagent" : delegated ? "other" : "none";
    }
  } finally {
    await adapter.shutdown();
    expect(liveClaudeChildren()).toBe(0);
  }
  return reports;
}

for (const [harness, make, model] of [
  ["claude", () => new ClaudeAdapter({ home: homedir() }), process.env.SMOKE_CLAUDE_MODEL],
  ["pi", () => new PiAdapter(), process.env.SMOKE_PI_MODEL],
] as const) {
  describe.skipIf(!enabled || !model)(`${harness} delegation choices (real)`, () => {
    it(`${model ?? "model unset"}: three prompts, with choices recorded as JSON`, async () => {
      const observations = await evaluate(make, model as string);
      const out = path.join("test-results", "delegation-choice", `${harness}.json`);
      mkdirSync(path.dirname(out), { recursive: true });
      writeFileSync(out, `${JSON.stringify({ version: 1, harness, model, generatedAt: new Date().toISOString(), observations }, null, 2)}\n`, { mode: 0o600 });
      expect(observations).toHaveLength(3);
      expect(observations.every((s) => ["native_subagent", "delegate_task", "other", "none"].includes(s.choice))).toBe(true);
    }, 600_000);
  });
}
