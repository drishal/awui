// Team's model: the order bots are listed in, each bot's threads from every harness, the deleted bot's group,
// and the words a card needs (what the harness allows, what it spent). Fixtures only, no DOM.
import { describe, expect, it } from "vitest";
import type { BotProfile, HarnessCapabilities, HarnessStatus, ProjectSession, RoomSummary } from "../../src/shared/protocol.js";
import { asHarnessId } from "../../src/shared/protocol.js";
import { buildTeam, capabilityWords, DELETED_BOT_NAME, memoryChipWords, newestFirst, orderBots, shortModel, spendWords, threadSpend, threadTitle, type TeamThread } from "../../src/web/team.js";

const capabilities = (over: Partial<HarnessCapabilities>): HarnessCapabilities => ({
  supportsSteer: false,
  supportsFollowUp: false,
  supportsThinkingLevel: false,
  supportsCompact: false,
  supportsExtensions: false,
  supportsInteractiveRequests: false,
  supportsRename: false,
  supportsModelSelection: false,
  supportsFork: false,
  supportsHandoff: false,
  supportsRewind: false,
  supportsHtmlRender: false,
  supportsQueueEdit: false,
  supportsPermissionMode: false,
  supportsResumeCommand: false,
  jobsSurviveRestart: false,
  supportsAccountSelection: false,
  supportsProjectFolders: false,
  webOnly: false,
  readOnlyHarness: false,
  ...over,
});

const harness = (id: string, caps: Partial<HarnessCapabilities>, displayName = id): HarnessStatus => ({
  id: asHarnessId(id),
  displayName,
  available: true,
  warnings: [],
  capabilities: capabilities(caps),
  overrides: {},
  accent: "link",
});

const HARAWUI = harness("awui", { readOnlyHarness: true, webOnly: true }, "Awui");
const HARFAKE = harness("fake", { supportsPermissionMode: true }, "Fake");
const HARFAKEB = harness("fake-b", { supportsPermissionMode: false }, "Fake B");

const bot = (over: Partial<BotProfile> & Pick<BotProfile, "id" | "name" | "harnessId">): BotProfile => ({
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
  createdAt: 1,
  updatedAt: 1,
  ...over,
});

const session = (id: string, harnessId: string, updatedAt: string, botId?: string): ProjectSession => ({
  id,
  harnessId: asHarnessId(harnessId),
  title: id,
  updatedAt,
  workspaceId: "ws",
  ...(botId ? { bot: botId } : {}),
});

const LEAD = bot({ id: "b-lead", name: "Atlas", harnessId: "fake", role: "lead", model: "anthropic/claude", thinkingLevel: "high", permissionMode: "default" });
const SCOUT = bot({ id: "b-scout", name: "Scout", harnessId: "awui", role: "researcher" });
const CRITIC = bot({ id: "b-critic", name: "Critic", harnessId: "fake-b", role: "critic" });

const rooms: RoomSummary[] = [
  { id: "r1", name: "Ship it", topic: null, archived: false, workspaceId: "ws", leadName: "Atlas", memberCount: 2, botIds: [], status: "idle", pendingCount: 0, lastActivityAt: 1, usage: { turns: 0, steps: 0, input: 0, cachedInput: 0, cacheWrite: 0, output: 0, cost: null, unpriced: 0 } },
];

describe("orderBots", () => {
  it("puts leads first and keeps the person's own order within each rank", () => {
    expect(orderBots([SCOUT, CRITIC, LEAD]).map((b) => b.name)).toEqual(["Atlas", "Scout", "Critic"]);
    expect(orderBots([SCOUT, CRITIC]).map((b) => b.name)).toEqual(["Scout", "Critic"]);
  });

  it("keeps several leads in their own order", () => {
    const second = bot({ id: "b-lead-2", name: "Boreas", harnessId: "fake", role: "Lead" });
    expect(orderBots([SCOUT, LEAD, second]).map((b) => b.name)).toEqual(["Atlas", "Boreas", "Scout"]);
  });
});

