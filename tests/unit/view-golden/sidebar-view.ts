import { effectiveSidebarView, readSidebarView, writeSidebarView, type SidebarView } from "../../../src/web/sidebar-view.js";
import type { Fn, GoldenModule } from "./types.js";

// The host storage boundary is isolated and restored per case. No global module loader state changes.
function withStorage(raw: string | null, call: (values: Map<string, string>) => unknown) {
  const values = new Map<string, string>(raw === null ? [] : [["awui.sidebarView", raw]]);
  const previous = globalThis.window;
  Object.assign(globalThis, { window: { localStorage: {
    getItem: (key: string) => values.get(key) ?? null,
    setItem: (key: string, value: string) => void values.set(key, value),
    removeItem: (key: string) => void values.delete(key),
  }, addEventListener: () => {}, removeEventListener: () => {} } });
  try { return call(values); }
  finally { if (previous === undefined) delete (globalThis as { window?: unknown }).window; else globalThis.window = previous; }
}
const read = (raw: string | null) => withStorage(raw, () => readSidebarView());
const write = (view: SidebarView) => withStorage(null, (values) => { writeSidebarView(view); return values.get("awui.sidebarView") ?? null; });
const harnesses = [{ id: "awui" }, { id: "fake" }];
const cases: Array<[string, unknown[]]> = [
  ...[null, "not json", "null", "{}", '"grid"', '"recent"', '"projects"', '"team"', "1", '"Recent"'].map((raw): [string, unknown[]] => ["readSidebarView", [raw]]),
  ...(["recent", "projects", "team"] as const).map((view): [string, unknown[]] => ["storedSidebarView", [view]]),
];
for (const saved of ["recent", "projects", "team"] as const) {
  for (const [id, list] of [
    ["awui", harnesses], ["fake", harnesses], [null, harnesses], ["awui", [{ id: "fake" }]],
    ["awui", []], ["AWUI", harnesses], ["fake", [{ id: "awui" }]],
  ] as const) cases.push(["effectiveSidebarView", [saved, id, list]]);
}

export const golden: GoldenModule = {
  name: "sidebar-view",
  fns: { readSidebarView: read, storedSidebarView: write, effectiveSidebarView } as unknown as Record<string, Fn>,
  cases,
};
