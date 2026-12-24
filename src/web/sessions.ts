// The sidebar's session list: full fetched rows, with immediate live metadata
// for the chat states driving background tab and needs-you indicators.
import { useCallback, useEffect, useRef, useState } from "react";
import type { Bootstrap, OverviewEvent, SessionMarkState, SessionsOverview, WorkspaceInfo } from "../shared/protocol.js";
import { api, errorText, invalidateReads } from "./api.js";
import type { ChatState } from "./chat-state.js";
import { useOverviewStream } from "./overview-stream.js";
import { mergeSessionOverview } from "../shared/overview-events.js";
import { useLatestCallback } from "./hooks.js";
import { startAlignedTimer } from "./aligned-clock.js";

/** How often the session list refreshes while a herdr pane reports work. */
const HERDR_POLL_MS = 3000;

/** The fields a settle refresh reads for a chat; a tab switch to a chat whose values are unchanged refreshes nothing. */
export function settleKeyOf(chat: { chatId: string; status: string; title: string; sessionId: string | null } | null): string {
  return chat ? `${chat.chatId}:${chat.status === "idle" ? "idle" : "busy"}:${chat.title}:${chat.sessionId}` : "";
}

/** Whether this chat's settle key changed since the last refresh it caused; records the new key when it did. */
export function settleChanged(seen: Map<string, string>, chatId: string, key: string): boolean {
  if (!key || seen.get(chatId) === key) return false;
  seen.set(chatId, key);
  return true;
}

/** The App shares one event stream: its callback ref updates this overview and useRooms' summary list. */
export function useSessions({ boot, workspace, chat }: { boot: Bootstrap | null; workspace: WorkspaceInfo | null; chat: ChatState | null }) {
  const [overview, setOverview] = useState<SessionsOverview>({ workspaces: [], sessions: [], errors: [] });
  const [sessionsError, setSessionsError] = useState<string | null>(null);
  const [sessionsLoading, setSessionsLoading] = useState(false);
  // True once the first list has arrived: before it the overview is empty, not "nothing is asking".
  const [sessionsLoaded, setSessionsLoaded] = useState(false);
  // Every harness, every project; the sidebar filters by harness and groups by project.
  const sessionsRequest = useRef(0);
  // Every applied stream delta counts: a list fetched while one arrived is already behind it,
  // and applying that snapshot would erase a row's new status, title, or waiting request.
  const streamVersion = useRef(0);
  const refreshSessions = useCallback(async () => {
    if (!boot) return;
    const seq = ++sessionsRequest.current;
    const seen = streamVersion.current;
    setSessionsLoading(true);
    try {
      // Passing the current project also re-registers it after a server restart.
      const next = await api<SessionsOverview>(`/api/sessions${workspace ? `?path=${encodeURIComponent(workspace.path)}` : ""}`);
      if (seq !== sessionsRequest.current) return;
      if (streamVersion.current !== seen) {
        // The stream moved while this list was fetched (a chat started, settled, or began
        // asking): ask again rather than replace its newer rows with the older snapshot.
        void refreshSessions();
        return;
      }
      setOverview(next);
      setSessionsLoaded(true);
      setSessionsError(next.errors.length > 0 ? next.errors.join(" · ") : null);
    } catch (e) {
      if (seq === sessionsRequest.current) setSessionsError(errorText(e));
    } finally {
      if (seq === sessionsRequest.current) setSessionsLoading(false);
    }
  }, [boot, workspace]);

  useEffect(() => {
    void refreshSessions();
  }, [refreshSessions]);

  // Refresh the list when a run settles or the title changes. A tab switch back to a chat whose own
  // values did not move refreshes nothing: the map remembers the last key each chat already triggered.
  const settled = useRef(new Map<string, string>());
  const settleKey = settleKeyOf(chat);
  const settleChat = chat?.chatId ?? "";
  const refreshTimer = useRef<number | null>(null);
  const refreshLatest = useLatestCallback(refreshSessions);
  useEffect(() => {
    if (!settleKey || !settleChanged(settled.current, settleChat, settleKey)) return;
    if (refreshTimer.current !== null) window.clearTimeout(refreshTimer.current);
    // Not cancelled when the chat changes: its key counts as refreshed, so nothing would ask for it again.
    refreshTimer.current = window.setTimeout(() => void refreshLatest(), 600);
  }, [settleKey, settleChat, refreshLatest]);
  useEffect(() => () => { if (refreshTimer.current !== null) window.clearTimeout(refreshTimer.current); }, []);

  // The overview stream carries awui's own chats, not herdr's panes: poll while
  // one is working so its sidebar mark follows what herdr reports.
  const herdrBusy = overview.sessions.some((s) => s.herdr?.status === "working" || s.herdr?.status === "blocked");
  useEffect(() => {
    if (!herdrBusy) return;
    return startAlignedTimer(() => void refreshSessions(), HERDR_POLL_MS);
  }, [herdrBusy, refreshSessions]);

  useOverviewStream((event) => {
    streamVersion.current += 1;
    // A list read already on the wire began before this delta: the next refresh must not join it.
    invalidateReads("/api/sessions");
    if (event.type === "snapshot") {
      void refreshSessions();
      return;
    }
    setOverview((current) => {
      const next = mergeSessionOverview(current, event);
      if (next.refresh) void refreshSessions();
      return next.overview;
    });
  });

  /** Show a pin or archive at once; the server's answer replaces it (a later refresh agrees). */
  const markSession = useCallback((sessionId: string, mark: SessionMarkState) => {
    setOverview((o) => ({
      ...o,
      sessions: o.sessions.map((s) => {
        if (s.id !== sessionId) return s;
        // Parked is the server's own mark: a client's pin/archive change leaves it alone.
        const { pinned: _p, archived: _a, settled: _s, snoozedUntil: _z, parked: _parked, ...rest } = s;
        return { ...rest, ...mark, ...(s.parked ? { parked: true } : {}) };
      }),
    }));
  }, []);

  /** Show a hand-made order at once; an in-flight older read must not remove it. */
  const orderSessions = useCallback((key: string, ids: string[]) => {
    sessionsRequest.current += 1;
    setOverview((o) => ({ ...o, orders: { ...o.orders, [key]: ids } }));
  }, []);

  return { overview, sessionsError, sessionsLoading, sessionsLoaded, refreshSessions, markSession, orderSessions };
}
