// Linked-computer terminals in the panel: which computers a "New terminal on…"
// menu may name. The answer comes from GET /api/computers, and only a computer that
// granted this one full control (its outbound grant includes `term.open`) and is online
// can host a terminal here. The inbound grant says what it may do on this computer and
// is never consulted. Pure, so the panel stays layout and this stays testable.
import type { Computer } from "./api.js";

/** One linked computer the panel can open a terminal on. */
export interface ComputerTerminalTarget {
  id: string;
  name: string;
}

/** The linked computers this panel's "New terminal on…" menu can offer, in server order. */
export function computerTerminals(payload: unknown): ComputerTerminalTarget[] {
  if (typeof payload !== "object" || payload === null) return [];
  const rows = (payload as { computers?: unknown }).computers;
  if (!Array.isArray(rows)) return [];
  const targets: ComputerTerminalTarget[] = [];
  for (const entry of rows) {
    if (typeof entry !== "object" || entry === null) continue;
    const computer = entry as Partial<Computer>;
    if (typeof computer.id !== "string" || computer.id.length === 0 || computer.id.length > 64) continue;
    if (typeof computer.name !== "string" || computer.name.trim().length === 0 || computer.name.length > 128) continue;
    if (computer.state !== "online" || computer.paused === true) continue;
    // A missing outbound grant is not permission: only the target's full control opens a PTY.
    if (computer.outboundGrant?.level !== "full_control") continue;
    targets.push({ id: computer.id, name: computer.nickname?.trim() || computer.name });
  }
  return targets;
}

/** One stable id for a linked open. `crypto.randomUUID` needs a secure context, so a
 *  plain-HTTP LAN page falls back to random bytes in the same accepted alphabet. */
export function openRequestId(): string {
  const uuid = globalThis.crypto?.randomUUID?.();
  if (uuid !== undefined) return uuid;
  const bytes = new Uint8Array(16);
  if (globalThis.crypto?.getRandomValues !== undefined) globalThis.crypto.getRandomValues(bytes);
  else for (let index = 0; index < bytes.length; index += 1) bytes[index] = Math.floor(Math.random() * 256);
  return Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");
}
