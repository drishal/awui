import { applyMention, ghostCompletion, matchSpans, mentionAt, quoteText } from "../../../vendor/tern/src/atui/assist.js";
import type { Fn, GoldenModule } from "./types.js";

const commands = [
  { name: "review", description: "Review the work", source: "builtin" },
  { name: "skill:tidy", description: "Tidy", source: "skill", hint: "<file>" },
  { name: "répondre", description: "Reply", source: "extension" },
];
const mentions = ["", "@", " @src", "see @src/a", "@a @b", "email@example.com", "say @@two", "@two words", " @é漢", "hello @a\n"];
const cases: Array<[string, unknown[]]> = [];
for (const text of mentions) {
  cases.push(["mentionAt", [text]]);
  for (const file of ["src/a.ts", "a b.ts", "é.ts"]) cases.push(["applyMention", [text, file]]);
}
for (const text of ["/", "/re", "/REV", "/review", "/review ", "review", "/x", "/", " /re", "/ré", "/é", "/a/b", "/re\nnext"]) {
  for (const best of [...commands, undefined]) cases.push(["ghostCompletion", [text, best]]);
}
for (const [label, query] of [["Alpha Beta", "beta"], ["Alpha Beta", "a b"], ["src/app.ts", "app src"], ["résumé", "RÉS"], ["plain", ""], ["aaa", "aa"]] as const) {
  cases.push(["matchSpans", [label, query]]);
}
for (const text of [" one\ntwo ", "one\n\n two\n", "", "  ", "one\r\ntwo"]) cases.push(["quoteText", [text]]);
export const golden: GoldenModule = {
  name: "assist", fns: { mentionAt, applyMention, ghostCompletion, matchSpans, quoteText } as unknown as Record<string, Fn>, cases,
};
