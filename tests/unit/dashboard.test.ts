// The agent dashboard's board: columns for sessions and rooms, nesting of delegated children,
// the project, bot and pull-request filters, and the one-line preview a card shows.
import { describe, expect, it } from "vitest";
import { asHarnessId, type BotProfile, type ProjectSession, type RoomSummary, type SessionsOverview } from "../../src/shared/protocol.js";
import { boardBots, boardCards, boardCounts, boardProjects, boardRooms, cardStatusLine, cardTitle, childHost, columnOf, prBadge, prStateOf, roomColumnOf } from "../../src/web/dashboard.js";
import { previewLine } from "../../src/web/session-preview.js";

const now = Date.parse("2026-10-27T12:00:00.000Z");
const at = (hoursAgo: number) => new Date(now - hoursAgo * 3_600_000).toISOString();
const s = (id: string, extra: Partial<ProjectSession> = {}): ProjectSession => ({
  id,
  harnessId: asHarnessId("pi"),
  title: id,
  updatedAt: at(1),
  workspaceId: "w",
  ...extra,
});

const usage = { turns: 0, steps: 0, input: 0, cachedInput: 0, cacheWrite: 0, output: 0, cost: null, unpriced: 0 };
const room = (id: string, extra: Partial<RoomSummary> = {}): RoomSummary => ({
  id,
  name: id,
  topic: null,
  archived: false,
  workspaceId: "w",
  leadName: "lead",
  memberCount: 2,
  botIds: [],
  status: "idle",
  pendingCount: 0,
  lastActivityAt: now - 3_600_000,
  usage,
  ...extra,
});
const bot = (id: string, name: string, harnessId = "fake"): BotProfile => ({
  id,
  name,
  harnessId,
  model: null,
  thinkingLevel: null,
  instructions: "",
  role: "",
  accent: null,
  permissionMode: null,
  dispatcher: false,
  preferredBotIds: [],
  maxCost: null,
  maxInvocations: null,
  revision: 1,
  createdAt: 0,
  updatedAt: 0,
});
/** Sessions tagged with one of two bots, on two harnesses, beside an untagged one. */
const tagged: SessionsOverview = {
  workspaces: [
    { id: "w", path: "/w", name: "alpha" },
    { id: "v", path: "/v", name: "beta" },
  ],
  errors: [],
  sessions: [
    s("one-first", { bot: "b1", harnessId: asHarnessId("fake"), updatedAt: at(2) }),
    s("one-second", { bot: "b1", harnessId: asHarnessId("fake-b"), updatedAt: at(1) }),
    s("two", { bot: "b2", harnessId: asHarnessId("fake-b"), updatedAt: at(3) }),
    s("plain", { updatedAt: at(4) }),
    s("gone-tagged", { bot: "b1", archived: true }),
  ],
};
const overview: SessionsOverview = {
  workspaces: [
    { id: "w", path: "/w", name: "alpha" },
    { id: "v", path: "/v", name: "beta" },
  ],
  sessions: [
    s("ask", { asking: true, liveChatId: "c-ask", updatedAt: at(2) }),
    s("busy", { status: "running", liveChatId: "c-busy", updatedAt: at(1) }),
    s("quiet", { status: "idle", liveChatId: "c-quiet", updatedAt: at(3) }),
    s("gone", { archived: true }),
    s("other", { workspaceId: "v", liveChatId: "c-other", updatedAt: at(4) }),
    // A child of "busy": nests under its card. A child whose parent is not listed is its own card.
    s("kid", { liveChatId: "c-kid", status: "running", updatedAt: at(0.5), lineage: { kind: "delegate", taskId: "t1", parentChatId: "c-busy", parentTitle: null, depth: 1 } }),
    s("orphan", { liveChatId: "c-orphan", lineage: { kind: "delegate", taskId: "t2", parentChatId: "c-elsewhere", parentTitle: null, depth: 1 } }),
  ],
  errors: [],
};

