// Where the composer's status pills sit (git, direnv, the queue, todos, jobs, delegated work, the chain, the work
// recap): above the composer, or in the context panel (its sheet on a phone, its column on a desk). config.yml's
// `status_place` decides: `auto` moves them on a phone only, where a stack of cards above the composer cost a quarter
// of the height and the transcript never scrolled behind it; `panel` moves them everywhere; `composer` never.
//
// The composer still owns the stack (its queue edits, chain actions, and git panel are its own), so it portals the
// stack into the panel's slot while the panel shows its cards, and into an element that is never attached while it
// does not, which keeps the stack's state and its count alive. The count is what the header's context button shows
// then, so a waiting queue or a running job is never out of sight just because its card moved.
//
// `composer` is Settings' "Live Island": the other way round, the island takes in what the context panel holds, and there
// is no panel beside the chat.
import { useSyncExternalStore } from "react";
import type { StatusPlace } from "../shared/protocol.js";
import { useMediaQuery } from "./hooks.js";

/** A phone, for `auto`: the same width as the CSS phone layout (responsive.css's narrow block). */
export const PHONE_DOCK_QUERY = "(max-width: 819px)";

/** What one chat's stack holds: `news` is its count less the newest turn's recap, `present` whether it draws anything at all (a git lane counts). */
export interface DockContents {
  news: number;
  present: boolean;
}

const NOTHING: DockContents = { news: 0, present: false };

interface DockState {
  place: StatusPlace;
  /** The panel's slot, and the chat it belongs to: a composer of another chat never draws into it. */
  slot: { chatId: string; element: HTMLElement } | null;
  contents: ReadonlyMap<string, DockContents>;
}

let state: DockState = { place: "auto", slot: null, contents: new Map() };
const listeners = new Set<() => void>();

function publish(next: DockState): void {
  state = next;
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** config.yml's `status_place`, from the bootstrap (null is auto). */
export function setStatusPlace(place: StatusPlace | null): void {
  const next = place ?? "auto";
  if (next !== state.place) publish({ ...state, place: next });
}

/** The panel's slot mounted (an element) or left (null). */
export function setDockSlot(chatId: string, element: HTMLElement | null): void {
  if (element) publish({ ...state, slot: { chatId, element } });
  else if (state.slot?.chatId === chatId) publish({ ...state, slot: null });
}

/** What a chat's stack holds now; nothing forgets the chat. */
export function setDockContents(chatId: string, contents: DockContents): void {
  const was = state.contents.get(chatId) ?? NOTHING;
  if (was.news === contents.news && was.present === contents.present) return;
  const next = new Map(state.contents);
  if (contents.present || contents.news > 0) next.set(chatId, contents);
  else next.delete(chatId);
  publish({ ...state, contents: next });
}

/** Whether the pills live in the context panel on this screen. */
export function useStatusInPanel(): boolean {
  const phone = useMediaQuery(PHONE_DOCK_QUERY);
  const place = useSyncExternalStore(subscribe, () => state.place, () => state.place);
  return place === "panel" || (place === "auto" && phone);
}

/** Whether the island stands in for the context panel (Settings' "Live Island"), on every screen. */
export function useLiveIsland(): boolean {
  return useSyncExternalStore(subscribe, () => state.place, () => state.place) === "composer";
}

/** The panel's slot for this chat while it shows its cards, else null. */
export function useDockSlot(chatId: string | null): HTMLElement | null {
  const slot = useSyncExternalStore(subscribe, () => state.slot, () => state.slot);
  return slot && chatId && slot.chatId === chatId ? slot.element : null;
}

/** What this chat's stack holds, for the panel's own idle check and the header's badge. */
export function useDockContents(chatId: string | null): DockContents {
  const contents = useSyncExternalStore(subscribe, () => state.contents, () => state.contents);
  return (chatId ? contents.get(chatId) : undefined) ?? NOTHING;
}
