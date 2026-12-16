import { chmod, copyFile, mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { expect, it } from "vitest";
import { Chat } from "../../src/server/chats/chat.js";
import { PiAdapter } from "../../src/server/harness/pi.js";

it("delivers a Pi steer once when Pi finishes before reading the request", async () => {
  const dir = await mkdtemp(path.join(tmpdir(), "awui-pi-steer-"));
  const command = path.join(dir, "pi.mjs");
  await copyFile(path.resolve("tests/fixtures/fake-pi.mjs"), command);
  await chmod(command, 0o755);
  const adapter = new PiAdapter({
    command,
    env: { ...process.env, PI_CODING_AGENT_DIR: dir },
  });
  try {
    const live = await adapter.openChat({ cwd: dir, toolEnv: {} });
    let chat: Chat | undefined;
    try {
      chat = await Chat.open("pi-steer", adapter, { id: "w", path: dir, name: "scratch" }, live);
      await chat.send("finish before steer", "normal");
      await expect(chat.send("/fixture-action", "steer")).rejects.toThrow("cannot be queued");
      await chat.send("correct the answer", "steer");
      await expect.poll(() => chat?.snapshot().items.some((item) =>
        item.kind === "assistant" && item.text === "Echo: correct the answer" && !item.streaming,
      )).toBe(true);
      const snapshot = chat.snapshot();
      const prompts = snapshot.items.filter((item) => item.kind === "user");
      expect(prompts.map((item) => item.text)).toEqual(["finish before steer", "correct the answer"]);
      expect(prompts[1]?.interjected).toBeUndefined();
      expect(snapshot.queue.steering).toEqual([]);
      await expect.poll(() => chat?.status).toBe("idle");

      await chat.send("ask during tool", "normal");
      await expect.poll(() => chat?.snapshot().pending.length).toBe(1);
      await chat.send("check the output", "steer");
      await chat.send("check the output", "steer");
      expect(chat.snapshot().queue.steering).toEqual(["check the output", "check the output"]);
      expect(chat.snapshot().items.some((item) => item.kind === "user" && item.text === "check the output")).toBe(false);
      const request = chat.snapshot().pending[0]!;
      chat.answer(request.id, { kind: "select", value: "Approve" });
      await expect.poll(() => chat?.status).toBe("idle");
      const after = chat.snapshot().items;
      const tool = after.findIndex((item) => item.kind === "tool" && item.id === "t:held");
      expect(tool).toBeGreaterThan(-1);
      expect(after[tool]).toMatchObject({ status: "done" });
      expect(after.slice(tool + 1).filter((item) => item.kind === "user")).toMatchObject([
        { text: "check the output", interjected: true }, { text: "check the output", interjected: true },
      ]);
      expect(chat.snapshot().queue.steering).toEqual([]);
    } finally {
      if (chat) await chat.dispose("test");
      else await live.dispose();
    }
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
});
