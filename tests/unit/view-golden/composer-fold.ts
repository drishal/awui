import { composerFolded, type FoldState } from "../../../src/web/composer-fold.js";
import type { Fn, GoldenModule } from "./types.js";
const idle: FoldState = { phone: true, hero: false, closed: false, writing: false, text: "", images: 0, pastes: 0, menuOpen: false, dragging: false, busy: false };
const states: FoldState[] = [idle,
  ...[{ writing: true }, { text: " " }, { text: "draft" }, { images: 1 }, { pastes: 1 }, { menuOpen: true }, { dragging: true }, { phone: false }, { hero: true }, { closed: true }, { busy: true }].map(change => ({ ...idle, ...change })),
  { ...idle, writing: true, text: "hello", images: 2, pastes: 1, menuOpen: true, dragging: true, busy: true },
  { ...idle, images: 0, pastes: 0, text: "\n" }, { ...idle, closed: true, busy: true },
];
export const golden: GoldenModule = { name: "composer-fold", fns: { composerFolded } as unknown as Record<string, Fn>, cases: states.map(state => ["composerFolded", [state]]) };
