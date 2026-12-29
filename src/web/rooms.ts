// Board's HTTP surface, as the browser uses it: bot profiles, rooms and their
// members, the message/stop/answer/queue actions, and older history. Routes
// answer with the wire types from protocol.ts; a failure is an ApiError the
// caller shows as a banner rather than a thrown React error.
import { useCallback, useEffect, useRef, useState } from "react";
import { ApiError, api } from "./api.js";
import type { AboutYou, AgentDelegation, BotMemory, BotProfile, BotRevision, InteractionAnswer, MemoryChange, MemoryRowOp, RoomInfo, RoomRecord, RoomSnapshot, RoomSummary, RoomTurnView, Routine, RowOpResult } from "../shared/protocol.js";
import { BOARD_HISTORY_PAGE } from "../shared/protocol.js";
import { mergeRoomOverview } from "../shared/overview-events.js";
import { useOverviewStream } from "./overview-stream.js";
import type { StarterTeamIo } from "./starter-team.js";

export interface RoomMessageBody {
  text: string;
  /** Membership ids, in the order the composer resolved them; empty addresses the lead. */
  mentions: string[];
  /** Idempotency key: a retried POST must not post the message twice. */
  clientId: string;
}

export interface RoomMessageResult {
  turn: RoomTurnView;
  queued: RoomTurnView[];
}

const enc = encodeURIComponent;

export function newClientId(): string {
  const uuid = globalThis.crypto?.randomUUID?.();
  return uuid ?? `c-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 10)}`;
}

export function fetchBots(): Promise<BotProfile[]> {
  return api<BotProfile[]>("/api/bots");
}

export function createBot(body: {
  name: string;
  harnessId: string;
  model?: string | null;
  thinkingLevel?: string | null;
  instructions?: string;
  role?: string;
  accent?: string | null;
  permissionMode?: string | null;
  memoryEnabled?: boolean;
  autoAcceptWorklog?: boolean;
  tone?: BotProfile["tone"];
  preferredBotIds?: string[];
} & AgentDelegation): Promise<BotProfile> {
  return api<BotProfile>("/api/bots", { method: "POST", body });
}

export function patchBot(id: string, patch: Partial<Pick<BotProfile, "name" | "model" | "thinkingLevel" | "instructions" | "role" | "accent" | "permissionMode" | "memoryEnabled" | "autoAcceptWorklog" | "tone" | "preferredBotIds" | keyof AgentDelegation>> & { baseRevision?: number }): Promise<BotProfile> {
  return api<BotProfile>(`/api/bots/${enc(id)}`, { method: "PATCH", body: patch });
}

/** A bot's earlier versions, newest first. */
export function botRevisions(id: string): Promise<BotRevision[]> {
  return api<BotRevision[]>(`/api/bots/${enc(id)}/revisions`);
}

/** Put an earlier version back as a new revision; `baseRevision` is the one the editor shows. */
export function restoreBotRevision(id: string, revision: number, baseRevision: number): Promise<BotProfile> {
  return api<BotProfile>(`/api/bots/${enc(id)}/revisions/${revision}/restore`, { method: "POST", body: { baseRevision } });
}

export function deleteBot(id: string): Promise<unknown> {
  return api<unknown>(`/api/bots/${enc(id)}`, { method: "DELETE" });
}

export function fetchBotMemory(id: string): Promise<BotMemory> {
  return api<BotMemory>(`/api/bots/${enc(id)}/memory`);
}

export function saveBotMemory(id: string, memory: BotMemory): Promise<BotMemory> {
  return api<BotMemory>(`/api/bots/${enc(id)}/memory`, { method: "PUT", body: memory });
}

export function applyMemoryRow(id: string, op: MemoryRowOp): Promise<RowOpResult> {
  return api<RowOpResult>(`/api/bots/${enc(id)}/memory/rows`, { method: "POST", body: op });
}

export function fetchMemoryChanges(id: string): Promise<{ changes: MemoryChange[] }> {
  return api<{ changes: MemoryChange[] }>(`/api/bots/${enc(id)}/memory/changes`);
}

