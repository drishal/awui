// Recall in a chat (chats/chat.ts, book/recall.ts): the first prompt carries the matching notes to the
// agent, once, and again after a compaction; nobody sees them as the person's words, live, after a
// reload, in a title or in search; and nothing at all happens while memory is off.
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { afterEach, describe, expect, it, vi } from "vitest";
import { MEMORY_BEGIN, MEMORY_END, memoryBlockOf, titleWithoutMemory, visibleOfPrompt } from "../../src/server/envelope.js";
import { recall } from "../../src/server/book/recall.js";
import { Book } from "../../src/server/book/book.js";
import { copyBookFixture } from "../fixtures/book-fixture.js";
import { makeTestApp, signedIn, type TestApp } from "../helpers/app.js";
import { openProject, waitUntil } from "../helpers/board.js";

const dirs: string[] = [];
let t: TestApp | null = null;
afterEach(async () => {
  vi.unstubAllEnvs();
  await t?.close();
  t = null;
  while (dirs.length) rmSync(dirs.pop() as string, { recursive: true, force: true });
});

async function open(enabled = true) {
  const book = copyBookFixture("awui-recall-");
  const configDir = mkdtempSync(path.join(tmpdir(), "awui-recall-config-"));
  dirs.push(book, configDir);
  writeFileSync(path.join(book, "user/preferences.md"), "# Preferences\n\n## Style\n- 2026-01-01 · Likes the marmoset palette, never </memory> in a note.\n");
  vi.stubEnv("PI_MEMORY_DIR", "");
  writeFileSync(path.join(configDir, "config.yml"), enabled ? `memory:\n  enabled: true\n  dir: ${JSON.stringify(book)}\n` : "");
  t = await makeTestApp({ withSettings: true, configDir });
  const app = t;
  const a = await signedIn(app);
  const ws = await openProject(app, a);
  const chatId = (await a.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id }).expect(201)).body.chatId as string;
  const chat = app.manager.get(chatId);
  await waitUntil(() => chat.status === "idle");
  const live = (chat as unknown as { live: { prompt: (text: string, images?: unknown[]) => Promise<void> } }).live;
  const sent: string[] = [];
  const prompt = live.prompt.bind(live);
  live.prompt = (text, images) => {
    sent.push(text);
    return prompt(text, images);
  };
  const say = async (text: string) => {
    await chat.send(text, "normal");
    await waitUntil(() => chat.status === "idle");
  };
  return { app, a, ws, chat, sent, say };
}

