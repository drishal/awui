import { describe, expect, it } from "vitest";
import { endedIds, islandBubble, islandEvent, islandNotes, islandSections, NO_PEEK, PEEK_MS, PEEK_QUIET_MS, PEEK_RUN_MS, peekAt, VOICE_NOTE, type IslandInput } from "../../src/web/island.js";
import type { DelegatedTaskView, TodoItem } from "../../src/shared/protocol.js";

const git: IslandInput["git"] = { branch: "main", head: "abc", files: [], more: 0, counts: { conflicts: 0 } as NonNullable<IslandInput["git"]>["counts"], operation: null } as unknown as IslandInput["git"];
const idle: IslandInput = {
  asking: false, working: false, notice: null, lost: false, queue: { steering: [], followUp: [] }, chain: [], chainPaused: null,
  jobs: null, background: [], tasks: [], todos: [], recap: null, git, env: false, panel: null,
};
const todo = (text: string, status: string): TodoItem => ({ text, status }) as TodoItem;
const task = (id: string, extra: Partial<DelegatedTaskView> = {}): DelegatedTaskView => ({ id, title: `Task ${id}`, state: "running", ...extra }) as DelegatedTaskView;
const plan = [todo("Read it", "completed"), todo("Fix it", "in_progress"), todo("Test it", "pending")];
const ids = (input: IslandInput) => islandNotes(input).map((note) => note.id);

describe("what the island says", () => {
  it("is the branch alone when nothing is going on, and nothing without one", () => {
    expect(ids(idle)).toEqual(["git"]);
    expect(islandBubble(islandNotes(idle))).toBeNull();
    expect(islandNotes({ ...idle, git: null })).toEqual([]);
  });

  it("leaves direnv to the branch's own pill, and names it only where there is no branch", () => {
    expect(ids({ ...idle, env: true })).toEqual(["git"]);
    expect(islandBubble(islandNotes({ ...idle, env: true }))).toBeNull();
    expect(ids({ ...idle, git: null, env: true })).toEqual(["env"]);
  });

  it("puts a question before everything, and still leads to what runs beside it", () => {
    const notes = islandNotes({ ...idle, asking: true, working: true, todos: plan, tasks: [task("a")] });
    expect(notes[0]!.id).toBe("ask");
    expect(islandBubble(notes)!.id).toBe("plan");
    expect(islandBubble(islandNotes({ ...idle, asking: true, tasks: [task("a")] }))!.id).toBe("workers");
  });

  it("keeps what it said in the bubble while it is dictation's face", () => {
    expect(islandBubble([VOICE_NOTE, ...islandNotes({ ...idle, tasks: [task("a")] })])!.id).toBe("workers");
    expect(islandBubble([VOICE_NOTE, ...islandNotes(idle)])!.id).toBe("git");
    expect(islandBubble([VOICE_NOTE])).toBeNull();
  });

  it("names the step under way with its share, and leaves its helpers to the bubble", () => {
    const notes = islandNotes({ ...idle, working: true, todos: plan, tasks: [task("a"), task("b")] });
    expect(notes[0]).toMatchObject({ id: "plan", label: "Fix it", detail: "1/3", progress: { done: 1, total: 3 } });
    expect(islandBubble(notes)).toMatchObject({ id: "workers", short: "2 agents" });
  });

  it("puts what is stuck before what is running", () => {
    const step = { id: "s", kind: "send", text: "then this" } as IslandInput["chain"][number];
    expect(ids({ ...idle, chain: [step], chainPaused: "The run failed", todos: plan, working: true })[0]).toBe("paused");
    expect(ids({ ...idle, tasks: [task("a", { asking: "Which one?" })], todos: plan, working: true })[0]).toBe("task-ask:a");
  });

  it("names a lone worker and counts a crowd", () => {
    expect(islandNotes({ ...idle, tasks: [task("a")] })[0]).toMatchObject({ label: "Task a", detail: "Agent running" });
    expect(islandNotes({ ...idle, tasks: [task("a"), task("b"), task("c", { state: "result_available" })] })[0]!.label).toBe("2 agents running");
  });

  it("still leads to work that is over", () => {
    const done = task("a", { state: "result_available", outcome: "done" });
    const job = { id: "j", label: "Tests", status: "failed" } as IslandInput["background"][number];
    expect(islandNotes({ ...idle, tasks: [done] })[0]).toMatchObject({ id: "ended", label: "Task a", detail: "Agent finished", mark: "done" });
    // Looked at once, it is not named again; one that ended since is, alone.
    const build = { id: "b1", label: "nix build", kind: "shell", status: "done", toolId: "t1" } as IslandInput["background"][number];
    const over = { ...idle, tasks: [done], background: [build] };
    expect(endedIds({ ...over, tasks: [done, task("b")] })).toEqual(["a", "b1"]);
    expect(islandNotes(over, new Set(["a"]))[0]).toMatchObject({ id: "ended", label: "nix build", detail: "Job finished" });
    expect(islandNotes(over, new Set(["a", "b1"])).map((note) => note.id)).toEqual(["git"]);
    expect(islandSections(over)).toContain("activity");
    expect(islandNotes({ ...idle, tasks: [done], background: [job] })[0]).toMatchObject({ label: "1 agent, 1 job finished", detail: "1 failed", mark: "failed" });
    // Stopped is not success: no green tick.
    const cut = { ...job, id: "c", label: "TickShot", status: "stopped" } as IslandInput["background"][number];
    expect(islandNotes({ ...idle, background: [cut] })[0]).toMatchObject({ label: "TickShot", detail: "Job stopped", mark: "warn" });
    expect(islandNotes({ ...idle, tasks: [done], background: [cut] })[0]).toMatchObject({ label: "1 agent, 1 job finished", detail: "1 stopped", mark: "warn" });
    expect(ids({ ...idle, tasks: [done, task("b")] })).toEqual(["workers", "git"]);
  });

  it("offers only the sections that hold something, in one order", () => {
    expect(islandSections(idle)).toEqual(["git"]);
    expect(islandSections({ ...idle, todos: plan, queue: { steering: [], followUp: ["next"] } })).toEqual(["queue", "plan", "git"]);
  });
});

