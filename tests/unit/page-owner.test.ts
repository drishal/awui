// The visible shell, not anything in the page, chooses owner targets. Keep that
// mapping and the guest/document paths separate from the mutation handlers.
import { describe, expect, it } from "vitest";
import { ownerForSurface, roomsForBot } from "../../src/web/page-owner.js";
import type { BotProfile, RoomSummary } from "../../src/shared/protocol.js";
import { documentUrl, pageUrl } from "../../src/web/page-actions.js";

const bot = { id: "atlas", name: "Atlas" } as BotProfile;
const room = (id: string, botIds: string[], archived = false): RoomSummary => ({ id, name: id, archived, botIds } as RoomSummary);

describe("page owner targets", () => {
  it("uses a bot's actual own chat, or the room itself", () => {
    expect(ownerForSurface({ kind: "chat", chatId: "chat-1", botId: "atlas" })).toEqual({ kind: "bot", id: "atlas" });
    expect(ownerForSurface({ kind: "chat", chatId: "chat-1", botId: null })).toBeNull();
    expect(ownerForSurface({ kind: "room", roomId: "sync" })).toEqual({ kind: "room", id: "sync" });
    expect(ownerForSurface(null)).toBeNull();
  });

  it("offers only active rooms that hold that bot", () => {
    expect(roomsForBot(bot, [room("sync", ["atlas"]), room("wrong", ["other"]), room("old", ["atlas"], true)])).toEqual([{ kind: "room", id: "sync" }]);
    expect(roomsForBot(null, [room("sync", ["atlas"])])).toEqual([]);
  });

  it("keeps guest documents apart from owner documents and encoded ids", () => {
    const owner = { kind: "bot" as const, id: "a/b" };
    const renderId = "0".repeat(32);
    expect(pageUrl(owner, renderId)).toBe(`/api/pages/bot/a%2Fb/${renderId}`);
    expect(documentUrl(owner, renderId, false)).toBe(`/api/pages/bot/a%2Fb/document/${renderId}`);
    expect(documentUrl(owner, renderId, true)).toBe(`/api/page-guest/document/${renderId}`);
  });
});
