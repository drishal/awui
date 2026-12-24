// A sidebar row's one muted subline (session-state.ts): the project a row is out of, the fact its
// agent stated, how it began when no person did, or a branch that is not the folder's trunk — and the
// row stays one line when none applies.
import { describe, expect, it } from "vitest";
import { asHarnessId, type ProjectSession } from "../../src/shared/protocol.js";
import type { ProjectTag } from "../../src/web/recent-view.js";
import { originWords, rowState, rowSubline, rowTitle, runElapsed, sublineWords } from "../../src/web/session-state.js";

const s = (extra: Partial<ProjectSession> = {}): ProjectSession => ({
  id: "x",
  harnessId: asHarnessId("pi"),
  title: "a chat",
  updatedAt: "2026-11-26T10:00:00Z",
  workspaceId: "webui",
  ...extra,
});

const tag: ProjectTag = { id: "wt", name: "awui-wt", branch: "feat/sidebar" };

describe("rowSubline", () => {
  it("says which project a row is out of, when the list is across projects", () => {
    expect(rowSubline(s(), { tag })).toEqual({ kind: "tag", tag, fact: null });
  });

  it("puts the agent's own line first, in the branch's place", () => {
    // What the agent reported is the fact that changed, so it leads: badge, fact, then the project.
    expect(rowSubline(s({ agentStatus: { state: "review", comment: "ready to merge", at: 7 } }), { tag })).toEqual({ kind: "tag", tag: { ...tag, branch: null }, fact: { kind: "words", text: "ready to merge" } });
    // With no sentence of its own, the state's word.
    expect(rowSubline(s({ agentStatus: { state: "blocked", comment: "", at: 7 } }), { tag })).toEqual({ kind: "tag", tag: { ...tag, branch: null }, fact: { kind: "state", word: "blocked", note: null } });
    // A branch is one more annotation than a 16px subline holds, so the fact takes its place.
    expect(rowSubline(s({ agentStatus: { state: "done", comment: "shipped", at: 7 } }), { tag, groupBranch: "test" })).toEqual({ kind: "tag", tag: { ...tag, branch: null }, fact: { kind: "words", text: "shipped" } });
  });

  it("says a blocked agent's state before the note under it", () => {
    // The state is the fact and the comment is a note under it: a row that only said "waiting on CI" read
    // as a finished one, so `blocked` stays its own word (the row colours it and never cuts it).
    expect(rowSubline(s({ agentStatus: { state: "blocked", comment: "waiting on CI", at: 7 } }), { tag })).toEqual({ kind: "tag", tag: { ...tag, branch: null }, fact: { kind: "state", word: "blocked", note: "waiting on CI" } });
    // Every other state's comment already says what it is: it is the line, with no word beside it.
    expect(rowSubline(s({ agentStatus: { state: "working", comment: "running the tests", at: 7 } }), { tag })).toEqual({ kind: "tag", tag: { ...tag, branch: null }, fact: { kind: "words", text: "running the tests" } });
  });

  it("says what the agent reported, inside its project", () => {
    const line = (extra: Partial<ProjectSession>) => rowSubline(s(extra), {});
    expect(line({ agentStatus: { state: "review", comment: "ready to merge", at: 7 } })).toEqual({ kind: "agent", text: "ready to merge", state: "review", line: "ready for review · ready to merge", at: 7 });
    // With no sentence of its own the row says the state's word.
    expect(line({ agentStatus: { state: "blocked", comment: "", at: 7 } })).toEqual({ kind: "agent", text: "blocked", state: "blocked", line: "blocked", at: 7 });
  });

  it("says a branch only when it is not the trunk's", () => {
    expect(rowSubline(s(), { branch: "feat/sidebar" })).toEqual({ kind: "branch", text: "feat/sidebar" });
    expect(rowSubline(s(), { branch: "main" })).toBeNull();
    expect(rowSubline(s(), { branch: null })).toBeNull();
    // A detached HEAD has no branch to say.
    expect(rowSubline(s(), {})).toBeNull();
  });

  it("lets the group head say the common branch, while a different worktree says its own", () => {
    // The head is always asked to show a branch it has, even without sharesRepo.
    expect(rowSubline(s(), { branch: "test", groupBranch: "test" })).toBeNull();
    expect(rowSubline(s(), { branch: "feat/worktree", groupBranch: "test" })).toEqual({ kind: "branch", text: "feat/worktree" });
    expect(rowSubline(s(), { tag, groupBranch: tag.branch })).toEqual({ kind: "tag", tag: { ...tag, branch: null }, fact: null });
    expect(rowSubline(s(), { tag, groupBranch: "test" })).toEqual({ kind: "tag", tag, fact: null });
  });

  it("says how a routine woke its session, inside its own project", () => {
    // Nothing here repeats the project (its group's head names it) or the harness (the leading dot
    // says that): how the session began is the one line such a row has to add.
    expect(rowSubline(s({ origin: "routine" }), {})).toEqual({ kind: "origin", text: "Scheduled routine" });
    expect(originWords(s({ origin: "routine" }))).toBe("Scheduled routine");
  });

  it("says whose task a delegated session is, and does not claim a parent it lost", () => {
    const child = (parentTitle: string | null) => s({ origin: "agent", lineage: { kind: "delegate", taskId: "t1", parentChatId: "c0", parentTitle, depth: 1 } });
    expect(rowSubline(child("Fix CI"), {})).toEqual({ kind: "origin", text: "From Fix CI" });
    // A reaped parent chat is gone from the listing, so the row says all it still knows.
    expect(rowSubline(child(null), {})).toEqual({ kind: "origin", text: "From another agent" });
  });

  it("keeps the agent's own status ahead of how the session began", () => {
    // The status is what changed and what the person acts on; a lineage or a routine is context.
    const r = rowSubline(s({ origin: "routine", agentStatus: { state: "review", comment: "ready to merge", at: 7 } }), {});
    expect(r).toEqual({ kind: "agent", text: "ready to merge", state: "review", line: "ready for review · ready to merge", at: 7 });
    // Only with the status gone does the origin take the line, which is what makes the order visible.
    expect(rowSubline(s({ origin: "routine" }), {})).toEqual({ kind: "origin", text: "Scheduled routine" });
  });

  it("puts how a session began in the branch's place, on a tagged row, before the project", () => {
    expect(rowSubline(s({ origin: "routine" }), { tag })).toEqual({ kind: "tag", tag: { ...tag, branch: null }, fact: { kind: "words", text: "Scheduled routine" } });
    expect(originWords(s({ origin: "agent" }))).toBe("From another agent");
  });

  it("leaves the row one line when nothing on it has anything to say", () => {
    // The guard: no status, nobody who started it, and the trunk's branch — where the branch alone is
    // today's answer, and a second line invented for it would make every row two lines.
    expect(originWords(s())).toBeNull();
    expect(rowSubline(s(), { branch: "main" })).toBeNull();
  });
});

