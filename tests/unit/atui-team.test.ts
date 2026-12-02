// The Team listing's rows in the terminal clients: the browser's bot and thread order flattened for
// a cursor, the folds, the words a bot row and a thread row carry, and which harness a terminal can
// open. Fixtures only, no terminal: the drawing is the components' and the tests here are the keys.
import { describe, expect, it } from "vitest";
import type { BotProfile, HarnessCapabilities, HarnessStatus, ProjectSession, SessionUsage } from "../../src/shared/protocol.js";
import { asHarnessId } from "../../src/shared/protocol.js";
import { buildTeam } from "../../src/web/team.js";
import { botFacts, moveTeam, openThreadReason, taggedSessions, teamCounts, teamFold, teamRows, threadFacts, threadName, toggleTeamFold } from "../../src/atui/team.js";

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

const harness = (id: string, caps: Partial<HarnessCapabilities> = {}, over: Partial<HarnessStatus> = {}): HarnessStatus => ({
  id: asHarnessId(id),
  displayName: id,
  available: true,
  warnings: [],
  capabilities: capabilities(caps),
  overrides: {},
  accent: "link",
  ...over,
});

const HARFAKE = harness("fake", { supportsPermissionMode: true }, { displayName: "Fake" });
const HARAWUI = harness("awui", { readOnlyHarness: true, webOnly: true }, { displayName: "Awui" });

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

const usage = (over: Partial<SessionUsage> = {}): SessionUsage => ({ turns: 1, steps: 2, input: 1000, cachedInput: 0, cacheWrite: 0, output: 500, cost: 0.05, llmMs: 1000, ttftMs: 100, tokensPerSecond: 10, ...over });

const session = (id: string, harnessId: string, updatedAt: string, over: Partial<ProjectSession> = {}): ProjectSession => ({ id, harnessId: asHarnessId(harnessId), title: id, updatedAt, workspaceId: "ws", ...over });

const LEAD = bot({ id: "b-lead", name: "Atlas", harnessId: "fake", role: "lead", model: "anthropic/claude-3", thinkingLevel: "high", permissionMode: "default" });
const SCOUT = bot({ id: "b-scout", name: "Scout", harnessId: "awui", role: "researcher" });
const LEAD_SESSION = session("fake:1", "fake", "2026-12-01T10:00:00.000Z", { bot: LEAD.id, title: "**Ship** the parser", usage: usage() });
const SCOUT_SESSION = session("awui:1", "awui", "2026-12-01T11:00:00.000Z", { bot: SCOUT.id, title: "Read the plan" });
const OLDER = session("fake:2", "fake", "2026-11-30T10:00:00.000Z", { bot: LEAD.id, title: "An older thread" });
const UNTAGGED = session("fake:3", "fake", "2026-12-02T10:00:00.000Z");

const team = () =>
  buildTeam({ bots: [SCOUT, LEAD], sessions: [LEAD_SESSION, SCOUT_SESSION, OLDER, UNTAGGED], rooms: [], harnesses: [HARFAKE, HARAWUI], routines: null });

describe("teamRows", () => {
  it("keeps the browser's bot order and lists each bot's threads newest first under it", () => {
    const rows = teamRows(team());
    expect(rows.map((row) => (row.kind === "bot" ? row.bot.name : threadName(row.thread)))).toEqual(["Atlas", "Ship the parser", "An older thread", "Scout", "Read the plan"]);
    // The lead is first even though the profile list put the researcher first.
    expect(rows[0]).toMatchObject({ kind: "bot", key: "bot:b-lead" });
    expect(rows[1]).toMatchObject({ kind: "thread", key: "thread:fake:1" });
  });

  it("folds a bot's threads and keeps its own row, and the deleted group's own key", () => {
    const folded = new Set(["bot:b-lead"]);
    expect(teamRows(team(), folded).map((row) => row.kind)).toEqual(["bot", "bot", "thread"]);
    expect(teamRows(team(), folded)[0]).toMatchObject({ key: "bot:b-lead" });
    // The untagged session is no one's thread, and a profile that is gone keeps its chats under one group.
    const orphaned = buildTeam({ bots: [LEAD], sessions: [LEAD_SESSION, session("awui:9", "awui", "2026-12-01T12:00:00.000Z", { bot: "b-gone" })], rooms: [], harnesses: [HARFAKE, HARAWUI], routines: null });
    const rows = teamRows(orphaned);
    expect(rows.some((row) => row.kind === "bot" && row.key === "bot:deleted")).toBe(true);
    expect(rows.find((row) => row.kind === "bot" && row.key === "bot:deleted")).toMatchObject({ bot: { id: "", name: "Deleted bot" } });
  });

  it("keys a bot by its id, so a fold follows the profile rather than a row's place", () => {
    const bots = teamRows(team()).filter((row) => row.kind === "bot");
    expect(bots.map((row) => row.key)).toEqual(["bot:b-lead", "bot:b-scout"]);
  });
});

