// The effort slider's inline assessment and its ordered keyboard description:
// real levels only, a model-default stop said as the model default (never a
// phantom rank among the levels it precedes), and factual Home/End/arrow words.
// Pure strings, decided once beside the levels (EffortSlider.tsx's own rules);
// the title helper mirrors the picker's own (startLevelTitle), which words the
// empty default stop.
import { describe, expect, it } from "vitest";
import { titleOf, assessOf, orderDescOf } from "../../src/web/effort-assess.js";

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


describe("a custom title helper is honoured", () => {
  const titleOf = (level: string): string => (level === "" ? "Default" : level.toUpperCase());
  it("assess uses it", () => {
    expect(assessOf(["", "low", "high"], 0, titleOf)).toBe("Default");
    expect(assessOf(["", "low", "high"], 1, titleOf)).toBe("1 of 2");
  });
  it("orderDesc uses it", () => {
    expect(orderDescOf(["", "low"], titleOf)).toBe(
      "Stops, weakest to strongest: Default, LOW. Arrow keys move one stop; Home to the first stop, End to the last; Page Up and Page Down move two.",
    );
  });
});
