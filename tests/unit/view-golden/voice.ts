import { insertVoice, voiceElapsed } from "../../../src/web/voice.js";
import type { GoldenModule } from "./types.js";

const drafts: Array<[string, number, string]> = [
  ["Check the inbox", 9, " shared "],
  ["Check this", 10, "!"],
  ["", 0, "hello"],
  ["", 0, "  spaced out  "],
  ["Before after", 7, "middle"],
  ["Before after", 12, "end"],
  ["Before after", 0, "start"],
  ["End.", 4, "more"],
  ["End,", 4, " more "],
  ["Hi 😀 there", 4, "friend"],
  ["a\nb", 2, "x"],
  ["after (", 7, ") done"],
  ["before", 6, ""],
  ["x", 99, "clamped"],
  ["lead ", 5, " two"],
  ["no space", 3, "mid"],
  ["no", 2, " space"],
];

export const golden: GoldenModule = {
  name: "voice",
  fns: { voiceElapsed, insertVoice },
  cases: [
    ...[-10, 0, 7_800, 59_999, 60_000, 300_000, 300_001].map((ms): [string, unknown[]] => ["voiceElapsed", [ms]]),
    ...drafts.map(([draft, caret, transcript]): [string, unknown[]] => ["insertVoice", [draft, caret, transcript]]),
  ],
};
