// A harness's model prefs (config.yml's `models.<harness>`): the one rule every model menu draws with (favorites first in
// saved order, hidden ones apart but for the model in use and the default, custom ones added by key), the toggles the
// web picker saves, and the save itself: the settings patch writes the block, an empty one goes, a bad key is refused,
// and the bootstrap carries it to every client.
import { readFileSync } from "node:fs";
import path from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import { parse } from "yaml";
import { addCustomModel, applyModelPrefs, customModelInfo, isModelKey, NO_MODEL_PREFS, removeCustomModel, toggleFavoriteModel, toggleHiddenModel } from "../../src/shared/model-prefs.js";
import type { Bootstrap, ModelInfo, ServerSettings } from "../../src/shared/protocol.js";
import { makeTestApp, signedIn, tempDir, type TestApp } from "../helpers/app.js";

const model = (key: string, name = key.split("/")[1] ?? key): ModelInfo => ({ key, provider: key.split("/")[0] ?? "", id: key.split("/")[1] ?? "", name });
const listed = [model("a/one"), model("a/two"), model("b/three"), model("b/four")];
const keys = (list: ModelInfo[]) => list.map((m) => m.key);

describe("the model prefs over a harness's list", () => {
  it("leaves the list as it is with no prefs", () => {
    expect(applyModelPrefs(listed, undefined)).toEqual({ shown: listed, hidden: [] });
    expect(applyModelPrefs(listed, NO_MODEL_PREFS).shown).toEqual(listed);
  });

  it("puts favorites first in saved order, sets hidden ones apart, and adds custom ones the harness does not list", () => {
    const prefs = { favorites: ["b/three", "a/two"], hidden: ["a/one", "b/four"], custom: [{ key: "c/five", name: "Five" }, { key: "a/two" }] };
    const { shown, hidden } = applyModelPrefs(listed, prefs);
    expect(keys(shown)).toEqual(["b/three", "a/two", "c/five"]);
    expect(shown.filter((m) => m.favorite).map((m) => m.key)).toEqual(["b/three", "a/two"]);
    expect(shown.find((m) => m.key === "c/five")).toEqual({ key: "c/five", provider: "c", id: "five", name: "Five", custom: true });
    // A custom key the harness lists itself is the harness's row, marked as the person's too, never listed twice.
    expect(shown.filter((m) => m.key === "a/two")).toHaveLength(1);
    expect(keys(hidden)).toEqual(["a/one", "b/four"]);
  });

  it("always shows the model in use and the default, hidden or not", () => {
    const { shown, hidden } = applyModelPrefs(listed, { favorites: [], hidden: ["a/one", "b/four"], custom: [] }, ["a/one", null, undefined]);
    expect(keys(shown)).toEqual(["a/one", "a/two", "b/three"]);
    expect(keys(hidden)).toEqual(["b/four"]);
  });

  it("toggles a favorite (first, and never hidden) and a hidden model (no longer a favorite)", () => {
    const fav = toggleFavoriteModel({ favorites: ["a/one"], hidden: ["b/three"], custom: [] }, "b/three");
    expect(fav).toEqual({ favorites: ["b/three", "a/one"], hidden: [], custom: [] });
    expect(toggleFavoriteModel(fav, "b/three").favorites).toEqual(["a/one"]);
    const hid = toggleHiddenModel(fav, "a/one");
    expect(hid).toEqual({ favorites: ["b/three"], hidden: ["a/one"], custom: [] });
    expect(toggleHiddenModel(hid, "a/one").hidden).toEqual([]);
  });

  it("adds a custom model once and removes it with its marks", () => {
    const added = addCustomModel(addCustomModel(NO_MODEL_PREFS, { key: "c/five" }), { key: "c/five", name: "Five" });
    expect(added.custom).toEqual([{ key: "c/five", name: "Five" }]);
    expect(removeCustomModel({ ...toggleFavoriteModel(added, "c/five") }, "c/five")).toEqual(NO_MODEL_PREFS);
    expect(customModelInfo({ key: "local/llama/3.3:70b" })).toMatchObject({ provider: "local", id: "llama/3.3:70b", name: "llama/3.3:70b" });
  });

  it("takes a key only as provider/id with no spaces", () => {
    expect([isModelKey("anthropic/claude-opus-5-5"), isModelKey("opus"), isModelKey("a /b"), isModelKey("/b"), isModelKey("a/")]).toEqual([true, false, false, false, false]);
  });
});

describe("saving the model prefs", () => {
  let t: TestApp | null = null;
  afterEach(async () => {
    await t?.close();
    t = null;
  });

  it("writes one harness's block through the settings patch, drops it when emptied, refuses a bad key, and boots every client with it", async () => {
    const configDir = tempDir("awui-model-prefs-");
    t = await makeTestApp({ withSettings: true, configDir });
    const agent = await signedIn(t);
    const file = path.join(configDir, "config.yml");
    const saved = (await agent.put("/api/settings").send({ modelPrefs: { harness: "fake", favorites: ["fake/echo"], hidden: ["fake/slow"], custom: [{ key: "local/llama", name: "Llama" }] } }).expect(200)).body as ServerSettings;
    expect(saved.restartPending).toEqual([]);
    expect(saved.values.modelPrefs).toEqual({ fake: { favorites: ["fake/echo"], hidden: ["fake/slow"], custom: [{ key: "local/llama", name: "Llama" }] } });
    expect((parse(readFileSync(file, "utf8")) as { models: unknown }).models).toEqual({ fake: { favorites: ["fake/echo"], hidden: ["fake/slow"], custom: [{ key: "local/llama", name: "Llama" }] } });
    expect(((await agent.get("/api/bootstrap").expect(200)).body as Bootstrap).modelPrefs).toEqual(saved.values.modelPrefs);

    await agent.put("/api/settings").send({ modelPrefs: { harness: "fake", favorites: ["not a key"] } }).expect(400);
    await agent.put("/api/settings").send({ modelPrefs: { harness: "fake", favorites: [], hidden: [], custom: [] } }).expect(200);
    expect(readFileSync(file, "utf8")).not.toMatch(/models|fake\/echo/);
    expect(((await agent.get("/api/bootstrap").expect(200)).body as Bootstrap).modelPrefs).toEqual({});
  });
});
