// The starter team a fresh Team view can make in one go: a chief of staff on the Awui harness (read-only, so it
// only reads), up to three specialists on installed editing harnesses, and one room named "Team" that the chief
// leads. Everything the form decides is here and pure — which seat each harness suggests, the words it shows for
// what a seat may do, the bot bodies the create sends, and exactly what an undo takes back — so the dialog only
// draws it and runs the writes, and the unit tests can call it directly.
import type { HarnessStatus } from "../shared/protocol.js";
import { capabilityWords } from "./team.js";
import { handleFrom } from "./room-mentions.js";
import { load, save } from "./storage.js";

/** The room the template makes. Its name is the whole of its identity on screen. */
export const STARTER_ROOM_NAME = "Team";
/** The chief's fixed seat: Awui only (it reads and never writes), and it always leads. */
export const STARTER_CHIEF_NAME = "Chief of staff";
export const STARTER_CHIEF_HARNESS = "awui";
/** Three is what a person can still keep in their head in one room. */
export const MAX_SPECIALISTS = 3;

/** The three specialist roles, as the form's role chips spell them. */
export const SPECIALIST_ROLES = ["researcher", "implementer", "critic"] as const;
export type SpecialistRole = (typeof SPECIALIST_ROLES)[number];

/** What each role's bot is called: the role is a label the server never routes on, the name is what a person sees. */
export const ROLE_NAMES: Record<SpecialistRole, string> = {
  researcher: "Researcher",
  implementer: "Implementer",
  critic: "Reviewer",
};

// Instructions are sent with every invocation, so a room's history cannot erase what the seat is for. Short on
// purpose: the role is a label, and these lines are the only thing that makes the seat mean something.
const CHIEF_INSTRUCTIONS =
  "You lead this team: answer the person's request yourself, directly and completely. Delegate a self-contained piece of work when another agent should do it — a different harness or model, parallel work, or a second opinion — with a brief that stands alone, then read the result and say what you kept, changed, or rejected and why. Never hand the whole job over and disappear: the person is talking to you.";
const ROLE_INSTRUCTIONS: Record<SpecialistRole, string> = {
  researcher:
    "Gather evidence before you conclude: read the available sources, prefer primary ones, and keep notes on what each said. Answer with what you verified, say where it came from, and say plainly when evidence is missing, stale, or conflicting.",
  implementer:
    "Do the work precisely: make the smallest change that satisfies the request, use the project's own tools and checks to verify it, and report exactly what changed and what you verified. If the request is ambiguous or blocked, say what you need instead of guessing.",
  critic:
    "Audit the result as a hostile reviewer: name concrete defects, each with why it matters and, where you can, the fix. Judge the evidence in front of you, never the author's confidence. If it holds up, say so in one line and stop.",
};

/** One specialist seat as the form holds it: a role on a harness, with a model and permission mode still free. */
export interface SpecialistSeat {
  role: SpecialistRole;
  harnessId: string;
  /** `provider/id`, or null for the harness's own default. */
  model: string | null;
  /** The harness's own mode id, only for a harness that declares permission modes. */
  permissionMode: string | null;
}

/** A harness a specialist may sit on: installed, and not the read-only Awui surface. */
export function editingHarnesses(harnesses: readonly HarnessStatus[]): HarnessStatus[] {
  return harnesses.filter((h) => h.available && !h.capabilities.readOnlyHarness);
}

/**
 * The seats a starter team suggests: an implementer on the first installed editing harness, and a reviewer (the
 * critic role) on a second one when there is one, so the person has two independent harnesses to start from.
 * Suggestions only — every field stays editable, and a row can be dropped.
 */
export function defaultSeats(harnesses: readonly HarnessStatus[]): SpecialistSeat[] {
  const editing = editingHarnesses(harnesses);
  const seats: SpecialistSeat[] = [];
  const implementer = editing[0];
  if (implementer) seats.push({ role: "implementer", harnessId: implementer.id, model: null, permissionMode: null });
  const critic = editing[1];
  if (critic) seats.push({ role: "critic", harnessId: critic.id, model: null, permissionMode: null });
  return seats;
}

/** The role the next row gets: the first one no seat holds, or null when all three are taken. */
export function nextRole(seats: readonly SpecialistSeat[]): SpecialistRole | null {
  return SPECIALIST_ROLES.find((role) => !seats.some((seat) => seat.role === role)) ?? null;
}

/**
 * What a seat may do, from its harness's declared capabilities and its permission mode: the same words the Team
 * card wears, so the form says "Read-only" or "Can edit · Read-only mode" before anything is created.
 */
