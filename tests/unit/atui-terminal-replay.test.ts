// The terminal client draws a subscriber's replay (src/server/terminal-events.ts) exactly like live output.
// A view that opens on a shell that already printed a prompt must show it, not stay blank until the next byte,
// and atui never reconnects, so nothing here has to be kept apart from the live stream the way the browser's
// frame keeps it apart.
import { afterEach, describe, expect, it, vi } from "vitest";
import { openProjectTerminal } from "../../src/atui/terminal-client.js";

/** The event stream a terminal serves, as bytes. */
function sse(...frames: string[]): ReadableStream<Uint8Array> {
  const encoder = new TextEncoder();
  return new ReadableStream({
    start(controller) {
      for (const frame of frames) controller.enqueue(encoder.encode(frame));
      controller.close();
    },
  });
}

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("atui's project terminal", () => {
  it("draws the replay it joined after, then the live output", async () => {
    const frames = [
      // What the shell printed before this view subscribed: the prompt it opened on.
      `event: replay\ndata: ${JSON.stringify({ text: "early prompt $ " })}\n\n`,
      `event: replay\ndata: ${JSON.stringify({ text: "still early\r\n" })}\n\n`,
      `event: terminal\ndata: ${JSON.stringify({ text: "later output\r\n" })}\n\n`,
      `event: exit\ndata: ${JSON.stringify({ code: 0 })}\n\n`,
    ];
    vi.stubGlobal("fetch", async (url: string, init?: RequestInit) => {
      const href = String(url);
      if ((init?.method ?? "GET") === "POST" && href.endsWith("/terminal")) {
        return new Response(JSON.stringify({ id: "t1" }), { status: 200 });
      }
      if (href.endsWith("/events")) return new Response(sse(...frames), { status: 200 });
      return new Response("{}", { status: 200 });
    });
    const output: string[] = [];
    let resolveExit!: (code: number) => void;
    const exit = new Promise<number>((resolve) => {
      resolveExit = resolve;
    });
    const view = await openProjectTerminal("http://127.0.0.1:1", "w1", 80, 24, {
      onOutput: (text) => output.push(text),
      onExit: (code) => resolveExit(code),
    });
    expect(await exit).toBe(0);
    expect(output).toEqual(["early prompt $ ", "still early\r\n", "later output\r\n"]);
    await view.close();
  });
});
