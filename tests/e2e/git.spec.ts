// The git panel's writes (T3 Code's source control, minimal): stage a changed
// file, commit it with a message, and take a new file back out of the index.
// The project is the e2e suite's own repository (gamma, made in global-setup).
import { expect, test } from "@playwright/test";

test("the git panel stages a file, commits it, and unstages another", async ({ page, request }) => {
  const root = process.env.AWUI_E2E_ROOT as string;
  const ws = (await (await request.post("/api/workspaces/open", { data: { path: `${root}/gamma` } })).json()) as { id: string };
  const chat = (await (await request.post("/api/chats", { data: { harnessId: "fake", workspaceId: ws.id } })).json()) as { chatId: string };
  await page.goto(`/#chat=${chat.chatId}`);

  const row = page.getByTestId("git-row");
  await expect(row).toContainText("main");
  await row.click();
  const panel = page.getByRole("dialog", { name: "Git status" });
  await expect(panel).toBeVisible();
  // One modified file and one untracked one, before any write.
  await expect(panel.getByText("hello.txt")).toBeVisible();
  await expect(panel.getByText("new.txt")).toBeVisible();
  await expect(panel.getByRole("button", { name: /^Commit/ })).toBeDisabled();

  await panel.getByRole("button", { name: "Stage hello.txt" }).click();
  const message = panel.getByRole("textbox", { name: "Commit message" });
  await expect(message).toBeEnabled();
  await expect(panel.getByRole("heading", { name: "Staged" })).toBeVisible();
  await message.fill("e2e: change hello");
  await panel.getByRole("button", { name: /^Commit 1$/ }).click();
  // The commit is in the branch the panel reports, and the staged group is gone.
  await expect(panel.getByText("e2e: change hello")).toBeVisible();
  await expect(panel.getByRole("heading", { name: "Staged" })).toHaveCount(0);
  await expect(panel.getByRole("textbox", { name: "Commit message" })).toBeDisabled();

  // The new file stages and comes back out of the index.
  await panel.getByRole("button", { name: "Stage new.txt" }).click();
  await expect(panel.getByRole("button", { name: "Unstage all" })).toBeVisible();
  await panel.getByRole("button", { name: "Unstage new.txt" }).click();
  await expect(panel.getByRole("button", { name: /^Commit/ })).toBeDisabled();
  await expect(panel.getByRole("heading", { name: "Untracked" })).toBeVisible();
});