describe("rowState", () => {
  const state = (extra: Partial<ProjectSession> = {}, opts: Partial<{ working: boolean; showHarness: boolean; section: "needs" | "working" | null; now: number; lead: "bot" }> = {}) =>
    rowState(s(extra), { working: false, showHarness: false, now: 1_000, ...opts });
  it("marks the leading column only where the list shows harness identity", () => {
    // A list that mixes harnesses: a run's ring, the amber question (waiting on a person is not work in
    // progress, so the row shows one or the other), else the harness's dot, muted by the adapter's colour.
    expect(state({ status: "running" }, { working: true, showHarness: true }).mark).toBe("working");
    expect(state({ asking: true, status: "running" }, { working: true, showHarness: true }).mark).toBe("needs");
    expect(state({}, { showHarness: true }).mark).toBe("harness");
    expect(state({}, { showHarness: true }).metaMark).toBeNull();
    // A list of one harness has no identity to show, so it draws no column at all: the run states itself in
    // the meta slot instead, beside the word that names it.
    expect(state().mark).toBeNull();
    expect(state().metaMark).toBeNull();
    expect(state({ status: "running" }, { working: true }).metaMark).toBe("working");
    expect(state({ asking: true }).metaMark).toBe("needs");
  });

  it("gives the leading column to a bot's mark, and states the run in the age's slot", () => {
    // A bot-tagged thread keeps the column for its bot, so the row itself draws nothing there (the mark is
    // the row's own button) and a run or a question rides the meta slot beside its word, as a columnless
    // list's does. Nothing of either cue is lost.
    expect(state({ bot: "b1" }, { showHarness: true, lead: "bot" }).mark).toBeNull();
    expect(state({ bot: "b1" }, { showHarness: true, lead: "bot" }).metaMark).toBeNull();
    expect(state({ bot: "b1", status: "running" }, { showHarness: true, lead: "bot", working: true }).metaMark).toBe("working");
    expect(state({ bot: "b1", asking: true }, { showHarness: true, lead: "bot" }).metaMark).toBe("needs");
    // An untagged row in the same list keeps the harness column it had.
    expect(state({}, { showHarness: true }).mark).toBe("harness");
  });

  it("says one word in the age's place: Needs you, Working, Review or Done", () => {
    expect(state({ asking: true }).word).toEqual({ text: "Needs you", tone: "warn" });
    expect(state({ status: "running" }, { working: true }).word).toEqual({ text: "Working", tone: "accent" });
    expect(state({ agentStatus: { state: "done", comment: "", at: 1 } }).word).toEqual({ text: "Done", tone: "ok" });
    expect(state({ agentStatus: { state: "review", comment: "ready", at: 1 } }).word).toEqual({ text: "Review", tone: "accent" });
    // A blocked agent is nobody's answer to give: its words are the subline, and the age stays.
    expect(state({ agentStatus: { state: "blocked", comment: "waiting on CI", at: 1 } }).word).toBeNull();
    expect(state().word).toBeNull();
    // A snoozed row keeps its wake time in that slot, which is the state it is in.
    expect(state({ asking: true, snoozedUntil: 5_000 }).word).toBeNull();
    // A snooze that has already ended is an ordinary row again.
    expect(state({ snoozedUntil: 500 }).word).toBeNull();
  });

  it("says the state once inside its own section, and keeps the age instead", () => {
    expect(rowState(s({ asking: true }), { working: false, showHarness: false, section: "needs", now: 1_000 }).word).toBeNull();
    expect(rowState(s({ status: "running" }), { working: true, showHarness: false, section: "working", now: 1_000 }).word).toBeNull();
    // The section wins over an old agent status: its row never substitutes a second word either.
    expect(rowState(s({ asking: true, agentStatus: { state: "done", comment: "", at: 1 } }), { working: false, showHarness: false, section: "needs", now: 1_000 }).word).toBeNull();
    // Search results and Projects-view folders still say Needs you / Working.
    expect(rowState(s({ asking: true }), { working: false, showHarness: false, section: "working", now: 1_000 }).word).toEqual({ text: "Needs you", tone: "warn" });
    expect(rowState(s({ status: "running" }), { working: true, showHarness: false, section: "needs", now: 1_000 }).word).toEqual({ text: "Working", tone: "accent" });
  });

  it("collapses parked, herdr and handover into one glyph, handover first", () => {
    expect(state({ handover: true, handoverCommand: "pi --resume x", herdr: { paneId: "w1:p1", status: "idle" }, parked: true }).glyph).toEqual({
      kind: "handover",
      className: "session-handover",
      label: "Handed to a terminal: pi --resume x",
    });
    expect(state({ herdr: { paneId: "w1:p2", status: "working" }, parked: true }).glyph).toEqual({
      kind: "herdr",
      className: "session-herdr is-working",
      label: "Open in herdr, pane w1:p2 (working)",
    });
    expect(state({ parked: true }).glyph?.kind).toBe("parked");
    // A live chat here is this server's own writer: it is not parked.
    expect(state({ parked: true, liveChatId: "c1" }).glyph).toBeNull();
    expect(state().glyph).toBeNull();
  });

  it("marks unread, which the title draws as weight", () => {
    expect(state({ unread: true }).unread).toBe(true);
    expect(state().unread).toBe(false);
  });
});

