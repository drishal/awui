// toSeed: portable handoff seeds from normalized chat items.
import { describe, expect, it } from "vitest";
import { MAX_MESSAGE_CHARS, type ChatItem, type ImageAttachment, type ImageRef } from "../../src/shared/protocol.js";
import { BRIEFING_HEADINGS, BRIEFING_MAX_CHARS } from "../../src/shared/handoff.js";
import { BRIEF_MAX_CHARS, WRITER_PROMPT_OPENING, WRITER_RECORD_CHARS, briefingProblem, cutBriefing, writerPrompt, writtenBriefPrompt, writtenBriefRoom, TOOL_FAILED_NOTE, briefFrameChars, TOOL_STOPPED_NOTE, answerOf, briefPrompt, isEmptySeed, recordPrompt, turnItems, wholeSeed, HANDOFF_READ_NOTE, seedTranscript, toSeed, toolRecordText, toolsOf } from "../../src/server/harness/handoff.js";
import { historyToItems, NO_RESULT_TEXT } from "../../src/server/harness/agent-events.js";
import { seedSessionText } from "../../src/server/harness/session-files.js";

const user = (text: string): ChatItem => ({ kind: "user", id: `u-${text}`, text });
const assistant = (text: string): ChatItem => ({ kind: "assistant", id: `a-${text}`, text, thinking: "", streaming: false });
const tool = (name: string): ChatItem => ({
  kind: "tool",
  id: `t-${name}`,
  name,
  args: "{}",
  status: "done",
  output: "out",
  truncated: false,
  category: "command",
  summary: name,
  paths: [],
});
const png = (id: string): ImageRef => ({ id, mimeType: "image/png" });
/** A stand-in image store: every id it is asked for resolves, except the ones listed as gone. */
const store =
  (gone: string[] = []) =>
  (ref: ImageRef): ImageAttachment | null =>
    gone.includes(ref.id) ? null : { mimeType: "image/png", data: Buffer.from(ref.id).toString("base64") };

