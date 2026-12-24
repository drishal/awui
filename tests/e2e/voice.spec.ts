import { expect, test, type Page } from "@playwright/test";
import path from "node:path";
import { E2E_PORT } from "../../playwright.config.js";
import { FAKE_TRANSCRIPT } from "../fixtures/fake-whisper.mjs";
import { launchFixture } from "./global-setup.js";

test.use({
  launchOptions: { args: ["--use-fake-ui-for-media-stream", "--use-fake-device-for-media-stream"] },
  permissions: ["microphone"],
});

let fixture: Awaited<ReturnType<typeof launchFixture>>;
test.beforeAll(async () => { fixture = await launchFixture(E2E_PORT + 19, false, true); });
test.afterAll(async () => { await fixture?.cleanup(); });

/** A mic let go at once has recorded nothing, which the app reports as an empty recording: hold it for a second. */
const recorded = (page: Page) => expect(page.locator(".island-voice-time")).not.toHaveText("0:00");

test("dictates into the draft at the caret, without sending", async ({ page }) => {
  await page.goto(fixture.baseURL);
  const message = page.getByRole("textbox", { name: "Message", exact: true });
  const mic = page.getByRole("button", { name: "Dictate", exact: true });
  const attach = page.getByRole("button", { name: "Attach images" });
  const geometry = async (button: typeof mic) => button.evaluate((element) => {
    const { width, height } = element.getBoundingClientRect();
    const { borderRadius, padding, fontSize } = getComputedStyle(element);
    return { width, height, borderRadius, padding, fontSize };
  });
  expect(await geometry(mic)).toEqual(await geometry(attach));

  await message.fill("Please today");
  await message.press("Home");
  for (let i = 0; i < "Please".length; i++) await message.press("ArrowRight");
  await mic.click();
  const stop = page.getByRole("button", { name: "Stop dictation", exact: true });
  await expect(stop).toHaveAttribute("aria-pressed", "true");
  await expect(page.getByText("Listening…", { exact: true })).toBeVisible();
  await recorded(page);
  await stop.click();
  await expect(message).toHaveValue(`Please ${FAKE_TRANSCRIPT} today`);
  await expect(mic).toHaveAttribute("aria-pressed", "false");
  expect(fixture.voice?.calls.at(-1)?.bytes).toBeGreaterThan(0);
  expect(fixture.voice?.calls.at(-1)?.media).toBe("audio/webm");
  expect(new URL(page.url()).hash).toBe("");
});

test("supports Escape and the keyboard on a phone-width composer", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto(fixture.baseURL);
  const message = page.getByRole("textbox", { name: "Message", exact: true });
  const mic = page.getByRole("button", { name: "Dictate", exact: true });
  await expect(mic).toBeVisible();
  const calls = fixture.voice!.calls.length;
  await message.press("Control+Shift+D");
  await expect(page.getByRole("button", { name: "Stop dictation", exact: true })).toHaveAttribute("aria-pressed", "true");
  await message.press("Escape");
  await expect(mic).toHaveAttribute("aria-pressed", "false");
  await expect(message).toHaveValue("");
  expect(fixture.voice!.calls).toHaveLength(calls);
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(390);
});

test("records only while the shortcut is held in Hold mode", async ({ page, request }) => {
  const settings = `${fixture.baseURL}/api/settings`;
  expect((await request.put(settings, { data: { voiceShortcutMode: "hold" } })).ok()).toBe(true);
  try {
    await page.goto(fixture.baseURL);
    const message = page.getByRole("textbox", { name: "Message", exact: true });
    await message.focus();
    await page.keyboard.down("Control");
    await page.keyboard.down("Shift");
    await page.keyboard.down("D");
    await expect(page.getByRole("button", { name: "Stop dictation", exact: true })).toHaveAttribute("aria-pressed", "true");
    await recorded(page);
    await page.keyboard.up("D");
    await page.keyboard.up("Shift");
    await page.keyboard.up("Control");
    await expect(message).toHaveValue(FAKE_TRANSCRIPT);
  } finally {
    await request.put(settings, { data: { voiceShortcutMode: "toggle" } });
  }
});

