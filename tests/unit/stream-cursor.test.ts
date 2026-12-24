// The browser SSE client's cursor: replay frames never move lastEventId backwards, while a
// snapshot is the server's coherent cursor and may reset it (src/web/stream.ts).
import { afterEach, describe, expect, it, vi } from "vitest";
import { ChatStream } from "../../src/web/stream.js";

type Listener = (message: { data: string; lastEventId: string }) => void;

class FakeEventSource {
  static instances: FakeEventSource[] = [];
  readonly url: string;
  readonly listeners = new Map<string, Array<(message?: unknown) => void>>();
  closed = false;
  constructor(url: string) {
    this.url = url;
    FakeEventSource.instances.push(this);
  }
  addEventListener(name: string, listener: (message?: unknown) => void): void {
    const list = this.listeners.get(name) ?? [];
    list.push(listener);
    this.listeners.set(name, list);
  }
  emit(name: string, message?: unknown): void {
    for (const listener of this.listeners.get(name) ?? []) listener(message);
  }
  frame(id: number, data: string): void {
    (this.listeners.get("chat")?.[0] as Listener | undefined)?.({ data, lastEventId: String(id) });
  }
  close(): void {
    this.closed = true;
  }
}

const globals = { window: globalThis.window, document: globalThis.document, navigator: globalThis.navigator };

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  Object.defineProperty(globalThis, "window", { value: globals.window, configurable: true, writable: true });
  Object.defineProperty(globalThis, "document", { value: globals.document, configurable: true, writable: true });
  Object.defineProperty(globalThis, "navigator", { value: globals.navigator, configurable: true, writable: true });
  FakeEventSource.instances = [];
});

function installBrowser(): void {
  Object.defineProperty(globalThis, "window", {
    value: { addEventListener: () => {}, removeEventListener: () => {}, setInterval, clearInterval, setTimeout, clearTimeout },
    configurable: true,
    writable: true,
  });
  Object.defineProperty(globalThis, "document", { value: { addEventListener: () => {}, removeEventListener: () => {}, visibilityState: "visible" }, configurable: true, writable: true });
  Object.defineProperty(globalThis, "navigator", { value: { onLine: true }, configurable: true, writable: true });
  vi.stubGlobal("EventSource", FakeEventSource);
  vi.stubGlobal("fetch", vi.fn(async () => new Response("{}", { status: 200 })));
}

describe("the browser stream cursor", () => {
  it("never moves backwards on a stale event, and a snapshot may reset it", async () => {
    vi.useFakeTimers();
    installBrowser();
    new ChatStream("c1", { onEvent: () => {}, onState: () => {}, onGone: () => {} }).start();
    const first = FakeEventSource.instances[0]!;
    expect(first.url).not.toContain("lastEventId=");
    first.emit("open");
    first.frame(9, JSON.stringify({ type: "title", title: "nine", sessionId: null }));
    first.frame(4, JSON.stringify({ type: "title", title: "four", sessionId: null }));
    first.emit("error");
    await vi.advanceTimersByTimeAsync(600);
    const second = FakeEventSource.instances[1]!;
    expect(second.url).toContain("lastEventId=9");
    // A snapshot is the server's coherent cursor: it resets a cursor that a stale event never moved.
    second.frame(3, JSON.stringify({ type: "snapshot", snapshot: { chatId: "c1", lastEventId: 3 } }));
    second.emit("error");
    await vi.advanceTimersByTimeAsync(1100);
    expect(FakeEventSource.instances[2]!.url).toContain("lastEventId=3");
  });
});
