// The effort slider's inline assessment and its ordered keyboard description:
// real levels only, a model-default stop said as the model default (never a
// phantom rank among the levels it precedes), and factual Home/End/arrow words.
// Pure strings, decided once beside the levels (EffortSlider.tsx's own rules);
// the title helper mirrors the picker's own (startLevelTitle), which words the
// empty default stop.
import { describe, expect, it } from "vitest";
import { levelTitle } from "../../src/web/config-summary.js";

const titleOf = (level: string): string => (level === "" ? "Model default" : levelTitle(level));

/** The slider's own rules, extracted so the words are tested without a browser. */
function assessOf(levels: string[], value: number): string | null {
  const hasDefault = levels[0] === "";
  const realCount = levels.length - (hasDefault ? 1 : 0);
  const level = levels[value];
  if (level === undefined) return null;
  return level === "" ? titleOf(level) : `${value - (hasDefault ? 1 : 0) + 1} of ${realCount}`;
}

function orderDescOf(levels: string[]): string | undefined {
  if (levels.length <= 1) return undefined;
  return `Stops, weakest to strongest: ${levels.map((l) => titleOf(l)).join(", ")}. Arrow keys move one stop; Home to the first stop, End to the last; Page Up and Page Down move two.`;
}

describe("the effort slider's inline assessment", () => {
  it("counts the chosen level among the real ones", () => {
    expect(assessOf(["off", "low", "high"], 0)).toBe("1 of 3");
    expect(assessOf(["off", "low", "high"], 1)).toBe("2 of 3");
    expect(assessOf(["off", "low", "high"], 2)).toBe("3 of 3");
  });

  it("says the model default stop as the model default, not a rank", () => {
    expect(assessOf(["", "low", "high"], 0)).toBe("Model default");
    expect(assessOf(["", "low", "high"], 1)).toBe("1 of 2");
    expect(assessOf(["", "low", "high"], 2)).toBe("2 of 2");
  });

  it("counts a real list with no default stop from one", () => {
    expect(assessOf(["low", "high"], 0)).toBe("1 of 2");
    expect(assessOf(["low", "high"], 1)).toBe("2 of 2");
  });

  it("is null when the value is outside the stops", () => {
    expect(assessOf(["low", "high"], 5)).toBeNull();
    expect(assessOf([], 0)).toBeNull();
  });
});

describe("the slider's ordered keyboard description", () => {
  it("names the stops weakest to strongest and the keys that move them", () => {
    expect(orderDescOf(["", "low", "high"])).toBe(
      "Stops, weakest to strongest: Model default, Low, High. Arrow keys move one stop; Home to the first stop, End to the last; Page Up and Page Down move two.",
    );
  });

  it("is undefined for a single stop, where no key moves anything", () => {
    expect(orderDescOf(["high"])).toBeUndefined();
    expect(orderDescOf([])).toBeUndefined();
  });
});
