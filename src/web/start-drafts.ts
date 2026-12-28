// The words of chats nobody has sent yet, by the key of the draft tab that holds them. An unsent new chat exists
// nowhere but in its tab, so its words are kept as the composer's are (browser storage, one entry per tab) and come
// back after a reload; its pictures are kept in memory only, like the composer's. A closed draft's words leave the
// storage but wait in memory until its tab can no longer be reopened.
import type { PendingImage } from "./images.js";
import { load, save } from "./storage.js";

export interface StartDraft {
  text: string;
  images: PendingImage[];
}

const storageKey = (tabKey: string) => `startDraft.${tabKey}`;

/** Whether there is anything here to lose: spaces and line breaks alone are not a draft. */
export function hasDraft(draft: StartDraft | null | undefined): draft is StartDraft {
  return draft !== null && draft !== undefined && (draft.text.trim() !== "" || draft.images.length > 0);
}

/** The longest name a draft takes from its words. */
const TITLE_CHARS = 60;

/** What a draft tab is called: its first words, so two unsent chats can be told apart; "New chat" while it is empty. */
export function draftTitle(draft: StartDraft | null | undefined): string {
  const line = (draft?.text ?? "").split("\n").map((l) => l.replace(/\s+/g, " ").trim()).find((l) => l !== "") ?? "";
  if (line === "") return "New chat";
  const chars = Array.from(line);
  return chars.length <= TITLE_CHARS ? line : `${chars.slice(0, TITLE_CHARS - 1).join("").trimEnd()}…`;
}

export class StartDrafts {
  private readonly held = new Map<string, StartDraft>();

  get(tabKey: string): StartDraft | null {
    const held = this.held.get(tabKey);
    if (held) return held;
    const text = load<unknown>(storageKey(tabKey), "");
    return typeof text === "string" && text !== "" ? { text, images: [] } : null;
  }

  set(tabKey: string, draft: StartDraft): void {
    if (draft.text === "" && draft.images.length === 0) {
      this.drop(tabKey);
      return;
    }
    this.held.set(tabKey, draft);
    save(storageKey(tabKey), draft.text);
  }

  /** Its tab was closed: out of the storage, kept here in case the tab is reopened. */
  park(tabKey: string): void {
    const draft = this.get(tabKey);
    if (draft) this.held.set(tabKey, draft);
    save(storageKey(tabKey), null);
  }

  /** Sent, emptied, or closed for good. */
  drop(tabKey: string): void {
    this.held.delete(tabKey);
    save(storageKey(tabKey), null);
  }
}