test("the status stack's chip folds the git row too, and brings it back", async ({ page, request }) => {
  const root = process.env.AWUI_E2E_ROOT as string;
  const ws = (await (await request.post("/api/workspaces/open", { data: { path: `${root}/gamma` } })).json()) as { id: string };
  const chat = (await (await request.post("/api/chats", { data: { harnessId: "fake", workspaceId: ws.id } })).json()) as { chatId: string };
  await page.goto(`/#chat=${chat.chatId}`);

  const row = page.getByTestId("git-row");
  await expect(row).toBeVisible();
  // The stack holds the git row alone (base-only), and the chip sits in a row of its own above it: the lane keeps
  // its whole face, hairline and corner, and the chip never lies on them nor over the lane's own presses.
  const geometry = await page.locator(".status-stack").evaluate((stack) => {
    const top = stack.getBoundingClientRect().top;
    const chip = stack.querySelector(".stack-chip") as HTMLElement;
    const lane = stack.querySelector('[data-testid="git-row"]') as HTMLElement;
    const chipBox = chip.getBoundingClientRect();
    const laneBox = lane.getBoundingClientRect();
    const onLane = { x: laneBox.left + laneBox.width / 2, y: laneBox.top + laneBox.height / 2 };
    return {
      position: getComputedStyle(chip).position,
      chipTop: Math.round(chipBox.top - top),
      chipBottom: Math.round(chipBox.bottom - top),
      laneTop: Math.round(laneBox.top - top),
      chipHeight: Math.round(chipBox.height),
      // The lane's own middle is the lane, not the chip that sits above it.
      overLane: (document.elementFromPoint(onLane.x, onLane.y) as Element | null)?.closest('[data-testid="git-row"]') !== null,
    };
  });
  expect(geometry.position).toBe("static");
  // In flow, above the lane, and a mouse's target of at least 24px.
  expect(geometry.chipTop).toBe(0);
  expect(geometry.chipBottom).toBeLessThanOrEqual(geometry.laneTop);
  expect(geometry.chipHeight).toBeGreaterThanOrEqual(24);
  expect(geometry.overLane).toBe(true);
  // The chip starts below the dock's top edge, not over the prompt's resize strip: a press on the strip's centre is
  // the strip's, or the prompt could not be dragged taller in a chat whose dock is one lane.
  const strip = page.getByRole("separator", { name: "Resize the prompt box" });
  const stripBox = (await strip.boundingBox()) as { x: number; y: number; width: number; height: number };
  const underStrip = (x: number, y: number) => page.evaluate(
    ([px, py]) => document.elementFromPoint(px as number, py as number)?.getAttribute("aria-label") ?? document.elementFromPoint(px as number, py as number)?.className,
    [x, y],
  );
  expect(await underStrip(stripBox.x + stripBox.width / 2, stripBox.y + stripBox.height / 2)).toBe("Resize the prompt box");
  const chipButton = page.getByRole("button", { name: "Hide status" });
  await chipButton.click();
  await expect(row).toBeHidden();
  // Folded, the chip floats over the seam and the stack keeps no row for it: the lane and the prompt box are not
  // sitting 34px lower than the folded dock needs, and the strip's centre still belongs to the strip.
  await expect.poll(() => page.locator(".status-stack").evaluate((el) => Math.round(el.getBoundingClientRect().height))).toBe(0);
  const folded = await page.evaluate(() => {
    const stack = document.querySelector(".status-stack") as HTMLElement;
    const stackBox = stack.getBoundingClientRect();
    const chipBox = (stack.querySelector(".stack-chip") as HTMLElement).getBoundingClientRect();
    const card = (document.querySelector(".composer-card") as HTMLElement).getBoundingClientRect();
    const sash = (document.querySelector(".composer-resize") as HTMLElement).getBoundingClientRect();
    const seam = card.top - stackBox.bottom;
    return { chipBottom: Math.round(chipBox.bottom), sashTop: Math.round(sash.top), seam: Math.round(seam) };
  });
  // Above the sash, and the prompt box follows the folded stack by its seam alone (6px), never by a chip's row.
  expect(folded.chipBottom).toBeLessThanOrEqual(folded.sashTop);
  expect(folded.seam).toBeLessThanOrEqual(8);
  const foldedStripBox = (await strip.boundingBox()) as { x: number; y: number; width: number; height: number };
  expect(await underStrip(foldedStripBox.x + foldedStripBox.width / 2, foldedStripBox.y + foldedStripBox.height / 2)).toBe("Resize the prompt box");
  // Idle, the pill fades and stops taking presses: a press on the prompt or the transcript behind it is theirs.
  await page.mouse.move(4, 4);
  await expect(page.getByRole("button", { name: "Show status" })).toHaveCSS("opacity", "0", { timeout: 6_000 });
  await expect.poll(() => page.evaluate(() => document.elementFromPoint(
    (document.querySelector(".status-stack .stack-chip") as HTMLElement).getBoundingClientRect().left + 6,
    (document.querySelector(".status-stack .stack-chip") as HTMLElement).getBoundingClientRect().top + 6,
  )?.closest(".stack-chip-slot, .stack-chip") === null)).toBe(true);
  // A pointer near its place brings it back to be pressed, as a mouse user would find it.
  const rest = (await page.locator(".status-stack .stack-chip").boundingBox()) as { x: number; y: number; width: number; height: number };
  await page.mouse.move(rest.x + rest.width / 2, rest.y + rest.height / 2);
  await expect(page.getByRole("button", { name: "Show status" })).toHaveCSS("opacity", "1");
  await page.getByRole("button", { name: "Show status" }).click();
  await expect(row).toBeVisible();

});

