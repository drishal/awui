// "Write with <agent>" in the GitHub panel: the chat's own harness drafts a pull request from the branch's changes in a
// hidden, read-only writer. The pure pieces (the answer's shape, the conversation notes) and the route end to end.
import { execFileSync } from "node:child_process";
import { writeFileSync } from "node:fs";
import path from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import type { ChatItem, ChatSnapshot, PrDraft, SessionsOverview } from "../../src/shared/protocol.js";
import { conversationNotes, parsePrDraft, prWriterPrompt, PR_WRITER_OPENING } from "../../src/server/pr-writer.js";
import { makeTestApp, openSse, signedIn, type TestApp } from "../helpers/app.js";

let t: TestApp | null = null;
afterEach(async () => {
  await t?.close();
  t = null;
});

describe("the pull-request writer's pieces", () => {
  it("reads TITLE/BODY, a fenced or bolded answer included, and refuses anything else", () => {
    expect(parsePrDraft("TITLE: Add a pane\nBODY:\n## Changes\n- one")).toEqual({ title: "Add a pane", body: "## Changes\n- one" });
    expect(parsePrDraft("```\n**TITLE:** \"Fix it\"\n**BODY:**\nBecause.\n```")).toEqual({ title: "Fix it", body: "Because." });
    expect(parsePrDraft("Here is a nice pull request for you.")).toBeNull();
    expect(parsePrDraft("TITLE:   \nBODY:\nx")).toBeNull();
    expect(parsePrDraft(`TITLE: ${"t".repeat(400)}\nBODY:\nx`)?.title).toHaveLength(200);
  });

  it("keeps the person's last prompts and the agent's last good answer, bounded", () => {
    const items = [
      ...Array.from({ length: 10 }, (_, n): ChatItem => ({ kind: "user", id: `u${n}`, text: `prompt ${n}` })),
      { kind: "assistant", id: "a1", text: "the answer", thinking: "", streaming: false },
      { kind: "assistant", id: "a2", text: "", thinking: "", streaming: false, error: "boom" },
    ] as ChatItem[];
    const notes = conversationNotes(items) ?? "";
    expect(notes).not.toContain("prompt 1\n");
    expect(notes).toContain("- prompt 2");
    expect(notes).toContain("- prompt 9");
    expect(notes).toContain("The agent's last answer:\nthe answer");
    expect(conversationNotes([])).toBeNull();
  });

  it("frames the branch's changes as data and names the one answer shape", () => {
    const prompt = prWriterPrompt({ project: "p", branch: "feat", base: "main", commits: "- one", stat: " a.ts | 2 +-", diff: "+x", diffCut: true, uncommitted: null, conversation: null });
    expect(prompt.startsWith(PR_WRITER_OPENING)).toBe(true);
    expect(prompt).toContain("against main");
    expect(prompt).toContain("Files changed:\n<<<\n a.ts | 2 +-\n>>>");
    expect(prompt).toContain("(cut: read the files for the rest)");
    expect(prompt).toContain("TITLE: <one line");
  });
});

describe("POST /api/chats/:id/pr-draft", () => {
  async function chatOnBranch(text = "add the greeting") {
    t = await makeTestApp();
    const app = t;
    const git = (...args: string[]) => execFileSync("git", args, { cwd: app.project, encoding: "utf8" });
    git("init", "-q", "-b", "main");
    git("config", "user.email", "test@example.invalid");
    git("config", "user.name", "test");
    writeFileSync(path.join(app.project, "a.txt"), "a\n");
    git("add", "a.txt");
    git("commit", "-qm", "base");
    git("checkout", "-qb", "greeting");
    writeFileSync(path.join(app.project, "b.txt"), "hello\n");
    writeFileSync(path.join(app.project, "c.txt"), "world\n");
    git("add", "b.txt", "c.txt");
    git("commit", "-qm", "Add the greeting");
    const agent = await signedIn(app);
    const ws = (await agent.post("/api/workspaces/open").send({ path: app.project })).body as { id: string };
    const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
    const sse = openSse(app, chat.chatId, agent.cookie);
    await sse.waitFor(() => sse.chatEvents().some((e) => e.type === "snapshot"));
    await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text });
    await sse.waitFor(() => sse.chatEvents().some((e) => e.type === "status" && e.status === "idle"));
    return { app, agent, chat, ws };
  }

  it("drafts with the chat's own harness from the branch's diff, in a writer nobody sees, and leaves the chat alone", async () => {
    const { app, agent, chat, ws } = await chatOnBranch();
    const before = app.manager.get(chat.chatId).snapshot().items.length;
    const res = await agent.post(`/api/chats/${chat.chatId}/pr-draft`).send({ base: "main" });
    expect(res.status).toBe(200);
    const draft = res.body as PrDraft;
    expect(draft).toMatchObject({ title: "Describe the work on greeting", base: "main", diffCut: false, writer: { harness: "fake", harnessName: "Fake" } });
    expect(draft.body).toContain("read 2 changed files");
    // The chat itself got no turn, and the writer is in no list.
    expect(app.manager.get(chat.chatId).snapshot().items.length).toBe(before);
    const overview = (await agent.get("/api/sessions")).body as SessionsOverview;
    const listed = overview.sessions.filter((s) => s.workspaceId === ws.id);
    expect(listed).toHaveLength(1);
    expect(app.manager.list().filter((c) => c.purpose === "pr-writer")).toHaveLength(0);
  });

  it("says why when the writer fails, answers off-shape, or there is no such base", async () => {
    const failed = await chatOnBranch("prfail please");
    const res = await failed.agent.post(`/api/chats/${failed.chat.chatId}/pr-draft`).send({ base: "main" });
    expect(res.status).toBe(502);
    expect(res.body.error).toMatch(/failed to write it/);
    await t?.close();
    const shaped = await chatOnBranch("prshape please");
    const off = await shaped.agent.post(`/api/chats/${shaped.chat.chatId}/pr-draft`).send({ base: "main" });
    expect(off.status).toBe(502);
    expect(off.body.error).toMatch(/did not answer with a title/);
    // An unknown base still has the conversation to go on: it reaches the writer (off-shape here) instead of a 409.
    const unknown = await shaped.agent.post(`/api/chats/${shaped.chat.chatId}/pr-draft`).send({ base: "nope" });
    expect(unknown.status).toBe(502);
    expect((await shaped.agent.post(`/api/chats/${shaped.chat.chatId}/pr-draft`).send({ base: "main; rm" })).status).toBe(400);
  });
});
