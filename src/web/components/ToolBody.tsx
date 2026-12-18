// What an opened tool row shows, by kind: an edit or write as its diff
// (green additions, red removals, the changed words marked), a command as a
// terminal, a read under its file, a search under its pattern, a fetch under
// its URL, and anything else as its arguments' key-value rows. Each sits in
// one card with a header naming what it touched.
import { createContext, Fragment, useContext, useMemo, useRef, useState, type CSSProperties, type ReactNode } from "react";
import type { DiffLine, ToolDiff, ToolItem } from "../../shared/protocol.js";
import type { LineOrigin } from "../../shared/review.js";
import { completionTransition } from "../completion.js";
import { todoEntries, type TodoEntry } from "../../shared/todo-entries.js";

import { highlightLines, languageOf, type Token } from "../highlight.js";
import { IconCheck, IconCircle, IconDot, IconFile, IconGlobe, IconSearch, IconTerminal, IconX } from "../icons.js";
import { parseJsonContainer } from "../json-tree.js";
import { relativePath } from "../turns.js";
import { toolFacts } from "../../shared/output-facts.js";
import { echoesDiff, isScriptCall } from "../../shared/tool-row.js";
import { FileLink } from "./FileLink.js";
import { JsonTree } from "./JsonTree.js";
import { ScriptBody } from "./ScriptBody.js";

import { orchestrationCard } from "../../shared/orchestration-card.js";
type Args = Record<string, unknown>;

/** The arguments the server stored, when they are a JSON object. */
function parseArgs(args: string): Args | null {
  try {
    const parsed: unknown = JSON.parse(args);
    return parsed && typeof parsed === "object" && !Array.isArray(parsed) ? (parsed as Args) : null;
  } catch {
    return null;
  }
}

const str = (args: Args | null, keys: string[]): string | null => {
  for (const key of keys) {
    const v = args?.[key];
    if (typeof v === "string" && v.trim()) return v;
  }
  return null;
};

function display(value: unknown): string {
  if (typeof value === "string") return value;
  try {
    return JSON.stringify(value, null, 2) ?? "";
  } catch {
    return String(value);
  }
}

/** Whether any argument is an object or array: those read better as a tree than as a block of JSON text. */
const hasNested = (args: Args): boolean => Object.values(args).some((v) => v !== null && typeof v === "object");

/** Arguments as key-value rows; long or multi-line values get a block of their own. */
function ArgRows({ args, skip = [] }: { args: Args; skip?: string[] }) {
  const rows = Object.entries(args).filter(([key, v]) => !skip.includes(key) && v !== undefined && v !== null && v !== "");
  if (rows.length === 0) return null;
  return (
    <dl className="io-kv">
      {rows.map(([key, value]) => {
        const text = display(value);
        const block = text.includes("\n") || text.length > 120;
        return (
          <div className={`io-kv-row${block ? " is-block" : ""}`} key={key}>
            <dt className="io-kv-key">{key}</dt>
            <dd className="io-kv-value">{block ? <pre className="io-kv-pre">{text}</pre> : text}</dd>
          </div>
        );
      })}
    </dl>
  );
}

/** Lines past this many start folded behind "Show all". */
const FOLDED_LINES = 400;

/** The changed middle of a removed/added pair, when the rest of the line stayed. */
function changedSpan(a: string, b: string): [number, number, number] | null {
  let head = 0;
  while (head < a.length && head < b.length && a[head] === b[head]) head += 1;
  let tail = 0;
  while (tail < a.length - head && tail < b.length - head && a[a.length - 1 - tail] === b[b.length - 1 - tail]) tail += 1;
  // Only worth marking when most of the line is shared.
  if (head + tail < Math.max(a.length, b.length) * 0.35) return null;
  return [head, a.length - tail, b.length - tail];
}

