// One ported module's golden cases (see ../view-golden.test.ts): its exports, and each case as a function name and its
// arguments, as JSON. Keep cases deterministic: no clock (pass `now`), no locale.
export type Fn = (...args: never[]) => unknown;
export interface GoldenModule {
  /** The TS file's name, which is also the golden file's: `time-words` → tests/fixtures/view/time-words.json. */
  name: string;
  fns: Record<string, Fn>;
  cases: Array<[string, unknown[]]>;
}

/** A fixed clock for cases that word a time. */
export const NOW = 1_765_000_000_000;
