import type { InteractionRequest } from "../../../src/shared/protocol.js";
import { choicesOf, splitStep } from "../../../src/web/questions.js";
import type { Fn, GoldenModule } from "./types.js";

const titles = ["Move both? (1/2)", "Plain", "Question ( 01 / 20 )  ", "Not a step (a/b)", "One (1/2", "One 1/2", "One (1/2) after", "(1/2)", " (1/2) ", "zero (0/0)", "many (10/100)", "a/b?", "one (1 / 2 )", "one (1/2/3)", "one ()", "one (1/)", "one (/2)", "one (1/2) ", "one  (1/2)  "];
const options = [
  { options: ["Both (Recommended)", "Other (type your own)"], optionDetails: ["Shared", ""] },
  { options: ["one (RECOMMENDED)  ", "(Recommended)", "Other", "Another"], optionDetails: ["  first  ", "second", " third "] },
  { options: ["recommended (not)", "A(recommended)", "A (recommended )", "other words", " otherwise ", "OTHERWHERE"], optionDetails: [] },
  { options: [], optionDetails: ["unused"] },
  {},
  { options: ["A (recommended)"], optionDetails: [null, "x"] },
];
export const golden: GoldenModule = { name: "questions", fns: { splitStep, choicesOf } as unknown as Record<string, Fn>, cases: [...titles.map((title): [string, unknown[]] => ["splitStep", [title]]), ...options.map((extra): [string, unknown[]] => ["choicesOf", [{ id: "r", kind: "select", title: "", createdAt: 0, ...extra }]])] };
