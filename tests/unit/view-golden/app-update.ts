import { vi } from "vitest";
import type { Fn, GoldenModule } from "./types.js";

// A fresh module per case retains the real build/stale store. The response replaces only fetch.
let queue = Promise.resolve();
function isolated(call: (module: typeof import("../../../src/web/app-update.js")) => Promise<unknown> | unknown) {
  const result = queue.then(async () => {
    vi.resetModules();
    vi.doMock("react", () => ({ useSyncExternalStore: (_subscribe: unknown, get: () => unknown) => get() }));
    try { return await call(await import("../../../src/web/app-update.js")); }
    finally { vi.doUnmock("react"); vi.resetModules(); }
  });
  queue = result.then(() => undefined, () => undefined);
  return result;
}
const rememberBuild = (builds: Array<string | undefined>) => isolated((update) => {
  for (const build of builds) update.rememberBuild(build);
  return update.useNewBuild();
});
const checkForNewBuild = (loaded: string | undefined, answer: { status: number; build?: string } | "offline") => isolated(async (update) => {
  update.rememberBuild(loaded);
  const oldFetch = globalThis.fetch;
  globalThis.fetch = Object.assign(async () => {
    if (answer === "offline") throw new Error("offline");
    return new Response(JSON.stringify({ build: answer.build }), { status: answer.status });
  }, { preconnect: () => {} }) as typeof fetch;
  try { await update.checkForNewBuild(); return update.useNewBuild(); }
  finally { if (oldFetch === undefined) delete (globalThis as { fetch?: unknown }).fetch; else globalThis.fetch = oldFetch; }
});
const repeatedCheck = (loaded: string, builds: string[]) => isolated(async (update) => {
  update.rememberBuild(loaded);
  let calls = 0;
  const oldFetch = globalThis.fetch;
  globalThis.fetch = Object.assign(async () => { calls += 1; return new Response(JSON.stringify({ build: builds[calls - 1] }), { status: 200 }); }, { preconnect: () => {} }) as typeof fetch;
  try {
    for (let i = 0; i < builds.length; i += 1) await update.checkForNewBuild();
    return { stale: update.useNewBuild(), calls };
  } finally { if (oldFetch === undefined) delete (globalThis as { fetch?: unknown }).fetch; else globalThis.fetch = oldFetch; }
});

const cases: Array<[string, unknown[]]> = [
  ...[[undefined], [""], ["one"], ["one", "two"], [undefined, "", "one", "two"]].map((builds): [string, unknown[]] => ["rememberBuild", [builds]]),
];
for (const loaded of [undefined, "", "one"]) {
  for (const answer of [
    "offline", { status: 500, build: "two" }, { status: 200 }, { status: 204, build: undefined },
    { status: 200, build: "" }, { status: 200, build: "one" }, { status: 200, build: "two" }, { status: 200, build: "构建 🚀" },
  ] as const) cases.push(["checkForNewBuild", [loaded, answer]]);
}
cases.push(
  ["repeatedCheck", ["one", ["two", "three", "four"]]],
  ["repeatedCheck", ["one", ["one", "two", "three"]]],
  ["repeatedCheck", ["one", ["one", "one"]]],
  ["constants", []],
);
export const golden: GoldenModule = {
  name: "app-update",
  fns: { rememberBuild, checkForNewBuild, repeatedCheck, constants: () => ({ pollMs: 300_000, takeoverMs: 2_000 }) } as unknown as Record<string, Fn>,
  cases,
};
