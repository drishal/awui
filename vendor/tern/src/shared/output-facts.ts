// Facts read from a tool call's output: "12 passed · 1 failed" for a test run,
// "3 errors in 2 files" for tsc, "4 results in 2 files" for rg, "added 12 packages"
// for npm. Each parser is small, deterministic, and claims an output only when
// it is sure of the shape (a log that merely mentions "passed" is nobody's);
// anything else returns nothing, and the row shows just its time. Parsers read
// the output as the item holds it (already cut to head and tail, 16 KB) and stop
// after MAX_LINES lines.
//
// Each parser also proposes what it read as `ToolCandidate`s — a value, the key
// it is for, and the line it came from — so a later decision (a model, in Phase
// 3) can weigh them without re-reading the text, and an audit can see which line
// a wrong one came from. A candidate is only a value the output contains:
// nothing is counted that the parser did not read. Pure and shared (src/shared),
// so the server's fold reads each output once and every client shares the answer.
import type { ToolCandidate, ToolItem } from "./protocol.js";

/** One structured line of a richer body: a search hit, a compiler error, a changed file. */
export interface FactRow {
  file?: string;
  line?: number;
  text: string;
}

export interface ToolFacts {
  kind?: "test" | "build" | "typecheck" | "git" | "search" | "listing" | "install" | "json";
  /** What the output says, shortest first: ["12 passed", "1 failed"]. */
  facts: string[];
  /** The first failing test, the first compiler error. */
  error?: string;
  /** A test/build/typecheck summary reports failures, even if the harness's call itself succeeded. */
  failed?: boolean;
  rows?: FactRow[];
  /** The values the parser read, with the line each came from: for a decision made later, never for a row. */
  candidates?: ToolCandidate[];
}

const MAX_LINES = 600;
const MAX_ROWS = 50;
const NONE: ToolFacts = { facts: [] };

type Args = Record<string, unknown>;

/** A call's arguments as an object; empty when they do not parse. */
export function toolArgs(raw: string): Args {
  try {
    const parsed: unknown = JSON.parse(raw);
    return parsed && typeof parsed === "object" && !Array.isArray(parsed) ? (parsed as Args) : {};
  } catch {
    return {};
  }
}

const plural = (n: number, word: string) => `${n} ${word}${n === 1 ? "" : "s"}`;

