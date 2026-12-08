import * as listContinue from "../../../src/web/list-continue.js";
import type { Fn, GoldenModule } from "./types.js";

export const golden: GoldenModule = {
  name: "list-continue",
  fns: listContinue as unknown as Record<string, Fn>,
  cases: [
    ...[
      ["- one", 5], ["  9. nine", 9], ["- [x] done", 10], ["- one\n- ", 8], ["not a list", 10], ["- one", 1],
      ["* one\ntail", 5], ["+ two", 6], ["2) two", 6], ["007) seven", 11], ["- [X] done", 10], ["- [ ] todo", 10],
      ["- [x]done", 10], ["- [ ]", 5], ["-    ", 5], ["\t- one", 6], ["- one", 0], ["- one", 2], ["- one", 6],
      ["one\n- two\nthree", 8], ["one\n- two\nthree", 9], ["- one\n", 5], ["- one\n", 6], ["", 0], ["one\n", 0],
      ["- 😀漢", 7], ["- 😀漢", 6], ["- 😀漢", 5], ["- 😀漢", 99], ["- 漢\n- ", 6], ["- A😀\n- B", 7], ["- A😀\n- B", 8],
      ["- ❤️ heart", 11], ["- \u{feff}x", 6],
      ["9007199254740991. big", 20], ["1.0. not a list", 14], ["-same", 5], ["1. not", 6],
      ["9007199254740992. big", 20], ["999999999999999999999. big", 25], ["1".repeat(310) + ". huge", 313],
      ["9999999999999999. big", 20], ["99999999999999999. big", 21], ["- \u{00a0}x", 5], ["- \tx", 5],
    ].map(([text, caret]): [string, unknown[]] => ["continueList", [text, caret]]),
    ...[
      ["- a\n- b", 0, 7, false], ["  - a", 5, 5, true], ["plain", 0, 5, false],
      ["- a\nnot a list\n- b", 0, 19, false], ["- a\nnot a list\n- b", 0, 19, true],
      [" - a", 4, 4, true], ["- a", 2, 2, true], ["   - a", 6, 6, true],
      ["before\n- a\nafter", 0, 17, false], ["before\n- a\nafter", 7, 10, false],
      ["- 😀\n- 漢", 0, 11, false], ["- 😀\n- 漢", 0, 11, true], ["  - 😀\n - 漢", 4, 13, true],
      ["- a\n- b", 0, 7, true], ["- a\n- b", 2, 7, false], ["- a\n- b", 7, 7, false],
      ["\t- a", 0, 4, false], ["\t- a", 0, 4, true], ["\u{00a0}- a", 0, 5, true], ["\u{feff}- 😀", 0, 6, true],
      ["- a\n- b", 0, 999, false], ["- a\n- b", 999, 999, true],
    ].map(([text, from, to, outdent]): [string, unknown[]] => ["indentList", [text, from, to, outdent]]),
  ],
};
