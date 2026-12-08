import { chatLink, chatLinkKey } from "../../../src/web/chat-link.js";
import type { Fn, GoldenModule } from "./types.js";
const cases: Array<[string, unknown[]]> = [
  ["chatLinkKey", [{ chatId: "live-1", sessionId: "omp/abc" }]],
  ["chatLinkKey", [{ chatId: "live-1", sessionId: null }]],
  ["chatLinkKey", [{ chatId: "live/2", sessionId: "pi λ/😀" }]],
  ["chatLink", ["http://127.0.0.1:4783", "omp/abc #1"]],
  ["chatLink", ["https://awui.local", "live/2"]],
  ["chatLink", ["https://awui.local", "pi λ/😀"]],
  ["chatLink", ["https://awui.local?x=1", "a+b&c=d"]],
  ["chatLink", ["https://awui.local", ""]],
];
export const golden: GoldenModule = { name: "chat-link", fns: { chatLink, chatLinkKey } as unknown as Record<string, Fn>, cases };