export function undoMemoryChange(id: string, changeId: string): Promise<BotMemory> {
  return api<BotMemory>(`/api/bots/${enc(id)}/memory/changes/${enc(changeId)}/undo`, { method: "POST" });
}

/** No UI calls this yet: the route takes { residentName } and reads the notes server-side. */
export function importResidentNotes(id: string, residentName: string): Promise<{ added: number; skipped: string[]; noteCount: number }> {
  return api<{ added: number; skipped: string[]; noteCount: number }>(`/api/bots/${enc(id)}/memory/import`, { method: "POST", body: { residentName } });
}

export function fetchAboutYou(): Promise<AboutYou> {
  return api<AboutYou>("/api/bot-memory/about");
}

export function saveAboutYou(about: AboutYou): Promise<AboutYou> {
  return api<AboutYou>("/api/bot-memory/about", { method: "PUT", body: about });
}

export function fetchRooms(): Promise<RoomSummary[]> {
  return api<RoomSummary[]>("/api/rooms");
}

/** One room as the server holds it now: its members, their ranks, and its lead. */
export function fetchRoom(roomId: string): Promise<RoomSnapshot> {
  return api<RoomSnapshot>(`/api/rooms/${enc(roomId)}`);
}

/**
 * The writes taking a starter team back (starter-team.ts), through this module's own routes: the room's members,
 * a bot's delete, and the room's archive — Board has no room delete route.
 */
export function starterTeamIo(): StarterTeamIo {
  return {
    roomMembers: async (roomId) => (await fetchRoom(roomId)).room.members.map((member) => ({ id: member.id, botId: member.botId })),
    removeMember: (roomId, memberId) => removeMember(roomId, memberId),
    archiveRoom: (roomId) => patchRoom(roomId, { archived: true }),
    deleteBot: (botId) => deleteBot(botId),
  };
}

export interface RoomCreateBody {
  name: string;
  topic?: string | null;
  workspaceId: string;
  members: Array<{ botId: string; handle?: string; rank?: number; canLead?: boolean; consultable?: boolean; consultants?: string[] }>;
  leadBotId?: string;
}

export function createRoom(body: RoomCreateBody): Promise<RoomSnapshot> {
  return api<RoomSnapshot>("/api/rooms", { method: "POST", body });
}

export interface RoomPatch {
  name?: string;
  topic?: string | null;
  archived?: boolean;
  leadMemberId?: string;
  /** The room's caps by name; a dollar cap is nullable, and null clears it. */
  budgets?: Record<string, number | null>;
}

export function patchRoom(id: string, patch: RoomPatch): Promise<RoomInfo> {
  return api<RoomInfo>(`/api/rooms/${enc(id)}`, { method: "PATCH", body: patch });
}

export function addMember(
  roomId: string,
  body: { botId: string; handle: string; rank?: number; canLead?: boolean; consultable?: boolean; consultants?: string[] },
): Promise<RoomInfo> {
  return api<RoomInfo>(`/api/rooms/${enc(roomId)}/members`, { method: "POST", body });
}

export function patchMember(
  roomId: string,
  memberId: string,
  patch: { handle?: string; rank?: number; canLead?: boolean; consultable?: boolean; consultants?: string[]; enabled?: boolean },
): Promise<RoomInfo> {
  return api<RoomInfo>(`/api/rooms/${enc(roomId)}/members/${enc(memberId)}`, { method: "PATCH", body: patch });
}

export function removeMember(roomId: string, memberId: string): Promise<RoomInfo> {
  return api<RoomInfo>(`/api/rooms/${enc(roomId)}/members/${enc(memberId)}`, { method: "DELETE" });
}

export function resetMember(roomId: string, memberId: string): Promise<RoomInfo> {
  return api<RoomInfo>(`/api/rooms/${enc(roomId)}/members/${enc(memberId)}/reset`, { method: "POST", body: {} });
}

export function sendRoomMessage(roomId: string, body: RoomMessageBody): Promise<RoomMessageResult> {
  return api<RoomMessageResult>(`/api/rooms/${enc(roomId)}/messages`, { method: "POST", body });
}

export function stopRoom(roomId: string): Promise<unknown> {
  return api<unknown>(`/api/rooms/${enc(roomId)}/stop`, { method: "POST", body: {} });
}

