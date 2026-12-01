// A handoff with a model-written briefing: the hidden, read-only writer chat, who writes it, the cut at 32 000
// characters, and every way it can fail (the summary from code goes instead, the source is never touched).
import { afterEach, describe, expect, it } from "vitest";
import { BRIEFING_MAX_CHARS } from "../../src/shared/handoff.js";
import { MAX_MESSAGE_CHARS, type ChatSnapshot, type HandoffResult, type SessionsOverview } from "../../src/shared/protocol.js";
import { FakeAdapter } from "../../src/server/harness/fake.js";
import { makeTestApp, openSse, signedIn, type TestApp } from "../helpers/app.js";

let t: TestApp | null = null;
afterEach(async () => {
  await t?.close();
  t = null;
});

const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
async function until(check: () => boolean, ms = 10_000) {
  for (const start = Date.now(); !check(); ) {
    if (Date.now() - start > ms) throw new Error("timed out");
    await wait(25);
  }
}

/** A chat that has had one turn (`text` is what was said: the words that steer the fake writer ride in it). */
async function sourceChat(options: Parameters<typeof makeTestApp>[0] = {}, text = "first tool question", harnessId = "fake") {
  t = await makeTestApp(options);
  const app = t;
  const agent = await signedIn(app);
  const ws = (await agent.post("/api/workspaces/open").send({ path: app.project })).body as { id: string };
  const chat = (await agent.post("/api/chats").send({ harnessId, workspaceId: ws.id })).body as ChatSnapshot;
  const sse = openSse(app, chat.chatId, agent.cookie);
  await sse.waitFor(() => sse.chatEvents().some((e) => e.type === "snapshot"));
  await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text });
  await sse.waitFor(() => sse.chatEvents().some((e) => e.type === "status" && e.status === "idle"));
  const handoff = (body: Record<string, unknown>, key?: string) => {
    const req = agent.post(`/api/chats/${chat.chatId}/handoff`);
    return (key ? req.set("Idempotency-Key", key) : req).send({ harness: "fake-b", how: "summary", writer: {}, ...body });
  };
  const firstMessage = (result: HandoffResult): string => {
    const first = app.manager.get(result.chatId).snapshot().items.find((i) => i.kind === "user");
    return first?.kind === "user" ? first.text : "";
  };
  const limited = (source: string) => app.limits.report({ id: `${source}-acct`, source, provider: "fake", windows: [], limited: true, at: Date.now() });
  const fakeB = app.registry.get("fake-b") as unknown as FakeAdapter;
  return { app, agent, chat, sse, handoff, firstMessage, limited, ws, fakeB };
}

