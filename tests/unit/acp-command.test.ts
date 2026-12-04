import { describe, expect, it } from "vitest";
import { joinCommandLine, slugFor, splitCommandLine } from "../../src/shared/acp-command.js";

describe("ACP command lines", () => {
  it("splits arguments without expanding the shell", () => {
    expect(splitCommandLine('gemini --acp --name "a name" --literal \'$HOME\'')).toEqual({ command: "gemini", args: ["--acp", "--name", "a name", "--literal", "$HOME"] });
    expect(splitCommandLine("tool --path ~/scratch")).toEqual({ command: "tool", args: ["--path", "~/scratch"] });
    expect(splitCommandLine("~/bin/agent --acp")).toEqual({ command: "~/bin/agent", args: ["--acp"] });
    expect(splitCommandLine('tool "a\\"b" \'c d\' e\\ f ""')).toEqual({ command: "tool", args: ['a"b', "c d", "e f", ""] });
  });


  it("preserves a literal assignment argument in a round trip", () => {
    expect(splitCommandLine("tool NAME=value")).toEqual({ command: "tool", args: ["NAME=value"] });
    expect(splitCommandLine(joinCommandLine("tool", ["NAME=value"]))).toEqual({ command: "tool", args: ["NAME=value"] });
    expect(splitCommandLine('tool \\NAME\\=\\value')).toEqual({ command: "tool", args: ["NAME=value"] });
  });
  it("keeps an empty quoted argument and does not split escaped punctuation", () => {
    expect(splitCommandLine("tool --name= --description ''")).toEqual({ command: "tool", args: ["--name=", "--description", ""] });
    expect(splitCommandLine("tool foo\\;bar")).toEqual({ command: "tool", args: ["foo;bar"] });
  });

  it("reports an unfinished quote or escape instead of changing its meaning", () => {
    expect(splitCommandLine("tool 'unfinished")).toEqual({ command: "", args: [], error: "An argument has an unclosed quote" });
    expect(splitCommandLine('tool "unfinished')).toEqual({ command: "", args: [], error: "An argument has an unclosed quote" });
    expect(splitCommandLine("tool trailing\\")).toEqual({ command: "", args: [], error: "An argument has an unfinished escape" });
    expect(splitCommandLine("   ")).toEqual({ command: "", args: [], error: "Enter one program and its arguments" });
  });

  it("refuses shell syntax which would run more than one program", () => {
    for (const line of ["FOO=bar gemini --acp", "gemini --acp | next", "gemini --acp && next", "gemini --acp; next"]) {
      expect(splitCommandLine(line).error).toMatch(/Use one program|environment fields/);
    }
  });

  it("joins and splits the same arguments", () => {
    const lines: Array<[string, string[]]> = [
      ["gemini", ["--acp"]],
      ["~/bin/my agent", ["--acp", "a name", "$HOME", "a'b", 'a"b', "a\\b", ""]],
      ["kimi", ["acp", "--literal", "*", "x;y", "a&&b"]],
    ] ;
    for (const [command, args] of lines) expect(splitCommandLine(joinCommandLine(command, args))).toEqual({ command, args });
    expect(joinCommandLine("gemini", ["--acp", "$HOME", "a name"])).toBe('gemini --acp "\\$HOME" "a name"');
    expect(joinCommandLine("", ["--acp"])).toBe("");
  });

  it("makes an unused bounded harness slug", () => {
    expect(slugFor("gemini", "Gemini CLI", new Set())).toBe("gemini");
    expect(slugFor("gemini", "Gemini CLI", new Set(["gemini"]))).toBe("gemini-2");
    expect(slugFor("codex", "Codex", new Set())).toBe("codex-2");
    expect(slugFor("pi", "Pi", new Set(["pi-2"]))).toBe("pi-3");
    expect(slugFor("✨", "✨", new Set())).toBe("agent");
    expect(slugFor("✨", "✨", new Set(["agent"]))).toBe("agent-2");
    expect(slugFor("./a-very-long-command-name-for-an-agent", "Name", new Set())).toBe("a-very-long-command-name-for-an");
    expect(slugFor("a-very-long-command-name-for-an-agent", "Name", new Set(["a-very-long-command-name-for-an"]))).toBe("a-very-long-command-name-for-a-2");
    expect(slugFor("a-very-long-command-name-for-an-agent", "Name", new Set(["a-very-long-command-name-for-an", "a-very-long-command-name-for-a-2"]))).toBe("a-very-long-command-name-for-a-3");
    expect(slugFor("GEMINI", "Gemini", new Set(["gemini"]))).toBe("gemini-2");
    expect(slugFor("codex-acp", "Codex", new Set())).toBe("codex-acp");
  });

  it("throws only after every available numeric suffix is exhausted", () => {
    expect(slugFor("tool", "Tool", new Set(["tool-2"]))).toBe("tool");
    expect(() => slugFor("tool", "Tool", new Set(["tool", ...Array.from({ length: 999 }, (_, i) => `tool-${i + 2}`)]))).toThrow(/available id/);
  });
});
