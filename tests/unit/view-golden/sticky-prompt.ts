import { STICKY_BAR_PX, stickyLabel, stickyLine, stickyTurn, type TurnBox } from "../../../src/web/sticky-prompt.js";
import type { Fn, GoldenModule } from "./types.js";

const column = (first: number, count = 5) => (index: number): TurnBox => ({ promptBottom: first + index * 300 + 40, bottom: first + index * 300 + 300 });
const sticky = (count: number, boxes: Array<TurnBox | null>, clearance: number = STICKY_BAR_PX, start = 0) => stickyTurn(count, (index) => index < start ? null : boxes[index - start] ?? null, clearance);
const lines = [
  "  fix the\n\n  build   please ", "x".repeat(500), "  \n ", "## Migration order\n\n1. **Freeze** writes to `users_legacy` for five minutes.\n2. Backfill in batches.",
  "- a bullet\n- another", "_italic_ and __bold__ and ***both***", "See [the docs](https://example.com/a_b) for it", "> quoted [![alt](img.png)](x) words",
  "rename_this_file and keep it", "", "12) numbered text", "+ plus item", "####### not a heading", "[a](path with spaces)", "`open", "a_b and _whole_",
  "😀".repeat(100), "a".repeat(3_999) + "\nsecond", "##",
];

export const golden: GoldenModule = {
  name: "sticky-prompt",
  fns: {
    stickyTurn: sticky as Fn,
    stickyLine: stickyLine,
    stickyLabel: stickyLabel,
    constants: () => ({ barPx: STICKY_BAR_PX }),
  },
  cases: [
    ...[0, -30, -40, -200, -300 + STICKY_BAR_PX + 1, -300 + STICKY_BAR_PX, -340, -1300].map((first): [string, unknown[]] => {
      const boxes = Array.from({ length: 5 }, (_, index) => column(first)(index));
      return ["stickyTurn", [5, boxes, STICKY_BAR_PX]];
    }),
    ["stickyTurn", [0, [column(0)(0)], STICKY_BAR_PX]],
    ["stickyTurn", [8, Array.from({ length: 5 }, (_, index) => column(-100)(index)), STICKY_BAR_PX, 3]],
    ["stickyTurn", [8, Array.from({ length: 5 }, (_, index) => column(10)(index)), STICKY_BAR_PX, 3]],
    ["stickyTurn", [2, [null, null], STICKY_BAR_PX]],
    ["stickyTurn", [1, [{ promptBottom: 0, bottom: 10 }], 0]],
    ["stickyTurn", [1, [{ promptBottom: -1, bottom: 0 }], 0]],
    ["stickyTurn", [1, [{ promptBottom: -1, bottom: 32 }], 32]],
    ["stickyTurn", [1, [{ promptBottom: -1, bottom: 33 }], 32]],
    ...lines.map((text): [string, unknown[]] => ["stickyLine", [text]]),
    ["stickyLabel", [12, "fix the build"]],
    ["stickyLabel", [1, ""]],
    ["constants", []],
  ],
};