describe("a handoff with a model-written briefing", () => {
  it("has the source's harness write it in a hidden chat without awui's tools, and sends it to the target as the first message", async () => {
    const { app, handoff, firstMessage, agent } = await sourceChat();
    const res = await handoff({ prompt: "now finish it" });
    expect(res.status).toBe(201);
    const result = res.body as HandoffResult;
    expect(result).toMatchObject({ how: "written", turns: 1, fallback: null, writer: { harness: "fake" } });
    const first = firstMessage(result);
    expect(first).toMatch(/^This conversation is continuing here from Fake \(project: proj\)\./);
    // By its name as the user knows it, not its id ("fake").
    expect(first).toContain("written by Fake (");
    expect(first).not.toContain("written by fake");
    expect(first).toContain("<briefing>\nFake writer briefing");
    for (const heading of ["Goal", "Done", "Decisions", "Files", "Next steps", "Pitfalls"]) expect(first).toContain(`## ${heading}`);
    expect(first.endsWith("continue with this request:\n\nnow finish it")).toBe(true);
    // The code-built record is not in it: the writer's briefing is.
    expect(first).not.toContain("<transcript>");
    // The writer chat is gone from the server, and only the source and the new chat are chats the user can see.
    expect(app.manager.list().filter((c) => c.purpose)).toHaveLength(0);
    expect(app.manager.list()).toHaveLength(2);
    // It got no awui tools (no way to delegate work or publish a page); an ordinary chat does.
    const writerOpen = app.fake.opened[1];
    const sourceOpen = app.fake.opened[0];
    expect(app.fake.opened).toHaveLength(2);
    expect(sourceOpen?.toolEnv?.AWUI_ORCH_TOKEN).toBeTruthy();
    expect(writerOpen?.toolEnv).toBeUndefined();
    // Its session stays in the harness's own store with a name that says what it was, and awui lists no such session.
    const stored = await app.fake.listSessions(app.project);
    expect(stored.map((s) => s.title)).toContain("Handoff summary · first tool question");
    const overview = (await agent.get("/api/sessions").query({ path: app.project })).body as SessionsOverview;
    expect(overview.sessions.some((s) => s.title.startsWith("Handoff summary"))).toBe(false);
    expect(overview.sessions.filter((s) => s.harnessId === "fake")).toHaveLength(1);
  });

  it("falls back to the summary built from code when the writer fails, and leaves the source open", async () => {
    const { app, handoff, firstMessage, chat } = await sourceChat({}, "brieffail please");
    const res = await handoff({ prompt: "carry on" });
    expect(res.status).toBe(201);
    const result = res.body as HandoffResult;
    expect(result.how).toBe("summary");
    expect(result.fallback).toMatch(/fake failed to write it: The fake writer failed/i);
    expect(result).not.toHaveProperty("writer");
    const first = firstMessage(result);
    expect(first).toContain("<transcript>");
    expect(first).toContain("User: brieffail please");
    expect(first.endsWith("continue with this request:\n\ncarry on")).toBe(true);
    // The source is as it was, and the writer is gone.
    expect(app.manager.get(chat.chatId).status).toBe("idle");
    expect(app.manager.list().filter((c) => c.purpose)).toHaveLength(0);
  });

  it("cuts a writer's 40 000 characters at the cap and still counts it as written", async () => {
    const { handoff, firstMessage } = await sourceChat({}, "brieflong please");
    const res = await handoff({});
    const result = res.body as HandoffResult;
    expect(result).toMatchObject({ how: "written", fallback: null });
    const first = firstMessage(result);
    const briefing = first.slice(first.indexOf("<briefing>\n") + "<briefing>\n".length, first.indexOf("\n</briefing>"));
    expect(briefing.length).toBeLessThanOrEqual(BRIEFING_MAX_CHARS);
    expect(briefing.length).toBeGreaterThan(BRIEFING_MAX_CHARS - 200);
    expect(briefing.endsWith("[… cut at 32 000 characters]")).toBe(true);
    expect(first.length).toBeLessThanOrEqual(MAX_MESSAGE_CHARS);
  });

  it("stops a writer that stops to ask a question, and sends the summary from code instead of pretending it wrote one", async () => {
    const { app, handoff, firstMessage, chat } = await sourceChat({ handoffWriterTimeoutMs: 20_000 }, "briefask please");
    const started = Date.now();
    const res = await handoff({ prompt: "carry on" });
    // It did not wait out the writer's two minutes (here twenty seconds) for an answer nobody could give.
    expect(Date.now() - started).toBeLessThan(10_000);
    const result = res.body as HandoffResult;
    expect(result.how).toBe("summary");
    expect(result.fallback).toBe("Fake stopped to ask a question");
    expect(result).not.toHaveProperty("writer");
    expect(firstMessage(result)).toContain("<transcript>");
    expect(firstMessage(result)).not.toContain("<briefing>");
    expect(app.manager.get(chat.chatId).status).toBe("idle");
    expect(app.manager.list().filter((c) => c.purpose)).toHaveLength(0);
  });

  it("stops a writer that does not finish in time and sends the summary from code, without hanging", async () => {
    const { app, handoff, chat } = await sourceChat({ handoffWriterTimeoutMs: 400 }, "briefslow please");
    const started = Date.now();
    const res = await handoff({});
    expect(Date.now() - started).toBeLessThan(10_000);
    const result = res.body as HandoffResult;
    expect(result.how).toBe("summary");
    expect(result.fallback).toMatch(/did not finish within \d+ s/);
    expect(app.manager.get(chat.chatId).status).toBe("idle");
    expect(app.manager.list().filter((c) => c.purpose)).toHaveLength(0);
  });

  it("has the target write it once the source is limited, with the model picked for the target", async () => {
    const { handoff, limited } = await sourceChat();
    limited("Fake");
    const res = await handoff({ model: "fake/slow" });
    const result = res.body as HandoffResult;
    expect(result).toMatchObject({ how: "written", fallback: null, writer: { harness: "fake-b", model: "fake/slow" } });
  });

  it("sends the summary from code, naming why, when both harnesses are limited", async () => {
    const { app, handoff, limited, fakeB } = await sourceChat();
    limited("Fake");
    limited("Fake B");
    const res = await handoff({});
    const result = res.body as HandoffResult;
    expect(result.how).toBe("summary");
    expect(result.fallback).toMatch(/Fake and Fake B have both reached a usage limit/);
    // Nothing was started to write it.
    expect(app.fake.opened).toHaveLength(1);
    expect(fakeB.opened).toHaveLength(1);
  });

  it("uses the harness and model the request names when it can write, and the default when it is limited", async () => {
    const { handoff, limited } = await sourceChat();
    const named = (await handoff({ writer: { harness: "fake-b", model: "fake/slow" } })).body as HandoffResult;
    expect(named.writer).toMatchObject({ harness: "fake-b", model: "fake/slow" });
    limited("Fake B");
    const again = (await handoff({ writer: { harness: "fake-b" } })).body as HandoffResult;
    // The named one is limited: the source's own writes it.
    expect(again.writer).toMatchObject({ harness: "fake" });
  });

  it("cuts the briefing to the room a long draft leaves, and skips the writer when there is none", async () => {
    const { app, handoff, firstMessage } = await sourceChat();
    const room = (await handoff({ prompt: "d".repeat(90_000) })).body as HandoffResult;
    expect(room.how).toBe("written");
    expect(firstMessage(room).length).toBeLessThanOrEqual(MAX_MESSAGE_CHARS);
    const opened = app.fake.opened.length;
    // Between "the summary from code still fits" and "a briefing fits beside it" is a narrow band of draft lengths.
    const none = (await handoff({ prompt: "d".repeat(99_600) })).body as HandoffResult;
    expect(none).toMatchObject({ how: "summary" });
    expect(none.fallback).toMatch(/no room/);
    // Nothing was spent on a writer that had nowhere to put its answer.
    expect(app.fake.opened.length).toBe(opened);
  });

  it("starts no writer for a chain step, or for a summary nobody asked a writer for", async () => {
    const { app, agent, chat, fakeB } = await sourceChat();
    await agent.put(`/api/chats/${chat.chatId}/chain`).send({ steps: [{ kind: "handoff", harness: "fake-b", prompt: "carry on" }] });
    // The step ran: a chat exists in the target harness, and it holds the step's text. Nothing is swallowed here.
    const moved = async () => app.manager.list().find((c) => c.harnessId === "fake-b");
    for (const start = Date.now(); !(await moved()); ) {
      if (Date.now() - start > 10_000) throw new Error("the chain's handoff never ran");
      await wait(25);
    }
    const target = (await moved()) as NonNullable<Awaited<ReturnType<typeof moved>>>;
    await until(() => target.snapshot().items.some((i) => i.kind === "user" && i.text === "carry on"));
    // No writer harness was opened for it (the source's one open is the source), and no hidden chat exists.
    expect(app.fake.opened).toHaveLength(1);
    expect(fakeB.opened).toHaveLength(0);
    expect(app.manager.list().filter((c) => c.purpose)).toHaveLength(0);
    const plain = await agent.post(`/api/chats/${chat.chatId}/handoff`).send({ harness: "fake-b", how: "summary" });
    expect(plain.status).toBe(201);
    expect((plain.body as HandoffResult).how).toBe("summary");
    expect(app.fake.opened).toHaveLength(1);
  });

  it("refuses a writer with a copy before anything is started", async () => {
    const { app, handoff } = await sourceChat();
    const res = await handoff({ how: "copy" });
    expect(res.status).toBe(400);
    expect(app.fake.opened).toHaveLength(1);
  });
});

