// Small, readable result summaries for awui's PR/CI/watch/routine tools. The server's result marker
// carries its own structured data through harnesses that retain text alone. Legacy known output words
// have an exact fallback; anything else stays with the ordinary output/JSON rendering on each client.
/** The server owns the fact shape; this module is its one parser from known orchestration data. */
export interface OrchCardSummary {
  heading: string;
  /** At most four short lines; no unbounded raw JSON. */
  facts: string[];
  /** A CI log, already head/tail bounded and secret-scrubbed by pr-tools.ts. */
  log?: string;
}
import type { ToolItem } from "./protocol.js";
import { awuiOpenCodeTool } from "./awui-mcp.js";
import { cadenceLabel, type RoutineCadence } from "./routine-schedule.js";

export const ORCH_CARD_MARKER = "awui-orchestration-card:";


type ToolResult = Pick<ToolItem, "name" | "args" | "output" | "truncated">;
type Obj = Record<string, unknown>;
const TOOLS = new Set(["pr_read", "ci_logs", "pr_watch", "pr_unwatch", "pr_create", "ci_rerun", "routine_propose", "role_propose"]);

const object = (value: unknown): Obj | undefined => typeof value === "object" && value !== null && !Array.isArray(value) ? value as Obj : undefined;
const word = (value: unknown, max = 200): string | undefined => typeof value === "string" && value.trim() ? value.trim().replace(/\s+/g, " ").slice(0, max) : undefined;
const int = (value: unknown): number | undefined => typeof value === "number" && Number.isSafeInteger(value) && value >= 0 ? value : undefined;
const limit = (text: string, max = 160): string => text.length > max ? `${text.slice(0, max - 3)}...` : text;
const plural = (n: number, word: string): string => `${n} ${word}${n === 1 ? "" : "s"}`;

export function orchestrationCardTool(name: string): string | undefined {
  const bare = name.startsWith("mcp__awui-orchestrate__") ? name.slice("mcp__awui-orchestrate__".length) : (awuiOpenCodeTool(name, "orchestrate") ?? name);
  return TOOLS.has(bare) ? bare : undefined;
}

export function orchestrationCardText(tool: string, data: unknown): string {
  if ((tool === "pr_create" || tool === "ci_rerun") && object(data)?.state === "declined") return `${ORCH_CARD_MARKER}${JSON.stringify({ state: "declined" })}`;
  return `${ORCH_CARD_MARKER}${JSON.stringify(data)}`;
}

function markedData(text: string): unknown {
  const at = text.lastIndexOf(`\n${ORCH_CARD_MARKER}`);
  const start = at >= 0 ? at + 1 : text.startsWith(ORCH_CARD_MARKER) ? 0 : -1;
  if (start < 0) return undefined;
  const raw = text.slice(start + ORCH_CARD_MARKER.length).split("\n")[0]?.trim();
  if (!raw) return undefined;
  try {
    return JSON.parse(raw) as unknown;
  } catch {
    return undefined;
  }
}

function argumentsOf(text: string): Obj {
  try {
    return object(JSON.parse(text)) ?? {};
  } catch {
    return {};
  }
}

const urlNumber = (value: unknown): number | undefined => int(Number(/\/pull\/([0-9]+)/.exec(String(value ?? ""))?.[1]));

function prSummary(data: Obj): OrchCardSummary {
  const number = int(data.number) ?? urlNumber(data.url);
  const state = word(data.state, 40) ?? "UNKNOWN";
  const title = word(data.title) ?? "Pull request";
  const heading = number === undefined ? limit(title) : limit(`#${number} ${title}`);
  const facts = [`${state}${data.isDraft === true ? " (draft)" : ""}`];
  if (!Array.isArray(data.checks)) return { heading, facts };
  let failed = 0;
  let pending = 0;
  const failing: string[] = [];
  for (const check of data.checks.slice(0, 20)) {
    const row = object(check);
    const name = word(row?.name, 120);
    const state = word(row?.state, 40);
    if (!name || !state) continue;
    if (/fail|error|cancel|timeout/i.test(state)) {
      failed += 1;
      if (failing.length < 3) failing.push(name);
    } else if (!/success|pass|neutral|skipp/i.test(state)) pending += 1;
  }
  facts.push(`${plural(data.checks.length, "check")}${failed > 0 ? `: ${failed} failed` : pending > 0 ? `: ${pending} pending` : data.checks.length > 0 ? ": all passing" : ""}`);
  if (failing.length > 0) facts.push(`Failed: ${limit(failing.join("; "))}`);
  return { heading, facts: facts.slice(0, 4) };
}

