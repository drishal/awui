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

  it("marks a live turn live, a failed tool or answer needs attention, and never a stopped run", () => {
    const turns = buildTurns(
      [
        { kind: "user", id: "u1", text: "first" },
        tool("t1", { status: "error" }),
        { kind: "user", id: "u2", text: "second" },
        { kind: "assistant", id: "a2", text: "Stopped", thinking: "", streaming: false, error: "Stopped" },
        { kind: "user", id: "u3", text: "third" },
      ],
      "running",
    );
    const list = chapters(turns);
    expect(list.map(c => c.status)).toEqual(["failed", "done", "live"]);
    expect(list[0]?.detail).toBe("Needs attention");
    expect(list[2]?.detail).toBe("Working now");
  });

  it("counts an error notice as needing attention, and a settled answered turn as done", () => {
    const failed = turnsOf({ kind: "notice", id: "n1", level: "error", text: "stream dropped" });
    expect(chapters(failed)[0]?.status).toBe("failed");
    const answered = turnsOf({ kind: "assistant", id: "a1", text: "done", thinking: "", streaming: false });
    expect(chapters(answered)[0]).toMatchObject({ status: "done", detail: "Answered" });
    const silent = turnsOf(tool("t1"));
    expect(chapters(silent)[0]).toMatchObject({ status: "done", detail: "No answer recorded" });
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
