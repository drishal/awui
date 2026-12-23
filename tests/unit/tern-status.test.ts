import { describe, expect, it } from "vitest";
import type { ChatState } from "../../src/web/chat-state.js";
import { clearSession, newsStands, programStatus, sessionReport } from "../../vendor/tern/src/tern/status.js";

const chat = (over: Partial<ChatState> = {}): ChatState => ({ chatId: "c", harnessId: "claude", status: "idle", items: [], pending: [], ...over }) as unknown as ChatState;
/** A report's fields, its message decoded. */
const read = (report: string) => {
  const body = /^\x1b\]7501;(.*)\x1b\\$/.exec(report)?.[1] ?? "";
  const fields = Object.fromEntries(body.split(":").map((pair) => [pair.slice(0, pair.indexOf("=")), pair.slice(pair.indexOf("=") + 1)]));
  return { ...fields, ...(fields.msg ? { msg: Buffer.from(fields.msg, "base64").toString("utf8") } : {}) };
};
const answer = (text: string) => [{ kind: "assistant", id: "a", text, thinking: "", streaming: false }] as unknown as ChatState["items"];

describe("the Tern pane's program status", () => {
  it("rests on the start screen and in a chat whose run ended before it was opened", () => {
    expect(read(programStatus(null, "", false))).toEqual({ state: "idle", app: "awui" });
    expect(read(programStatus(chat({ items: answer("Done.") }), "", false))).toEqual({ state: "idle", app: "claude" });
  });

  it("says what a run is doing, and that it finished with the answer's first line", () => {
    expect(read(programStatus(chat({ status: "running" }), "Editing src/a.ts", false))).toEqual({ state: "working", app: "claude", msg: "Editing src/a.ts" });
    expect(read(programStatus(chat({ items: answer("\n## **Fixed** the `port`\n\nMore.") }), "", true))).toEqual({ state: "done", app: "claude", msg: "Fixed the port" });
    expect(read(programStatus(chat({ status: "error" }), "", true))).toEqual({ state: "error", app: "claude" });
  });

  it("tells a permission from a question, ahead of the run it holds", () => {
    const ask = (r: object) => read(programStatus(chat({ status: "running", pending: [r] as unknown as ChatState["pending"] }), "Thinking", false));
    expect(ask({ id: "r", kind: "confirm", title: "Run rm?" })).toMatchObject({ state: "blocked", kind: "permission", msg: "Run rm?" });
    expect(ask({ id: "r", kind: "input", title: "Which port?" })).toMatchObject({ state: "blocked", kind: "question", msg: "Which port?" });
  });

  it("keeps an agent's text to one bounded line that cannot end the sequence", () => {
    const { msg } = read(programStatus(chat({ items: answer(`a\x1b\\\x07‮${"é".repeat(400)}`) }), "", true)) as { msg: string };
    expect(msg).toMatch(/^a \\ é+…$/);
    expect(Buffer.byteLength(msg)).toBeLessThanOrEqual(303);
  });

  it("reports another session's news under an id of its own, and takes back that one", () => {
    const report = sessionReport({ sessionId: "/home/x/a:b.jsonl", kind: "asking", title: "Fix: the parser" });
    const { id, title, ...rest } = read(report) as Record<string, string>;
    expect(rest).toEqual({ state: "blocked", msg: "Needs you" });
    expect(Buffer.from(title as string, "base64").toString("utf8")).toBe("Fix: the parser");
    expect(id).toMatch(/^[0-9a-f]{16}$/);
    expect(read(clearSession("/home/x/a:b.jsonl"))).toEqual({ state: "clear", id });
  });

  it("keeps a session's news until it is opened, answered, or runs again", () => {
    expect(newsStands("asking", { asking: true, status: "running" }, false)).toBe(true);
    expect(newsStands("asking", { asking: false, status: "running" }, false)).toBe(false);
    expect(newsStands("done", { status: "idle" }, false)).toBe(true);
    expect(newsStands("done", { status: "running" }, false)).toBe(false);
    expect(newsStands("done", { status: "idle" }, true)).toBe(false);
    expect(newsStands("done", undefined, false)).toBe(true);
  });
});
