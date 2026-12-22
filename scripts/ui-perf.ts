// The web UI's speed, measured: frames and main-thread time for what a person does (load, open a long chat,
// stream into it, scroll, type, open the surfaces). Runs a sandbox server with the fake harness, never the real one.
//
//   npx tsx scripts/ui-perf.ts [--web DIR] [--server BIN] [--throttle N] [--profile DIR] [--json FILE] [--only NAME,…]
//
// `--web` is a built bundle (default dist/web), so two builds can be compared. `--throttle` slows the page's CPU
// (default 4: this shows what a laptop or a 144 Hz screen feels). `--profile` writes a .cpuprofile per step; build
// with `vite build --minify false --outDir <dir>` first for readable names.
import { mkdirSync, writeFileSync } from "node:fs";
import path from "node:path";
import { chromium, type CDPSession, type Page } from "@playwright/test";
import { launchFixture } from "../tests/e2e/global-setup.js";

const flag = (name: string, fallback: string) => {
  const at = process.argv.indexOf(`--${name}`);
  return at > 0 ? (process.argv[at + 1] ?? fallback) : fallback;
};
const throttle = Number(flag("throttle", "4"));
const profileDir = flag("profile", "");
const only = flag("only", "").split(",").filter(Boolean);
const TURNS = Number(flag("turns", "40"));
const ROWS = Number(flag("rows", "700"));

process.env.AWUI_E2E_SERVER = path.resolve(flag("server", "target/release/awui-serve"));
process.env.AWUI_WEB_DIR = path.resolve(flag("web", "dist/web"));
process.env.AWUI_FAKE_DELAY_MS = "8";
const port = Number(flag("port", "4871"));

interface Row { step: string; ms: number; frames: number; p50: number; p95: number; worst: number; dropped: number; script: number; style: number; layout: number; busy: number; [key: string]: number | string }
const rows: Row[] = [];

async function metrics(cdp: CDPSession) {
  const { metrics: list } = await cdp.send("Performance.getMetrics");
  return Object.fromEntries(list.map((m) => [m.name, m.value])) as Record<string, number>;
}

/** Run one action and read what the page did while it ran, until `settle` ms after it. */
async function measure(page: Page, cdp: CDPSession, step: string, act: () => Promise<unknown>, settle = 500): Promise<void> {
  if (only.length && !only.includes(step)) { await act(); await page.waitForTimeout(settle); return; }
  await page.evaluate(() => {
    const w = window as unknown as { __f: number[]; __on: boolean };
    w.__f = [];
    w.__on = true;
    const tick = (t: number) => { w.__f.push(t); if (w.__on) requestAnimationFrame(tick); };
    requestAnimationFrame(tick);
  });
  if (profileDir) { await cdp.send("Profiler.enable"); await cdp.send("Profiler.setSamplingInterval", { interval: 200 }); await cdp.send("Profiler.start"); }
  const before = await metrics(cdp);
  const started = performance.now();
  await act();
  const ms = performance.now() - started;
  await page.waitForTimeout(settle);
  const after = await metrics(cdp);
  if (profileDir) {
    const { profile } = await cdp.send("Profiler.stop");
    mkdirSync(profileDir, { recursive: true });
    writeFileSync(path.join(profileDir, `${step}.cpuprofile`), JSON.stringify(profile));
  }
  const times = await page.evaluate(() => { const w = window as unknown as { __f: number[]; __on: boolean }; w.__on = false; return w.__f; });
  const gaps = times.slice(1).map((t, i) => t - (times[i] as number)).sort((a, b) => a - b);
  const at = (q: number) => gaps[Math.min(gaps.length - 1, Math.floor(gaps.length * q))] ?? 0;
  const d = (name: string) => ((after[name] ?? 0) - (before[name] ?? 0)) * 1000;
  rows.push({
    step, ms, frames: gaps.length, p50: at(0.5), p95: at(0.95), worst: gaps.at(-1) ?? 0,
    // Frames the screen went without: a 50 ms gap at 60 Hz is two missed.
    dropped: gaps.reduce((n, gap) => n + Math.max(0, Math.round(gap / (1000 / 60)) - 1), 0),
    script: d("ScriptDuration"), style: d("RecalcStyleDuration"), layout: d("LayoutDuration"), busy: d("TaskDuration"),
  });
}

