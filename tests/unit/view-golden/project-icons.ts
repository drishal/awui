import { vi } from "vitest";
import type { ProjectIcon } from "../../../src/shared/protocol.js";
import type { Fn, GoldenModule } from "./types.js";

// Each case loads a fresh store with its host network/storage boundary mocked. Cases serialize so
// the mocks never leak into one another, or into the other golden modules.
let queue = Promise.resolve();
function isolated<T>(old: Record<string, string>, call: (module: typeof import("../../../src/web/project-icons.js"), values: Map<string, string>, uploads: Array<{ id: string; text: string }>, respond: (icon: ProjectIcon | null) => void) => Promise<T>): Promise<T> {
  const result = queue.then(async () => {
    vi.resetModules();
    const values = new Map<string, string>([["projectIcons", JSON.stringify(old)]]);
    const uploads: Array<{ id: string; text: string }> = [];
    // The outer null selects a default server answer. An explicit inner null is a real deletion reply.
    let response: { icon: ProjectIcon | null } | null = null;
    vi.doMock("../../../src/web/api.js", () => ({ api: async (path: string, init?: { body?: ProjectIcon["pick"] }) => {
      if (init?.body?.text !== undefined) uploads.push({ id: decodeURIComponent(path.split("/").at(-2)!), text: init.body.text });
      return response ?? { icon: { kind: "folder", pick: init?.body } };
    } }));
    vi.doMock("../../../src/web/storage.js", () => ({
      load: (key: string, fallback: unknown) => { try { const raw = values.get(key); return raw === undefined ? fallback : JSON.parse(raw); } catch { return fallback; } },
      save: (key: string, value: unknown) => { if (value === undefined || value === null || value === "") values.delete(key); else values.set(key, JSON.stringify(value)); },
    }));
    vi.doMock("react", () => ({ useSyncExternalStore: (_subscribe: unknown, get: () => unknown) => get() }));
    try { return await call(await import("../../../src/web/project-icons.js"), values, uploads, (icon) => { response = { icon }; }); }
    finally {
      vi.doUnmock("../../../src/web/api.js");
      vi.doUnmock("../../../src/web/storage.js");
      vi.doUnmock("react");
      vi.resetModules();
    }
  });
  queue = result.then(() => undefined, () => undefined);
  return result;
}

const mergeProjectIcons = (server: Record<string, ProjectIcon>, overlays: Record<string, ProjectIcon | null>) => isolated({}, async (icons, _values, _uploads, respond) => {
  icons.feedProjectIcons(server);
  for (const [id, icon] of Object.entries(overlays)) {
    respond(icon);
    await icons.setProjectIcon(id, icon?.pick ?? null);
  }
  return icons.useProjectIcons();
});

const legacyIconMigrations = (old: Record<string, string>, server: Record<string, ProjectIcon>) => isolated(old, async (icons, values, uploads) => {
  icons.feedProjectIcons(server);
  // The web migration clears old browser storage only after all uploads settle (including failures).
  await vi.waitFor(() => { if (values.get("projectIcons") !== "{}") throw new Error("migration has not settled"); });
  return uploads;
});

const icons: Record<string, ProjectIcon>[] = [
  {},
  { one: { kind: "nix", pick: { text: "N", hue: 1 } }, two: { kind: "braces" } },
  { one: { kind: "home", logo: true }, 日本: { pick: { glyph: "pi", hue: 6 } } },
];
const overlays: Record<string, ProjectIcon | null>[] = [
  {}, { one: null }, { missing: null },
  { one: { kind: "nix", pick: { text: "🦀", hue: 2 } }, two: { pick: { glyph: "flask" } } },
];
const cases: Array<[string, unknown[]]> = [];
for (const server of icons) for (const overlay of overlays) cases.push(["mergeProjectIcons", [server, overlay]]);
for (const [old, server] of [
  [{}, {}],
  [{ one: " Text " }, {}],
  [{ one: "  " }, {}],
  [{ one: "\ufeff\n" }, {}],
  [{ one: "Old" }, { one: { kind: "nix", pick: { text: "Server" } } }],
  [{ one: "Old" }, { one: { kind: "nix", pick: {} } }],
  [{ one: "Old", two: "✨" }, { two: { kind: "braces" } }],
] as const) cases.push(["legacyIconMigrations", [old, server]]);

export const golden: GoldenModule = {
  name: "project-icons",
  fns: { mergeProjectIcons, legacyIconMigrations } as unknown as Record<string, Fn>,
  cases,
};
