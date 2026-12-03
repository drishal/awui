// What a turn says, the way neat-render (the pi extension in
// ~/.pi/agent/extensions) words it. A lone call is its verb and target, the
// outcome on a `└` line under it; calls fired together hang off one tree,
// each outcome at the end of its own line; reasoning is one `▾ Thinking` line;
// a finished turn closes with a Σ line of what it did.
//
//   ● Read src/app.ts:1-20            ┌─ ● Read    README.md        2 lines
//     └ 20 lines                      ├─ ● Search  listen in src    2 results
//                                     └─ ● Edit    src/app.ts       Added 3 lines
//   ● Edit src/app.ts
//     └ Added 3 lines, removed 1 line   ▾ Thinking 2.1s ~140 tokens
//       - const a = 1;
//       + const a = 2;                  Σ 3 calls · 7.5s · ~640 thought
//
// Worked out apart from the drawing so it can be tested.
import { instanceBaseOf, type AssistantItem, type ChatItem, type ToolItem } from "../shared/protocol.js";
import { clip } from "./format.js";
import { spendLabel } from "./footer.js";
import { relativePath, type Turn } from "../web/turns.js";
import { todoEntries, type TodoEntry } from "../shared/todo-entries.js";
import { isPlanCall, toolSentence, toolWords } from "../shared/tool-row.js";

import { orchestrationCard } from "../shared/orchestration-card.js";
export interface NeatRow {
  label: string;
  detail?: string;
  /** Between label and detail: "" gives `Update(path)`. */
  glue: string;
  facts: string[];
  /** The output itself says a test/build/typecheck failed despite a successful call. */
  failed?: boolean;
  /** The model's own remark on a command (its leading `# comment` lines), shown dim above the call. */
  note?: string;
  /** An edit's first changed lines, under the outcome. */
  diff?: Array<{ marker: "+" | "-" | " "; text: string }>;
  /** Diff lines past the preview. */
  more?: number;
  /** A plan the call proposes (Claude's ExitPlanMode, Codex's plan item), shown under the row. */
  plan?: string;
  /** A todo call's checklist, shown under the row. */
  todos?: TodoEntry[];
}

/** Diff lines shown under an edit before the rest is elided. */
export const DIFF_PREVIEW_LINES = 8;

const plural = (n: number, word: string) => `${n} ${word}${n === 1 ? "" : "s"}`;
const str = (v: unknown): string | undefined => (typeof v === "string" && v.trim() ? v.trim() : undefined);
const num = (v: unknown): number | undefined => (typeof v === "number" && Number.isFinite(v) ? v : undefined);

function args(item: ToolItem): Record<string, unknown> {
  try {
    const parsed: unknown = JSON.parse(item.args);
    return parsed && typeof parsed === "object" && !Array.isArray(parsed) ? (parsed as Record<string, unknown>) : {};
  } catch {
    return {};
  }
}


/** A path relative to the project, `~` for home, and only its last three parts when it is deep. */
export function shortPath(p: string, workspace: string, home = process.env.HOME ?? ""): string {
  let out = relativePath(p, workspace);
  if (home && out.startsWith(`${home}/`)) out = `~${out.slice(home.length)}`;
  const parts = out.split("/");
  return parts.length > 4 ? `…/${parts.slice(-3).join("/")}` : out;
}

/**
 * A command's leading `# comment` lines, split off: models narrate inside the
 * command ("# check the config ⏎ rg -n …"), which would push the real command
 * off the row. A shebang is not a comment; a command of only comments stays.
 */
