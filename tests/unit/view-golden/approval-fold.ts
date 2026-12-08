import type { InteractionAnswer, InteractionRequest } from "../../../src/shared/protocol.js";
import { foldRequest } from "../../../src/web/approval-fold.js";
import type { Fn, GoldenModule } from "./types.js";

const request = (kind: InteractionRequest["kind"], title: string, id = "r1"): InteractionRequest => ({ id, kind, title, createdAt: 0 });
const cases: Array<[string, unknown[]]> = [];
for (const [req, answer] of [
  [request("confirm", "Allow tool: read\nfile.txt"), { kind: "confirm", confirmed: true }],
  [request("confirm", "Allow tool: read\nfile.txt"), { kind: "confirm", confirmed: false }],
  [request("confirm", "Allow tool: read\nfile.txt"), { kind: "cancel" }],
  [request("select", "Run it?", "r2"), { kind: "select", value: "Deny" }],
  [request("select", "Run it?", "r2"), { kind: "select", value: "Approve" }],
  [request("select", "Run it?", "r2"), { kind: "select", value: "Blue" }],
  [request("select", "Run it?", "r2"), { kind: "select", value: "DENY" }],
  [request("select", "Run it?", "r2"), { kind: "select", value: "approve" }],
  [request("select", "Run it?", "r2"), { kind: "select", value: "Approve later" }],
  [request("select", "Run it?", "r2"), { kind: "select", value: "x".repeat(50) }],
  [request("select", "Run it?", "r2"), { kind: "select", value: "x".repeat(39) + "😀" + "y" }],
  [request("form", "Complete it"), { kind: "form", data: { a: "yes", b: 1 } }],
  [request("editor", "Edit this"), { kind: "editor", value: "text" }],
  [request("input", "Answer this"), { kind: "input", value: "text" }],
  [request("editor", "  \nnext"), { kind: "editor", value: "" }],
  [request("input", ""), { kind: "input", value: "" }],
  [request("input", "x".repeat(100)), { kind: "input", value: "yes" }],
  [request("input", "x".repeat(79) + "😀" + "tail"), { kind: "input", value: "yes" }],
  [request("input", "\ufeffHello\ufeff"), { kind: "input", value: "yes" }],
] as Array<[InteractionRequest, InteractionAnswer]>) cases.push(["foldRequest", [req, answer]]);
export const golden: GoldenModule = { name: "approval-fold", fns: { foldRequest } as unknown as Record<string, Fn>, cases };
