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
/** Advance the manager's monotonic idle clock alongside Date.now in a test. */
const ageIdle = (manager: ChatManager, ms: number) => {
  const now = Date.now() + ms;
  for (const chat of manager.list()) manager.setIdleSinceForTest(chat.chatId, (chat as unknown as { createdAt: number }).createdAt - ms);
};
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
		// A live chat inside the clock is never parked, however long it was quiet before working.
		manager.setIdleSinceForTest(chat.chatId, Date.now());
		await reap();
		expect(chat.status).toBe("idle");

		// Past the clock with no viewer: child parked, its session intact.
		chat.lastSeen = Date.now() - 10 * 60_000;
		manager.setIdleSinceForTest(chat.chatId, Date.now() - 10 * 60_000);
		await reap();
		expect(chat.status).toBe("idle");
		expect(chat.parked).toBe(true);
		expect(chat.hasLive).toBe(false);
		expect(adapter.sessions.has(nativeId)).toBe(true);
		expect(parkedIds).toEqual([]);

		// A send wakes the same chat, keeping its id and session, with no mark.
		await chat.send("again", "normal");
		await until(() => chat.status === "idle");
		expect(chat.chatId).toBeTruthy();
		expect(chat.nativeId).toBe(nativeId);
		expect(chat.userTurns()).toEqual(["hello", "again"]);
		expect(manager.liveChatFor(adapter.id, nativeId)?.chatId).toBe(chat.chatId);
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
		manager.setIdleSinceForTest(running.chatId, Date.now() - 10 * 60_000);
		await reap();
		expect(running.status).toBe("running");
		await until(() => running.status === "idle");

		// A confirm request waiting: the child that can take the answer is the only place it goes.
		const asking = await manager.create(adapter, WORKSPACE);
		await asking.send("ask", "normal");
		await until(() => asking.pendingCount > 0);
		asking.lastSeen = Date.now() - 10 * 60_000;
		manager.setIdleSinceForTest(asking.chatId, Date.now() - 10 * 60_000);
		await reap();
		expect(asking.status).toBe("running");

		// A backgrounded shell whose async-result never arrived: the run settles with the job running on the row.
		const deferred = await manager.create(adapter, WORKSPACE);
		await deferred.send("orphanshell", "normal");
		await until(() => deferred.status === "idle" && deferred.hasDeferredWork);
		deferred.lastSeen = Date.now() - 10 * 60_000;
		manager.setIdleSinceForTest(deferred.chatId, Date.now() - 10 * 60_000);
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
		// Hidden past the clock once more: child parked, the shell stays.
		chat.lastSeen = Date.now() - 10 * 60_000;
		manager.setIdleSinceForTest(chat.chatId, Date.now() - 10 * 60_000);
		await reap();
		expect(chat.parked).toBe(true);
		expect(chat.hasLive).toBe(false);
		// Final removal requires continuous absence without subscribers past 30 minutes.
		chat.unviewedSince = Date.now() - 31 * 60_000;
		manager.setIdleSinceForTest(chat.chatId, Date.now() - 31 * 60_000);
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
		manager.setIdleSinceForTest(chat.chatId, Date.now() - 10 * 60_000);
		await reap();
		expect(chat.parked).toBe(true);
		expect(parkedIds).toEqual([]);
		// The shell stays: another immediate sweep does not release it twice.
		await reap();
		expect(chat.parked).toBe(true);
		// Final automatic removal after 30 minutes without viewers sets the mark once.
		chat.unviewedSince = Date.now() - 31 * 60_000;
		manager.setIdleSinceForTest(chat.chatId, Date.now() - 31 * 60_000);
		await reap();
		expect(chat.status).toBe("disposed");
		expect(parkedIds).toEqual([chat.chatId]);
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
		// The shell can never wake again, so it closes and the session can be reopened as it is.
		await until(() => manager.list().length === 0);
		expect(chat.status).toBe("disposed");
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

	it("a chat that slept on a model now gone sends nothing until another is picked", async () => {
		const adapter = new FakeAdapter({ chunkDelayMs: 1 });
		const manager = new ChatManager(60 * 60_000);
		const chat = await manager.create(adapter, WORKSPACE);
		await chat.send("hello", "normal");
		await until(() => chat.status === "idle");
		expect(await chat.tryPark()).toBe(true);
		// The provider dropped the model while the chat slept.
		const slept = chat as unknown as { parkedConfig: { model: string | null } };
		slept.parkedConfig.model = "fake/gone";
		await expect(chat.send("lost", "normal")).rejects.toMatchObject({ code: "harness_init_failed", message: expect.stringContaining("no longer takes fake/gone") });
		await expect(chat.setConfig({ thinkingLevel: "low" })).rejects.toMatchObject({ code: "harness_init_failed" });
		expect(chat.parked).toBe(true);
		await chat.setConfig({ model: "fake/slow" });
		expect(chat.snapshot().config.model).toBe("fake/slow");
		await chat.send("after", "normal");
		await until(() => chat.status === "idle");
		expect(chat.userTurns()).toEqual(["hello", "after"]);
		// A pick that cannot wake the chat leaves it the model it slept on.
		expect(await chat.tryPark()).toBe(true);
		adapter.sessions.delete(chat.nativeId as string);
		await expect(chat.setConfig({ model: "fake/echo" })).rejects.toMatchObject({ code: "session_not_found" });
		expect(slept.parkedConfig.model).toBe("fake/slow");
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

	const settled = async (options: ConstructorParameters<typeof FakeAdapter>[0] = {}) => {
		const adapter = new FakeAdapter({ chunkDelayMs: 1, ...options });
		const manager = new ChatManager(60 * 60_000);
		const chat = await manager.create(adapter, WORKSPACE);
		await chat.send("hello", "normal");
		await until(() => chat.status === "idle");
		const live = () => (chat as unknown as { binding: { canPark: (cwd: string) => Promise<boolean>; listCommands: () => Promise<unknown[]> } }).binding;
		return { adapter, manager, chat, live };
	};

	it("a send that arrives while the harness is asked keeps its child", async () => {
		const { adapter, manager, chat, live } = await settled();
		const asked = Promise.withResolvers<boolean>();
		live().canPark = () => asked.promise;
		const parking = chat.tryPark();
		const sending = chat.send("wait for me", "normal");
		asked.resolve(true);
		expect(await parking).toBe(false);
		await sending;
		await until(() => chat.status === "idle");
		expect(adapter.resumed).toHaveLength(0);
		expect(chat.userTurns()).toContain("wait for me");
		await manager.shutdown();
	});

	it("work that begins while the command list is read keeps the child", async () => {
		const { manager, chat, live } = await settled();
		const listed = Promise.withResolvers<unknown[]>();
		live().listCommands = () => listed.promise;
		const parking = chat.tryPark();
		chat.addPendingDecision({ id: "dc-1", kind: "confirm", title: "Go on?" } as never);
		listed.resolve([]);
		expect(await parking).toBe(false);
		expect(chat.hasLive).toBe(true);
		expect(chat.pendingCount).toBe(1);
		await manager.shutdown();
	});

	it("a session another program carried on is not written: the chat closes for a fresh open", async () => {
		const { adapter, manager, chat } = await settled();
		expect(await chat.tryPark()).toBe(true);
		const nativeId = chat.nativeId as string;
		const session = adapter.sessions.get(nativeId);
		session?.messages.push(...session.messages.map((m) => ({ ...(m as object) })));
		await expect(chat.send("stale", "normal")).rejects.toMatchObject({ status: 409, code: "session_changed" });
		expect(adapter.resumed).toHaveLength(0);
		await until(() => manager.list().length === 0);
		const again = await manager.resume(adapter, WORKSPACE, nativeId);
		expect(again.userTurns()).toEqual(["hello", "hello"]);
		await manager.shutdown();
	});

	it("a wake that ran out of time is gone before the next one opens", async () => {
		const { manager, chat } = await settled();
		expect(await chat.tryPark()).toBe(true);
		const open = chat.wakeFactory as NonNullable<typeof chat.wakeFactory>;
		const slow = Promise.withResolvers<void>();
		const order: string[] = [];
		let calls = 0;
		chat.wakeFactory = async () => {
			calls += 1;
			const opened = await open();
			if (calls === 1) {
				await slow.promise;
				const dispose = opened.live.dispose.bind(opened.live);
				opened.live.dispose = async () => {
					order.push("late child closed");
					await dispose();
				};
			} else order.push("second child opened");
			return opened;
		};
		chat.wakeTimeoutMs = 30;
		await expect(chat.send("first try", "normal")).rejects.toMatchObject({ status: 502 });
		expect(chat.parked).toBe(true);
		chat.wakeTimeoutMs = 5_000;
		const retry = chat.send("second try", "normal");
		slow.resolve();
		await retry;
		expect(order).toEqual(["late child closed", "second child opened"]);
		await until(() => chat.status === "idle");
		expect(chat.userTurns()).toEqual(["hello", "second try"]);
		await manager.shutdown();
	});

	it("a warm chat asks its harness for commands every time, and a parked one answers with the last list", async () => {
		const { manager, chat, live } = await settled();
		live().listCommands = async () => [{ name: "one" }];
		expect((await chat.commands()).map((c) => c.name)).toEqual(["one"]);
		live().listCommands = async () => [{ name: "one" }, { name: "two" }];
		expect(await chat.commands()).toHaveLength(2);
		expect(await chat.tryPark()).toBe(true);
		expect(await chat.commands()).toHaveLength(2);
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
		const parkAndWake = async (adapter: FakeAdapter | PiAdapter | OmpAdapter | DshAdapter | CodexAdapter | OpenCodeAdapter, ws: string) => {
			const manager = new ChatManager(60 * 60_000);
			const chat = await manager.create(adapter, { id: "w", path: ws, name: "ws" });
			await chat.send("hello", "normal");
			// Pi can report idle before the separate agent_settled event arrives.
			await until(() => chat.status === "idle" && !chat.hasOutstandingWork, 8000);
			// The harness must say it can park this session, and parking releases the child.
			expect(await chat.tryPark()).toBe(true);
			await chat.send("after park", "normal");
			await until(() => chat.status === "idle" && !chat.hasOutstandingWork, 8000);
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

	describe("idle policy (age, pressure, final removal)", () => {
		const makeManager = (adapter: FakeAdapter, hibernate: { afterMs: number; maxLiveChats?: number; hibernateAfterExplicit?: boolean }) => {
			const manager = new ChatManager(30 * 60_000);
			manager.hibernate = hibernate;
			return manager;
		};

		it("ten live streams keep four warm then zero", async () => {
			const adapter = new FakeAdapter({ chunkDelayMs: 1 });
			const manager = makeManager(adapter, { afterMs: 10 * 60_000, maxLiveChats: 4 });
			const { reap } = asReaper(manager);
			const chats = [];
			for (let i = 0; i < 10; i++) {
				const chat = await manager.create(adapter, WORKSPACE);
				await chat.send(`hello ${i}`, "normal");
				await until(() => chat.status === "idle");
				chat.subscribe(viewer);
				chats.push(chat);
			}
			// All busy/active runtimes count: with 10 live and cap 4, pressure would release only safe idle children >=60s idle.
			for (const c of chats) manager.setIdleSinceForTest(c.chatId, Date.now() - 120_000);
			await reap();
			// Four remain warm, six released; all ten streams still open and readable.
			expect(chats.filter((c) => c.hasLive)).toHaveLength(4);
			expect(chats.filter((c) => c.parked)).toHaveLength(6);
			expect(chats.every((c) => c.status === "idle" && c.subscriberCount === 1)).toBe(true);
			// Release the remaining four to zero by lowering the cap (simulates pressure) or aging out with cap 0.
			manager.hibernate = { afterMs: 10 * 60_000, maxLiveChats: 0 };
			await reap();
			expect(chats.filter((c) => c.hasLive)).toHaveLength(4);
			// Age policy at 10 min releases the rest to zero.
			for (const c of chats) manager.setIdleSinceForTest(c.chatId, Date.now() - 11 * 60_000);
			await reap();
			expect(chats.filter((c) => c.hasLive)).toHaveLength(0);
			expect(chats.filter((c) => c.parked)).toHaveLength(10);
			await manager.shutdown();
		});

		it("all busy may exceed cap", async () => {
			const adapter = new FakeAdapter({ chunkDelayMs: 30 });
			const manager = makeManager(adapter, { afterMs: 10 * 60_000, maxLiveChats: 2 });
			const { reap } = asReaper(manager);
			const chats = [];
			for (let i = 0; i < 5; i++) {
				const chat = await manager.create(adapter, WORKSPACE);
				await chat.send("slow", "normal");
				chats.push(chat);
			}
			for (const c of chats) manager.setIdleSinceForTest(c.chatId, Date.now() - 120_000);
			await reap();
			// Busy chats are never evicted: all five stay live, above the cap.
			expect(chats.every((c) => c.hasLive)).toBe(true);
			await manager.shutdown();
		});

		it("stable tie and floor", async () => {
			const adapter = new FakeAdapter({ chunkDelayMs: 1 });
			const manager = makeManager(adapter, { afterMs: 10 * 60_000, maxLiveChats: 1 });
			const { reap } = asReaper(manager);
			const a = await manager.create(adapter, WORKSPACE);
			const b = await manager.create(adapter, WORKSPACE);
			await a.send("a", "normal");
			await b.send("b", "normal");
			await until(() => a.status === "idle" && b.status === "idle");
			// Same idle timestamp: tie-break by chat id; both under the 60 s floor must stay.
			const same = Date.now() - 30_000;
			manager.setIdleSinceForTest(a.chatId, same);
			manager.setIdleSinceForTest(b.chatId, same);
			await reap();
			expect(a.hasLive && b.hasLive).toBe(true);
			// Past the 60 s floor with same timestamp: oldest first, tie by chatId.
			// One reading of the clock: two could fall either side of a millisecond, and then there is no tie to break.
			const past = Date.now() - 120_000;
			manager.setIdleSinceForTest(a.chatId, past);
			manager.setIdleSinceForTest(b.chatId, past);
			await reap();
			const releasedFirst = [a, b].sort((x, y) => x.chatId.localeCompare(y.chatId))[0];
			expect(releasedFirst?.parked).toBe(true);
			expect([a, b].filter((c) => c.hasLive)).toHaveLength(1);
			await manager.shutdown();
		});

		it("configured 120 survives watched past 30", async () => {
			const adapter = new FakeAdapter({ chunkDelayMs: 1 });
			const manager = makeManager(adapter, { afterMs: 120 * 60_000, maxLiveChats: 0, hibernateAfterExplicit: true });
			const { reap } = asReaper(manager);
			const chat = await manager.create(adapter, WORKSPACE);
			await chat.send("hello", "normal");
			await until(() => chat.status === "idle");
			const leave = chat.subscribe(viewer);
			manager.setIdleSinceForTest(chat.chatId, Date.now() - 31 * 60_000);
			await reap();
			// Watched shell is not removed; and 120 min threshold is not reached yet.
			expect(chat.status).toBe("idle");
			expect(chat.hasLive).toBe(true);
			// Positive explicit 120 with no cap (cap 0) respects the owner's warm interval.
			manager.setIdleSinceForTest(chat.chatId, Date.now() - 121 * 60_000);
			await reap();
			expect(chat.parked).toBe(true);
			leave();
			await manager.shutdown();
		});

		it("zero keeps watched children", async () => {
			const adapter = new FakeAdapter({ chunkDelayMs: 1 });
			const manager = makeManager(adapter, { afterMs: 0, maxLiveChats: 4 });
			const { reap } = asReaper(manager);
			const chat = await manager.create(adapter, WORKSPACE);
			await chat.send("hello", "normal");
			await until(() => chat.status === "idle");
			chat.subscribe(viewer);
			manager.setIdleSinceForTest(chat.chatId, Date.now() - 60 * 60_000);
			await reap();
			expect(chat.status).toBe("idle");
			expect(chat.hasLive).toBe(true);
			expect(chat.parked).toBe(false);
			await manager.shutdown();
		});

		it("marks only after removal", async () => {
			const adapter = new FakeAdapter({ chunkDelayMs: 1 });
			const manager = makeManager(adapter, { afterMs: 60_000, maxLiveChats: 0 });
			const marked: string[] = [];
			manager.hibernate = { afterMs: 60_000, maxLiveChats: 0, onParked: (chat) => marked.push(chat.chatId) };
			const { reap } = asReaper(manager);
			const chat = await manager.create(adapter, WORKSPACE);
			await chat.send("hello", "normal");
			await until(() => chat.status === "idle");
			manager.setIdleSinceForTest(chat.chatId, Date.now() - 10 * 60_000);
			await reap();
			expect(chat.parked).toBe(true);
			// Release under viewers leaves no mark.
			expect(marked).toEqual([]);
			chat.unviewedSince = Date.now() - 31 * 60_000;
		manager.setIdleSinceForTest(chat.chatId, Date.now() - 31 * 60_000);
			await reap();
			expect(chat.status).toBe("disposed");
			expect(marked).toEqual([chat.chatId]);
			await manager.shutdown();
		});
	});
});