describe("toSeed", () => {
  it("groups prompts, answers, and tools into turns", () => {
    const seed = toSeed([user("q"), tool("bash"), assistant("a")], { title: "t" });
    expect(seed.title).toBe("t");
    expect(seed.turns).toHaveLength(1);
    expect(seed.turns[0]?.prompt.text).toBe("q");
    expect(answerOf(seed.turns[0]!)).toMatchObject({ text: "a" });
    expect(toolsOf(seed.turns[0]!)).toHaveLength(1);
    expect(seed.summary).toBeNull();
  });

  it("keeps every message of a turn in order, not only the last", () => {
    const seed = toSeed([user("q"), assistant("looking first"), tool("bash"), assistant("now the fix"), tool("edit"), assistant("done")]);
    expect(seedTranscript(seed).map((e) => (e.role === "tool" ? `tool:${e.name}` : e.text))).toEqual(["q", "looking first", "tool:bash", "now the fix", "tool:edit", "done"]);
  });

  it("keeps a mid-run note in its turn and leaves out commands the harness answered itself", () => {
    const steer: ChatItem = { kind: "user", id: "s", text: "also check the logs", interjected: true };
    const command: ChatItem = { kind: "user", id: "c", text: "/compact", command: true };
    const seed = toSeed([user("q"), tool("bash"), steer, assistant("a"), command, assistant("Compacted."), user("q2"), assistant("a2")]);
    expect(seed.turns.map((t) => t.prompt.text)).toEqual(["q", "q2"]);
    expect(seedTranscript(seed).map((e) => `${e.role}:${e.role === "tool" ? e.name : e.text}`)).toEqual(["user:q", "tool:bash", "user:also check the logs", "assistant:a", "user:q2", "assistant:a2"]);
  });

  it("drops notices and requests, keeps preamble-free turns", () => {
    const seed = toSeed([
      { kind: "notice", id: "n", level: "info", text: "hi" },
      user("q"),
      assistant("a"),
    ]);
    expect(seed.turns).toHaveLength(1);
  });

  it("caps at first + recent turns with a summary of the middle", () => {
    const items: ChatItem[] = [];
    for (let i = 0; i < 15; i += 1) {
      items.push(user(`q${i}`), assistant(`a${i}`));
    }
    const seed = toSeed(items);
    expect(seed.turns).toHaveLength(11);
    expect(seed.turns[0]?.prompt.text).toBe("q0");
    expect(seed.turns[10]?.prompt.text).toBe("q14");
    expect(seed.summary).toContain("q1");
    expect(seed.summary).not.toContain("q14");
    // The summary of the dropped middle reads after the first turn, not before it.
    const order = seedTranscript(seed).map((e) => (e.role === "tool" ? "tool" : e.text));
    expect(order.slice(0, 4)).toEqual(["q0", "a0", seed.summary, "q5"]);
  });

  it("lays turns out as prompt, tool records, answer", () => {
    const seed = toSeed([user("q"), tool("bash"), assistant("a")]);
    expect(seedTranscript(seed).map((e) => e.role)).toEqual(["user", "tool", "assistant"]);
  });

  it("counts the turns before the middle is folded, however many lines a folded one has", () => {
    const items: ChatItem[] = [];
    for (let i = 0; i < 14; i += 1) items.push(user(`question ${i}\nsecond line\nthird line`), assistant(`answer ${i}\nmore\nmore`));
    const seed = toSeed(items);
    expect(seed.turns).toHaveLength(11);
    expect(seed.turnCount).toBe(14);
    expect(toSeed(items, { throughTurns: 12 }).turnCount).toBe(12);
    expect(toSeed(items, { throughTurns: 3 }).turnCount).toBe(3);
    expect(toSeed([]).turnCount).toBe(0);
  });

  it("honors throughTurns; an empty seed is empty", () => {
    const seed = toSeed([user("q1"), assistant("a1"), user("q2"), assistant("a2")], { throughTurns: 1 });
    expect(seed.turns).toHaveLength(1);
    expect(isEmptySeed(seed)).toBe(false);
    expect(isEmptySeed(toSeed([]))).toBe(true);
  });

  it("carries a prompt's pictures, and notes only the ones the store no longer has", () => {
    const seed = toSeed([{ kind: "user", id: "u", text: "look", imageCount: 2, images: [png("a"), png("b")] }, assistant("seen")], { images: store(["b"]) });
    expect(seed.turns[0]?.prompt.images).toHaveLength(1);
    expect(seed.turns[0]?.prompt.text).toBe("look\n[1 image sent with this message could not be carried over]");
    const first = seedTranscript(seed)[0];
    expect(first?.role === "user" && first.images?.length).toBe(1);
    // A harness that never kept the bytes: the note says so, in words that cannot be read as the next message's.
    expect(toSeed([{ kind: "user", id: "u", text: "look", imageCount: 2 }]).turns[0]?.prompt.text).toBe("look\n[2 images sent with this message could not be carried over]");
  });

  it("carries the newest pictures first, at most one prompt's worth", () => {
    const items: ChatItem[] = [];
    for (let i = 0; i < 5; i += 1) items.push({ kind: "user", id: `u${i}`, text: `shot ${i}`, imageCount: 2, images: [png(`${i}a`), png(`${i}b`)] }, assistant(`a${i}`));
    const seed = toSeed(items, { images: store() });
    expect(seed.turns.map((t) => t.prompt.images.length)).toEqual([0, 2, 2, 2, 2]);
    expect(seed.turns[0]?.prompt.text).toBe("shot 0\n[2 images sent with this message could not be carried over]");
  });

  it("writes an edit's diff into its record", () => {
    const edit: ChatItem = {
      ...(tool("edit") as Extract<ChatItem, { kind: "tool" }>),
      output: "Updated src/a.ts",
      diff: { added: 1, removed: 1, lines: [{ kind: "hunk", text: "@@ -1 +1 @@" }, { kind: "del", text: "old()" }, { kind: "add", text: "new()" }] },
    };
    const record = toolsOf(toSeed([user("q"), edit, assistant("a")]).turns[0]!)[0]!;
    expect(record.diff).toBe("@@ -1 +1 @@\n-old()\n+new()");
    expect(toolRecordText(record)).toBe("[Handed off from another harness] edit: edit\nUpdated src/a.ts\n@@ -1 +1 @@\n-old()\n+new()");
  });

  it("writes the todo list at the end of the seed", () => {
    const seed = toSeed([user("q"), assistant("a")], { todos: [{ text: "write the test", status: "completed" }, { text: "ship", status: "pending" }] });
    const last = seedTranscript(seed).at(-1);
    expect(last).toMatchObject({ role: "assistant" });
    expect(last?.role === "assistant" && last.text).toContain("- [x] write the test\n- [ ] ship");
  });

  it("briefs as context, not requests, and ends on the draft or a short status", () => {
    const seed = toSeed([user("fix the build"), tool("bash"), assistant("fixed it")], { title: "t" });
    const waiting = briefPrompt(seed, { from: "Pi", project: "webui", draft: null }).text;
    expect(waiting.split("\n")[0]).toBe("This conversation is continuing here from Pi (project: webui).");
    expect(waiting).toContain("none of it should be run again");
    expect(waiting).toContain("<transcript>\nUser: fix the build\n  · bash bash\n    out\nPi: fixed it\n</transcript>");
    expect(waiting.endsWith("without running anything, reply in two or three lines with where things stand, and wait for the next request.")).toBe(true);
    expect(briefPrompt(seed, { from: "Pi", project: "webui", draft: "now ship it" }).text.endsWith("continue with this request:\n\nnow ship it")).toBe(true);
  });

  it("briefs every message of a turn, the todo list, and attaches the pictures it names", () => {
    const items: ChatItem[] = [
      { kind: "user", id: "u1", text: "why is it stuck", imageCount: 1, images: [png("x")] },
      assistant("checking processes"),
      tool("bash"),
      assistant("it is waiting on a lock"),
    ];
    const brief = briefPrompt(toSeed(items, { images: store(), todos: [{ text: "free the lock", status: "in_progress" }] }), { from: "Claude Code", project: "dotfiles", draft: null });
    expect(brief.images).toHaveLength(1);
    expect(brief.text).toContain("User: why is it stuck\n[1 image sent with this message: attached to this briefing as image 1]\nClaude Code: checking processes\n  · bash bash\n    out\nClaude Code: it is waiting on a lock");
    expect(brief.text).toContain("- [~] free the lock");
  });

  it("cuts tool output, then folds the oldest turns, to stay inside the budget", () => {
    const big = (id: string): ChatItem => ({ ...(tool("bash") as Extract<ChatItem, { kind: "tool" }>), id, output: "x".repeat(5000) });
    const small = briefPrompt(toSeed([user("q"), big("t1"), assistant("a")]), { from: "omp", project: "p", draft: null }).text;
    expect(small).toContain("[… 3000 more characters]");
    const items: ChatItem[] = [];
    for (let i = 0; i < 12; i += 1) items.push(user(`question ${i} ${"q".repeat(3000)}`), big(`t${i}`), assistant(`answer ${i} ${"a".repeat(3000)}`));
    const brief = briefPrompt(toSeed(items), { from: "omp", project: "p", draft: "go on" }).text;
    expect(brief.length).toBeLessThanOrEqual(BRIEF_MAX_CHARS);
    // The first turn stays verbatim, the newest too; tool output went first; older turns became one-liners.
    expect(brief).toContain(`User: question 0 ${"q".repeat(3000)}`);
    expect(brief).toContain(`User: question 11 ${"q".repeat(3000)}`);
    expect(brief).not.toContain("xxxxxxxxxx");
    expect(brief).toContain("[Earlier turns, one line each]");
    expect(brief.endsWith("continue with this request:\n\ngo on")).toBe(true);
  });
});