test("the dock keeps its own frost, so its face does not pick up the hue of what sits behind it", async ({ page, request }) => {
  const root = process.env.AWUI_E2E_ROOT as string;
  const ws = (await (await request.post("/api/workspaces/open", { data: { path: `${root}/gamma` } })).json()) as { id: string };
  const chat = (await (await request.post("/api/chats", { data: { harnessId: "fake", workspaceId: ws.id } })).json()) as { chatId: string };
  await page.goto(`/#chat=${chat.chatId}`);
  await expect(page.getByTestId("git-row")).toBeVisible();
  // The shared glass (glass.css) gives 76% of the face behind a saturate(1.6), which turned the dock navy while an
  // approval card sat under it (round 7: the same dock grey in one frame, blue in the next). The dock's cards keep
  // 92% of its face and boost nothing, so their colour is the surface's in every state. The cards are the frosted
  // surfaces now; the stack around them is frameless.
  const frost = await page.getByTestId("git-row").evaluate((card) => {
    const cs = getComputedStyle(card);
    const raw = cs.getPropertyValue("--glass-tint").trim();
    const fromVar = /^var\((--[a-z0-9-]+)\)$/i.exec(raw);
    const name = fromVar?.[1];
    const tint = name ? cs.getPropertyValue(name).trim() : raw;
    return { tint, saturate: cs.getPropertyValue("--glass-saturate").trim(), filter: cs.backdropFilter };
  });
  expect(frost.tint).toBe("92%");
  expect(frost.saturate).toBe("1");
  expect(frost.filter).toContain("saturate(1)");
});

test("a lone branch lane wears the composer's face, with no frame of its own", async ({ page, request }) => {
  const root = process.env.AWUI_E2E_ROOT as string;
  const ws = (await (await request.post("/api/workspaces/open", { data: { path: `${root}/gamma` } })).json()) as { id: string };
  const chat = (await (await request.post("/api/chats", { data: { harnessId: "fake", workspaceId: ws.id } })).json()) as { chatId: string };
  {
    // (The suite's server paints one scheme whatever the media says; the dark and light frames of this were
    // checked by hand with /api/theme stubbed, and the face is one token, so the equality below is the invariant.)
    const scheme = "default";
    await page.goto(`/#chat=${chat.chatId}`);
    await expect(page.getByTestId("git-row")).toBeVisible();
    // Computed colours, not pixels: the lane and the composer resolve the same --dock-face mix (each at 92% of
    // it), so their channels agree to rounding. Before, the lane painted --surface-2: 0.008 off here, and above
    // the composer in one scheme and below the page in the other.
    const faces = await page.evaluate(() => {
      const channels = (el: Element, pseudo?: string) => {
        const nums = (getComputedStyle(el, pseudo).backgroundColor.match(/[\d.]+/g) ?? []).slice(0, 3).map(Number);
        return nums.map((n) => (n > 1 ? n / 255 : n));
      };
      const stack = document.querySelector(".status-stack.is-base-only") as HTMLElement;
      const lane = document.querySelector('[data-testid="git-row"]') as Element;
      return {
        lane: channels(lane),
        // The composer's face is its backing layer's (glass.css), never the card's own background.
        composer: channels(document.querySelector(".composer-card") as Element, "::before"),
        frame: getComputedStyle(stack).borderTopWidth,
        stackFace: getComputedStyle(stack).backgroundColor,
        // The lane is a card of its own now: its own hairline and radius, not a foot of the stack's frame.
        laneEdge: getComputedStyle(lane).borderTopWidth,
        laneRadius: getComputedStyle(lane).borderRadius,
      };
    });
    faces.lane.forEach((c, i) => expect(Math.abs(c - (faces.composer[i] as number)), `${scheme}: channel ${i}`).toBeLessThan(0.002));
    // One outline, not a frame around a pill: the stack itself has neither a border nor a face.
    expect(faces.frame, `${scheme}: no frame`).toBe("0px");
    expect(faces.stackFace, `${scheme}: no surface`).toBe("rgba(0, 0, 0, 0)");
    expect(faces.laneEdge, `${scheme}: the lane's own hairline`).toBe("1px");
    expect(faces.laneRadius, `${scheme}: the lane's own radius`).toBe("12px");
  }
});

