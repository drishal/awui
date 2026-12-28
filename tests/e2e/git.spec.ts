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
  // The island itself grows into the panel: no window comes up over the page.
  const panel = page.getByRole("region", { name: "Chat status" });
  await expect(panel).toBeVisible();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  // One modified file and one untracked one, before any write.
  await expect(panel.getByText("hello.txt")).toBeVisible();
  await expect(panel.getByText("new.txt")).toBeVisible();
  await expect(panel.getByRole("button", { name: /^Commit/ })).toBeDisabled();

  await panel.getByRole("button", { name: "Stage hello.txt" }).click();
  const message = panel.getByRole("textbox", { name: "Commit message" });
  await expect(message).toBeEnabled();
  await expect(panel.getByRole("heading", { name: "Staged" })).toBeVisible();
  await message.fill("e2e: change hello");
  // Shut by a press elsewhere, it opens again with the message still there.
  await page.keyboard.press("Escape");
  await expect(panel).toHaveCount(0);
  await row.click();
  await expect(message).toHaveValue("e2e: change hello");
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

test("a chat switch lands with the island already in place", async ({ page, request }) => {
  const root = process.env.AWUI_E2E_ROOT as string;
  const ws = (await (await request.post("/api/workspaces/open", { data: { path: `${root}/gamma` } })).json()) as { id: string };
  // Two chats in one project: one whose island is the branch alone, and one with a run's plan.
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
  // Project git status and sidebar history load independently. Start sampling
  // only when the target of the click is available.
  const { sessionId } = await (await request.get(`/api/chats/${work.chatId}`)).json() as { sessionId: string };
  const target = page.locator(`.sidebar .session[data-session-id="${sessionId}"]`);
  await expect(target).toContainText(title);
  await expect(target).toBeVisible();
  // Sample every frame of the switch: a git status belongs to the project, so the dock already has it on the
  // frame the transcript lands. Without that, the lane arrives a round trip later and pushes the composer up.
  const frames = await target.evaluate(async (row) => {
    const out: Array<{ turns: number; height: number }> = [];
    (row as HTMLElement).click();
    // Up to two seconds for the switch to land (a resumed harness starts first), then eight frames of it.
    for (let i = 0; i < 120; i += 1) {
      await new Promise((resolve) => requestAnimationFrame(resolve));
      const transcript = document.querySelector(".conversation, .thread");
      const stack = document.querySelector(".status-stack");
      out.push({ turns: transcript ? transcript.querySelectorAll(".turn, .bubble, .drow").length : 0, height: stack ? Math.round(stack.getBoundingClientRect().height) : 0 });
      if (out.filter((frame) => frame.turns > 0).length >= 8) break;
    }
    return out;
  });
  const landed = frames.findIndex((frame) => frame.turns > 0);
  expect(landed).toBeGreaterThanOrEqual(0);
  // There on that frame, at the one height it ever has.
  const settled = frames[frames.length - 1]?.height ?? 0;
  expect(settled).toBe(32);
  expect(frames[landed]?.height).toBe(settled);
});
