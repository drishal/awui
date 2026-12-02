// A script's output (Pi's codemode) in the pieces its body draws: the log, the failure, and the returned values.
import { describe, expect, it } from "vitest";
import { scriptOutputParts } from "../../src/web/script-output.js";

describe("script-output.ts", () => {
  it("splits the log, the returned parts, and a failure", () => {
    expect(scriptOutputParts('<console_output>\nhi\n</console_output>\n==> text 1/2 <==\n{"a":1}\n==> text 2/2 <==\ndone')).toEqual({ console: "hi", error: null, results: ['{"a":1}', "done"] });
    expect(scriptOutputParts("just a value")).toEqual({ console: "", error: null, results: ["just a value"] });
    expect(scriptOutputParts("Script error:\nError: boom\n\nTool calls made before the failure (they are not undone): find (error)")).toEqual({ console: "", error: "Error: boom", results: [] });
    // A log the output bound cut before its closing tag is still the log.
    expect(scriptOutputParts("<console_output>\nline 1\nline 2")).toEqual({ console: "line 1\nline 2", error: null, results: [] });
  });
});
