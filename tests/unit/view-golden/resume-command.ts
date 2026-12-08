import type { ResumeCommand } from "../../../src/shared/protocol.js";
import type { GoldenModule } from "./types.js";

const resumeCopyText = (resume: ResumeCommand, copied: boolean) => {
  const said = copied ? `Copied: ${resume.command}` : `To resume it in a terminal, run: ${resume.command}`;
  return resume.live ? `${said} — close the chat here first, so only one process writes the session.` : said;
};
const lines = [
  "cd /home/me/proj-1 && claude --resume abc", "cd '/srv/a b' && pi --resume 'it'\\''s $id'",
  "cd '/srv/已読 😀' && fake --resume x", "",
];
const cases: Array<[string, unknown[]]> = lines.flatMap((command): Array<[string, unknown[]]> => [false, true].flatMap((live) => ([false, true] as boolean[]).map((copied): [string, unknown[]] => ["resumeCopyText", [{ command, live }, copied]])));
export const golden: GoldenModule = { name: "resume-command", fns: { resumeCopyText }, cases };
