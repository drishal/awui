import { describe, expect, it } from "vitest";
import { looksLikeResult, progressByRules, readAnswer, readRules } from "../../src/server/normalizer/reader.js";

describe("a chat model's reading of an output", () => {
  const output = "suite smoke\n3 scenarios ok, 1 broken\nbroken: checkout pays with a card";

  it("only looks at outputs that count something", () => {
    expect(looksLikeResult(output)).toBe(true);
    expect(looksLikeResult("a.ts\nb.ts\ntotal 12K")).toBe(false);
  });

  it("keeps an answer whose numbers and names the output holds, whatever is written around it", () => {
    const answer = '<think>{"x":1}</think>Sure:\n```json\n{"kind":"test","facts":["3 scenarios ok"],"failing":"checkout pays with a card","failed":true}\n```';
    expect(readAnswer(answer, output)).toEqual({ test: true, facts: ["3 scenarios ok"], error: "checkout pays with a card", failed: true });
    expect(readAnswer('{"kind":"none"}', output)).toBe("none");
  });

  it("drops a number that was worked out, a name that was made up, and anything out of shape", () => {
    expect(readAnswer('{"kind":"test","facts":["4 scenarios"]}', output)).toBeNull();
    expect(readAnswer('{"kind":"command","facts":["1 broken"],"failing":"login"}', output)).toEqual({ test: false, facts: ["1 broken"] });
    expect(readAnswer('{"kind":"command","facts":[]}', output)).toBeNull();
    expect(readAnswer(`{"kind":"command","facts":["${"x".repeat(80)}"]}`, output)).toBeNull();
    expect(readAnswer("I could not tell.", output)).toBeNull();
  });
});

describe("a chat model's progress templates", () => {
  const output = "Linked 3 of 9 files (a.o)\nLinked 4 of 9 files (b.o)";

  it("read the last line they fit, and lines printed later", () => {
    const rules = readRules('{"unit":"files","rules":["Linked {done} of {total} files ({current})"]}', output);
    expect(rules && progressByRules(rules, output)).toEqual({ done: 4, total: 9, failed: 0, unit: "files", current: "b.o" });
    expect(rules && progressByRules(rules, "Linked 9 of 9 files (z.o)\nall done")).toMatchObject({ done: 9 });
  });

  it("are dropped when they fit nothing shown, count nothing, or are open-ended", () => {
    for (const rule of ["Compiled {done}/{total}", "Linked {current}", "{*}{*}{*}{done}{*}", "Linked {done} of {done} files {*}"]) expect(readRules(JSON.stringify({ rules: [rule] }), output)).toBeNull();
    expect(readRules('{"rules":[]}', output)).toBeNull();
  });
});
