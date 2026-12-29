/**
 * What every harness's chat must hold once its "background" prompt's command has ended: the job
 * settled on the call that started it, and one line about it, never the text the harness wrote for
 * its agent. The scripted CLIs all run the same command.
 */
import { expect } from "vitest";
import type { ChatItem } from "../../src/shared/protocol.js";

export const jobNotice = (items: ChatItem[]) => items.find((i) => i.kind === "notice" && i.title === "Background task");

/** `wakes` for a harness that tells its agent, which then answers in a turn of its own. */
export function expectEndedJob(items: ChatItem[], wakes: boolean): void {
  expect(items.filter((i) => i.kind === "user")).toHaveLength(1);
  const call = items.find((i) => i.kind === "tool");
  expect(call?.kind === "tool" && call.status).toBe("done");
  expect(call?.kind === "tool" && call.jobs).toEqual([expect.objectContaining({ kind: "shell", status: "done", label: "sleep 1; echo finished", exitCode: 0, output: "finished" })]);
  const notices = items.filter((i) => i.kind === "notice");
  expect(notices).toHaveLength(1);
  expect(notices[0]).toMatchObject({ title: "Background task", level: "info", text: expect.stringMatching(/^Background command "(sleep 1; echo finished|Sleep then finish)" completed \(exit code 0\)$/) as string });
  expect(notices[0]?.kind === "notice" && notices[0].wakes === true).toBe(wakes);
  const answers = items.flatMap((i) => (i.kind === "assistant" && i.text.trim() ? [i.text.trim()] : []));
  expect(answers).toEqual(wakes ? ["STARTED", "NOTED"] : ["STARTED"]);
  if (wakes) expect(items.indexOf(notices[0] as ChatItem)).toBeLessThan(items.findLastIndex((i) => i.kind === "assistant"));
}
