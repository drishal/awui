import { build } from "esbuild";
import { expect, test } from "@playwright/test";

// A second user prompt mounts another graph; the travel belongs to one live Pele diagram update.
type MotionFixture = {
  update(text: string): void;
  close(): void;
};

test("matching Mermaid nodes and their edges travel between genuine Pele layouts", async ({ page }) => {
  const module = await build({
    stdin: {
      resolveDir: process.cwd(),
      contents: `import { mountAsync } from "pele/lazy";
import { animateMermaidLayout, centresOf } from "./src/web/mermaid-motion.ts";
import { mermaidOptions } from "./src/web/mermaid.ts";
void (async function begin() {
  const host = document.createElement("div");
  host.dataset.testid = "mermaid-motion-canvas";
  document.querySelector('[data-testid="mermaid-diagram"]').append(host);
  const options = { ...mermaidOptions("mermaid-e2e"), zoom: false };
  const mounted = await mountAsync(host, ${JSON.stringify("flowchart LR\nA[Start] --> B[Render]\nB --> C[SVG]\nA --> D[Extra]")}, options);
  let close = () => {};
  globalThis.mermaidMotion = {
    update(text) {
      close();
      const previous = host.querySelector("svg");
      const before = centresOf(previous);
      mounted.update(text, options);
      const after = host.querySelector("svg");
      close = animateMermaidLayout(after, before, centresOf(after), previous);
    },
    close() { close(); mounted.destroy(); host.remove(); },
  };
})();`,
      loader: "ts",
    },
    bundle: true,
    format: "iife",
    platform: "browser",
    write: false,
  });
  const bundle = module.outputFiles[0]?.text;
  if (!bundle) throw new Error("the actual Mermaid update module did not build");

  const root = process.env.AWUI_E2E_ROOT as string;
  const ws = await (await page.request.post("/api/workspaces/open", { data: { path: `${root}/alpha` } })).json() as { id: string };
  const chat = await (await page.request.post("/api/chats", { data: { harnessId: "fake", workspaceId: ws.id } })).json() as { chatId: string };
  await page.goto(`/#chat=${chat.chatId}`);
  await page.request.post(`/api/chats/${chat.chatId}/messages`, { data: { text: "mermaidflow", mode: "normal" } });
  await expect(page.getByTestId("mermaid-diagram").locator("svg.pele")).toBeVisible({ timeout: 20_000 });
  await page.evaluate(bundle);
  const svg = page.locator('[data-testid="mermaid-motion-canvas"] svg.pele');
  await svg.waitFor();

  const samples = await page.evaluate(async () => {
    (globalThis as unknown as { mermaidMotion: MotionFixture }).mermaidMotion.update("flowchart TB\nA[Start] --> B[Render]\nB --> C[SVG]\nA --> D[Extra]");
    const frames: [number, string][] = [];
    for (let frame = 0; frame < 120; frame++) {
      const svg = document.querySelector('[data-testid="mermaid-motion-canvas"] svg.pele');
      const node = svg?.querySelector<SVGGElement>("g.pele-node[data-id=A]");
      const edge = svg?.querySelector<SVGPathElement>('g.pele-edge[data-id="L_A_B_0"] path');
      if (node && edge) frames.push([node.getCTM()?.e ?? 0, edge.getAttribute("d") ?? ""]);
      await new Promise(requestAnimationFrame);
    }
    return frames;
  });
  expect(samples.some(([x]) => x > 43.96 && x < 53.18)).toBe(true);
  expect(samples[0]).not.toEqual(samples.at(-1));
  expect(new Set(samples.map(([, edge]) => edge)).size).toBeGreaterThan(2);
  const settled = samples.at(-1)!;
  expect(samples.some(([x, edge]) => x !== settled[0] && edge !== settled[1])).toBe(true);

  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.evaluate(() => (globalThis as unknown as { mermaidMotion: MotionFixture }).mermaidMotion.update("flowchart LR\nA[Start] --> B[Render]\nB --> C[SVG]\nA --> D[Extra]"));
  const quietCount = await svg.evaluate(node => [...node.querySelectorAll("g.pele-node")].flatMap(part => part.getAnimations()).length);
  expect(quietCount).toBe(0);
  await page.evaluate(() => (globalThis as unknown as { mermaidMotion: MotionFixture }).mermaidMotion.close());
});
