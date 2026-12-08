import { previewLine } from "../../../src/web/preview-line.js";
import { sessionPreview } from "../../../src/web/session-preview.js";
import type { ProjectSession, SessionPreview } from "../../../src/shared/protocol.js";
import { asHarnessId } from "../../../src/shared/protocol.js";
import type { Fn, GoldenModule } from "./types.js";

const preview = (over: Partial<SessionPreview>): SessionPreview => ({ prompt: null, answer: null, turns: 1, model: null, files: [], ...over });
const session = (over: Partial<ProjectSession> = {}): ProjectSession => ({ id: "s", harnessId: asHarnessId("pi"), workspaceId: "ws", title: "Session", updatedAt: null, ...over });
const cached: Array<[string, unknown]> = [];
const withCache = async (s: ProjectSession, ok = true) => {
  const cacheKey = `${s.id}@${s.updatedAt ?? ""}`;
  let hit = cached.find(([key]) => key === cacheKey);
  if (!hit) {
    const previousFetch = globalThis.fetch;
    globalThis.fetch = Object.assign(async () => new Response('{"prompt":null,"answer":null,"turns":0,"model":null,"files":[]}', { status: 200 }), { preconnect: () => {} });
    const value = ok ? await sessionPreview(s) : null;
    globalThis.fetch = previousFetch;
    cached.push([cacheKey, value]);
    if (cached.length > 200) cached.shift();
  }
  hit = cached.find(([key]) => key === cacheKey);
  return hit;
};
const cacheTrace = async () => {
  const calls: unknown[] = [];
  for (let i = 0; i <= 200; i += 1) calls.push(await withCache(session({ updatedAt: String(i) })));
  return calls;
};

export const golden: GoldenModule = {
  name: "session-preview",
  fns: { previewLine, sessionPreview: withCache, cacheTrace } as unknown as Record<string, Fn>,
  cases: [
    ["previewLine", [null]],
    ["previewLine", [preview({})]],
    ["previewLine", [preview({ prompt: "fix it" })]],
    ["previewLine", [preview({ prompt: "fix it", answer: "Done." })]],
    ["previewLine", [preview({ answer: "" })]],
    ["previewLine", [preview({ prompt: "  ", answer: null })]],
    ["previewLine", [preview({ prompt: "a\n  prompt " })]],
    ["previewLine", [preview({ answer: "## Result\n**Fixed** the `parser`\n- one\n- two" })]],
    ["previewLine", [preview({ answer: "**Only markdown**" })]],
    ["previewLine", [preview({ answer: "word ".repeat(100) })]],
    ["previewLine", [preview({ answer: "word ".repeat(20) + "é".repeat(200) })]],
    ["sessionPreview", [session()]],
    ["sessionPreview", [session({ updatedAt: "2026-01-01T00:00:00Z" })]],
    ["sessionPreview", [session({ id: "a/b+c", updatedAt: "2026-01-01T00:00:00Z" })]],
    ["sessionPreview", [session({ id: "gone", updatedAt: "x" })]],
    ["cacheTrace", []],
  ],
};