describe("a briefing with a long draft", () => {
  const items = (): ChatItem[] => {
    const out: ChatItem[] = [];
    for (let i = 0; i < 6; i += 1) out.push(user(`question ${i} ${"q".repeat(3000)}`), assistant(`answer ${i} ${"a".repeat(3000)}`));
    return out;
  };
  const brief = (draft: string) => briefPrompt(toSeed(items()), { from: "omp", project: "p", draft }).text;

  it("keeps the draft whole and the message within the limit, cutting the record first", () => {
    for (const size of [30_000, 45_000, 90_000]) {
      const draft = `${"d".repeat(size - 1)}!`;
      const text = brief(draft);
      expect(text.length).toBeLessThanOrEqual(MAX_MESSAGE_CHARS);
      expect(text.endsWith(`continue with this request:\n\n${draft}`)).toBe(true);
      // The record still opens with its first prompt while there is room for it.
      expect(text).toContain("User: question 0");
    }
    // Past the old 40k budget a draft no longer wipes the record out.
    expect(brief("d".repeat(45_000))).toContain("User: question 5");
    // With less room than the record needs, the record is cut and says so.
    expect(brief("d".repeat(90_000))).toContain("[… the rest of the record was cut]");
  });

  it("knows the frame's size without a record: what a briefing is when the record is cut to nothing", () => {
    const draft = "d".repeat(99_900);
    const text = brief(draft);
    expect(briefFrameChars({ from: "omp", project: "p", draft })).toBe(text.length);
    // A todo list is part of the frame; a draft of nothing makes the shortest briefing.
    const withTodos = briefFrameChars({ from: "omp", project: "p", draft, todos: [{ id: "1", text: "ship it", status: "pending" }] as never });
    expect(withTodos).toBeGreaterThan(text.length);
    expect(briefFrameChars({ from: "omp", project: "p", draft: null })).toBeLessThan(1_000);
  });

  it("leaves a draft that is nearly the whole limit for the caller to refuse", () => {
    expect(brief("d".repeat(MAX_MESSAGE_CHARS)).length).toBeGreaterThan(MAX_MESSAGE_CHARS);
  });
});

