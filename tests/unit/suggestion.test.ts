import path from "node:path";
import { chmodSync, mkdirSync, writeFileSync } from "node:fs";
import { afterEach, describe, expect, it } from "vitest";
import { ChatManager } from "../../src/server/chats/manager.js";
import type { Chat } from "../../src/server/chats/chat.js";
import { ClaudeAdapter } from "../../src/server/harness/claude.js";
import { CodexAdapter } from "../../src/server/harness/codex.js";
import { FakeAdapter } from "../../src/server/harness/fake.js";
import type { HarnessAdapter } from "../../src/server/harness/types.js";
import { MAX_SUGGESTION_CHARS, offerableSuggestion, promptSuggestionsEnabled } from "../../src/server/suggestion.js";
import { tempDir } from "../helpers/app.js";

const fixture = (name: string) => {
  const file = path.join(import.meta.dirname, "..", "fixtures", name);
  chmodSync(file, 0o755);
  return file;
};

const cleanups: Array<() => Promise<unknown>> = [];
afterEach(async () => {
  for (const clean of cleanups.splice(0)) await clean();
});

/** A chat on `adapter` with one viewer, as an open tab is; `on` is the setting. */
async function chatOn(adapter: HarnessAdapter, options: { on?: boolean; viewed?: boolean; unattended?: boolean; project?: string } = {}): Promise<Chat> {
  const project = options.project ?? tempDir("awui-suggest-");
  const manager = new ChatManager();
  manager.suggestions = () => options.on ?? true;
  const chat = await manager.create(adapter, { id: "w", path: project, name: "proj" }, undefined, options.unattended ? { unattended: true } : undefined);
  if (options.viewed ?? true) chat.subscribe({ send: () => undefined, close: () => undefined });
  cleanups.push(() => manager.shutdown().then(() => adapter.shutdown?.()));
  return chat;
}

async function until(predicate: () => boolean, ms = 8000) {
  const start = Date.now();
  while (!predicate()) {
    if (Date.now() - start > ms) throw new Error("timeout");
    await new Promise((r) => setTimeout(r, 10));
  }
}

const offered = (chat: Chat) => chat.snapshot().suggestion ?? null;
const resting = async (chat: Chat) => {
  await until(() => chat.status === "idle");
  await new Promise((r) => setTimeout(r, 60));
};

describe("offerableSuggestion", () => {
  it("keeps one line of words and drops the rest", () => {
    expect(offerableSuggestion("  run the\n tests ")).toBe("run the tests");
    expect(offerableSuggestion('"run the tests"')).toBe("run the tests");
    expect(offerableSuggestion("はい、お願いします")).toBe("はい、お願いします");
    for (const empty of ["", "  ", "—", "…", '""']) expect(offerableSuggestion(empty)).toBeNull();
    expect(offerableSuggestion("a".repeat(MAX_SUGGESTION_CHARS + 1))).toBeNull();
    // What awui itself writes into a chat is never a person's next message.
    expect(offerableSuggestion("[Task 12 finished] ok")).toBeNull();
    expect(offerableSuggestion("<memory>x</memory>")).toBeNull();
  });
});

describe("promptSuggestionsEnabled", () => {
  it("is off until config.yml says otherwise, and for a file that cannot be read", () => {
    const dir = tempDir("awui-suggest-config-");
    expect(promptSuggestionsEnabled(null)).toBe(false);
    expect(promptSuggestionsEnabled(dir)).toBe(false);
    writeFileSync(path.join(dir, "config.yml"), "prompt_suggestions: true\n");
    expect(promptSuggestionsEnabled(dir)).toBe(true);
    writeFileSync(path.join(dir, "config.yml"), "prompt_suggestions: [\n");
    expect(promptSuggestionsEnabled(dir)).toBe(false);
  });
});

describe("a chat's suggested next prompt", () => {
  it("arrives after a run and goes when the next one starts", async () => {
    const chat = await chatOn(new FakeAdapter());
    await chat.send("nextup", "normal");
    await until(() => offered(chat) !== null);
    expect(offered(chat)).toBe("Yes, run the tests and commit it");
    await chat.send("something else", "normal");
    expect(offered(chat)).toBeNull();
    await resting(chat);
    expect(offered(chat)).toBeNull();
  });

  it("asks nothing with the setting off or with nobody watching", async () => {
    for (const options of [{ on: false }, { viewed: false }]) {
      const chat = await chatOn(new FakeAdapter(), options);
      await chat.send("nextup", "normal");
      await resting(chat);
      expect(offered(chat)).toBeNull();
    }
  });
});

describe("the harnesses that suggest", () => {
  const claude = (home: string) =>
    new ClaudeAdapter({ command: fixture("fake-claude.mjs"), home, env: { ...process.env, CLAUDE_CONFIG_DIR: path.join(home, ".claude"), FAKE_CLAUDE_STATE: path.join(home, "state.json") } });
  const project = (home: string) => {
    mkdirSync(path.join(home, "proj"));
    return path.join(home, "proj");
  };

  it("shows Claude Code's own, and leaves the CLI alone for a routine or with the setting off", async () => {
    const home = tempDir("awui-suggest-claude-");
    const chat = await chatOn(claude(home), { project: project(home) });
    await chat.send("hello", "normal");
    await until(() => offered(chat) !== null);
    expect(offered(chat)).toBe("run the tests");
    for (const options of [{ on: false }, { unattended: true }]) {
      const other = tempDir("awui-suggest-claude-");
      const quiet = await chatOn(claude(other), { ...options, project: project(other) });
      await quiet.send("hello", "normal");
      await resting(quiet);
      expect(offered(quiet)).toBeNull();
    }
  }, 20_000);

  it("samples Codex's settled turn", async () => {
    const home = tempDir("awui-suggest-codex-");
    const codexHome = path.join(home, ".codex");
    const adapter = new CodexAdapter({ command: fixture("fake-codex.mjs"), home, env: { ...process.env, CODEX_HOME: codexHome, FAKE_CODEX_HOME: codexHome, FAKE_CODEX_STATE: path.join(home, "state.json") } });
    const chat = await chatOn(adapter, { project: project(home) });
    await chat.send("hello", "normal");
    await until(() => offered(chat) !== null);
    expect(offered(chat)).toBe("run the tests");
  }, 20_000);
});
