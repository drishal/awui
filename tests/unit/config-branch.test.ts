import { expect, test } from "vitest";
import { branchChange } from "../../src/web/config-branch.js";
import { sheetFrames } from "../../src/web/nested-sheet-geometry.js";

test.each(["agent", "handoff"] as const)("settings and %s allow immediate reversal unless saving", child => {
  expect(branchChange("settings", child, false)).toBe("push");
  expect(branchChange(child, "settings", false)).toBe("back");
  expect(branchChange(child, "settings", true)).toBeNull();
  expect(branchChange("settings", child, true)).toBeNull();
  expect(branchChange(child, child, false)).toBeNull();
  expect(branchChange("agent", "handoff", false)).toBeNull();
});

test("a reversal starts at the presented height, including a spring overshoot", () => {
  const push = sheetFrames("push", 420, 310);
  expect(push.height).toEqual([{ height: "420px" }, { height: "310px" }]);
  expect(push.preview[1]).toMatchObject({ transform: "translateY(-12px)", opacity: 0.65 });
  const start = { transform: "translateY(4px)", opacity: 0.8 };
  const back = sheetFrames("back", 307, 420, start);
  expect(back.preview[0]).toEqual(start);
  expect(back.height).toEqual([{ height: "307px" }, { height: "420px" }]);
  expect(back.preview.at(-1)).toMatchObject({ transform: "translateY(-8px)", opacity: 0 });
  expect(back.enter.at(-1)).toEqual({ transform: "translateY(0)", opacity: 1 });
  expect(sheetFrames("push", 420, 420).height).toBeNull();
});
