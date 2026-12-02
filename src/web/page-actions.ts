// Page actions for a visible chat/room boundary. The frame gets its owner from
// the shell, never from tool args. Room and bot choices are server-checked.
import { createContext, useContext } from "react";
import { api } from "./api.js";
import type { PageOwner, PinnedPageView } from "../shared/protocol.js";

export type PageSurface = { kind: "chat"; chatId: string; botId: string | null } | { kind: "room"; roomId: string };
export interface PageActions {
  surface: PageSurface;
  targets: Array<{ owner: PageOwner; label: string }>;
  pin: (owner: PageOwner, renderId: string) => Promise<void>;
}
export const PageActionContext = createContext<PageActions | null>(null);
export function usePageActions(): PageActions | null { return useContext(PageActionContext); }

const enc = encodeURIComponent;
export function pageUrl(owner: PageOwner, renderId: string): string {
  return `/api/pages/${owner.kind}/${enc(owner.id)}/${enc(renderId)}`;
}

export function documentUrl(owner: PageOwner, renderId: string, guest: boolean): string {
  return guest ? `/api/page-guest/document/${enc(renderId)}` : `/api/pages/${owner.kind}/${enc(owner.id)}/document/${enc(renderId)}`;
}

export async function fetchPins(owner: PageOwner): Promise<PinnedPageView[]> {
  return (await api<{ pages: PinnedPageView[] }>(`/api/team-pages/${owner.kind}/${enc(owner.id)}`)).pages;
}

export function pinPage(owner: PageOwner, chatId: string, renderId: string): Promise<PinnedPageView> {
  return api<PinnedPageView>("/api/pages", { body: { owner, chatId, renderId } });
}

export async function pageAction(owner: PageOwner, renderId: string, action: { kind: "unpin" } | { kind: "share" } | { kind: "revoke"; guestId: string }): Promise<{ url: string } | null> {
  const base = pageUrl(owner, renderId);
  if (action.kind === "unpin") { await api(base, { method: "DELETE" }); return null; }
  if (action.kind === "revoke") { await api(`${base}/guests/${enc(action.guestId)}`, { method: "DELETE" }); return null; }
  const share = await api<{ url: string }>(`${base}/guests`, { method: "POST", body: {} });
  return share;
}
