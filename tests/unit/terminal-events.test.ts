// How a terminal's output is framed on the event stream: live output as `terminal` events, and what a late subscriber
// missed as `replay` events in pieces, so the frame can tell a reconnect's repeat from new output.
import http from "node:http";
import { afterAll, describe, expect, it, vi } from "vitest";
import { deliverReplay, outputEvent, REPLAY_PIECE_MAX, replayEvents } from "../../src/server/terminal-events.js";
import type { TerminalSubscriber } from "../../src/server/terminal.js";
import { makeTestApp, signedIn, type TestApp } from "../helpers/app.js";

const parse = (frame: string) => {
  const m = /^event: (\w+)\ndata: (.*)\n\n$/s.exec(frame);
  return { type: m?.[1], text: (JSON.parse(m?.[2] ?? "{}") as { text?: string }).text };
};

describe("event framing", () => {
  it("frames live output as a terminal event", () => {
    expect(outputEvent("hi\r\n")).toBe('event: terminal\ndata: {"text":"hi\\r\\n"}\n\n');
  });
  it("sends no replay event for an empty replay, and one for a small one", () => {
    expect(replayEvents("")).toEqual([]);
    expect(replayEvents("hello").map(parse)).toEqual([{ type: "replay", text: "hello" }]);
  });
  it("splits a large replay into replay events that add up to it, each within the piece size", () => {
    const text = "x".repeat(REPLAY_PIECE_MAX * 3 + 10);
    const events = replayEvents(text).map(parse);
    expect(events.length).toBe(4);
    expect(events.every((e) => e.type === "replay" && (e.text?.length ?? 0) <= REPLAY_PIECE_MAX)).toBe(true);
    expect(events.map((e) => e.text).join("")).toBe(text);
  });
  it("never cuts a surrogate pair between two pieces", () => {
    const text = "a".repeat(REPLAY_PIECE_MAX - 1) + "😀" + "b".repeat(10);
    const pieces = replayEvents(text).map((e) => parse(e).text ?? "");
    expect(pieces.join("")).toBe(text);
    for (const piece of pieces) expect(piece).not.toMatch(/[\ud800-\udbff]$/);
  });
  it("gives a subscriber that can tell the difference the replay as a replay, and any other as output", () => {
    const marked: string[] = [];
    const plain: string[] = [];
    const withReplay: TerminalSubscriber = { onOutput: (d) => marked.push(`out:${d}`), onReplay: (d) => marked.push(`replay:${d}`), onExit: () => undefined };
    const without: TerminalSubscriber = { onOutput: (d) => plain.push(`out:${d}`), onExit: () => undefined };
    deliverReplay(withReplay, "old");
    deliverReplay(without, "old");
    expect(marked).toEqual(["replay:old"]);
    expect(plain).toEqual(["out:old"]);
  });
});

describe("the event stream of a real terminal", () => {
  const apps: TestApp[] = [];
  afterAll(async () => { for (const app of apps.splice(0)) await app.close(); });

  /** Reads the stream until `done(all)`, returning every frame seen. */
  function read(port: number, url: string, done: (all: string) => boolean): Promise<string> {
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => reject(new Error("event stream timeout")), 8000);
      let all = "";
      const req = http.get({ host: "127.0.0.1", port, path: url }, (res) => {
        res.setEncoding("utf8");
        res.on("data", (chunk) => {
          all += String(chunk);
          if (done(all)) { clearTimeout(timer); req.destroy(); resolve(all); }
        });
      });
      req.on("error", (e) => { if (!all) { clearTimeout(timer); reject(e); } });
    });
  }

  it("sends what a second subscriber missed as replay events, then new output as terminal events", async () => {
    const app = await makeTestApp({ withTerminal: true });
    apps.push(app);
    const agent = await signedIn(app);
    const ws = (await agent.post("/api/workspaces/open").send({ path: app.project })).body;
    const created = (await agent.post(`/api/workspaces/${ws.id}/terminal`).send({ cols: 80, rows: 24 })).body as { id: string };
    const write = (data: string) => agent.post(`/api/workspaces/${ws.id}/terminal/${created.id}/write`).send({ data });
    const url = `/api/workspaces/${ws.id}/terminal/${created.id}/events`;
    // A first subscriber stays on the stream for the whole test: the last one leaving would close the terminal.
    let kept = "";
    const keeper = http.get({ host: "127.0.0.1", port: app.port, path: url }, (res) => { res.setEncoding("utf8"); res.on("data", (c) => { kept += String(c); }); });
    keeper.on("error", () => undefined);
    await write("printf replay-mark-%s '1'\n");
    await vi.waitFor(() => expect(kept).toContain("replay-mark-1"), { timeout: 6000 });
    try {
      let seen = "";
      const second = read(app.port, url, (all) => { seen = all; return all.includes("event: replay") && all.includes("live-mark-2"); });
      // The replay arrives first: only then is the second subscriber attached, and only then is the live output new to it.
      await vi.waitFor(() => expect(seen).toContain("event: replay"), { timeout: 6000 });
      await write("printf live-mark-%s '2'\n");
      const all = await second;
      const events = all.split("\n\n").filter((e) => e.startsWith("event: terminal") || e.startsWith("event: replay"));
      const replayAt = events.findIndex((e) => e.startsWith("event: replay") && e.includes("replay-mark-1"));
      const liveAt = events.findIndex((e) => e.startsWith("event: terminal") && e.includes("live-mark-2"));
      expect(replayAt).toBeGreaterThanOrEqual(0);
      expect(liveAt).toBeGreaterThan(replayAt);
      // None of what was missed is marked as live output, and none of what is new is marked as a replay.
      expect(events.some((e) => e.startsWith("event: terminal") && e.includes("replay-mark-1"))).toBe(false);
      expect(events.some((e) => e.startsWith("event: replay") && e.includes("live-mark-2"))).toBe(false);
    } finally {
      keeper.destroy();
    }
  }, 20_000);
});
