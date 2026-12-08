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

/** A well-formed string the fixture's Rust JSON reader can represent. */
export function wellFormed(text: string): string {
  let out = "";
  for (let i = 0; i < text.length; i += 1) {
    const code = text.charCodeAt(i);
    const paired = code >= 0xd800 && code <= 0xdbff && i + 1 < text.length && text.charCodeAt(i + 1) >= 0xdc00 && text.charCodeAt(i + 1) <= 0xdfff;
    const low = code >= 0xdc00 && code <= 0xdfff && i > 0 && text.charCodeAt(i - 1) >= 0xd800 && text.charCodeAt(i - 1) <= 0xdbff;
    if (paired) { out += text[i]! + text[i + 1]!; i += 1; }
    else if (low || (code >= 0xd800 && code <= 0xdbff)) out += "�";
    else out += text[i]!;
  }
  return out;
}
