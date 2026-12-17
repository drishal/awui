// Actual native layouts from Pele travel from source to source. A mid-fashion proves first and intermediate centres rather than simply replacing a graph.
import { expect, test } from "@playwright/test";

test("Mermaid matching nodes animate between two real layouts and their edges follow", async ({ page }) => {
  const root = process.env.AWUI_E2E_ROOT as string;
  const ws = await (await page.request.post("/api/workspaces/open", { data: { path: `${root}/alpha` } })).json() as { id: string };
  const chat = await (await page.request.post("/api/chats", { data: { harnessId: "fake", workspaceId: ws.id } })).json() as { chatId: string };
  await page.goto(`/#chat=${chat.chatId}`);
  await page.request.post(`/api/chats/${chat.chatId}/messages`, { data: { text: "mermaidedit", mode: "normal" } });
  await expect.poll(async () => (await (await page.request.get(`/api/chats/${chat.chatId}`)).json() as { status?: string }).status).toBe("idle");
  const before = await page.locator("svg.pele").last().locator("g.pele-node[data-id=A]").getAttribute("transform");
  const samples = page.evaluate(async () => {
    const points = [];
    for (let frame = 0; frame < 180; frame++) {
      await new Promise(requestAnimationFrame);
      const svg = [...document.querySelectorAll<SVGSVGElement>("svg.pele")].pop();
      const a = svg?.querySelector<SVGGElement>("g.pele-node[data-id=A]");
      const path = svg?.querySelector<SVGPathElement>('g.pele-edge[data-id="L_A_B_0"] path');
      if (a) points.push([a.transform.baseVal.consolidate()?.matrix.e ?? 0, path?.getAttribute("d") ?? ""] as [number, string]);
    }
    return points;
  });
  await page.request.post(`/api/chats/${chat.chatId}/messages`, { data: { text: "mermaidedit TB", mode: "normal" } });
  const frames = await samples;
  const intermediate = frames.find((row) => row[0] > 43.96 && row[0] < 53.18);
  expect(intermediate).not.toBeUndefined();
  expect(intermediate![0]).not.toBe(frames.at(0)?.[0]);
  expect(intermediate![1]).not.toBe(frames.at(-1)?.[1]);
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.request.post(`/api/chats/${chat.chatId}/messages`, { data: { text: "mermaidedit", mode: "normal" } });
  await expect.poll(async () => (await (await page.request.get(`/api/chats/${chat.chatId}`)).json() as { status?: string }).status).toBe("idle");
  const quietCount = await page.locator("svg.pele").last().evaluate((svg) => [...svg.querySelectorAll("g.pele-node")].flatMap((node) => node.getAnimations()).length);
  expect(quietCount).toBe(0);
});