export function seatWords(seat: SpecialistSeat, harnesses: readonly HarnessStatus[]): string | null {
  const harness = harnesses.find((h) => h.id === seat.harnessId) ?? null;
  return capabilityWords(harness, seat.permissionMode);
}

/** A bot body as the create sends it, with the room handle it takes. */
export interface StarterBot {
  name: string;
  handle: string;
  harnessId: string;
  model: string | null;
  permissionMode: string | null;
  role: string;
  instructions: string;
  /** The chief of staff dispatches: its threads can delegate to bots on any harness. */
  dispatcher?: boolean;
}

export interface StarterPlan {
  /** The chief first: it leads the room, and the room's ranks follow this order. */
  bots: StarterBot[];
  roomName: string;
}

/** What the template creates, in the order it creates it: the chief, then the specialists in their row order. */
export function starterPlan({ chiefModel, seats }: { chiefModel: string | null; seats: readonly SpecialistSeat[] }): StarterPlan {
  const bots: StarterBot[] = [
    {
      name: STARTER_CHIEF_NAME,
      handle: handleFrom(STARTER_CHIEF_NAME),
      harnessId: STARTER_CHIEF_HARNESS,
      model: chiefModel,
      permissionMode: null,
      role: "lead",
      instructions: CHIEF_INSTRUCTIONS,
      dispatcher: true,
    },
  ];
  for (const seat of seats) {
    const name = ROLE_NAMES[seat.role];
    bots.push({
      name,
      handle: handleFrom(name),
      harnessId: seat.harnessId,
      model: seat.model,
      permissionMode: seat.permissionMode,
      role: seat.role,
      instructions: ROLE_INSTRUCTIONS[seat.role],
    });
  }
  return { bots, roomName: STARTER_ROOM_NAME };
}

/** What creating the template made: the room and exactly the bots the form created. */
export interface StarterCreated {
  roomId: string;
  botIds: string[];
}

/** The writes a removal makes, as the module that speaks the routes supplies them (rooms.ts's starterTeamIo). */
export interface StarterTeamIo {
  /** The room's member rows, so a bot can leave the room before it is deleted (the server refuses a bot still in a room). */
  roomMembers: (roomId: string) => Promise<Array<{ id: string; botId: string }>>;
  removeMember: (roomId: string, memberId: string) => Promise<unknown>;
  archiveRoom: (roomId: string) => Promise<unknown>;
  deleteBot: (botId: string) => Promise<unknown>;
}

/**
 * The writes an undo makes, in the order it must make them: the template's bots leave the room (a bot the server
 * still sees in a room cannot be deleted), each of them is deleted, then the room is archived in place — Board has
 * no room delete route, and an archived room keeps its transcript readable. Errors are collected rather than
 * thrown, so one refusal does not leave the rest behind; the caller words them.
 */
export async function removeStarterTeam(created: StarterCreated, io: StarterTeamIo): Promise<{ failedBots: string[]; roomFailed: boolean }> {
  const mine = new Set(created.botIds);
  let members: Array<{ id: string; botId: string }>;
  try {
    members = await io.roomMembers(created.roomId);
  } catch {
    // Without the room's members no bot can leave it, so nothing can be taken back.
    return { failedBots: [...created.botIds], roomFailed: true };
  }
  for (const member of members) {
    if (!mine.has(member.botId)) continue;
    try {
      await io.removeMember(created.roomId, member.id);
    } catch {
      // The bot delete below reports it: a member the server still holds refuses that delete.
    }
  }
  const failedBots: string[] = [];
  for (const id of created.botIds) {
    try {
      await io.deleteBot(id);
    } catch {
      failedBots.push(id);
    }
  }
  let roomFailed = false;
  try {
    await io.archiveRoom(created.roomId);
  } catch {
    roomFailed = true;
  }
  return { failedBots, roomFailed };
}

// Which bot ids a template made is this browser's own record, by room id. It is local on purpose: the server has
// nowhere to say "this room came from the template" without a new field, and an undo is this device's offer.
const RECORD_KEY = "starterTeams";

function record(): Record<string, string[]> {
  return load<Record<string, string[]>>(RECORD_KEY, {});
}

export function recordStarterTeam(created: StarterCreated): void {
  save(RECORD_KEY, { ...record(), [created.roomId]: created.botIds });
}

/** The template this room came from here, or null for a room a person made (or made on another device). */
export function starterTeamOf(roomId: string): StarterCreated | null {
  const botIds = record()[roomId];
  return botIds ? { roomId, botIds } : null;
}

export function forgetStarterTeam(roomId: string): void {
  const all = record();
  delete all[roomId];
  save(RECORD_KEY, all);
}