export function cancelQueuedTurn(roomId: string, turnId: string): Promise<{ queued: RoomTurnView[] }> {
  return api<{ queued: RoomTurnView[] }>(`/api/rooms/${enc(roomId)}/queue/${enc(turnId)}`, { method: "DELETE" });
}

export function answerRoomRequest(roomId: string, requestId: string, answer: InteractionAnswer, denialReason?: string): Promise<unknown> {
  return api<unknown>(`/api/rooms/${enc(roomId)}/requests/${enc(requestId)}/answer`, { method: "POST", body: { answer, ...(denialReason ? { denialReason } : {}) } });
}

export function fetchHistory(roomId: string, before: number | null, limit = BOARD_HISTORY_PAGE): Promise<{ records: RoomRecord[] }> {
  const query = new URLSearchParams({ limit: String(limit) });
  if (before !== null) query.set("before", String(before));
  return api<{ records: RoomRecord[] }>(`/api/rooms/${enc(roomId)}/history?${query.toString()}`);
}

/**
 * The export route answers text/markdown with a filename, and the browser
 * sends the sign-in cookie on a plain navigation, so an anchor is enough — no
 * blob, no second parse, and the CSP's object-src is untouched.
 */
export function downloadRoomExport(roomId: string): void {
  const a = document.createElement("a");
  a.href = `/api/rooms/${enc(roomId)}/export`;
  a.download = "";
  a.rel = "noopener";
  document.body.appendChild(a);
  a.click();
  a.remove();
}

export function useRooms(onSignedOut: () => void) {
  const [rooms, setRooms] = useState<RoomSummary[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const request = useRef(0);
  const signedOut = useRef(onSignedOut);
  signedOut.current = onSignedOut;

  const refresh = useCallback(async () => {
    const seq = ++request.current;
    setLoading(true);
    try {
      const list = await fetchRooms();
      if (seq !== request.current) return;
      setRooms(list);
      setError(null);
    } catch (e) {
      if (seq !== request.current) return;
      // A signed-out page is handled by the boot hook; anything else is a list-level error.
      if (e instanceof ApiError && e.status === 401) signedOut.current();
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      if (seq === request.current) setLoading(false);
    }
  }, []);

  useOverviewStream((event) => {
    if (event.type === "snapshot") void refresh();
    else if (event.type === "room") setRooms((current) => mergeRoomOverview(current ?? [], event));
    if (event.type === "room") setError(null);
  });
  useEffect(() => {
    void refresh();
    const onFocus = () => void refresh();
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, [refresh]);

  return { rooms, error, loading, refresh };
}

/** Bot profiles change only when someone edits one, so they are read once and after each edit. */
export function useBots(onSignedOut: () => void) {
  const [bots, setBots] = useState<BotProfile[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const request = useRef(0);
  const signedOut = useRef(onSignedOut);
  signedOut.current = onSignedOut;

  const refresh = useCallback(async () => {
    const seq = ++request.current;
    try {
      const list = await fetchBots();
      if (seq !== request.current) return;
      setBots(list);
      setError(null);
    } catch (e) {
      if (seq !== request.current) return;
      if (e instanceof ApiError && e.status === 401) signedOut.current();
      setError(e instanceof Error ? e.message : String(e));
    }
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  return { bots, error, refresh };
}

export function fetchRoutines(): Promise<Routine[]> {
  return api<{ routines: Routine[] }>("/api/routines").then((body) => body.routines);
}

/** Routines change only when someone edits one, so they are read once and after each edit. */
export function useRoutines(onSignedOut: () => void) {
  const [routines, setRoutines] = useState<Routine[] | null>(null);
  const request = useRef(0);
  const signedOut = useRef(onSignedOut);
  signedOut.current = onSignedOut;

  const refresh = useCallback(async () => {
    const seq = ++request.current;
    try {
      const list = await fetchRoutines();
      if (seq !== request.current) return;
      setRoutines(list);
    } catch (e) {
      if (seq !== request.current) return;
      if (e instanceof ApiError && e.status === 401) signedOut.current();
    }
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  return { routines, refresh };
}