describe("a briefing already paid for", () => {
  it("is used again when the target chat failed to start and the request is retried, with no second writer", async () => {
    const { app, handoff, firstMessage, fakeB } = await sourceChat();
    const real = fakeB.openChat.bind(fakeB);
    let tries = 0;
    fakeB.openChat = async (req) => {
      tries += 1;
      if (tries === 1) throw new Error("the target would not start");
      return real(req);
    };
    const first = await handoff({ prompt: "carry on" }, "writer-key-0003");
    expect(first.status).toBe(502);
    // The writer ran once, and was closed.
    expect(app.fake.opened).toHaveLength(2);
    const retry = await handoff({ prompt: "carry on" }, "writer-key-0003");
    expect(retry.status).toBe(201);
    const result = retry.body as HandoffResult;
    expect(result).toMatchObject({ how: "written", fallback: null, writer: { harness: "fake" } });
    expect(firstMessage(result)).toContain("<briefing>\nFake writer briefing");
    expect(app.fake.opened).toHaveLength(2);
    // Spent: a later handoff of the same chat asks a writer again.
    const again = await handoff({ prompt: "carry on" });
    expect((again.body as HandoffResult).how).toBe("written");
    expect(app.fake.opened).toHaveLength(3);
  });

  it("is not used for a different request (another draft)", async () => {
    const { app, handoff, fakeB } = await sourceChat();
    const real = fakeB.openChat.bind(fakeB);
    let tries = 0;
    fakeB.openChat = async (req) => {
      tries += 1;
      if (tries === 1) throw new Error("the target would not start");
      return real(req);
    };
    expect((await handoff({ prompt: "one" })).status).toBe(502);
    expect((await handoff({ prompt: "two" })).status).toBe(201);
    expect(app.fake.opened).toHaveLength(3);
  });
});

