import { chmodSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import request from "supertest";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import type { AcpAgentConfig } from "../../src/server/config.js";
import { AcpAdapter, liveAcpAdapterChildren } from "../../src/server/harness/acp.js";
import { liveAcpChildren } from "../../src/server/harness/acp-client.js";
import type { LiveChat } from "../../src/server/harness/types.js";
import { commandsFound, commandIsFile } from "../../src/server/acp-command-detection.js";
import { acpDetectSchema, type ServerSettings } from "../../src/shared/protocol.js";
import { makeTestApp, PASS, signedIn, type TestApp, USER } from "../helpers/app.js";
const script = path.join(import.meta.dirname, "..", "fixtures", "fake-acp.mjs");
chmodSync(script, 0o755);

let t: TestApp;
const close: Array<() => Promise<void>> = [];
/** The chats a test opened on its own agents, and the agents themselves, torn down after it. */
const chats: LiveChat[] = [];
const agents: AcpAdapter[] = [];

beforeEach(async () => {
  // Another test's output cap may leave the shared fixture non-executable.
  // Each test starts with the runnable ACP fixture its state-independent cases expect.
  chmodSync(script, 0o755);
  t = await makeTestApp({ withSettings: true });
});

afterEach(async () => {
  for (const chat of chats.splice(0)) await chat.dispose();
  for (const adapter of agents.splice(0)) await adapter.shutdown();
  for (const done of close.splice(0)) await done();
  await t.close();
});

/** config.yml in the test server's settings folder (the folder exists, the file does not). */
function config(yaml: string): void {
  const dir = path.join(t.root, "settings");
  mkdirSync(dir, { recursive: true });
  writeFileSync(path.join(dir, "config.yml"), yaml);
}

/** A live chat of this agent, as one of awui's own chats opens it: its child belongs to the agent's key. */
async function liveChat(agent: AcpAgentConfig): Promise<LiveChat> {
  const adapter = new AcpAdapter(agent, { home: t.root, stateDir: path.join(t.root, "state") });
  agents.push(adapter);
  const live = await adapter.openChat({ cwd: t.project });
  chats.push(live);
  return live;
}

describe("the ACP agents settings route", () => {
  it("tests a saved agent's session readiness and reports what it advertises, and leaves no child", async () => {
    config(`harnesses:\n  acp:\n    - id: acp-fake\n      command: ${script}\n`);
    const agent = await signedIn(t);
    const res = await agent.post("/api/settings/acp/test").send({ id: "acp-fake" }).expect(200);
    expect(res.body).toEqual({
      agentName: "Fake ACP",
      version: "0.9.1",
      resume: true,
      replay: true,
      images: true,
      mcpHttp: true,
      authMethods: ["agent-login", "api-key"],
      ready: true,
      needsSignIn: false,
      signInMethods: [{ id: "agent-login", name: "Sign in with the agent" }, { id: "api-key", name: "API key" }],
      warnings: [],
    });
    expect(liveAcpChildren()).toBe(0);
  });

  it("detects only executable files and PATH commands, without paths or a command's arguments", async () => {
    const agent = await signedIn(t);
    commandIsFile("/bin/sh"); // the fixture is executable for the route tests.
    const missing = path.join(t.root, "not-an-agent");
    const res = await agent.post("/api/settings/acp/detect").send({ commands: ["/bin/sh", missing] }).expect(200);

    expect(res.body).toEqual({ found: { ["/bin/sh"]: true, [missing]: false } });
    expect(res.text).toContain("/bin/sh"); // the browser sends the token; the server returns only its verdict.
    expect(JSON.stringify(res.body)).not.toContain(import.meta.dirname);
    const pathResult = await agent.post("/api/settings/acp/detect").send({ commands: [process.execPath] }).expect(200);
    expect(pathResult.body).toEqual({ found: { [process.execPath]: true } });
    const noArgs = await agent.post("/api/settings/acp/detect").send({ commands: ["node --version"] }).expect(400);
    expect(noArgs.body.code).toBe("invalid_request");
    const tooMany = await agent.post("/api/settings/acp/detect").send({ commands: Array.from({ length: 33 }, (_, i) => `unknown-${i}`) }).expect(400);
    expect(tooMany.body.code).toBe("invalid_request");
    expect((await agent.post("/api/settings/acp/detect").send({ commands: [] })).status).toBe(400);
    expect((await agent.post("/api/settings/acp/detect").send({ commands: [""] })).status).toBe(400);
    expect((await agent.post("/api/settings/acp/detect").send({ commands: ["nonexistent-acp-command"] })).body).toEqual({ found: { "nonexistent-acp-command": false } });
  });

  it("refuses a remote device's command detection and ACP saves, but permits ordinary settings", async () => {
    await t.close();
    const LAN = "192.168.1.50";
    t = await makeTestApp({ withSettings: true, withPassword: true, lanHosts: [LAN] });
    const local = await signedIn(t);
    const configFile = path.join(t.root, "settings", "config.yml");
    // A minimal valid settings file gives the read-back comparison a baseline.
    mkdirSync(path.dirname(configFile), { recursive: true });
    writeFileSync(configFile, "port: 4783\n");
    const before = readFileSync(configFile, "utf8");
    const host = `${LAN}:${t.port}`;
    const cookie = String((await request(t.server).post("/api/login").set("Host", host).send({ username: USER, password: PASS })).headers["set-cookie"] as unknown as string[]).split(";")[0] as string;
    const theirs = (await request(t.server).get("/api/settings").set("Host", host).set("Cookie", cookie).expect(200)).body as ServerSettings;
    expect(theirs.launchEditable).toBe(false);
    // The same process-localness class as a launch edit; loopback alone is not enough.
    const remoteDetection = await request(t.server).post("/api/settings/acp/detect").set("Host", host).set("Cookie", cookie).send({ commands: [script] });
    expect(remoteDetection.status).toBe(403);
    expect(remoteDetection.body.code).toBe("local_only");
    const remoteSave = await request(t.server).put("/api/settings").set("Host", host).set("Cookie", cookie).send({ acpAgents: [{ id: "custom", command: script }] });
    expect(remoteSave.status).toBe(403);
    expect(remoteSave.body.code).toBe("local_only");
    expect(readFileSync(configFile, "utf8")).toBe(before);
    const ordinarySave = await request(t.server).put("/api/settings").set("Host", host).set("Cookie", cookie).send({ host: "0.0.0.0", username: USER, password: PASS });
    // Keep the existing LAN listener and its test login; this is not an ACP-agent command write.
    expect((await local.put("/api/settings").send({ acpAgents: [{ id: "custom", command: script }] })).status).toBe(200);
    expect(readFileSync(configFile, "utf8")).toContain(script);
    expect(ordinarySave.status, `ordinary write response: ${JSON.stringify(ordinarySave.body)}`).toBe(200);
  });

  it("validates command detection tokens without starting a program", () => {
    expect(acpDetectSchema.safeParse({ commands: ["gemini", "npx"] }).success).toBe(true);
    expect(acpDetectSchema.safeParse({ commands: ["gemini --acp"] }).success).toBe(false);
    expect(acpDetectSchema.safeParse({ commands: [] }).success).toBe(false);
    expect(acpDetectSchema.safeParse({ commands: [""] }).success).toBe(false);
    expect(acpDetectSchema.safeParse({ commands: Array.from({ length: 33 }, (_, i) => `unknown-${i}`) }).success).toBe(false);
    expect(acpDetectSchema.safeParse({ commands: Array.from({ length: 32 }, (_, i) => `unknown-${i}`) }).success).toBe(true);
    expect(commandsFound(["/app/does-not-exist/acp-agent"])).toEqual({ found: { "/app/does-not-exist/acp-agent": false } });
  });

  it("tests a saved agent through session/new and reports that it needs sign-in, without a child left", async () => {
    config(`harnesses:\n  acp:\n    - id: acp-sign-in\n      command: ${script}\n      env:\n        FAKE_ACP_AUTH_REQUIRED: "1"\n`);
    const agent = await signedIn(t);
    const res = await agent.post("/api/settings/acp/test").send({ id: "acp-sign-in" });
    expect(res.body, `response ${res.status}: ${JSON.stringify(res.body)}`).toMatchObject({ ready: false, needsSignIn: true });
    expect(res.body).toEqual({
      agentName: "Fake ACP",
      version: "0.9.1",
      resume: true,
      replay: true,
      images: true,
      mcpHttp: true,
      authMethods: ["agent-login", "api-key"],
      needsSignIn: true,
      ready: false,
      signInMethods: [{ id: "agent-login", name: "Sign in with the agent" }, { id: "api-key", name: "API key" }],
      warnings: [],
    });
    expect(liveAcpChildren()).toBe(0);
  });

  it("names an entry config.yml does not have", async () => {
    config("port: 4783\n");
    const agent = await signedIn(t);
    const missing = await agent.post("/api/settings/acp/test").send({ id: "nope" }).expect(404);
    expect(missing.body.code).toBe("unknown_acp_agent");
  });

  it("reports a handshake that never came as a bounded reason, without the child's stderr", async () => {
    config(`harnesses:\n  acp:\n    - id: acp-broken\n      command: ${path.join(t.root, "no-such-agent")}\n`);
    const agent = await signedIn(t);
    const res = await agent.post("/api/settings/acp/test").send({ id: "acp-broken" }).expect(502);
    expect(res.body.code).toBe("acp_handshake_failed");
    expect(String(res.body.error)).toMatch(/could not start/);
    expect(String(res.body.error)).not.toContain(script);
  });

  it("answers how an agent that died ended, never the secret it printed on stderr", async () => {
    config(`harnesses:\n  acp:\n    - id: acp-dying\n      command: ${script}\n      env:\n        FAKE_ACP_DIE_ON_INIT: sk-not-a-real-secret\n`);
    const agent = await signedIn(t);
    const res = await agent.post("/api/settings/acp/test").send({ id: "acp-dying" }).expect(502);
    expect(res.body.code).toBe("acp_handshake_failed");
    expect(String(res.body.error)).toBe("acp-dying exited before it answered the initialize handshake (exit code 7)");
    expect(JSON.stringify(res.body)).not.toContain("sk-not-a-real-secret");
    expect(liveAcpChildren()).toBe(0);
  });

  /**
   * A chat of the agent being tested keeps its own child: the Test's handshake is its own, and
   * shutting a throwaway adapter down must not reach the children of a live chat.
   */
  it("leaves a live chat of the agent it tests running", async () => {
    const state = path.join(t.root, "live.json");
    config(`harnesses:\n  acp:\n    - id: acp-live\n      command: ${script}\n`);
    const live = await liveChat({ id: "acp-live", name: "acp-live", command: script, args: [], env: { FAKE_ACP_STATE: state }, authMethod: null });
    expect(liveAcpAdapterChildren("acp-live")).toBe(1);
    const agent = await signedIn(t);
    await agent.post("/api/settings/acp/test").send({ id: "acp-live" }).expect(200);
    expect(liveAcpAdapterChildren("acp-live")).toBe(1);
    await live.dispose();
    expect(liveAcpAdapterChildren("acp-live")).toBe(0);
  });

  /** Two entries may share a free-text name; only the tested entry's own children belong to it. */
  it("keeps one agent's children apart when two share a name", async () => {
    config(`harnesses:\n  acp:\n    - id: acp-one\n      name: Same Agent\n      command: ${script}\n    - id: acp-two\n      name: Same Agent\n      command: ${script}\n`);
    const one = await liveChat({ id: "acp-one", name: "Same Agent", command: script, args: [], env: { FAKE_ACP_STATE: path.join(t.root, "one.json") }, authMethod: null });
    const two = await liveChat({ id: "acp-two", name: "Same Agent", command: script, args: [], env: { FAKE_ACP_STATE: path.join(t.root, "two.json") }, authMethod: null });
    const agent = await signedIn(t);
    await agent.post("/api/settings/acp/test").send({ id: "acp-one" }).expect(200);
    expect(liveAcpAdapterChildren("acp-one")).toBe(1);
    expect(liveAcpAdapterChildren("acp-two")).toBe(1);
    // The Test's own child is gone: two live chats are all that is left.
    expect(liveAcpChildren()).toBe(2);
    await one.dispose();
    await two.dispose();
  });

  it("shows which variables an entry sets, never their values", async () => {
    config(`harnesses:\n  acp:\n    - id: acp-fake\n      command: ${script}\n      env:\n        FAKE_ACP_STATE: ${path.join(t.root, "state.json")}\n`);
    const agent = await signedIn(t);
    const res = await agent.get("/api/settings");
    expect(res.status).toBe(200);
    expect(res.body.values.acpAgents).toEqual([{ id: "acp-fake", name: "acp-fake", command: script, args: [], envNames: ["FAKE_ACP_STATE"], authMethod: null }]);
    expect(JSON.stringify(res.body)).not.toContain(path.join(t.root, "state.json"));
    expect(readFileSync(path.join(t.root, "settings", "config.yml"), "utf8")).toContain("FAKE_ACP_STATE");
  });

  /**
   * A save applies live when every changed entry is idle: a new id registers at once,
   * a changed idle one is replaced, and a removed one is dropped. The entries' own
   * saved list is what the registry syncs, read through the same route the dialog saves.
   */
  it("applies an idle ACP list change live: adds, replaces, and removes idle entries", async () => {
    config(`harnesses:\n  acp:\n    - id: acp-old\n      name: Old\n      command: ${script}\n`);
    const agent = await signedIn(t);
    await agent.put("/api/settings").send({
      acpAgents: [
        { id: "acp-old", name: "Renamed", command: script },
        { id: "acp-new", name: "New", command: script },
      ],
    }).expect(200);
    expect(t.registry.get("acp-old")?.displayName).toBe("Renamed");
    expect(t.registry.get("acp-new")?.displayName).toBe("New");
    // A removed entry is gone from the registry at once (nothing was open on it).
    await agent.put("/api/settings").send({ acpAgents: [{ id: "acp-new", name: "New", command: script }] }).expect(200);
    expect(t.registry.get("acp-old")).toBeUndefined();
    expect(t.registry.get("acp-new")).toBeDefined();
    // The list the dialog reads back is the saved one.
    const view = (await agent.get("/api/settings").expect(200)).body as ServerSettings;
    expect(view.values.acpAgents.map((a) => a.id)).toEqual(["acp-new"]);
  });

  /**
   * A busy entry (a chat of its is open) keeps its old adapter: the save stays
   * restart-pending instead of shutting a live writer down to apply a command.
   */
  it("leaves a busy ACP entry's adapter alone and keeps its save restart-pending", async () => {
    const state = path.join(t.root, "busy.json");
    config(`harnesses:\n  acp:\n    - id: acp-busy\n      command: ${script}\n      env:\n        FAKE_ACP_STATE: ${state}\n`);
    // Registered the way startup would have, then a chat of its opened: its child belongs to the entry's key.
    const startup = new AcpAdapter({ id: "acp-busy", name: "acp-busy", command: script, args: [], env: { FAKE_ACP_STATE: state }, authMethod: null }, { home: t.root, stateDir: path.join(t.root, "state") });
    t.registry.register(startup);
    agents.push(startup);
    const live = await startup.openChat({ cwd: t.project });
    chats.push(live);
    expect(liveAcpAdapterChildren("acp-busy")).toBe(1);
    const before = t.registry.get("acp-busy");
    const agent = await signedIn(t);
    await agent.put("/api/settings").send({ acpAgents: [{ id: "acp-busy", name: "acp-busy", command: script, args: ["--changed"] }] }).expect(200);
    // The old adapter is still the one registered: its command has not changed under it.
    expect(t.registry.get("acp-busy")).toBe(before);
    expect(liveAcpAdapterChildren("acp-busy")).toBe(1);
    // And config.yml holds the change, so the dialog says a restart is pending.
    const view = (await agent.get("/api/settings").expect(200)).body as ServerSettings;
    expect(view.restartPending).toContain("acpAgents");
  });
});
