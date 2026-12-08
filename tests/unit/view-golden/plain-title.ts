import * as plainTitle from "../../../src/web/plain-title.js";
import { type Fn, type GoldenModule } from "./types.js";

const titles = [
  "hello tool, render **markdown** and a `code` span",
  "fix the *flaky* test",
  "drop ~~old~~ code",
  "read [the docs](https://example.com/x) first",
  "## Plan the release",
  "- add a test",
  "use ``a `tick` inside``",
  "rename my_var_name to other_name",
  "2 * 3 * 4 is 24",
  "glob **/*.ts files",
  "growth of ~5% to ~10%",
  "v2.1 release",
  "**",
  "",
  "![an image](https://example.com/image.png)",
  "1. ordered task",
  "12) quoted marker",
  "> quote the decision",
  "  spaces\n\tand\nlines  ",
  "not [a link](has spaces) and [empty]()",
  "**one** and __two__ and ~~three~~",
  "**nested *emphasis***",
  "`code\\` still prose",
  "<tag> **title**",
];

export const golden: GoldenModule = {
  name: "plain-title",
  fns: plainTitle as unknown as Record<string, Fn>,
  cases: [
    ...titles.map((title): [string, unknown[]] => ["plainTitle", [title]]),
    ...titles.map((title): [string, unknown[]] => ["threadTitle", [title]]),
    ...[
      "<<<AWUI_BOARD_CONTROL{\"version\":1,\"bot\":{\"id\":\"b\"}}AWUI_BOARD_CONTROL now starts the work",
      "<<<AWUI_BOARD_CONTROL{\"version\":1,\"bot\":{\"id\":\"34e37786",
      "before <<<AWUI_BOARD_CONTROL{\"version\":1}AWUI_BOARD_CONTROL after **bold**",
    ].flatMap((title): Array<[string, unknown[]]> => [["plainTitle", [title]], ["threadTitle", [title]]]),
  ],
};
