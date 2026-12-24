// C7 hibernation: the reaper parks (disposes) an idle chat that has stayed hidden —
// unviewed and unread — past its bounded clock, and the same native session reopens
// from its transcript: no second writer, no lost work.
import { afterEach, describe, expect, it, vi } from "vitest";
import { chmodSync, mkdirSync } from "node:fs";
import path from "node:path";
import { PiAdapter } from "../../src/server/harness/pi.js";
import { OmpAdapter } from "../../src/server/harness/omp.js";
import { DshAdapter } from "../../src/server/harness/dsh.js";
import { CodexAdapter } from "../../src/server/harness/codex.js";
import { OpenCodeAdapter } from "../../src/server/harness/opencode.js";
import { tempDir } from "../helpers/app.js";
import { ChatManager } from "../../src/server/chats/manager.js";
import type { ChatSubscriber } from "../../src/server/chats/chat.js";
import { FakeAdapter } from "../../src/server/harness/fake.js";

afterEach(() => {
  vi.useRealTimers();
});

const WORKSPACE = { id: "w", path: "/p", name: "p" };
/** The reaper is private (its cadence is the server's); tests call it directly. */
function asReaper(manager: ChatManager): { reap(): Promise<void> } {
	const reaper = (manager as unknown as { reap?: () => Promise<void> }).reap;
	if (!reaper) throw new Error("no reaper");
	return { reap: reaper.bind(manager) };
}
const viewer: ChatSubscriber = { send: () => undefined, close: () => undefined };
const until = async (check: () => boolean, ms = 5_000): Promise<void> => {
	const { promise, resolve } = Promise.withResolvers<void>();
	const end = Date.now() + ms;
	const tick = (): void => {
		if (check() || Date.now() >= end) resolve();
		else setTimeout(tick, 10);
	};
	tick();
	return promise;
};

