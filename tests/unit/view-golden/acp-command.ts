import { joinCommandLine, slugFor, splitCommandLine } from "../../../src/shared/acp-command.js";
import type { Fn, GoldenModule } from "./types.js";

const lines = [
  "", "   ", "\u00a0\ufeff\t", "gemini --acp --name \"a name\" --literal '$HOME'",
  "tool --path ~/scratch", "~/bin/agent --acp", "tool \"a\\\"b\" 'c d' e\\ f \"\"",
  "tool NAME=value", "tool \\NAME\\=\\value", "FOO=bar gemini --acp", "FOO=bar", "_X=1", "1X=1 tool",
  "tool --name= --description ''", "tool foo\\;bar", "tool 'unfinished", "tool \"unfinished",
  "tool trailing\\", "gemini --acp | next", "gemini --acp && next", "gemini --acp; next",
  "tool 'a|b' \"c;d\" `literal`", "tool <input >output", "tool \\`x", "tool 😀 '日 本'",
  "tool '' ''x x''", "tool a\"b c\"d", "tool 'a\\b'", "tool \"a\\qb\"", "tool\u2028arg",
];
const joins: Array<[string, string[]]> = [
  ["", ["--acp"]], ["gemini", ["--acp"]], ["gemini", ["--acp", "$HOME", "a name"]],
  ["~/bin/my agent", ["--acp", "a name", "$HOME", "a'b", 'a"b', "a\\b", ""]],
  ["kimi", ["acp", "--literal", "*", "x;y", "a&&b"]], ["😀", ["日 本", "!@^%,:=+", "`x", "a\tb"]],
];
const slugs: Array<[string, string, string[]]> = [
  ["gemini", "Gemini CLI", []], ["gemini", "Gemini CLI", ["gemini"]], ["codex", "Codex", []],
  ["pi", "Pi", ["pi-2"]], ["✨", "✨", []], ["✨", "✨", ["agent"]], ["C:/tools/GEMINI.EXE", "Gemini", ["gemini-exe"]],
  ["./a-very-long-command-name-for-an-agent", "Name", []], ["a-very-long-command-name-for-an-agent", "Name", ["a-very-long-command-name-for-an"]],
  ["a-very-long-command-name-for-an-agent", "Name", ["a-very-long-command-name-for-an", "a-very-long-command-name-for-a-2"]],
  ["GEMINI", "Gemini", ["gemini"]], ["codex-acp", "Codex", []], ["", "Unused name", []],
  ["---x---", "Name", []], ["x".repeat(40) + "-", "Name", []],
];
const cases: Array<[string, unknown[]]> = [
  ...lines.map((line): [string, unknown[]] => ["splitCommandLine", [line]]),
  ...joins.map(([command, args]): [string, unknown[]] => ["joinCommandLine", [command, args]]),
  ...slugs.map(([command, name, taken]): [string, unknown[]] => ["slugFor", [command, name, Object.fromEntries(taken.map((id) => [id, true]))]]),
  ["slugFor", ["tool", "Tool", Object.fromEntries(["tool", ...Array.from({ length: 999 }, (_, i) => `tool-${i + 2}`)].map((id) => [id, true]))]],
];
export const golden: GoldenModule = {
  name: "acp-command",
  fns: {
    splitCommandLine,
    joinCommandLine,
    slugFor: (command: string, name: string, taken: Record<string, boolean>) => {
      try { return { value: slugFor(command, name, new Set(Object.keys(taken))) }; }
      catch (error) { return { error: error instanceof Error ? error.message : String(error) }; }
    },
  } as unknown as Record<string, Fn>,
  cases,
};
