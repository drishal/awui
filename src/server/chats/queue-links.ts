import { randomUUID } from "node:crypto";
import type { QueueState } from "../../shared/protocol.js";

type Lane = "steering" | "followUp";
interface Row { id: string; text: string; spent?: boolean }
const lanes = ["steering", "followUp"] as const;

/** Only a harness-confirmed queue has a source. A rejected send leaves no reservation.
 * Keep live rows in wire order and at most 64 unmatched departures across both lanes. */
export class QueueLinks {
  private live: Record<Lane, Row[]> = { steering: [], followUp: [] };
  private departed: (Row & { lane: Lane })[] = [];
  private edit?: Record<Lane, Row[]>;

  // A harness can publish synchronously inside replaceQueue, or after it returns.
  revise(queue: QueueState): () => void {
    // Pi clears then rebuilds. Match once against the full edit, exposing only
    // confirmed prefixes so the clear never creates delivery candidates.
    const next = new QueueLinks();
    next.live = { ...this.live };
    next.reconcile(queue, true);
    const edit = next.live;
    this.edit = edit;
    return () => { if (this.edit === edit) this.edit = undefined; };
  }

  reset(): void {
    this.edit = undefined;
    this.live = { steering: [], followUp: [] };
    this.departed = [];
  }

  sync(queue: QueueState): QueueState {
    const edit = this.edit;
    if (edit && lanes.every((lane) => queue[lane].every((text, i) => edit[lane][i]?.text === text))) {
      for (const lane of lanes) this.live[lane] = edit[lane].slice(0, queue[lane].length);
      if (lanes.every((lane) => edit[lane].length === queue[lane].length)) this.edit = undefined;
    } else {
      this.edit = undefined;
      this.reconcile(queue, false);
    }
    const ids = lanes.flatMap((lane) => this.live[lane].map((row) => row.id));
    return { steering: [...queue.steering], followUp: [...queue.followUp], ...(ids.length ? { ids } : {}) };
  }

  private reconcile(queue: QueueState, replacing: boolean): void {
    for (const lane of lanes) {
      const before = this.live[lane];
      const after = queue[lane];
      const append = before.length <= after.length && before.every((row, i) => row.text === after[i]);
      const singleEdit = replacing && before.length === after.length &&
        before.filter((row, i) => row.text !== after[i]).length === 1;
      const unique = (text: string) => before.filter((row) => row.text === text).length === 1 &&
        after.filter((value) => value === text).length <= 1;
      this.live[lane] = after.map((text, i) => {
        const old = append || singleEdit ? before[i] : unique(text) ? before.find((row) => row.text === text) : undefined;
        return old ? { ...old, text } : { text, id: randomUUID(), spent: !append && before.some((row) => row.text === text) };
      });
      if (!replacing) for (const row of before) {
        if (!row.spent && !after.includes(row.text) && unique(row.text)) this.departed.push({ ...row, lane });
      }
    }
    this.departed = this.departed.slice(-64);
  }

  userMessage(text: string, lane: Lane): string | undefined {
    const matches = this.departed.filter((row) => row.lane === lane && row.text === text);
    this.departed = this.departed.filter((row) => row.lane !== lane || row.text !== text);
    const held = this.live[lane].filter((row) => row.text === text);
    const ids = [...matches, ...held.filter((row) => !row.spent)].map((row) => row.id);
    for (const row of held) row.spent = true;
    // An echo can arrive after revise but before the first queue update.
    for (const row of this.edit?.[lane] ?? []) if (ids.includes(row.id)) row.spent = true;
    return ids.length === 1 ? ids[0] : undefined;
  }
}
