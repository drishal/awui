import { CLEANUP_WORD, STATUS_WORD, loserState } from "../../../src/web/race-words.js";
import type { RaceMemberView } from "../../../src/shared/protocol.js";
import type { Fn, GoldenModule } from "./types.js";

const member = (over: Partial<RaceMemberView>): RaceMemberView => ({
  chatId: "c1", harnessId: "pi", model: null, branch: "awui/race", worktree: "race", startedAt: 1,
  status: "settled", winner: false, ...over,
});

export const golden: GoldenModule = {
  name: "race-words",
  fns: {
    statusWord: (status: RaceMemberView["status"]) => STATUS_WORD[status],
    loserState: loserState,
    cleanupWord: (reason: string) => CLEANUP_WORD[reason] ?? reason,
  } as unknown as Record<string, Fn>,
  cases: [
    ...(["running", "settled", "failed", "closed"] as const).map((status): [string, unknown[]] => ["statusWord", [status]]),
    ["loserState", [member({ status: "running" })]],
    ["loserState", [member({ status: "running", dirty: true })]],
    ["loserState", [member({ status: "settled", dirty: true })]],
    ["loserState", [member({ status: "settled", dirty: false })]],
    ["loserState", [member({ status: "settled" })]],
    ["loserState", [member({ status: "settled", unmerged: 0 })]],
    ["loserState", [member({ status: "settled", unmerged: 1 })]],
    ["loserState", [member({ status: "settled", unmerged: 3 })]],
    ["loserState", [member({ status: "failed" })]],
    ["loserState", [member({ status: "closed" })]],
    ["loserState", [member({ status: "closed", unmerged: 0 })]],
    ["loserState", [member({ status: "closed", dirty: true })]],
    ["loserState", [member({ status: "closed", dirty: false, unmerged: 2 })]],
    ...Object.keys(CLEANUP_WORD).map((reason): [string, unknown[]] => ["cleanupWord", [reason]]),
    ["cleanupWord", ["future_reason"]],
    ["cleanupWord", [""]],
  ],
};