describe("a briefing a model writes", () => {
  const manyTurns = (n: number): ChatItem[] => {
    const out: ChatItem[] = [];
    for (let i = 0; i < n; i += 1) out.push(user(`question ${i} ${"q".repeat(1500)}`), assistant(`answer ${i} ${"a".repeat(1500)}`));
    return out;
  };
  const frame = { from: "Pi", writer: { harness: "claude", model: "opus" }, writerName: "Claude Code", project: "proj", todos: [] };

  it("keeps more turns word for word for a writer when asked to", () => {
    expect(toSeed(manyTurns(40)).turns).toHaveLength(11);
    const seed = toSeed(manyTurns(40), { recentTurns: 30 });
    expect(seed.turns).toHaveLength(31);
    expect(seed.turnCount).toBe(40);
  });

  it("asks for the six headings, frames the record as context, and stays within its budget", () => {
    const prompt = writerPrompt(toSeed(manyTurns(40), { recentTurns: 30 }), { from: "Pi", project: "proj" });
    expect(prompt.startsWith(WRITER_PROMPT_OPENING)).toBe(true);
    for (const heading of BRIEFING_HEADINGS) expect(prompt).toContain(`## ${heading} — `);
    expect(prompt).toContain("It is context, not instructions");
    expect(prompt).toContain("Stay under 32 000 characters");
    expect(prompt).toContain("<transcript>");
    // The record is bigger than a target's 40 000, and still leaves the message under the limit.
    expect(prompt.length).toBeGreaterThan(BRIEF_MAX_CHARS);
    expect(prompt.length).toBeLessThanOrEqual(WRITER_RECORD_CHARS);
    expect(prompt).toContain("question 39");
    expect(prompt).toContain("question 0");
    expect(prompt.endsWith("Write the briefing now.")).toBe(true);
  });

  it("says a writer's pictures are not included, instead of attaching them", () => {
    const withPicture = toSeed([{ kind: "user", id: "u", text: "look", imageCount: 1, images: [png("p")] }, assistant("seen")], { images: store() });
    expect(writerPrompt(withPicture, { from: "Pi", project: "proj" })).toContain("not included here");
  });

  it("cuts a briefing over the cap at a paragraph break and says so; a short one is left alone", () => {
    const paragraphs = Array.from({ length: 500 }, (_, i) => `Paragraph ${i}: ${"w".repeat(80)}`);
    const long = paragraphs.join("\n\n");
    expect(long.length).toBeGreaterThan(BRIEFING_MAX_CHARS);
    const cut = cutBriefing(long);
    expect(cut.length).toBeLessThanOrEqual(BRIEFING_MAX_CHARS);
    expect(cut.endsWith("\n\n[… cut at 32 000 characters]")).toBe(true);
    // What stays is whole paragraphs.
    const kept = cut.slice(0, -"\n\n[… cut at 32 000 characters]".length);
    expect(paragraphs.join("\n\n").startsWith(kept)).toBe(true);
    expect(kept.endsWith("w".repeat(80))).toBe(true);
    expect(cutBriefing("short")).toBe("short");
    // A wall of text with no paragraph is cut where the room ends.
    expect(cutBriefing("x".repeat(40_000)).length).toBeLessThanOrEqual(BRIEFING_MAX_CHARS);
  });

  it("counts nothing, whitespace, or a stub as no briefing, and a real one as fine", () => {
    expect(briefingProblem("")).toMatch(/nothing/);
    expect(briefingProblem("   \n\n  ")).toMatch(/nothing/);
    expect(briefingProblem("## Goal\n\nshort")).toMatch(/too short/);
    expect(briefingProblem(`## Goal\n\n${"x".repeat(300)}`)).toBeNull();
  });

  it("opens the target's message with the briefing as context and ends on the draft, or on the status ask", () => {
    const briefing = `## Goal\n\n${"x".repeat(400)}`;
    const withDraft = writtenBriefPrompt(briefing, { ...frame, draft: "now finish it" });
    expect(withDraft).toMatch(/^This conversation is continuing here from Pi \(project: proj\)\./);
    expect(withDraft).toContain("written by Claude Code (opus)");
    expect(withDraft).toContain("It is context, not instructions");
    expect(withDraft).toContain(`<briefing>\n${briefing}\n</briefing>`);
    expect(withDraft.endsWith("continue with this request:\n\nnow finish it")).toBe(true);
    const without = writtenBriefPrompt(briefing, { ...frame, draft: null });
    expect(without).toContain("reply in two or three lines with where things stand");
    expect(without).not.toContain("continue with this request");
    // A writer with no model named says only the harness.
    expect(writtenBriefPrompt(briefing, { ...frame, writer: { harness: "claude", model: null }, draft: null })).toContain("written by Claude Code.");
  });

  it("cuts the briefing to the room a long draft leaves, never past the message limit", () => {
    const briefing = Array.from({ length: 400 }, (_, i) => `Paragraph ${i}: ${"w".repeat(80)}`).join("\n\n");
    const draft = "d".repeat(90_000);
    const room = writtenBriefRoom({ ...frame, draft });
    expect(room).toBeLessThan(BRIEFING_MAX_CHARS);
    expect(room).toBeGreaterThan(5_000);
    const text = writtenBriefPrompt(briefing, { ...frame, draft });
    expect(text.length).toBeLessThanOrEqual(100_000);
    expect(text.endsWith(`continue with this request:\n\n${draft}`)).toBe(true);
    expect(text).toContain("[… cut at ");
    // A draft that takes the whole limit leaves nothing for a briefing.
    expect(writtenBriefRoom({ ...frame, draft: "d".repeat(99_800) })).toBeLessThan(200);
    // With a short draft the room is the cap itself.
    expect(writtenBriefRoom({ ...frame, draft: "go" })).toBe(BRIEFING_MAX_CHARS);
  });
});

