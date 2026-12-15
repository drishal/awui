// The Rust server's render catalogue fixture must stay byte-identical to the
// TypeScript source of truth (src/shared/render-tools.ts). Rust serves the
// fixture verbatim at GET /api/render/tools and writes it as the Pi/omp
// AWUI_RENDER_TOOLS_FILE, so drift would show the model a different catalogue.
// The render result fixture pins the marker line's exact wording.
import { readFileSync } from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";
import { RENDER_INSTRUCTIONS, RENDER_MARKER, RENDER_TOOLS } from "../../src/shared/render-tools.js";

const fixtures = path.join(import.meta.dirname, "..", "..", "crates", "awui-http", "tests", "fixtures");

describe("the render tool golden fixtures", () => {
  it("the catalogue equals JSON.stringify of the TypeScript source", () => {
    const fixture = readFileSync(path.join(fixtures, "render-tools.json"), "utf8");
    expect(fixture).toBe(JSON.stringify({ tools: RENDER_TOOLS, instructions: RENDER_INSTRUCTIONS }));
  });

  it("the render result text carries the shared marker and page reference", () => {
    const fixture = JSON.parse(readFileSync(path.join(fixtures, "render-result.json"), "utf8")) as {
      chatId: string;
      page: { id: string; title: string; height: number };
      outcome: { ok: boolean; text: string; data: { htmlRender: unknown; url: string } };
    };
    expect(fixture.outcome.text).toBe(
      `Rendered "${fixture.page.title}" into the chat. The page is above; do not describe or restate it in your reply.\n${RENDER_MARKER} ${JSON.stringify(fixture.page)}`,
    );
    expect(fixture.outcome.data).toEqual({ htmlRender: fixture.page, url: `/api/chats/${fixture.chatId}/html-render/${fixture.page.id}` });
  });
});