test("keeps a transcript in the mounted chat composer", async ({ page, request }) => {
  const workspace = await request.post(`${fixture.baseURL}/api/workspaces/open`, { data: { path: path.join(fixture.root, "alpha") } });
  expect(workspace.ok()).toBe(true);
  const created = await request.post(`${fixture.baseURL}/api/chats`, { data: { harnessId: "fake", workspaceId: (await workspace.json()).id } });
  expect(created.ok()).toBe(true);
  const { chatId } = await created.json();
  await page.goto(`${fixture.baseURL}/#chat=${chatId}`);
  // Until the chat has loaded, the composer on the page is the start screen's.
  await expect(page.getByTestId("chat-status")).toHaveText("Idle");
  const message = page.getByRole("textbox", { name: "Message", exact: true });
  const mic = page.getByRole("button", { name: "Dictate", exact: true });
  await message.fill("Draft.");
  await message.press("End");
  await mic.click();
  const stop = page.getByRole("button", { name: "Stop dictation", exact: true });
  await expect(stop).toHaveAttribute("aria-pressed", "true");
  await expect(page.getByRole("button", { name: "Send", exact: true })).toBeDisabled();
  await recorded(page);
  // The island is dictation's face: what it said waits beside it, and either end of the face is a way out.
  const island = page.getByTestId("status-stack");
  const face = island.getByRole("group", { name: "Dictation" });
  await expect.poll(async () => (await face.boundingBox())!.height).toBeGreaterThan(40);
  await face.getByRole("button", { name: "Finish dictation" }).click();
  await expect(message).toHaveJSProperty("value", `Draft. ${FAKE_TRANSCRIPT}`);
  await expect(face).toHaveCount(0);
  await expect(page.locator(".voice-drop")).toHaveCount(0);
  await mic.click();
  await face.getByRole("button", { name: "Cancel dictation" }).click();
  await expect(mic).toHaveAttribute("aria-pressed", "false");
  await expect(message).toHaveJSProperty("value", `Draft. ${FAKE_TRANSCRIPT}`);
  const chat = await request.get(`${fixture.baseURL}/api/chats/${chatId}`);
  expect((await chat.json()).items.filter((item: { kind: string }) => item.kind === "user")).toHaveLength(0);
});

test("leaving the page drops a recording but keeps one being transcribed", async ({ page }) => {
  await page.goto(fixture.baseURL);
  const setHidden = (hidden: boolean) => page.evaluate((value) => {
    Object.defineProperty(document, "hidden", { configurable: true, value });
    document.dispatchEvent(new Event("visibilitychange"));
  }, hidden);
  const message = page.getByRole("textbox", { name: "Message", exact: true });
  const mic = page.getByRole("button", { name: "Dictate", exact: true });
  const stop = page.getByRole("button", { name: "Stop dictation", exact: true });

  await mic.click();
  await expect(stop).toHaveAttribute("aria-pressed", "true");
  await setHidden(true);
  await expect(mic).toHaveAttribute("aria-pressed", "false");
  await expect(message).toHaveValue("");
  await setHidden(false);

  let reply = () => {};
  const held = new Promise<void>((resolve) => { reply = resolve; });
  await page.route("**/api/voice/transcribe?*", async (route) => { await held; await route.continue(); });
  const sent = page.waitForRequest("**/api/voice/transcribe?*");
  await mic.click();
  await expect(stop).toHaveAttribute("aria-pressed", "true");
  await recorded(page);
  await stop.click();
  await sent;
  await setHidden(true);
  reply();
  await expect(message).toHaveValue(FAKE_TRANSCRIPT);
});

test("with reduced motion the island is dictation's face at once, and nothing flies", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(fixture.baseURL);
  const prompt = page.locator(".composer-card");
  const before = await prompt.boundingBox();
  await page.getByRole("button", { name: "Dictate", exact: true }).click();
  const face = page.getByRole("group", { name: "Dictation" });
  await expect(face).toBeVisible();
  await expect(page.locator(".voice-drop")).toHaveCount(0);
  // On the start screen it floats over the page: the prompt does not move for it.
  expect(await prompt.boundingBox()).toEqual(before);
  await page.keyboard.press("Escape");
  await expect(face).toHaveCount(0);
});

