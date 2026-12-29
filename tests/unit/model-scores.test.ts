// The Compare chart's scores: nothing is fetched while the setting is off, one plain download a day while it is on, and
// the kept copy answers when the catalogue cannot be reached.
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { zstdCompressSync } from "node:zlib";
import { afterEach, describe, expect, it, vi } from "vitest";
import { MODEL_SCORES_FRESH_MS, MODEL_SCORES_RETRY_MS, MODEL_SCORES_URL, ModelScores } from "../../src/server/model-scores.js";
import { makeTestApp, signedIn, type TestApp } from "../helpers/app.js";

const CATALOGUE = { a: { models: { "x/claude-opus-5.6": { name: "Claude Opus 5.6", int: 65, cost: { input: 4, output: 20 } }, plain: { name: "Plain" } } } };
const SCORED = [{ key: "claude-opus-5-6", name: "Claude Opus 5.6", score: 65, price: 8 }];
const packed = (value: unknown) => new Response(zstdCompressSync(Buffer.from(JSON.stringify(value))));
const temp = () => mkdtempSync(path.join(tmpdir(), "awui-model-scores-"));

/** One state folder's scores under a clock and a network of the test's own. */
function under(answer: () => Response | Promise<Response>, state = temp()) {
  const calls: string[] = [];
  const clock = { now: 1_800_000_000_000 };
  const scores = new ModelScores(state, { now: () => clock.now, fetchImpl: (url) => (calls.push(url), Promise.resolve(answer())) });
  return { scores, calls, clock };
}

describe("model scores", () => {
  it("downloads the catalogue once a day and answers from its own copy in between", async () => {
    const { scores, calls, clock } = under(() => packed(CATALOGUE));
    expect(await Promise.all([scores.list(), scores.list()])).toEqual([{ enabled: true, models: SCORED }, { enabled: true, models: SCORED }]);
    expect((await scores.list()).models).toEqual(SCORED);
    expect(calls).toEqual([MODEL_SCORES_URL]);
    clock.now += MODEL_SCORES_FRESH_MS;
    // A day later the old copy still answers at once, with a new one read behind it.
    expect((await scores.list()).models).toEqual(SCORED);
    expect(calls).toHaveLength(2);
  });

  it.each([
    ["no network", () => Promise.reject(new Error("offline"))],
    ["a refusal", () => new Response("", { status: 503 })],
    ["another file", () => new Response("not packed")],
    ["a catalogue without scores", () => packed({ a: { models: {} } })],
  ])("keeps the last copy through %s, and does not ask again at once", async (_, answer) => {
    const state = temp();
    writeFileSync(path.join(state, "model-scores.json"), JSON.stringify({ fetchedAt: 0, models: SCORED }));
    const { scores, calls, clock } = under(answer, state);
    expect((await scores.list()).models).toEqual(SCORED);
    expect((await scores.list()).models).toEqual(SCORED);
    expect(calls).toHaveLength(1);
    clock.now += MODEL_SCORES_RETRY_MS;
    await scores.list();
    expect(calls).toHaveLength(2);
    // With no copy there is no chart, and that is all.
    expect(await under(answer).scores.list()).toEqual({ enabled: true, models: [] });
  });
});

describe("GET /api/model-scores", () => {
  let t: TestApp | null = null;
  afterEach(async () => {
    vi.unstubAllGlobals();
    await t?.close();
    t = null;
  });

  it("reaches nothing until the setting is on", async () => {
    const configDir = path.join(temp(), "awui");
    mkdirSync(configDir);
    t = await makeTestApp({ configDir });
    const calls: string[] = [];
    vi.stubGlobal("fetch", (url: string) => (calls.push(url), Promise.resolve(packed(CATALOGUE))));
    const local = await signedIn(t);
    expect((await local.get("/api/model-scores").expect(200)).body).toEqual({ enabled: false, models: [] });
    expect(calls).toEqual([]);
    writeFileSync(path.join(configDir, "config.yml"), "model_scores: true\n");
    expect((await local.get("/api/model-scores").expect(200)).body).toEqual({ enabled: true, models: SCORED });
    expect(calls).toEqual([MODEL_SCORES_URL]);
  });
});
