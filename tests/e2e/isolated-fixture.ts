// Whole-list tests need their own history; the shard's default server intentionally keeps other specs' sessions.
import { test } from "@playwright/test";
import { E2E_PORT } from "../../playwright.config.js";
import { launchFixture } from "./global-setup.js";

export const isolatedTest = test.extend({
  baseURL: async ({}, use) => {
    const fixture = await launchFixture(E2E_PORT + 18);
    const priorRoot = process.env.AWUI_E2E_ROOT;
    process.env.AWUI_E2E_ROOT = fixture.root;
    try {
      await use(fixture.baseURL);
    } finally {
      if (priorRoot === undefined) delete process.env.AWUI_E2E_ROOT;
      else process.env.AWUI_E2E_ROOT = priorRoot;
      await fixture.cleanup();
    }
  },
});
