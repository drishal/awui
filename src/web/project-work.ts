// What the Active work cards read besides the chat's own snapshot: the project's comparisons, the chat's second opinions
// and its review comments. One read for whoever draws those cards, the context panel or the status island.
import { useCallback, useEffect, useRef, useState } from "react";
import type { ChatSnapshot, RaceSummary, ReviewThread, SecondOpinion } from "../shared/protocol.js";
import { api, errorText } from "./api.js";

export interface ProjectWork {
  /** Null until its read is back. */
  races: RaceSummary[] | null;
  opinions: SecondOpinion[] | null;
  threads: ReviewThread[] | null;
  error: string | null;
}

const NOTHING: ProjectWork = { races: null, opinions: null, threads: null, error: null };

/**
 * Read for `chat` (null reads nothing), again when a run of it starts or ends, and on the returned `refresh`. An answer
 * replaces the one before it, so what is on screen never blinks out while it is read again.
 */
export function useProjectWork(chat: Pick<ChatSnapshot, "chatId" | "status"> | null): ProjectWork & { refresh: () => void } {
  const chatId = chat?.chatId ?? null;
  const status = chat?.status;
  const [held, setHeld] = useState<{ chatId: string | null; work: ProjectWork }>({ chatId, work: NOTHING });
  const current = useRef(chatId);
  current.current = chatId;
  const refresh = useCallback(() => {
    if (chatId === null) return;
    const put = (part: Partial<ProjectWork>) => {
      if (current.current !== chatId) return;
      setHeld((was) => ({ chatId, work: { ...(was.chatId === chatId ? was.work : NOTHING), ...part } }));
    };
    put({ error: null });
    const failed = (e: unknown) => put({ error: errorText(e) });
    void api<{ opinions: SecondOpinion[] }>(`/api/chats/${chatId}/second-opinion`).then((answer) => put({ opinions: answer.opinions }), failed);
    void api<{ races: RaceSummary[] }>("/api/races").then((answer) => put({ races: answer.races }), failed);
    void api<{ threads: ReviewThread[] }>(`/api/chats/${chatId}/review-threads`).then((answer) => put({ threads: answer.threads }), failed);
  }, [chatId]);
  useEffect(refresh, [refresh, status]);
  return { ...(held.chatId === chatId ? held.work : NOTHING), refresh };
}
