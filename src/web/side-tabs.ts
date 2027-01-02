// The tabs of the pane beside the chat: the main chat's side chats that are open in it, then the
// ordinary chats opened beside. Pure list logic: the pane keeps the lists, and this file says how
// they change and what a tab says. The order is the order they were opened in, never re-sorted by
// recency, so a tab stays where the person left it. Nothing here is stored: a reload starts with
// the one chat the URL reopens, as before.
import type { ChatSnapshot, ProjectSession, SideChatSummary } from "../shared/protocol.js";
import { sideChatHarnessId, sideChatReadout } from "./context-panel.js";
import { plainTitle } from "./plain-title.js";
import { isWorking } from "./session-groups.js";

/** An ordinary chat open beside: enough to name its tab and open it again. */
export interface BesideChat {
  chatId: string;
  sessionId: string | null;
  title: string;
  harnessId: string;
}

/** One tab as the strip draws it. */
export interface PaneTab {
  chat?: BesideChat;
  key: string;
  label: string;
  /** What a reader hears after the title; null while there is nothing to say. */
  word: string | null;
  /** Null only for the picker's own tab. */
  harnessId: string | null;
  state: "idle" | "working" | "asking" | "failed";
}

export const sideKey = (id: string): string => `side:${id}`;
export const chatKey = (chatId: string): string => `chat:${chatId}`;
/** The tab that lists the chats to pick from. */
export const PICK_KEY = "pick";

/** Open `id` as a tab: at the end when it is not open yet; one that is stays where it is. */
export function openSideTab(ids: readonly string[], id: string): string[] {
  return ids.includes(id) ? [...ids] : [...ids, id];
}

/** Close `id`: what is left, and which of its neighbours to show: the next one, else the previous, else none. */
export function closeSideTab(ids: readonly string[], id: string): { ids: string[]; show: string | null } {
  const at = ids.indexOf(id);
  if (at < 0) return { ids: [...ids], show: null };
  const rest = ids.filter((open) => open !== id);
  // The neighbour the person's eye was already beside: the tab after the closed one, else the one before.
  const show = rest[at] ?? rest[at - 1] ?? null;
  return { ids: rest, show };
}

/**
 * The strip's tabs, in their opened order: the parent's summaries for the ids open (one discarded elsewhere has none, so
 * no tab), plus the pane's own summary of the one on show while the parent's list has not caught up with it yet.
 */
export function sideTabsOf(live: readonly SideChatSummary[], shown: SideChatSummary | null, ids: readonly string[]): SideChatSummary[] {
  const byId = new Map(live.map((side) => [side.id, side]));
  // The pane's own copy stands in for a moment only; the parent's row is the live one after that.
  if (shown !== null && !byId.has(shown.id)) byId.set(shown.id, shown);
  return ids.map((id) => byId.get(id)).filter((side): side is SideChatSummary => side !== undefined);
}

const sameChat = (a: Pick<BesideChat, "chatId" | "sessionId">, b: Pick<BesideChat, "chatId" | "sessionId">): boolean =>
  a.chatId === b.chatId || (a.sessionId !== null && a.sessionId === b.sessionId);

/** Keep an ordinary chat's tab: a new one at the end, one already there (perhaps resumed under a new chat id) in its place. */
export function rememberBeside(list: readonly BesideChat[], chat: BesideChat): readonly BesideChat[] {
  const at = list.findIndex((open) => sameChat(open, chat));
  if (at < 0) return [...list, chat];
  const was = list[at] as BesideChat;
  if (was.chatId === chat.chatId && was.sessionId === chat.sessionId && was.title === chat.title) return list;
  return list.map((open, i) => (i === at ? chat : open));
}

/** The session behind an ordinary tab, once the overview lists it. */
export const besideSession = (chat: Pick<BesideChat, "chatId" | "sessionId">, sessions: readonly ProjectSession[]): ProjectSession | undefined =>
  sessions.find((s) => s.liveChatId === chat.chatId || (chat.sessionId !== null && s.id === chat.sessionId));

type Shown = Pick<ChatSnapshot, "chatId" | "sessionId" | "title" | "harnessId" | "status" | "pending">;

/**
 * The whole strip: the parent's open side chats, the ordinary chats opened beside (never the one on the left), the
 * chat on show when neither list has it, and the picker while it is up.
 */
export function paneTabs({ sides, beside, shown, main, sessions, picking }: {
  sides: readonly SideChatSummary[];
  beside: readonly BesideChat[];
  /** The ordinary chat on show, or null while a side chat or the picker is. */
  shown: Shown | null;
  main: { chatId: string | null; sessionId: string | null; harnessId: string | null };
  sessions: readonly ProjectSession[];
  picking: boolean;
}): PaneTab[] {
  const tabs = sides.map((side): PaneTab => {
    const { word } = sideChatReadout(side.status);
    const state = side.status === "running" ? "working" : side.status === "needs_attention" ? "asking" : side.status === "error" ? "failed" : "idle";
    return { key: sideKey(side.id), label: plainTitle(side.title || "Side chat"), word, harnessId: sideChatHarnessId(side) ?? main.harnessId, state };
  });
  const chats = beside.filter((chat) => main.chatId === null || !sameChat(chat, { chatId: main.chatId, sessionId: main.sessionId }));
  if (shown && !chats.some((chat) => chat.chatId === shown.chatId)) chats.push({ chatId: shown.chatId, sessionId: shown.sessionId ?? null, title: shown.title ?? "", harnessId: shown.harnessId });
  for (const chat of chats) {
    const here = shown?.chatId === chat.chatId ? shown : null;
    const session = besideSession(chat, sessions);
    const state = (here ? here.pending.length > 0 : session?.asking) ? "asking" : isWorking(here?.status ?? session?.status ?? "idle") ? "working" : "idle";
    tabs.push({ chat, key: chatKey(chat.chatId), label: plainTitle(here?.title || session?.title || chat.title || "New chat"), word: state === "asking" ? "Needs you" : state === "working" ? "Working" : null, harnessId: chat.harnessId, state });
  }
  if (picking) tabs.push({ key: PICK_KEY, label: "Open a chat", word: null, harnessId: null, state: "idle" });
  return tabs;
}
