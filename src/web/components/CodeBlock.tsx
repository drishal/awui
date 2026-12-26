// A code block in an answer: a slim header with its language, Wrap (long lines
// wrap or scroll, remembered for the device), Copy on every one, as text or as a
// picture, and Run on a one-line shell block (T3 Code's), which runs it in the
// chat's project folder and shows the output under it, ready to add to the message. Once the answer
// has settled a block of a known language is coloured (highlight.ts) and a long
// one gets line numbers, drawn by CSS counters so they are never selected or
// copied; while it streams the text stays plain and the header is already
// there, so nothing moves but the one-time widening of a gutter at the end.
import { useContext, useMemo, useRef, useState, useSyncExternalStore } from "react";
import type { RunResult } from "../../shared/protocol.js";
import { gutterDigits, highlightLanguage, languageLabel, NUMBERED_FROM, richBlock, runnable } from "../code-blocks.js";
import { highlightLines } from "../highlight.js";
import { load, save } from "../storage.js";
import { api, errorText } from "../api.js";
import { copyCodePicture } from "../code-picture.js";
import { addToDraft } from "../draft-bus.js";
import { IconCopy, IconImage, IconMessagePlus, IconPlay, IconWrap, IconX, Spinner } from "../icons.js";
// The header's actions are icon-only ghosts (28 px, `.code-action.is-icon`): each keeps its name
// and tooltip, Copy swaps to a check through CopyButton, and Wrap wears its pressed face.
import { formatDuration } from "../turns.js";
import { ChatIdContext } from "./Subagents.js";
import { dotted } from "./Dot.js";
import { CopyButton } from "./CopyButton.js";

// The wrap choice is one per device, so every block on the page follows it. The file viewer's
// toolbar shares the same store (its Wrap toggle is the same control).
const wrapListeners = new Set<() => void>();
export const wrapNow = () => load<boolean>("codeWrap", false);
export const setWrap = (on: boolean) => {
  save("codeWrap", on);
  for (const listener of wrapListeners) listener();
};
export const onWrap = (listener: () => void) => {
  wrapListeners.add(listener);
  return () => void wrapListeners.delete(listener);
};

export function CodeBlock({ lang, code, children, allowRun, streaming = false }: { lang: string | null; code: string; children: React.ReactNode; allowRun: boolean; streaming?: boolean }) {
  const chatId = useContext(ChatIdContext);
  const block = useRef<HTMLDivElement>(null);
  const wrap = useSyncExternalStore(onWrap, wrapNow, () => false);
  const label = languageLabel(lang);
  // Colours and numbers wait for the answer to settle (a block that grows would shift) and skip a huge block.
  const rows = useMemo(() => {
    if (streaming || !richBlock(code)) return null;
    return highlightLines(code.replace(/\n$/, ""), highlightLanguage(lang));
  }, [streaming, code, lang]);
  const run = allowRun && chatId ? runnable(lang, code) : null;
  const [state, setState] = useState<{ running: boolean; result?: RunResult; error?: string } | null>(null);

  const start = async () => {
    if (!run || !chatId) return;
    setState({ running: true });
    try {
      setState({ running: false, result: await api<RunResult>(`/api/chats/${chatId}/run`, { body: run }) });
    } catch (e) {
      setState({ running: false, error: errorText(e) });
    }
  };

  const result = state?.result;
  const status = result ? (result.timedOut ? "timed out" : result.exitCode === 0 ? "exit 0" : result.exitCode === null ? "stopped" : `exit ${result.exitCode}`) : "";

  // Nothing to name and nothing to run: no header band, only the actions over its corner (conversation.css).
  const bare = !label && !run;
  return (
    <div ref={block} className={`code-block${wrap ? " is-wrapped" : ""}${bare ? " is-bare" : ""}`}>
      <div className="code-head">
        {label ? <span className="code-lang">{label}</span> : null}
        <div className="code-actions">
          {run ? (
            <button type="button" className="code-action is-icon is-run" aria-label="Run" title={`Run in the project folder (${run.shell})`} disabled={state?.running} onClick={() => void start()}>
              {state?.running ? <Spinner size={12} /> : <IconPlay size={13} />}
            </button>
          ) : null}
          <button type="button" className="code-action is-icon" aria-label="Wrap" aria-pressed={wrap} title={wrap ? "Scroll long lines sideways" : "Wrap long lines"} onClick={() => setWrap(!wrap)}>
            <IconWrap size={13} />
          </button>
          <CopyButton className="code-action is-icon is-picture" iconSize={13} label="Copy as image" title="Copy as image" icon={<IconImage size={13} />} onCopy={() => copyCodePicture(block.current)} />
          <CopyButton className="code-action is-icon" iconSize={13} label="Copy code" title="Copy code" icon={<IconCopy size={13} />} onCopy={() => navigator.clipboard?.writeText(code.replace(/\n$/, ""))} />
        </div>
      </div>
      {rows ? (
        <pre className={rows.length >= NUMBERED_FROM ? "has-numbers" : undefined} style={{ ["--digits" as string]: gutterDigits(rows.length) }}>
          <code className={lang ? `language-${lang}` : undefined}>
            {rows.map((tokens, i) => (
              <span key={i} className="cl">
                {tokens.map((t, k) =>
                  t.kind === "plain" ? (
                    t.text
                  ) : (
                    <span key={k} className={`tk-${t.kind}`}>
                      {t.text}
                    </span>
                  ),
                )}
              </span>
            ))}
          </code>
        </pre>
      ) : (
        <pre>{children}</pre>
      )}
      {state && !state.running ? (
        <div className={`run-output${result && result.exitCode !== 0 ? " is-failed" : ""}`} data-testid="run-output">
          <div className="run-head">
            <code className="run-cmd">$ {run?.command}</code>
            {result ? (
              <span className="run-meta">
                {dotted([status, formatDuration(result.durationMs), result.truncated ? "cut short" : null])}
              </span>
            ) : null}
            {result ? (
              <>
                <CopyButton className="code-action is-icon" iconSize={13} label="Copy output" title="Copy output" icon={<IconCopy size={13} />} onCopy={() => navigator.clipboard?.writeText(result.output)} />
                <button
                  type="button"
                  className="code-action is-icon"
                  aria-label="Add to message"
                  title="Add the command and its output to your message"
                  onClick={() => addToDraft(`\`\`\`\n$ ${run?.command}\n${result.output.replace(/\n$/, "")}\n\`\`\`\n(${status})\n\n`)}
                >
                  <IconMessagePlus size={13} />
                </button>
              </>
            ) : null}
            <button type="button" className="code-action is-icon" aria-label="Close output" title="Close output" onClick={() => setState(null)}>
              <IconX size={12} />
            </button>
          </div>
          {state.error ? <pre className="run-text">{state.error}</pre> : <pre className="run-text">{result?.output || "(no output)"}</pre>}
        </div>
      ) : null}
    </div>
  );
}
