import { expect, it } from "vitest";
import { wrapInk } from "../../src/web/code-picture.js";

it("cuts a long line at the widest column and keeps each run's ink across the cut", () => {
  const run = (text: string, color: string) => ({ text, color, font: "f" });
  const rows = wrapInk([[run("const ", "red"), run("abcdef", "blue")], [], [run("ok", "red")]], 8);
  expect(rows.map((row) => row.map((part) => `${part.color}:${part.text}`))).toEqual([["red:const ", "blue:ab"], ["blue:cdef"], [], ["red:ok"]]);
});
