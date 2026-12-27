import { type ChildProcess, spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { openSettings } from "./helpers.js";

// The linked computers' browser surfaces (Settings → Computers): the shared
// suite server runs on the Node backend, which has no /api/computers, so the
// disabled-by-404 view is what it can check; the enabled rows, the level
// editor, pause/resume/unlink, the minted code, paste-a-code and the nearby
// empty view all come from a real Rust server of our own (AWUI_E2E_SERVER,
// the acceptance path), whose config.yml turns `link:` on. A linked computer
// needs a second machine, which a test cannot spawn, so the list is checked
// from a real server with no links rather than injected fixtures; mDNS
// discovery is never faked — the nearby list reads honestly as empty.
const PORT = Number(process.env.AWUI_E2E_PORT ?? 4791) + 17;

async function startServer(): Promise<{ server: ChildProcess; base: string; dir: string }> {
  const dir = mkdtempSync(path.join(tmpdir(), "awui-computers-"));
  const root = path.join(dir, "workspaces");
  mkdirSync(path.join(root, "proj"), { recursive: true });
  const configDir = path.join(dir, "awui");
  mkdirSync(configDir, { recursive: true });
  // link.reachable_on is an explicit loopback socket so the listener can start
  // without Tailscale or a LAN interface; port 0 lets the OS assign one.
  writeFileSync(path.join(configDir, "config.yml"), "link:\n  enabled: true\n  name: computers-e2e-box\n  reachable_on: 127.0.0.1:0\n  port: 0\n");
  const env: NodeJS.ProcessEnv = { ...process.env, AWUI_CONFIG_DIR: configDir, AWUI_HARNESSES: "fake,fake-b", WORKSPACE_ROOTS: root, AWUI_TESTING: "1" };
  for (const key of ["HOST", "PORT", "AUTH_USERNAME", "AUTH_PASSWORD", "AUTH_CREDENTIALS_FILE", "ALLOWED_HOSTS"]) delete env[key];
  env.PORT = String(PORT);
  env.XDG_STATE_HOME = path.join(dir, "state");
  env.THEME_FILE = path.join(dir, "none.yaml");
  const rustServer = process.env.AWUI_E2E_SERVER;
  const server = rustServer
    ? spawn(rustServer, [], { env, stdio: ["ignore", "pipe", "pipe"] })
    : spawn(process.execPath, ["dist/server/server/index.js"], { env, stdio: ["ignore", "pipe", "pipe"] });
  let out = "";
  const { promise, resolve, reject } = Promise.withResolvers<void>();
  const timer = setTimeout(() => reject(new Error(`server did not start:\n${out}`)), 20_000);
  const onData = (c: Buffer) => {
    out += c.toString();
    if (out.includes(`Local: http://127.0.0.1:${PORT}/`)) {
      clearTimeout(timer);
      resolve();
    }
  };
  server.stdout?.on("data", onData);
  server.stderr?.on("data", onData);
  server.once("exit", (code) => reject(new Error(`server exited (${code}):\n${out}`)));
  await promise;
  return { server, base: `http://127.0.0.1:${PORT}`, dir };
}

const openComputers = async (page: Page, base: string) => {
  await page.goto(`${base}/`);
  await expect(page.getByRole("textbox", { name: "Message" })).toBeVisible();
  await openSettings(page);
  const settings = page.getByRole("dialog", { name: "Settings" });
  await settings.getByRole("tab", { name: "Computers", exact: true }).click();
  const panel = settings.locator("#settings-panel-computers");
  await expect(panel).toBeVisible();
  return panel;
};

test.describe("Settings → Computers without /api/computers (shared Node server)", () => {
  // The suite's own server is the Node backend: its /api/computers answers
  // the generic 404 fallback, and the panel must say so honestly rather than
  // pretend the feature is there.
  test("renders the honest missing-route view", async ({ page }) => {
    const panel = await openComputers(page, `http://127.0.0.1:${Number(process.env.AWUI_E2E_PORT ?? 4791)}`);
    await expect(panel.getByText(/Linked computers are another machine's/i)).toBeVisible();
    // Every mutating route the panel would use answers the same 404 fallback.
    const pairing = await page.request.post("/api/computers/pairing", { data: { level: "see_sessions", folders: [] } });
    expect(pairing.status()).toBe(404);
  });
});

test.describe("Settings → Computers with a linked computer (mocked route)", () => {
  // A linked row needs a second machine; crates/awui-serve/tests/two_computers.rs drives two real servers through the
  // same PATCH. Here only the row's own controls are checked, against an answer shaped like the Rust server's.
  test("what this computer may do there is chosen under Advanced, and lifted again", async ({ page }) => {
    const desk = {
      id: "desk1234", name: "Desk", nickname: null, state: "online", paused: false, createdAt: 0, lastSeen: Date.now(),
      grant: { level: "run_agents", folders: [], harnesses: [], ceiling: "auto-edit", maxTasks: null, askFirst: true },
      outboundGrant: { level: "full_control", folders: [], harnesses: [], ceiling: "auto-edit", maxTasks: null, askFirst: true },
      outboundOffer: "full_control", outboundLimit: null as string | null,
    };
    const sent: unknown[] = [];
    await page.route("**/api/computers", (route) =>
      route.fulfill({ json: { self: { name: "here", enabled: true, reachableOn: null, port: 1, fingerprint: "fp", address: null }, computers: [desk], pairing: null, pending: [], approvals: [] } }),
    );
    await page.route("**/api/computers/desk1234", (route) => {
      const body = route.request().postDataJSON() as { outboundLimit: string | null };
      sent.push(body);
      desk.outboundLimit = body.outboundLimit;
      return route.fulfill({ json: desk });
    });
    const panel = await openComputers(page, `http://127.0.0.1:${Number(process.env.AWUI_E2E_PORT ?? 4791)}`);
    await panel.getByRole("button", { name: "Advanced" }).click();
    await expect(panel.getByText("Desk allows: Full control.")).toBeVisible();
    // No folder shares nothing: the server refuses every path outside a granted one.
    await expect(panel.getByText("No folders: add one to let it in.")).toBeVisible();
    // The row reads as words on a phone too: the state on one line, one Unlink.
    await expect(panel.getByRole("button", { name: "Unlink Desk" })).toHaveText("Unlink");
    await page.setViewportSize({ width: 390, height: 844 });
    expect((await panel.getByText("Online", { exact: true }).boundingBox())?.height).toBeLessThan(24);
    // The level is said once there, by its menu, and the footer's version starts where the section does.
    await expect(panel.getByText("Run agents", { exact: true }).filter({ visible: true })).toHaveCount(1);
    const left = async (part: ReturnType<typeof page.locator>) => (await part.boundingBox())?.x ?? -1;
    const settings = page.getByRole("dialog", { name: "Settings" });
    expect(Math.abs((await left(settings.locator(".settings-version"))) - (await left(settings.getByRole("heading", { name: "Settings", exact: true }))))).toBeLessThan(1.5);
    await page.setViewportSize({ width: 1360, height: 860 });
    const limit = panel.getByRole("button", { name: "Most this computer may do on Desk" });
    await expect(limit).toContainText("Everything");
    await limit.click();
    await page.getByRole("option", { name: /^See sessions/ }).click();
    await expect(limit).toContainText("See sessions");
    await limit.click();
    await page.getByRole("option", { name: /^Everything/ }).click();
    await expect(limit).toContainText("Everything");
    expect(sent).toEqual([{ outboundLimit: "see_sessions" }, { outboundLimit: null }]);
  });
});

test.describe("Settings → Computers with the link on (Rust server)", () => {
  let ctx: { server: ChildProcess; base: string; dir: string } | null = null;

  test.beforeAll(async () => {
    // The Rust acceptance server is required: the Node backend has no
    // /api/computers, so without AWUI_E2E_SERVER these describes have
    // nothing honest to drive.
    test.skip(!process.env.AWUI_E2E_SERVER, "needs the Rust server (AWUI_E2E_SERVER)");
    ctx = await startServer();
  });

  test.afterAll(async () => {
    if (!ctx || ctx.server.exitCode !== null) return;
    const exited = new Promise((r) => ctx?.server.once("exit", r));
    ctx.server.kill("SIGTERM");
    await exited;
    for (let attempt = 0; attempt < 5; attempt++) {
      try {
        rmSync(ctx.dir, { recursive: true, force: true });
        break;
      } catch {
        await new Promise((resolve) => setTimeout(resolve, 100));
      }
    }
  });

  test("renders this computer's card, mints a code, and reads the empty lists honestly", async ({ page }) => {
    const { base } = ctx as NonNullable<typeof ctx>;
    const panel = await openComputers(page, base);

    // This computer's own card, from the same GET the panel polls.
    const self = panel.locator('[data-settings-row="self"]');
    await expect(self).toContainText("computers-e2e-box");
    await expect(self).toContainText(/port \d+/);
    await expect(panel.locator('[data-settings-row="fingerprint"]')).toContainText(/.{4} .{4}/);

    // A linking code mints in the dialog, with its level and expiry.
    await panel.getByRole("button", { name: "Create code" }).click();
    const code = panel.getByRole("textbox", { name: "Linking code", exact: true });
    await expect(code).toHaveValue(/^awui-link:1:/);
    await expect(panel.getByText(/Expires in \d+:\d{2}/)).toBeVisible();
    await expect(panel.getByText(/single use/)).toBeVisible();

    // The empty lists read honestly: no links, no nearby answers, no requests.
    await expect(panel.locator('[data-settings-row="computers"]')).toContainText("No computers linked yet");
    await expect(panel.locator('[data-settings-row="requests"]')).toContainText("No one is waiting to be linked.");
    await expect(panel.locator('[data-settings-row="approvals"]')).toContainText("Nothing is asking.");

    // Paste-a-code refuses what is not a code before asking the server.
    await panel.getByLabel("Linking code from the other computer").fill("not-a-code");
    await expect(panel.getByRole("button", { name: "Link", exact: true })).toBeDisabled();
    await panel.getByLabel("Linking code from the other computer").fill("awui-link:1:garbage");
    await panel.getByRole("button", { name: "Link", exact: true }).click();
    await expect(panel.getByRole("alert")).toContainText(/not complete|malformed|refused/i);
  });

  test("renames this computer, and rename lands in the same GET the panel polls", async ({ page }) => {
    const { base } = ctx as NonNullable<typeof ctx>;
    const panel = await openComputers(page, base);
    await panel.getByLabel("This computer's name").fill("renamed-e2e-box");
    await panel.getByRole("button", { name: "Rename" }).click();
    await expect(panel.locator('[data-settings-row="self"]')).toContainText("renamed-e2e-box");
    const listed = await (await page.request.get(`${base}/api/computers`)).json();
    expect(listed.self.name).toBe("renamed-e2e-box");
  });
});