test("while an approval waits, the lane's chip stays its own card and the button stays", async ({ page, request }) => {
  const root = process.env.AWUI_E2E_ROOT as string;
  const ws = (await (await request.post("/api/workspaces/open", { data: { path: `${root}/gamma` } })).json()) as { id: string };
  const chat = (await (await request.post("/api/chats", { data: { harnessId: "fake", workspaceId: ws.id } })).json()) as { chatId: string };
  await page.goto(`/#chat=${chat.chatId}`);
  await expect(page.getByTestId("git-row")).toBeVisible();
  // The chip is a card of its own above the lane, not a bar hanging off the lane's edge: there is no capsule any
  // more, and folding the dock does not depend on the lane having a face.
  const chip = page.locator(".status-stack .chip-face");
  await expect(page.locator(".ridge-bar")).toHaveCount(0);
  await expect(chip).toBeVisible();
  await request.post(`/api/chats/${chat.chatId}/messages`, { data: { text: "ask gamma", mode: "normal" } });
  await expect(page.getByTestId("approval-card")).toBeVisible();
  // The wait's own recap row takes the dock to its cards; the chip is a unit of the dock either way, with its own
  // face and nothing hanging off the lane, and it stays the real "Hide status" control for a keyboard.
  await expect(chip).toBeVisible();
  const button = page.getByRole("button", { name: "Hide status" });
  await expect(button).toBeAttached();
  await expect(button).toHaveCSS("cursor", "pointer");
  // Enter folds the dock, the lane with it, and "Show status" brings both back.
  await button.focus();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("button", { name: "Show status" })).toHaveAttribute("aria-expanded", "false");
  await expect(page.getByTestId("git-row")).toBeHidden();
  await page.getByRole("button", { name: "Show status" }).click();
  await expect(page.getByTestId("git-row")).toBeVisible();
});

test("a chat switch lands with the dock whole, its branch lane already in place", async ({ page, request }) => {
  const root = process.env.AWUI_E2E_ROOT as string;
  const ws = (await (await request.post("/api/workspaces/open", { data: { path: `${root}/gamma` } })).json()) as { id: string };
  // Two chats in one project: one whose dock is the git row alone, and one with a run's Todos above that row.
  const plain = (await (await request.post("/api/chats", { data: { harnessId: "fake", workspaceId: ws.id } })).json()) as { chatId: string };
  await request.post(`/api/chats/${plain.chatId}/messages`, { data: { text: "say hello to the dock", mode: "normal" } });
  const title = "todo for the dock switch";
  const work = (await (await request.post("/api/chats", { data: { harnessId: "fake", workspaceId: ws.id } })).json()) as { chatId: string };
  await request.post(`/api/chats/${work.chatId}/messages`, { data: { text: title, mode: "normal" } });
  await expect
    .poll(async () => ((await (await request.get(`/api/chats/${work.chatId}`)).json()) as { status: string }).status)
    .toBe("idle");
  await page.goto(`/#chat=${plain.chatId}`);
  await expect(page.getByTestId("git-row")).toBeVisible();
  // Sample every frame of the switch: a git status belongs to the project, so the dock already has it on the
  // frame the transcript lands. Without that, the lane arrives a round trip later and pushes the composer up.
  const frames = await page.evaluate(async (title) => {
    const out: Array<{ turns: number; height: number }> = [];
    const row = [...document.querySelectorAll<HTMLElement>(".sidebar .session")].find((el) => el.querySelector(".session-title")?.textContent === title);
    if (!row) throw new Error(`no sidebar session titled ${title}`);
    row.click();
    // Up to two seconds for the switch to land (a resumed harness starts first), then eight frames of it.
    for (let i = 0; i < 120; i += 1) {
      await new Promise((resolve) => requestAnimationFrame(resolve));
      const transcript = document.querySelector(".conversation, .thread");
      const stack = document.querySelector(".status-stack");
      out.push({ turns: transcript ? transcript.querySelectorAll(".turn, .bubble, .drow").length : 0, height: stack ? Math.round(stack.getBoundingClientRect().height) : 0 });
      if (out.filter((frame) => frame.turns > 0).length >= 8) break;
    }
    return out;
  }, title);
  const landed = frames.findIndex((frame) => frame.turns > 0);
  expect(landed).toBeGreaterThanOrEqual(0);
  // Whole on that frame: neither absent (a base-only dock waiting for its reading) nor short of the Todos row.
  const settled = frames[frames.length - 1]?.height ?? 0;
  expect(settled).toBeGreaterThan(32);
  expect(frames[landed]?.height).toBe(settled);
});