describe("the cursor and the folds", () => {
  it("holds the cursor inside the rows and at the ends", () => {
    const rows = teamRows(team());
    expect(moveTeam(rows, 0, -1)).toBe(0);
    expect(moveTeam(rows, rows.length - 1, 1)).toBe(rows.length - 1);
    expect(moveTeam(rows, 1, 2)).toBe(3);
    expect(moveTeam([], 0, 1)).toBe(0);
  });

  it("folds and opens a bot without touching another's fold", () => {
    const first = toggleTeamFold(new Set(), "bot:b-lead");
    expect([...first]).toEqual(["bot:b-lead"]);
    const both = teamFold(first, "bot:b-scout", false);
    expect([...both].sort()).toEqual(["bot:b-lead", "bot:b-scout"]);
    expect([...toggleTeamFold(both, "bot:b-lead")]).toEqual(["bot:b-scout"]);
    expect([...teamFold(both, "bot:b-scout", true)]).toEqual(["bot:b-lead"]);
  });
});

describe("the words on a row", () => {
  it("names a bot's harness, model, thinking, capability and spend in one line", () => {
    const teamRows1 = teamRows(team());
    const atlas = teamRows1[0];
    const scout = teamRows1.find((row) => row.kind === "bot" && row.bot.name === "Scout");
    if (atlas?.kind !== "bot" || scout?.kind !== "bot") throw new Error("the fixture lost a bot");
    // The Fake harness has no permission modes, so its bot can edit without naming one.
    expect(botFacts(atlas.bot)).toBe("Fake · claude-3 · high · Can edit · default · 1.5k tokens · $0.05");
    // The Awui harness only reads, and it spent nothing priced.
    expect(botFacts(scout.bot)).toBe("Awui · Read-only · cost unavailable");
  });

  it("says a thread's harness, model and own spend, and its title without Markdown", () => {
    const rows = teamRows(team());
    const first = rows[1];
    if (first?.kind !== "thread") throw new Error("the fixture lost a thread");
    expect(threadFacts(first.thread)).toBe("Fake · claude-3 · 1.5k tokens · $0.05");
    expect(threadName(first.thread)).toBe("Ship the parser");
    // A prompt that is only the hidden bot envelope leaves no words: the web's fallback stands.
    const bare = session("fake:4", "fake", "2026-12-01T00:00:00.000Z", { bot: LEAD.id, title: "<<<AWUI_BOARD_CONTROL{}AWUI_BOARD_CONTROL" });
    const bareTeam = buildTeam({ bots: [LEAD], sessions: [bare], rooms: [], harnesses: [HARFAKE], routines: null });
    const row = teamRows(bareTeam)[1];
    expect(row?.kind === "thread" ? threadName(row.thread) : "").toBe("Bot chat");
  });

  it("counts the bots and their threads", () => {
    expect(teamCounts(team())).toBe("2 bots · 3 threads");
    expect(teamCounts({ bots: [], rooms: [] })).toBe("0 bots · 0 threads");
  });
});

describe("opening a thread from a terminal", () => {
  it("refuses the web-only harness with its own words and opens a coding harness", () => {
    const rows = teamRows(team());
    const awui = rows.find((row) => row.kind === "thread" && row.thread.session.harnessId === "awui");
    const fake = rows.find((row) => row.kind === "thread" && row.thread.session.harnessId === "fake");
    if (awui?.kind !== "thread" || fake?.kind !== "thread") throw new Error("the fixture lost a thread");
    expect(openThreadReason([HARFAKE, HARAWUI], awui.thread)).toBe("Awui chats open in the web UI");
    expect(openThreadReason([HARFAKE, HARAWUI], fake.thread)).toBeNull();
  });

  it("names a harness that is missing or not installed, with the server's reason", () => {
    const thread = teamRows(team())[1];
    if (thread?.kind !== "thread") throw new Error("the fixture lost a thread");
    expect(openThreadReason([], thread.thread)).toBe("Fake is not on this server");
    expect(openThreadReason([harness("fake", {}, { displayName: "Fake", available: false, reason: "not signed in" })], thread.thread)).toBe("Fake is not available: not signed in");
  });

  it("lists only the sessions a bot is tagged on", () => {
    expect(taggedSessions([LEAD_SESSION, UNTAGGED]).map((s) => s.id)).toEqual(["fake:1"]);
  });
});
