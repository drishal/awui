// Associate a queued source with the user prompt that consumes it. The harness queue exposes
// ordered text, not stable IDs. Each accepted local send reserves an ID here. A same-slot edit
// preserves it, a deliberate omission withdraws it, and only one actual delivery can inherit it.
import { randomUUID } from "node:crypto";
import type { QueueState, SendMode } from "../../shared/protocol.js";

export type QueueKind = Extract<SendMode, "steer" | "followUp">;
type State = "pending" | "held" | "departed" | "withdrawn" | "spent";
interface Row { id: string; text: string; kind: QueueKind; state: State }

/** One live Chat's bounded queue history. It is never a second transcript or a changed QueueState wire. */
export class QueueLinks {
  private counter = 0;
  private readonly namespace = randomUUID();
  private readonly rows = new Map<string, Row>();
  private visible: Record<QueueKind, string[]> = { steer: [], followUp: [] };
  private outgoing = new Map<string, string>();

  /** A source starts when the call is accepted, not when a later matching string suggests it. */
  send(text: string, kind: QueueKind): string {
    const id = `${this.namespace}:q${++this.counter}`;
    this.rows.set(id, { id, text, kind, state: "pending" });
    return id;
  }

  /** A queue snapshot moves actual departures. An identical repeat cannot create one. */
  sync(queue: QueueState, repeated = false): void {
    if (repeated) return;
    for (const kind of ["steer", "followUp"] as const) {
      const after = queue[kind === "steer" ? "steering" : "followUp"];
      const before = this.visible[kind];
      const same = before.length === after.length && before.every((id, i) => this.rows.get(id)?.text === after[i]);
      if (same) continue;
      const remaining = [...after];
      const kept: string[] = [];
      for (const id of before) {
        const own = this.rows.get(id)!;
        if (own.state !== "held") continue;
        const at = remaining.indexOf(own.text);
        if (at < 0) own.state = "departed";
        else {
          remaining.splice(at, 1);
          kept.push(own.id);
        }
      }
      this.visible[kind] = [...kept, ...remaining.map((text) => {
        const accepted = [...this.rows.values()].find((row) => row.kind === kind && row.state === "pending" && row.text === text);
        if (accepted) {
          accepted.state = "held";
          return accepted.id;
        }
        const id = `${this.namespace}:external-${++this.counter}`;
        this.rows.set(id, { id, text, kind, state: "held" });
        return id;
      })];
    }
  }

  /** A user's edit preserves identity at that position. The omitted rows are never real deliveries. */
  revise(queue: QueueState): void {
    for (const kind of ["steer", "followUp"] as const) {
      const next = queue[kind === "steer" ? "steering" : "followUp"];
      const before = this.visible[kind];
      const used = new Set<string>();
      this.visible[kind] = next.map((text, index) => {
        const own = before[index] && this.rows.get(before[index]);
        if (own && !used.has(own.id) && (own.state === "held" || own.state === "departed" || own.state === "pending") && own.kind === kind) {
          own.text = text;
          used.add(own.id);
          return own.id;
        }
        const accepted = [...this.rows.values()].find((row) => row.kind === kind && row.state === "pending" && row.text === text);
        if (accepted) {
          accepted.state = "held";
          used.add(accepted.id);
          return accepted.id;
        }
        const id = `${this.namespace}:q${++this.counter}`;
        this.rows.set(id, { id, text, kind, state: "held" });
        return id;
      });
      // Only omissions count as removals; a departed row is still the real prompt's own one-shot source.
      for (const old of before) if (!used.has(old) && this.rows.get(old)?.state === "held") this.withdraw(old);
      for (const own of [...this.rows.values()].filter((row) => row.kind === kind && row.state === "pending")) {
        const still = this.visible[kind].find((id) => id === own.id);
        if (still) own.text = this.rows.get(still)!.text;
        else this.withdraw(own.id);
      }
    }
    this.prune();
  }

  /** An ordinary echo of a promoted queued prompt uses its known ID once, never another same-text row. */
  echo(raw: string, kind: QueueKind): string | undefined {
    const own = [...this.rows.values()].find((row) => row.kind === kind && row.text === raw && (row.state === "held" || row.state === "departed"));
    if (!own) return undefined;
    this.outgoing.set(raw, own.id);
    own.state = "spent";
    this.reap(own.id);
    return own.id;
  }

  /** Direct accepted raw text, promoted echo or actual departed queue row. Every association is one shot. */
  userMessage(raw: string, kind: QueueKind, _visible = raw): string | undefined {
    const outgoing = this.outgoing.get(raw);
    if (outgoing) {
      this.outgoing.delete(raw);
      const own = this.rows.get(outgoing);
      if (own) own.state = "spent";
      return outgoing;
    }
    const wasSteer = kind === "steer";
    for (const mode of wasSteer ? ["steer", "followUp"] as const : ["followUp"] as const) {
      const row = [...this.rows.values()].find((row) => row.kind === mode && (wasSteer ? row.state === "pending" || row.state === "held" : row.state === "departed") && row.text === raw);
      if (!row) continue;
      row.state = "spent";
      this.reap(row.id);
      return row.id;
    }
    return undefined;
  }

  private reap(id: string): void {
    for (const kind of ["steer", "followUp"] as const) this.visible[kind] = this.visible[kind].filter((own) => own !== id);
  }

  private withdraw(id: string): void {
    const row = this.rows.get(id);
    if (row) row.state = "withdrawn";
    this.reap(id);
  }

  private prune(): void {
    if (this.rows.size <= 64) return;
    for (const row of this.rows.values()) {
      if (this.rows.size <= 64) return;
      if (row.state === "spent" || row.state === "withdrawn") this.rows.delete(row.id);
    }
  }
}
