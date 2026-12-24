// What a dropped chat stream asks before it reconnects: a small request, except for a linked
// computer's chat, whose tasks route answers 404 here and would read as "this chat is gone".
import { afterEach, expect, it, vi } from "vitest";
import { ChatStream } from "../../src/web/stream.js";

afterEach(() => vi.unstubAllGlobals());

async function probeOf(chatId: string): Promise<string> {
  const sources: { fail(): void }[] = [];
  const target = { addEventListener() {}, removeEventListener() {} };
  vi.stubGlobal("window", { ...target, setInterval: () => 1, clearInterval() {}, setTimeout: () => 1, clearTimeout() {} });
  vi.stubGlobal("document", { ...target, visibilityState: "visible" });
  vi.stubGlobal("navigator", { onLine: true });
  vi.stubGlobal("EventSource", class {
    private onError = () => {};
    constructor() { sources.push({ fail: () => this.onError() }); }
    addEventListener(name: string, run: () => void) { if (name === "error") this.onError = run; }
    close() {}
  });
  const fetched = vi.fn(async (_url: string) => ({ status: 200 }));
  vi.stubGlobal("fetch", fetched);
  const stream = new ChatStream(chatId, { onEvent() {}, onState() {}, onGone() {} });
  stream.start();
  sources[0]?.fail();
  await vi.waitFor(() => expect(fetched).toHaveBeenCalledTimes(1));
  stream.stop();
  return fetched.mock.calls[0]?.[0] as string;
}

it("asks a small route whether a dropped chat still exists", async () => {
  expect(await probeOf("abc123")).toBe("/api/chats/abc123/tasks");
});

it("asks for a linked computer's chat itself, whose tasks this server cannot answer", async () => {
  expect(await probeOf("r-1a2b-3c4d")).toBe("/api/chats/r-1a2b-3c4d");
});