/** Per line: the [start, end) of the words that changed, for lines paired across a removal and an addition. */
function wordMarks(lines: DiffLine[]): Map<number, [number, number]> {
  const marks = new Map<number, [number, number]>();
  let i = 0;
  while (i < lines.length) {
    if (lines[i]?.kind !== "del") {
      i += 1;
      continue;
    }
    const delStart = i;
    while (lines[i]?.kind === "del") i += 1;
    const addStart = i;
    while (lines[i]?.kind === "add") i += 1;
    const pairs = Math.min(addStart - delStart, i - addStart);
    for (let k = 0; k < pairs; k += 1) {
      const a = lines[delStart + k] as DiffLine;
      const b = lines[addStart + k] as DiffLine;
      const span = changedSpan(a.text, b.text);
      if (!span) continue;
      if (span[1] > span[0]) marks.set(delStart + k, [span[0], span[1]]);
      if (span[2] > span[0]) marks.set(addStart + k, [span[0], span[2]]);
    }
  }
  return marks;
}

/** A plain line with its changed words marked; an empty line is the caller's, since it is only a blank row. */
function lineText(text: string, mark: [number, number] | undefined): ReactNode {
  if (!mark) return text;
  return (
    <>
      {text.slice(0, mark[0])}
      <mark className="diff-word">{text.slice(mark[0], mark[1])}</mark>
      {text.slice(mark[1])}
    </>
  );
}

/**
 * A line's tokens as spans, with the diff's own word marks still marked: each token is clipped to the mark that falls
 * inside it, so a changed word keeps its syntax colour on the mark's ground rather than flattening to plain text.
 * `start` is the line's offset from the run that was tokenised, which is only the mark's own coordinate system.
 */
function colouredLine(tokens: Token[], mark: [number, number] | undefined): ReactNode {
  let at = 0;
  return tokens.map((t, k) => {
    const start = at;
    at += t.text.length;
    const className = t.kind === "plain" ? undefined : `tk-${t.kind}`;
    const from = mark ? Math.max(mark[0], start) : 0;
    const to = mark ? Math.min(mark[1], at) : 0;
    if (!mark || to <= from) return <span key={k} className={className}>{t.text}</span>;
    return (
      <span key={k} className={className}>
        {t.text.slice(0, from - start)}
        <mark className="diff-word">{t.text.slice(from - start, to - start)}</mark>
        {t.text.slice(to - start)}
      </span>
    );
  });
}

const SIGN: Record<DiffLine["kind"], string> = { add: "+", del: "−", ctx: " ", hunk: "", gap: "" };

/** What a gutter mark says, in words: the agent wrote this line, or someone changed it since. */
const ORIGIN_TITLE: Record<LineOrigin, string> = {
  agent: "Written by the agent in this chat, and still the same line",
  changed: "The agent wrote this line, and it has been changed since (outside this chat's edits)",
};