describe("a writer is read-only", () => {
  /** A harness that cannot be opened read-only, as Hermes, OpenCode, Grok, DSH and ACP cannot. */
  const noReadOnly = () => new FakeAdapter({ id: "fake-x", displayName: "Fake X", capabilities: { supportsReadOnlyOpen: false } });

  it("opens the writer with the read-only flag, and an ordinary chat without it", async () => {
    const { app, handoff } = await sourceChat();
    const result = (await handoff({})).body as HandoffResult;
    expect(result.how).toBe("written");
    expect(app.fake.opened).toHaveLength(2);
    expect(app.fake.opened[0]?.readOnly).toBe(false);
    expect(app.fake.opened[1]?.readOnly).toBe(true);
  });

  it("never opens a harness that cannot be read-only as the writer: the target writes instead", async () => {
    const x = noReadOnly();
    const { app, handoff } = await sourceChat({ extraHarnesses: [x] }, "first tool question", "fake-x");
    const result = (await handoff({ harness: "fake" })).body as HandoffResult;
    // The source's own harness is the default writer, but it cannot be one: the target stands in.
    expect(result).toMatchObject({ how: "written", writer: { harness: "fake" } });
    expect(x.opened).toHaveLength(1);
    expect(app.fake.opened.filter((o) => o.readOnly)).toHaveLength(1);
  });

  it("does not take a named writer that cannot be read-only either, and sends the summary from code when none can", async () => {
    const x = noReadOnly();
    const { app, handoff, fakeB } = await sourceChat({ extraHarnesses: [x] }, "first tool question", "fake-x");
    const named = (await handoff({ harness: "fake", writer: { harness: "fake-x" } })).body as HandoffResult;
    expect(named.writer?.harness).toBe("fake");
    // Now the target cannot either: no writer is started at all.
    (fakeB as unknown as { capabilities: { supportsReadOnlyOpen: boolean } }).capabilities.supportsReadOnlyOpen = false;
    (app.fake as unknown as { capabilities: { supportsReadOnlyOpen: boolean } }).capabilities.supportsReadOnlyOpen = false;
    const before = app.fake.opened.length;
    const none = (await handoff({ harness: "fake-b" })).body as HandoffResult;
    expect(none.how).toBe("summary");
    expect(none.fallback).toMatch(/read-only/);
    expect(app.fake.opened.length).toBe(before);
    expect(x.opened).toHaveLength(1);
  });

  it("falls through to a read-only target when the source is limited", async () => {
    const { handoff, limited } = await sourceChat();
    limited("Fake");
    expect(((await handoff({})).body as HandoffResult).writer?.harness).toBe("fake-b");
  });
});

