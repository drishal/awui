import * as limitWords from "../../../src/web/limit-words.js";
import type { LimitAccount } from "../../../src/shared/protocol.js";
import { NOW, type Fn, type GoldenModule } from "./types.js";

const account = (over: Partial<LimitAccount>): LimitAccount => ({ id: "claude", source: "Claude Code", provider: "anthropic", windows: [], limited: false, at: NOW, ...over });

export const golden: GoldenModule = {
  name: "limit-words",
  fns: limitWords as unknown as Record<string, Fn>,
  cases: [
    ...[
      ["accountName", [account({})]],
      ["accountName", [account({ source: "omp", provider: "anthropic" })]],
      ["accountName", [account({ source: "omp", provider: "openai-codex" })]],
      ["accountName", [account({ source: "omp", provider: "openai" })]],
      ["accountName", [account({ source: "omp", provider: "google-gemini-cli" })]],
      ["accountName", [account({ source: "omp", provider: "google-antigravity" })]],
      ["accountName", [account({ source: "omp", provider: "github-copilot" })]],
      ["accountName", [account({ source: "omp", provider: "xai-oauth" })]],
      ["accountName", [account({ source: "omp", provider: "unknown-provider" })]],
    ].map((c) => c as [string, unknown[]]),
    ...[
      ["level", [0.5, false]],
      ["level", [0.7, false]],
      ["level", [0.75, false]],
      ["level", [0.9, false]],
      ["level", [0.95, false]],
      ["level", [0.1, true]],
      ["level", [null, false]],
      ["level", [null, true]],
    ].map((c) => c as [string, unknown[]]),
    ...[
      ["resetsIn", [NOW + 40 * 60_000, NOW]],
      ["resetsIn", [NOW + 192 * 60_000, NOW]],
      ["resetsIn", [NOW + 52 * 3_600_000, NOW]],
      ["resetsIn", [NOW + 48 * 3_600_000, NOW]],
      ["resetsIn", [NOW + 60_000, NOW]],
      ["resetsIn", [NOW + 30_000, NOW]],
      ["resetsIn", [NOW, NOW]],
      ["resetsIn", [NOW - 5 * 60_000, NOW]],
      ["resetsIn", [NOW + 10 * 86_400_000, NOW]],
      ["resetsIn", [null, NOW]],
    ].map((c) => c as [string, unknown[]]),
    ...[
      ["percent", [null]],
      ["percent", [0]],
      ["percent", [0.42]],
      ["percent", [0.426]],
      ["percent", [1]],
      ["percent", [0.004]],
    ].map((c) => c as [string, unknown[]]),
  ],
};