describe("buildTeam", () => {
  it("lists each bot's threads from every harness, newest first", () => {
    const team = buildTeam({
      bots: [LEAD, SCOUT, CRITIC],
      harnesses: [HARAWUI, HARFAKE, HARFAKEB],
      rooms,
      sessions: [
        session("f-old", "fake", "2026-10-01T10:00:00Z", LEAD.id),
        session("f-new", "fake", "2026-10-03T10:00:00Z", LEAD.id),
        session("a-one", "awui", "2026-10-02T10:00:00Z", SCOUT.id),
        session("plain", "fake", "2026-10-04T10:00:00Z"),
      ],
    });
    expect(team.bots.map((b) => b.name)).toEqual(["Atlas", "Scout", "Critic"]);
    expect(team.bots[0]?.threads.map((t) => t.session.id)).toEqual(["f-new", "f-old"]);
    expect(team.bots[0]?.threads.map((t) => t.harnessName)).toEqual(["Fake", "Fake"]);
    expect(team.bots[1]?.threads.map((t) => t.session.id)).toEqual(["a-one"]);
    expect(team.bots[2]?.threads).toEqual([]);
    expect(team.rooms).toEqual(rooms);
  });

  it("lists a thread whose bot profile is gone under Deleted bot", () => {
    const team = buildTeam({
      bots: [LEAD],
      harnesses: [HARAWUI, HARFAKE, HARFAKEB],
      rooms: [],
      sessions: [session("gone", "fake-b", "2026-10-02T10:00:00Z", "b-deleted"), session("kept", "fake", "2026-10-01T10:00:00Z", LEAD.id)],
    });
    expect(team.bots.map((b) => b.name)).toEqual(["Atlas", DELETED_BOT_NAME]);
    expect(team.bots[1]?.threads.map((t) => t.session.id)).toEqual(["gone"]);
    expect(team.bots[1]?.threads[0]?.harnessName).toBe("Fake B");
    expect(team.bots[1]?.deleted).toBe(true);
  });

  it("draws no bot group before the profiles arrive", () => {
    const team = buildTeam({ bots: null, harnesses: [HARFAKE], rooms, sessions: [session("x", "fake", "2026-10-01T10:00:00Z", LEAD.id)] });
    expect(team.bots).toEqual([]);
    expect(team.rooms).toEqual(rooms);
  });

  it("carries the bot's model onto its threads and its harness onto the card", () => {
    const team = buildTeam({ bots: [LEAD], harnesses: [HARFAKE], rooms: [], sessions: [session("f1", "fake", "2026-10-01T10:00:00Z", LEAD.id)] });
    expect(team.bots[0]?.model).toBe("anthropic/claude");
    expect(team.bots[0]?.threads[0]?.model).toBe("anthropic/claude");
    expect(team.bots[0]?.harness?.displayName).toBe("Fake");
  });

  it("shows a real spend line for priced usage, and cost unavailable when nothing was priced", () => {
    const priced = { turns: 2, steps: 3, input: 1000, cachedInput: 0, cacheWrite: 0, output: 2400, cost: 0.04, llmMs: null, ttftMs: null, tokensPerSecond: null };
    const team = buildTeam({
      bots: [LEAD, SCOUT],
      harnesses: [HARFAKE, HARAWUI],
      rooms: [],
      sessions: [
        { ...session("f1", "fake", "2026-10-01T10:00:00Z", LEAD.id), usage: priced },
        session("a1", "awui", "2026-10-02T10:00:00Z", SCOUT.id),
      ],
    });
    expect(team.bots[0]?.spend).toBe("3.4k tokens · $0.04");
    expect(team.bots[1]?.spend).toBe("cost unavailable");
  });
});

describe("newestFirst", () => {
  const thread = (id: string, updatedAt: string | null): TeamThread => ({ session: { ...session(id, "fake", updatedAt ?? ""), ...(updatedAt === null ? { updatedAt: null } : {}) }, harnessName: "Fake", model: null });
  it("sorts by last activity, and an unknown one last", () => {
    expect([thread("a", "2026-10-01T10:00:00Z"), thread("b", "2026-10-03T10:00:00Z"), thread("c", null)].sort(newestFirst).map((t) => t.session.id)).toEqual(["b", "a", "c"]);
  });
});

