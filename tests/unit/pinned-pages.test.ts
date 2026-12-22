// Team page pins preserve an ordinary chat's stored documents. Routine renders
// and a room's settled portable projection append versions; revoking a page
// closes its guest link, and a guest never receives its chat's transcript.
import { afterEach, describe, expect, it } from "vitest";
import request from "supertest";
import { readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import { PAGE_MAX_PINS, PAGE_MAX_VERSIONS, type ChatSnapshot, type PageOwner, type PinnedPageView } from "../../src/shared/protocol.js";
import { PinnedPages } from "../../src/server/pinned-pages.js";
import { GuestStore } from "../../src/server/guests.js";
import { makeTestApp, signedIn, tempDir, type TestApp } from "../helpers/app.js";
import { botRuns, makeBot, makeRoom, openProject, waitRecords, waitUntil } from "../helpers/board.js";

let t: TestApp | null = null;
afterEach(async () => {
  await t?.close();
  t = null;
});

async function setup() {
  const app = t = await makeTestApp();
  const agent = await signedIn(app);
  const ws = await openProject(app, agent);
  const bot = await makeBot(agent, { name: "Atlas", harnessId: "fake" });
  const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id, botId: bot.id }).expect(201)).body as ChatSnapshot;
  await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "render" }).expect(202);
  await waitUntil(() => app.manager.get(chat.chatId).snapshot().items.some((item) => item.kind === "tool" && item.name === "render_html" && item.status === "done" && item.htmlRender));
  const page = app.manager.get(chat.chatId).snapshot().items.find((item) => item.kind === "tool" && item.htmlRender)?.kind === "tool"
    ? (app.manager.get(chat.chatId).snapshot().items.find((item) => item.kind === "tool" && item.htmlRender) as { htmlRender: { id: string } }).htmlRender
    : undefined;
  if (!page) throw new Error("the fake chat did not render a page");
  const owner: PageOwner = { kind: "bot", id: bot.id };
  const pin = async () => (await agent.post("/api/pages").send({ owner, chatId: chat.chatId, renderId: page.id }).expect(201)).body as PinnedPageView;
  return { app, agent, ws, bot, chat, page, owner, pin };
}

