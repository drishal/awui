import type { ChatItem, ChatSnapshot } from "../../../src/shared/protocol.js";
import { ROTATION_OFF_KEY, ROTATION_PERCENT, chatRotation, rotationHint, rotationSupported, rotationText } from "../../../src/web/rotation.js";
import { lastActivity as activity } from "../../../src/web/cold-resume.js";
import type { Fn, GoldenModule } from "./types.js";

const caps = { supportsHandoff: true } as ChatSnapshot["capabilities"];
const chat = {
  capabilities: caps, sessionId: "fake:1", context: { tokens: 900, window: 1000, percent: 90 }, status: "idle" as const,
  items: [{ kind: "user" as const, id: "u", text: "hi", at: 1_000 }],
};
const items: ChatItem[] = [
  { kind: "user", id: "u", text: "old", at: 100 },
  { kind: "tool", id: "t", name: "bash", args: "", status: "done", category: "command", output: "", summary: "", truncated: false, paths: [], at: 200, endedAt: 400 },
  { kind: "assistant", id: "a", text: "answer", thinking: "", streaming: false, at: 300, endedAt: 500 },
];


export const golden: GoldenModule = {
  name: "rotation",
  fns: {
    rotationHint: rotationHint,
    rotationText: rotationText,
    rotationSupported: rotationSupported,
    chatRotation: ((value: typeof chat, opts: { off?: boolean; now?: number }) => chatRotation(value, opts)) as Fn,
    lastActivity: activity,
    constants: () => ({ percent: ROTATION_PERCENT, offKey: ROTATION_OFF_KEY }),
  },
  cases: [
    ...[80, 79, 94.4, 94.5, 100, null, Number.NaN, Infinity].map((percent): [string, unknown[]] => ["rotationHint", [{ percent, supported: true, busy: false }]]),
    ["rotationHint", [{ percent: 90, supported: true, busy: true }]],
    ["rotationHint", [{ percent: 90, supported: false, busy: false }]],
    ["rotationHint", [{ percent: 90, supported: true, busy: false, off: true }]],
    ["rotationHint", [{ percent: 90, supported: true, busy: false, off: false, since: 1000, now: 1500 }]],
    ["rotationHint", [{ percent: 90, supported: true, busy: false, since: 1000, now: 500 }]],
    ["rotationHint", [{ percent: 90, supported: true, busy: false, since: null, now: 500 }]],
    ["rotationText", [{ percent: 82, ageMs: null }]],
    ["rotationSupported", [chat]],
    ["rotationSupported", [{ ...chat, sessionId: null }]],
    ["rotationSupported", [{ ...chat, capabilities: { ...caps, supportsHandoff: false } }]],
    ["chatRotation", [chat, { now: 1500 }]],
    ["chatRotation", [{ ...chat, sessionId: null }, { now: 1500 }]],
    ["chatRotation", [{ ...chat, status: "running" }, { now: 1500 }]],
    ["chatRotation", [{ ...chat, status: "error" }, { now: 1500 }]],
    ["chatRotation", [{ ...chat, context: null }, { now: 1500 }]],
    ["chatRotation", [chat, { off: true, now: 1500 }]],
    ["chatRotation", [chat, { now: 500 }]],
    ["lastActivity", [items]],
    ["lastActivity", [[...items, { kind: "notice", id: "n", level: "info", text: "later" }]]],
    ["lastActivity", [[...items, { kind: "notice", id: "n", level: "info", text: "later", at: 900 }]]],
    ["lastActivity", [[]]],
    ["constants", []],
  ],
};
