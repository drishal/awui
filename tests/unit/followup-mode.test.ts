import { describe, expect, it } from "vitest";
import { effectiveFollowupMode } from "../../src/shared/followup-mode.js";

describe("effectiveFollowupMode", () => {
  it("steers by default and honours an explicit Queue choice", () => {
    const caps = { supportsSteer: true, supportsFollowUp: true };
    expect(effectiveFollowupMode(null, caps)).toBe("steer");
    expect(effectiveFollowupMode("steer", caps)).toBe("steer");
    expect(effectiveFollowupMode("queue", caps)).toBe("followUp");
  });

  it("falls back to the supported action without pretending a queue is supported", () => {
    expect(effectiveFollowupMode(null, { supportsSteer: false, supportsFollowUp: true })).toBe("followUp");
    expect(effectiveFollowupMode("queue", { supportsSteer: true, supportsFollowUp: false })).toBe("steer");
  });
});
