// Generates the differential fixture for the Rust port of tool-diff.ts: the same inputs
// through the reference implementation, which `crates/awui-harness/src/tool_diff.rs`
// then compares its own answers against. It writes into the repository, so it only runs
// when asked: `AWUI_WRITE_FIXTURES=1 npx vitest run tests/unit/tool-diff-fixtures.test.ts`.
// Without that it asserts the committed fixture still parses, and changes nothing.
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import { expect, test } from "vitest";
import { batchPrompt } from "../../src/shared/review.js";
import { argsDiff, lineDiff } from "../../src/server/harness/tool-diff.js";

const CASES = [
  { name: "identical", a: "a\nb\n", b: "a\nb\n" },
  { name: "add-middle", a: "a\nc", b: "a\nb\nc" },
  { name: "del-middle", a: "a\nb\nc", b: "a\nc" },
  { name: "replace", a: "a\nold\nz", b: "a\nnew\nz" },
  { name: "add-head", a: "b\nc", b: "a\nb\nc" },
  { name: "add-tail", a: "a\nb", b: "a\nb\nc" },
  { name: "del-all", a: "a\nb\nc", b: "" },
  { name: "add-all", a: "", b: "a\nb\nc" },
  { name: "interleaved", a: "1\n2\n3\n4\n5", b: "1\nX\n3\nY\n5" },
  { name: "duplicate-lines", a: "a\na\na", b: "a\na" },
  { name: "trailing-newline", a: "a\nb", b: "a\nb\n" },
  { name: "blank-lines", a: "a\n\nb", b: "a\nb" },
  { name: "long-line", a: "a", b: `a\n${"x".repeat(450)}` },
];

test("writes the reference answers when asked", () => {
  const out = CASES.map((c) => {
    const first = c.name === "replace" ? 10 : undefined;
    const rows = lineDiff(c.a.split("\n").filter((_, i, all) => !(i === all.length - 1 && all[i] === "")), c.b.split("\n").filter((_, i, all) => !(i === all.length - 1 && all[i] === "")), first);
    return { name: c.name, firstLine: first ?? null, rows };
  });
  const file = path.resolve(import.meta.dirname, "..", "fixtures", "tool-diff", "cases.json");
  if (process.env.AWUI_WRITE_FIXTURES === "1") {
    mkdirSync(path.dirname(file), { recursive: true });
    writeFileSync(file, `${JSON.stringify(out, null, 2)}\n`);
  }
  // Either way the committed fixture must still hold every case the Rust side replays.
  const committed = JSON.parse(readFileSync(file, "utf8")) as unknown[];
  expect(committed.length).toBe(CASES.length);
  expect(out.length).toBe(CASES.length);
});

/** The argument shapes `args_diff` reads, answered by the reference. */
const ARG_CASES: Array<{ name: string; args: unknown }> = [
  { name: "edit-old-new", args: { path: "src/a.ts", oldText: "a\nold\nz", newText: "a\nnew\nz" } },
  { name: "write-content", args: { path: "notes.md", content: "one\ntwo\n" } },
  { name: "several-edits", args: { edits: [{ oldText: "a", newText: "b" }, { oldText: "c", newText: "d" }] } },
  { name: "replace-match", args: { match: "old line", replacement: "new line" } },
  { name: "insert-anchor", args: { anchor: "3", direction: "after", text: "inserted" } },
  { name: "nothing-changed", args: { path: "a.ts" } },
  { name: "same-text", args: { oldText: "same", newText: "same" } },
  { name: "unified-not-read", args: { diff: "--- a\n+++ b\n" } },
];

test("writes the reference argument answers when asked", () => {
  const out = ARG_CASES.map((c) => {
    const diff = argsDiff(c.args);
    return { name: c.name, args: c.args, rows: diff?.lines ?? null, added: diff?.added ?? null, removed: diff?.removed ?? null };
  });
  const file = path.resolve(import.meta.dirname, "..", "fixtures", "tool-diff", "args.json");
  if (process.env.AWUI_WRITE_FIXTURES === "1") {
    mkdirSync(path.dirname(file), { recursive: true });
    writeFileSync(file, `${JSON.stringify(out, null, 2)}\n`);
  }
  const committed = JSON.parse(readFileSync(file, "utf8")) as unknown[];
  expect(committed.length).toBe(ARG_CASES.length);
  expect(out.length).toBe(ARG_CASES.length);
});

/** The batch prompt a client sends from a set of pins, answered by the reference. */
const THREAD = (over: Record<string, unknown>) => ({
  id: "t1", chatId: "c", notes: [{ id: "n1", text: "please fix", at: 1 }],
  status: "open", createdAt: 1,
  anchor: { path: "a.ts", side: "add", line: 3, hash: "00001505", text: "const a = 1;" },
  ...over,
});

const PROMPT_CASES = [
  { name: "one-add", threads: [THREAD({})], stale: [] },
  { name: "removed-line", threads: [THREAD({ anchor: { path: "a.ts", side: "del", line: 7, hash: "00001505", text: "gone" } })], stale: [] },
  { name: "no-line", threads: [THREAD({ anchor: { path: "a.ts", side: "ctx", line: null, hash: "00001505", text: "ctx" } })], stale: [] },
  { name: "stale", threads: [THREAD({})], stale: ["t1"] },
  {
    name: "order-and-counts",
    threads: [
      THREAD({ id: "t2", anchor: { path: "b.ts", side: "add", line: 2, hash: "00001505", text: "b" } }),
      THREAD({ id: "t3", anchor: { path: "a.ts", side: "add", line: 9, hash: "00001505", text: "later" } }),
      THREAD({ id: "t1", anchor: { path: "a.ts", side: "add", line: 3, hash: "00001505", text: "first" } }),
      THREAD({ id: "t4", status: "resolved", anchor: { path: "a.ts", side: "add", line: 4, hash: "00001505", text: "done" } }),
    ],
    stale: [],
  },
];

test("writes the reference prompt answers when asked", () => {
  const out = PROMPT_CASES.map((c) => ({
    name: c.name,
    prompt: batchPrompt(c.threads as never, new Set(c.stale)),
  }));
  const file = path.resolve(import.meta.dirname, "..", "fixtures", "tool-diff", "prompts.json");
  if (process.env.AWUI_WRITE_FIXTURES === "1") {
    mkdirSync(path.dirname(file), { recursive: true });
    writeFileSync(file, `${JSON.stringify(out, null, 2)}\n`);
  }
  const committed = JSON.parse(readFileSync(file, "utf8")) as unknown[];
  expect(committed.length).toBe(PROMPT_CASES.length);
});
