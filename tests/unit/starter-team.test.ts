// The starter team's plan: which seats a server's harnesses suggest, the words the form shows for what each may
// do, the bot bodies the create sends, and exactly what an undo takes back. Fixtures only, no DOM: the record is
// browser storage, so it degrades to nothing here and is exercised by the e2e spec instead.
import { describe, expect, it, vi } from "vitest";
import type { HarnessCapabilities, HarnessStatus } from "../../src/shared/protocol.js";
import { asHarnessId } from "../../src/shared/protocol.js";
import { defaultSeats, editingHarnesses, MAX_SPECIALISTS, nextRole, removeStarterTeam, seatWords, SPECIALIST_ROLES, STARTER_CHIEF_HARNESS, STARTER_CHIEF_NAME, STARTER_ROOM_NAME, starterPlan, type SpecialistSeat } from "../../src/web/starter-team.js";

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

const harness = (id: string, caps: Partial<HarnessCapabilities>, available = true): HarnessStatus => ({
  id: asHarnessId(id),
  displayName: id,
  available,
  warnings: [],
  capabilities: capabilities(caps),
  overrides: {},
  accent: "link",
});

const awui = harness("awui", { readOnlyHarness: true, supportsPermissionMode: false, webOnly: true });
const fake = harness("fake", { supportsPermissionMode: true });
const fakeB = harness("fake-b", { supportsPermissionMode: false });

describe("the seats a starter team suggests", () => {
  it("puts the implementer on the first editing harness and the reviewer on a second", () => {
    expect(defaultSeats([awui, fake, fakeB])).toEqual([
      { role: "implementer", harnessId: "fake", model: null, permissionMode: null },
      { role: "critic", harnessId: "fake-b", model: null, permissionMode: null },
    ]);
  });

  it("suggests one specialist when only one editing harness is installed, and none when there is no other", () => {
    expect(defaultSeats([awui, fake]).map((seat) => seat.role)).toEqual(["implementer"]);
    expect(defaultSeats([awui])).toEqual([]);
  });

  it("never suggests the read-only Awui surface or a harness that is not installed", () => {
    expect(editingHarnesses([awui, fake, harness("claude", {}, false)]).map((h) => h.id)).toEqual(["fake"]);
  });

  it("offers the first role no seat holds, so a row never repeats another's", () => {
    expect(nextRole([])).toBe("researcher");
    expect(nextRole([{ role: "implementer", harnessId: "fake", model: null, permissionMode: null }])).toBe("researcher");
    const all = SPECIALIST_ROLES.map((role) => ({ role, harnessId: "fake", model: null, permissionMode: null }));
    expect(all).toHaveLength(MAX_SPECIALISTS);
    expect(nextRole(all)).toBeNull();
  });
});

describe("what a seat may do, before anything is created", () => {
  const seat = (harnessId: string, permissionMode: string | null = null): SpecialistSeat => ({ role: "implementer", harnessId, model: null, permissionMode });

  it("says a read-only harness only reads", () => {
    expect(seatWords(seat("awui"), [awui, fake, fakeB])).toBe("Read-only");
  });

  it("says a writable harness can edit, and names its mode, never the mode as a limit", () => {
    expect(seatWords(seat("fake"), [awui, fake, fakeB])).toBe("Can edit");
    expect(seatWords(seat("fake", "read-only"), [awui, fake, fakeB])).toBe("Can edit · Read-only mode");
    expect(seatWords(seat("fake", "acceptEdits"), [awui, fake, fakeB])).toBe("Can edit · acceptEdits");
  });

  it("says a writable harness with no permission modes has none", () => {
    expect(seatWords(seat("fake-b"), [awui, fake, fakeB])).toBe("Can edit · no permission modes");
  });

  it("says nothing for a harness the server does not list", () => {
    expect(seatWords(seat("gone"), [awui, fake])).toBeNull();
  });
});

