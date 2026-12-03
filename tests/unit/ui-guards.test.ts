// Mechanical checks on the web UI's stylesheets: the mistakes a model makes when
// it writes CSS without reading tokens.css first, caught where every agent already
// runs `npm test`, with a message that names what to use instead.
//
// - A token used that nothing defines (`var(--ink)`, `var(--mono)`): the browser
//   drops the whole declaration without a word, so the text silently inherits its
//   parent's colour or font. Three of these shipped before this check existed.
// - An animation naming a keyframe nothing defines: the element simply never moves.
// - A raw colour or a raw duration where a token belongs. These are a ratchet, not
//   a ban: each file keeps the count it had when the check was written (scrims over
//   images, a mask's #000 and a shadow's black are legitimate), a new one fails, and
//   removing one asks you to lower the file's number so it cannot creep back.
import { readFileSync, readdirSync } from "node:fs";
import path from "node:path";
import { execFileSync } from "node:child_process";
import { describe, expect, it } from "vitest";

const root = path.resolve(import.meta.dirname, "../..");
const stylesDir = path.join(root, "src/web/styles");
const sheets = readdirSync(stylesDir)
  .filter((name) => name.endsWith(".css"))
  .sort()
  .map((name) => ({ name, text: readFileSync(path.join(stylesDir, name), "utf8") }));

/** Comments blanked to spaces, so offsets and line numbers still match the file. */
const uncomment = (css: string) => css.replace(/\/\*[\s\S]*?\*\//g, (c) => c.replace(/[^\n]/g, " "));
const lineStarts = new Map<string, number[]>();
/** The 1-based line an offset falls on, by a binary search of the text's line starts (read once per text). */
function lineAt(text: string, offset: number): number {
  let starts = lineStarts.get(text);
  if (!starts) lineStarts.set(text, (starts = [0, ...[...text.matchAll(/\n/g)].map((m) => m.index + 1)]));
  let [lo, hi] = [0, starts.length - 1];
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if (starts[mid]! <= offset) lo = mid;
    else hi = mid - 1;
  }
  return lo + 1;
}

/** Every declaration in a sheet, a value that runs over several lines included. */
function declarations(css: string): { prop: string; value: string; line: number }[] {
  const text = uncomment(css);
  const out: { prop: string; value: string; line: number }[] = [];
  for (const m of text.matchAll(/[{;]\s*(--[\w-]+|-?[a-z][a-z-]*)\s*:([^;{}]*)(?=[;}])/g)) out.push({ prop: m[1]!, value: m[2]!, line: lineAt(text, m.index + m[0].indexOf(m[1]!)) });
  return out;
}

// Names the TypeScript side sets on an element (`style={{ "--x": … }}`, `setProperty("--x", …)`),
// and the families it builds from a prefix (`--harness-${id}`, `--pane-${key}`).
const webSource = execFileSync("git", ["ls-files", "src/web/*.ts", "src/web/*.tsx", "src/shared/*.ts"], { cwd: root, encoding: "utf8" })
  .trim()
  .split("\n")
  .map((file) => readFileSync(path.join(root, file), "utf8"))
  .join("\n");

/** Tokens nothing defines on purpose: a hook a surface may set, with the fallback as its default. */
const UNDEFINED_ON_PURPOSE: Record<string, string> = {
  "--glass-face": "a surface that wants its own glass tint sets it; the fallback is the default face",
  "--used": "the limit meter's fill width, set where the meter is drawn",
};

