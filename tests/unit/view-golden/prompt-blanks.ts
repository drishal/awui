import type { SavedPrompt } from "../../../src/shared/protocol.js";
import * as promptBlanks from "../../../src/web/prompt-blanks.js";
import type { Fn, GoldenModule } from "./types.js";

const prompt = (name: string, text: string): SavedPrompt => ({ id: name, name, text, updatedAt: 0 });
const list = [
  prompt("changelog", "Write it"),
  prompt("review", "Review {{file}}\nthen more"),
  prompt("tests", "Run the review checks"),
  prompt("re-open", "Checks"),
  prompt("PLAIN", "Plain text"),
];
const texts = [
  "Review {{file}} for {{ what }}; keep `if (x) { y }` and {{}} too",
  "", "{{}}", "{{ }}", "{{one}}", "{{a}}{{b}}", "{{{x}}}", "{{x}}}", "{{{x}}", "{{ x } }",
  "{{a\nb}}", "before {{x}} after", `{{${"a".repeat(60)}}}`, `{{${"a".repeat(61)}}}`,
  `{{${"😀".repeat(30)}}}`, `{{${"😀".repeat(31)}}}`, `{{${"漢".repeat(60)}}}`, `{{${"漢".repeat(61)}}}`,
  "😀 before {{ label }}", "漢 before {{one}} after {{two}}", "{{   }}", "{{x}}\n{{second}}",
];

export const golden: GoldenModule = {
  name: "prompt-blanks",
  fns: promptBlanks as unknown as Record<string, Fn>,
  cases: [
    ...texts.map((text): [string, unknown[]] => ["blanks", [text]]),
    ...[
      ["a {{one}} b {{two}} c", 0, false], ["a {{one}} b {{two}} c", 9, false], ["a {{one}} b {{two}} c", 20, false],
      ["a {{one}} b {{two}} c", 12, true], ["a {{one}} b {{two}} c", 2, true], ["no blanks", 0, false],
      ["a {{one}} b {{two}} c", 8, false], ["a {{one}} b {{two}} c", 8, true], ["a {{one}} b {{two}} c", 21, true],
      ["a {{one}} b {{two}} c", 999, false], ["a {{one}} b {{two}} c", 999, true],
      ["😀 {{one}} 漢 {{two}}", 0, false], ["😀 {{one}} 漢 {{two}}", 3, false], ["😀 {{one}} 漢 {{two}}", 4, false],
      ["😀 {{one}} 漢 {{two}}", 10, true], ["😀 {{one}} 漢 {{two}}", 11, true], ["😀 {{one}} 漢 {{two}}", 12, true],
    ].map(([text, from, back]): [string, unknown[]] => ["nextBlank", [text, from, back]]),
    ...["", "re", "log", "RE", "checks", "plain", "zzz", "e", "R"].map((query): [string, unknown[]] => ["matchPrompts", [list, query]]),
    ["matchPrompts", [[prompt("a", "one"), prompt("b", "two"), prompt("c", "another")], "a"]],
    ...[
      prompt("review", "Review {{file}}\nthen more"), prompt("plain", "\n  Plain text \nmore"),
      prompt("empty", "{{}}"), prompt("space", "{{ }}"), prompt("invalid", "{{a\nb}}"),
      prompt("emoji", "😀 {{ label }} and {{other}}"), prompt("cjk", "  漢 {{first}}  "),
      prompt("none", "No blanks"), prompt("multiline", " First \n {{second}}"),
    ].map((prompt): [string, unknown[]] => ["promptGist", [prompt]]),
  ],
};