describe("hibernation", () => {
	it("parks a hidden idle chat safely, then resumes the same native session with its transcript", async () => {
		const adapter = new FakeAdapter({ chunkDelayMs: 1 });
		const manager = new ChatManager();
		const parkedIds: string[] = [];
		manager.hibernate = { afterMs: 60_000, onParked: (chat) => parkedIds.push(chat.sessionId as string) };
		const { reap } = asReaper(manager);
		const chat = await manager.create(adapter, WORKSPACE);
		await chat.send("hello", "normal");
		await until(() => chat.status === "idle");
		const nativeId = chat.nativeId as string;
		// A live chat is never parked, however long it has been quiet.
		await reap();
		expect(chat.status).toBe("idle");

		// Past the clock with no viewer: parked, its session intact.
		chat.lastSeen = Date.now() - 10 * 60_000;
		await reap();
		expect(chat.status).toBe("disposed");
		expect(adapter.sessions.has(nativeId)).toBe(true);
		expect(parkedIds).toEqual([`${adapter.id}:${nativeId}`]);

		// The same native session reopens, its conversation present read-only.
		const resumed = await manager.resume(adapter, WORKSPACE, nativeId);
		expect(resumed.chatId).not.toBe(chat.chatId);
		expect(resumed.nativeId).toBe(nativeId);
		expect(resumed.userTurns()).toContain("hello");
		// The resumed chat is the only writer: no second one for this session.
		expect(manager.liveChatFor(adapter.id, nativeId)?.chatId).toBe(resumed.chatId);
		await manager.shutdown();
	});

	it("never parks a running chat, one waiting on an answer, or one holding deferred work", async () => {
		const adapter = new FakeAdapter({ chunkDelayMs: 1 });
		const manager = new ChatManager(60 * 60_000);
		manager.hibernate = { afterMs: 60_000 };
		const { reap } = asReaper(manager);

		// Mid-run: no park, no dispose.
		const running = await manager.create(adapter, WORKSPACE);
		await running.send("slow", "normal");
		running.lastSeen = Date.now() - 10 * 60_000;
		await reap();
		expect(running.status).toBe("running");
		await until(() => running.status === "idle");

		// A confirm request waiting: the child that can take the answer is the only place it goes.
		const asking = await manager.create(adapter, WORKSPACE);
		await asking.send("ask", "normal");
		await until(() => asking.pendingCount > 0);
		asking.lastSeen = Date.now() - 10 * 60_000;
		await reap();
		expect(asking.status).toBe("running");

		// A backgrounded shell whose async-result never arrived: the run settles with the job running on the row.
		const deferred = await manager.create(adapter, WORKSPACE);
		await deferred.send("orphanshell", "normal");
		await until(() => deferred.status === "idle" && deferred.hasDeferredWork);
		deferred.lastSeen = Date.now() - 10 * 60_000;
		await reap();
		expect(deferred.status).not.toBe("disposed");
		await manager.shutdown();
	});

	it("does not park a chat a viewer has seen, and parks again only after it goes hidden once more", async () => {
		const adapter = new FakeAdapter({ chunkDelayMs: 1 });
		const manager = new ChatManager();
		manager.hibernate = { afterMs: 60_000 };
		const { reap } = asReaper(manager);
		const chat = await manager.create(adapter, WORKSPACE);
		await chat.send("hello", "normal");
		await until(() => chat.status === "idle");
		// A viewer attached: seen as the finish lands, never parked while attached.
		const leave = chat.subscribe(viewer);
		chat.lastSeen = Date.now() - 10 * 60_000;
		await reap();
		expect(chat.status).toBe("idle");
		leave();
		// Just left, still inside the clock: it stays.
		await reap();
		expect(chat.status).toBe("idle");
		// Hidden past the clock once more: parked.
		chat.lastSeen = Date.now() - 10 * 60_000;
		await reap();
		expect(chat.status).toBe("disposed");
		await manager.shutdown();
	});

	it("does not park twice: the map no longer holds a parked chat, and a racing reopen waits on the same opening", async () => {
		const adapter = new FakeAdapter({ chunkDelayMs: 1, resumeDelayMs: 50 });
		const manager = new ChatManager();
		const parkedIds: string[] = [];
		manager.hibernate = { afterMs: 60_000, onParked: (chat) => parkedIds.push(chat.chatId) };
		const { reap } = asReaper(manager);
		const chat = await manager.create(adapter, WORKSPACE);
		await chat.send("hello", "normal");
		await until(() => chat.status === "idle");
		const nativeId = chat.nativeId as string;
		chat.lastSeen = Date.now() - 10 * 60_000;
		await reap();
		expect(parkedIds).toEqual([chat.chatId]);
		// Park again immediately: the chat is gone from the map, so nothing parks twice.
		await reap();
		expect(parkedIds).toEqual([chat.chatId]);

		// A reopen while another is in flight shares one opening: one chat, one writer.
		const [a, b] = await Promise.all([manager.resume(adapter, WORKSPACE, nativeId), manager.resume(adapter, WORKSPACE, nativeId)]);
		expect(a.chatId).toBe(b.chatId);
		expect(manager.list().filter((c) => c.nativeId === nativeId)).toHaveLength(1);
		await manager.shutdown();
	});

	it("an adapter without readTranscript never parks: no real resume, no park", async () => {
		const adapter = new FakeAdapter({ chunkDelayMs: 1, capabilities: { supportsResumeCommand: false } });
		const bare = adapter as Partial<Pick<FakeAdapter, "readTranscript">>;
		bare.readTranscript = undefined;
		const manager = new ChatManager();
		manager.hibernate = { afterMs: 60_000 };
		const { reap } = asReaper(manager);
		const chat = await manager.create(adapter, WORKSPACE);
		await chat.send("hello", "normal");
		await until(() => chat.status === "idle");
		chat.lastSeen = Date.now() - 10 * 60_000;
		await reap();
		expect(chat.status).toBe("idle");
		await manager.shutdown();
	});

	it("idle request survives until answered", async () => {
		const adapter = new FakeAdapter({ chunkDelayMs: 1 });
		const manager = new ChatManager();
		const parkedIds: string[] = [];
		manager.hibernate = { afterMs: 60_000, onParked: (chat) => parkedIds.push(chat.chatId) };
		const { reap } = asReaper(manager);
		const chat = await manager.create(adapter, WORKSPACE);
		await chat.send("hello", "normal");
		await until(() => chat.status === "idle");
		// An approval arriving on an idle status: the child that can take the answer must stay.
		chat.apply({ type: "request", request: { id: "req-1", kind: "confirm", title: "Approve this?" } as never });
		expect(chat.status).toBe("idle");
		chat.lastSeen = Date.now() - 10 * 60_000;
		await reap();
		expect(chat.status).toBe("idle");
		expect(parkedIds).toEqual([]);
		await manager.shutdown();
	});

	it("two readers keep ID cursor and transcript through sleep", async () => {
		const adapter = new FakeAdapter({ chunkDelayMs: 1 });
		const manager = new ChatManager(60 * 60_000);
		const chat = await manager.create(adapter, WORKSPACE);
		await chat.send("hello", "normal");
		await until(() => chat.status === "idle");
		const nativeId = chat.nativeId as string;
		const ids: number[] = [];
		const viewer = (): ChatSubscriber => ({ send: (id) => ids.push(id), close: () => undefined });
		const leaveA = chat.subscribe(viewer());
		const leaveB = chat.subscribe(viewer());
		const before = chat.snapshot().lastEventId;
		expect(await chat.tryPark()).toBe(true);
		expect(chat.status).toBe("idle");
		expect(chat.chatId).toBeTruthy();
		expect(chat.nativeId).toBe(nativeId);
		expect(chat.userTurns()).toContain("hello");
		expect(chat.subscriberCount).toBe(2);
		// Reads never wake or spawn.
		expect(chat.snapshot().lastEventId).toBeGreaterThanOrEqual(before);
		expect((await chat.commands()).length).toBeGreaterThan(0);
		expect(adapter.resumed).toHaveLength(0);
		// A send wakes once, keeping the same id and stream.
		await chat.send("again", "normal");
		expect(chat.chatId).toBeTruthy();
		expect(chat.nativeId).toBe(nativeId);
		expect(adapter.resumed).toHaveLength(1);
		expect(adapter.resumed[0]?.nativeId).toBe(nativeId);
		leaveA();
		leaveB();
		await manager.shutdown();
	});

	it("normal send wakes once with unsent settings", async () => {
		const adapter = new FakeAdapter({ chunkDelayMs: 1 });
		const manager = new ChatManager(60 * 60_000);
		const chat = await manager.create(adapter, WORKSPACE);
		await chat.send("hello", "normal");
		await until(() => chat.status === "idle");
		await chat.setConfig({ model: "fake/slow" });
		// Restore an older accepted model on the session before sleeping so wake must reapply the chat's setting.
		const session = adapter.sessions.get(chat.nativeId as string);
		if (session) session.savedConfig = { model: "fake/echo", thinkingLevel: "low" };
		expect(await chat.tryPark()).toBe(true);
		expect(chat.snapshot().config.model).toBe("fake/slow");
		await chat.send("after", "normal");
		await until(() => chat.status === "idle");
		expect(chat.snapshot().config.model).toBe("fake/slow");
		expect(chat.snapshot().items.some((i) => i.kind === "user" && i.text === "after")).toBe(true);
		await manager.shutdown();
	});

	it("passive reads never spawn", async () => {
		const adapter = new FakeAdapter({ chunkDelayMs: 1 });
		const manager = new ChatManager(60 * 60_000);
		const chat = await manager.create(adapter, WORKSPACE);
		await chat.send("hello", "normal");
		await until(() => chat.status === "idle");
		expect(await chat.tryPark()).toBe(true);
		const resumedBefore = adapter.resumed.length;
		chat.snapshot();
		await chat.commands();
		await chat.accounts();
		expect(adapter.resumed.length).toBe(resumedBefore);
		expect(chat.hasLive).toBe(false);
		await manager.shutdown();
	});

	it("old token and late events rejected", async () => {
		const adapter = new FakeAdapter({ chunkDelayMs: 1 });
		const manager = new ChatManager(60 * 60_000);
		manager.render = { baseUrl: "http://127.0.0.1:1" };
		const chat = await manager.create(adapter, WORKSPACE);
		await chat.send("hello", "normal");
		await until(() => chat.status === "idle");
		const oldToken = chat.render?.token;
		expect(oldToken).toBeTruthy();
		const generationBefore = chat.generation;
		expect(await chat.tryPark()).toBe(true);
		expect(chat.render).toBeUndefined();
		expect(manager.chatForRenderToken(oldToken as string)).toBeUndefined();
		expect(chat.generation).toBeGreaterThan(generationBefore);
		await chat.send("wake", "normal");
		await until(() => chat.status === "idle");
		expect(chat.render?.token).toBeTruthy();
		expect(chat.render?.token).not.toBe(oldToken);
		await manager.shutdown();
	});

	it("wrong ID or missing session sends nothing", async () => {
		const adapter = new FakeAdapter({ chunkDelayMs: 1, parkFailure: "wrong" });
		const manager = new ChatManager(60 * 60_000);
		const chat = await manager.create(adapter, WORKSPACE);
		await chat.send("hello", "normal");
		await until(() => chat.status === "idle");
		expect(await chat.tryPark()).toBe(true);
		const itemsBefore = chat.snapshot().items.length;
		await expect(chat.send("never", "normal")).rejects.toMatchObject({ code: "session_changed" });
		expect(chat.snapshot().items.length).toBe(itemsBefore);
		expect(chat.status).toBe("idle");
		await manager.shutdown();
	});

	it("compact first and rewind wake before mutation", async () => {
		const adapter = new FakeAdapter({ chunkDelayMs: 1 });
		const manager = new ChatManager(60 * 60_000);
		const chat = await manager.create(adapter, WORKSPACE);
		await chat.send("hello", "normal");
		await until(() => chat.status === "idle");
		expect(await chat.tryPark()).toBe(true);
		const resumedBefore = adapter.resumed.length;
		await chat.send("next", "normal", [], { compactFirst: true });
		await until(() => chat.status === "idle");
		expect(adapter.resumed.length).toBe(resumedBefore + 1);
		expect(chat.snapshot().items.some((i) => i.kind === "user" && i.text === "next")).toBe(true);
		expect(await chat.tryPark()).toBe(true);
		await chat.rewind(1, "rewritten");
		await until(() => chat.status === "idle");
		expect(adapter.resumed.length).toBe(resumedBefore + 2);
		expect(chat.snapshot().items.some((i) => i.kind === "user" && i.text === "rewritten")).toBe(true);
		await manager.shutdown();
	});

	it("failed wake sends nothing and says so", async () => {
		const adapter = new FakeAdapter({ chunkDelayMs: 1 });
		const manager = new ChatManager(60 * 60_000);
		const chat = await manager.create(adapter, WORKSPACE);
		await chat.send("hello", "normal");
		await until(() => chat.status === "idle");
		expect(await chat.tryPark()).toBe(true);
		// The session vanished from the store before a send arrives.
		adapter.sessions.delete(chat.nativeId as string);
		const before = chat.snapshot().items.length;
		const resumedBefore = adapter.resumed.length;
		await expect(chat.send("lost", "normal")).rejects.toMatchObject({ status: 404, code: "session_not_found" });
		expect(adapter.resumed.length).toBe(resumedBefore);
		expect(chat.snapshot().items.length).toBe(before);
		expect(chat.status).toBe("idle");
		expect(chat.parked).toBe(true);
		await manager.shutdown();
	});

	it("busy resume preserves the new request", async () => {
		const adapter = new FakeAdapter({ chunkDelayMs: 1 });
		const manager = new ChatManager(60 * 60_000);
		const chat = await manager.create(adapter, WORKSPACE);
		await chat.send("slow", "normal");
		await until(() => chat.status === "idle");
		expect(await chat.tryPark()).toBe(true);
		// Wake and a normal send behind it: the send's prompt is the one who wins admission.
		const [a, b] = await Promise.allSettled([chat.send("first", "normal"), chat.send("second", "normal")]);
		expect([a.status, b.status].filter((s) => s === "fulfilled").length).toBe(1);
		const winner = a.status === "fulfilled" ? "first" : "second";
		await until(() => chat.status === "idle");
		await until(() => chat.userTurns().includes(winner));
		expect(chat.userTurns()).toContain(winner);
		await manager.shutdown();
	});

	describe("adapter resume opt-ins", () => {
		const fixture = (name: string) => {
			const file = path.join(import.meta.dirname, "..", "fixtures", name);
			chmodSync(file, 0o755);
			return file;
		};
		const waitIdle = async (chat: { status: string }, ms = 8000) => {
			const end = Date.now() + ms;
			while (chat.status !== "idle" && Date.now() < end) await new Promise((r) => setTimeout(r, 10));
		};
		const parkAndWake = async (adapter: FakeAdapter | PiAdapter | OmpAdapter | DshAdapter | CodexAdapter | OpenCodeAdapter, ws: string) => {
			const manager = new ChatManager(60 * 60_000);
			const chat = await manager.create(adapter, { id: "w", path: ws, name: "ws" });
			await chat.send("hello", "normal");
			await waitIdle(chat);
			// The harness must say it can park this session, and parking releases the child.
			expect(await chat.canParkNow()).toBe(true);
			expect(await chat.tryPark()).toBe(true);
			await chat.send("after park", "normal");
			await waitIdle(chat);
			expect(chat.snapshot().items.some((i) => i.kind === "user" && i.text === "after park")).toBe(true);
			await manager.shutdown();
			await adapter.shutdown();
		};

		it("Pi --session resumes through wake", async () => {
			const project = tempDir("awui-pi-park-");
			const agent = path.join(project, "agent");
			const ws = path.join(project, "ws");
			mkdirSync(ws, { recursive: true });
			const adapter = new PiAdapter({ command: fixture("fake-pi.mjs"), env: { ...process.env, HOME: project, PI_CODING_AGENT_DIR: agent, FAKE_PI_STATE: path.join(project, "pi.jsonl") } });
			await parkAndWake(adapter, ws);
		});

		it("omp --resume file resumes through wake", async () => {
			const home = tempDir("awui-omp-park-");
			const ws = path.join(home, "ws");
			mkdirSync(ws, { recursive: true });
			const adapter = new OmpAdapter({ command: fixture("fake-omp.mjs"), agentDir: null, sessionDir: null, home, env: { ...process.env, HOME: home, FAKE_OMP_STATE: path.join(home, "omp.jsonl") } });
			await parkAndWake(adapter, ws);
		});

		it("DSH session/resume wakes the saved session", async () => {
			const home = tempDir("awui-dsh-park-");
			const dshHome = path.join(home, ".dsh");
			const ws = path.join(home, "ws");
			mkdirSync(ws, { recursive: true });
			const adapter = new DshAdapter({ command: fixture("fake-dsh.mjs"), home, env: { ...process.env, HOME: home, DSH_HOME: dshHome, FAKE_DSH_HOME: dshHome, FAKE_DSH_STATE: path.join(home, "dsh.json") } });
			await parkAndWake(adapter, ws);
		});

		it("Codex thread/resume wakes the durable thread", async () => {
			const home = tempDir("awui-codex-park-");
			const codexHome = path.join(home, ".codex");
			const ws = path.join(home, "ws");
			mkdirSync(ws, { recursive: true });
			const adapter = new CodexAdapter({ command: fixture("fake-codex.mjs"), home, env: { ...process.env, HOME: home, CODEX_HOME: codexHome, FAKE_CODEX_HOME: codexHome, FAKE_CODEX_STATE: path.join(home, "codex.jsonl") } });
			await parkAndWake(adapter, ws);
		});

		it("OpenCode session lookup wakes the saved session", async () => {
			const home = tempDir("awui-oc-park-");
			const ws = path.join(home, "ws");
			mkdirSync(ws, { recursive: true });
			const adapter = new OpenCodeAdapter({ command: fixture("fake-opencode.mjs"), env: { ...process.env, HOME: home, FAKE_OPENCODE_STATE: path.join(home, "oc.json") } });
			await parkAndWake(adapter, ws);
		});
	});
});