describe("the board's columns", () => {
  it("puts what asks for you first, then what runs, then the rest — archived aside", () => {
    const cards = boardCards(overview);
    expect(cards.needs.map((c) => c.session.id)).toEqual(["ask"]);
    expect(cards.working.map((c) => c.session.id)).toEqual(["busy"]);
    // A child whose parent is not on the board is its own card, in its own column.
    expect(cards.done.map((c) => c.session.id)).toEqual(["orphan", "quiet", "other"]);
    expect(boardCounts(cards)).toEqual({ needs: 1, working: 1, done: 3 });
    // The caller's own notion of working (the open chat's live status) is used when given.
    expect(columnOf(s("x", { status: "idle" }), () => true)).toBe("working");
    // A session that is both asking and running needs you.
    expect(columnOf(s("x", { asking: true, status: "running" }))).toBe("needs");
  });

  it("nests a delegated child under its parent's card, sorted newest first", () => {
    const cards = boardCards(overview);
    const parent = cards.working.find((c) => c.session.id === "busy");
    expect(parent?.children.map((c) => c.id)).toEqual(["kid"]);
    // Not listed twice: the child is not a card of its own.
    expect([...cards.needs, ...cards.working, ...cards.done].map((c) => c.session.id)).not.toContain("kid");
    // Its parent is not on the board, so it stands alone (and says so).
    expect(cards.done.find((c) => c.session.id === "orphan")?.children).toEqual([]);
    expect(overview.sessions.find((x) => x.id === "orphan")?.origin).toBeUndefined();
  });

  it("badges a delegated child that runs on a mesh peer with @host", () => {
    const remote = s("remote", { lineage: { kind: "delegate", taskId: "t3", parentChatId: "c-busy", parentTitle: null, depth: 1, host: "lab-vm-3" } });
    expect(childHost(remote)).toBe("@lab-vm-3");
    // A local child carries no host, and one that predates the field reads as local.
    expect(childHost(s("local", { lineage: { kind: "delegate", taskId: "t4", parentChatId: "c-busy", parentTitle: null, depth: 1 } }))).toBeNull();
    expect(childHost(s("nohost"))).toBeNull();
  });

  it("narrows to one project", () => {
    const cards = boardCards(overview, { project: "v" });
    expect([...cards.needs, ...cards.working, ...cards.done].map((c) => c.session.id)).toEqual(["other"]);
  });
});

describe("pull requests as a filter", () => {
  it("reads a pull request's state, and treats nothing found as none", () => {
    expect(prStateOf({ url: "https://x/1", title: "", state: "OPEN", isDraft: false })).toBe("open");
    expect(prStateOf({ url: "https://x/1", title: "", state: "OPEN", isDraft: true })).toBe("draft");
    expect(prStateOf({ url: "https://x/1", title: "", state: "MERGED", isDraft: false })).toBe("merged");
    expect(prStateOf({ url: "https://x/1", title: "", state: "CLOSED", isDraft: false })).toBe("closed");
    expect(prStateOf(null)).toBe("none");
  });

  it("hides a project with no pull request, and never hides one it has not read yet", () => {
    const open = boardCards(overview, { pr: "open", prStates: { w: "open", v: "none" } });
    expect([...open.needs, ...open.working, ...open.done].map((c) => c.session.id)).toEqual(["ask", "busy", "orphan", "quiet"]);
    const none = boardCards(overview, { pr: "none", prStates: { w: "open", v: "none" } });
    expect([...none.needs, ...none.working, ...none.done].map((c) => c.session.id)).toEqual(["other"]);
    // A project whose pull request has not been read yet stays on the board.
    expect(boardCards(overview, { pr: "open", prStates: {} }).done.map((c) => c.session.id)).toEqual(["orphan", "quiet", "other"]);
  });

  it("badges a card with its project's pull request", () => {
    const prs = { w: { url: "https://x/1", title: "", state: "OPEN", isDraft: true } };
    expect(prBadge(s("a"), prs)).toEqual({ words: "PR draft", url: "https://x/1" });
    expect(prBadge(s("a"), { w: null })).toBeNull();
    expect(prBadge(s("a"), undefined)).toBeNull();
  });
});