describe("what the template creates", () => {
  it("always makes the chief on Awui, as the lead, with its own room", () => {
    const plan = starterPlan({ chiefModel: null, seats: [] });
    expect(plan.roomName).toBe(STARTER_ROOM_NAME);
    expect(plan.bots).toHaveLength(1);
    expect(plan.bots[0]).toMatchObject({ name: STARTER_CHIEF_NAME, harnessId: STARTER_CHIEF_HARNESS, role: "lead", model: null, handle: "chief-of-staff" });
    expect(plan.bots[0]?.instructions).not.toBe("");
  });

  it("adds each specialist after the chief, in the rows' order, with a unique handle", () => {
    const seats: SpecialistSeat[] = [
      { role: "implementer", harnessId: "fake", model: "fake/echo", permissionMode: "acceptEdits" },
      { role: "critic", harnessId: "fake-b", model: null, permissionMode: null },
    ];
    const plan = starterPlan({ chiefModel: "fake/echo", seats });
    expect(plan.bots.map((bot) => bot.name)).toEqual([STARTER_CHIEF_NAME, "Implementer", "Reviewer"]);
    expect(plan.bots.map((bot) => bot.role)).toEqual(["lead", "implementer", "critic"]);
    expect(plan.bots.map((bot) => bot.handle)).toEqual(["chief-of-staff", "implementer", "reviewer"]);
    expect(plan.bots[0]?.model).toBe("fake/echo");
    expect(plan.bots[1]).toMatchObject({ harnessId: "fake", model: "fake/echo", permissionMode: "acceptEdits" });
    for (const bot of plan.bots) expect(bot.instructions.length).toBeGreaterThan(20);
  });
});

describe("what an undo takes back", () => {
  it("takes the created bots out of the room first, then deletes them, then archives the room", async () => {
    const calls: string[] = [];
    const roomMembers = vi.fn().mockImplementation(async () => {
      calls.push("members");
      // A bot the person made is a member too: it is never touched.
      return [
        { id: "m-chief", botId: "chief" },
        { id: "m-mine", botId: "theirs" },
        { id: "m-reviewer", botId: "reviewer" },
      ];
    });
    const removeMember = vi.fn().mockImplementation(async (_room: string, id: string) => {
      calls.push(`remove:${id}`);
    });
    const deleteBot = vi.fn().mockImplementation(async (id: string) => {
      calls.push(`delete:${id}`);
    });
    const archiveRoom = vi.fn().mockImplementation(async () => {
      calls.push("archive");
    });
    const result = await removeStarterTeam({ roomId: "room-1", botIds: ["chief", "reviewer"] }, { roomMembers, removeMember, deleteBot, archiveRoom });
    expect(result).toEqual({ failedBots: [], roomFailed: false });
    expect(calls).toEqual(["members", "remove:m-chief", "remove:m-reviewer", "delete:chief", "delete:reviewer", "archive"]);
    expect(removeMember.mock.calls).toEqual([["room-1", "m-chief"], ["room-1", "m-reviewer"]]);
    expect(archiveRoom).toHaveBeenCalledWith("room-1");
  });

  it("still takes back the rest when one write is refused, and says which", async () => {
    const io = {
      roomMembers: vi.fn().mockResolvedValue([{ id: "m-chief", botId: "chief" }]),
      removeMember: vi.fn().mockRejectedValue(new Error("refused")),
      deleteBot: vi.fn().mockImplementation((id: string) => (id === "reviewer" ? Promise.reject(new Error("gone")) : Promise.resolve(undefined))),
      archiveRoom: vi.fn().mockResolvedValue(undefined),
    };
    const result = await removeStarterTeam({ roomId: "room-1", botIds: ["chief", "reviewer"] }, io);
    expect(result).toEqual({ failedBots: ["reviewer"], roomFailed: false });
    expect(io.deleteBot).toHaveBeenCalledTimes(2);
    expect(io.archiveRoom).toHaveBeenCalledWith("room-1");
  });

  it("takes nothing back when the room itself cannot be read, and says so", async () => {
    const io = {
      roomMembers: vi.fn().mockRejectedValue(new Error("gone")),
      removeMember: vi.fn(),
      deleteBot: vi.fn(),
      archiveRoom: vi.fn(),
    };
    const result = await removeStarterTeam({ roomId: "room-1", botIds: ["chief"] }, io);
    expect(result).toEqual({ failedBots: ["chief"], roomFailed: true });
    expect(io.deleteBot).not.toHaveBeenCalled();
    expect(io.archiveRoom).not.toHaveBeenCalled();
  });
});