describe("the web UI's stylesheets", () => {
  it("use only tokens something defines", () => {
    const defined = new Set<string>();
    for (const { text } of sheets) for (const m of uncomment(text).matchAll(/(--[a-zA-Z][\w-]*)\s*:/g)) defined.add(m[1]!);
    for (const m of webSource.matchAll(/["'`](--[a-zA-Z][\w-]*)["'`]/g)) defined.add(m[1]!);
    const prefixes = [...webSource.matchAll(/["'`](--[a-zA-Z][\w-]*-)\$\{/g)].map((m) => m[1]!);
    const unknown: string[] = [];
    for (const { name, text } of sheets) {
      const css = uncomment(text);
      for (const m of css.matchAll(/var\(\s*(--[\w-]+)/g)) {
        const token = m[1]!;
        if (defined.has(token) || token in UNDEFINED_ON_PURPOSE || prefixes.some((p) => token.startsWith(p))) continue;
        unknown.push(`${name}:${lineAt(css, m.index)} var(${token})`);
      }
    }
    // Nothing defines these, so the browser throws the declaration away. Use a token from tokens.css
    // (docs/ui.md section 3): --text / --text-2 / --muted-text for ink, --font-mono for code, --hover / --active for washes.
    expect(unknown).toEqual([]);
  });

  it("animate only with keyframes something defines", () => {
    const keyframes = new Set(sheets.flatMap(({ text }) => [...uncomment(text).matchAll(/@keyframes\s+([\w-]+)/g)].map((m) => m[1]!)));
    const keywords = /^(none|infinite|ease|ease-in|ease-out|ease-in-out|linear|both|forwards|backwards|alternate|alternate-reverse|reverse|normal|paused|running|step-start|step-end|inherit|initial|unset)$/;
    const unknown: string[] = [];
    for (const { name, text } of sheets) {
      for (const d of declarations(text)) {
        if (d.prop !== "animation" && d.prop !== "animation-name") continue;
        // Drop every function call (var(), cubic-bezier(), steps(), innermost first), then keep the bare words that are not keywords.
        let value = d.value;
        for (let before = ""; before !== value; ) [before, value] = [value, value.replace(/[\w-]*\([^()]*\)/g, " ")];
        const words = value.split(/[\s,]+/).filter((w) => /^[a-z][\w-]*$/i.test(w) && !keywords.test(w));
        for (const word of words) if (!keyframes.has(word)) unknown.push(`${name}:${d.line} ${word}`);
      }
    }
    expect(unknown).toEqual([]);
  });

  // The ratchet. A count may only go down: lower the number when you remove one.
  const RAW_COLOURS: Record<string, number> = {
    "banners-dialogs.css": 12,
    "composer.css": 6,
    "file-viewer.css": 1,
    "model-picker.css": 10,
    "responsive.css": 1,
    "settings.css": 1,
    "subagents.css": 1,
  };
  const RAW_DURATIONS: Record<string, number> = {
    "app-frame.css": 1,
    "approvals.css": 4,
    "banners-dialogs.css": 9,
    "board.css": 4,
    "chat-search.css": 2,
    "composer.css": 8,
    "composer-extras.css": 2,
    "context-panel.css": 2,
    "controls.css": 1,
    "conversation.css": 8,
    "file-viewer.css": 3,
    "fluid-progress.css": 4,
    "hero.css": 2,
    "jobs.css": 4,
    "loader.css": 1,
    "model-picker.css": 2,
    "opening-chat.css": 4,
    "responsive.css": 3,
    "ripple.css": 2,
    "session-card.css": 1,
    "settings.css": 1,
    "sidebar.css": 9,
    "side-pane.css": 1,
    "status-stack.css": 2,
    "subagents.css": 7,
    "terminal-shell.css": 1,
    "timeline.css": 2,
    "tool-card.css": 2,
    "unified-navigation.css": 1,
    "usage.css": 4,
    "usage-details.css": 6,
  };

  it("keep raw colours to the few each file already had", () => {
    const colour = /#[0-9a-fA-F]{3,8}\b|\b(?:rgb|hsl)a?\(\s*[\d.]/;
    const found = new Map<string, string[]>();
    for (const { name, text } of sheets) {
      // tokens.css is where colours are defined; a mask's #000 and a shadow's black carry no hue a theme should change.
      if (name === "tokens.css") continue;
      for (const d of declarations(text)) {
        if (/^(-webkit-)?mask|shadow$|^filter$/.test(d.prop) || !colour.test(d.value)) continue;
        found.set(name, [...(found.get(name) ?? []), `${name}:${d.line} ${d.prop}:${d.value.trim()}`]);
      }
    }
    const over = [...found].filter(([name, lines]) => lines.length > (RAW_COLOURS[name] ?? 0)).flatMap(([, lines]) => lines);
    // A new colour literal: use a token (--text, --surface, --accent, --ok, --warn, --danger, --hairline …) or mix one
    // with color-mix(in srgb, var(--token) N%, transparent), so light, dark and every base16 theme follow it.
    expect(over).toEqual([]);
    const shrunk = Object.entries(RAW_COLOURS).filter(([name, count]) => (found.get(name)?.length ?? 0) < count);
    // Fewer than recorded: lower the number above to the new count, so the one removed cannot come back.
    expect(shrunk.map(([name]) => `${name}: ${found.get(name)?.length ?? 0}`)).toEqual([]);
  });

  it("keep raw durations to the few each file already had", () => {
    const found = new Map<string, string[]>();
    for (const { name, text } of sheets) {
      // tokens.css and motion.css are where the clocks and the springs live.
      if (name === "tokens.css" || name === "motion.css") continue;
      for (const d of declarations(text)) {
        if (!/^(transition|animation)(-duration|-delay)?$/.test(d.prop)) continue;
        if (!(d.value.match(/(?<![\w-])\d*\.?\d+m?s\b/g) ?? []).some((t) => !/^0+(\.0+)?m?s$/.test(t))) continue;
        found.set(name, [...(found.get(name) ?? []), `${name}:${d.line} ${d.prop}:${d.value.trim()}`]);
      }
    }
    const over = [...found].filter(([name, lines]) => lines.length > (RAW_DURATIONS[name] ?? 0)).flatMap(([, lines]) => lines);
    // A new raw duration: take a clock from motion.css (--dur-press, --dur-hover, --dur-enter, --dur-open, --dur-spring …)
    // and a curve (--ease-out, or --spring for what a person touches), so reduced motion and the Motion setting reach it.
    expect(over).toEqual([]);
    const shrunk = Object.entries(RAW_DURATIONS).filter(([name, count]) => (found.get(name)?.length ?? 0) < count);
    expect(shrunk.map(([name]) => `${name}: ${found.get(name)?.length ?? 0}`)).toEqual([]);
  });
});
