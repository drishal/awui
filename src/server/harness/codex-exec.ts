// Codex's code mode: one `exec` custom tool runs JavaScript that composes other tools. Its own
// custom_tool_call/dynamicToolCall frames do not name the inner calls, so this fold reads only
// statically written calls from the source and reports their arguments. It never evaluates code
// or invents results. The same source, calls, and cleaned output serve the live adapter and history.
import { boundText, isObj, toolCategory, toolPaths, toolSummary, type Obj } from "./agent-events.js";
import { scriptOutput } from "./codemode.js";
import type { ScriptCall, ScriptInfo } from "../../shared/protocol.js";

export interface CodexExecShape {
  source: string;
  script: ScriptInfo;
  output: string;
  truncated: boolean;
  exitCode: number | null;
  durationMs: number | null;
}

const CALL = /\btools\.([A-Za-z_$][\w$]*)\s*\(/g;

/** A JavaScript literal, bounded to its text. Concatenation, interpolation and expressions return null. */
function literal(source: string, from: number): { value: unknown; end: number } | null {
  let at = from;
  const space = () => {
    while (/\s/.test(source[at] ?? "")) at += 1;
  };
  space();
  const ch = source[at];
  if (ch === '"' || ch === "'") {
    const quoted = source.slice(at);
    // JSON accepts double quotes. A single-quoted string is converted only after its escapes are checked.
    const pattern = ch === '"' ? /^"(?:[^"\\]|\\[\s\S])*"/ : /^'(?:[^'\\]|\\[\s\S])*'/;
    const found = pattern.exec(quoted);
    if (!found) return null;
    try {
      const text = ch === '"' ? found[0] : `"${found[0].slice(1, -1).replace(/\\'/g, "'").replace(/\\"/g, '"').replace(/"/g, '\\"')}"`;
      return { value: JSON.parse(text) as unknown, end: at + found[0].length };
    } catch {
      return null;
    }
  }
  if (ch === "`") {
    let value = "";
    for (let i = at + 1; i < source.length; i += 1) {
      const c = source[i] as string;
      if (c === "$" && source[i + 1] === "{") return null;
      if (c === "`") return { value, end: i + 1 };
      if (c === "\\") {
        const next = source[i + 1];
        if (next !== "`" && next !== "\\" && next !== "$") return null;
        value += next;
        i += 1;
      } else value += c;
    }
    return null;
  }
  if (ch === "[") {
    const values: unknown[] = [];
    at += 1;
    for (;;) {
      space();
      if (source[at] === "]") return { value: values, end: at + 1 };
      const entry = literal(source, at);
      if (!entry) return null;
      values.push(entry.value);
      at = entry.end;
      space();
      if (source[at] === "]") return { value: values, end: at + 1 };
      if (source[at++] !== ",") return null;
    }
  }
  if (ch === "{") {
    const fields: Record<string, unknown> = {};
    at += 1;
    for (;;) {
      space();
      if (source[at] === "}") return { value: fields, end: at + 1 };
      let key: string;
      const bare = /^([A-Za-z_$][\w$]*)\s*:/.exec(source.slice(at));
      if (bare) {
        key = bare[1] as string;
        at += bare[0].length;
      } else {
        const parsed = literal(source, at);
        if (!parsed || typeof parsed.value !== "string") return null;
        key = parsed.value;
        at = parsed.end;
        space();
        if (source[at++] !== ":") return null;
      }
      const value = literal(source, at);
      if (!value) return null;
      fields[key] = value.value;
      at = value.end;
      space();
      if (source[at] === "}") return { value: fields, end: at + 1 };
      if (source[at++] !== ",") return null;
    }
  }
  const scalar = /^(?:true|false|null|-?\d+(?:\.\d+)?(?:e[+-]?\d+)?)/.exec(source.slice(at))?.[0];
  if (!scalar) return null;
  return { value: scalar === "true" ? true : scalar === "false" ? false : scalar === "null" ? null : Number(scalar), end: at + scalar.length };
}

