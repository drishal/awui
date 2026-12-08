import { advertisesTermOpen, peerTerminals } from "../../../src/web/terminal-peers.js";
import type { Fn, GoldenModule } from "./types.js";

const payload = {
  enabled: true,
  peers: [
    { name: "lab-vm-3", caps: ["discover", "term.open"] },
    { name: "reader", caps: ["discover"] },
    { name: "writer", caps: { allow: ["discover"], ask: ["term.open"] } },
    { name: "mapped", caps: { "term.open": "ask" } },
    { name: "denied", caps: { "term.open": "deny" } },
    { name: "" },
    { no: "name" },
  ],
};
const exact = payload;
const meshOff = { enabled: false, peers: [] };
const empty = {};
const long65 = { peers: [{ name: "x".repeat(65), caps: ["term.open"] }] };
const long64 = { peers: [{ name: "x".repeat(64), caps: ["term.open"] }] };
const emoji = { peers: [{ name: "🦀".repeat(40), caps: ["term.open"] }] };
const noCaps = { peers: [{ name: "a" }, { name: "b", caps: null }, { name: "c", caps: "term.open" }] };

export const golden: GoldenModule = {
  name: "terminal-peers",
  fns: { peerTerminals: peerTerminals, advertisesTermOpen: advertisesTermOpen } as unknown as Record<string, Fn>,
  cases: [
    ["peerTerminals", [exact]],
    ["peerTerminals", [meshOff]],
    ["peerTerminals", [empty]],
    ["peerTerminals", [null]],
    ["peerTerminals", [undefined]],
    ["peerTerminals", [{ peers: "all" }]],
    ["peerTerminals", [long65]],
    ["peerTerminals", [long64]],
    ["peerTerminals", [emoji]],
    ["peerTerminals", [noCaps]],
    ...[["term.open"], ["discover"], { allow: ["term.open"] }, { ask: ["term.open"] }, { allow: [], ask: [] }, { "term.open": "ask" }, { "term.open": "deny" }, { "term.open": "allow" }, "term.open", null, 42, { other: ["term.open"] }].map((caps): [string, unknown[]] => ["advertisesTermOpen", [caps]]),
  ],
};