describe("the board's headings and cards", () => {
  it("lists the projects with sessions, biggest first", () => {
    // The archived one counts for no project.
    expect(boardProjects(overview).map((w) => [w.name, w.count])).toEqual([["alpha", 5], ["beta", 1]]);
  });

  it("shows the line an agent set, and clamps a preview to one short line", () => {
    expect(cardStatusLine(s("a", { agentStatus: { state: "blocked", comment: "waiting on CI", at: 1 } }))).toBe("waiting on CI");
    expect(cardStatusLine(s("a", { agentStatus: { state: "done", comment: "", at: 1 } }))).toBe("done");
    expect(cardStatusLine(s("a"))).toBeNull();
    expect(previewLine(null)).toBeNull();
    expect(previewLine({ prompt: "a\n  prompt ", answer: null, turns: 1, model: null, files: [] })).toBe("a · prompt");
    const long = previewLine({ prompt: null, answer: "x".repeat(400), turns: 1, model: null, files: [] });
    expect(long).toHaveLength(220);
    expect(long?.endsWith("…")).toBe(true);
  });

  it("shows what a person wrote on a bot's card, not the envelope the harness titled it by", () => {
    const envelope = '<<<AWUI_BOARD_CONTROL\n{"version":1,"bot":{"id":"b1"}}\nAWUI_BOARD_CONTROL\nask about the failing test';
    expect(cardTitle(s("a", { bot: "b1", title: envelope }))).toBe("ask about the failing test");
    // A title cut off inside the envelope leaves nothing: the card names the chat instead.
    expect(cardTitle(s("a", { bot: "b1", title: '<<<AWUI_BOARD_CONTROL\n{"version":1,"bot":{"id"' }))).toBe("Bot chat");
    expect(cardTitle(s("a", { title: "a plain chat" }))).toBe("a plain chat");
  });
});

describe("rooms on the board", () => {
  it("puts a waiting room in Needs you, a running or queued one in Working, and an idle one in Done", () => {
    expect(roomColumnOf(room("a", { status: "waiting" }))).toBe("needs");
    expect(roomColumnOf(room("a", { status: "running" }))).toBe("working");
    expect(roomColumnOf(room("a", { status: "queued" }))).toBe("working");
    expect(roomColumnOf(room("a", { status: "idle" }))).toBe("done");
    const cards = boardRooms([
      room("waiting", { status: "waiting", pendingCount: 1, lastActivityAt: now - 2_000 }),
      room("going", { status: "running", lastActivityAt: now - 1_000 }),
      room("queued", { status: "queued", lastActivityAt: now - 5_000 }),
      room("idle"),
      room("archived", { archived: true }),
    ]);
    expect(cards.needs.map((r) => r.id)).toEqual(["waiting"]);
    expect(cards.working.map((r) => r.id)).toEqual(["going", "queued"]);
    expect(cards.done.map((r) => r.id)).toEqual(["idle"]);
    expect(boardCounts(cards)).toEqual({ needs: 1, working: 2, done: 1 });
  });

  it("keeps rooms in view when a project or bot filter matches, and hides them only when it does not", () => {
    const rooms = [
      room("mine", { status: "waiting", workspaceId: "w", botIds: ["b1"] }),
      room("other-project", { status: "waiting", workspaceId: "v", botIds: ["b1"] }),
      room("other-bot", { status: "waiting", workspaceId: "w", botIds: ["b2"] }),
    ];
    expect(boardRooms(rooms).needs.map((r) => r.id)).toEqual(["mine", "other-bot", "other-project"]);
    expect(boardRooms(rooms, { project: "w" }).needs.map((r) => r.id)).toEqual(["mine", "other-bot"]);
    expect(boardRooms(rooms, { bot: "b1" }).needs.map((r) => r.id)).toEqual(["mine", "other-project"]);
  });
});

describe("the bot filter", () => {
  it("shows one bot's threads across harnesses, and no untagged or other bot's thread", () => {
    const cards = boardCards(tagged, { bot: "b1" });
    const shown = [...cards.needs, ...cards.working, ...cards.done].map((c) => c.session.id);
    // Newest first, from two harnesses, and the archived tag stays off.
    expect(shown).toEqual(["one-second", "one-first"]);
    expect(cards.done.map((c) => c.session.harnessId)).toEqual(["fake-b", "fake"]);
    expect(shown).not.toContain("plain");
    expect(shown).not.toContain("two");
    // No bot chosen is every bot, and the untagged session is on the board.
    const every = boardCards(tagged);
    expect([...every.needs, ...every.working, ...every.done].map((c) => c.session.id)).toContain("plain");
    const other = boardCards(tagged, { bot: "b2" });
    expect([...other.needs, ...other.working, ...other.done].map((c) => c.session.id)).toEqual(["two"]);
  });

  it("offers every profile with how many threads it started, most first, and nothing until they arrive", () => {
    expect(boardBots(tagged, null)).toEqual([]);
    expect(boardBots(tagged, [bot("b1", "Fake bot"), bot("b2", "Other bot"), bot("b3", "Idle bot")])).toEqual([
      { id: "b1", name: "Fake bot", count: 2 },
      { id: "b2", name: "Other bot", count: 1 },
      { id: "b3", name: "Idle bot", count: 0 },
    ]);
  });
});