/** The literal `tools.<name>(<arguments>)` calls a script's own source actually names. */
export function codexExecCalls(source: string): ScriptInfo {
  const calls: ScriptCall[] = [];
  for (const match of source.matchAll(CALL)) {
    const at = (match.index ?? 0) + match[0].length;
    const name = match[1] as string;
    const parsed = literal(source, at);
    if (!parsed || !/^\s*\)/.test(source.slice(parsed.end))) continue;
    // These are output and state helpers, not nested tools.
    if (["text", "store", "load", "image", "audio", "generatedImage", "notify", "exit", "yield_control"].includes(name)) continue;
    const args = parsed.value;
    calls.push({
      id: `exec:${calls.length + 1}`,
      name,
      args: JSON.stringify(args ?? {}).slice(0, 1000),
      category: toolCategory(name),
      summary: toolSummary(args, name),
      paths: toolPaths(args),
      status: "done",
    });
  }
  return { calls: calls.slice(-64), ...(calls.length > 64 ? { dropped: calls.length - 64 } : {}) };
}

/** Codex's plain string returned blocks, without manufacturing a newline between separate text() values. */
function outputBlocks(output: unknown): string[] {
  if (typeof output === "string") return [output];
  if (Array.isArray(output)) return output.map((part) => (isObj(part) && typeof part.text === "string" ? part.text : typeof part === "string" ? part : "")).filter((text) => text !== "");
  if (isObj(output) && typeof output.text === "string") return [output.text];
  return [];
}

/** The report's wall time is a fact; its header is not output. exec_command's own JSON becomes its command output. */
export function codexExecOutput(output: unknown): { output: string; truncated: boolean; exitCode: number | null; durationMs: number | null } {
  let durationMs: number | null = null;
  let exitCode: number | null = null;
  const rendered: string[] = [];
  for (const block of outputBlocks(output)) {
    if (durationMs === null) {
      const time = /(?:^|\n)Wall time ([\d.]+) seconds(?:\n|$)/.exec(block);
      if (time) durationMs = Math.round(Number(time[1]) * 1000);
    }
    const cleaned = scriptOutput(block);
    if (!cleaned) continue;
    let value: unknown;
    try {
      value = JSON.parse(cleaned) as unknown;
    } catch {
      rendered.push(cleaned);
      continue;
    }
    if (!isObj(value) || typeof value.output !== "string" || !("exit_code" in value || "session_id" in value || "wall_time_seconds" in value)) {
      rendered.push(cleaned);
      continue;
    }
    rendered.push(value.output);
    if (typeof value.exit_code === "number") exitCode = value.exit_code;
    if (durationMs === null && typeof value.wall_time_seconds === "number") durationMs = Math.round(value.wall_time_seconds * 1000);
  }
  const bounded = boundText(rendered.join("\n").replace(/^\n+/, ""));
  return { output: bounded.text, truncated: bounded.truncated, exitCode, durationMs };
}

/** One exec call as the source card Pi's codemode already draws. */
export function codexExecShape(source: string, output: unknown): CodexExecShape {
  const parsed = codexExecOutput(output);
  const script = codexExecCalls(source);
  const exited = script.calls.filter((call) => call.name === "exec_command" || call.name === "write_stdin");
  if (parsed.exitCode !== null && parsed.exitCode !== 0 && exited.length > 0) {
    for (const call of exited) call.status = "error";
  }
  if (parsed.durationMs !== null && script.calls.length === 1) script.calls[0]!.durationMs = parsed.durationMs;
  return { source, script, output: parsed.output, truncated: parsed.truncated, exitCode: parsed.exitCode, durationMs: parsed.durationMs };
}

/** The app-server reports source either as a raw string or as `{code, input}`. */
export function codexExecSource(item: Obj): string | null {
  const name = typeof item.tool === "string" ? item.tool : typeof item.name === "string" ? item.name : "";
  if (name !== "exec") return null;
  if (typeof item.input === "string") return item.input;
  if (typeof item.arguments === "string") return item.arguments;
  const args = isObj(item.arguments) ? item.arguments : {};
  return typeof args.code === "string" ? args.code : typeof args.input === "string" ? args.input : null;
}