describe("runElapsed", () => {
  // The row's own clock: its last activity is the message that started the run, so 10:00:00 against a
  // reading of 10:01:04 is a run going for 1 minute and 4 seconds.
  const at = (now: string) => Date.parse(now);
  it("counts how long the run has been going, in the age slot's words", () => {
    expect(runElapsed(s(), at("2026-11-26T10:00:12Z"))).toBe("12s");
    expect(runElapsed(s(), at("2026-11-26T10:01:04Z"))).toBe("1m 4s");
    expect(runElapsed(s(), at("2026-11-26T10:05:00Z"))).toBe("5m");
    expect(runElapsed(s(), at("2026-11-26T11:30:00Z"))).toBe("1h 30m");
    // A run the reader catches just as it starts is under a second, not "0s" (which reads as the letter O).
    expect(runElapsed(s(), at("2026-11-26T10:00:00Z"))).toBe("<1s");
  });

  it("keeps the age when no start is known, rather than inventing one", () => {
    // A listing with no activity says nothing about when the run began.
    expect(runElapsed(s({ updatedAt: null }), at("2026-11-26T10:00:00Z"))).toBeNull();
    expect(runElapsed(s({ updatedAt: "not a time" }), at("2026-11-26T10:00:00Z"))).toBeNull();
    // A clock that reads ahead of ours is not a start either: the elapsed number would be negative.
    expect(runElapsed(s(), at("2026-11-26T09:59:00Z"))).toBeNull();
  });
});

