// The Awui stand-in that e2e meets in place of the real pi child: what it
// declares, that its writing scripts refuse instead of touching the workspace,
// and that the registry only builds it under its own flag.
import { existsSync } from "node:fs";
import path from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import { loadConfig } from "../../src/server/config.js";
import { AwuiAdapter } from "../../src/server/harness/awui.js";
import { FakeAwuiAdapter } from "../../src/server/harness/fake-awui.js";
import { HarnessRegistry } from "../../src/server/harness/registry.js";
import type { HarnessEvent, LiveChat } from "../../src/server/harness/types.js";
import { tempDir } from "../helpers/app.js";

/** Send one prompt and collect what the chat emitted until the run settled. */
async function runPrompt(live: LiveChat, text: string): Promise<HarnessEvent[]> {
  const events: HarnessEvent[] = [];
  let settled!: () => void;
  const done = new Promise<void>((resolve) => {
    settled = resolve;
  });
  const stop = live.subscribe((event) => {
    events.push(event);
    if (event.type === "settled") settled();
  });
  await live.prompt(text);
  await done;
  stop();
  return events;
}

afterEach(() => {
  delete process.env.AWUI_FAKE_AWUI;
});

describe("FakeAwuiAdapter", () => {
  it("declares the Awui scope: read-only chat surface, web only, no project folders", () => {
    const adapter = new FakeAwuiAdapter();
    expect(adapter.id).toBe("awui");
    expect(adapter.displayName).toBe("Awui");
    const c = adapter.capabilities;
    expect(c.readOnlyHarness).toBe(true);
    expect(c.webOnly).toBe(true);
    expect(c.supportsProjectFolders).toBe(false);
    // The bits the real adapter turns off, so a later bot test is not surprised.
    expect(c.supportsPermissionMode).toBe(false);
    expect(c.supportsFork).toBe(false);
    expect(c.supportsHandoff).toBe(false);
    expect(c.supportsRewind).toBe(false);
    expect(c.supportsResumeCommand).toBe(false);
  });

  it("refuses the writing scripts instead of touching the workspace", async () => {
    const project = tempDir("awui-standin-");
    const live = await new FakeAwuiAdapter().openChat({ cwd: project });
    try {
      const edit = await runPrompt(live, "edit the app file");
      const unsafe = await runPrompt(live, "write something unsafe");
      const results = [...edit, ...unsafe].flatMap((event) => (event.type === "tool_end" ? [{ isError: event.isError, output: event.output }] : []));
      expect(results.map((result) => result.isError)).toEqual([true, true]);
      for (const result of results) expect(result.output).toMatch(/only reads/);
      expect(existsSync(path.join(project, "src", "app.ts"))).toBe(false);
      expect(existsSync(path.join(project, "unsafe-outside.ts"))).toBe(false);
    } finally {
      await live.dispose();
    }
  });

  it("is built by the registry for awui only under AWUI_FAKE_AWUI=1", () => {
    const config = () => loadConfig({ AWUI_CONFIG_DIR: "", AWUI_HARNESSES: "awui" });
    expect(HarnessRegistry.fromConfig(config()).get("awui")).toBeInstanceOf(AwuiAdapter);
    process.env.AWUI_FAKE_AWUI = "1";
    expect(HarnessRegistry.fromConfig(config()).get("awui")).toBeInstanceOf(FakeAwuiAdapter);
  });
});
