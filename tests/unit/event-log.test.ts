// The chat's replayable event stream: a snapshot replaces what came before it,
// so the log never holds more than one full copy of the chat.
import { describe, expect, it } from "vitest";
import type { ChatEvent, ChatSnapshot } from "../../src/shared/protocol.js";
import { EventLog } from "../../src/server/chats/chat.js";

const snap = { items: [] } as unknown as ChatSnapshot;
const status = (s: "idle" | "running"): ChatEvent => ({ type: "status", status: s, runStartedAt: null });

function stream(log: EventLog, lastEventId: number | undefined) {
  const got: Array<[number, string]> = [];
  log.subscribe({ send: (id, event) => got.push([id, event.type]), close: () => undefined }, lastEventId, () => snap);
  return got;
}

describe("the event log", () => {
  it("replays what a reconnecting stream missed", () => {
    const log = new EventLog();
    log.record(status("running"));
    log.record(status("idle"));
    expect(stream(log, 1)).toEqual([[2, "status"]]);
  });

  it("keeps only the newest snapshot and what follows it", () => {
    const log = new EventLog();
    log.record(status("running"));
    log.record({ type: "snapshot", snapshot: snap });
    log.record(status("idle"));
    log.record({ type: "snapshot", snapshot: snap });
    log.record(status("running"));
    // Just behind the newest snapshot: it and what follows are replayed.
    expect(stream(log, 3)).toEqual([
      [4, "snapshot"],
      [5, "status"],
    ]);
    // Further behind: one fresh snapshot, which carries the same state.
    expect(stream(log, 1)).toEqual([[5, "snapshot"]]);
  });

  it("serializes a live event once, however many viewers watch the chat", () => {
    const log = new EventLog();
    const frames: string[] = [];
    let stringified = 0;
    const event: ChatEvent = { type: "status", status: "running", runStartedAt: null };
    const spy = { ...event, toJSON() { stringified += 1; return { type: "status", status: "running", runStartedAt: null }; } } as unknown as ChatEvent;
    for (let i = 0; i < 4; i += 1) log.subscribe({ send: (_id, _e, json) => frames.push(json()), close: () => undefined }, undefined, () => snap);
    frames.length = 0;
    log.record(spy);
    expect(frames).toHaveLength(4);
    expect(new Set(frames).size).toBe(1);
    expect(JSON.parse(frames[0] as string)).toEqual(event);
    expect(stringified).toBe(1);
  });

  it("replays a reconnect from the frames already serialized", () => {
    const log = new EventLog();
    let stringified = 0;
    log.subscribe({ send: (_id, _event, json) => void json(), close: () => undefined }, undefined, () => snap);
    for (let i = 0; i < 3; i += 1) log.record({ ...status("idle"), toJSON() { stringified += 1; return status("idle"); } } as unknown as ChatEvent);
    expect(stringified).toBe(3);
    const frames: string[] = [];
    log.subscribe({ send: (_id, _event, json) => frames.push(json()), close: () => undefined }, 1, () => snap);
    expect(frames).toHaveLength(2);
    expect(stringified).toBe(3);
  });

  it("sends a snapshot when a reconnect missed too many frames, or too large ones", () => {
    const log = new EventLog();
    for (let i = 0; i < 1500; i += 1) log.record(status("idle"));
    expect(stream(log, 500)).toHaveLength(1000);
    expect(stream(log, 500)[0]).toEqual([501, "status"]);
    expect(stream(log, 499)).toEqual([[1500, "snapshot"]]);
    log.record({ type: "extension_status", key: "k", text: "x".repeat(600_000) });
    expect(stream(log, 1500)).toEqual([[1501, "snapshot"]]);
  });
});
