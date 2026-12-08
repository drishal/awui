import type { ChatItem, ChatStatus } from "../../../src/shared/protocol.js";
import { buildTurns } from "../../../src/web/turns.js";
import * as chapterModule from "../../../src/web/chapters.js";
import type { GoldenModule } from "./types.js";

const user = (id: string, text: string): ChatItem => ({ kind: "user", id, text });
const answer = (text: string, error?: string): ChatItem => ({ kind: "assistant", id: `a-${text}-${error ?? ""}`, text, thinking: "", streaming: false, ...(error === undefined ? {} : { error }) });
const tool = (status: "done" | "running" | "error" = "done"): ChatItem => ({ kind: "tool", id: `t-${status}`, name: "read", args: "", status, output: "", truncated: false, category: "read", summary: "", paths: [] });
const request = (): ChatItem => ({ kind: "request", id: "r1", request: { id: "perm-1", kind: "confirm", title: "Allow edit of src/a.ts?", createdAt: 1 } });
const turns = (items: ChatItem[], status: ChatStatus = "idle") => buildTurns(items, status);
const cases: Array<[string, unknown[]]> = [];
const groups: ChatItem[][] = [
  [user("u1", "Fix the failing checkout test"), tool(), user("u2", "Now run the whole suite")],
  [user("u1", "> earlier reply\n**Fix** the `loop` in checkout"), user("u2", "   \n  \nsecond one")],
  [user("u1", "   ")],
  [user("u1", "" )],
  [user("u1", "> only a quote")],
  [user("u1", "x".repeat(200))],
  // An 80-code-unit JavaScript slice can bisect an emoji, producing a lone surrogate that has no valid Rust string form.
  [user("u1", "go"), tool("error"), answer("fixed it")],
  [user("u1", "go"), tool("error")],
  [user("u1", "go"), tool("running")],
  [user("u1", "go"), answer("done")],
  [user("u1", "go"), tool()],
  [user("u1", "go"), answer("", "Provider refused\nthe request")],
  [user("u1", "go"), { kind: "notice", id: "n1", level: "error", text: "stream dropped" }],
  [user("u1", "go"), answer("Stopped", "Stopped")],
  [user("u1", "go"), answer("Stopped", "Stopped"), user("u2", "continue"), answer("carried on")],
  [user("u1", "go"), request()],
  [user("u1", "go"), request(), user("u2", "second")],
  [user("u1", "go"), { kind: "request", id: "r", request: { id: "req", kind: "select", title: "Pick", options: ["Choose"], createdAt: 1 }, outcome: "Timed out" }],
  [{ kind: "notice", id: "n", level: "info", text: "preamble" }, user("u1", "go")],
  Array.from({ length: 85 }, (_, i) => user(`u${i + 1}`, `prompt ${i + 1}`)),
];
for (const items of groups) {
  for (const status of ["idle", "running"] as const) {
    const folded = turns(items, status);
    cases.push(["chapters", [folded]]);
  }
}
cases.push(["chapters", [[]]]);

export const golden: GoldenModule = { name: "chapters", fns: chapterModule as unknown as Record<string, (...args: never[]) => unknown>, cases };
