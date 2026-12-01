// The handoff choices every client and the server share: the labels, the default way, and what is allowed.
import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { BRIEFING_HEADINGS, BRIEFING_MAX_CHARS, defaultWriter, HANDOFF_BUSY, handoffAnswered, handoffBusyFor, handoffFailureText, handoffModelName, handoffNotice, HANDOFF_HINTS, HANDOFF_LABELS, HANDOFF_NOTES, HANDOFF_SHORT_HINTS, cannotCopyReason, canCopy, howAllowed, howFor } from "../../src/shared/handoff.js";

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

  it("words the notice a new chat opens with", () => {
    expect(handoffNotice({ target: "Fake B", how: "copied", turns: 1, model: "Fake Echo" })).toBe("Continued in Fake B · copied 1 turn · Fake Echo");
    expect(handoffNotice({ target: "Claude Code", how: "summary", turns: 12 })).toBe("Continued in Claude Code · summary of 12 turns");
    expect(handoffNotice({ target: "Claude Code", how: "summary", turns: 2, model: null })).not.toContain("null");
    // Copy and a plain summary read as before, with a fallback of null or nothing said.
    expect(handoffNotice({ target: "Fake B", how: "copied", turns: 1, fallback: null, writer: null })).toBe("Continued in Fake B · copied 1 turn");
    // A summary a model wrote says who, and the model the new chat runs on follows.
    expect(handoffNotice({ target: "Fake B", how: "written", turns: 12, writer: "Claude Code", model: "Fake Echo", fallback: null })).toBe("Continued in Fake B · summary of 12 turns written by Claude Code · Fake Echo");
    expect(handoffNotice({ target: "Fake B", how: "written", turns: 1, writer: null })).toBe("Continued in Fake B · summary of 1 turn written by a model");
    // One that was asked for and fell back to the summary from code says why.
    expect(handoffNotice({ target: "Fake B", how: "summary", turns: 3, fallback: "Fake stopped to ask a question." })).toBe("Continued in Fake B · summary of 3 turns · no written summary (Fake stopped to ask a question)");
    expect(handoffModelName({ model: "a/b", models: [{ key: "a/b", name: "B" }] })).toBe("B");
    expect(handoffModelName({ model: "x/y", models: [] })).toBe("x/y");
    expect(handoffModelName({ model: null, models: [] })).toBeNull();
    expect(HANDOFF_BUSY).toBe("Handing off…");
    expect(handoffBusyFor("Fake B")).toBe("Handing off to Fake B…");
  });

  it("says what happened to the source only when it could have been stopped", () => {
    const bad = (status: number, code: string, message = "The target broke.") => ({ status, code, message });
    expect(handoffFailureText("Fake B", bad(502, "handoff_failed", "It could not start."), true)).toBe("Fake B could not start: It could not start. This chat is unchanged, but its run was already stopped.");
    expect(handoffFailureText("Fake B", bad(502, "handoff_failed"), false)).toBe("Fake B could not start: The target broke. This chat is unchanged.");
    expect(handoffFailureText("Fake B", bad(400, "cannot_copy"), true)).not.toContain("stopped");
    expect(handoffFailureText("Fake B", bad(413, "message_too_long"), true)).toMatch(/too long.*unchanged/);
    expect(handoffFailureText("Fake B", bad(409, "handoff_running"), true)).toMatch(/already in progress/);
    expect(handoffFailureText("Fake B", bad(409, "handoff_chat_gone"), false)).toMatch(/went through/);
    expect(handoffFailureText("Fake B", bad(409, "handoff_stopped"), true)).toBe("The handoff was stopped and no new chat was made. This chat is unchanged, but its run was already stopped.");
    expect(handoffFailureText("Fake B", bad(409, "handoff_stopped"), false)).toBe("The handoff was stopped and no new chat was made. This chat is unchanged.");
  });

  it("keeps a key for a request whose answer is unknown and drops it once the server answered", () => {
    expect(handoffAnswered({ status: 0, code: "network" })).toBe(false);
    expect(handoffAnswered({ status: 502, code: "handoff_failed" })).toBe(false);
    expect(handoffAnswered({ status: 409, code: "request_in_progress" })).toBe(false);
    expect(handoffAnswered({ status: 409, code: "handoff_running" })).toBe(true);
    expect(handoffAnswered({ status: 400, code: "cannot_copy" })).toBe(true);
  });

  describe("who writes a briefing", () => {
    const base = { source: "pi", sourceModel: "anthropic/sonnet", sourceLimited: false, target: "claude", targetModel: "opus", targetLimited: false, available: () => true };
    it("is the source's own harness and model unless the source is limited", () => {
      expect(defaultWriter(base)).toEqual({ harness: "pi", model: "anthropic/sonnet" });
    });
    it("is the target and the model picked for it once the source is limited", () => {
      expect(defaultWriter({ ...base, sourceLimited: true })).toEqual({ harness: "claude", model: "opus" });
      expect(defaultWriter({ ...base, sourceLimited: true, targetModel: null })).toEqual({ harness: "claude", model: null });
    });
    it("is no one when both are limited, or the one it would pick is not available", () => {
      expect(defaultWriter({ ...base, sourceLimited: true, targetLimited: true })).toBeNull();
      expect(defaultWriter({ ...base, sourceLimited: true, available: (id) => id !== "claude" })).toBeNull();
      // The source gone but not limited: the target stands in.
      expect(defaultWriter({ ...base, available: (id) => id !== "pi" })).toEqual({ harness: "claude", model: "opus" });
    });
  });

  it("names the six headings the handoff skill names, and caps a briefing at 32 000 characters", () => {
    expect(BRIEFING_MAX_CHARS).toBe(32_000);
    const skill = readFileSync(new URL("../../skills/handoff/SKILL.md", import.meta.url), "utf8");
    for (const heading of BRIEFING_HEADINGS) expect(skill).toContain(`- **${heading}**`);
    expect(skill).toContain("32 000 characters");
  });
});
