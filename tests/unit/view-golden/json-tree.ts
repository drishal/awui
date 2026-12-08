import { flattenJson, MAX_NODES, parseJsonContainer } from "../../../src/web/json-tree.js";
import type { Fn, GoldenModule } from "./types.js";

const nested = { name: "x", n: 3, ok: true, none: null, list: [1, { deep: { deeper: { deepest: 1 } } }] };
const cases: Array<[string, unknown[]]> = [
  ...['{"a":1}', " [1,2] ", "12", '"x"', "not json", "{broken", "null", "[]", "{}", "\ufeff{\"a\":1}"].map((text): [string, unknown[]] => ["parseJsonContainer", [text]]),
  ["flattenJson", [nested]],
  ["flattenJson", [nested, ["list.1"]]],
  ["flattenJson", [nested, ["list"]]],
  ["flattenJson", [{ s: "a".repeat(250) }]],
  ["flattenJson", [{ s: "a".repeat(250) }, [], ["s"]]],
  ["flattenJson", [{ s: "😀".repeat(101) }]],
  ["flattenJson", [{ s: "😀".repeat(101) }, [], ["s"]]],
  ["flattenJson", [{ s: 'line 1\n"quoted" \\ slash\nline 3' }]],
  ["flattenJson", [{ s: "x".repeat(200) }]],
  ["flattenJson", [{ s: "x".repeat(201) }]],
  ["flattenJson", [{ a: [], b: {} }]],
  ["flattenJson", [{ "a.b": 1, a: { b: 2 }, "c\\d": 3 }]],
  ["flattenJson", [{ "a.b": 1, a: { b: 2 }, "c\\d": 3 }, ["a", "c\\d"]]],
  ["flattenJson", [Array.from({ length: MAX_NODES + 50 }, (_, i) => i)]],
  ["flattenJson", [[1, 2]]],
  ["flattenJson", [[]]],
  ["flattenJson", [{}]],
  ["flattenJson", ["root"]],
  ["flattenJson", [42]],
  ["flattenJson", [true]],
  ["flattenJson", [null]],
  ["flattenJson", [[0, -1, 1.5, 1e21, 1e-7]]],
  ["flattenJson", [{ "": { "x.y": ["z"] } }]],
  ["flattenJson", [{ "": { "x.y": ["z"] } }, ["", ".x\\.y"]]],
  ["flattenJson", [{ "a.b": { c: [1, 2] } }, ["a\\.b"]]],
  ["flattenJson", [[[], {}, "x", null, false, 0]]],
];
export const golden: GoldenModule = { name: "json-tree", fns: { flattenJson: (value: unknown, toggled: string[] = [], whole: string[] = []) => flattenJson(value, new Set(toggled), new Set(whole)), parseJsonContainer } as unknown as Record<string, Fn>, cases };
