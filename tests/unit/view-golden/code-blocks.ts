import { gutterDigits, highlightLanguage, languageLabel, MAX_RICH_BYTES, MAX_RICH_LINES, NUMBERED_FROM, richBlock, runnable } from "../../../src/web/code-blocks.js";
import type { Fn, GoldenModule } from "./types.js";

const languages = [null, "", "  ", "typescript", "TS", "tsx", "json", "yml", "c++", "py", "bash", "zsh", "gleam", "JavaScript", "c#", "cs", "CSharp", "md", "Dockerfile", "Makefile", "xml", "sql", "less", "graphql", "diff", "text", "shell", "shellscript", "console", "terminal", "postgres", "postgresql", "mysql", "sqlite", "kotlin", "markdown", "NIX", "  TypeScript  ", "unknown-lang"];
const cases: Array<[string, unknown[]]> = languages.flatMap((lang): Array<[string, unknown[]]> => [["languageLabel", [lang]], ["highlightLanguage", [lang]]]);
for (const [lang, code] of [
  ["BASH", " $ npm test "], ["sh", "$ npm test"], ["shell", " echo yes "], ["shellscript", "echo yes"], ["console", "$ ls -la"], ["zsh", "echo yes"], ["fish", "echo yes"],
  ["bash", ""], ["sh", " \n"], ["sh", "echo a\necho b"], ["sh", "echo a\necho b\n"], ["bash", "$ \necho"], ["python", "print(1)"], [null, "echo yes"], [null, "$ echo yes"],
  ["bash", "$echo"], ["bash", "  $ \t echo  "], ["bash", "\ufeff echo yes \ufeff"],
] as const) cases.push(["runnable", [lang, code]]);
for (const code of ["a\n".repeat(MAX_RICH_LINES), "a\n".repeat(MAX_RICH_LINES + 1), "x".repeat(MAX_RICH_BYTES), "x".repeat(MAX_RICH_BYTES + 1), "", "\n", "\n\n", "x".repeat(MAX_RICH_BYTES - 1) + "😀", "x".repeat(MAX_RICH_BYTES - 2) + "😀"]) cases.push(["richBlock", [code]]);
for (const n of [0, 1, 6, 9, 10, 99, 100, 999, 1000, 2000, 10000]) cases.push(["gutterDigits", [n]]);
export const golden: GoldenModule = { name: "code-blocks", fns: { runnable, languageLabel, highlightLanguage, richBlock, gutterDigits, NUMBERED_FROM: () => NUMBERED_FROM } as unknown as Record<string, Fn>, cases: [...cases, ["NUMBERED_FROM", []]] };
