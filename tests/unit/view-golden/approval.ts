import type { InteractionRequest } from "../../../src/shared/protocol.js";
import { approvalAnswers, approvalTimeoutReason, isApproval, isDenial } from "../../../src/shared/approval.js";
import type { GoldenModule } from "./types.js";

const request = (kind: InteractionRequest["kind"], extra: Partial<InteractionRequest> = {}): InteractionRequest => ({ id: "r", kind, title: "Allow?", createdAt: 0, ...extra });
const requests = [
  request("confirm"),
  request("confirm", { options: ["Other"] }),
  request("select", { options: ["Approve", "Deny"] }),
  request("select", { options: ["DENY", "Approve"] }),
  request("select", { options: ["Approve", "Approve"] }),
  request("select", { options: ["Approve", "Deny", "Later"] }),
  request("select", { options: ["Allow once", "Deny"] }),
  request("select"),
  request("input"),
  request("editor"),
];
const cases: Array<[string, unknown[]]> = [];
for (const value of requests) {
  cases.push(["isApproval", [value]], ["approvalAnswers", [value]], ["approvalTimeoutReason", [value]]);
  for (const answer of [
    { kind: "confirm", confirmed: true }, { kind: "confirm", confirmed: false },
    { kind: "select", value: "Approve" }, { kind: "select", value: "DENY" }, { kind: "select", value: "deny" },
    { kind: "cancel" }, { kind: "input", value: "Deny" },
  ]) cases.push(["isDenial", [value, answer]]);
}
for (const minutes of [0, 0.5, 1, 9, 10]) cases.push(["approvalTimeoutReason", [{ ...requests[0], createdAt: 0, expiresAt: minutes * 60_000 }]]);
cases.push(["approvalTimeoutReason", [{ ...requests[0], expiresAt: 60_000, createdAt: 120_000 }]]);
export const golden: GoldenModule = { name: "approval", fns: { isApproval, approvalAnswers, approvalTimeoutReason, isDenial }, cases };