export function splitComments(cmd: string, marker = "#"): { note?: string; command: string } {
  const lines = cmd.split("\n");
  const notes: string[] = [];
  let i = 0;
  for (; i < lines.length; i++) {
    const t = (lines[i] as string).trim();
    if (t === "" && notes.length > 0) continue;
    if (!t.startsWith(marker) || t.startsWith("#!")) break;
    const text = t.slice(marker.length).replace(/^[#/\s]*/, "");
    if (text) notes.push(text);
  }
  const command = lines.slice(i).join("\n").trim();
  if (!command || notes.length === 0) return { command: cmd };
  return { note: notes.join(" "), command };
}

export function neatRow(item: ToolItem, workspace: string): NeatRow {
  const a = args(item);
  const running = item.status === "running";
  const path = item.paths[0] ?? str(a.path) ?? str(a.file_path);
  // The words are the web tool row's (shared/tool-row.ts), so one call reads the same in every
  // client; a terminal keeps its own target compact and its own mark on a failure.
  const sentence = toolSentence(item, workspace);
  const failed = item.status === "error";
  // A terminal row has no error line beside it: a failure no fact names says "failed".
  const facts: string[] = failed && !sentence.facts.some((f: string) => /^(failed|exit \d)/.test(f)) ? ["failed", ...sentence.facts] : sentence.facts;
  const row = (detail: string | undefined, extra: Partial<NeatRow> = {}): NeatRow => ({
    label: sentence.verb,
    glue: " ",
    ...(detail ? { detail } : {}),
    facts,
    ...(sentence.failed ? { failed: true } : {}),
    ...extra,
  });
  // The sentence's target with what follows it: "the plan (2 steps)", "github: list issues".
  const subject = sentence.rest?.startsWith(":") ? `${sentence.target}${sentence.rest}` : [sentence.target, sentence.rest].filter(Boolean).join(" ");

  const orchestration = orchestrationCard(item);
  if (orchestration) return row(orchestration.heading, { facts: [...orchestration.facts, ...(orchestration.log === undefined ? [] : [clip(orchestration.log.split("\n").find((line) => line.trim()) ?? "", 120)])] });
  const kind = item.toolKind;
  // The row family is resolved before the category: a server's `list_issues` is that server's
  // call rather than a search, and a plan or a todo list is neither "other" nor a write.
  if (kind?.startsWith("mcp:") || (kind === undefined && mcpLabel(item.name))) return row(mcpDetail(item, subject));
  if (kind === "render") return row(item.htmlRender?.title ?? subject);
  if (kind === "todo" || (kind === undefined && /todo/i.test(item.name))) {
    // The list itself hangs under the row (transcript.tsx draws it), so the row says where it stands.
    return row(subject, { ...(todoEntries(a) ? { todos: todoEntries(a) as TodoEntry[] } : {}) });
  }
  if (kind === "plan" || (kind === undefined && isPlanCall(item.name, item.plan !== undefined) && !/todo/i.test(item.name))) {
    return row(subject, { ...(item.plan ? { plan: item.plan } : {}) });
  }
  if (kind === "job" || kind === "ask" || kind === "agent") return row(subject);

  switch (item.category) {
    case "read": {
      let where = path ? shortPath(path, workspace) : item.summary;
      const from = num(a.offset) ?? num(a.start_line) ?? num(a.startLine);
      const limit = num(a.limit);
      const to = num(a.end_line) ?? num(a.endLine) ?? (from !== undefined && limit !== undefined ? from + limit - 1 : undefined);
      if (from !== undefined) where += to !== undefined ? `:${from}-${to}` : `:${from}`;
      return row(where);
    }
    case "command": {
      // The call's own command, whole as the terminal has room for it, with the model's leading note above.
      const cmd = str(a.command) ?? str(a.cmd) ?? str(a.script) ?? str(a.code) ?? str(a.input) ?? (item.summary || toolWords(item.name));
      const lang = str(a.language);
      const { note, command } = splitComments(cmd, lang === "js" ? "//" : "#");
      const bashish = /bash|shell|terminal|exec/i.test(item.name);
      const detail = bashish ? `$ ${command}` : (command.split("\n").find((l) => l.trim()) ?? command);
      return row(detail, { ...(note ? { note } : {}) });
    }
    case "search":
      // The pattern and its scope are one phrase here ("listen in src"), as the shared sentence words it.
      return row(subject);
    case "web": {
      // A page read is a Fetch, a query a Search; a fan-out names its first and how many more.
      const many = Array.isArray(a.urls) ? a.urls.length : Array.isArray(a.queries) ? a.queries.length : 1;
      return row(many > 1 ? `${subject} +${many - 1} more` : subject);
    }
    case "edit":
    case "write": {
      let diff: NeatRow["diff"];
      let more = 0;
      if (!failed && !running) {
        // The changed lines and a line of context either side: what the edit is about.
        // A folded gap is a boundary, so a line past it is not "next to" the change.
        const all = item.diff?.lines ?? [];
        const changed = (l: (typeof all)[number] | undefined) => l !== undefined && (l.kind === "add" || l.kind === "del");
        const near = all.filter((l, i) => changed(l) || (l.kind === "ctx" && (changed(all[i - 1]) || changed(all[i + 1]))));
        diff = near.slice(0, DIFF_PREVIEW_LINES).map((l) => ({ marker: l.kind === "add" ? "+" : l.kind === "del" ? "-" : " ", text: l.text }));
        more = Math.max(0, near.length - DIFF_PREVIEW_LINES);
      }
      return row(path ? shortPath(path, workspace) : subject, {
        ...(diff && diff.length > 0 ? { diff } : {}),
        ...(more > 0 ? { more } : {}),
      });
    }
    default: {
      // A script that calls other tools: its first line of code, as a command's.
      if (item.name === "codemode") {
        const code = (str(a.code) ?? (item.args || item.summary)).split("\n").filter((l) => l.trim());
        return row(code.length > 1 ? `${code[0]} …` : (code[0] ?? ""));
      }
      return row(item.summary || undefined);
    }
  }
}

/** A server's call: the server and its tool as the sentence names them, with the summary it was given. */
function mcpDetail(item: ToolItem, subject: string): string {
  return item.summary && !subject.includes(item.summary) ? `${subject} ${item.summary}` : subject;
}

/**
 * A call's head line within `budget` columns: the verb kept whole, its target
 * cut with an ellipsis once it would not fit. `spent` is everything else the
 * line carries as the caller draws it — bullet and connector, the separator,
 * a running marker, the facts block with its gap, a column of air — so the
 * target keeps exactly what is left. Rows clip their own target because the
 * renderer's truncate cuts the middle out of a word ("Normaliz...ness's
 * diff, Ship the diff view"), which reads as garbage on an 80-column pane.
 */
export function rowHead(row: NeatRow, spent: number, budget: number): { verb: string; detail: string | null } {
  const room = Math.max(6, budget - spent - row.label.length - 1);
  return { verb: row.label, detail: row.detail ? clip(row.detail, room) : null };
}

/** Short words a tool's name spells in capitals (`lsp_diagnostics` → `LSP diagnostics`). */
const UPPER = new Set(["lsp", "api", "mcp", "cli", "ui", "url", "http", "json", "pdf", "sql", "id", "bg", "pr", "ast", "llm", "tui", "fs", "css", "html"]);

/** `lsp_diagnostics` → `LSP diagnostics`: an unknown tool's name as a verb, neat-render's way. */
export function humanise(name: string): string {
  const words = name.split(/[_\-.]+/).filter(Boolean);
  if (words.length === 0) return name;
  return words.map((w, i) => (UPPER.has(w.toLowerCase()) ? w.toUpperCase() : i === 0 ? (w[0] as string).toUpperCase() + w.slice(1) : w)).join(" ");
}

/** An MCP tool's name, `mcp__<server>__<tool>`, split in two. */
export function mcpLabel(name: string): { server: string; tool: string } | undefined {
  const parts = name.split("__");
  if (parts[0] !== "mcp" || parts.length < 3) return undefined;
  return { server: parts[1] as string, tool: parts.slice(2).join("__") };
}

/** Under this a duration says nothing ("0.2s" on every row is noise): neat-render's threshold. */
export const DURATION_AFTER_MS = 1000;

/** "2.1s", "1m4s": a span as neat-render writes it. */
export function durationLabel(ms: number): string {
  if (ms < 60_000) return `${(ms / 1000).toFixed(1)}s`;
  const s = Math.floor(ms / 1000);
  return `${Math.floor(s / 60)}m${s % 60}s`;
}

/** A turn's work as it is drawn: a run of two or more calls one after another is a tree, anything else stands alone. */
export type WorkRun<T> = { kind: "tree"; calls: ToolItem[] } | { kind: "one"; row: T };

/**
 * Adjacent calls grouped the way neat-render hangs them off one tree. A call
 * with subagents keeps its own row: its agents hang under it.
 */
export function workRuns<T>(rows: T[], callOf: (row: T) => ToolItem | null): WorkRun<T>[] {
  const out: WorkRun<T>[] = [];
  let run: Array<{ row: T; call: ToolItem }> = [];
  const flush = () => {
    if (run.length >= 2) out.push({ kind: "tree", calls: run.map((r) => r.call) });
    else for (const r of run) out.push({ kind: "one", row: r.row });
    run = [];
  };
  for (const row of rows) {
    const call = callOf(row);
    if (call && !call.subagents) run.push({ row, call });
    else {
      flush();
      out.push({ kind: "one", row });
    }
  }
  flush();
  return out;
}

/** "2.1s · ~140 tokens": how long a thought took (once it was long enough to say) and how big it is. */
export function thinkingMeta(item: AssistantItem, now = Date.now()): string {
  const ms = item.at !== undefined ? (item.endedAt ?? (item.streaming ? now : undefined) ?? item.at) - item.at : 0;
  return [ms >= 250 ? durationLabel(ms) : "", `~${thoughtTokens(item.thinking)} tokens`].filter(Boolean).join(" · ");
}

/**
 * The Σ line under a finished turn: its calls, how long the turn took (the
 * turn's own clock, else the calls' span), the reasoning's size, and failures.
 * Empty when there is nothing measurable to say. `spend` (USD this client saw the
 * session's running total grow over the turn, when the harness prices the model) ends the facts.
 */
export function sigmaFacts(turn: Pick<Turn, "process" | "workAfter" | "answer" | "startedAt" | "endedAt">, spend?: number): { facts: string[]; failed: string | null } {
  const items: ChatItem[] = [...turn.process, ...turn.workAfter];
  const calls = items.filter((i): i is ToolItem => i.kind === "tool");
  let first = Number.POSITIVE_INFINITY;
  let last = 0;
  for (const c of calls) {
    if (c.at !== undefined && c.at < first) first = c.at;
    if (c.endedAt !== undefined && c.endedAt > last) last = c.endedAt;
  }
  const span = first !== Number.POSITIVE_INFINITY && last - first >= DURATION_AFTER_MS ? last - first : undefined;
  const whole = turn.startedAt !== undefined && turn.endedAt !== undefined && turn.endedAt - turn.startedAt >= DURATION_AFTER_MS ? turn.endedAt - turn.startedAt : undefined;
  // The whole turn first, so this line and the Timing sheet name one figure; the calls' own span only when the turn has no clock.
  const took = whole ?? span;
  const thinking = [...items, ...(turn.answer ? [turn.answer] : [])].reduce((n, i) => n + (i.kind === "assistant" ? i.thinking.length : 0), 0);
  const failures = calls.filter((c) => c.status === "error").length;
  const facts = [calls.length > 0 ? plural(calls.length, "call") : "", took !== undefined ? `${calls.length > 0 && whole === undefined && span !== undefined ? "over " : ""}${durationLabel(took)}` : "", thinking > 0 ? `~${tokenCount(thinking)} thought tokens` : "", spend !== undefined && spend > 0 ? spendLabel(spend) : ""].filter(Boolean);
  return { facts, failed: failures > 0 ? `${failures} failed` : null };
}

const FENCE = /^(\s*)(`{3,}|~{3,})(.*)$/;

/** A thought's title: its bold opening line when it has one (OpenAI-style summaries), else its first sentence. */
export function thoughtTitle(text: string): string {
  const bold = /^\*\*([^*\n]+)\*\*(?:\r?\n\r?\n|$)/.exec(text.trim());
  if (bold) return (bold[1] as string).trim();
  let inFence = false;
  let line = "";
  for (const l of text.split("\n")) {
    if (FENCE.test(l)) {
      inFence = !inFence;
      continue;
    }
    if (!inFence && l.trim()) {
      line = l;
      break;
    }
  }
  const plain = line.replace(/[*_`#>]+/g, "").replace(/\s+/g, " ").trim();
  const sentence = /^(.{12,}?[.!?])(?:\s|$)/.exec(plain)?.[1] ?? plain;
  return sentence.length > 72 ? `${sentence.slice(0, 71).trimEnd()}…` : sentence;
}

/** A live thought's newest line, its Markdown marks taken off: what the thinking line rolls with. */
export function latestThoughtLine(text: string): string {
  const rows = text.split("\n").map((l) => l.replace(/^[\s>*\-|#`]+/, "").trim()).filter(Boolean);
  return rows[rows.length - 1] ?? "";
}

/** "~340", "~1.2k": a thought's size in tokens, roughly. */
export function thoughtTokens(text: string): string {
  return tokenCount(text.length);
}

/** "~340" from a character count: four characters a token, as pi's own label counts. */
export function tokenCount(chars: number): string {
  const n = Math.max(1, Math.round(chars / 4));
  return n >= 1000 ? `${(n / 1000).toFixed(1)}k` : String(n);
}

/** A harness's mark on the prompt card: π for Pi, as neat-render draws it. */
export function harnessGlyph(harnessId: string): string {
  const glyphs: Record<string, string> = { pi: "π", omp: "ω", claude: "✻", hermes: "☤", opencode: "▣", codex: "⌬", dsh: "✦", grok: "✱" };
  // An instance (`claude-work`) wears its base's glyph: the same program on another folder.
  return glyphs[harnessId] ?? glyphs[instanceBaseOf(harnessId) ?? ""] ?? (harnessId[0]?.toUpperCase() ?? "›");
}