describe("stopping a handoff that waits on its writer", () => {
  it("takes a Stop pressed while the source is still stopping, before the writer starts, and makes no chat", async () => {
    // The source's own stop is slow (as a real harness settling is): the window between the request and the writer.
    t = await makeTestApp({ fakeStopDelayMs: 600 });
    const app = t;
    const agent = await signedIn(app);
    const ws = (await agent.post("/api/workspaces/open").send({ path: app.project })).body as { id: string };
    const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
    const sse = openSse(app, chat.chatId, agent.cookie);
    await sse.waitFor(() => sse.chatEvents().some((e) => e.type === "snapshot"));
    await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "slow work" });
    await sse.waitFor(() => app.manager.get(chat.chatId).status === "running");
    const first = agent.post(`/api/chats/${chat.chatId}/handoff`).send({ harness: "fake-b", how: "summary", writer: {}, prompt: "carry on" }).then((r) => r);
    // The handoff is waiting out the source's stop, and no writer has been opened yet.
    await sse.waitFor(() => app.manager.get(chat.chatId).status === "stopping");
    expect(app.fake.opened).toHaveLength(1);
    const stop = await agent.delete(`/api/chats/${chat.chatId}/handoff`);
    expect(stop.status).toBe(202);
    const res = await first;
    expect(res.status).toBe(409);
    expect(res.body.code).toBe("handoff_stopped");
    // No new chat, no writer left running, and the source is free again.
    expect(app.manager.list().filter((c) => c.harnessId === "fake-b")).toHaveLength(0);
    expect(app.manager.list().filter((c) => c.purpose)).toHaveLength(0);
    expect(app.fake.opened).toHaveLength(1);
    expect(app.manager.get(chat.chatId).status).toBe("idle");
    // A handoff that asked for no writer is still nothing to stop, at the same point in its own run (a new chat,
    // as the fake's stop delay is spent once per chat).
    const other = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
    await agent.post(`/api/chats/${other.chatId}/messages`).send({ text: "slow work" });
    await until(() => app.manager.get(other.chatId).status === "running");
    const copy = agent.post(`/api/chats/${other.chatId}/handoff`).send({ harness: "fake-b", how: "copy" }).then((r) => r);
    await until(() => app.manager.get(other.chatId).status === "stopping");
    expect((await agent.delete(`/api/chats/${other.chatId}/handoff`)).status).toBe(404);
    expect((await copy).status).toBe(201);
    sse.close();
  });

  it("stops the writer and makes no chat, no summary, and no second writer, and answers the handoff 409", async () => {
    const { app, agent, chat, handoff } = await sourceChat({ handoffWriterTimeoutMs: 60_000 }, "briefslow please");
    const first = handoff({ prompt: "carry on" }).then((r) => r);
    await until(() => app.fake.opened.length === 2);
    const stop = await agent.delete(`/api/chats/${chat.chatId}/handoff`);
    expect(stop.status).toBe(202);
    const res = await first;
    expect(res.status).toBe(409);
    expect(res.body.code).toBe("handoff_stopped");
    // No new chat, no summary sent anywhere, the writer closed, the source as it was.
    expect(app.manager.list().filter((c) => c.harnessId === "fake-b")).toHaveLength(0);
    expect(app.manager.list().filter((c) => c.purpose)).toHaveLength(0);
    expect(app.fake.opened).toHaveLength(2);
    expect(app.manager.get(chat.chatId).status).toBe("idle");
    // Nothing is running now.
    expect((await agent.delete(`/api/chats/${chat.chatId}/handoff`)).status).toBe(404);
    // The stop left no guard behind: the chat can be handed off again (a copy here, which needs no writer).
    expect((await agent.post(`/api/chats/${chat.chatId}/handoff`).send({ harness: "fake-b", how: "copy" })).status).toBe(201);
  });

  it("counts a Stop that came while the writer was cleaning up, after it had its briefing: no chat, no summary", async () => {
    // The writer's rename (one of the steps before it is closed) takes a moment, as closing a real child does.
    const slow = new FakeAdapter({ id: "fake-slow", displayName: "Fake Slow Close", renameDelayMs: 900, chunkDelayMs: 2 });
    const { app, agent, chat, handoff } = await sourceChat({ extraHarnesses: [slow], handoffWriterTimeoutMs: 60_000 }, "first tool question", "fake-slow");
    const first = handoff({ prompt: "carry on" }).then((r) => r);
    // The writer has answered and is idle: what is left is its cleanup.
    await until(() => app.manager.list().some((c) => c.purpose && c.status === "idle" && c.snapshot().items.some((i) => i.kind === "assistant" && i.text.length > 0)));
    // Past the writer's own wait loop (it looks every 25 ms), so it has its briefing and is inside the rename.
    await wait(200);
    const stop = await agent.delete(`/api/chats/${chat.chatId}/handoff`);
    expect(stop.status).toBe(202);
    const res = await first;
    expect(res.status).toBe(409);
    expect(res.body.code).toBe("handoff_stopped");
    expect(app.manager.list().filter((c) => c.harnessId === "fake-b")).toHaveLength(0);
    expect(app.manager.list().filter((c) => c.purpose)).toHaveLength(0);
    // The briefing the writer finished is still held, so a retry does not pay for a second writer.
    const opened = slow.opened.length;
    const retry = await handoff({ prompt: "carry on" });
    expect(retry.status).toBe(201);
    expect((retry.body as HandoffResult).how).toBe("written");
    expect(slow.opened.length).toBe(opened);
  });

  it("is a 404 when nothing is running, and for a handoff that has no writer to stop", async () => {
    const { agent, chat } = await sourceChat();
    expect((await agent.delete(`/api/chats/${chat.chatId}/handoff`)).status).toBe(404);
    const done = await agent.post(`/api/chats/${chat.chatId}/handoff`).send({ harness: "fake-b", how: "copy" });
    expect(done.status).toBe(201);
    expect((await agent.delete(`/api/chats/${chat.chatId}/handoff`)).status).toBe(404);
  });
});

