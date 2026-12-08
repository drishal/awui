import { harnessColor } from "../../../src/web/harness-colors.js";
import type { HarnessStatus } from "../../../src/shared/protocol.js";
import type { Fn, GoldenModule } from "./types.js";

const status = (id: string, accent: string): HarnessStatus => ({ id, accent, available: true, displayName: id, warnings: [], capabilities: {}, overrides: {} } as unknown as HarnessStatus);
const cases: Array<[string, unknown[]]> = [];
for (const id of [undefined, "pi", "claude-work", "012345678901234567890123456789ab", "012345678901234567890123456789abc", "", "Pi", "bad;--x:url", "服务器", "pi_other", "with space", "a", "a-1", "hyphen--two", "pi😀", "var(--muted)"])
  cases.push(["harnessColor", [id]]);
const harnesses = [
  status("pi", "link"), status("Pi", "thinking"), status("claude", "orange;--x"), status("omp", "info"),
  status("pi", "thinking"), status("claude-work", "brown"), status("", "ok"), status("hermes", ""), status("x", "rare"),
];
const effects = (list: HarnessStatus[]) => {
  const props: Array<[string, string]> = [];
  const documentElement = { style: { setProperty: (property: string, value: string) => props.push([property, value]) } };
  const original = globalThis.document;
  Object.defineProperty(globalThis, "document", { configurable: true, value: { documentElement } });
  try { applyHarnessAccents(list); }
  finally { Object.defineProperty(globalThis, "document", { configurable: true, value: original }); }
  return props;
};
import { applyHarnessAccents } from "../../../src/web/harness-colors.js";
for (const list of [[], harnesses, [status("unsafe", "color:red;")], [status("pi", "url(data:text/css,x)")]])
  cases.push(["applyHarnessAccents", [list]]);
const color = (id: string | undefined) => harnessColor(id);
const base = {
  harnessColor: color,
  applyHarnessAccents: (list: HarnessStatus[]) => {
    const map: Record<string, string> = {};
    const original = globalThis.document;
    Object.defineProperty(globalThis, "document", { configurable: true, value: { documentElement: { style: { setProperty: (name: string, value: string) => { map[name] = value; } } } } });
    try { applyHarnessAccents(list); return map; }
    finally { Object.defineProperty(globalThis, "document", { configurable: true, value: original }); }
  },
};
export const golden: GoldenModule = { name: "harness-colors", fns: { harnessColor: base.harnessColor, applyHarnessAccents: base.applyHarnessAccents, applyHarnessEffects: effects } as unknown as Record<string, Fn>, cases };