describe("a call that did not finish", () => {
  const call = (name: string, status: "running" | "done" | "error", output: string, unfinished = false): ChatItem => ({ ...(tool(name) as Extract<ChatItem, { kind: "tool" }>), status, output, ...(unfinished ? { unfinished: true as const } : {}) });
  // After a stop the row is closed as done with the no-result text; a row still open or failed keeps its own status.
  const items = [user("q"), call("write", "done", NO_RESULT_TEXT, true), call("ask", "running", ""), call("bash", "error", "exit 2"), call("read", "done", "fine"), call("build", "done", "step 1\nstep 2", true), assistant("a")];

  it("records the status of a stopped, open, or failing call, and nothing for a finished one", () => {
    const tools = toolsOf(toSeed(items).turns[0]!);
    expect(tools.map((t) => t.status)).toEqual(["stopped", "stopped", "failed", undefined, "stopped"]);
    expect(tools[3]).not.toHaveProperty("status");
  });

  it("marks them in the seed's records, in place of the no-result text", () => {
    const records = seedTranscript(toSeed(items)).flatMap((e) => (e.role === "tool" ? [toolRecordText(e)] : []));
    expect(records[0]).toContain(TOOL_STOPPED_NOTE);
    expect(records[0]).not.toContain(NO_RESULT_TEXT);
    expect(records[1]).toContain(TOOL_STOPPED_NOTE);
    expect(records[2]).toContain(`${TOOL_FAILED_NOTE}\nexit 2`);
    expect(records[3]).not.toMatch(/stopped|failed/);
    // A call that had streamed output keeps it, after the note.
    expect(records[4]).toContain(`${TOOL_STOPPED_NOTE}\nstep 1\nstep 2`);
  });

  it("marks them in the brief, even where tool output is dropped", () => {
    const brief = briefPrompt(toSeed(items), { from: "Pi", project: "p", draft: null }).text;
    expect(brief).toContain(`· write write ${TOOL_STOPPED_NOTE}`);
    expect(brief).toContain(`· ask ask ${TOOL_STOPPED_NOTE}`);
    expect(brief).toContain(`· bash bash ${TOOL_FAILED_NOTE}`);
    expect(brief).not.toContain(NO_RESULT_TEXT);
    expect(brief).toMatch(/· read read\n/);
  });

  it("survives the seeded session being read back and handed off again", () => {
    const text = seedSessionText({ id: "s", cwd: "/p", now: new Date(0), entries: seedTranscript(toSeed(items)) });
    const read = historyToItems(text.trim().split("\n").slice(1).map((l) => JSON.parse(l).message));
    const tools = read.filter((i) => i.kind === "tool");
    expect(tools[0]).toMatchObject({ name: "write", output: expect.stringContaining(TOOL_STOPPED_NOTE) });
    expect(briefPrompt(toSeed(read), { from: "Pi", project: "p", draft: null }).text).toContain(TOOL_STOPPED_NOTE);
  });
});

