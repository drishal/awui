import { expect, it } from "vitest";
import { isDictateKey, SHORTCUTS } from "../../src/web/shortcuts.js";
import { insertVoice, soundLevel, thinkingLevel, voiceElapsed } from "../../src/web/voice.js";
import { dropFrames } from "../../src/web/voice-flight.js";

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

it("hears a hushed room as flat and close speech as tall", () => {
  const tone = (peak: number) => Float32Array.from({ length: 1024 }, (_, i) => peak * Math.sin(i / 5));
  expect(soundLevel(new Float32Array(1024))).toBe(0);
  expect(soundLevel(tone(0.002))).toBe(0);
  expect(soundLevel(tone(0.05))).toBeGreaterThan(0.3);
  expect(soundLevel(tone(0.2))).toBeGreaterThan(soundLevel(tone(0.05)));
  expect(soundLevel(tone(1))).toBe(1);
});

it("passes one swell along the bars from left to right", () => {
  const top = (ms: number) => Array.from({ length: 40 }, (_, i) => thinkingLevel(i / 39, ms)).reduce((best, h, i, all) => (h > all[best]! ? i : best), 0);
  expect(top(400)).toBeLessThan(top(700));
});

it("flies the drop from the microphone to the island up first, and back down onto the words", () => {
  const spot = (left: number, top: number) => ({ left, top, width: 0, height: 0 });
  const rise = dropFrames(spot(100, 600), spot(400, 500), "rise");
  expect(rise[0]).toMatchObject({ x: 100, y: 600 });
  expect(rise.at(-1)!.x).toBeCloseTo(400);
  expect(rise.at(-1)!.y).toBeCloseTo(500);
  const half = rise.find((frame) => frame.x > 175)!;
  expect(half.y).toBeLessThan(560);
  const fall = dropFrames(spot(400, 500), spot(100, 600), "fall");
  expect(fall.at(-1)!.x).toBeCloseTo(100);
  expect(Math.sin(fall.at(-1)!.turn)).toBeCloseTo(1);
});

it("uses an unclaimed composer chord with Ctrl or macOS Command", () => {
  expect(SHORTCUTS.flatMap((group) => group.items).filter((item) => item.keys.includes("Mod+Shift+D")).map((item) => item.id)).toEqual(["dictate"]);
  const chord = { code: "KeyD", ctrlKey: true, metaKey: false, shiftKey: true, altKey: false };
  expect(isDictateKey(chord, false)).toBe(true);
  expect(isDictateKey({ ...chord, altKey: true }, false)).toBe(false);
  expect(isDictateKey({ ...chord, ctrlKey: false, metaKey: true }, true)).toBe(true);
  expect(isDictateKey({ ...chord, ctrlKey: false, metaKey: true }, false)).toBe(false);
});
