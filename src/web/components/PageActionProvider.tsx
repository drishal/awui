// The shell's page-action boundary. It translates choices into server paths,
// opens the same page dialog Team uses, and fetches a fresh record after changes.
import { useCallback, useState, type ReactNode } from "react";
import type { BotProfile, PageOwner, PinnedPageView, RoomSummary } from "../../shared/protocol.js";
import { PageActionContext, fetchPins, pinPage, type PageSurface } from "../page-actions.js";
import { roomsForBot } from "../page-owner.js";
import { PinnedPageDialog } from "./PinnedPageDialog.js";

export function PageActionProvider({ children, surface, bot = null, rooms = null }: {
  children: ReactNode;
  surface: PageSurface | null;
  bot?: BotProfile | null;
  rooms?: Array<Pick<RoomSummary, "id" | "name" | "botIds" | "archived">> | null;
}) {
  const [target, setTarget] = useState<PinnedPageView | null>(null);
  const [error, setError] = useState<string | null>(null);
  const open = useCallback(async (owner: PageOwner, renderId: string) => {
    if (surface?.kind !== "chat") return;
    setError(null);
    try {
      const existing = (await fetchPins(owner)).find((page) => page.versions.some((version) => version.id === renderId));
      if (existing) { setTarget(existing); return; }
      const pinned = await pinPage(owner, surface.chatId, renderId);
      setTarget(pinned);
    } catch (cause) { setError(cause instanceof Error ? cause.message : String(cause)); }
  }, [surface]);
  if (surface === null) return children;
  const targets: Array<{ owner: PageOwner; label: string }> = surface.kind === "room"
    ? [{ owner: { kind: "room", id: surface.roomId }, label: rooms?.find((room) => room.id === surface.roomId)?.name ?? "this room" }]
    : bot ? [{ owner: { kind: "bot", id: bot.id }, label: bot.name }, ...roomsForBot(bot, rooms).map((owner) => ({ owner, label: rooms?.find((room) => room.id === owner.id)?.name ?? "room" }))] : [];
  return <PageActionContext.Provider value={{ surface, targets, pin: async (owner, renderId) => { await open(owner, renderId); } }}>
    {children}
    {error ? <p className="toast toast-error" role="alert">{error}</p> : null}
    {target ? <PinnedPageDialog page={target} onClose={() => setTarget(null)} onChanged={(changed) => {
      if (changed === null) { setTarget(null); return; }
      void fetchPins(changed.owner).then((rows) => { setTarget(rows.find((row) => row.renderId === changed.renderId) ?? changed); });
    }} /> : null}
  </PageActionContext.Provider>;
}

export default PageActionProvider;
