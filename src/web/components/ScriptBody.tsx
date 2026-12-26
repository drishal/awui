// A script's body (Pi's codemode, omp's eval): one call on the transcript that stood for many. It reads top to bottom as what
// the script did, what it was, and what came of it:
//   - Calls: each inner call as a small row in the same words its own row would use (shared/tool-row.ts), with its
//     status and time; Pi never hands awui an inner call's result, so a row has nothing to open.
//   - Script: the source, coloured, folded past a dozen lines (it is the model's code, not something to run here).
//   - the diff the script's edits made, when it made any (the row counts it too);
//   - Console, Error, Returned: the output split into what was logged, the failure, and the value(s) returned
//     (script-output.ts), a JSON value as a tree. omp prints rather than returns, in shapes of its own, so an eval
//     cell has Output instead: the pieces shared/eval-output.ts finds, drawn by EvalOutput.tsx, then its Error.
// Drawing only; the record (ScriptInfo) is built and bounded on the server (server/harness/codemode.ts).
import { Fragment, useMemo, useState, type ReactNode } from "react";
import type { ScriptCall, ToolItem } from "../../shared/protocol.js";
import { formatSpan } from "../../shared/time-words.js";
import { evalOutput } from "../../shared/eval-output.js";
import { scriptCallSentence, scriptSource } from "../../shared/tool-row.js";
import { highlightLines } from "../highlight.js";
import { IconAlertCircle, Spinner, ToolIcon } from "../icons.js";
import { parseJsonContainer } from "../json-tree.js";
import { scriptOutputParts } from "../script-output.js";
import { EvalPieces } from "./EvalOutput.js";
import { JsonTree } from "./JsonTree.js";

/** Calls shown before "Show all": the newest, which is where a running script is. */
const CALLS_SHOWN = 8;
/** Source lines shown before "Show all"; a script a line or two longer than this is shown whole. */
const SOURCE_SHOWN = 10;

/** A call's time: milliseconds where a script's quick reads live, else the fold's "1.2s". */
function callTime(ms: number): string {
  return ms < 1000 ? `${Math.max(0, Math.round(ms))}ms` : formatSpan(ms);
}

function CallRow({ call, workspace }: { call: ScriptCall; workspace: string }) {
  const sentence = scriptCallSentence(call, workspace);
  const mark = call.status === "running" ? <Spinner size={12} /> : call.status === "error" ? <IconAlertCircle size={13} /> : <ToolIcon category={call.category} size={13} />;
  const state = call.status === "running" ? "running" : call.status === "error" ? "failed" : call.status === "stopped" ? "stopped" : "done";
  return (
    <li className={`script-call is-${call.status}`} aria-label={`${sentence.text}, ${state}`}>
      <span className="script-call-mark" aria-hidden="true">{mark}</span>
      <span className="script-call-text">
        <span className="script-call-verb">{sentence.verb}</span>
        {sentence.target ? <>{" "}{sentence.code ? <code>{sentence.target}</code> : <span>{sentence.target}</span>}</> : null}
        {sentence.rest ? <span className="script-call-rest"> {sentence.rest}</span> : null}
      </span>
      <span className="script-call-time">{call.status === "stopped" ? "stopped" : call.durationMs !== undefined ? callTime(call.durationMs) : null}</span>
      {call.error ? <span className="script-call-error">{call.error}</span> : null}
    </li>
  );
}