function logSummary(data: Obj): OrchCardSummary | undefined {
  if (typeof data.log !== "string") return undefined;
  const name = word(data.check, 120) ?? "failing check";
  const log = data.log as string;
  return { heading: `CI log: ${data.pr === undefined ? name : `PR #${String(data.pr)} / ${name}`}`, facts: [log.includes("characters of log omitted]") ? "Log clipped: head and tail" : "CI failing-check output"], log };
}

function watchSummary(data: Obj, watching: boolean): OrchCardSummary | undefined {
  if (word(data.url, 2_048) === undefined) return undefined;
  const number = urlNumber(data.url);
  return { heading: `${watching ? "Watching" : "Stopped watching"}${number === undefined ? " pull request" : ` PR #${number}`}`, facts: [word(data.title, 140) ?? word(data.url, 200) as string, data.state === undefined ? undefined : `State: ${word(data.state, 40)}`, data.deliveredCount === undefined ? undefined : `Delivered ${int(data.deliveredCount) ?? 0}`].filter((value): value is string => value !== undefined) };
}

export function orchestrationCardOf(tool: string, data: unknown): OrchCardSummary | undefined {
  const record = object(data ?? {});
  const state = record?.state;
  if (state === "declined" && (tool === "pr_create" || tool === "ci_rerun")) return { heading: "Declined", facts: ["Nothing pushed, re-run, or created"] };
  switch (tool) {
    case "pr_read": return record && (int(record.number) !== undefined || urlNumber(record.url) !== undefined) && word(record.title) !== undefined && word(record.state) !== undefined ? prSummary(record) : undefined;
    case "ci_logs": return record ? logSummary(record) : undefined;
    case "pr_watch": return record ? watchSummary(record, true) : undefined;
    case "pr_unwatch": return record ? watchSummary(object(record.removed) ?? record, false) : undefined;
    case "pr_create": {
      const title = word(record?.title, 160) ?? "Pull request";
      const facts = [record?.draft === false ? "Ready for review" : "Draft", word(record?.url, 2_048)].filter((value): value is string => value !== undefined);
      return { heading: `Created${urlNumber(record?.url) === undefined ? `: ${title}` : ` PR #${urlNumber(record?.url)}: ${title}`}`, facts };
    }
    case "ci_rerun": {
      const number = int(record?.pr);
      if (number === undefined || !Array.isArray(record?.reruns)) return undefined;
      return { heading: `Re-run requested on PR #${number}`, facts: record.reruns.slice(0, 4).map((line) => typeof line === "string" ? limit(line) : "").filter(Boolean) };
    }
    case "routine_propose": {
      const state = word(record?.state, 40);
      if (!state) return undefined;
      const cadence = object(record?.cadence);
      return { heading: word(record?.name, 80) ?? "Routine", facts: [cadence?.kind ? cadenceLabel(cadence as RoutineCadence) : "Proposed schedule", state === "created" ? `Approved: ${record?.enabled === true ? "enabled" : "disabled"}` : state === "declined" ? "Declined: nothing created" : state === "pending" ? "Waiting for approval" : limit(state, 120)] };
    }
    case "role_propose": {
      const state = word(record?.state, 40);
      if (!state) return undefined;
      const action = word(record?.action, 20) ?? "save";
      const harness = word(record?.harness, 64);
      const target = action === "save" && harness ? `${harness} · ${word(record?.model, 160) ?? "its default model"}` : undefined;
      const done = action === "remove" ? "Removed from Settings" : action === "starters" ? "Added to Settings" : "Saved to Settings";
      const status = state === "saved" ? done : state === "declined" ? "Declined: nothing changed" : state === "failed" ? "Approved, but not saved" : state === "pending" ? "Waiting for approval" : state === "chat" ? "In this chat only" : limit(state, 120);
      const heading = action === "starters" ? "Starter roles" : `${action === "remove" ? "Remove role" : "Role"} ${word(record?.id, 64) ?? ""}`.trim();
      return { heading, facts: target ? [target, status] : [status] };
    }
    default: return undefined;
  }
}


/** The server's own old pr_read wording, and nothing that merely resembles it. */
export function prReadSummary(text: string): OrchCardSummary | undefined {
  const lines = text.trimEnd().split("\n");
  if (lines.length < 3 || !/^#[1-9][0-9]* .+/.test(lines[0] as string) || !/^[A-Z]+ (?:.*) -> /.test(lines[1] as string)) return undefined;
  if (!/^https:\/\//.test(lines[2] as string) && lines[2] !== "No checks reported.") return undefined;
  let failed = 0;
  let pending = 0;
  const failedNames: string[] = [];
  for (const line of lines.slice(2)) {
    const check = /^(.+): ([A-Za-z_]+)$/.exec(line);
    if (check && /fail|error|cancel|timeout/i.test(check[2] as string)) {
      failed += 1;
      if (failedNames.length < 3) failedNames.push(check[1] as string);
    } else if (check) pending += 1;
    else if (line !== "No checks reported.") pending += 1;
  }
  const state = (lines[1] as string).split(" ", 1)[0] as string;
  const total = Math.max(0, lines.length - 3);
  const facts = [`${state}${/\(draft\)$/.test(lines[0] as string) ? " (draft)" : ""}`, `${plural(total, "check")}${failed > 0 ? `: ${failed} failed` : pending > 0 ? `: ${pending} pending` : total > 0 ? ": all passing" : ""}`];
  if (failedNames.length > 0) facts.push(`Failed: ${limit(failedNames.join("; "))}`);
  return { heading: (lines[0] as string).replace(/ \(draft\)$/, ""), facts: facts.slice(0, 4) };
}

function legacyCard(tool: string, output: string, args: Obj): OrchCardSummary | undefined {
  const text = output.trim();
  if (tool === "pr_read") return prReadSummary(text);
  if ((tool === "pr_create" || tool === "ci_rerun") && text === "The person declined; nothing was pushed, re-run, or created.") return orchestrationCardOf(tool, { state: "declined" });
  if (tool === "pr_create") {
    const url = /^Created (\S+?)(?: \(draft\))?\. /.exec(text)?.[1];
    const argsTitle = word(args.title, 160);
    return url ? { heading: `Created${urlNumber(url) === undefined && !argsTitle ? " pull request" : ` PR #${urlNumber(url)}${argsTitle ? `: ${argsTitle}` : ""}`}`, facts: [text.includes("(draft)") ? "Draft" : url] } : undefined;
  }
  if (tool === "ci_rerun") {
    const match = /^Re-run requested on #(\d+):\n(.+)$/.exec(text);
    return match ? orchestrationCardOf(tool, { pr: Number(match[1]), reruns: (match[2] as string).split("\n").slice(0, 4) }) : undefined;
  }
  if (tool === "pr_watch" || tool === "pr_unwatch") {
    const match = tool === "pr_watch" ? /^Watching (\S+) /.exec(text) : /^Stopped watching (\S+)\./.exec(text);
    return match ? { heading: `${tool === "pr_watch" ? "Watching" : "Stopped watching"}${urlNumber(match[1]) === undefined ? " pull request" : ` PR #${urlNumber(match[1])}`}`, facts: [match[1] as string] } : undefined;
  }
  if (tool === "ci_logs") {
    const at = text.indexOf(": ");
    if (at < 0) return undefined;
    const name = text.slice(0, at);
    const pr = int(args.pr);
    return { heading: `CI log: ${pr === undefined ? name : `PR #${pr} / ${name}`}`, facts: [text.includes("characters of log omitted]") ? "Log clipped: head and tail" : "CI failing-check output"], log: text.slice(at + 2) };
  }
  if (tool === "routine_propose") {
    const state = text.startsWith("Still waiting") ? "pending" : text.startsWith("The person declined") || text.startsWith("Not added:") ? "declined" : text.startsWith("The person accepted") ? "created" : undefined;
    if (!state) return undefined;
    return orchestrationCardOf(tool, { state, ...(state === "created" ? { enabled: text.includes("switched on") } : {}), name: args.name, cadence: args.schedule });
  }
  if (tool === "role_propose") {
    // The native server's own result words (it carries no marker), with the card's facts from the call's arguments.
    const state = text.startsWith("Still waiting") ? "pending" : text.startsWith("The person declined") ? "declined" : text.startsWith("The person said yes") ? "failed" : /^(?:Saved|Removed|Added) the /.test(text) ? "saved" : text.startsWith("Made the ") ? "chat" : undefined;
    return state ? orchestrationCardOf(tool, { state, action: args.action, id: args.id, harness: args.harness, model: args.model }) : undefined;
  }
  return undefined;
}

/** Same function on a live item and every replayed one: marker data first, exact legacy words second. */
export function orchestrationCard(item: ToolResult): OrchCardSummary | undefined {
  const tool = orchestrationCardTool(item.name);
  if (!tool) return undefined;
  const data = markedData(item.output);
  const fallback = data === undefined ? legacyCard(tool, item.output, argumentsOf(item.args)) : undefined;
  return (data !== undefined ? orchestrationCardOf(tool, data) : fallback) ?? (data !== undefined ? legacyCard(tool, item.output.slice(0, item.output.lastIndexOf(ORCH_CARD_MARKER)), argumentsOf(item.args)) : undefined);
}
