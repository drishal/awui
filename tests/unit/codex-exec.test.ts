// Codex exec source parsing must be literal: expressions never become calls or output.
import { describe, expect, it } from "vitest";
import { codexExecCalls, codexExecOutput } from "../../src/server/harness/codex-exec.js";

describe("Codex code-mode scripts", () => {
  it("reads only statically stated inner calls, with their literal arguments", () => {
    const script = codexExecCalls(`const cmd = load("next");
text(await tools.exec_command({ cmd: "git status", workdir: '/repo', tty: true }))
text(await tools.apply_patch("*** Begin Patch\\n*** End Patch"))
text(await tools.exec_command({cmd: \`git diff --\${branch}\`}))
text(await tools.exec_command({cmd}))
text(await tools.mcp__server__query({query: \`awui\`, options: {limit: 3, tags: ["code", "rust"]}}))`);
    expect(script.calls.map((call) => [call.name, call.summary])).toEqual([
      ["exec_command", "git status"],
      ["apply_patch", "*** Begin Patch *** End Patch"],
      ["mcp__server__query", "awui"],
    ]);
    expect(script.calls.every((call) => call.status === "done")).toBe(true);
  });

  it("retains the bound marker on oversized command output", () => {
    const parsed = codexExecOutput([{ type: "input_text", text: JSON.stringify({ exit_code: 0, output: "x".repeat(17_000) }) }]);
    expect(parsed.truncated).toBe(true);
    expect(parsed.output).toContain("chars omitted");
    expect(parsed.output.startsWith("Script completed")).toBe(false);
  });

  it("takes off the report header and reads command output without raw JSON", () => {
    expect(codexExecOutput([
      { type: "input_text", text: "Script completed\nWall time 5.7 seconds\nOutput:\n" },
      { type: "input_text", text: JSON.stringify({ chunk_id: "x", wall_time_seconds: 5.48, exit_code: 2, output: "fatal\n" }) },
    ])).toEqual({ output: "fatal\n", truncated: false, exitCode: 2, durationMs: 5700 });
  });
});