describe("pinned pages", () => {
  it("pins several pages, preserves and reads old versions, and unpins exactly one", async () => {
    const { app, agent, owner, chat, pin } = await setup();
    const first = await pin();
    expect(first.versions).toHaveLength(1);
    await waitUntil(() => app.manager.list()[0]!.status === "idle");
    await agent.post(`/api/chats/${app.manager.list()[0]!.chatId}/messages`).send({ text: "render again" }).expect(202);
    await waitUntil(() => app.manager.list()[0]!.status === "idle");
    const list = (await agent.get(`/api/team-pages/bot/${first.owner.id}`).expect(200)).body.pages as PinnedPageView[];
    expect(list).toHaveLength(1);
    expect(list[0]!.versions).toHaveLength(2);
    const old = await agent.get(`/api/pages/bot/${first.owner.id}/document/${first.renderId}`);
    expect(old.status).toBe(200);
    expect(old.text).toContain("Fake report");
    expect(old.headers["content-security-policy"]).toContain("sandbox allow-scripts allow-forms");
    await waitUntil(() => app.manager.get(chat.chatId).status === "idle");
    await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "render secondreport" }).expect(202);
    await waitUntil(() => app.manager.get(chat.chatId).snapshot().items.some((item) => item.kind === "tool" && item.htmlRender?.title === "Second report" && item.status === "done"));
    const secondRef = app.manager.get(chat.chatId).snapshot().items.find((item) => item.kind === "tool" && item.htmlRender?.title === "Second report");
    if (secondRef?.kind !== "tool" || !secondRef.htmlRender) throw new Error("no second report");
    await agent.post("/api/pages").send({ owner, chatId: chat.chatId, renderId: secondRef.htmlRender.id }).expect(201);
    expect((await agent.get(`/api/team-pages/bot/${owner.id}`)).body.pages).toHaveLength(2);
    // The picture of a version answers to the pin as the document does: an owned one gets as far as its body.
    const picture = (id: string) => agent.post(`/api/pages/bot/${first.owner.id}/document/${id}/preview`).send({});
    expect((await picture(first.renderId)).status).toBe(400);
    expect((await picture("0".repeat(32))).status).toBe(404);
    expect((await agent.delete(`/api/pages/bot/${first.owner.id}/${first.renderId}`)).status).toBe(200);
    expect((await agent.get(`/api/pages/bot/${first.owner.id}/document/${first.renderId}`)).status).toBe(404);
    expect(((await agent.get(`/api/team-pages/bot/${first.owner.id}`)).body.pages)).toHaveLength(1);
    // The original chat still owns and serves the document: unpin never edits a transcript.
    expect((await agent.get(`/api/chats/${app.manager.list()[0]!.chatId}/html-render/${first.renderId}`)).status).toBe(200);
  });

  it("persists multiple pins and caps pins and versions", async () => {
    const dir = tempDir("awui-pins-");
    const guests = new GuestStore(path.join(dir, "guest.json"));
    const store = PinnedPages.open(dir, () => 1_000);
    const owner = { kind: "bot" as const, id: "atlas" };
    for (let i = 0; i < PAGE_MAX_PINS; i++) {
      const hex = i.toString(16).padStart(32, "0");
      await store.pin(owner, { id: hex, title: `Report ${i}`, height: 200 }, guests);
    }
    await expect(store.pin(owner, { id: "f".repeat(32), title: "Extra", height: 200 }, guests)).rejects.toMatchObject({ code: "page_pin_limit" });
    for (let i = 1; i < 25; i++) await store.add(owner, { id: i.toString(16).padStart(32, "a"), title: "Report 0", height: 200 }, "routine", 1_100 + i);
    const persisted = store.list(owner, "0".repeat(32));
    expect(persisted.versions).toHaveLength(PAGE_MAX_VERSIONS);
    expect(persisted.versions[0]?.source).toBe("routine");
    expect(persisted.versions.at(-1)?.id).toBe((24).toString(16).padStart(32, "a"));
    expect((await store.forOwner(owner, guests))).toHaveLength(PAGE_MAX_PINS);
    const reloaded = PinnedPages.open(dir, () => 1_100);
    expect((await reloaded.forOwner(owner, guests)).map((page) => page.versions.length)).toContain(PAGE_MAX_VERSIONS);
    expect((await reloaded.forOwner({ kind: "bot", id: "other" }, guests))).toEqual([]);
  });

  it("adds a bot routine's render as a routine version, not a new pin", async () => {
    const { app, agent, ws, bot, pin } = await setup();
    await pin();
    const routine = (await agent.put("/api/routines").send({ name: "Nightly", prompt: "render a nightly report", harnessId: "fake", workspaceId: ws.id, cadence: { kind: "daily", hour: 9, minute: 0 }, botId: bot.id })).body as { id: string };
    const ran = await agent.post(`/api/routines/${routine.id}/run`).expect(202);
    await waitUntil(() => t?.manager.get(ran.body.chatId).status === "idle");
    const listed = (await agent.get(`/api/team-pages/bot/${bot.id}`)).body.pages as PinnedPageView[];
    expect(listed).toHaveLength(1);
    expect(listed[0]!.versions.at(-1)?.source).toBe("routine");
    expect(listed[0]!.versions).toHaveLength(2);
  });

  it("shares only the page documents, binds one browser, and closes on revoke", async () => {
    const { app, agent, owner, pin } = await setup();
    await pin();
    const link = (await agent.post(`/api/pages/bot/${owner.id}/${(await agent.get(`/api/team-pages/bot/${owner.id}`)).body.pages[0].renderId}/guests`).send({})).body as { guest: { id: string }; url: string };
    const token = link.url.slice("/page-guest/".length);
    expect(readFileSync(path.join(app.stateDir, "guest-sessions.json"), "utf8")).not.toContain(token);
    const guest = request.agent(app.server);
    expect((await guest.post("/api/page-guest/redeem").send({ token })).status).toBe(200);
    const meta = (await guest.get("/api/page-guest")).body as { page: PinnedPageView };
    expect(meta.page.versions).toHaveLength(1);
    const documented = await guest.get(`/api/page-guest/document/${meta.page.renderId}`);
    expect(documented.status).toBe(200);
    expect(documented.text).toContain("Fake report");
    expect(JSON.stringify(meta)).not.toContain("secret tool output");
    expect((await guest.get("/api/guest/history")).status).toBe(403);
    expect((await guest.post("/api/guest/messages").send({ text: "not allowed", requestId: "pageonly1" })).status).toBe(403);
    expect((await guest.get("/api/bootstrap")).status).toBe(401);
    expect((await request(app.server).post("/api/page-guest/redeem").send({ token })).body.code).toBe("guest_in_use");
    expect((await agent.delete(`/api/pages/bot/${owner.id}/${meta.page.renderId}/guests/${link.guest.id}`)).status).toBe(200);
    expect((await guest.get("/api/page-guest")).status).toBe(410);
    const again = (await agent.post(`/api/pages/bot/${owner.id}/${meta.page.renderId}/guests`).send({})).body as { url: string };
    expect((await guest.get("/api/page-guest")).status).toBe(410);
    expect((await agent.delete(`/api/pages/bot/${owner.id}/${meta.page.renderId}`)).status).toBe(200);
    expect((await request(app.server).post("/api/page-guest/redeem").send({ token: again.url.slice("/page-guest/".length) })).status).toBe(410);
  });

  it("requires a session for reads and boards.manage for each mutation", async () => {
    const app = t = await makeTestApp({ withPassword: true, lanHosts: ["192.168.1.50"] });
    const host = `192.168.1.50:${app.port}`;
    const signed = await request(app.server).post("/api/login").set("Host", host).send({ username: "alice", password: "correct horse battery" });
    const full = String((signed.headers["set-cookie"] as unknown as string[])[0]).split(";")[0]!;
    const invited = (await request(app.server).post("/api/invites").set("Host", host).set("Cookie", full).send({ name: "Reader", grants: ["chat.read"] })).body as { invite: { id: string }; secret: string };
    const limitedLogin = await request(app.server).post("/api/login").set("Host", host).send({ invite: invited.invite.id, inviteSecret: invited.secret });
    const limited = String((limitedLogin.headers["set-cookie"] as unknown as string[])[0]).split(";")[0]!;
    const calls = [
      ["get", "/api/team-pages/bot/atlas"],
      ["post", "/api/pages"],
      ["delete", "/api/pages/bot/atlas/00000000000000000000000000000000"],
      ["post", "/api/pages/bot/atlas/00000000000000000000000000000000/guests"],
      ["delete", "/api/pages/bot/atlas/00000000000000000000000000000000/guests/foo"],
    ] as const;
    for (const [method, url] of calls) {
      expect((await request(app.server)[method](url).set("Host", host)).status).toBe(401);
      const res = await request(app.server)[method](url).set("Host", host).set("Cookie", limited).send({ owner: { kind: "bot", id: "atlas" }, chatId: "no", renderId: "0".repeat(32) });
      if (method === "get") expect(res.status).toBe(404); // A valid reader session may look; it has no pin.
      else {
        expect(res.status).toBe(403);
        expect(res.body.grant).toBe("boards.manage");
      }
    }
  });
  it("serves the page-guest shell, not an API error", async () => {
    const webDir = tempDir("awui-page-shell-");
    writeFileSync(path.join(webDir, "index.html"), "<!doctype html><html><body>Page guest boot</body></html>");
    const app = t = await makeTestApp({ webDir });
    const page = await request(app.server).get("/page-guest/an-expiring-token");
    expect(page.status).toBe(200);
    expect(page.headers["content-type"]).toContain("text/html");
    expect(page.text).toContain("Page guest boot");
  });
});

