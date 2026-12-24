// The live chat stream: deep links via the URL hash, and the rAF-batched fold
// of stream events into chat state (one state update per animation frame).
import { useEffect, useRef, useState } from "react";
import type { ChatEvent } from "../shared/protocol.js";
import { applyEvents, type ChatState } from "./chat-state.js";
import { ChatStream, type ConnectionState } from "./stream.js";

/** What a chat link's `#chat=` names: a live chat's id, or the stable namespaced session id
 * (`pi:<native>`), which survives the reopen that mints a new chat id (see chat-link.ts). */
export function chatIdFromHash(): string | null {
  if (!window.location.hash.startsWith("#chat=")) return null;
  const key = decodeURIComponent(window.location.hash.slice("#chat=".length));
  return /^[\w.:+-]{1,160}$/.test(key) ? key : null;
}

export function setHash(chatId: string | null): void {
  const next = chatId ? `#chat=${encodeURIComponent(chatId)}` : "";
  if (window.location.hash !== next) history.replaceState(null, "", `${window.location.pathname}${next}`);
}

export const STATUS_LABEL: Record<string, string> = {
  starting: "Starting",
  idle: "Idle",
  running: "Working",
  stopping: "Stopping",
  compacting: "Compacting",
  error: "Error",
  disposed: "Closed",
};

export const CONN_BANNER: Record<ConnectionState, string> = {
  connecting: "Connecting",
  connected: "Connected",
  reconnecting: "Reconnecting",
  disconnected: "Offline — waiting for the connection",
};

/**
 * How the stream's events become one state update: one animation frame while the page is visible,
 * and one bounded timer while it is hidden, so a background tab applies one batch a second (the
 * title's and favicon's counts still update) and its queue stays bounded. Hiding or showing the page
 * applies what waited at once.
 */
export const HIDDEN_FLUSH_MS = 1000;

export interface ChatBatcher {
  push(event: ChatEvent): void;
  /** The page was hidden or shown: apply waiting events now. A frame asked for just before hiding never comes, and would hold every later event. */
  flush(): void;
  /** Cancels the pending timer or frame and drops waiting events. */
  stop(): void;
}

export function createBatcher(apply: (events: ChatEvent[]) => void): ChatBatcher {
  let queue: ChatEvent[] = [];
  let frame: number | null = null;
  let timer: number | null = null;
  const clear = () => {
    if (frame !== null) window.cancelAnimationFrame(frame);
    if (timer !== null) window.clearTimeout(timer);
    frame = null;
    timer = null;
  };
  const flush = () => {
    clear();
    if (queue.length === 0) return;
    const events = queue;
    queue = [];
    apply(events);
  };
  return {
    push(event) {
      queue.push(event);
      if (frame !== null || timer !== null) return;
      if (document.hidden) timer = window.setTimeout(flush, HIDDEN_FLUSH_MS);
      else frame = window.requestAnimationFrame(flush);
    },
    flush,
    stop() {
      clear();
      queue = [];
    },
  };
}

/**
 * Chat state plus its stream: events arrive in bursts and are applied once per
 * animation frame. `onSignedOut` fires when the server reports 401 (the flag
 * itself lives in useBootstrap).
 */
/** `hash`: the chat names the page's URL (the main chat does; the one beside it does not). */
export function useChatStream({ onSignedOut, hash = true }: { onSignedOut: () => void; hash?: boolean }) {
  const [chat, setChat] = useState<ChatState | null>(null);
  // The connection the stream last reported, and for which chat. A chat that has just been named has no report yet, and
  // reads as "connecting" (not the idle "disconnected" a chat-less page has), or the header would flash Offline for a
  // frame on every open and every reload.
  const [report, setReport] = useState<{ chatId: string | null; state: ConnectionState }>({ chatId: null, state: "disconnected" });
  // The caller's closure may be rebuilt per render; the latest one wins.
  const signedOutRef = useRef(onSignedOut);
  signedOutRef.current = onSignedOut;
  const chatId = chat?.chatId ?? null;
  const conn: ConnectionState = report.chatId === chatId ? report.state : chatId ? "connecting" : "disconnected";
  // The snapshot in hand when the stream starts; the stream resumes after it.
  const fromRef = useRef<number | null>(null);
  fromRef.current = chat?.lastEventId ?? null;

  useEffect(() => {
    if (!chatId) {
      setReport({ chatId: null, state: "disconnected" });
      return;
    }
    if (hash) setHash(chatId);
    const batcher = createBatcher((events) => setChat((prev) => (prev && prev.chatId === chatId ? applyEvents(prev, events) : prev)));
    const onVisibility = () => batcher.flush();
    document.addEventListener("visibilitychange", onVisibility);
    const handlers = {
      onEvent: (event: ChatEvent) => batcher.push(event),
      onState: (state: ConnectionState) => setReport({ chatId, state }),
      onGone: (status: number) => {
        if (status === 401) signedOutRef.current();
        else {
          setChat((prev) => (prev && prev.chatId === chatId ? { ...prev, status: "disposed", gone: "This chat was closed" } : prev));
        }
      },
    };
    const stream = new ChatStream(chatId, handlers, fromRef.current);
    stream.start();
    return () => {
      stream.stop();
      document.removeEventListener("visibilitychange", onVisibility);
      batcher.stop();
    };
  }, [chatId]);

  return { chat, setChat, conn };
}
