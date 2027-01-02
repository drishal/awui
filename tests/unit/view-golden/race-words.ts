import { CLEANUP_WORD, STATUS_WORD, loserState, memberLabels } from "../../../src/web/race-words.js";
import type { RaceMemberView } from "../../../src/shared/protocol.js";
import type { Fn, GoldenModule } from "./types.js";

const member = (over: Partial<RaceMemberView>): RaceMemberView => ({
  chatId: "c1", harnessId: "pi", model: null, thinkingLevel: null, branch: "awui/race", worktree: "race", startedAt: 1,
  status: "settled", winner: false, ...over,
});

export const golden: GoldenModule = {
  name: "race-words",
  fns: {
    statusWord: (status: RaceMemberView["status"]) => STATUS_WORD[status],
    loserState: loserState,
    memberLabels: memberLabels,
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
    // One run each: names alone, whatever they run on.
    ["memberLabels", [[member({ harnessId: "pi", model: "anthropic/opus" }), member({ harnessId: "claude", model: "opus" })], ["Pi", "Claude Code"]]],
    // The same agent twice: the model, then the level, then a number.
    ["memberLabels", [[member({ model: "a/opus" }), member({ model: "a/sonnet" }), member({ harnessId: "claude" })], ["Pi", "Pi", "Claude Code"]]],
    ["memberLabels", [[member({ model: "a/opus", thinkingLevel: "low" }), member({ model: "a/opus" }), member({ model: "a/sonnet", thinkingLevel: "low" })], ["Pi", "Pi", "Pi"]]],
    ["memberLabels", [[member({ model: "a/opus" }), member({ model: "a/opus" }), member({}), member({})], ["Pi", "Pi", "Pi", "Pi"]]],
    // One model from two providers keeps the whole ids.
    ["memberLabels", [[member({ model: "a/opus" }), member({ model: "b/opus" })], ["Pi", "Pi"]]],
    ["memberLabels", [[member({ harnessId: "gone" })], []]],
    ["memberLabels", [[], []]],
  ],
};
