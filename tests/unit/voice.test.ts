import { mkdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import path from "node:path";
import request from "supertest";
import { afterEach, expect, it, vi } from "vitest";
import { VOICE_MAX_BYTES } from "../../src/shared/protocol.js";
import { FAKE_SPEECH_WAV, FAKE_TRANSCRIPT, startFakeWhisper } from "../fixtures/fake-whisper.mjs";
import { makeTestApp, PASS, USER, type TestApp } from "../helpers/app.js";

let app: TestApp | undefined;
let provider: Awaited<ReturnType<typeof startFakeWhisper>> | undefined;
const route = "/api/voice/transcribe?mime=audio%2Fwebm";
const audio = Buffer.from("fixture");
const key = "pretend-voice-key";
const send = (url = route, type = "audio/webm") => request(app!.server).post(url).set("Content-Type", type);
const save = (patch: object) => request(app!.server).put("/api/settings").send(patch);
const settings = () => request(app!.server).get("/api/settings");

afterEach(async () => {
  vi.unstubAllEnvs();
  await Promise.all([app?.close(), provider?.close()]);
  app = undefined;
  provider = undefined;
});

it("bounds and validates raw audio before looking up a provider", async () => {
  app = await makeTestApp({ withSettings: true });
  expect((await send().send(audio)).body.code).toBe("voice_not_configured");
  await send().send(audio).expect(409);
  await send(route, "application/json").send("{}").expect(415);
  await send("/api/voice/transcribe?mime=audio%2Fbad", "audio/bad").send("x").expect(415);
  await send(`${route}&durationMs=300001`).send(audio).expect(422);
  await send(`${route}&durationMs=-1`).send(audio).expect(400);
  await send(`${route}&language=en&extra=1`).send(audio).expect(400);
  await send().send(Buffer.alloc(0)).expect(400);
  const oversize = await send().send(Buffer.alloc(VOICE_MAX_BYTES + 1)).expect(413);
  expect(oversize.body.code).toBe("audio_too_large");
});

it("requires authentication and chat.write and restricts voice settings to this machine", async () => {
  const lan = "192.168.1.50";
  app = await makeTestApp({ withPassword: true, lanHosts: [lan], withSettings: true });
  const host = `${lan}:${app.port}`;
  await send().set("Host", host).send(audio).expect(401);
  const login = await request(app.server).post("/api/login").set("Host", host).send({ username: USER, password: PASS }).expect(200);
  const cookie = (response: typeof login) => String(response.headers["set-cookie"]).split(";")[0]!;
  const readOnly = await request(app.server).post("/api/invites").send({ name: "Read only", grants: ["chat.read"] }).expect(201);
  const limited = await request(app.server).post("/api/login").set("Host", host)
    .send({ invite: readOnly.body.invite.id, inviteSecret: readOnly.body.secret }).expect(200);
  const forbidden = await send().set("Host", host).set("Cookie", cookie(limited)).send(audio).expect(403);
  expect(forbidden.body.code).toBe("missing_grant");
  await send().set("Host", host).set("Cookie", cookie(login)).send(audio).expect(409);
  const localOnly = await save({ voiceProvider: "whisper-cli" }).set("Host", host).set("Cookie", cookie(login)).expect(403);
  expect(localOnly.body.code).toBe("local_only");
});

it("uses saved settings immediately, keeps secrets write-only and forwards compatible multipart audio", async () => {
  app = await makeTestApp({ withSettings: true });
  provider = await startFakeWhisper();
  const saved = await save({
    voiceProvider: "openai-compatible", voiceEndpoint: provider.url + "/v1/",
    voiceModel: "voice-model", voiceApiKey: key, voiceLanguage: "de", voiceShortcutMode: "toggle",
  }).expect(200);
  expect(saved.body.values.hasVoiceKey).toBe(true);
  expect(saved.text).not.toContain(key);
  const read = await settings().expect(200);
  expect(read.text).not.toContain(key);
  expect(read.body.values).not.toHaveProperty("voiceApiKey");
  const config = path.join(app.root, "settings", "config.yml");
  expect(readFileSync(config, "utf8")).toContain(key);
  if (process.platform !== "win32") expect(statSync(config).mode & 0o777).toBe(0o600);
  await save({ voiceApiKey: "   " }).expect(200);
  expect((await request(app.server).get("/api/bootstrap")).body.voiceMode).toBe("toggle");
  const result = await send(`${route}&durationMs=300000&language=pt-BR`, "audio/webm;codecs=opus").send(audio).expect(200);
  expect(result.body).toEqual({ text: FAKE_TRANSCRIPT, provider: "openai-compatible" });
  expect(provider.calls[0]).toEqual({
    bytes: audio.length, media: "audio/webm", filename: "recording.webm", model: "voice-model", language: "pt-BR", hasAuthorization: true,
  });
  await save({ voiceApiKey: "-" }).expect(200);
  await send().send(audio).expect(200);
  expect(provider.calls[1]).toMatchObject({ language: "de", hasAuthorization: false });
  await save({ voiceEndpoint: "http://user:secret@example.com/v1" }).expect(400);
  await save({ voiceUnexpected: true }).expect(400);
  await save({ voiceProvider: null }).expect(200);
  await send().send(audio).expect(409);
});

it("returns only generic upstream errors and bounds the transcript", async () => {
  app = await makeTestApp({ withSettings: true });
  provider = await startFakeWhisper();
  await save({ voiceProvider: "openai-compatible", voiceEndpoint: provider.url + "/fail/v1", voiceModel: "voice", voiceApiKey: key }).expect(200);
  const failed = await send().send(audio).expect(502);
  expect(failed.body.code).toBe("voice_failed");
  expect(failed.text).not.toContain(key);
  expect(failed.text).not.toContain(provider.url);
  await save({ voiceEndpoint: provider.url + "/long/v1" }).expect(200);
  const long = await send().send(audio).expect(200);
  expect(long.body.text).toHaveLength(20_000);
  expect(long.body.text.endsWith("…")).toBe(true);
});

it.skipIf(process.platform === "win32")("feeds a local Whisper process only when its commands are installed", async () => {
  app = await makeTestApp({ withSettings: true });
  const bin = path.join(app.root, "bin");
  mkdirSync(bin);
  vi.stubEnv("PATH", bin);
  await save({ voiceProvider: "whisper-cli", voiceWhisperModel: path.join(app.root, "model.bin") }).expect(200);
  await send().send(audio).expect(409);
  writeFileSync(path.join(bin, "ffmpeg"), `#!/bin/sh
[ "$5" = "-protocol_whitelist" ] && [ "$6" = "pipe" ] || exit 3
IFS= read -r sample
printf '%s' "$sample"
`, { mode: 0o700 });
  writeFileSync(path.join(bin, "whisper-cli"), `#!${process.execPath}
const input = require("node:fs").readFileSync(0);
const args = process.argv.slice(2);
if (args[0] !== "-m" || args[2] !== "-f" || args[3] !== "-") process.exit(3);
if (input.toString("ascii", 0, 4) !== "RIFF" || input.readUInt32LE(40) !== 8) process.exit(4);
if (input.toString("ascii", 44) !== "fixture!") process.exit(5);
process.stdout.write("  local transcript  ");
`, { mode: 0o700 });
  expect((await request(app.server).get("/api/bootstrap")).body.voiceMode).toBe("hold");
  const result = await send().send(Buffer.from("fixture!")).expect(200);
  expect(result.body).toEqual({ text: "local transcript", provider: "whisper-cli" });
});

it("reads text aloud through the configured endpoint and keeps the key write-only", async () => {
  app = await makeTestApp({ withSettings: true });
  provider = await startFakeWhisper();
  const speak = (body: object) => request(app!.server).post("/api/voice/speak").send(body);
  expect((await speak({ text: "Hello." })).status).toBe(409);
  expect((await speak({ text: "Hello." })).body).toEqual({ code: "voice_off", error: "Reading aloud is not set up" });
  await save({
    voiceProvider: "openai-compatible", voiceEndpoint: provider.url + "/v1/",
    voiceModel: "voice-model", voiceSpeakModel: "tts-1", voiceSpeakVoice: "nova", voiceApiKey: key,
  }).expect(200);
  const read = await settings().expect(200);
  expect(read.body.values).toMatchObject({ voiceSpeakModel: "tts-1", voiceSpeakVoice: "nova" });
  expect(read.text).not.toContain(key);
  expect((await request(app.server).get("/api/bootstrap")).body.voiceSpeak).toBe(true);
  const result = await speak({ text: "  Read this aloud.  " }).expect(200);
  expect(result.headers["content-type"]).toMatch(/^audio\/wav/);
  expect(result.headers["cache-control"]).toBe("no-store");
  expect(Buffer.from(result.body)).toEqual(FAKE_SPEECH_WAV);
  expect(provider.speechCalls[0]).toEqual({
    model: "tts-1", voice: "nova", input: "Read this aloud.", response_format: "mp3", hasAuthorization: true, contentType: "application/json",
  });
  await save({ voiceSpeakVoice: "alloy" }).expect(200);
  await save({ voiceApiKey: "-" }).expect(200);
  await speak({ text: "Again." }).expect(200);
  await speak({ text: "Again, as WAV.", format: "wav" }).expect(200);
  expect(provider.speechCalls[2]).toMatchObject({ input: "Again, as WAV.", response_format: "wav" });
  expect(provider.speechCalls[1]).toMatchObject({ voice: "alloy", hasAuthorization: false });
  await save({ voiceSpeakModel: "" }).expect(200);
  expect((await request(app.server).get("/api/bootstrap")).body.voiceSpeak).toBeUndefined();
  expect((await speak({ text: "Again." })).status).toBe(409);
  await save({ voiceProvider: null }).expect(200);
  await save({ voiceSpeakModel: "tts-1", voiceEndpoint: "" }).expect(200);
  expect((await speak({ text: "Again." })).status).toBe(409);
});

it("validates the spoken text, requires chat.write and returns only generic provider errors", async () => {
  app = await makeTestApp({ withSettings: true });
  provider = await startFakeWhisper();
  const speak = (body: object) => request(app!.server).post("/api/voice/speak").send(body);
  await save({
    voiceProvider: "openai-compatible", voiceEndpoint: provider.url + "/v1",
    voiceSpeakModel: "tts-1", voiceApiKey: key,
  }).expect(200);
  await speak({ text: "" }).expect(400);
  await speak({ text: "   " }).expect(400);
  await speak({ text: "x".repeat(4001) }).expect(400);
  await speak({ text: "x", extra: true }).expect(400);
  await speak({ text: "x", format: "ogg" }).expect(400);
  await speak({ text: "x", format: "mp3" }).expect(200);
  await speak({ text: "x".repeat(4000) }).expect(200);
  await save({ voiceEndpoint: provider.url + "/fail/v1" }).expect(200);
  const failed = await speak({ text: "Hello." }).expect(502);
  expect(failed.body).toEqual({ code: "voice_failed", error: "The speech provider could not read this aloud" });
  expect(failed.text).not.toContain(key);
  expect(failed.text).not.toContain(provider.url);
  await save({ voiceEndpoint: provider.url + "/html/v1" }).expect(200);
  expect((await speak({ text: "Hello." })).body.code).toBe("voice_failed");
  await save({ voiceEndpoint: provider.url + "/redirect/v1" }).expect(200);
  await speak({ text: "Hello." }).expect(502);

});

it("requires authentication and chat.write for speaking and only lets this machine change the speak settings", async () => {
  const lan = "192.168.1.50";
  app = await makeTestApp({ withPassword: true, lanHosts: [lan], withSettings: true });
  const host = `${lan}:${app.port}`;
  const speak = () => request(app!.server).post("/api/voice/speak").set("Host", host).send({ text: "Hello." });
  await speak().expect(401);
  const login = await request(app.server).post("/api/login").set("Host", host).send({ username: USER, password: PASS }).expect(200);
  const cookie = (response: typeof login) => String(response.headers["set-cookie"]).split(";")[0]!;
  const readOnly = await request(app.server).post("/api/invites").send({ name: "Read only", grants: ["chat.read"] }).expect(201);
  const limited = await request(app.server).post("/api/login").set("Host", host)
    .send({ invite: readOnly.body.invite.id, inviteSecret: readOnly.body.secret }).expect(200);
  const forbidden = await speak().set("Cookie", cookie(limited)).expect(403);
  expect(forbidden.body.code).toBe("missing_grant");
  const localOnly = await save({ voiceSpeakModel: "tts-1" }).set("Host", host).set("Cookie", cookie(login)).expect(403);
  expect(localOnly.body.code).toBe("local_only");
});
