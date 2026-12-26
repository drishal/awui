// What kinds of tools a run used, for the card header's icon stack: one chip per
// kind in first-use order, an MCP server counting as a kind of its own, "+N" for
// the rest. Also the monogram and hue an MCP server's chip wears. Pure.
import { awuiOpenCodeFamily } from "../shared/awui-mcp.js";
import type { ChatItem, ToolCategory, ToolKind } from "../shared/protocol.js";
import { toolFacts } from "../shared/output-facts.js";
import { isPlanCall, isScriptCall, orchestrationTool, scriptCallKinds } from "../shared/tool-row.js";
import type { CallKind } from "../shared/tool-row.js";

/** A kind as the icon stack draws it: the category's glyph, a server's monogram, or the checklist. */
export interface ToolKindChip {
  /** Distinct per kind: the category, or `mcp:<server>`. */
  key: string;
  category: ToolCategory;
  /** The MCP server, for a monogram chip. */
  server?: string;
  /** A command whose output was a test run: it wears the test glyph, and is a kind of its own. */
  test?: boolean;
  /** A todo or plan call: it wears the checklist, and is a kind of its own. */
  plan?: boolean;
  /** A script that calls other tools (Pi's codemode): it wears the braces, and is a kind of its own. */
  script?: boolean;
}

/** The chip a server-side kind wears: a monogram for an MCP server, the checklist for a plan or a todo, the run glyph for a test. */
function chipOf(kind: ToolKind, category: ToolCategory): ToolKindChip {
  if (kind.startsWith("mcp:")) return { key: kind, category, server: kind.slice(4) };
  if (kind === "test") return { key: "test", category: "command", test: true };
  if (kind === "plan" || kind === "todo") return { key: "plan", category, plan: true };
  if (kind === "script") return { key: "script", category, script: true };
  return { key: kind, category: kind as ToolCategory };
}

/** The kind of one call: its MCP server, a test run (a command whose output tool-facts reads as one), else its category. */
export function toolKind(item: Extract<ChatItem, { kind: "tool" }>): ToolKindChip {
  // The server decided the family (agent-events.ts `toolKindOf`); a snapshot stored before it existed has none.
  if (item.toolKind) return chipOf(item.toolKind, item.category);
  // A delegation through awui's own surface is an agent call, whichever bridge carried it (the
  // extension's plain names, or the MCP server's `mcp__awui-orchestrate__…`): it wears the agents
  // mark rather than its server's monogram.
  if (orchestrationTool(item.name)) return { key: "agent", category: "agent" };
  // A server's tool, as Claude Code and Codex name them (`mcp__<server>__<tool>`) or as OpenCode
  // does (`<server>_<tool>`); awui's own per-chat servers on OpenCode all read as "awui".
  const server = /^mcp__(.+?)__/.exec(item.name)?.[1] ?? (awuiOpenCodeFamily(item.name) ? "awui" : undefined);
  if (server) return { key: `mcp:${server}`, category: item.category, server };
  if (isScriptCall(item)) return { key: "script", category: item.category, script: true };
  // Agents win over the call's own kind: omp's eval spawns them from inside code.
  if (item.subagents) return { key: "agent", category: "agent" };
  if (item.category === "command" && toolFacts(item).kind === "test") return { key: "test", category: "command", test: true };
  if (isPlanCall(item.name, item.plan !== undefined)) return { key: "plan", category: item.category, plan: true };
  return { key: item.category, category: item.category };
}

/**
 * The glyph a row's lead draws, from the chip its run's stack drew: a passing test run wears the
 * flask there, so it must wear it on the row too rather than the command's terminal.
 */
export function rowMark(kind: ToolKindChip): { category: ToolCategory; test: boolean; plan: boolean; script: boolean } {
  return { category: kind.category, test: kind.test === true, plan: kind.plan === true, script: kind.script === true };
}


/** A script's inner call family as the category chip the row's lead draws. */
function chipForCallKind(kind: CallKind): ToolKindChip {
  switch (kind) {
    case "read":
      return { key: "read", category: "read" };
    case "edit":
      return { key: "edit", category: "edit" };
    case "write":
      return { key: "write", category: "write" };
    case "command":
      return { key: "command", category: "command" };
    case "search":
      return { key: "search", category: "search" };
    case "fetch":
    case "websearch":
      return { key: "web", category: "web" };
    case "agents":
      return { key: "agent", category: "agent" };
    case "step":
      return { key: "script", category: "command", script: true };
    default:
      return { key: "other", category: "other" };
  }
}

/** The distinct inner-call kinds a script made, as chips for the row's lead (not marked as script). */
export function scriptCallChips(item: Extract<ChatItem, { kind: "tool" }>): ToolKindChip[] {
  const seen = new Set<string>();
  const out: ToolKindChip[] = [];
  for (const kind of scriptCallKinds(item)) {
    const chip = chipForCallKind(kind);
    if (seen.has(chip.key)) continue;
    seen.add(chip.key);
    out.push(chip);
  }
  return out;
}


/** The one chip a script row's lead draws: the sole inner kind, or the first-seen when mixed. */
export function scriptLeadChip(item: Extract<ChatItem, { kind: "tool" }>): ToolKindChip | undefined {
  return scriptCallChips(item)[0];
}

/** The distinct kinds of tool the items called, in the order each was first used. */
export function toolKinds(items: readonly ChatItem[]): ToolKindChip[] {
  const seen = new Map<string, ToolKindChip>();
  for (const item of items) {
    if (item.kind !== "tool") continue;
    const kind = toolKind(item);
    if (!seen.has(kind.key)) seen.set(kind.key, kind);
  }
  return [...seen.values()];
}

/** The chips to draw (at most `max`) and how many kinds are left out. */
export function iconStack(kinds: readonly ToolKindChip[], max = 3): { shown: ToolKindChip[]; more: number } {
  return { shown: kinds.slice(0, max), more: Math.max(0, kinds.length - max) };
}

/** An MCP server's chip letters: the first letter, or the first of each of the first two words ("GH" for "git-hub"). */
export function monogram(server: string): string {
  const words = server.split(/[^\p{L}\p{N}]+/u).filter(Boolean);
  const letters = words.length > 1 ? `${words[0]?.[0] ?? ""}${words[1]?.[0] ?? ""}` : (words[0]?.[0] ?? server[0] ?? "?");
  return letters.toUpperCase();
}

/** A stable hue slot (0 to 3) for a server name; the stylesheet maps each slot onto theme tokens. */
export function serverHue(server: string): number {
  let h = 0;
  for (const ch of server) h = (h * 31 + ch.charCodeAt(0)) >>> 0;
  return h % 4;
}

/** "Used 1 tool", "Used 6 tools". */
export function usedLabel(n: number): string {
  return `Used ${n} ${n === 1 ? "tool" : "tools"}`;
}