function Calls({ item, workspace }: { item: ToolItem; workspace: string }) {
  const [all, setAll] = useState(false);
  const calls = item.script?.calls ?? [];
  const dropped = item.script?.dropped ?? 0;
  const hidden = all || calls.length <= CALLS_SHOWN + 2 ? 0 : calls.length - CALLS_SHOWN;
  return (
    <div className="io-section script-section">
      <span className="io-label">Calls</span>
      <div className="script-calls">
        {hidden > 0 ? (
          <button type="button" className="script-more" onClick={() => setAll(true)}>
            Show {hidden} earlier {hidden === 1 ? "call" : "calls"}
          </button>
        ) : null}
        {dropped > 0 && (all || hidden === 0) ? <span className="script-note">{dropped} earlier {dropped === 1 ? "call" : "calls"} not kept</span> : null}
        <ol className="script-call-list">
          {calls.slice(hidden).map((call) => <CallRow key={call.id} call={call} workspace={workspace} />)}
        </ol>
        {item.script?.incomplete ? <span className="script-note">Pi recorded only some of this script's calls</span> : null}
      </div>
    </div>
  );
}

function Source({ code, language }: { code: string; language: string }) {
  const [all, setAll] = useState(false);
  const lines = useMemo(() => highlightLines(code.replace(/\n+$/, ""), language), [code, language]);
  const folded = !all && lines.length > SOURCE_SHOWN + 2;
  const shown = folded ? lines.slice(0, SOURCE_SHOWN) : lines;
  return (
    <div className="io-section script-section">
      <span className="io-label">Script</span>
      <div className="script-source-wrap">
        <pre className={`io-text script-source${folded ? " is-folded" : ""}`}>
          {shown.map((tokens, i) => (
            <Fragment key={i}>
              {tokens.map((t, k) => <span key={k} className={t.kind === "plain" ? undefined : `tk-${t.kind}`}>{t.text}</span>)}
              {i < shown.length - 1 ? "\n" : null}
            </Fragment>
          ))}
        </pre>
        {folded ? (
          <button type="button" className="script-more" onClick={() => setAll(true)}>
            Show all {lines.length} lines
          </button>
        ) : null}
      </div>
    </div>
  );
}

/** One returned value: a tree when it is JSON, else its text. */
function Value({ text, truncated }: { text: string; truncated: boolean }) {
  const tree = truncated ? null : parseJsonContainer(text);
  return tree ? <JsonTree value={tree} raw={text} label="Returned value as JSON" /> : <pre className="io-text">{text}</pre>;
}

/** `changes`: the diff the script's edits made, drawn by ToolBody (which owns the diff view). */
export function ScriptBody({ item, workspace, changes }: { item: ToolItem; workspace: string; changes?: ReactNode }) {
  const code = scriptSource(item);
  const failed = item.status === "error";
  const cell = useMemo(() => (item.name === "eval" ? evalOutput(item.output, item.script?.views ?? [], failed) : null), [item.name, item.output, item.script?.views, failed]);
  // An eval's output is read above, whole: what is left for Pi's shape is only its failure.
  const parts = useMemo(() => (cell ? { console: "", error: cell.error, results: [] } : scriptOutputParts(item.output)), [cell, item.output]);
  const running = item.status === "running";
  const sections: ReactNode[] = [];
  if ((item.script?.calls.length ?? 0) > 0 || (item.script?.dropped ?? 0) > 0) sections.push(<Calls key="calls" item={item} workspace={workspace} />);
  if (code.trim()) sections.push(<Source key="source" code={code} language={item.script?.language ?? "js"} />);
  if (changes) {
    sections.push(
      <div key="changes" className="script-changes">
        {changes}
      </div>,
    );
  }
  const before = sections.length;
  if (cell && cell.printed.length > 0) {
    sections.push(
      <div key="output" className="io-section script-section script-output">
        <span className="io-label">Output{item.truncated ? " (truncated)" : ""}</span>
        <EvalPieces pieces={cell.printed} />
      </div>,
    );
  }
  if (parts.console) {
    sections.push(
      <div key="console" className="io-section script-section">
        <span className="io-label">Console</span>
        <pre className="io-text script-console">{parts.console}</pre>
      </div>,
    );
  }
  if (parts.error) {
    sections.push(
      <div key="error" className="io-section script-section">
        <span className="io-label">Error</span>
        <pre className="io-text is-error">{parts.error}</pre>
      </div>,
    );
  }
  if (parts.results.length > 0) {
    const many = parts.results.length > 1;
    sections.push(
      <div key="returned" className="io-section script-section">
        <span className="io-label">Returned{item.truncated ? " (truncated)" : ""}</span>
        <div className="script-results">
          {parts.results.map((text, i) => (
            <div key={i} className="script-result">
              {many ? <span className="script-part">{i + 1} of {parts.results.length}</span> : null}
              <Value text={text} truncated={item.truncated} />
            </div>
          ))}
        </div>
      </div>,
    );
  }
  if (sections.length === before && failed) {
    // A failure Pi worded some other way: its words as they came.
    sections.push(
      <div key="error" className="io-section script-section">
        <span className="io-label">Error</span>
        <pre className="io-text is-error">{item.output.trim() || "(no output)"}</pre>
      </div>,
    );
  }
  if (sections.length === before && running) {
    sections.push(
      <div key="pending" className="io-section">
        <span className="io-label">Output</span>
        <span className="io-pending" aria-label="Running">
          <span />
          <span />
          <span />
        </span>
      </div>,
    );
  }
  if (sections.length === before && !running && !failed) {
    sections.push(
      <div key="none" className="io-section">
        <span className="io-label">{cell ? "Output" : "Returned"}</span>
        <pre className="io-text script-empty">(nothing)</pre>
      </div>,
    );
  }
  return (
    <div className={`tool-card is-script${failed ? " is-failed" : ""}`}>
      {sections.flatMap((section, i) => (i === 0 ? [section] : [<div key={`d${i}`} className="io-divider" />, section]))}
    </div>
  );
}