// eslint-disable-next-line no-control-regex
const ANSI = /\u001b\[[0-9;?]*[A-Za-z]/g;
/** A cursor move (up, to a line, to a column): how nom, Vitest and nextest redraw their status, so what follows is a new line. */
const MOVE = /\u001b\[[0-9;]*[ABEFGH]/g;

function cut(text: string, max = 140): string {
  const t = text.trim();
  return t.length > max ? `${t.slice(0, max - 1)}…` : t;
}

function count(line: string, word: string): number {
  const m = new RegExp(`(\\d+) ${word}\\b`).exec(line);
  return m ? Number(m[1]) : 0;
}

/** "12 passed", "1 failed", "2 skipped": the nonzero parts, passed first. */
function tally(passed: number, failed: number, skipped: number): string[] {
  const out: string[] = [];
  if (passed > 0) out.push(`${passed} passed`);
  if (failed > 0) out.push(`${failed} failed`);
  if (skipped > 0) out.push(`${skipped} skipped`);
  return out;
}

/** The longest evidence a candidate carries: the line's own words, cut so a list of them stays readable. */
const EVIDENCE_MAX = 120;

/** One value a parser read, with the line it read it from. */
const candidate = (key: string, value: string | number, evidence?: string): ToolCandidate => ({ key, value, source: "sniffer", ...(evidence ? { evidence: cut(evidence, EVIDENCE_MAX) } : {}) });

/** A fact list's candidates, or nothing when the parser proposed none. */
const withCandidates = (candidates: ToolCandidate[]): { candidates?: ToolCandidate[] } => (candidates.length > 0 ? { candidates } : {});

/** Vitest's `Tests  1 failed | 25 passed (26)` and Jest's `Tests:  1 failed, 25 passed, 26 total`. */
function jsTests(lines: string[]): ToolFacts | undefined {
  const summary = lines.find((l) => /^\s*Tests:?\s+.*(?:\(\d+\)|\d+ total)\s*$/.test(l));
  if (!summary) return undefined;
  const passed = count(summary, "passed");
  const failed = count(summary, "failed");
  const skipped = count(summary, "skipped") + count(summary, "todo");
  if (passed + failed + skipped === 0) return undefined;
  const found: ToolCandidate[] = [];
  if (passed > 0) found.push(candidate("passed", passed, summary));
  if (failed > 0) found.push(candidate("failed", failed, summary));
  if (skipped > 0) found.push(candidate("skipped", skipped, summary));
  // Jest prints the run's wall time on a line of its own ("Time:  2.5 s"); Vitest's summary parentheses are a count.
  const time = lines.find((l) => /^\s*Time:\s+\d/.test(l));
  const ms = time === undefined ? undefined : summaryMs(time.trim().slice("Time:".length));
  if (time !== undefined && ms !== undefined) found.push(candidate("duration_ms", ms, time));
  // The first failing test: Vitest's `FAIL  file > name` or Jest's `● suite › name`.
  let error: string | undefined;
  for (const l of lines) {
    const vitest = /^\s*FAIL\s+\S+\s+>\s+(.+)$/.exec(l);
    const jest = /^\s*●\s+(.+?)\s*$/.exec(l);
    const name = vitest ? (vitest[1] as string).split(" > ").pop() : jest ? (jest[1] as string).split(" › ").pop() : undefined;
    if (name && !/^Console\b/.test(name)) {
      error = cut(name);
      found.push(candidate("failing_test", error, l));
      break;
    }
  }
  return { kind: "test", facts: tally(passed, failed, skipped), ...(error ? { error } : {}), ...(failed > 0 ? { failed: true } : {}), ...withCandidates(found) };
}

/** The duration a runner puts at the end of its summary: Playwright's `(1.2m)`, jest's `(2.5 s)`. */
function summaryMs(line: string): number | undefined {
  const m = /\(?(\d+(?:\.\d+)?)\s*(ms|s|m)\)?\s*$/.exec(line);
  const n = m ? Number(m[1]) : NaN;
  return Number.isFinite(n) ? unitMs(n, m?.[2]) : undefined;
}

/** A runner's own unit as milliseconds: its "1.2m", "2s", or "800ms". */
function unitMs(n: number, unit: string | undefined): number {
  return unit === "m" ? n * 60_000 : unit === "s" ? n * 1000 : n;
}

/**
 * Playwright's own summary: `27 passed (1.2m)` under its failures, or a line a count
 * (`1 failed`, `3 flaky`, `2 skipped`) beside a passed line that carries the run's
 * duration. Claimed only with that duration: a run killed before its summary prints
 * a count and nothing else, and a count alone is not a finished run.
 */
function playwright(lines: string[]): ToolFacts | undefined {
  let passed = 0;
  let failed = 0;
  let skipped = 0;
  let flaky = 0;
  let claimed = 0;
  let duration: number | undefined;
  let durationLine: string | undefined;
  const found: ToolCandidate[] = [];
  const running = lines.find((l) => /^\s*Running \d+ tests? using/.test(l));
  for (const line of lines.slice(-40)) {
    const m = /^\s*(\d+) (passed|failed|flaky|skipped)\s*(?:\([^)]*\))?\s*$/.exec(line);
    if (!m) continue;
    claimed += 1;
    const n = Number(m[1]);
    if (m[2] === "passed") passed += n;
    else if (m[2] === "failed") failed += n;
    else if (m[2] === "skipped") skipped += n;
    else flaky += n;
    if (n > 0) found.push(candidate(m[2] as string, n, line));
    if (duration === undefined) {
      duration = summaryMs(line);
      if (duration !== undefined) durationLine = line;
    }
  }
  if (claimed === 0 || duration === undefined) return undefined;
  found.push(candidate("runner", "playwright", running));
  if (durationLine !== undefined) found.push(candidate("duration_ms", duration, durationLine));
  // Its failures are numbered and name the project, the file, then the test.
  let error: string | undefined;
  for (const line of lines) {
    const m = /^\s*\d+\)\s+.*›\s+(.+?)(?:\s+─{2,})?\s*$/.exec(line);
    if (m?.[1]) {
      error ??= cut(m[1]);
      if (found.filter((c) => c.key === "failing_test").length < 20) found.push(candidate("failing_test", cut(m[1]), line));
    }
    // Under a failure Playwright prints the error's own first line ("Error: Timed out 5000ms waiting for …").
    if (/^\s+Error: \S/.test(line) && found.filter((c) => c.key === "error_line").length < 20) found.push(candidate("error_line", cut(line.trim()), line));
  }
  return { kind: "test", facts: [...tally(passed, failed, skipped), ...(flaky > 0 ? [`${flaky} flaky`] : [])], ...(error ? { error } : {}), ...(failed > 0 ? { failed: true } : {}), ...withCandidates(found) };
}

/** npm's own failure line: the last `npm ERR!` says why the script or the install stopped. */
function npmError(lines: string[]): ToolFacts | undefined {
  const line = [...lines].reverse().find((l) => /^npm ERR!/.test(l.trim()));
  const text = line?.trim().replace(/^npm ERR!\s*/, "").replace(/\s+/g, " ").trim() ?? "";
  return text ? { facts: [], error: cut(text), ...withCandidates([candidate("error_line", cut(text), line)]) } : undefined;
}

/** `gh pr create`'s answer: the pull request it opened (`https://github.com/owner/repo/pull/42`). */
function ghPr(lines: string[], command: string): ToolFacts | undefined {
  if (!/\bgh\s+pr\s+create\b/.test(command)) return undefined;
  const url = lines.map((l) => l.trim()).find((l) => /^https?:\/\/\S+\/pull\/\d+$/.test(l));
  const number = url === undefined ? undefined : /\/pull\/(\d+)$/.exec(url)?.[1];
  return number ? { kind: "git", facts: [`opened #${number}`], ...withCandidates([candidate("pr_url", url as string, url), candidate("pr_number", Number(number), url)]) } : undefined;
}

/** pytest's `===== 1 failed, 2 passed in 0.12s =====`. */
function pytest(lines: string[]): ToolFacts | undefined {
  const summary = [...lines].reverse().find((l) => /^=+ .+ in [\d.]+s(?: \(.*\))? =+$/.test(l));
  if (!summary) return undefined;
  const passed = count(summary, "passed");
  const failed = count(summary, "failed") + count(summary, "errors?");
  const skipped = count(summary, "skipped");
  if (passed + failed + skipped === 0) return undefined;
  const found: ToolCandidate[] = [candidate("runner", "pytest", summary)];
  if (passed > 0) found.push(candidate("passed", passed, summary));
  if (failed > 0) found.push(candidate("failed", failed, summary));
  if (skipped > 0) found.push(candidate("skipped", skipped, summary));
  const failure = lines.find((l) => /^(?:FAILED|ERROR) \S+/.test(l));
  if (failure) found.push(candidate("failing_test", cut(failure.replace(/^(?:FAILED|ERROR) /, "")), failure));
  return { kind: "test", facts: tally(passed, failed, skipped), ...(failure ? { error: cut(failure.replace(/^(?:FAILED|ERROR) /, "")) } : {}), ...(failed > 0 ? { failed: true } : {}), ...withCandidates(found) };
}

