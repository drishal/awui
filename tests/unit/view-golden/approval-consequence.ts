import { approvalConsequence } from "../../../src/web/approval-consequence.js";
import type { Fn, GoldenModule } from "./types.js";

const titles = [
  "Allow tool: read", "Allow tool: bash", "Allow Bash?", "Allow Edit?", "Allow WebFetch?", "Allow Open?", "Run this command?", "Apply these file changes?",
  "Allow web_fetch?", "Allow read_file?", "Allow write_file?", "Allow this?", "", "Check the deploy status", "Allow Tracker?", "Allow Ready?", "Allow rmdir?",
  "ALLOW tool: fetch!", "allow\t tool: ls.", "Allowed tool: read", "Allow tool:read", "allow tool:  read", " allow   READ  ", "Run???",
  "HTTPFetch", "HTTPfetch", "UrlFetch", "WebDAV", "Webdav", "EXEC", "ExecuteCommand", "deLETefile", "spawnAgent", "TaskWait", "task",
  "View file", "Glob files", "Grep pattern", "Search files", "Find things", "Cat file", "Inspect state", "NotebookEdit", "Save file", "Replace text",
  "RunScript", "Exec code", "Terminal", "Process", "TestRun", "Browse site", "Curl", "Download file", "Request resource", "Agent", "Subagent", "Unlink file", "Trash file",
  "rm file", "Remove file", "delete-file", "readçfile", "READFILE", "Édit", "123read", "read.", "!read!", "  ", "$read", "read\nmore",
];
export const golden: GoldenModule = { name: "approval-consequence", fns: { approvalConsequence } as unknown as Record<string, Fn>, cases: titles.map((title) => ["approvalConsequence", [title]]) };
