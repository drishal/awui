// The handoff choices every client and the server share: the labels, the default way, and what is allowed.
import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { elapsedClock, handoffBlocked, handoffLimited, handoffRequestBody, handoffSource, handoffWhere, handoffWriting, handoffWritingTo, handoffWrittenRow, HANDOFF_WRITTEN_CHOOSE, limitedHarnessNames, planWriter, writerHarnesses, type HandoffSource } from "../../src/shared/handoff.js";
import { copiesNatively } from "../../src/shared/handoff.js";
import { BRIEFING_HEADINGS, BRIEFING_MAX_CHARS, defaultWriter, HANDOFF_BUSY, handoffAnswered, handoffBusyFor, handoffFailureText, handoffModelName, handoffNotice, HANDOFF_HINTS, HANDOFF_LABELS, HANDOFF_NOTES, HANDOFF_SHORT_HINTS, cannotCopyReason, canCopy, howAllowed, howFor } from "../../src/shared/handoff.js";

const keeps = { capabilities: { supportsHandoff: true } };
const cannot = { capabilities: { supportsHandoff: false } };

describe("handoff choices", () => {
  it("copies by default where the target keeps turns, and summarises where it cannot", () => {
    expect(howFor(keeps)).toBe("copy");
    expect(howFor(cannot)).toBe("summary");
    expect(canCopy(keeps)).toBe(true);
    // Every target takes a copy; one that cannot store turns reads it as one record.
    expect(canCopy(cannot)).toBe(true);
    expect(copiesNatively(keeps)).toBe(true);
    expect(copiesNatively(cannot)).toBe(false);
  });

  it("allows a summary and a copy anywhere", () => {
    expect(howAllowed("summary", keeps)).toBe(true);
    expect(howAllowed("summary", cannot)).toBe(true);
    expect(howAllowed("copy", keeps)).toBe(true);
    expect(howAllowed("copy", cannot)).toBe(true);
  });

  it("names the three ways as the user approved", () => {
    expect(HANDOFF_LABELS).toEqual({ copy: "Send it as it is", summary: "Send it compacted", written: "Have a model write it" });
  });

  it("words the hints once, for every client", () => {
    expect(HANDOFF_HINTS.copy).toBe("Every turn goes over. Harnesses that cannot store past turns read it as one record.");
    expect(HANDOFF_HINTS.written).toContain("The writer reads this chat.");
    expect(HANDOFF_NOTES).toEqual({ copy: "Sends it as it is", summary: "Sends it compacted" });
    expect(HANDOFF_SHORT_HINTS).toEqual({ copy: "as it is", summary: "compacted" });
    expect(cannotCopyReason("Claude Code")).toBe("Claude Code cannot take past turns.");
  });

  it("words the notice a new chat opens with, and the one the chat it left keeps", () => {
    // The new chat names where it came from; the chat that was left names where it went. Never "Continued in" twice.
    expect(handoffNotice({ source: "Fake", how: "copied", turns: 1, model: "Fake Echo" })).toBe("Continued from Fake · copied 1 turn · Fake Echo");
    expect(handoffNotice({ source: "Fake", how: "summary", turns: 12 })).toBe("Continued from Fake · summary of 12 turns");
    expect(handoffNotice({ source: "Fake", how: "summary", turns: 2, model: null })).not.toContain("null");
    // Copy and a plain summary read as before, with a fallback of null or nothing said.
    expect(handoffNotice({ source: "Fake", how: "copied", turns: 1, fallback: null, writer: null })).toBe("Continued from Fake · copied 1 turn");
    // A summary a model wrote says who, and the model the new chat runs on follows.
    expect(handoffNotice({ source: "Fake", how: "written", turns: 12, writer: "Claude Code", model: "Fake Echo", fallback: null })).toBe("Continued from Fake · summary of 12 turns written by Claude Code · Fake Echo");
    expect(handoffNotice({ source: "Fake", how: "written", turns: 1, writer: null })).toBe("Continued from Fake · summary of 1 turn written by a model");
    // One that was asked for and fell back to the summary from code says why.
    expect(handoffNotice({ source: "Fake", how: "summary", turns: 3, fallback: "Fake stopped to ask a question." })).toBe("Continued from Fake · summary of 3 turns · no written summary (Fake stopped to ask a question)");
    expect(handoffWhere("Fake B")).toBe("Continued in Fake B");
    expect(handoffWhere("Claude Code")).not.toContain("from");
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

  describe("a model-written summary in a client", () => {
    const h = (id: string, over: Record<string, unknown> = {}, caps: Record<string, unknown> = {}) => ({ id, displayName: id.toUpperCase(), available: true, capabilities: { supportsReadOnlyOpen: true, webOnly: false, ...caps }, ...over });
    const all = [h("pi"), h("claude"), h("opencode", {}, { supportsReadOnlyOpen: undefined }), h("awui", {}, { webOnly: true }), h("off", { available: false })];

    it("sends a writer only when asked, and then a summary", () => {
      // A client's copy is always the whole chat; a request without `whole` keeps the compact copy older clients sent.
      expect(handoffRequestBody("claude", { how: "copy" })).toEqual({ harness: "claude", how: "copy", whole: true });
      expect(handoffRequestBody("claude", { how: "summary", model: "m" }, "go")).toEqual({ harness: "claude", how: "summary", model: "m", prompt: "go" });
      // `{}` is the server's own choice, and is sent; a writer wins over a stale `how`.
      expect(handoffRequestBody("claude", { how: "copy", writer: {} })).toEqual({ harness: "claude", how: "summary", writer: {} });
      expect(handoffRequestBody("claude", { how: "summary", writer: { harness: "pi", model: "x" } })).toEqual({ harness: "claude", how: "summary", writer: { harness: "pi", model: "x" } });
    });

    it("lists the harnesses that may write: available, read-only capable, and not web-only in a terminal", () => {
      expect(writerHarnesses(all, { includeWebOnly: true }).map((x) => x.id)).toEqual(["pi", "claude", "awui"]);
      expect(writerHarnesses(all, { includeWebOnly: false }).map((x) => x.id)).toEqual(["pi", "claude"]);
    });

    it("reads who is limited from a limits report, by display name", () => {
      expect([...limitedHarnessNames({ accounts: [{ limited: true, source: "Pi" }, { limited: false, source: "Claude Code" }] })]).toEqual(["Pi"]);
      expect(limitedHarnessNames(null).size).toBe(0);
    });

    const source = (over: Partial<HandoffSource> = {}): HandoffSource => ({ chatId: "c1", harnessId: "pi", displayName: "Pi", model: "m/sonnet", limitedAccounts: [], turns: 3, hasSession: true, ...over });
    const plan = (over: Record<string, unknown> = {}) =>
      planWriter({ source: source(), target: { id: "claude", displayName: "Claude Code", model: null, limited: false }, harnesses: all, includeWebOnly: true, ...over } as never);
    it("picks the source and its model, the target once the source is limited, and no one when neither can", () => {
      expect(plan()).toMatchObject({ ok: true, writer: { harness: "pi", model: "m/sonnet" }, note: null });
      // A limit its own run was stopped on, or one the report already named: both move the writing to the target.
      expect(plan({ source: source({ limitedAccounts: ["pi-acct"] }) })).toMatchObject({ ok: true, writer: { harness: "claude", model: null }, writerName: "CLAUDE", note: "Pi is limited. CLAUDE writes it." });
      expect(plan({ source: source({ limitedAccounts: [] }), limits: { accounts: [{ limited: true, source: "Pi" }] } })).toMatchObject({ ok: true, writer: { harness: "claude" } });
      const both = plan({ source: source({ limitedAccounts: ["pi-acct"], model: null }), target: { id: "claude", displayName: "Claude Code", model: null, limited: true } });
      expect(both).toEqual({ ok: false, reason: "Pi and Claude Code have both reached a usage limit." });
    });
    it("is off for a chat with no turns, and when the harness that would write cannot be read-only", () => {
      expect(plan({ source: source({ turns: 0 }) })).toEqual({ ok: false, reason: "There is nothing in this chat to summarise yet." });
      // A source that cannot be opened read-only is never the default: the target stands in, with no limit to blame.
      expect(plan({ source: source({ harnessId: "opencode", displayName: "OpenCode", model: null }) })).toMatchObject({ ok: true, writer: { harness: "claude" }, note: null });
      expect(plan({ source: source({ harnessId: "opencode", displayName: "OpenCode", model: null }), target: { id: "off", displayName: "Off", model: null, limited: false } })).toMatchObject({ ok: false, reason: "No harness is available to write the summary." });
    });

    it("reads the chat being handed off in one place: its name, its prompts, its limit, and whether it has a session", () => {
      const chat = { chatId: "c1", harnessId: "pi", sessionId: "pi:abc", config: { model: "m/sonnet" }, limitedAccounts: ["acct-1"], items: [{ kind: "user" }, { kind: "user", command: true }, { kind: "assistant" }] };
      const read = handoffSource(chat, [{ id: "pi", displayName: "Pi" }]);
      expect(read).toEqual({ chatId: "c1", harnessId: "pi", displayName: "Pi", model: "m/sonnet", limitedAccounts: ["acct-1"], turns: 1, hasSession: true });
      expect(handoffSource({ ...chat, harnessId: "elsewhere", sessionId: null }, []).displayName).toBe("elsewhere");
      expect(handoffSource({ ...chat, sessionId: null }, []).hasSession).toBe(false);
      // The limit rule: the chat's own account first, then a report naming its harness, by the name the user knows.
      expect(handoffLimited(read, null)).toBe(true);
      expect(handoffLimited(read, { accounts: [{ limited: true, source: "Pi" }] })).toBe(true);
      expect(handoffLimited({ limitedAccounts: [], displayName: "Pi" }, { accounts: [{ limited: true, source: "Pi" }] })).toBe(true);
      expect(handoffLimited({ limitedAccounts: [], displayName: "Pi" }, null)).toBe(false);
      expect(handoffLimited({ limitedAccounts: [], displayName: "Pi" }, { accounts: [{ limited: false, source: "Pi" }] })).toBe(false);
    });

    it("words the progress, the rows, and a chat with nothing to hand over", () => {
      expect(elapsedClock(42_000)).toBe("0:42");
      expect(elapsedClock(125_900)).toBe("2:05");
      expect(handoffWriting(7_000)).toBe("Writing the summary… 0:07");
      expect(handoffWritingTo("Claude Code", 42_000)).toBe("Handing off to Claude Code… writing the summary 0:42");
      expect(handoffWrittenRow("Pi", "sonnet")).toBe("Send a summary · model writes it · Pi / sonnet");
      expect(handoffWrittenRow("Pi", null)).toBe("Send a summary · model writes it · Pi / default model");
      expect(HANDOFF_WRITTEN_CHOOSE).toBe("Send a summary · model writes it · choose…");
      expect(handoffBlocked({ hasSession: false, turns: 2, hasDraft: true })).toMatch(/no session/);
      expect(handoffBlocked({ hasSession: true, turns: 0, hasDraft: false })).toMatch(/nothing to hand off/);
      expect(handoffBlocked({ hasSession: true, turns: 0, hasDraft: true })).toBeNull();
      expect(handoffBlocked({ hasSession: true, turns: 2, hasDraft: false })).toBeNull();
    });
  });
});
