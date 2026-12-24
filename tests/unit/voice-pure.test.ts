import { expect, it } from "vitest";
import { isDictateKey, SHORTCUTS } from "../../src/web/shortcuts.js";
import { insertVoice, voiceElapsed } from "../../src/web/voice.js";

it("inserts at the caret with spacing and preserves both sides", () => {
  expect(insertVoice("Check the inbox", 9, " shared ")).toEqual({ text: "Check the shared inbox", caret: 16 });
  expect(insertVoice("Check this", 10, "!")).toEqual({ text: "Check this!", caret: 11 });
  expect(insertVoice("", 0, "hello")).toEqual({ text: "hello", caret: 5 });
});

it("formats the capped elapsed time", () => {
  expect(voiceElapsed(-10)).toBe("0:00");
  expect(voiceElapsed(7_800)).toBe("0:07");
  expect(voiceElapsed(300_001)).toBe("5:00");
});

it("uses an unclaimed composer chord with Ctrl or macOS Command", () => {
  expect(SHORTCUTS.flatMap((group) => group.items).filter((item) => item.keys.includes("Mod+Shift+D")).map((item) => item.id)).toEqual(["dictate"]);
  const chord = { code: "KeyD", ctrlKey: true, metaKey: false, shiftKey: true, altKey: false };
  expect(isDictateKey(chord, false)).toBe(true);
  expect(isDictateKey({ ...chord, altKey: true }, false)).toBe(false);
  expect(isDictateKey({ ...chord, ctrlKey: false, metaKey: true }, true)).toBe(true);
  expect(isDictateKey({ ...chord, ctrlKey: false, metaKey: true }, false)).toBe(false);
});