describe("capabilityWords", () => {
  it("says a read-only harness only reads", () => {
    expect(capabilityWords(HARAWUI, null)).toBe("Read-only");
    // The mode is not the limit: the harness itself is.
    expect(capabilityWords(HARAWUI, "default")).toBe("Read-only");
  });

  it("says a writable harness with modes can edit, with the mode's name", () => {
    expect(capabilityWords(HARFAKE, null)).toBe("Can edit");
    expect(capabilityWords(HARFAKE, "default")).toBe("Can edit · default");
    expect(capabilityWords(HARFAKE, "bypass")).toBe("Can edit · bypass");
  });

  it("keeps a read-only mode a setting on a writable harness", () => {
    expect(capabilityWords(HARFAKE, "read-only")).toBe("Can edit · Read-only mode");
  });

  it("says a harness without modes has none", () => {
    expect(capabilityWords(HARFAKEB, "anything")).toBe("Can edit · no permission modes");
  });

  it("says nothing for a harness this server does not list", () => {
    expect(capabilityWords(undefined, null)).toBeNull();
  });
});

describe("spendWords", () => {
  const usage = (cost: number | null, output = 1000) => ({ turns: 1, steps: 1, input: 0, cachedInput: 0, cacheWrite: 0, output, cost, llmMs: null, ttftMs: null, tokensPerSecond: null });

  it("says cost unavailable until a thread carries usage", () => {
    expect(spendWords([])).toBe("cost unavailable");
    expect(spendWords([null, undefined])).toBe("cost unavailable");
  });

  it("adds the priced threads up and keeps tokens when one was not priced", () => {
    expect(spendWords([usage(0.02), usage(0.02)])).toBe("2.0k tokens · $0.04");
    expect(spendWords([usage(0.02), usage(null)])).toBe("2.0k tokens · cost unavailable");
    expect(spendWords([usage(null)])).toBe("1.0k tokens · cost unavailable");
  });
});

describe("threadTitle", () => {
  it("drops the hidden envelope a bot's first prompt carries", () => {
    // The contract sits between the markers; the person's words follow it (server/envelope.ts).
    expect(threadTitle('<<<AWUI_BOARD_CONTROL{"version":1,"bot":{"id":"b"}}AWUI_BOARD_CONTROL now starts the work')).toBe("now starts the work");
    expect(threadTitle("a plain title")).toBe("a plain title");
  });

  it("leaves nothing for a title cut off inside the envelope", () => {
    expect(threadTitle('<<<AWUI_BOARD_CONTROL{"version":1,"bot":{"id":"34e37786')).toBe("");
  });
});

describe("memoryChipWords", () => {
  it("names a bot's memory by its size, and says nothing when memory is off or empty", () => {
    expect(memoryChipWords({ memoryBytes: 3174 })).toBe("Memory · 3.1 KB");
    expect(memoryChipWords({ memoryBytes: 640 })).toBe("Memory · 640 B");
    expect(memoryChipWords({ memoryBytes: 3174, memoryEnabled: false })).toBeNull();
    expect(memoryChipWords({ memoryBytes: 0 })).toBeNull();
    expect(memoryChipWords({})).toBeNull();
    expect(memoryChipWords(null)).toBeNull();
  });
});

describe("shortModel", () => {
  it("drops the provider routing prefix the speaker line drops too", () => {
    expect(shortModel("opencode-go/kimi-k2")).toBe("kimi-k2");
    expect(shortModel("opus")).toBe("opus");
  });
});

describe("threadSpend", () => {
  const usage = (cost: number | null, output = 1000) => ({ turns: 1, steps: 1, input: 0, cachedInput: 0, cacheWrite: 0, output, cost, llmMs: null, ttftMs: null, tokensPerSecond: null });

  it("says nothing for a thread with no usage and no children", () => {
    expect(threadSpend(null)).toBeNull();
    expect(threadSpend(undefined)).toBeNull();
    expect(threadSpend(null, { count: 0, usage: null })).toBeNull();
  });

  it("words the thread's own window, priced or not", () => {
    expect(threadSpend(usage(0.02))).toBe("1.0k tokens · $0.02");
    expect(threadSpend(usage(null))).toBe("1.0k tokens · cost unavailable");
  });

  it("never prints a measured zero for an unknown window", () => {
    expect(threadSpend(undefined, { count: 1, usage: null })).toBe("Delegated 1 task");
  });

  it("keeps the children's spend a separate Delegated figure, never merged into the parent's", () => {
    expect(threadSpend(usage(0.02), { count: 2, usage: usage(1.8, 120_000) })).toBe("1.0k tokens · $0.02 · Delegated 2 tasks · 120k tokens · $1.80");
    expect(threadSpend(usage(0.02), { count: 1, usage: usage(null, 500) })).toBe("1.0k tokens · $0.02 · Delegated 1 task · 500 tokens");
  });
});