const browser = await chromium.launch();
const fixture = await launchFixture(port);
try {
  const page = await (await browser.newContext({ viewport: { width: 1440, height: 900 } })).newPage();
  // tsx names the functions it compiles with a helper the page does not have.
  await page.addInitScript("globalThis.__name = (f) => f");
  const { request } = page;
  const post = async (url: string, data: unknown) => (await request.post(fixture.baseURL + url, { data })).json() as Promise<Record<string, string>>;
  const ws = await post("/api/workspaces/open", { path: `${fixture.root}/alpha` });
  const idle = async (id: string) => {
    for (;;) {
      const chat = (await (await request.get(`${fixture.baseURL}/api/chats/${id}`)).json()) as { status: string; items: unknown[] };
      if (chat.status === "idle") return chat.items.length;
      await new Promise((r) => setTimeout(r, 60));
    }
  };
  const chats: string[] = [];
  for (const [name, turns] of [["marathon", TURNS], ["sprint", Math.ceil(TURNS / 2)]] as const) {
    const { chatId } = await post("/api/chats", { harnessId: "fake", workspaceId: ws.id });
    for (let i = 0; i < turns; i++) {
      await post(`/api/chats/${chatId}/messages`, { text: `${["showcase", "toolchain", "edit", "slow"][i % 4]} ${name} ${i}`, mode: "normal" });
      await idle(chatId as string);
    }
    chats.push(chatId as string);
  }
  const long = chats[0] as string;

  // A sidebar as full as a real one: rows are drawn from this list, never opened.
  await page.route(/\/api\/sessions(\?.*)?$/, async (route) => {
    const body = await (await route.fetch()).json();
    for (let i = 0; i < ROWS; i++) {
      const at = new Date(Date.now() - i * 3_600_000).toISOString();
      body.sessions.push({ id: `fake:synthetic-${i}`, harnessId: i % 3 ? "fake" : "fake-b", title: `Synthetic session number ${i} about something`, updatedAt: at, status: "idle", workspaceId: ws.id, inbox: true });
    }
    await route.fulfill({ json: body });
  });
  const cdp = await page.context().newCDPSession(page);
  await cdp.send("Performance.enable");
  await cdp.send("Emulation.setCPUThrottlingRate", { rate: throttle });

  const turnsDrawn = () => page.getByTestId("turn").first().waitFor();
  const loadAt = performance.now();
  await page.goto(`${fixture.baseURL}/#chat=${long}`);
  await turnsDrawn();
  const loaded = performance.now() - loadAt;
  await page.waitForTimeout(2500);
  const fcp = await page.evaluate(() => performance.getEntriesByName("first-contentful-paint")[0]?.startTime ?? 0);

  await measure(page, cdp, "idle", () => page.waitForTimeout(1500), 0);
  // As a person does it: the other chat's row, then back. Each open ends when that chat's own prompt is drawn.
  const open = async (name: string) => {
    await page.locator(".session-item", { hasText: `showcase ${name} 0` }).first().locator("button").first().click();
    await page.getByTestId("turn").filter({ hasText: `${name} ` }).last().waitFor();
  };
  await measure(page, cdp, "switch-chat", async () => { await open("sprint"); await page.waitForTimeout(600); await open("marathon"); }, 1500);
  await measure(page, cdp, "scroll", async () => {
    await page.mouse.move(800, 400);
    for (let i = 0; i < 50; i++) { await page.mouse.wheel(0, i < 25 ? -400 : 400); await page.waitForTimeout(16); }
  });
  const box = page.getByRole("textbox", { name: "Message" }).first();
  await box.click();
  await measure(page, cdp, "type", () => page.keyboard.type("the quick brown fox jumps over the lazy dog", { delay: 25 }));
  await box.fill("");
  await measure(page, cdp, "stream", async () => {
    await post(`/api/chats/${long}/messages`, { text: "slow streaming answer", mode: "normal" });
    await idle(long);
    await post(`/api/chats/${long}/messages`, { text: "longcode streaming answer", mode: "normal" });
    await idle(long);
  });
  const collapse = page.locator(".sidebar-collapse").first();
  if (await collapse.count()) {
    await measure(page, cdp, "sidebar", async () => { await collapse.click(); await page.waitForTimeout(600); await page.locator(".sidebar-expand").first().click(); }, 700);
  }
  await measure(page, cdp, "settings", async () => {
    await page.getByRole("button", { name: "Settings", exact: true }).first().click();
    await page.getByRole("dialog", { name: "Settings" }).waitFor();
    await page.waitForTimeout(600);
    await page.keyboard.press("Escape");
  }, 600);
  await measure(page, cdp, "palette", async () => { await page.keyboard.press("Control+k"); await page.waitForTimeout(500); await page.keyboard.press("Escape"); }, 500);

  const r1 = (n: number | string) => (typeof n === "number" ? Math.round(n * 10) / 10 : n);
  console.log(`load to transcript ${Math.round(loaded)} ms · first paint ${Math.round(fcp)} ms · CPU ×${throttle} slower · ${TURNS} turns · ${ROWS} rows`);
  console.table(rows.map((row) => Object.fromEntries(Object.entries(row).map(([k, v]) => [k, r1(v)]))));
  const json = flag("json", "");
  if (json) writeFileSync(json, JSON.stringify({ loaded, fcp, throttle, rows }, null, 2));
} finally {
  await browser.close();
  await fixture.cleanup();
}
