import * as launchDraft from "../../../src/web/launch-draft.js";
import type { Fn, GoldenModule } from "./types.js";

const saved = { command: "~/bin/claude", args: ["--verbose", "--model x"], envNames: ["CLAUDE_CONFIG_DIR", "TOKEN"] };
const empty = { command: "", args: [], envNames: [] };
const row = (name: string, value: string, stored: boolean) => ({ name, value, stored });
const kept = { command: "~/bin/claude", args: "--verbose\n--model x", env: [row("CLAUDE_CONFIG_DIR", "", true), row("TOKEN", "", true)] };

export const golden: GoldenModule = {
  name: "launch-draft",
  fns: launchDraft as unknown as Record<string, Fn>,
  cases: [
    ["launchDraftOf", [saved]],
    ["launchDraftOf", [empty]],
    ["launchChanged", [kept, saved]],
    ["launchChanged", [{ ...kept, command: "  ~/bin/claude  ", args: "--verbose\n\n--model x\n\n" }, saved]],
    ["launchChanged", [{ ...kept, env: [...kept.env, row("", "", false)] }, saved]],
    ["launchChanged", [{ ...kept, args: "--verbose" }, saved]],
    ["launchChanged", [{ ...kept, args: "--model x\n--verbose" }, saved]],
    ["launchChanged", [{ ...kept, command: "claude" }, saved]],
    ["launchChanged", [{ ...kept, env: [row("CLAUDE_CONFIG_DIR", "/tmp/c", true), row("TOKEN", "", true)] }, saved]],
    ["launchChanged", [{ ...kept, env: [row("TOKEN", "", true), row("CLAUDE_CONFIG_DIR", "", true)] }, saved]],
    ["launchChanged", [{ ...kept, env: [row("CLAUDE_CONFIG_DIR", "", true)] }, saved]],
    ["launchChanged", [{ ...kept, env: [row("CLAUDE_CONFIG_DIR", "", false), row("TOKEN", "", true)] }, saved]],
    ["launchChanged", [{ command: "", args: "", env: [] }, empty]],
    ["launchPatchOf", ["claude", kept]],
    ["launchPatchOf", ["pi", { command: "  pi  ", args: "\n\n", env: [] }]],
    ["launchPatchOf", ["claude-work", { command: "", args: " a b \n c ", env: [row(" ZED ", "1", false), row("", "x", false), row("ALPHA", "", true)] }]],
    ["launchIssue", [kept]],
    ["launchIssue", [{ ...kept, env: [row("", "", false)] }]],
    ["launchIssue", [{ ...kept, env: [row("", "v", false)] }]],
    ["launchIssue", [{ ...kept, env: [row("1ABC", "v", false)] }]],
    ["launchIssue", [{ ...kept, env: [row("MY-VAR", "v", false)] }]],
    ["launchIssue", [{ ...kept, env: [row("A".repeat(64), "v", false)] }]],
    ["launchIssue", [{ ...kept, env: [row("A".repeat(65), "v", false)] }]],
    ["launchIssue", [{ ...kept, env: [row("AWUI_RENDER_TOKEN", "v", false)] }]],
    ["launchIssue", [{ ...kept, env: [row("AWUI_ORCH_URL", "v", false)] }]],
    ["launchIssue", [{ ...kept, env: [row("AWUI_OTHER", "v", false)] }]],
    ["launchIssue", [{ ...kept, env: [row("A", "1", false), row(" A ", "2", false)] }]],
    ["launchIssue", [{ ...kept, env: [row("NEW", "", false)] }]],
    ["launchIssue", [{ ...kept, env: [row("_ok", "", true)] }]],
    ["launchIssue", [{ ...kept, env: [row("ÉTÉ", "v", false)] }]],
  ],
};