export function DiffView({
  diff,
  expanded = false,
  workspace,
  onLine,
  notes,
  origins,
  file,
  colour = true,
}: {
  diff: ToolDiff;
  /** The project a hunk's own path is under, so a multi-file diff names its files the way the rest of the row does. */
  workspace?: string;
  /** Every line at once, without the "Show all" fold. */
  expanded?: boolean;
  /** Lines are buttons: the review panel's "comment on this line". */
  onLine?: (index: number, line: DiffLine) => void;
  /** Shown under a line, by its index. */
  notes?: ReadonlyMap<number, ReactNode>;
  /** Where each line came from, by its index (the review panel's attribution): adds a gutter mark. */
  origins?: ReadonlyMap<number, LineOrigin>;
  /** The file the diff belongs to, for its language; a multi-file diff falls back on its own path rows. */
  file?: string | null;
  /** Colour the code (the file viewer's tokenizer). False while a call streams: half a hunk coloured reads as a
   *  different file, so a live row stays plain until it settles. */
  colour?: boolean;
}) {
  const [all, setAll] = useState(expanded);
  const marks = useMemo(() => wordMarks(diff.lines), [diff.lines]);
  const numbered = diff.lines.some((l) => l.line !== undefined);
  // Every row is its own grid, so the number column takes one width from the widest number: otherwise line 9's
  // code started a digit left of line 11's.
  const digits = useMemo(() => Math.max(2, ...diff.lines.map((l) => String(l.line ?? "").length)), [diff.lines]);
  // The rows are code, so they take the file viewer's own tokenizer: the file the diff belongs to says its language
  // (a multi-file diff's path row answers when no file was handed in), and a diff of something unknown stays plain.
  const lang = useMemo(() => (colour ? languageOf(file ?? diff.lines.find((l) => l.kind === "hunk")?.text ?? "") : null), [colour, file, diff.lines]);
  // Tokenised in one run over the whole diff, so a block comment or a multi-line string carries from line to line as
  // it does in the file. A path row and a skipped run are blank in the run, which keeps each line's index its own.
  const tokens = useMemo(
    () => (lang ? highlightLines(diff.lines.map((l) => (l.kind === "hunk" || l.kind === "gap" ? "" : l.text)).join("\n"), lang) : null),
    [lang, diff.lines],
  );
  const shown = all ? diff.lines : diff.lines.slice(0, FOLDED_LINES);
  return (
    <>
    <div
      className={`diff${numbered ? " is-numbered" : ""}${onLine ? " is-commentable" : ""}${origins ? " is-attributed" : ""}`}
      role="table"
      aria-label="Changes"
      aria-rowcount={diff.lines.length}
      style={numbered ? ({ "--diff-digits": digits } as CSSProperties) : undefined}
    >
      {shown.map((l, i) =>
        l.kind === "gap" ? (
          <div className="diff-gap" role="row" key={i}>
            <span role="cell">{l.text || "⋯"}</span>
          </div>
        ) : l.kind === "hunk" ? (
          <div className="diff-hunk" role="row" key={i}>
            <span role="cell">{workspace ? relativePath(l.text, workspace) : l.text}</span>
          </div>
        ) : (
          <Fragment key={i}>
            <div
              className={`diff-line is-${l.kind}${notes?.has(i) ? " has-note" : ""}`}
              role="row"
              {...(onLine
                ? {
                    tabIndex: 0,
                    title: "Comment on this line",
                    onClick: () => onLine(i, l),
                    onKeyDown: (e: React.KeyboardEvent) => {
                      if (e.key === "Enter" || e.key === " ") {
                        e.preventDefault();
                        onLine(i, l);
                      }
                    },
                  }
                : {})}
            >
              {origins ? <span className={`diff-origin is-${origins.get(i) ?? "none"}`} role="cell" aria-label={origins.has(i) ? ORIGIN_TITLE[origins.get(i) as LineOrigin] : undefined} title={origins.has(i) ? ORIGIN_TITLE[origins.get(i) as LineOrigin] : undefined} /> : null}
              {numbered ? <span className="diff-no" role="cell">{l.line ?? ""}</span> : null}
              <span className="diff-sign" role="cell" aria-label={l.kind === "add" ? "added" : l.kind === "del" ? "removed" : undefined}>
                {SIGN[l.kind]}
              </span>
              <span className="diff-text" role="cell">{!l.text ? " " : tokens ? colouredLine(tokens[i] ?? [], marks.get(i)) : lineText(l.text, marks.get(i))}</span>
            </div>
            {notes?.get(i) ?? null}
          </Fragment>
        ),
      )}
    </div>
    {!all && diff.lines.length > FOLDED_LINES ? (
      <button type="button" className="diff-more" onClick={() => setAll(true)}>
        Show all {diff.lines.length} lines
      </button>
    ) : null}
    </>
  );
}

/**
 * "+3 −2" in the diff colours. Both counts keep their slot even when one is zero (the CSS lays them in two columns),
 * so a list of changed files reads down one column of additions and one of removals instead of numbers that move.
 */
export function DiffBadge({ added, removed }: { added: number; removed: number }) {
  if (added === 0 && removed === 0) return null;
  return (
    <span className="diff-stat" aria-label={`${added} additions, ${removed} deletions`}>
      <span className="diff-added">{added > 0 ? `+${added}` : ""}</span>
      {added > 0 && removed > 0 ? " " : null}
      <span className="diff-removed">{removed > 0 ? `−${removed}` : ""}</span>
    </span>
  );
}

/** Inside a tool card's row the row already names the call: a head that only repeats it is left out (ToolBody's `bare`). */
const BareContext = createContext(false);

/**
 * `repeats` says what of the head the row already shows: "all" (it says nothing new), "meta" (the diff count;
 * the file link stays), or "icon" (only the icon; the link and the line range stay). Bare, what is left is a
 * one-line caption, so the file still opens (and previews) from the body.
 */
