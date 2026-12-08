import { atuiColumn, chatWidthLabel, CHAT_WIDTHS, nextChatWidth, ternColumn } from "../../../src/shared/chat-width.js";
import type { ChatWidth } from "../../../src/shared/protocol.js";
import type { GoldenModule } from "./types.js";
const widths: Array<ChatWidth | null> = [null, "comfortable", "wide", "full"];
const cases: Array<[string, unknown[]]> = [
  ["CHAT_WIDTHS", []],
  ...widths.map((width): [string, unknown[]] => ["chatWidthLabel", [width]]),
  ...widths.map((width): [string, unknown[]] => ["nextChatWidth", [width]]),
  ...widths.flatMap((width) => [-100, 0, 0.9, 1, 1.1, 89.9, 90, 104, 104.9, 120, 160, 200, 300, 1e10].map((content): [string, unknown[]] => ["atuiColumn", [width, content]])),
  ...widths.map((width): [string, unknown[]] => ["ternColumn", [width]]),
];
export const golden: GoldenModule = { name: "chat-width", fns: { CHAT_WIDTHS: () => CHAT_WIDTHS, chatWidthLabel, nextChatWidth, atuiColumn, ternColumn }, cases };
