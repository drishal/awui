import { describe, expect, it } from "vitest";
import type { ChatItem, ToolItem } from "../../src/shared/protocol.js";
import { buildTurns } from "../../src/web/turns.js";
import { chapters } from "../../src/web/chapters.js";

const tool = (id: string, extra: Partial<ToolItem> = {}): ChatItem => ({
  kind: "tool",
  id,
  name: "read",
  args: "",
  status: "done",
  output: "",
  truncated: false,
  category: "read",
  summary: "",
  paths: [],
  ...extra,
});

const turnsOf = (...items: ChatItem[]) => buildTurns([{ kind: "user", id: "u1", text: "go" }, ...items], "idle");
const labelsOf = (...items: ChatItem[]) => chapters(turnsOf(...items)).map(c => c.label);

describe("chapters", () => {
  it("numbers every prompted turn and derives its label from the prompt's own text", () => {
    const turns = buildTurns(
      [
        { kind: "user", id: "u1", text: "Fix the failing checkout test" },
        tool("t1"),
        { kind: "user", id: "u2", text: "Now run the whole suite" },
      ],
      "idle",
    );
    const list = chapters(turns);
    expect(list.map(c => c.ordinal)).toEqual([1, 2]);
    expect(list.map(c => c.id)).toEqual(["u1", "u2"]);
    expect(list.map(c => c.label)).toEqual(["Fix the failing checkout test", "Now run the whole suite"]);
  });

  it("labels from the first unquoted line and strips the markdown marks the label renders without", () => {
    expect(labelsOf()[0]).toBe("go");
    const turns = buildTurns(
      [
        { kind: "user", id: "u1", text: "> earlier reply\n**Fix** the `loop` in checkout" },
        { kind: "user", id: "u2", text: "   \n  \nsecond one" },
      ],
      "idle",
    );
    expect(chapters(turns).map(c => c.label)).toEqual(["Fix the loop in checkout", "second one"]);
  });

  it("falls back to Untitled request for a whitespace-only or empty prompt", () => {
    const turns = buildTurns([{ kind: "user", id: "u1", text: "   " }], "idle");
    expect(chapters(turns).map(c => c.label)).toEqual(["Untitled request"]);
  });

  it("truncates a long label once, at 80 characters, with an ellipsis", () => {
    const long = buildTurns([{ kind: "user", id: "u1", text: "x".repeat(200) }], "idle");
    const label = chapters(long)[0]?.label;
    expect(label?.length).toBe(80);
    expect(label?.endsWith("…")).toBe(true);
  });

  it("leaves a chapter unmarked when a tool call failed: the agent reads the error and carries on", () => {
    const list = chapters(turnsOf(tool("t1", { status: "error" }), { kind: "assistant", id: "a1", text: "fixed it", thinking: "", streaming: false }));
    expect(list[0]?.mark).toBeNull();
    // The same on a settled turn whose last call failed and nothing came after it.
    expect(chapters(turnsOf(tool("t1", { status: "error" })))[0]?.mark).toBeNull();
  });

  it("marks the turn waiting for you while an approval or a question has no answer, live or settled", () => {
    const ask: ChatItem = { kind: "request", id: "r1", request: { id: "perm-1", kind: "confirm", title: "Allow edit of src/a.ts?", createdAt: 1 } };
    const live = buildTurns([{ kind: "user", id: "u1", text: "go" }, ask], "running");
    expect(chapters(live)[0]?.mark).toEqual({ kind: "waiting", text: "Waiting for you" });
    // A settled chat still waits on it: the request was never answered, so the person is still the bottleneck.
    const settled = buildTurns([{ kind: "user", id: "u1", text: "go" }, ask], "idle");
    expect(chapters(settled)[0]?.mark).toEqual({ kind: "waiting", text: "Waiting for you" });
  });

  it("marks the last prompted turn as stopped when it ended in an error", () => {
    const failed = turnsOf({ kind: "assistant", id: "a1", text: "", thinking: "", streaming: false, error: "Provider refused\nthe request" });
    const mark = chapters(failed)[0]?.mark;
    expect(mark?.kind).toBe("error");
    expect(mark?.text.startsWith("Stopped: ")).toBe(true);
    expect(mark?.text).toBe("Stopped: Provider refused");
    // An error notice with no answer at all marks it the same way.
    const notice = chapters(turnsOf({ kind: "notice", id: "n1", level: "error", text: "stream dropped" }))[0]?.mark;
    expect(notice).toEqual({ kind: "error", text: "Stopped: stream dropped" });
  });

  it("marks a run the user stopped apart from a failure, and drops the mark once a later prompt arrives", () => {
    const stopped = buildTurns(
      [
        { kind: "user", id: "u1", text: "go" },
        { kind: "assistant", id: "a1", text: "Stopped", thinking: "", streaming: false, error: "Stopped" },
      ],
      "idle",
    );
    expect(chapters(stopped)[0]?.mark).toEqual({ kind: "stopped", text: "Stopped" });
    const continued = buildTurns(
      [
        { kind: "user", id: "u1", text: "go" },
        { kind: "assistant", id: "a1", text: "Stopped", thinking: "", streaming: false, error: "Stopped" },
        { kind: "user", id: "u2", text: "continue" },
        { kind: "assistant", id: "a2", text: "carried on", thinking: "", streaming: false },
      ],
      "idle",
    );
    const list = chapters(continued);
    // The user acted, so the stopped chapter loses its dot; the new chapter reads on its own ending.
    expect(list[0]?.mark).toBeNull();
    expect(list[1]?.mark).toBeNull();
  });

  it("leaves a live turn with no request, an answered turn and a turn with no answer text unmarked", () => {
    expect(chapters(buildTurns([{ kind: "user", id: "u1", text: "go" }, tool("t1", { status: "running" })], "running"))[0]?.mark).toBeNull();
    expect(chapters(turnsOf({ kind: "assistant", id: "a1", text: "done", thinking: "", streaming: false }))[0]?.mark).toBeNull();
    expect(chapters(turnsOf(tool("t1")))[0]?.mark).toBeNull();
  });

  it("keeps only the most recent 80 prompts, ordinals the prompts' true numbers", () => {
    const items: ChatItem[] = [];
    for (let i = 1; i <= 85; i++) {
      items.push({ kind: "user", id: `u${i}`, text: `prompt ${i}` });
    }
    const list = chapters(buildTurns(items, "idle"));
    expect(list.length).toBe(80);
    expect(list[0]).toMatchObject({ ordinal: 6, label: "prompt 6" });
    expect(list[79]).toMatchObject({ ordinal: 85, label: "prompt 85" });
  });
});
