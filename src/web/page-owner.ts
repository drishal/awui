// Ownership may never be guessed from a transcript: these pure helpers narrow
// the shell to its actual bot and rooms holding that bot as a member.
import type { BotProfile, PageOwner, RoomSummary } from "../shared/protocol.js";

export function ownerForSurface(surface: { kind: "chat"; chatId: string; botId: string | null } | { kind: "room"; roomId: string } | null): PageOwner | null {
  if (surface?.kind === "room") return { kind: "room", id: surface.roomId };
  if (surface?.kind === "chat" && surface.botId) return { kind: "bot", id: surface.botId };
  return null;
}

export function roomsForBot(bot: BotProfile | null, rooms: Array<Pick<RoomSummary, "id" | "botIds" | "archived">> | null): PageOwner[] {
  if (!bot) return [];
  return (rooms ?? []).filter((room) => !room.archived && room.botIds.includes(bot.id)).map((room) => ({ kind: "room", id: room.id }));
}
