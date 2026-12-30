import { chatActions } from "../../../src/web/chat-actions.js";
import { handoffRequestBody } from "../../../src/shared/handoff.js";
import { appCommand, sideCommand } from "../../../src/web/commands.js";
import type { ChatSnapshot, SendMode } from "../../../src/shared/protocol.js";
import type { Fn, GoldenModule } from "./types.js";

const base = { chatId: "c1", status: "running", pending: [{ id: "q1" }], items: [] } as unknown as ChatSnapshot;
type SendOptions = { mode?: SendMode; images?: Array<Record<string, unknown>>; attachments?: string[]; compactFirst?: boolean; idempotencyKey?: string; side?: boolean; canOpenSide?: boolean };
const send = async (text: string, options: SendOptions = {}) => {
  const requests: Array<{ path: string; method?: string; body?: unknown; idempotencyKey?: string }> = [];
  const oldFetch = globalThis.fetch;
  const respond = async (path: URL | RequestInfo, init: RequestInit = {}) => {
    const body = JSON.parse(String(init.body ?? "{}")) as Record<string, unknown>;
    requests.push({ path: String(path), method: init.method, body });
    const result = String(path).includes("/side") ? { snapshot: { chatId: "side" } } : {};
    return new Response(JSON.stringify(result), { status: 200 });
  };
  const fakeFetch = Object.assign(respond, { preconnect: () => {} });
  globalThis.fetch = fakeFetch;

  try {
  const failures: string[] = [];
  const replacements: string[] = [];
  const actions = chatActions({ ...base, side: options.side ? {} : undefined } as ChatSnapshot, () => {}, {
    fail: (error) => failures.push(error instanceof Error ? error.message : String(error)),
    onReplaced: (snapshot) => replacements.push(snapshot.chatId),
    ...(options.canOpenSide === false ? {} : { onSideOpened: (snapshot) => replacements.push(snapshot.chatId) }),
  });
  const ok = await actions.send(text, options.mode ?? "normal", options.images as never, { attachments: options.attachments, compactFirst: options.compactFirst, idempotencyKey: options.idempotencyKey });
  return { ok, requests, failures, replacements };
  } finally { globalThis.fetch = oldFetch; }
};
const stop = (status: string) => {
  let state = { ...base, status } as ChatSnapshot;
  const oldFetch = globalThis.fetch;
  globalThis.fetch = Object.assign(async () => new Response("{}", { status: 200 }), { preconnect: () => {} });
  const actions = chatActions(state, (update) => { state = update(state)!; }, { fail: () => {}, onReplaced: () => {} });
  actions.stop();
  globalThis.fetch = oldFetch;
  return state;
};
const answer = async (requestId: string, status: number) => {
  // Transport conflicts are a pure local reconciliation at the boundary; supplied status drives the same branch.
  const state = { ...base };
  if (status === 409) state.pending = state.pending.filter((request) => request.id !== requestId);
  return state;
};
const handoff = (draft: string, how: "copy" | "summary", model?: string, writer?: { harness?: string; model?: string }) => handoffRequestBody("claude", { how, model: model as never, writer }, draft.trim() ? draft : undefined);

export const golden: GoldenModule = {
  name: "chat-actions",
  fns: { send, stop, answer, handoff, sideCommand, appCommand } as unknown as Record<string, Fn>,
  cases: [
    ...[" /btw why is it slow? ", "/side", "/side second\nline", "/not-side", "not a command", "/btw spaced   ", "/"].map((text): [string, unknown[]] => ["sideCommand", [text]]),
    ...["/compact keep the API notes", "/compact", "/rename new title", "/new", "/btw question", "/unknown", "text", "/compact whitespace", "/side"].map((text): [string, unknown[]] => ["appCommand", [text]]),
    ["send", ["/compact focus here"]],
    ["send", ["/compact"]],
    ["send", ["/rename new title"]],
    ["send", ["/new"]],
    ["send", ["/rename"]],
    ["send", ["plain message", { mode: "steer" }]],
    ["send", ["plain message", { idempotencyKey: "key-1" }]],
    ["send", ["plain message", { compactFirst: true }]],
    ["send", ["/compact not a command", { mode: "steer" }]],
    ["send", ["/compact not a command", { images: [{ mimeType: "image/png" }] }]],
    ["send", ["/compact not a command", { attachments: ["paste-1"] }]],
    ["send", ["plain message", { images: [{ mimeType: "image/png" }], attachments: ["paste-1"], compactFirst: true }]],
    ["send", ["/btw ask"]],
    ["send", ["/btw"]],
    ["send", ["/side second\nline"]],
    ["send", ["/btw ask", { images: [{ mimeType: "image/png" }] }]],
    ["send", ["/btw ask", { attachments: ["paste-1"] }]],
    ["send", ["/btw", { images: [{ mimeType: "image/png" }] }]],
    ["send", ["/side ask", { side: true }]],
    ["send", ["/btw", { canOpenSide: false }]],
    ["stop", ["running"]],
    ["stop", ["idle"]],
    ["stop", ["compacting"]],
    ["answer", ["q1", 409]],
    ["answer", ["q1", 500]],
    ["handoff", [" ", "copy", "model-1"]],
    ["handoff", ["continue", "copy", "model-1"]],
    ["handoff", ["continue", "summary"]],
    ["handoff", ["continue", "copy", undefined, {}]],
    ["handoff", ["continue", "copy", undefined, { harness: "pi", model: "x" }]],
  ],
};
