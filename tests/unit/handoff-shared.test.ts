// The handoff choices every client and the server share: the labels, the default way, and what is allowed.
import { describe, expect, it } from "vitest";
import { HANDOFF_HINTS, HANDOFF_LABELS, HANDOFF_NOTES, HANDOFF_SHORT_HINTS, cannotCopyReason, canCopy, howAllowed, howFor } from "../../src/shared/handoff.js";

const keeps = { capabilities: { supportsHandoff: true } };
const cannot = { capabilities: { supportsHandoff: false } };

describe("handoff choices", () => {
  it("copies by default where the target keeps turns, and summarises where it cannot", () => {
    expect(howFor(keeps)).toBe("copy");
    expect(howFor(cannot)).toBe("summary");
    expect(canCopy(keeps)).toBe(true);
    expect(canCopy(cannot)).toBe(false);
  });

  it("allows a summary anywhere and a copy only where turns can be kept", () => {
    expect(howAllowed("summary", keeps)).toBe(true);
    expect(howAllowed("summary", cannot)).toBe(true);
    expect(howAllowed("copy", keeps)).toBe(true);
    expect(howAllowed("copy", cannot)).toBe(false);
  });

  it("names the three ways as the user approved", () => {
    expect(HANDOFF_LABELS).toEqual({ copy: "Copy the turns", summary: "Send a summary", written: "Have a model write it" });
  });

  it("words the hints once, for every client", () => {
    expect(HANDOFF_HINTS.copy).toBe("The new session holds this conversation. Pi and omp only.");
    expect(HANDOFF_HINTS.written).toContain("The writer reads this chat.");
    expect(HANDOFF_NOTES).toEqual({ copy: "Copies the turns", summary: "Sends a summary" });
    expect(HANDOFF_SHORT_HINTS).toEqual({ copy: "copies turns", summary: "sends summary" });
    expect(cannotCopyReason("Claude Code")).toBe("Claude Code cannot take past turns.");
  });
});
