import * as starter from "../../../src/web/starter-team.js";
import type { HarnessStatus } from "../../../src/shared/protocol.js";
import type { Fn, GoldenModule } from "./types.js";

const harness = (id: string, available = true, modes = false, readonly = false): HarnessStatus => ({ id, displayName: id, available, warnings: [], capabilities: { supportsPermissionMode: modes, readOnlyHarness: readonly }, accent: "link" }) as unknown as HarnessStatus;
const awui = harness("awui", true, false, true);
const fake = harness("fake", true, true);
const fakeB = harness("fake-b");
const missing = harness("missing", false);
const harnesses = [awui, fake, fakeB, missing];
const seats: starter.SpecialistSeat[] = [{ role: "implementer", harnessId: "fake", model: "fake/echo", permissionMode: "acceptEdits" }, { role: "critic", harnessId: "fake-b", model: null, permissionMode: null }];
const allRoles: starter.SpecialistSeat[] = starter.SPECIALIST_ROLES.map((role) => ({ role, harnessId: "fake", model: null, permissionMode: null }));
const record = { r1: ["chief", "reviewer"], r2: ["other"] };

const remove = async (created: starter.StarterCreated, options: { members?: Array<{ id: string; botId: string }>; failMembers?: boolean; failRemove?: string[]; failDelete?: string[]; failArchive?: boolean }) => {
  const calls: string[] = [];
  try {
    const result = await starter.removeStarterTeam(created, {
      roomMembers: async () => { calls.push("members"); if (options.failMembers) throw new Error("gone"); return options.members ?? []; },
      removeMember: async (_room, id) => { calls.push(`remove:${id}`); if (options.failRemove?.includes(id)) throw new Error("refused"); return undefined; },
      deleteBot: async (id) => { calls.push(`delete:${id}`); if (options.failDelete?.includes(id)) throw new Error("refused"); return undefined; },
      archiveRoom: async () => { calls.push("archive"); if (options.failArchive) throw new Error("refused"); return undefined; },
    });
    return { result, calls };
  } catch (error) { return { error: String(error), calls }; }
};

export const golden: GoldenModule = {
  name: "starter-team",
  fns: {
    editingHarnesses: starter.editingHarnesses,
    defaultSeats: starter.defaultSeats,
    nextRole: starter.nextRole,
    seatWords: starter.seatWords,
    starterPlan: (input: { chiefModel: string | null; seats: starter.SpecialistSeat[] }) => starter.starterPlan(input),
    removeStarterTeam: remove,
    recordStarterTeam: (record: Record<string, string[]>, created: starter.StarterCreated) => {
      // The pure record is an argument on native surfaces; stub localStorage for the differential source.
      const values = new Map([["awui.starterTeams", JSON.stringify(record)]]);
      Object.assign(globalThis, { window: { localStorage: { getItem: (key: string) => values.get(key) ?? null, setItem: (key: string, value: string) => values.set(key, value), removeItem: (key: string) => values.delete(key) } } });
      starter.recordStarterTeam(created);
      return JSON.parse(values.get("awui.starterTeams")!);
    },
    starterTeamOf: (record: Record<string, string[]>, roomId: string) => {
      Object.assign(globalThis, { window: { localStorage: { getItem: () => JSON.stringify(record) } } });
      return starter.starterTeamOf(roomId);
    },
    forgetStarterTeam: (record: Record<string, string[]>, roomId: string) => {
      const values = new Map([["awui.starterTeams", JSON.stringify(record)]]);
      Object.assign(globalThis, { window: { localStorage: { getItem: (key: string) => values.get(key) ?? null, setItem: (key: string, value: string) => values.set(key, value) } } });
      starter.forgetStarterTeam(roomId);
      return JSON.parse(values.get("awui.starterTeams")!);
    },
    constants: () => ({ STARTER_ROOM_NAME: starter.STARTER_ROOM_NAME, STARTER_CHIEF_NAME: starter.STARTER_CHIEF_NAME, STARTER_CHIEF_HARNESS: starter.STARTER_CHIEF_HARNESS, MAX_SPECIALISTS: starter.MAX_SPECIALISTS, SPECIALIST_ROLES: starter.SPECIALIST_ROLES, ROLE_NAMES: starter.ROLE_NAMES }),
  } as unknown as Record<string, Fn>,
  cases: [
    ["constants", []],
    ["editingHarnesses", [harnesses]],
    ["editingHarnesses", [[awui, missing]]],
    ["defaultSeats", [harnesses]],
    ["defaultSeats", [[awui, fake]]],
    ["defaultSeats", [[awui]]],
    ["defaultSeats", [[]]],
    ["nextRole", [[]]],
    ["nextRole", [[{ role: "implementer", harnessId: "fake", model: null, permissionMode: null }]]],
    ["nextRole", [allRoles]],
    ["nextRole", [[{ role: "critic", harnessId: "fake", model: null, permissionMode: null }, { role: "researcher", harnessId: "fake", model: null, permissionMode: null }, { role: "researcher", harnessId: "other", model: null, permissionMode: null }]]],
    ...["awui", "fake", "fake-b", "gone"].flatMap((id): Array<[string, unknown[]]> => [null, "default", "read-only", "acceptEdits"].map((mode) => ["seatWords", [{ role: "implementer", harnessId: id, model: null, permissionMode: mode }, harnesses]])),
    ["starterPlan", [{ chiefModel: null, seats: [] }]],
    ["starterPlan", [{ chiefModel: "fake/echo", seats }]],
    ["starterPlan", [{ chiefModel: null, seats: allRoles }]],
    ["starterPlan", [{ chiefModel: "", seats }]],
    ["removeStarterTeam", [{ roomId: "room-1", botIds: ["chief", "reviewer"] }, { members: [{ id: "m-chief", botId: "chief" }, { id: "m-theirs", botId: "theirs" }, { id: "m-reviewer", botId: "reviewer" }] }]],
    ["removeStarterTeam", [{ roomId: "room-1", botIds: ["chief", "reviewer"] }, { members: [{ id: "m-chief", botId: "chief" }], failRemove: ["m-chief"], failDelete: ["reviewer"] }]],
    ["removeStarterTeam", [{ roomId: "room-1", botIds: ["chief"] }, { failMembers: true }]],
    ["removeStarterTeam", [{ roomId: "room-1", botIds: ["chief"] }, { members: [], failArchive: true }]],
    ["removeStarterTeam", [{ roomId: "room-1", botIds: ["chief"] }, { members: [{ id: "m-chief", botId: "chief" }], failDelete: ["chief"], failArchive: true }]],
    ["recordStarterTeam", [{ r1: ["other"] }, { roomId: "r1", botIds: ["chief", "reviewer"] }]],
    ["recordStarterTeam", [{ r1: ["other"], r2: ["other2"] }, { roomId: "r1", botIds: ["chief", "reviewer"] }]],
    ["starterTeamOf", [record, "r1"]],
    ["starterTeamOf", [record, "missing"]],
    ["starterTeamOf", [{}, "r1"]],
    ["starterTeamOf", [{ r1: [] }, "r1"]],
    ["forgetStarterTeam", [record, "r1"]],
    ["forgetStarterTeam", [record, "unknown"]],
  ],
};
