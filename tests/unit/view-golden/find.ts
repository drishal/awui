import type { ChatItem } from "../../../src/shared/protocol.js";
import { findOffsets, findSnippet, findTurns, foldsToOpen, stepMatch } from "../../../src/web/find.js";
import { buildTurns } from "../../../src/web/turns.js";
import { toolSentence } from "../../../src/shared/tool-row.js";
import type { Fn, GoldenModule } from "./types.js";

const user = (id: string, text: string): ChatItem => ({ kind: "user", id, text });
const reply = (id: string, text: string, thinking = ""): ChatItem => ({ kind: "assistant", id, text, thinking, streaming: false });
const tool = (id: string, category: "read" | "edit" | "command", summary: string, output = "", extra: Record<string, unknown> = {}): ChatItem => ({ kind: "tool", id, name: category === "command" ? "bash" : category, args: category === "command" ? JSON.stringify({ command: summary }) : "", status: "done", output, truncated: false, category, summary, paths: [], ...extra });
const notice = (id: string, text: string): ChatItem => ({ kind: "notice", id, level: "info", text });
const turns = (items: ChatItem[]) => buildTurns(items, "idle");
const groups = [
  turns([user("u1", "go"), tool("t1", "read", "src/needle.ts"), reply("a1", "done"), user("u2", "again"), reply("a2", "nothing here")]),
  turns([user("u1", "go"), tool("t1", "read", "src/needle.ts"), reply("a1", "done"), user("u2", "find the Needle please"), reply("a2", "the needle is in src and the other needle is not"), user("u3", "unrelated"), reply("a3", "nothing")]),
  turns([user("p1", "go"), tool("t9", "edit", "/home/me/proj/src/needle.ts", "", { paths: ["/home/me/proj/src/needle.ts"] }), reply("a9", "done")]),
  turns([user("u1", "needle in Prompt"), reply("a", "Needle in the answer", "needle in a thought"), notice("n", "a notice with needle"), tool("t", "command", "npm test", "1 failed", { exitCode: 1, status: "error" }), reply("last", "done"), tool("after", "read", "needle-after.ts")]),
  turns([tool("start", "read", "needle-without-prompt.ts"), reply("a", "done"), user("not", "nothing"), reply("b", "done")]),
];
const withSentences = groups.map((turns) => turns.map((turn) => ({
  ...turn,
  sentences: Object.fromEntries([...turn.process, ...turn.workAfter].flatMap((item) => item.kind === "tool" ? [[item.id, (() => {
    // `toolSentence` is a pure function, so this records precisely the text find would consume.
    const sentence = toolSentence(item, "/home/me/proj");
    return { text: sentence.text, facts: sentence.facts, error: sentence.error ?? null };
  })()]] : []).filter((row): row is [string, { text: string; facts: string[]; error: string | null }] => row !== null)),
  itemIndex: undefined,
})));
const cases: Array<[string, unknown[]]> = [];
const texts: Array<[string, string, number?]> = [
  ["Echo echo ECHO", "echo"], ["aaaa", "aa"], ["hello 😀 world", "WORLD"], ["hello 😀 world", "😀"], ["a needle a", "NEEDLE"], ["abc", ""], ["abc", " "], ["abc", "z"], ["Straße", "STRASSE"], ["İstanbul", "i̇stan"], ["AİB", "i"], ["a".repeat(100) + "needle" + "b".repeat(100), "needle", 0],
];
for (const [text, query] of texts) cases.push(["findOffsets", [text, query]]);
for (const [text, query, radius] of [...texts, ["a".repeat(100) + "needle" + "b".repeat(100), "needle", 5], ["read src/a.ts\nedit src/needle.ts done\nread src/b.ts", "needle", 30], [" **the** `needle` ", "NEEDLE", 36], ["foo_needle_bar", "needle", 36], ["😀 punct needle here", "needle", 5]] as Array<[string, string, number?]>) cases.push(["findSnippet", radius === undefined ? [text, query] : [text, query, radius]]);
for (const [index, turnGroup] of withSentences.entries()) {
  for (const [query, radius] of [["needle", 36], ["NEEDLE", 30], ["nothing", 36], [" ", 36], ["command", 36], ["thought", 36]]) cases.push(["findTurns", [turnGroup, query, radius, "/home/me/proj", index]]);
  for (const query of ["NEEDLE", "nothing", " "]) cases.push(["foldsToOpen", [turnGroup, query, "/home/me/proj", index]]);
}
for (const current of [-1, 0, 1, 2, 3]) for (const count of [0, 1, 3]) for (const step of [1, -1]) cases.push(["stepMatch", [current, count, step]]);

const fn = ((turns: ReturnType<typeof buildTurns>, query: string, radiusOrWorkspace: number | string, workspace = "") => {
  if (typeof radiusOrWorkspace === "number") return findTurns(turns, query, radiusOrWorkspace, workspace);
  return foldsToOpen(turns, query, radiusOrWorkspace);
}) as Fn;
export const golden: GoldenModule = { name: "find", fns: { findOffsets, findSnippet, findTurns: fn, foldsToOpen: fn, stepMatch } as unknown as Record<string, Fn>, cases };