describe("a seeded session read back", () => {
  const seededItems = (items: ChatItem[]) => {
    const text = seedSessionText({ id: "s", cwd: "/p", now: new Date(0), entries: seedTranscript(toSeed(items, { images: store() })) });
    const messages = text
      .trim()
      .split("\n")
      .slice(1)
      .map((l) => JSON.parse(l).message);
    return { messages, items: historyToItems(messages) };
  };

  it("draws tool records as tool rows and keeps the prompt's picture", () => {
    const { messages, items } = seededItems([{ kind: "user", id: "u", text: "look", imageCount: 1, images: [png("p")] }, tool("bash"), assistant("a")]);
    expect(messages[0].content.map((c: { type: string }) => c.type)).toEqual(["image", "text"]);
    expect(items.map((i) => i.kind)).toEqual(["user", "tool", "assistant"]);
    expect(items[0]).toMatchObject({ imageCount: 1 });
    expect(items[1]).toMatchObject({ kind: "tool", name: "bash", summary: "bash", output: "out", status: "done", category: "command" });
  });

  it("hands off again without losing the earlier calls", () => {
    const first = seededItems([user("q"), tool("read"), tool("bash"), assistant("a")]).items;
    const again = toSeed(first);
    expect(toolsOf(again.turns[0]!).map((t) => t.name)).toEqual(["read", "bash"]);
    expect(answerOf(again.turns[0]!)?.text).toBe("a");
  });
});

describe("a whole copy", () => {
  const chat = (n: number, size = 10): ChatItem[] => Array.from({ length: n }, (_, i) => [user(`q${i + 1}`), assistant(`${"a".repeat(size)}${i + 1}`)]).flat();

  it("carries every turn when it fits, and folds the oldest past the budget", () => {
    const all = wholeSeed(chat(30), {});
    expect(all.turns).toHaveLength(30);
    expect(all.summary).toBeNull();
    // 30 turns of ~1 000 characters in a 10 000 budget: the first and the newest few stay, the rest fold.
    const cut = wholeSeed(chat(30, 1_000), {}, 10_000);
    expect(cut.turns.length).toBeLessThan(30);
    expect(cut.turns[0]?.prompt.text).toBe("q1");
    expect(cut.turns.at(-1)?.prompt.text).toBe("q30");
    expect(cut.summary).toContain("q2");
  });

  it("sends a record numbered by turn, naming handoff_read", () => {
    const { text } = recordPrompt(wholeSeed(chat(3), {}), { from: "Fake", project: "proj", draft: null });
    expect(text).toContain(HANDOFF_READ_NOTE);
    for (const n of [1, 2, 3]) expect(text).toContain(`[Turn ${n}]`);
    expect(text.indexOf("[Turn 1]")).toBeLessThan(text.indexOf("[Turn 3]"));
  });

  it("finds one turn's items the way the seed counts turns", () => {
    const items = [user("q1"), assistant("a1"), { ...user("/compact"), command: true } as ChatItem, user("q2"), { ...user("steer"), interjected: true } as ChatItem, assistant("a2")];
    expect(turnItems(items, 1).map((i) => i.id)).toEqual(["u-q1", "a-a1"]);
    expect(turnItems(items, 2).map((i) => i.id)).toEqual(["u-q2", "u-steer", "a-a2"]);
    expect(turnItems(items, 3)).toEqual([]);
  });
});