describe("rowTitle", () => {
  // The native tooltip is where the whole of a row's words stays: the drawn line ellipsises a title, and a
  // compact row does not draw a project's name beside the agent's own status at all.
  it("says the title, the line under it and the project it is out of", () => {
    expect(rowTitle(s(), { tag })).toBe("a chat · awui-wt · feat/sidebar");
    expect(rowTitle(s({ agentStatus: { state: "done", comment: "ready to merge", at: 7 } }), { tag })).toBe("a chat · ready to merge · awui-wt · feat/sidebar");
    // A blocked row's word and its note are the fact, and the branch the drawn line gave up is still said.
    expect(rowTitle(s({ agentStatus: { state: "blocked", comment: "waiting on CI", at: 7 } }), { tag })).toBe("a chat · blocked · waiting on CI · awui-wt · feat/sidebar");
    expect(rowTitle(s({ agentStatus: { state: "blocked", comment: "", at: 7 } }), { tag })).toBe("a chat · blocked · awui-wt · feat/sidebar");
  });

  it("says how the session began, inside its own project", () => {
    expect(rowTitle(s({ lineage: { kind: "delegate", taskId: "t1", parentChatId: "c1", parentTitle: "Fix the CI pipeline", depth: 1 } }), {})).toBe("a chat · From Fix the CI pipeline");
    expect(rowTitle(s({ origin: "routine" }), {})).toBe("a chat · Scheduled routine");
    expect(rowTitle(s({ agentStatus: { state: "review", comment: "ready to merge", at: 7 } }), {})).toBe("a chat · ready to merge");
  });

  it("says a branch only when it is not the trunk's, nor the one a head states", () => {
    expect(rowTitle(s(), { branch: "feat/sidebar" })).toBe("a chat · feat/sidebar");
    expect(rowTitle(s(), { branch: "main" })).toBe("a chat");
    expect(rowTitle(s(), { branch: "test", groupBranch: "test" })).toBe("a chat");
  });

  it("draws a title as one plain line, without its Markdown", () => {
    expect(rowTitle(s({ title: "**Fix** the `bug`\nin\tone line" }), {})).toBe("Fix the bug in one line");
  });

  it("bounds each part, so a long title never takes the fact's or the project's words", () => {
    // The shipped status is 83 characters, and must survive whole: the cap sits above it.
    const status = "DeepSeek research, live Pi audit, and two-model council review all finished cleanly";
    const long = "x".repeat(300);
    const title = rowTitle(s({ title: long, agentStatus: { state: "done", comment: status, at: 7 } }), { tag });
    const [titlePart, fact, project, branch] = title.split(" · ");
    expect(titlePart).toBe(`${"x".repeat(99)}…`);
    expect(fact).toBe(status);
    expect(project).toBe("awui-wt");
    expect(branch).toBe("feat/sidebar");
    // A sentence past the cap is cut with an ellipsis, not dropped.
    const capped = rowTitle(s({ title: "a chat", agentStatus: { state: "working", comment: long, at: 7 } }), {});
    expect(capped).toBe(`a chat · ${"x".repeat(99)}…`);
  });
});

describe("a quiet row (the compact style's one line)", () => {
  const quiet = (session: ProjectSession, working = false) => rowState(session, { working, showHarness: false, now: 0, quiet: true });
  const status = (state: "review" | "done" | "blocked" | "working") => s({ agentStatus: { state, comment: "", at: 7 } });
  it("keeps words for what waits on a person", () => {
    expect(quiet(s({ asking: true })).word?.text).toBe("Needs you");
    expect(quiet(status("review")).word?.text).toBe("Review");
    expect(quiet(status("blocked")).word).toEqual({ text: "Blocked", tone: "warn" });
    expect(rowState(status("blocked"), { working: false, showHarness: false, now: 0 }).word).toBeNull();
  });

  it("says a run with its ring and a finished chat with its dot", () => {
    expect(quiet(s(), true)).toMatchObject({ metaMark: "working", word: null, done: false });
    expect(quiet(status("done"))).toMatchObject({ metaMark: null, word: null, done: true });
    // A new run is not finished, whatever the agent said about the last one.
    expect(quiet(status("done"), true)).toMatchObject({ metaMark: "working", done: false });
    expect(rowState(status("done"), { working: false, showHarness: false, now: 0 })).toMatchObject({ word: { text: "Done" }, done: false });
  });

  it("keeps the undrawn line's words", () => {
    expect(sublineWords(rowSubline(s({ agentStatus: { state: "blocked", comment: "waiting on CI", at: 7 } }), { tag })!)).toBe("blocked · waiting on CI · awui-wt");
    expect(sublineWords(rowSubline(s(), { tag })!)).toBe("awui-wt · feat/sidebar");
    expect(sublineWords(rowSubline(s(), { branch: "feat/x" })!)).toBe("feat/x");
  });
});
