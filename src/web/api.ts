import { IDEMPOTENCY_KEY_HEADER, type VoiceTranscript } from "../shared/protocol.js";

export class ApiError extends Error {
  constructor(
    readonly status: number,
    readonly code: string,
    message: string,
  ) {
    super(message);
  }
}

const unauthorizedListeners = new Set<() => void>();
export function onUnauthorized(listener: () => void): () => void {
  unauthorizedListeners.add(listener);
  return () => unauthorizedListeners.delete(listener);
}

/** The methods that have an effect: only these carry an idempotency key. */
const MUTATING = new Set(["POST", "PUT", "PATCH", "DELETE"]);

/**
 * A key for one logical mutating call, for a caller that may retry it: the server replays the
 * first answer instead of running the request twice (server/idempotency.ts). `crypto.randomUUID`
 * is missing on plain-HTTP LAN pages, where the fallback is still unique.
 */
export function idempotencyKey(): string {
  const uuid = globalThis.crypto?.randomUUID?.();
  return uuid ?? `k${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 12)}`;
}

export interface ApiInit {
  method?: string;
  body?: unknown;
  /** Send this key again to retry the same call; a fresh one is minted when it is absent. */
  idempotencyKey?: string;
  /** Cancels a mutating call still on the wire (a long one the person can Stop); reads are shared and never cancelled. */
  signal?: AbortSignal;
}

/** What one fetch answered, as text: shared by the callers of one read, each parsing its own copy. */
interface Answer {
  ok: boolean;
  status: number;
  statusText: string;
  text: string;
}

/**
 * Reads still on the wire, by path. A page asks for the same thing from several places at once (the
 * sidebar, a panel, and the shell each want the session list as it opens), and each used to cost the server
 * and the network a full answer. A repeat that arrives while the first is out joins it. Any change clears the
 * list, at its start and its end, so a read made after a change never takes an answer that began before it.
 */
const reading = new Map<string, Promise<Answer>>();

/**
 * A live change makes any read still on the wire stale: a caller that asks now must not join an
 * answer that began before the change (the sidebar's list did, and drew the state from before a
 * chat started). The next read starts its own fetch; one already joined still resolves.
 */
export function invalidateReads(prefix: string): void {
  for (const path of [...reading.keys()]) if (path.startsWith(prefix)) reading.delete(path);
}

async function send(path: string, method: string, headers: Record<string, string>, body: BodyInit | null, signal?: AbortSignal): Promise<Answer> {
  let res: Response;
  try {
    res = await fetch(path, { method, headers, body, credentials: "same-origin", cache: "no-store", signal });
  } catch {
    if (signal?.aborted) throw new ApiError(0, "aborted", "Stopped");
    throw new ApiError(0, "network", "Cannot reach the server");
  }
  return { ok: res.ok, status: res.status, statusText: res.statusText, text: await res.text().catch(() => "") };
}

export async function api<T>(path: string, init: ApiInit = {}): Promise<T> {
  const method = init.method ?? (init.body === undefined ? "GET" : "POST");
  // Every mutating call carries a key, so a repeat of this exact request (its answer lost on
  // the way back) is recognised instead of applied twice.
  const key = MUTATING.has(method) ? (init.idempotencyKey ?? idempotencyKey()) : null;
  const headers: Record<string, string> = {};
  if (init.body !== undefined) headers["content-type"] = "application/json";
  if (key !== null) headers[IDEMPOTENCY_KEY_HEADER] = key;
  const body = init.body === undefined ? null : JSON.stringify(init.body);
  let answer: Answer;
  if (method === "GET" && body === null) {
    let pending = reading.get(path);
    if (!pending) {
      pending = send(path, method, headers, body);
      reading.set(path, pending);
      const mine = pending;
      const done = () => {
        if (reading.get(path) === mine) reading.delete(path);
      };
      mine.then(done, done);
    }
    answer = await pending;
  } else {
    if (key !== null) reading.clear();
    try {
      answer = await send(path, method, headers, body, init.signal);
    } finally {
      if (key !== null) reading.clear();
    }
  }
  return decodeAnswer<T>(path, answer);
}

function decodeAnswer<T>(path: string, answer: Answer): T {
  if (!answer.ok) {
    let data: { error?: string; code?: string } = {};
    try {
      data = JSON.parse(answer.text) as typeof data;
    } catch {
      // non-JSON error body
    }
    if (answer.status === 401 && path !== "/api/login") for (const l of unauthorizedListeners) l();
    throw new ApiError(answer.status, data.code ?? `http_${answer.status}`, data.error ?? answer.statusText);
  }
  return JSON.parse(answer.text) as T;
}

export async function transcribeAudio(audio: Blob, durationMs: number, signal: AbortSignal): Promise<VoiceTranscript> {
  const query = new URLSearchParams({ mime: audio.type, durationMs: String(durationMs) });
  const path = `/api/voice/transcribe?${query}`;
  return decodeAnswer(path, await send(path, "POST", { "content-type": audio.type }, audio, signal));
}

export function errorText(error: unknown): string {
  if (error instanceof ApiError) return error.message;
  if (error instanceof Error) return error.message;
  return String(error);
}
/* ---- linked computers (crates/awui-http/src/computers) ---------------------
   The owner routes' shapes, as the server's camelCase wire spells them. The
   level and ceiling are the grant table's own snake_case/kebab-case enums. */

export type ComputerLevel = "not_allowed" | "see_sessions" | "run_agents" | "full_control";
export type ComputerState = "online" | "offline" | "paused" | "identity_changed";

export interface ComputerGrant {
  level: ComputerLevel;
  folders: string[];
  harnesses: string[];
  ceiling: "read_only" | "auto_edit" | "full_access" | null;
  maxTasks: number | null;
  askFirst: boolean;
}

export interface Computer {
  id: string;
  name: string;
  nickname: string | null;
  state: ComputerState;
  /** What that computer may do on this one. */
  grant: ComputerGrant;
  /** What this computer may do on that one (its grant to us); absence is not allowed. */
  outboundGrant: ComputerGrant;
  /** The level that computer allows this one, before the limit below; null while it has not said. */
  outboundOffer?: ComputerLevel | null;
  /** The most this computer may do there, set here; null uses everything that computer allows. */
  outboundLimit?: ComputerLevel | null;
  paused: boolean;
  createdAt: number;
  lastSeen: number | null;
  addresses?: string[];
}

export interface SelfComputer {
  name: string;
  enabled: boolean;
  reachableOn: string | null;
  port: number;
  fingerprint: string;
  address: string | null;
}

export interface NearbyComputer {
  name: string;
  fingerprint: string;
  address: string;
}

export interface PairingResponse {
  code: string;
  expiresAt: number;
}

export interface ComputersResponse {
  self: SelfComputer;
  computers: Computer[];
  pairing: { expiresAt: number } | null;
  pending: Array<{ id: number; name: string; fingerprint: string; expiresAt: number; words?: string[] }>;
  approvals: Array<{ id: string; computer?: string; capability?: string; method?: string; summary?: string; expiresAt?: number }>;
}