describe("rooms and rendered pages", () => {
  it("collects only matching pages from a routine-triggered room turn", async () => {
    const { app, agent, ws, bot, pin } = await setup();
    const room = await makeRoom(agent, ws.id, [{ botId: bot.id, handle: "atlas" }]);
    const owner = { kind: "room" as const, id: room.room.id };
    // Create the room's initial pinned page from the ordinary bot chat, not by arming the room child.
    const root = await agent.post("/api/pages").send({ owner, chatId: app.manager.list()[0]!.chatId, renderId: app.manager.list()[0]!.snapshot().items.find((item) => item.kind === "tool" && item.htmlRender)?.kind === "tool" ? (app.manager.list()[0]!.snapshot().items.find((item) => item.kind === "tool" && item.htmlRender) as { htmlRender: { id: string } }).htmlRender.id : "" });
    expect(root.status).toBe(201);
    const routine = (await agent.put("/api/routines").send({ name: "Sync", prompt: "roomwork", harnessId: "fake", workspaceId: ws.id, cadence: { kind: "daily", hour: 9, minute: 0 }, roomId: room.room.id })).body as { id: string };
    await agent.post(`/api/routines/${routine.id}/run`).expect(202);
    await waitRecords(agent, room.room.id, (snapshot) => botRuns(snapshot).length > 0 && snapshot.activeTurn === null);
    await waitUntil(() => app.boards.pageStore.list(owner, root.body.renderId).versions.length === 2);
    const listed = app.boards.pageStore.list(owner, root.body.renderId);
    expect(listed.versions.at(-1)?.source).toBe("room");
    expect(app.manager.list().filter((chat) => chat.owner && chat.orchestration)).toHaveLength(0);
    await pin();
  });
});
