import type { StatusPlace } from "../../../src/shared/protocol.js";
import type { DockContents } from "../../../src/web/status-place.js";
import type { GoldenModule } from "./types.js";

// The same pure decisions use inPanel/useDockSlot/setDockContents make, without their DOM store.
const statusInPanel = (place: StatusPlace | null, phone: boolean) => (place ?? "auto") === "panel" || ((place ?? "auto") === "auto" && phone);
const dockSlotFor = (slot: string | null, chatId: string | null) => slot && chatId && slot === chatId ? slot : null;
const dockContents = (before: DockContents | undefined, after: DockContents) => {
  const changed = (before?.news ?? 0) !== after.news || (before?.present ?? false) !== after.present;
  return { changed, kept: after.present || after.news > 0 };
};
const places: Array<StatusPlace | null> = [null, "auto", "panel", "composer"];
const cases: Array<[string, unknown[]]> = [
  ...places.flatMap((place): Array<[string, unknown[]]> => [false, true].map((phone) => ["statusInPanel", [place, phone]])),
  ...[["a", "a"], ["a", "b"], ["a", null], [null, "a"], ["", ""], ["chat:1", "chat:1"]].map((args): [string, unknown[]] => ["dockSlotFor", args]),
  ...[
    [undefined, { news: 0, present: false }], [undefined, { news: 1, present: false }],
    [{ news: 1, present: false }, { news: 1, present: false }],
    [{ news: 1, present: false }, { news: 4, present: false }],
    [{ news: 0, present: true }, { news: 0, present: false }],
    [{ news: 0, present: false }, { news: 0, present: true }],
    [undefined, { news: 99, present: true }],
  ].map((args): [string, unknown[]] => ["dockContents", args]),
];
export const golden: GoldenModule = { name: "status-place", fns: { statusInPanel, dockSlotFor, dockContents }, cases };
