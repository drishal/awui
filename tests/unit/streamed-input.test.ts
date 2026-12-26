import { describe, expect, it } from "vitest";
import { StreamedInput } from "../../src/server/harness/streamed-input.js";

/** Every answer a chunked push gives that says something new. */
const pushAll = (json: string, size: number) => {
  const input = new StreamedInput();
  const out: Array<Record<string, unknown>> = [];
  for (let at = 0; at < json.length; at += size) {
    const fields = input.push(json.slice(at, at + size));
    if (fields) out.push(fields);
  }
  return out;
};

describe("StreamedInput", () => {
  it("names a field once it is whole, however the JSON is cut", () => {
    const json = JSON.stringify({ file_path: "src/a \"quoted\" {name}.ts", content: "x".repeat(50) });
    for (const size of [1, 2, 3, 7, 1000]) expect(pushAll(json, size).at(-1)).toEqual({ file_path: 'src/a "quoted" {name}.ts' });
    expect(pushAll(json, 1)).toHaveLength(1);
  });

  it("never shows half a value", () => {
    const input = new StreamedInput();
    expect(input.push('{"command":"rm -rf ./bui')).toBeNull();
    expect(input.push("ld/tmp")).toBeNull();
    expect(input.push('"')).toEqual({ command: "rm -rf ./build/tmp" });
    expect(input.push(',"description":"Clean"}')).toEqual({ command: "rm -rf ./build/tmp", description: "Clean" });
  });

  it("ignores the same names deeper inside, and fields that do not name the call", () => {
    expect(pushAll(JSON.stringify({ edits: [{ file_path: "inner" }], options: { command: "inner" }, limit: 5, pattern: "TODO" }), 1)).toEqual([{ pattern: "TODO" }]);
  });

  it("gives up on input that is not an object, and past its bound", () => {
    expect(pushAll('["command","x"]', 1)).toEqual([]);
    const input = new StreamedInput();
    expect(input.push(`{"content":"${"x".repeat(70_000)}"`)).toBeNull();
    expect(input.push(',"command":"late"}')).toBeNull();
  });
});
