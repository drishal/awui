// The once-a-day Needs-you line a hit budget posts: one row per budget per UTC day, in the state
// folder so a restart does not repeat it. A budget that keeps refusing new work is not news after
// the first line; the person has the Raise budget / Stop choices in front of them, and a raised
// cap (or tomorrow) is what brings a new line. Pure keys and one small file, no model calls.
import path from "node:path";
import { isObj, readJson, writeJson } from "./state-file.js";
import { startOfDayUtc } from "./boards/budgets.js";

/** One day's keys: the budgets that already posted their line. */
interface StoredNotes {
  day: number;
  keys: string[];
}

export class BudgetNotes {
  private day: number;
  private keys: Set<string>;
  private writing: Promise<void> = Promise.resolve();
  private readonly loaded: Promise<void>;

  private constructor(private readonly file: string | null, now = Date.now()) {
    this.day = startOfDayUtc(now);
    this.keys = new Set();
    this.loaded = this.read();
  }

  static async open(stateDir: string | null, now = Date.now()): Promise<BudgetNotes> {
    const notes = new BudgetNotes(stateDir ? path.join(stateDir, "budget-notes.json") : null, now);
    await notes.loaded;
    return notes;
  }

  static inMemory(now = Date.now()): BudgetNotes {
    return new BudgetNotes(null, now);
  }

  private async read(): Promise<void> {
    if (!this.file) return;
    const raw = await readJson(this.file).catch(() => null);
    if (!isObj(raw) || raw.day !== this.day || !Array.isArray(raw.keys)) return;
    // Bounded like every other file-backed list: past the cap the oldest keys are forgotten, which
    // can only mean one repeated line, never a lost budget.
    this.keys = new Set(raw.keys.filter((key): key is string => typeof key === "string").slice(-500));
  }

  /**
   * Whether this budget may post its line now: true once per key per UTC day. The claim is kept
   * before the write, so two refusals in flight cannot both post; a failed save costs one repeat.
   */
  claim(key: string, now = Date.now()): boolean {
    const day = startOfDayUtc(now);
    if (day !== this.day) {
      this.day = day;
      this.keys.clear();
    }
    if (this.keys.has(key)) return false;
    this.keys.add(key);
    this.save();
    return true;
  }

  private save(): void {
    if (!this.file) return;
    const body: StoredNotes = { day: this.day, keys: [...this.keys] };
    // One write at a time, in order: a later claim never lands before an earlier one and loses it.
    this.writing = this.writing
      .then(() => writeJson(this.file as string, body))
      .catch((error: unknown) => console.error(`awui: could not save budget notes: ${error instanceof Error ? error.message : String(error)}`));
  }
}