describe("a writer's session is hidden on every path", () => {
  it("hides one whose id came only with its prompt, though the writer timed out", async () => {
    const late = new FakeAdapter({ id: "fake-late", displayName: "Fake Late", lateSessionId: true, chunkDelayMs: 2 });
    const { app, agent, handoff } = await sourceChat({ extraHarnesses: [late], handoffWriterTimeoutMs: 300 }, "briefslow please", "fake-late");
    const result = (await handoff({})).body as HandoffResult;
    expect(result.how).toBe("summary");
    expect(result.fallback).toMatch(/did not finish/);
    // The writer's session is in its harness's own store (it got a prompt) and is none of the user's.
    const stored = await late.listSessions(app.project);
    expect(stored).toHaveLength(2);
    const overview = (await agent.get("/api/sessions").query({ path: app.project })).body as SessionsOverview;
    expect(overview.sessions.filter((s) => s.harnessId === "fake-late")).toHaveLength(1);
  });

  it("hides one whose request was refused, too", async () => {
    const late = new FakeAdapter({ id: "fake-late", displayName: "Fake Late", lateSessionId: true, chunkDelayMs: 2 });
    const { app, agent, handoff } = await sourceChat({ extraHarnesses: [late] }, "brieffail please", "fake-late");
    const result = (await handoff({})).body as HandoffResult;
    expect(result.fallback).toMatch(/failed to write it/);
    const overview = (await agent.get("/api/sessions").query({ path: app.project })).body as SessionsOverview;
    expect(overview.sessions.filter((s) => s.harnessId === "fake-late")).toHaveLength(1);
  });
});

describe("a retry of a handoff that waits on a writer", () => {
  it("waits for the first request and gets its chat, however long the usual wait is", async () => {
    const { handoff } = await sourceChat({ handoffWriterTimeoutMs: 900, handoffWaitMs: 5_000 }, "briefslow please");
    const first = handoff({}, "writer-key-0001").then((r) => r);
    await wait(150);
    const retry = handoff({}, "writer-key-0001").then((r) => r);
    const [one, two] = [await first, await retry];
    expect(one.status).toBe(201);
    expect(two.status).toBe(201);
    expect(two.headers["idempotent-replay"]).toBe("true");
    expect((two.body as HandoffResult).chatId).toBe((one.body as HandoffResult).chatId);
  });

  it("is told it is still running when the route's wait is shorter than the writer", async () => {
    const { handoff } = await sourceChat({ handoffWriterTimeoutMs: 900, handoffWaitMs: 100 }, "briefslow please");
    const first = handoff({}, "writer-key-0002").then((r) => r);
    await wait(150);
    const retry = await handoff({}, "writer-key-0002");
    expect(retry.status).toBe(409);
    expect(retry.body.code).toBe("request_in_progress");
    expect((await first).status).toBe(201);
  });
});
