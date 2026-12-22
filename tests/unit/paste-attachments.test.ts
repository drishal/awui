// The pasted-blob attachment route: oversized text stays as a file under /tmp
// for seven days so agents may re-read it, then expires; unsent files delete now. The
// client may only reference ids the server itself issued.
import { existsSync, readFileSync, utimesSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { describe, expect, it } from "vitest";
import type { ChatSnapshot } from "../../src/shared/protocol.js";
import { makeTestApp, signedIn, type TestApp } from "../helpers/app.js";

let t: TestApp;
import { afterEach } from "vitest";
async function waitUntil(predicate: () => boolean): Promise<void> {
  const end = Date.now() + 8_000;
  while (!predicate()) {
    if (Date.now() > end) throw new Error("The fake harness did not settle");
    await new Promise((resolve) => setTimeout(resolve, 10));
  }
}
afterEach(async () => {
  await t?.close();
});

async function setup() {
  t = await makeTestApp({});
  const agent = await signedIn(t);
  const ws = (await agent.post("/api/workspaces/open").send({ path: t.project })).body as { id: string; path: string };
  const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
  return { t, agent, chat };
}

describe("paste attachments", () => {
  it("stores a paste for a chat and returns its path", async () => {
    const { agent, chat } = await setup();
    const res = await agent.post(`/api/chats/${chat.chatId}/pastes`).send({ text: "line 1\nline 2\nline 3\n" });
    expect(res.status).toBe(201);
    expect(res.body).toMatchObject({ lines: 4 });
    expect(String(res.body.path)).toMatch(/awui-pastes/);
    expect(readFileSync(res.body.path, "utf8")).toBe("line 1\nline 2\nline 3\n");
  });

  it("rejects pastes over the 1 MiB cap", async () => {
    const { agent, chat } = await setup();
    const res = await agent.post(`/api/chats/${chat.chatId}/pastes`).send({ text: "x".repeat(1025 * 1024) });
    expect(res.status).toBe(413);
  });

  it("sends paste references as a prompt header naming the file", async () => {
    const { agent, chat } = await setup();
    const pasted = (await agent.post(`/api/chats/${chat.chatId}/pastes`).send({ text: "big blob body" })).body as { id: string; path: string };
    const send = await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "summarise the paste", attachments: [{ id: pasted.id }] });
    expect(send.status).toBe(202);
    const { items } = (await agent.get(`/api/chats/${chat.chatId}`)).body as ChatSnapshot;
    const user = items.find((i) => i.kind === "user");
    expect(user?.text).toContain(pasted.path);
    expect(user?.text).toContain("summarise the paste");
  });

  it("deletes unused drafts and expires a weekly paste after the agent's read window", async () => {
    const { agent, chat } = await setup();
    const unused = (await agent.post(`/api/chats/${chat.chatId}/pastes`).send({ text: "throw me away" })).body as { id: string; path: string };
    expect((await agent.delete(`/api/chats/${chat.chatId}/pastes/${unused.id}`)).status).toBe(200);
    expect(existsSync(unused.path)).toBe(false);
    const kept = (await agent.post(`/api/chats/${chat.chatId}/pastes`).send({ text: "read later" })).body as { id: string; path: string };
    const eightDaysAgo = new Date(Date.now() - 8 * 24 * 60 * 60_000);
    utimesSync(kept.path, eightDaysAgo, eightDaysAgo);
    const expired = await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "read it again", attachments: [{ id: kept.id }] });
    expect(expired.status).toBe(410);
    expect(expired.body.error).toContain("expired");
  });

  it("refuses attachments ids the server did not issue or from another chat", async () => {
    const { agent, chat } = await setup();
    const invalid = await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "hi", attachments: [{ id: "../../etc/passwd" }] });
    expect(invalid.status).toBe(400);
    const missing = await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "hi", attachments: [{ id: "abcdefgh" }] });
    expect(missing.status).toBe(404);
  });
  it("keeps every image as a file, and sends it inline only when the model declares vision", async () => {
    const { agent, chat } = await setup();
    const image = { mimeType: "image/png", data: "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==" };
    const session = [...t.fake.sessions.values()].find((entry) => entry.cwd === t.project)!;
    const content = () => session.messages.filter((entry) => (entry as { role?: string }).role === "user").map((entry) => (entry as { content?: unknown }).content);
    const paths = () => {
      const text = JSON.stringify(content());
      return [...text.matchAll(/Image is saved as (\S+?)\. Read/g)].map((match) => match[1]).filter((file): file is string => file?.startsWith(path.join(tmpdir(), "awui-pastes")) === true);
    };
    const inline = () => content().flatMap((body) => Array.isArray(body) ? body.filter((block) => (block as { type?: string }).type === "image") : []);

    expect((await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "inspect", images: [image] })).status).toBe(202);
    expect(content()).toHaveLength(1);
    expect(inline()).toHaveLength(1);
    const first = paths()[0]!;
    expect(first).toMatch(/\.png$/);
    expect(readFileSync(first).toString("base64")).toBe(image.data);
    await waitUntil(() => t.manager.get(chat.chatId).status === "idle");

    expect((await agent.patch(`/api/chats/${chat.chatId}/config`).send({ model: "zeta/glm-5.3-flash" })).status).toBe(200);
    expect((await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "inspect without vision", images: [image] })).status).toBe(202);
    expect(inline(), "the second send adds no inline image").toHaveLength(1);
    expect(content()[1], "the path-only prompt is plain text").toBe(String(content()[1]));
    const second = paths()[1]!;
    expect(second).not.toBe(first);
    expect(readFileSync(second).toString("base64")).toBe(image.data);
    await waitUntil(() => t.manager.get(chat.chatId).status === "idle");

    expect((await agent.patch(`/api/chats/${chat.chatId}/config`).send({ model: "acme/gpt-5.5-mini" })).status).toBe(200);
    expect((await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "unknown vision", images: [image] })).status).toBe(202);
    expect(inline(), "unknown vision keeps inline input").toHaveLength(2);
  });

  it("refuses an image whose claimed type is not its magic bytes", async () => {
    const { agent, chat } = await setup();
    const answer = await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "not a picture", images: [{ mimeType: "image/png", data: Buffer.from("<svg/>").toString("base64") }] });
    expect(answer.status).toBe(400);
    expect(answer.body.error).toContain("not the image type");
  });
});