function CardHead({ icon, children, meta, repeats }: { icon: ReactNode; children: ReactNode; meta?: ReactNode; repeats?: "all" | "meta" | "icon" }) {
  const bare = useContext(BareContext);
  if (bare && repeats === "all") return null;
  if (bare && repeats) {
    return (
      <div className="tool-card-caption">
        {children}
        {repeats === "icon" && meta ? <span className="tool-card-meta">{meta}</span> : null}
      </div>
    );
  }
  return (
    <div className="tool-card-head">
      <span className="tool-card-icon">{icon}</span>
      <span className="tool-card-title">{children}</span>
      {meta ? <span className="tool-card-meta">{meta}</span> : null}
    </div>
  );
}

function Output({ item, label = "Output", json = false }: { item: ToolItem; label?: string | null; json?: boolean }) {
  const failed = item.status === "error";
  const text = item.output || (item.status === "running" ? "" : "(no output)");
  const failedTest = toolFacts(item).failed === true && item.category === "command";
  const outputLines = failedTest ? text.split("\n") : [];
  if (!text && item.status === "running") {
    return (
      <div className="io-section">
        {label ? <span className="io-label">{label}</span> : null}
        <span className="io-pending" aria-label="Running">
          <span />
          <span />
          <span />
        </span>
      </div>
    );
  }
  // An output that is JSON (an MCP tool's result most of all) is a tree; Copy gives the raw text.
  const tree = json && !failed && !item.truncated ? parseJsonContainer(text) : null;
  if (tree) {
    return (
      <div className="io-section">
        {label ? <span className="io-label">{label}</span> : null}
        <JsonTree value={tree} raw={text} label="Output as JSON" />
      </div>
    );
  }
  return (
    <div className="io-section">
      {label ? <span className="io-label">{label}{item.truncated ? " (truncated)" : ""}</span> : null}
      <pre className={`io-text${failed ? " is-error" : ""}`}>{failedTest ? outputLines.map((line, i) => <span key={i} className={/^\s*(?:FAIL\b|×\s)/.test(line) ? "is-test-failure" : undefined}>{line}{i < outputLines.length - 1 ? "\n" : ""}</span>) : text}</pre>
    </div>
  );
}

/** Lines `offset`/`limit` (or start/end) name in a read, as "lines 10–60". */
function lineRange(args: Args | null): string | null {
  const n = (k: string) => (typeof args?.[k] === "number" ? (args[k] as number) : null);
  const start = n("offset") ?? n("start_line") ?? n("line") ?? n("start");
  const limit = n("limit");
  const end = n("end_line") ?? n("end") ?? (start !== null && limit !== null ? start + limit - 1 : null);
  if (start !== null && end !== null) return `lines ${start}–${end}`;
  if (start !== null) return `from line ${start}`;
  if (limit !== null) return `first ${limit} lines`;
  return null;
}

const TODO_ICON: Record<TodoEntry["status"], ReactNode> = {
  done: <IconCheck size={13} />,
  active: <IconDot size={13} />,
  pending: <IconCircle size={13} />,
  cancelled: <IconX size={13} />,
};

function ToolTodoRow({ entry, phase }: { entry: TodoEntry; phase: boolean }) {
  const previous = useRef(entry.status);
  const drawn = useRef(false);
  const transition = completionTransition(previous.current, entry.status, drawn.current);
  drawn.current = transition.drawn;
  previous.current = entry.status;
  const glyph = entry.status === "done" ? <IconCheck size={13} draw={transition.phase.check} /> : TODO_ICON[entry.status];
  return <li className={`todo-card-row is-${entry.status}`}>
    {phase && entry.phase ? <span className="todo-card-phase">{entry.phase}</span> : null}
    <span className="todo-card-icon">{glyph}</span>
    <span className={`todo-card-text${transition.phase.strike ? " is-finishing" : ""}`}>{entry.text}{transition.phase.strike ? <span className="task-strike" aria-hidden="true" /> : null}</span>
  </li>;
}

function TodoList({ entries }: { entries: TodoEntry[] }) {
  return (
    <ul className="todo-card">
      {entries.map((t, i) => <ToolTodoRow key={`${i}:${t.text}`} entry={t} phase={t.phase !== entries[i - 1]?.phase} />)}
    </ul>
  );
}