test("reads a finished reply aloud, stops on a second press, and matches Copy reply's geometry", async ({ page, request }) => {
  const workspace = await request.post(`${fixture.baseURL}/api/workspaces/open`, { data: { path: path.join(fixture.root, "alpha") } });
  expect(workspace.ok()).toBe(true);
  const created = await request.post(`${fixture.baseURL}/api/chats`, { data: { harnessId: "fake", workspaceId: (await workspace.json()).id } });
  expect(created.ok()).toBe(true);
  const { chatId } = await created.json();
  // A long reply is split into chunks; one short reply is one request and plays a WAV the fake advances to its end.
  await request.post(`${fixture.baseURL}/api/chats/${chatId}/messages`, { data: { text: "hello", mode: "normal" } });
  await page.goto(`${fixture.baseURL}/#chat=${chatId}`);
  const reply = page.getByTestId("answer").last();
  await expect(reply.getByRole("button", { name: "Copy reply" })).toBeVisible({ timeout: 20_000 });
  const read = reply.getByRole("button", { name: "Read aloud", exact: true });
  await expect(read).toBeVisible();
  const copy = reply.getByRole("button", { name: "Copy reply", exact: true });
  const geometry = async (button: typeof read) => button.evaluate((element) => {
    const { width, height } = element.getBoundingClientRect();
    const { borderRadius, padding, fontSize } = getComputedStyle(element);
    return { width, height, borderRadius, padding, fontSize };
  });
  expect(await geometry(read)).toEqual(await geometry(copy));
  const before = fixture.voice!.speechCalls.length;
  await read.click();
  const stop = reply.getByRole("button", { name: "Stop reading", exact: true });
  await expect(stop).toHaveAttribute("aria-pressed", "true");

  await expect.poll(() => fixture.voice!.speechCalls.length).toBeGreaterThan(before + 1);
  const spoken = fixture.voice!.speechCalls.slice(before).map((call) => call.input).join(" ");
  expect(spoken).toContain("Echo: hello");
  expect(spoken).toContain("line 1 with markdown");
  expect(spoken).not.toContain("**");
  expect(spoken).not.toContain("- ");
  const sent = fixture.voice!.speechCalls.at(-1)!;
  expect(sent.model).toBe("fake-tts");
  expect(sent.voice).toBe("alloy");
  expect(sent.response_format).toBe("mp3");
  // A second press stops the reading at once.
  await stop.click();
  await expect(reply.getByRole("button", { name: "Read aloud", exact: true })).toHaveAttribute("aria-pressed", "false");
  await expect(reply.getByRole("button", { name: "Stop reading", exact: true })).toHaveCount(0);
  // Sending a prompt stops the reading too.
  await read.click();
  await expect(reply.getByRole("button", { name: "Stop reading", exact: true })).toBeVisible();

  await page.getByRole("textbox", { name: "Message" }).fill("next");
  await page.getByRole("button", { name: "Send", exact: true }).click();
  await expect(reply.getByRole("button", { name: "Read aloud", exact: true })).toHaveCount(1);
  await expect(reply.getByRole("button", { name: "Stop reading", exact: true })).toHaveCount(0);
});

test("hides Read aloud when the server has no speak model", async ({ page, request }) => {
  const workspace = await request.post(`${fixture.baseURL}/api/workspaces/open`, { data: { path: path.join(fixture.root, "alpha") } });
  const created = await request.post(`${fixture.baseURL}/api/chats`, { data: { harnessId: "fake", workspaceId: (await workspace.json()).id } });
  const { chatId } = await created.json();
  await request.post(`${fixture.baseURL}/api/chats/${chatId}/messages`, { data: { text: "hello", mode: "normal" } });
  await request.put(`${fixture.baseURL}/api/settings`, { data: { voiceSpeakModel: "" } });
  try {
    await page.goto(`${fixture.baseURL}/#chat=${chatId}`);
    const reply = page.getByTestId("answer").last();
    await expect(reply.getByRole("button", { name: "Copy reply" })).toBeVisible({ timeout: 20_000 });
    await expect(reply.getByRole("button", { name: "Read aloud", exact: true })).toHaveCount(0);
  } finally {
    await request.put(`${fixture.baseURL}/api/settings`, { data: { voiceSpeakModel: "fake-tts" } });
  }
});