/** cargo test's `test result: FAILED. 3 passed; 1 failed; ...` (one per test binary) and go test's `--- FAIL:` and `ok  pkg` lines. */
function cargoOrGo(lines: string[]): ToolFacts | undefined {
  const results = lines.filter((l) => /^test result: (?:ok|FAILED)\./.test(l));
  if (results.length > 0) {
    let passed = 0;
    let failed = 0;
    let ignored = 0;
    for (const l of results) {
      passed += count(l, "passed");
      failed += count(l, "failed");
      ignored += count(l, "ignored");
    }
    const fail = lines.find((l) => /^test .+ \.\.\. FAILED$/.test(l));
    const name = fail ? /^test (.+) \.\.\. FAILED$/.exec(fail)?.[1] : undefined;
    // One `test result:` line per test binary, each with its own tally.
    const last = results[results.length - 1] as string;
    const found: ToolCandidate[] = [candidate("runner", "cargo", last), candidate("binaries", results.length, last)];
    if (passed > 0) found.push(candidate("passed", passed, last));
    if (failed > 0) found.push(candidate("failed", failed, last));
    if (ignored > 0) found.push(candidate("ignored", ignored, last));
    if (fail && name) found.push(candidate("failing_test", cut(name), fail));
    return { kind: "test", facts: tally(passed, failed, ignored), ...(name ? { error: cut(name) } : {}), ...(failed > 0 ? { failed: true } : {}), ...withCandidates(found) };
  }
  const verbose = lines.filter((l) => /^\s*--- (?:PASS|FAIL):/.test(l));
  const packages = lines.filter((l) => /^(?:ok|FAIL)\s+\S+\s+(?:[\d.]+s|\(cached\))/.test(l));
  if (verbose.length > 0 || packages.length > 0) {
    const fail = lines.find((l) => /^\s*--- FAIL: \S+/.test(l));
    const name = fail ? /--- FAIL: (\S+)/.exec(fail)?.[1] : undefined;
    const error = name ? { error: cut(name) } : {};
    if (verbose.length > 0) {
      const failed = verbose.filter((l) => /--- FAIL:/.test(l)).length;
      const found: ToolCandidate[] = [candidate("runner", "go", verbose[0]), candidate("passed", verbose.length - failed, verbose[0]), candidate("failed", failed, verbose[0])];
      if (fail && name) found.push(candidate("failing_test", cut(name), fail));
      return { kind: "test", facts: tally(verbose.length - failed, failed, 0), ...error, ...(failed > 0 ? { failed: true } : {}), ...withCandidates(found) };
    }
    const failed = packages.filter((l) => l.startsWith("FAIL")).length;
    const ok = packages.length - failed;
    const found: ToolCandidate[] = [candidate("runner", "go", packages[0]), candidate("passed", ok, packages[0] as string), candidate("failed", failed, packages[0] as string)];
    return { kind: "test", facts: [...(ok > 0 ? [`${plural(ok, "package")} ok`] : []), ...(failed > 0 ? [`${failed} failed`] : [])], ...error, ...(failed > 0 ? { failed: true } : {}), ...withCandidates(found) };
  }
  return undefined;
}

