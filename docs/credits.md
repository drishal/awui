# Credits

The interface borrows patterns, not code, from five MIT-licensed projects:

- **[DeepSeek Harness](https://github.com/deepseek-ai/deepseek-harness)** (© 2026 DeepSeek):
  - plain answers with user bubbles;
  - the "Worked for …" process fold and its one-line disclosure rows;
  - the tool input/output card;
  - the composer card with settings inside and the centred empty-chat composer;
  - approvals in the composer;
  - the context ring and the turn rail;
  - the model picker anchored to the composer, with pinned provider headings;
  - the neutral built-in palette.
- **[OpenCode](https://github.com/anomalyco/opencode)** (© 2025 opencode): tool counts on the fold line, changed files per turn, the Deny / Approve button order, and model search that ignores punctuation, with recents.
- **[Hermes Desktop](https://github.com/NousResearch/hermes-agent/tree/main/apps/desktop)** (© 2025 Nous Research):
  - "flat, not boxed";
  - the model picker's "Current" line;
  - the composer status stack, now the sections of awui's status island;
  - stacked approval cards;
  - red reserved for real failures;
  - chat text size separate from page zoom;
  - the bottom status bar;
  - an animated loader instead of "Loading…".
- **[T3 Code](https://github.com/pingdotgg/t3code)** (© 2026 T3 Tools Inc.):
  - the compact-before-send chip and the *Needs you* inbox;
  - ↑ prompt recall, list continuation, and the prompt stash in the composer;
  - find in chat and search in project;
  - the proposed-plan card, the usage-limit recovery banner, and editing queued messages;
  - the session hover card, prompt links, and the count of what needs you in the title;
  - an agent-page visual self-check, with a screenshot its caller can inspect rather than an editable artifact host.
- **[MonoCode](https://github.com/nickkies/monocode)** (© 2026 Nick): isolated work trees for independent agent comparisons, explicit project terminal recovery, and choosing which adoptable result to keep.

The built binary uses Bun's native `Bun.Terminal`; source/Node uses `@lydell/node-pty` (both native PTY/ConPTY), while libghostty-vt (below) draws a workspace's interactive shell inside a separately trusted iframe. Playwright provides isolated Chromium screenshot capture. These are actual runtime dependencies, not concept-only borrowings; their installed package licenses remain distinct.

direnv's icon is **[direnv's own logo](https://github.com/direnv/direnv-logo)** (© 2015 Peter Waller, [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)), its shapes simplified to 16 px, each in one flat colour.

## The terminal's engine

The terminal panel's screen is **[libghostty-vt](https://github.com/ghostty-org/ghostty)** (MIT, © 2024 Mitchell Hashimoto and Ghostty contributors), Ghostty's terminal emulator as a library. The official 1.0.2 WebAssembly build is vendored unmodified in `src/web/terminal/` (with its licence in `GHOSTTY-LICENSE`); `scripts/fetch-ghostty-vt.mjs` re-downloads it and checks its SHA-256. `src/web/terminal/vt.ts` is awui's own binding over its C API. The idea of reading every struct layout from the module's `ghostty_type_json()` at load, and of turning a JavaScript function into a table entry with a tiny hand-assembled module, comes from reading **[aurigax-ai/ghostty-web](https://github.com/aurigax-ai/ghostty-web)** (MIT); no code was copied, and its renderer, selection and addon layers are not used. The module also carries Unicode character-property data (Ghostty generates its tables from the Unicode Character Database at build time, and the module embeds a `UnicodeVersion` marker), which comes under the [Unicode License v3](https://www.unicode.org/license.txt). This is the small build; its own build report (`ghostty_build_info`) says SIMD is off, so the SIMD helper libraries Ghostty can use (Highway, simdutf) are not in it on that evidence. Image decoding for the kitty graphics protocol (Wuffs) was not checked.

## Not included (by design)

Profiles, voice, side agents, browser editing of auth, settings, trust, or theme files, a remote file editor, direct provider APIs, a second database, a full session-tree UI (only the active branch is shown), a generic ACP adapter (designed for, not built), public deploy or Funnel, telemetry, and share links.
