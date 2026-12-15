// The render forwarders carry no product literals. Tool names, descriptions,
// schemas, page bounds and the reference marker live in src/shared/render-tools.ts
// and on the server; an extension file that spells one again has drifted.
import { readdirSync, readFileSync } from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";

const extensions = path.join(import.meta.dirname, "..", "..", "extensions");
const files = readdirSync(extensions)
  .filter((name) => name.startsWith("render-html"))
  .map((name) => path.join(extensions, name));

describe("render forwarder literals", () => {
  it("keeps descriptions, page bounds and the page marker in the shared catalogue only", () => {
    expect(files.map((file) => path.basename(file)).sort()).toEqual(["render-html-mcp.mjs", "render-html.ts"]);
    for (const file of files) {
      const source = readFileSync(file, "utf8");
      expect(source, `${path.basename(file)}: description literal`).not.toMatch(/description\s*:/);
      expect(source, `${path.basename(file)}: page limit number`).not.toMatch(/(?<![\w-])(?:80|320|512|1024|2000|524288)(?![\w-])/);
      expect(source, `${path.basename(file)}: marker string`).not.toContain("awui-html-render:");
      expect(source, `${path.basename(file)}: render_html description`).not.toContain("awui: show a finished HTML page");
      expect(source, `${path.basename(file)}: browser_action description`).not.toContain("awui: take one bounded action");
      expect(source, `${path.basename(file)}: limit constant`).not.toMatch(/\b(?:HTML_RENDER_(?:MIN|MAX|DEFAULT)_|MAX_HTML_BYTES|THEME_VARS|RENDER_MARKER)/);
    }
  });
});