/** A call's body: its diff, terminal, file, or input and output. `bare` (inside a card's row) leaves out heads that repeat the row. */
export function ToolBody({ item, workspace, bare = false }: { item: ToolItem; workspace: string; bare?: boolean }) {
  return (
    <BareContext.Provider value={bare}>
      <CallBody item={item} workspace={workspace} />
    </BareContext.Provider>
  );
}

function CallBody({ item, workspace }: { item: ToolItem; workspace: string }) {
  const args = useMemo(() => parseArgs(item.args), [item.args]);
  const failed = item.status === "error";
  const path = item.paths[0] ? relativePath(item.paths[0], workspace) : null;
  // `names`: the body spells out what the row's sentence names (the whole command, the file, the address), so an
  // opened row leaves it out of its sentence (tool-card.css) and the call reads once, as one tile.
  const card = (head: ReactNode, body: ReactNode, names = false) => (
    <div className={`tool-card is-${item.category}${failed ? " is-failed" : ""}${names ? " names-target" : ""}`}>
      {head}
      {body}
    </div>
  );

  // A script (Pi's codemode) is the calls it made, its source, and what came of it; a diff its edits made is on the row.
  if (isScriptCall(item)) return <ScriptBody item={item} workspace={workspace} changes={item.diff ? <DiffView diff={item.diff} workspace={workspace} file={item.paths.length === 1 && item.paths[0] ? relativePath(item.paths[0], workspace) : null} colour={item.status !== "running"} /> : null} />;

  const orchestration = orchestrationCard(item);
  if (orchestration) {
    return card(
      <CardHead icon={<IconFile size={13} />} repeats="all">{orchestration.heading}</CardHead>,
      <>
        <div className="io-section">
          {orchestration.facts.map((fact, index) => <div key={index}>{fact}</div>)}
        </div>
        {orchestration.log === undefined ? null : <pre className="io-text">{orchestration.log}</pre>}
        {item.truncated ? <span className="io-label">Result truncated; summarized from the retained output</span> : null}
      </>,
    );
  }
  if ((item.category === "edit" || item.category === "write") && item.diff) {
    // A harness that acknowledges an edit with its own tally ("Edited src/app.ts (+1 −1)") repeats what the row's
    // sentence and facts already say, and a note under the diff repeats it a third time: leave the echo out when it
    // agrees with the diff, keep every other word (a warning, an error, a tally that does not match).
    const echoes = !failed && echoesDiff(item.output, item.diff);
    const settledNote = !echoes && item.output && item.status !== "running" && (failed || item.output.length < 400);
    // The row's own sentence already names the file, mono and before its counts, so the opened tile does not repeat
    // it as a loose caption over the diff: the diff is the file the row names. A call whose file the row cannot name
    // (no path in its arguments) keeps the caption, which is then the only place it is said.
    return card(
      <CardHead icon={<IconFile size={13} />} meta={<DiffBadge added={item.diff.added} removed={item.diff.removed} />} repeats={path ? "all" : "meta"}>
        {path ? <FileLink path={path} /> : item.name}
      </CardHead>,
      <>
        <DiffView diff={item.diff} workspace={workspace} file={path} colour={item.status !== "running"} />
        {settledNote ? <div className={`tool-card-note${failed ? " is-error" : ""}`}>{item.output}</div> : null}
        {item.output && !settledNote && !echoes && item.status !== "running" ? (
          <details className="tool-card-raw">
            <summary>Output</summary>
            <pre className="io-text">{item.output}</pre>
          </details>
        ) : null}
      </>,
      false,
    );
  }

  const command = item.category === "command" ? str(args, ["command", "cmd", "script", "code"]) : null;
  if (command !== null) {
    const extra = args ? Object.fromEntries(Object.entries(args).filter(([k]) => !["command", "cmd", "script", "code", "description"].includes(k))) : {};
    const description = str(args, ["description"]);
    const chips = Object.keys(extra).length > 0 ? <ArgChips args={extra} /> : null;
    return card(
      description ? (
        <CardHead icon={<IconTerminal size={13} />} meta={chips}>
          <span className="tool-card-prose">{description}</span>
        </CardHead>
      ) : null,
      <div className={`term${item.status === "running" ? " is-running" : ""}`}>
        {!description && chips ? <div className="term-meta">{chips}</div> : null}
        <pre className="term-command">
          <span className="term-prompt" aria-hidden="true">
            $
          </span>
          {command}
        </pre>
        {item.output ? <pre className={`term-output${failed ? " is-error" : ""}`}>{item.output}</pre> : null}
        {item.status === "running" ? <span className="term-cursor" aria-hidden="true" /> : null}
        {item.truncated ? <div className="term-note">Output truncated</div> : null}
      </div>,
      true,
    );
  }

  if (item.category === "read" && path) {
    return card(
      <CardHead icon={<IconFile size={13} />} meta={lineRange(args)} repeats="icon">
        <FileLink path={path} />
      </CardHead>,
      <Output item={item} label={null} />,
      true,
    );
  }

  const pattern = item.category === "search" ? str(args, ["pattern", "query", "glob", "regex", "q"]) : null;
  if (pattern !== null) {
    const where = path && path !== "." ? path : null;
    return card(
      <CardHead icon={<IconSearch size={13} />} repeats="all">
        <code className="tool-chip">{pattern}</code>
        {where ? (
          <>
            <span className="tool-card-sep">in</span>
            <span>{where}</span>
          </>
        ) : null}
      </CardHead>,
      <Output item={item} label={null} json />,
    );
  }

  const url = item.category === "web" ? str(args, ["url", "uri", "href"]) : null;
  const query = item.category === "web" && url === null ? str(args, ["query", "q", "search"]) : null;
  if (url !== null || query !== null) {
    return card(
      <CardHead icon={url !== null ? <IconGlobe size={13} /> : <IconSearch size={13} />}>
        {url !== null && /^https?:\/\//.test(url) ? (
          <a className="tool-card-link" href={url} target="_blank" rel="noreferrer noopener">
            {url}
          </a>
        ) : (
          <span className="tool-card-prose">{url ?? query}</span>
        )}
      </CardHead>,
      <Output item={item} label={null} json />,
      true,
    );
  }

  // A skill call's name and a linked file already occupy the sentence. Its body is the instructions
  // and declared resources returned by the tool, not a second JSON form of the load arguments.
  if (item.name === "skill" || item.name === "load_skill") {
    return card(<CardHead icon={<IconFile size={13} />} repeats="all">{args && typeof args.name === "string" ? args.name : item.summary}</CardHead>, <Output item={item} label="Skill content" />, true);
  }

  // omp's ask tool hands over a whole HTML form; the request card drew it, and
  // its raw markup is not a reading of the call. The result is the answer.
  if (item.name === "ask" && item.category === "other") {
    return card(
      null,
      <>
        <div className="tool-card-note">The question was shown as a form; its answer came back below.</div>
        <Output item={item} />
      </>,
    );
  }

  // The server decided the family (agent-events.ts `toolKindOf`); a stored snapshot from before it, and a replayed call, fall back to the name.
  const todos = item.toolKind ? (item.toolKind === "todo" ? todoEntries(args) : null) : /todo/i.test(item.name) ? todoEntries(args) : null;
  if (todos) {
    return card(
      null,
      <>
        <TodoList entries={todos} />
        {failed ? <div className="tool-card-note is-error">{item.output}</div> : null}
      </>,
    );
  }

  return card(
    null,
    <>
      {item.args ? (
        <div className="io-section">
          <span className="io-label">Input</span>
          {args && hasNested(args) ? <JsonTree value={args} raw={item.args} label="Input as JSON" /> : args ? <ArgRows args={args} /> : <pre className="io-text">{item.args}</pre>}
        </div>
      ) : null}
      {item.args ? <div className="io-divider" /> : null}
      <Output item={item} json />
    </>,
  );
}

/** Small arguments (a timeout, a flag) as chips beside the header. */
function ArgChips({ args }: { args: Args }) {
  return (
    <>
      {Object.entries(args)
        .filter(([, v]) => v !== undefined && v !== null && v !== "" && v !== false)
        .slice(0, 4)
        .map(([key, value]) => (
          <span className="tool-chip is-quiet" key={key} title={`${key}: ${display(value)}`}>
            {value === true ? key : `${key} ${display(value).slice(0, 24)}`}
          </span>
        ))}
    </>
  );
}
