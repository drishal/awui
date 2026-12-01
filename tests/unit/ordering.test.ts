// A transcript's order is its items' order, and nothing repairs an event that arrived out of
// order. The canonical sequence lives in one constant, so a fixture whose two events are swapped
// disagrees with it instead of quietly producing the same blocks — if `buildTurns` ever re-sorts
// or regroups what the harness sent, one of these cases fails.
//
// The handoff banner is not a ChatItem: the app draws it above the conversation from the handoff
// result, so it has no place in this fixture and is asserted in tests/e2e/ordering.spec.ts.
import { describe, expect, it } from "vitest";
import type { ChatItem } from "../../src/shared/protocol.js";
import { buildTurns, type Turn } from "../../src/web/turns.js";

const call = (id: string): ChatItem => ({ kind: "tool", id, name: "read", args: "", status: "done", output: "", truncated: false, category: "read", summary: "", paths: [] });
const reply = (id: string, text: string): ChatItem => ({ kind: "assistant", id, text, thinking: "", streaming: false });
const notice = (id: string): ChatItem => ({ kind: "notice", id, level: "info", text: "Compacted conversation automatically" });
const prompt = (id: string, text: string): ChatItem => ({ kind: "user", id, text });

/** An answer rather than a remark before more work: a paragraph, a list and a blank line between them. */
const ANSWER = "The answer.\n\n- one line\n- another line";

/** One transcript's order: each turn's prompt, the work it folded, its answer, then the work after it. */
function sequenceOf(turns: Turn[]): string[] {
  return turns.flatMap((turn) => [
    ...(turn.prompt ? [`prompt:${turn.prompt.text}`] : []),
    ...turn.process.map(labelOf),
    ...(turn.answer ? [`answer:${turn.answer.id}`] : []),
    ...turn.workAfter.map((item) => `after:${labelOf(item)}`),
  ]);
}

function labelOf(item: ChatItem): string {
  switch (item.kind) {
    case "tool":
      return `tool:${item.id}`;
    case "notice":
      return `notice:${item.id}`;
    case "assistant":
      return `reply:${item.id}`;
    case "request":
      return `request:${item.id}`;
    case "user":
      return `note:${item.id}`;
  }
}

/** The order the harness sent, once per surface: a prompt, a call, an extension's notice, the answer. */
const CANONICAL = ["prompt:first question", "tool:read-1", "notice:n-1", "answer:answer-1", "prompt:second question", "tool:read-2", "answer:answer-2"];

/** The same events with the first turn's answer and its call swapped: not the canonical order, and read in the order it arrived. */
const SWAPPED = ["prompt:first question", "answer:answer-1", "after:tool:read-1", "after:notice:n-1", "prompt:second question", "tool:read-2", "answer:answer-2"];

const firstTurn = [prompt("u-1", "first question"), call("read-1"), notice("n-1"), reply("answer-1", ANSWER)];
const secondTurn = [prompt("u-2", "second question"), call("read-2"), reply("answer-2", "Done.")];

describe("a transcript's order", () => {
  it("follows the items as they arrived", () => {
    const turns = buildTurns([...firstTurn, ...secondTurn], "idle");
    expect(sequenceOf(turns)).toEqual(CANONICAL);
    expect(turns.map((turn) => turn.prompt?.text)).toEqual(["first question", "second question"]);
  });

  it("is the live order while the run goes", () => {
    // Running, with the first turn's answer still to come: the same prefix, in the same order.
    const turns = buildTurns([...firstTurn.slice(0, 3), ...secondTurn], "running");
    expect(sequenceOf(turns).slice(0, 3)).toEqual(CANONICAL.slice(0, 3));
  });

  it("does not read as the canonical order once two events are swapped", () => {
    // The answer arrives before the call it answers: the reply stands where it came, and the
    // work that followed it hangs below as work after the answer.
    const swapped = [prompt("u-1", "first question"), reply("answer-1", ANSWER), call("read-1"), notice("n-1"), ...secondTurn];
    const order = sequenceOf(buildTurns(swapped, "idle"));
    expect(order).toEqual(SWAPPED);
    expect(order).not.toEqual(CANONICAL);
  });
});