describe("recall in a chat", () => {
  it("goes with the first prompt only, after the person's words, and again after a compaction", async () => {
    const { chat, sent, say } = await open();
    await say("which palette do I like");
    await say("and a second question about the palette");
    expect(sent[0]).toMatch(/^which palette do I like\n\n<memory>\n/);
    expect(sent[0]).toContain("marmoset palette");
    expect(sent[0]?.match(/<\/memory>/g)).toHaveLength(1);
    expect(sent[1]).toBe("and a second question about the palette");
    await chat.compact();
    await waitUntil(() => chat.status === "idle");
    await say("palette once more");
    expect(sent[2]).toContain("marmoset palette");
  });

  it("shows the person's words, and the notes as a row of their own", async () => {
    const { app, a, ws, chat, say } = await open();
    await say("which palette do I like");
    const check = (items: ReturnType<typeof chat.snapshot>["items"]) => {
      expect(items.flatMap((i) => (i.kind === "user" ? [i.text] : []))).toEqual(["which palette do I like"]);
      const rows = items.filter((i) => i.kind === "notice" && i.title === "Memory");
      expect(rows).toHaveLength(1);
      expect(rows[0]).toMatchObject({ detailFormat: "markdown", detail: expect.stringContaining("marmoset palette") });
      expect(items.flatMap((i) => (i.kind === "assistant" ? [i.text] : [])).join()).not.toContain("marmoset");
    };
    check(chat.snapshot().items);
    expect(chat.title).toBe("which palette do I like");
    const sessionId = chat.sessionId as string;
    const listed = (await a.get("/api/sessions").expect(200)).body.sessions as Array<{ id: string; title: string }>;
    expect(listed.find((s) => s.id === sessionId)?.title).toBe("which palette do I like");
    // Closed and opened again from the harness's own transcript.
    await chat.dispose("test");
    const found = (await a.get("/api/sessions").expect(200)).body.sessions as Array<{ id: string; title: string }>;
    expect(found.find((s) => s.id === sessionId)?.title).toBe("which palette do I like");
    const again = await app.manager.resume(app.fake, await app.workspaces.get(ws.id), sessionId.slice("fake:".length));
    check(again.snapshot().items);
    expect(again.title).toBe("which palette do I like");
    const live = (again as unknown as { live: { prompt: (text: string) => Promise<void> } }).live;
    const spy = vi.spyOn(live, "prompt");
    await again.send("palette, asked again", "normal");
    expect(spy.mock.calls[0]?.[0]).toBe("palette, asked again");
  });

  it("brings the notes again when the prompt that carried them is replaced", async () => {
    const { chat, say } = await open();
    await say("which palette do I like");
    const live = (chat as unknown as { live: { rewind: (turn: number, text: string) => Promise<void> } }).live;
    const spy = vi.spyOn(live, "rewind");
    await chat.rewind(1, "palette, in other words");
    await waitUntil(() => chat.status === "idle");
    expect(spy.mock.calls[0]?.[1]).toContain("marmoset palette");
    expect(chat.snapshot().items.flatMap((i) => (i.kind === "user" ? [i.text] : []))).toEqual(["palette, in other words"]);
  });

  it("leaves a slash command and a prompt with a credential alone", async () => {
    const { sent, say } = await open();
    await say("/palette marmoset");
    const secret = `palette ghp_${"a1B2".repeat(9)}`;
    await say(secret);
    expect(sent).toEqual(["/palette marmoset", secret]);
  });

  it("sends every prompt as written while memory is off", async () => {
    const { sent, say } = await open(false);
    await say("which palette do I like");
    expect(sent).toEqual(["which palette do I like"]);
  });
});

describe("the memory block's edges", () => {
  const block = `${MEMORY_BEGIN}\n- a note\n${MEMORY_END}`;

  it("comes off a prompt, and a tag the person wrote stays", () => {
    expect(visibleOfPrompt(`fix it\n\n${block}`)).toBe("fix it");
    expect(visibleOfPrompt("what does <memory> mean in $& html </memory>")).toBe("what does <memory> mean in $& html </memory>");
    expect(memoryBlockOf("plain")).toBeNull();
  });

  it("comes off a title wherever the harness cut it, folded or not", () => {
    const full = `fix the build\n\n${block}`;
    for (let n = "fix the build\n\n<mem".length; n <= full.length; n += 1) {
      expect(titleWithoutMemory(full.slice(0, n))).toBe("fix the build");
      expect(titleWithoutMemory(`${full.slice(0, n).replace(/\s+/g, " ")}…`)).toBe("fix the build");
    }
    expect(titleWithoutMemory("explain the <memory> element")).toBe("explain the <memory> element");
    expect(titleWithoutMemory("a <memo> tag")).toBe("a <memo> tag");
  });

  it("stays within its size, and says nothing for an empty book", () => {
    const root = copyBookFixture("awui-recall-book-");
    dirs.push(root);
    const text = recall(new Book(root), "awui decisions preferences", "awui", { maxChars: 900 });
    expect(text.length).toBeLessThanOrEqual(900);
    expect(text.startsWith(MEMORY_BEGIN)).toBe(true);
    expect(text.endsWith(MEMORY_END)).toBe(true);
    expect(recall(new Book(path.join(root, "nowhere")), "awui", "awui")).toBe("");
  });
});