describe("Live Island: standing in for the Active work panel", () => {
  const panel = (extra: Partial<NonNullable<IslandInput["panel"]>> = {}): NonNullable<IslandInput["panel"]> => ({ more: 0, sides: [], percent: 12.4, ...extra });
  const side = (status: string, title = "Try the other way") => ({ id: "s1", title, status }) as NonNullable<IslandInput["panel"]>["sides"][number];

  it("always has the Context section, last, and only there", () => {
    expect(islandSections(idle)).toEqual(["git"]);
    expect(islandSections({ ...idle, panel: panel() })).toEqual(["git", "context"]);
    expect(islandNotes({ ...idle, git: null, panel: panel() })).toMatchObject([{ id: "context", mark: "context", detail: "12% used" }]);
    expect(islandNotes({ ...idle, git: null, panel: panel({ percent: null }) })[0]).toMatchObject({ detail: "Usage not reported" });
  });

  it("opens Activity for rows only the panel had", () => {
    expect(islandSections({ ...idle, panel: panel({ more: 2 }) })).toEqual(["activity", "git", "context"]);
  });

  it("leaves a roomy context to the composer's own ring, and puts a filling one in the bubble", () => {
    expect(islandBubble(islandNotes({ ...idle, panel: panel() }))).toBeNull();
    expect(islandBubble(islandNotes({ ...idle, panel: panel({ percent: 80 }) }))).toMatchObject({ id: "context", mark: "full", short: "80%" });
    expect(islandEvent({ ...idle, panel: panel({ percent: 79 }) }, { ...idle, panel: panel({ percent: 81 }) })).toMatchObject({ label: "Context is filling up", detail: "81% used" });
    expect(islandEvent({ ...idle, panel: panel({ percent: 81 }) }, { ...idle, panel: panel({ percent: 90 }) })).toBeNull();
    expect(islandEvent(idle, { ...idle, panel: panel({ percent: 90 }) })).toBeNull();
  });

  it("names a side chat that needs you, and counts a running one as an agent", () => {
    expect(islandNotes({ ...idle, panel: panel({ more: 1, sides: [side("needs_attention")] }) })[0]).toMatchObject({ mark: "ask", label: "Try the other way needs you" });
    // One a restart stopped has nothing to answer: a real request comes first, wherever it is in the list.
    const cut = { ...side("needs_attention", "Cut off"), id: "s0", interrupted: true as const };
    expect(ids({ ...idle, notice: "Slow", panel: panel({ more: 3, sides: [cut, side("needs_attention"), { ...side("running"), id: "s2" }] }) }).slice(0, 4)).toEqual(["side-ask:s1", "notice", "side-cut:s0", "workers"]);
    expect(islandNotes({ ...idle, panel: panel({ more: 1, sides: [cut] }) })[0]).toMatchObject({ mark: "warn", label: "Cut off", detail: "Stopped when awui restarted" });
    expect(islandNotes({ ...idle, panel: panel({ more: 1, sides: [side("running")] }) })[0]).toMatchObject({ id: "workers", label: "Try the other way" });
    expect(ids({ ...idle, panel: panel({ more: 1, sides: [side("done")] }) })).toEqual(["git", "context"]);
  });
});

