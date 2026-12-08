import * as mesh from "../../../src/web/mesh.js";
import type { Fn, GoldenModule } from "./types.js";
const approval = { id: "ap_1", peerName: "lab-vm-3", nodeId: "node-1", method: "fs.write", cap: "fs.write", summary: "fs.write into ~/code/app.ts", root: "/home/me/code", createdAt: 0, expiresAt: 300_000 };
const term = { termId: "tt_1", peerName: "lab-vm-3", nodeId: "node-1", cwd: "/srv/proj", cols: 90, rows: 30, createdAt: 0, exited: false, lastSeq: 4 };
export const golden: GoldenModule = {
  name: "mesh",
  fns: { ...mesh, approvalLine: (row: typeof approval, now: number) => mesh.approvalLine(row, now) } as unknown as Record<string, Fn>,
  cases: [
    ...["123456", "224 517", "000000", "1 2 3 4 5 6", "", "12345", "1234567", "12a45b", "123-456", "12\n456", " 123456", "12345 ", "12 345", "１２３４５６", "1 23456 7"].map((sas): [string, unknown[]] => ["sasLabel", [sas]]),
    ...["tls", "ssh", "docker", "other"].map((transport): [string, unknown[]] => ["transportLabel", [transport]]),
    ...["config", "ui", "other"].map((source): [string, unknown[]] => ["sourceLabel", [source]]),
    ...[0, 1, 200, 999, 1000, 59_000, 60_000, 60_001, 300_000, 540_000, 3_600_000, 86_400_000, -1].map((delta): [string, unknown[]] => ["timeLeft", [1_000_000 + delta, 1_000_000]]),
    ...["starting", "running", "stopping", "idle", "compacting", "error", "disposed", "paused", ""].map((state): [string, unknown[]] => ["taskStateLabel", [state]]),
    ["approvalLine", [approval, 0]],
    ["approvalLine", [approval, 300_000]],
    ["approvalLine", [approval, 299_999]],
    ["hostTermLine", [term]],
    ["hostTermLine", [{ ...term, exited: true }]],
    ["hostTermLine", [{ ...term, cols: 0, rows: 0, cwd: "🔐 private" }]],
  ],
};
