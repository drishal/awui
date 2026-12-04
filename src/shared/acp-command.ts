// A custom ACP agent's command line, for the Settings form. Splitting is not
// a shell: quote and backslash grouping preserves literal arguments, without
// expanding variables, paths or wildcards. Joining takes a verbatim round trip.
// The reserved ids live here, rather than with the server's YAML schema, so
// every client and the config reader agree on which ids are free.
import { ACP_AGENT_ID } from "./protocol.js";

/** Harness ids awui ships, and therefore cannot give to an ACP agent. */
export const BUILT_IN_HARNESS_IDS = ["pi", "omp", "hermes", "claude", "codex", "opencode", "grok", "dsh", "awui", "fake", "fake-b"] as const;

export interface CommandParts {
  command: string;
  args: string[];
  error?: string;
}

/** Posix-style quotes used as grouping only, never shell expansion. */
export function splitCommandLine(text: string): CommandParts {
  const words: string[] = [];
  let word = "";
  let open = false;
  let quoted = false;
  let escape = false;
  let quote: "'" | '"' | null = null;
  const space = (c: string) => /\s/.test(c);
  // A pipe or command separator works only where the input really made a
  // token boundary; quoted and escaped punctuation is a literal argument.
  const unquotedSeparator = (c: string) => c === "|" || c === ";" || c === "&" || c === "`" || c === "<" || c === ">";
  const finish = (): CommandParts | null => {
    if (words.length === 0 && /^[A-Za-z_][A-Za-z0-9_]*=/.test(word)) {
      // An assignment occupies its own word; `FOO=bar program` therefore means
      // the shell sets a variable, not the command with an arbitrary basename.
      return { command: "", args: [], error: "Put variables in the environment fields. Enter only the program and its arguments" };
    }
    if (open) words.push(word);
    word = "";
    open = false;
    quoted = false;
    return null;
  };
  for (let i = 0; i < text.length; i++) {
    const c = text[i]!;
    if (escape) {
      word += c;
      escape = false;
      continue;
    }
    if (c === "\\" && quote !== "'") {
      escape = true;
      continue;
    }
    if (quote) {
      if (c === quote) quote = null;
      else word += c;
      continue;
    }
    if (c === "'" || c === '"') {
      quote = c;
      open = true;
      quoted = true;
      continue;
    }
    if (unquotedSeparator(c) && !quoted) return { command: "", args: [], error: "Use one program. Put pipes or chained commands in a terminal" };
    if (space(c)) {
      const error = finish();
      if (error) return error;
      continue;
    }
    word += c;
    open = true;
    quoted = false;
  }
  if (quote) return { command: "", args: [], error: "An argument has an unclosed quote" };
  if (escape) return { command: "", args: [], error: "An argument has an unfinished escape" };
  const error = finish();
  if (error) return error;
  if (words.length === 0) return { command: "", args: [], error: "Enter one program and its arguments" };
  return { command: words[0]!, args: words.slice(1) };
}

/** An ordinary argument needs no quoting; metacharacters stay literal. */
function commandPart(text: string): string {
  if (text !== "" && /^[A-Za-z0-9_@%+=:,./~^-]+$/.test(text)) return text;
  return `"${text.replace(/[\\"$`]/g, "\\$&")}"`;
}

/** Join the same program and arguments that splitCommandLine returns. */
export function joinCommandLine(command: string, args: string[]): string {
  if (!command) return "";
  return [commandPart(command), ...args.map(commandPart)].join(" ");
}

/** A unique config.yml id from the executable (the display name does not change its command). */
export function slugFor(command: string, name: string, taken: ReadonlySet<string>): string {
  const raw = command.split(/[\\/]/).pop() ?? name;
  const base = raw.toLowerCase().replace(/[^a-z0-9-]+/g, "-").replace(/^-+|-+$/g, "").slice(0, 32).replace(/-+$/g, "") || "agent";
  const available = (id: string) => ACP_AGENT_ID.test(id) && !(BUILT_IN_HARNESS_IDS as readonly string[]).includes(id) && !taken.has(id);
  if (available(base)) return base;
  for (let suffix = 2; suffix <= 1000; suffix++) {
    const ending = `-${suffix}`;
    const id = `${base.slice(0, 32 - ending.length).replace(/-+$/g, "")}${ending}`;
    if (available(id)) return id;
  }
  throw new Error("No available id for this agent");
}
