// The chats open in this browser, and where they are listed: the tab strip, or a section in the sidebar. The strip
// is a way between chats, so by default it is there only while there is another one to go to. An unsent new chat
// exists nowhere but here, so whatever hides the strip has to list these somewhere else (OpenChats.tsx).
import { useSyncExternalStore } from "react";
import type { ChatStatus } from "../shared/protocol.js";
import { plainTitle } from "./plain-title.js";
import { isWorking } from "./session-groups.js";
import { load, save } from "./storage.js";
import { isDraft, type Tab, type TabState } from "./tabs.js";

/** `auto`: the strip while another chat is open. `always`: from the first chat. `sidebar`: no strip, a sidebar section. */
export type OpenChatsPlace = "auto" | "always" | "sidebar";

const KEY = "openChats";
const listeners = new Set<() => void>();

export function openChatsPlace(value: unknown): OpenChatsPlace {
  return value === "always" || value === "sidebar" ? value : "auto";
}

const read = (): OpenChatsPlace => openChatsPlace(load<unknown>(KEY, "auto"));

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  const onStorage = (e: StorageEvent) => {
    if (e.key === null || e.key === `awui.${KEY}`) listener();
  };
  window.addEventListener("storage", onStorage);
  return () => {
    listeners.delete(listener);
    window.removeEventListener("storage", onStorage);
  };
}

/** This browser's choice of where its open chats are listed. */
export function useOpenChatsPlace(): [OpenChatsPlace, (place: OpenChatsPlace) => void] {
  const place = useSyncExternalStore(subscribe, read, () => "auto" as const);
  const set = (next: OpenChatsPlace) => {
    save(KEY, next === "auto" ? null : next);
    for (const listener of listeners) listener();
  };
  return [place, set];
}

/** Whether a chat other than the one on screen is open: with none, a list of them says nothing the header does not. */
export function hasOthers(state: TabState): boolean {
  return state.tabs.length > (state.active >= 0 ? 1 : 0);
}

/** Whether the strip is drawn. A narrow window has no room to spend on a strip of one, whatever was chosen. */
export function stripShown(place: OpenChatsPlace, state: TabState, narrow: boolean): boolean {
  if (place === "sidebar") return false;
  return hasOthers(state) || (place === "always" && !narrow && state.tabs.length > 0);
}

/** What a tab's live state adds to its name: the words its dot or ring stands for. */
export function tabStateWord(tab: Tab, status: ChatStatus | null, asking: boolean): "Needs you" | "Working" | "Finished while away" | null {
  if (asking) return "Needs you";
  if (isWorking(status)) return "Working";
  return tab.unread ? "Finished while away" : null;
}

/** One open chat as a list draws it. */
export interface OpenChatRow {
  key: string;
  /** Its place in the tab order, which is what opening and closing go by. */
  index: number;
  title: string;
  /** Where it runs: "alpha · Claude Code", or "Room". */
  detail: string;
  harnessId: string;
  room: boolean;
  pinned: boolean;
  current: boolean;
  /** The mark in front of the title. */
  mark: "room" | "asking" | "working" | "idle";
  /** The one word at the row's end; a run says it with its ring. */
  word: "Needs you" | "Finished" | "Draft" | null;
  /** The row's accessible name: the title, then its state in full. */
  label: string;
}

export function openChatRows(
  state: TabState,
  about: {
    statusOf: (tab: Tab) => ChatStatus | null;
    askingOf: (tab: Tab) => boolean;
    harnessName: (id: string) => string;
    /** Whether a harness's chats belong to a project (the Awui harness's do not). */
    inProject: (harnessId: string) => boolean;
  },
): OpenChatRow[] {
  return state.tabs.map((tab, index): OpenChatRow => {
    const status = about.statusOf(tab);
    const asking = about.askingOf(tab);
    const spoken = tabStateWord(tab, status, asking);
    const draft = isDraft(tab);
    const title = plainTitle(tab.title) || "New chat";
    const project = about.inProject(tab.harnessId) ? (tab.workspacePath.split(/[\\/]/).filter(Boolean).pop() ?? "") : "";
    const said = spoken ?? (draft ? "Draft" : null);
    return {
      key: tab.key,
      index,
      title,
      detail: tab.roomId ? "Room" : [project, about.harnessName(tab.harnessId)].filter((part) => part !== "").join(" · "),
      harnessId: tab.harnessId,
      room: tab.roomId !== undefined,
      pinned: tab.pinned === true,
      current: index === state.active,
      mark: tab.roomId ? "room" : asking ? "asking" : isWorking(status) ? "working" : "idle",
      word: asking ? "Needs you" : isWorking(status) ? null : tab.unread ? "Finished" : draft ? "Draft" : null,
      label: said ? `${title} · ${said}` : title,
    };
  });
}