describe("what earns a peek", () => {
  it("is quiet for a chat that is merely read, and for words that stream", () => {
    expect(islandEvent(idle, idle)).toBeNull();
    expect(islandEvent({ ...idle, working: false }, { ...idle, working: true })).toBeNull();
  });

  it("says a step is done, but not that a plan was replaced", () => {
    const next = [plan[0]!, todo("Fix it", "completed"), todo("Test it", "in_progress")];
    expect(islandEvent({ ...idle, todos: plan }, { ...idle, todos: next })).toMatchObject({ label: "Fix it", detail: "2/3", mark: "done" });
    expect(islandEvent({ ...idle, todos: plan }, { ...idle, todos: next.map((one) => ({ ...one, text: `Other ${one.text}` })) })).toBeNull();
    expect(islandEvent(idle, { ...idle, todos: next })).toBeNull();
  });

  it("reports a worker that ended only when it was seen running, a failure first", () => {
    const ended = task("a", { state: "result_available", outcome: "done" });
    expect(islandEvent({ ...idle, tasks: [task("a")] }, { ...idle, tasks: [ended] })).toMatchObject({ label: "Finished", detail: "Task a" });
    expect(islandEvent(idle, { ...idle, tasks: [ended] })).toBeNull();
    const failed = task("b", { state: "result_available", outcome: "failed" });
    expect(islandEvent({ ...idle, tasks: [task("a"), task("b")] }, { ...idle, tasks: [ended, failed] })).toMatchObject({ label: "Failed", detail: "Task b", urgent: true });
  });

  it("says what was queued", () => {
    expect(islandEvent(idle, { ...idle, queue: { steering: [], followUp: ["and then\nthat"] } })).toMatchObject({ label: "Queued", detail: "and then" });
    expect(islandEvent({ ...idle, queue: { steering: [], followUp: ["gone"] } }, idle)).toBeNull();
  });

  it("ends a run of peeks, stays quiet a while, and lets an urgent one through", () => {
    let clock = peekAt(NO_PEEK, 1000)!;
    expect(clock.until).toBe(1000 + PEEK_MS);
    clock = peekAt(clock, 3000)!;
    clock = peekAt(clock, 5000)!;
    expect(clock.until).toBe(1000 + PEEK_RUN_MS);
    expect(peekAt(clock, 6500)).toBeNull();
    expect(peekAt(clock, 6500, true)!.until).toBe(6500 + PEEK_MS);
    expect(peekAt(clock, 6000 + PEEK_QUIET_MS)).not.toBeNull();
  });
});
