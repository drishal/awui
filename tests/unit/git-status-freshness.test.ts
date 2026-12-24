// A project's git reading younger than 5 s skips the composer's mount fetch; a working chat,
// a run that just ended, and a reading past 5 s all read again.
import { describe, expect, it } from "vitest";
import { readingIsFresh, shouldReadOnEffect } from "../../src/web/git.js";

const now = 100_000;

describe("the composer's git reading freshness", () => {
  it("skips the mount fetch only for a young reading of an idle chat", () => {
    const young = { at: now - 4_999 };
    expect(readingIsFresh(young, false, now)).toBe(true);
    expect(shouldReadOnEffect(young, false, false, now)).toBe(false);
  });

  it("reads an idle chat's reading at 5 s or older, or in the future", () => {
    expect(readingIsFresh({ at: now - 5_000 }, false, now)).toBe(false);
    expect(readingIsFresh({ at: now + 1 }, false, now)).toBe(false);
    expect(shouldReadOnEffect({ at: now - 5_000 }, false, false, now)).toBe(true);
  });

  it("always reads when a chat is working or a run just ended", () => {
    const young = { at: now - 1_000 };
    expect(readingIsFresh(young, true, now)).toBe(false);
    expect(shouldReadOnEffect(young, true, true, now)).toBe(true);
    expect(shouldReadOnEffect(young, false, true, now)).toBe(true);
  });

  it("reads when there is no reading for the project", () => {
    expect(readingIsFresh(undefined, false, now)).toBe(false);
    expect(shouldReadOnEffect(undefined, false, false, now)).toBe(true);
  });
});
