import { clampSidebar, sidebarMax } from "../../../src/web/components/SidebarResizer.js";
import type { GoldenModule } from "./types.js";

const cases: Array<[string, unknown[]]> = [
  ...[0, 100, 300, 472, 500, 819, 1000, 1200, 1400, 2000, 4000].map((width): [string, unknown[]] => ["sidebarMax", [width]]),
  ...[1400, 500].flatMap((windowWidth): Array<[string, unknown[]]> => [100, 235, 236, 250, 291.5, 292, 400.4, 500.6, 560, 900].map((width) => ["sidebarRestored", [width, windowWidth]])),
];
const sidebarRestored = (width: number, windowWidth: number) => { globalThis.window ??= {} as never; (globalThis.window as { innerWidth: number }).innerWidth = windowWidth; return clampSidebar(width); };
const maxAt = (windowWidth: number) => { globalThis.window ??= {} as never; (globalThis.window as { innerWidth: number }).innerWidth = windowWidth; return sidebarMax(); };

export const golden: GoldenModule = { name: "sidebar-layout", fns: { sidebarMax: maxAt, sidebarRestored }, cases };