/** tsc's `file(line,col): error TS…` (or the pretty `file:line:col - error TS…`) and eslint's stylish report. */
function compiler(lines: string[]): ToolFacts | undefined {
  const rows: FactRow[] = [];
  const files = new Set<string>();
  let errors = 0;
  for (const l of lines) {
    const m = /^(\S[^()]*?)(?:\((\d+),\d+\): |:(\d+):\d+ - )error (TS\d+): (.*)$/.exec(l);
    if (!m) continue;
    errors++;
    files.add(m[1] as string);
    if (rows.length < MAX_ROWS) rows.push({ file: m[1] as string, line: Number(m[2] ?? m[3]), text: `${m[4]}: ${m[5]}` });
  }
  if (errors > 0) {
    const first = rows[0];
    const found: ToolCandidate[] = [candidate("errors", errors, lines.find((l) => /error TS\d+/.test(l)) ?? ""), candidate("files", files.size, lines.find((l) => /error TS\d+/.test(l)) ?? "")];
    if (first?.file) found.push(candidate("error_line", cut(`${first.file}:${first.line}: ${first.text}`), lines.find((l) => /error TS\d+/.test(l))));
    return {
      kind: "typecheck",
      facts: [`${plural(errors, "error")} in ${plural(files.size, "file")}`],
      ...(first?.file ? { error: cut(`${first.file}:${first.line}: ${first.text}`) } : {}),
      failed: true,
      rows,
      ...withCandidates(found),
    };
  }
  // eslint: a path line, then `  12:5  error  message  rule`, and `✖ 3 problems (2 errors, 1 warning)`.
  const problems = lines.find((l) => /^\s*✖ \d+ problems? \(/.test(l));
  if (problems) {
    const e = count(problems, "errors?");
    const w = count(problems, "warnings?");
    let file = "";
    let first: string | undefined;
    for (const l of lines) {
      if (/^\/?[\w@./-]+\.[A-Za-z]+$/.test(l.trim()) && !/^\s+\d+:\d+/.test(l)) file = l.trim();
      const m = /^\s+(\d+):\d+\s+error\s+(.+?)\s{2,}\S+\s*$/.exec(l);
      if (m && !first) first = cut(`${file}:${m[1]}: ${m[2]}`);
    }
    const facts = [e > 0 ? plural(e, "error") : "", w > 0 ? plural(w, "warning") : ""].filter(Boolean);
    const found: ToolCandidate[] = [];
    if (e > 0) found.push(candidate("errors", e, problems));
    if (w > 0) found.push(candidate("warnings", w, problems));
    if (first) found.push(candidate("error_line", first, problems));
    return { kind: "build", facts, ...(first ? { error: first } : {}), ...(e > 0 ? { failed: true } : {}), ...withCandidates(found) };
  }
  return undefined;
}

/** A line whose first colon is a clock's (`Thu Dec 31 04:34:32 UTC`, a log's timestamp), which has the shape of a search hit. */
const CLOCK = /^(?:[^:]*[\sT[(])?\d{1,2}:[0-5]\d:[0-5]\d(?![\d:])/;

/** `path:line:text` and `path:line:col:text` lines: grep -n, rg, and a search tool's output. Claimed only when nearly every line has the shape. */
function grepHits(lines: string[]): ToolFacts | undefined {
  const shaped = lines.filter((l) => l.trim());
  if (shaped.length === 0) return undefined;
  const hits: FactRow[] = [];
  const files = new Set<string>();
  for (const l of shaped) {
    const m = /^(\S[^:\n]*?):(\d+)(?::\d+)?:(.*)$/.exec(l);
    if (!m || CLOCK.test(l) || /\s-\s/.test(m[1] as string)) continue;
    files.add(m[1] as string);
    if (hits.length < MAX_ROWS) hits.push({ file: m[1] as string, line: Number(m[2]), text: (m[3] as string).trim() });
  }
  let matched = 0;
  for (const l of shaped) if (/^\S[^:\n]*?:\d+(?::\d+)?:/.test(l) && !CLOCK.test(l)) matched++;
  if (matched === 0 || matched < shaped.length * 0.8) return undefined;
  return {
    kind: "search",
    facts: [`${plural(matched, "result")} in ${plural(files.size, "file")}`],
    rows: hits,
    ...withCandidates([candidate("results", matched, shaped[0]), candidate("files", files.size, shaped[0])]),
  };
}

/** `git status --short` / the long form (given the command, which tells porcelain from a listing) and `git diff --stat`'s last line. */
function git(lines: string[], command: string): ToolFacts | undefined {
  const stat = [...lines].reverse().find((l) => /^\s*\d+ files? changed(?:, \d+ insertions?\(\+\))?(?:, \d+ deletions?\(-\))?\s*$/.test(l));
  if (stat) {
    const files = count(stat, "files?");
    const added = count(stat, "insertions?");
    const removed = count(stat, "deletions?");
    const change = [added > 0 ? `+${added}` : "", removed > 0 ? `−${removed}` : ""].filter(Boolean).join(" ");
    const rows = lines.flatMap((l): FactRow[] => {
      const m = /^\s*(\S.*?)\s+\|\s+\d+/.exec(l);
      return m ? [{ file: m[1] as string, text: l.trim() }] : [];
    });
    const found: ToolCandidate[] = [candidate("files", files, stat), candidate("insertions", added, stat), candidate("deletions", removed, stat)];
    return { kind: "git", facts: [plural(files, "file"), ...(change ? [change] : [])], rows: rows.slice(0, MAX_ROWS), ...withCandidates(found) };
  }
  if (!/\bgit\s+(?:-\S+\s+)*status\b/.test(command)) return undefined;
  let changed = 0;
  let added = 0;
  const rows: FactRow[] = [];
  const short = lines.filter((l) => l.trim());
  if (short.length > 0 && short.every((l) => /^[ MADRCU?!]{2} \S/.test(l) || /^## /.test(l))) {
    for (const l of short) {
      if (l.startsWith("##")) continue;
      const code = l.slice(0, 2);
      if (code === "??" || code.includes("A")) added++;
      else changed++;
      if (rows.length < MAX_ROWS) rows.push({ file: l.slice(3), text: l });
    }
  } else if (lines.some((l) => /^On branch |^HEAD detached/.test(l))) {
    let untracked = false;
    for (const l of lines) {
      if (/^Untracked files:/.test(l)) untracked = true;
      else if (/^\S/.test(l) && !l.startsWith("(")) untracked = false;
      const m = /^\t(modified|deleted|renamed|new file|typechange):\s+(.+)$/.exec(l);
      if (m) {
        if (m[1] === "new file") added++;
        else changed++;
        if (rows.length < MAX_ROWS) rows.push({ file: m[2] as string, text: l.trim() });
      } else if (untracked && /^\t\S/.test(l)) {
        added++;
        if (rows.length < MAX_ROWS) rows.push({ file: l.trim(), text: l.trim() });
      }
    }
    if (changed + added === 0) return { kind: "git", facts: ["clean"] };
  } else return undefined;
  if (changed + added === 0) return undefined;
  const found: ToolCandidate[] = [];
  if (changed > 0) found.push(candidate("changed", changed, short[0] ?? ""));
  if (added > 0) found.push(candidate("new", added, short[0] ?? ""));
  return { kind: "git", facts: [changed > 0 ? `${changed} changed` : "", added > 0 ? `${added} new` : ""].filter(Boolean), rows, ...withCandidates(found) };
}

/** npm's "added 12 packages, and audited 13 packages in 2s", pnpm's "Packages: +12", pip's "Successfully installed a-1 b-2". */
function install(lines: string[]): ToolFacts | undefined {
  for (const l of lines) {
    const pip = /^Successfully installed (.+)$/.exec(l);
    if (pip) {
      const count = (pip[1] as string).split(/\s+/).length;
      return { kind: "install", facts: [`installed ${plural(count, "package")}`], ...withCandidates([candidate("packages_added", count, l)]) };
    }
    if (/^(?:added|removed|changed) \d+ packages?\b/.test(l)) {
      const added = /added (\d+) packages?/.exec(l);
      const removed = /removed (\d+) packages?/.exec(l);
      const changed = /changed (\d+) packages?/.exec(l);
      const facts = [added ? `added ${plural(Number(added[1]), "package")}` : "", removed ? `removed ${plural(Number(removed[1]), "package")}` : "", changed ? `changed ${plural(Number(changed[1]), "package")}` : ""].filter(Boolean);
      const found: ToolCandidate[] = [];
      if (added) found.push(candidate("packages_added", Number(added[1]), l));
      if (removed) found.push(candidate("packages_removed", Number(removed[1]), l));
      if (changed) found.push(candidate("packages_changed", Number(changed[1]), l));
      const audited = /audited (\d+) packages?/.exec(l);
      if (audited) found.push(candidate("audited", Number(audited[1]), l));
      const span = /in (\d+(?:\.\d+)?)\s*(ms|s|m)\s*$/.exec(l);
      if (span) found.push(candidate("duration_ms", unitMs(Number(span[1]), span[2]), l));
      // npm follows its tally with what its audit found ("found 0 vulnerabilities").
      const vulnerabilities = lines.map((line) => /^found (\d+) vulnerabilities?/.exec(line)).find((m) => m !== null);
      if (vulnerabilities) found.push(candidate("vulnerabilities", Number(vulnerabilities[1]), vulnerabilities[0]));
      return { kind: "install", facts, ...withCandidates(found) };
    }
    if (/^up to date, audited \d+ packages?/.test(l)) {
      const audited = /audited (\d+) packages?/.exec(l);
      return { kind: "install", facts: ["up to date"], ...withCandidates([...(audited ? [candidate("audited", Number(audited[1]), l)] : [])]) };
    }
    const pnpm = /^Packages: \+(\d+)/.exec(l);
    if (pnpm) return { kind: "install", facts: [`added ${plural(Number(pnpm[1]), "package")}`], ...withCandidates([candidate("packages_added", Number(pnpm[1]), l)]) };
  }
  return undefined;
}

/** An output that is one JSON array: "12 items". An object says nothing; what it holds is not a fact about the call. */
function json(output: string): ToolFacts | undefined {
  const t = output.trim();
  if (!t.startsWith("[") || !t.endsWith("]")) return undefined;
  try {
    const parsed: unknown = JSON.parse(t);
    return Array.isArray(parsed) ? { kind: "json", facts: [parsed.length === 0 ? "no items" : plural(parsed.length, "item")], ...withCandidates([candidate("items", parsed.length, t.slice(0, 200))]) } : undefined;
  } catch {
    return undefined;
  }
}

/**
 * What a finished call's output says, when a parser is sure of it; otherwise no
 * facts. A running call's output is partial, so it claims nothing.
 */
/** What the sniffers read: a settled call's output and the arguments that say what ran. */
export type FactSource = Pick<ToolItem, "status" | "output" | "truncated" | "args" | "category" | "toolKind" | "decided">;

export function toolFacts(item: FactSource): ToolFacts {
  if (item.status === "running" || !item.output.trim()) return NONE;
  const text = item.output.replace(ANSI, "");
  const lines = text.split("\n").slice(0, MAX_LINES);
  // A cut output (head, a gap, tail) keeps its summary at the tail, but its middle is missing: counts of lines are no longer true.
  const tail = item.truncated ? text.split("\n").slice(-200) : [];
  const seen = item.truncated ? [...lines.slice(0, 100), ...tail] : lines;
  const command = String(toolArgs(item.args).command ?? toolArgs(item.args).cmd ?? "");
  const category = item.category;
  if (category === "command" || category === "other" || category === "search") {
    if (category !== "search") {
      const found = jsTests(seen) ?? playwright(seen) ?? pytest(seen) ?? cargoOrGo(seen) ?? compiler(seen) ?? git(seen, command) ?? ghPr(seen, command) ?? install(seen);
      if (found) return found;
      // A failed script or install that printed no tally at all still says why, in npm's own words.
      if (item.status === "error") {
        const npm = npmError(seen);
        if (npm) return npm;
      }
    }
    // A truncated search lists only part of its hits: no count rather than a wrong one.
    if (!item.truncated) {
      const found = grepHits(lines) ?? json(text);
      if (found && (category !== "search" || found.kind === "search" || found.kind === "json")) return found;
    }
  }
  return decidedFacts(item) ?? NONE;
}

/** What the optional model read in an output no parser here knows (server/normalizer/reader.ts checked it against the text). */
function decidedFacts({ decided, toolKind }: FactSource): ToolFacts | undefined {
  if (!decided?.facts?.length) return undefined;
  return { ...(toolKind === "test" ? { kind: "test" as const } : {}), facts: decided.facts, ...(decided.error ? { error: decided.error } : {}), ...(decided.failed ? { failed: true } : {}) };
}

/** A command's progress while it runs: how far, out of how many, what failed, and what runs now. */
export interface TestProgress {
  done: number;
  /** 0 when the tool never announces one (node:test, Bun, a piped Vitest or cargo): a count, not a bar. */
  total: number;
  failed: number;
  /** The test (crate, build) running now, or the last one reported, as the tool names it. */
  current?: string;
  /** What is counted when it is not tests: "files", "crates", "builds", "paths", "steps", or "%". */
  unit?: string;
}

/** What follows the bold count: "/27 tests", " files" with no total, or "%". */
export function progressRest(p: TestProgress): string {
  const unit = p.unit ?? "tests";
  if (unit === "%") return "%";
  if (p.total > 0) return `/${p.total} ${unit}`;
  return ` ${p.done === 1 ? unit.replace(/s$/, "") : unit}`;
}

/** e2e-parallel's tag on each line of a shard ("[1] "): never a Playwright [n/N] counter, which has a slash. */
const SHARD = /^\[(\d+)\] (.*)$/;

/** Where boundText cut a long output: lines counted one by one would come up short past it. */
const CUT = /…\[\d+ chars omitted\]…/;

interface Phase extends TestProgress {
  unit: string;
  /** Counted a line at a time, so a cut output counts short. */
  counted?: boolean;
}

/**
 * The tools whose progress is not Playwright's, pytest's or cargo test's: Vitest, Jest, node:test (and any TAP), Bun, cargo
 * build and nextest, Nix, ninja and cmake. Every shape here was recorded from the tool, piped and on a terminal; a terminal's
 * redrawn status line is read as it is redrawn, so the newest one counts. One reader per output, fed line by line.
 */
class PhaseReader {
  private readonly phases = new Map<string, Phase>();
  private readonly seen = new Set<string>();
  /** node:test's open suites: their own closing line is not a test. */
  private readonly suites: string[] = [];
  /** The indent of the plan a TAP suite just closed with: the next, shallower "ok" is that suite. */
  private plan = -1;
  private nodeOver = false;
  /** cargo-nextest prints each failed test's own captured "running 1 test" output. */
  nextest = false;
  latest: Phase | null = null;

  private phase(unit: string): Phase {
    let p = this.phases.get(unit);
    if (!p) this.phases.set(unit, (p = { unit, done: 0, total: 0, failed: 0 }));
    this.latest = p;
    return p;
  }

  private count(unit: string, failed: boolean, current: string): true {
    const p = this.phase(unit);
    p.counted = true;
    p.done += 1;
    if (failed) p.failed += 1;
    p.current = current;
    return true;
  }

  private set(unit: string, done: number, total: number, failed: number, current?: string): true {
    const p = this.phase(unit);
    // A new total is a new run; the same one, or the first one after a bare count, keeps the failures seen.
    Object.assign(p, { done, total, failed: Math.max(failed, p.total === total || p.total === 0 ? p.failed : 0), counted: false });
    if (current) p.current = current;
    return true;
  }

  /** Whether this line was one of these tools'. `tests` says a test run the older parser reads is already on. */
  feed(raw: string, tests: boolean): boolean {
    const line = raw.trim();
    let m: RegExpExecArray | null;
    // Vitest's live summary, and Jest's: files, because the number of tests grows as files are read.
    if ((m = /^Test Files\s+(.*?)\s*\((\d+)\)$/.exec(line))) {
      const parts = [...(m[1] as string).matchAll(/(\d+) (\w+)/g)];
      return this.set("files", parts.reduce((n, p) => n + Number(p[1]), 0), Number(m[2]), Number(parts.find((p) => p[2] === "failed")?.[1] ?? 0));
    }
    if ((m = /^Test Suites: (.*?)(\d+)(?: of (\d+))? total$/.exec(line))) {
      return this.set("files", Number(m[2]), Number(m[3] ?? m[2]), Number(/(\d+) failed/.exec(m[1] as string)?.[1] ?? 0));
    }
    if ((m = /^❯ (\S+\.\w+) \d+\/\d+$/.exec(line))) {
      this.phase("files").current = m[1];
      return true;
    }
    // One line a file, all a piped Vitest or Jest says until the end.
    if ((m = /^[✓❯×✗] (\S+\.(?:test|spec)\.\w+) \(\d+ tests?\b(.*)$/.exec(line)) || (m = /^(?:PASS|FAIL) (\S+\.\w+)(?: \([\d.]+ m?s\))?$/.exec(line))) {
      const file = m[1] as string;
      if (this.phase("files").total > 0 || this.seen.has(file)) return true;
      this.seen.add(file);
      return this.count("files", line.startsWith("FAIL") || / \d+ failed/.test(m[2] ?? ""), file);
    }
    // cargo-nextest: the total, a line per test, and the terminal's bar.
    if ((m = /^Starting (\d+) tests? across \d+ binar/.exec(line))) {
      this.nextest = true;
      this.phases.delete("tests");
      return this.set("tests", 0, Number(m[1]), 0);
    }
    if ((m = /^(?:TRY \d+ )?([A-Z]+) \[[^\]]*\] \(\s*(\d+)\/(\d+)\) (.+)$/.exec(line))) {
      const p = this.phase("tests");
      p.total = Number(m[3]);
      p.done = Math.max(p.done, Number(m[2]));
      if (!/^(PASS|LEAK|FLAKY|SLOW)$/.test(m[1] as string) && !this.seen.has(m[2] as string)) {
        this.seen.add(m[2] as string);
        p.failed += 1;
      }
      p.current = m[4];
      return true;
    }
    if ((m = /^Running \[[\d: ]+\]\D*?(\d+)\/(\d+): ?(.*)$/.exec(line))) {
      return this.set("tests", Number(m[1]), Number(m[2]), Number(/(\d+) failed/.exec(m[3] as string)?.[1] ?? 0));
    }
    // node:test, on a terminal and as TAP; a plan announced first (bats) is the total.
    if ((m = /^▶ (.+)$/.exec(line))) {
      this.suites.push(m[1] as string);
      return true;
    }
    if ((m = /^([✔✖﹣]) (.+?) \([\d.]+ms\)(?: # .*)?$/.exec(line))) {
      const suite = this.suites.lastIndexOf(m[2] as string);
      if (suite >= 0) this.suites.splice(suite, 1);
      else if (!this.nodeOver) this.count("tests", m[1] === "✖", m[2] as string);
      return true;
    }
    if ((m = /^(?:ℹ|#) tests (\d+)$/.exec(line))) {
      this.nodeOver = true;
      return this.set("tests", Number(m[1]), Number(m[1]), 0);
    }
    if ((m = /^(\s*)1\.\.(\d+)$/.exec(raw.trimEnd()))) {
      const indent = (m[1] as string).length;
      if (indent > 0) this.plan = indent;
      else if (!this.phases.has("tests") && Number(m[2]) > 0) this.phase("tests").total = Number(m[2]);
      return true;
    }
    if ((m = /^(\s*)(not )?ok \d+ (?:- )?(.+?)(?: # .*)?$/.exec(raw.trimEnd()))) {
      const suite = (m[1] as string).length < this.plan;
      this.plan = -1;
      return suite || this.count("tests", m[2] !== undefined, m[3] as string);
    }
    // Bun: "(pass) name [1.2ms]" piped, "✓ name [1.2ms]" on a terminal.
    if ((m = /^\((pass|fail|skip|todo)\) (.+?)(?: \[[\d.]+m?s\])?$/.exec(line)) || (m = /^([✓✗]) (.+) \[[\d.]+m?s\]$/.exec(line))) {
      return this.count("tests", m[1] === "fail" || m[1] === "✗", m[2] as string);
    }
    // cargo build: the terminal's bar, or a line per crate.
    if ((m = /^Building \[[=> ]*\]\s+(\d+)\/(\d+)(?:: (.*))?$/.exec(line))) return this.set("crates", Number(m[1]), Number(m[2]), 0, m[3]);
    if (/^Finished `/.test(line)) {
      const p = this.phases.get("crates");
      if (p && p.total > 0) p.done = p.total;
      return true;
    }
    if ((m = /^(?:Compiling|Checking) (\S+) v\d/.exec(line))) {
      if (this.phase("crates").total > 0) return true;
      return this.count("crates", false, m[1] as string);
    }
    // Nix on a terminal: "[1/4/9 built, 2/30 copied (…)] building x" is running/done/expected.
    if ((m = /^\[([^\]]* (?:built|copied)\b[^\]]*)\] ?(.*)$/.exec(line))) {
      const read = (word: string) => new RegExp(`(\\d+)\\/(\\d+) ${word}\\b(?: \\((\\d+) failed\\))?`).exec(m?.[1] as string);
      const built = read("built");
      const at = built ?? read("copied");
      return at ? this.set(built ? "builds" : "paths", Number(at[1]), Number(at[2]), Number(at[3] ?? 0), m[2]) : true;
    }
    // nom (which nh runs): its totals row, running, done and waiting builds.
    if ((m = /∑ ⏵ (\d+) │ ✔ (\d+) │ ⏸ (\d+)/.exec(line))) return this.set("builds", Number(m[2]), Number(m[1]) + Number(m[2]) + Number(m[3]), 0);
    // Nix piped: the plan, then a line as each build or download starts (so the one before it is done).
    if ((m = /^th(?:is|ese (\d+)) (derivation|path)s? will be (?:built|fetched)\b.*:$/.exec(line))) {
      const unit = m[2] === "derivation" ? "builds" : "paths";
      // The builds are announced first: they start a new plan, and so do downloads after a build has run.
      if (unit === "builds" || this.phases.get("builds")?.current) this.phases.clear();
      const p = this.phase(unit);
      p.total = Number(m[1] ?? 1);
      p.failed = 0;
      p.done = -1;
      p.counted = true;
      return true;
    }
    if ((m = /^(building|copying path) '\/nix\/store\/[a-z0-9]{32}-(.+?)(?:\.drv)?'/.exec(line))) {
      const unit = m[1] === "building" ? "builds" : "paths";
      const p = this.phases.get(unit);
      if (!p || p.total === 0) return true;
      p.done = Math.min(p.done + 1, p.total);
      p.current = m[2];
      // Downloads run beside builds: once anything builds, the builds are the bar.
      if (unit === "builds" || !this.phases.get("builds")?.current) this.latest = p;
      return true;
    }
    // ninja, cmake and yarn: only while no better-known tool is talking, since any program may print a "[3/5]".
    if (tests || (this.latest && this.latest.unit !== "steps" && this.latest.unit !== "%")) return false;
    if ((m = /^\[\s*(\d+)\/(\d+)\] (?!.* › )(\S.*)$/.exec(line)) && Number(m[2]) > 1 && Number(m[1]) <= Number(m[2])) return this.set("steps", Number(m[1]), Number(m[2]), 0, m[3]);
    if ((m = /^\[\s*(\d{1,3})%\] (\S.*)$/.exec(line)) && Number(m[1]) <= 100) return this.set("%", Number(m[1]), 100, 0, m[2]);
    return false;
  }

  /** The newest phase as progress; null when it has nothing sure to say. */
  read(cutShort: boolean): TestProgress | null {
    const p = this.latest;
    if (!p || (p.counted && cutShort) || (p.total <= 0 && p.done <= 0)) return null;
    const done = Math.max(0, p.total > 0 ? Math.min(p.done, p.total) : p.done);
    return { done, total: p.total, failed: Math.min(p.failed, done), ...(p.current ? { current: cut(p.current, 160) } : {}), ...(p.unit !== "tests" ? { unit: p.unit } : {}) };
  }
}

/**
 * How far a running command has got, read from the output it has printed so
 * far. Runners that announce their total up front say "19 of 27" (Playwright's
 * "Running 27 tests", pytest's "collected 27 items", cargo's "running 27
 * tests"), and PhaseReader knows the builds and the other test runners. The tool that
 * spoke last is the one shown. Shards tagged by e2e-parallel ("[1] …") are counted apiece and
 * added up. Reads the head (the total) and tail (the newest progress) the item keeps.
 */
export function testProgress(output: string): TestProgress | null {
  const lines = output.replace(MOVE, "\n").replace(ANSI, "").split(/\r\n|\r|\n/);
  const reader = new PhaseReader();
  const shards = new Map<string, { total: number; done: number; failed: number; failedSeen: Set<string> }>();
  const shardOf = (key: string) => {
    let s = shards.get(key);
    if (!s) shards.set(key, (s = { total: 0, done: 0, failed: 0, failedSeen: new Set() }));
    return s;
  };
  let current: string | undefined;
  let pytestPercent: number | null = null;
  for (const raw of lines) {
    const tagged = SHARD.exec(raw);
    const key = tagged ? (tagged[1] as string) : "";
    const line = tagged ? (tagged[2] as string) : raw;
    if (reader.feed(line, [...shards.values()].some((s) => s.total > 0))) continue;
    if (reader.nextest) continue;
    const before = shards.get(key)?.total ?? 0;
    const s = shardOf(key);
    let m: RegExpExecArray | null;
    // Playwright: the total, then the line reporter's [n/N] (test n starting) or the list reporter's "✓  12 [project] › …".
    if ((m = /^Running (\d+) tests? using \d+ workers?/.exec(line.trim()))) s.total = Number(m[1]);
    // Only with Playwright's "›" between project, file, and title: ninja and cmake print "[12/40] Building …" too.
    else if ((m = /^\[(\d+)\/(\d+)\] (.+ › .+)$/.exec(line.trim()))) {
      s.total = Number(m[2]);
      s.done = Math.max(s.done, Number(m[1]) - 1);
      current = (m[3] as string).trim();
    } else if ((m = /^\s*([✓✘×✔-])\s+(\d+) (\[.+ › .+)$/.exec(line))) {
      s.done = Math.max(s.done, Number(m[2]));
      if ((m[1] === "✘" || m[1] === "×") && !s.failedSeen.has(m[2] as string)) {
        s.failedSeen.add(m[2] as string);
        s.failed += 1;
      }
      current = (m[3] as string).replace(/\s+\(\d+(\.\d+)?m?s\)$/, "").trim();
    } else if ((m = /^\s{2}(\d+)\) \[/.exec(line))) {
      // The line reporter's numbered failures: the highest number is how many failed so far.
      s.failed = Math.max(s.failed, Number(m[1]));
    }
    // pytest: the total, then a file's result letters (or -v's PASSED/FAILED lines) with a percentage.
    else if ((m = /^collected (\d+) items?/.exec(line.trim()))) s.total = Number(m[1]);
    else if ((m = /^(\S+\.py)\s+([.FEsxX]+)\s+\[\s*(\d+)%\]$/.exec(line.trim()))) {
      s.done += (m[2] as string).length;
      s.failed += ((m[2] as string).match(/[FE]/g) ?? []).length;
      current = m[1];
      pytestPercent = Number(m[3]);
    } else if ((m = /^(\S+::\S+) (PASSED|FAILED|ERROR|SKIPPED|XFAIL|XPASS)\s+\[\s*(\d+)%\]$/.exec(line.trim()))) {
      s.done += 1;
      if (m[2] === "FAILED" || m[2] === "ERROR") s.failed += 1;
      current = m[1];
      pytestPercent = Number(m[3]);
    }
    // cargo test: each binary's "running N tests", then a line per test.
    else if ((m = /^running (\d+) tests?$/.exec(line.trim()))) s.total += Number(m[1]);
    else if ((m = /^test (\S+) \.\.\. (ok|FAILED|ignored)/.exec(line.trim()))) {
      s.done += 1;
      if (m[2] === "FAILED") s.failed += 1;
      current = m[1];
    }
    // A test run that announces itself after a build is what runs now.
    if (s.total !== before) reader.latest = null;
  }
  const phase = reader.read(CUT.test(output));
  if (phase) return phase;
  let total = 0;
  let done = 0;
  let failed = 0;
  for (const s of shards.values()) {
    total += s.total;
    done += Math.min(s.done, s.total || s.done);
    failed += s.failed;
  }
  // pytest's output is cut to head and tail, so counted letters can fall short: its own percentage is the floor.
  if (pytestPercent !== null && total > 0) done = Math.max(done, Math.round((pytestPercent / 100) * total));
  if (total <= 0) return null;
  return { done: Math.min(done, total), total, failed, ...(current ? { current: cut(current, 160) } : {}) };
}
