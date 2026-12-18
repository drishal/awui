// Read-only project documents beside a chat: Markdown is rendered with awui's
// existing inert-HTML/no-remote-images rules and has a real source-derived outline.
// A source fallback shows plain text/CSV/JSON exactly; binary files are never decoded.
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { FileView, WorkspaceInfo } from "../../shared/protocol.js";
import { api, errorText } from "../api.js";
import { addToDraft } from "../draft-bus.js";
import { activeHeading, documentHeadings, documentKind, documentMatches, formatByteCount, scrollToHeading, type DocumentHeading } from "../document-reader.js";
import { IconFile, IconSearch, IconSidebar, IconX, Spinner } from "../icons.js";
import { CopyButton } from "./CopyButton.js";
import { Markdown } from "./Markdown.js";

function SourceTable({ text, separator }: { text: string; separator: string }) {
  // A deliberate bounded preview, not an all-rows spreadsheet claiming every record is in memory.
  const rows = text.replace(/\n$/, "").split("\n").slice(0, 100).map(row => row.split(separator));
  const columns = Math.min(24, Math.max(0, ...rows.map(r => r.length)));
  return <div className="document-table">
    <table>
      <tbody>{rows.map((row, i) => <tr key={i}>{Array.from({ length: columns }, (_, k) => i === 0 ? <th key={k}>{row[k] ?? ""}</th> : <td key={k}>{row[k] ?? ""}</td>)}</tr>)}</tbody>
    </table>
    {rows.length === 100 || columns === 24 ? <p className="document-bounded">Showing the first 100 rows and 24 columns as a plain delimited table. Quoted delimiters are left as-is.</p> : null}
  </div>;
}

export function DocumentReader({ workspace, request, motion = "", resizer = null, onClose }: { workspace: WorkspaceInfo; request: string | null; /** Kept on the inner face only for compatibility; App animates the outer slot. */ motion?: string; /** The handle on the pane's inner edge (App's PaneResizer). */ resizer?: React.ReactNode; onClose: () => void }) {
  const [query, setQuery] = useState("");
  const [matches, setMatches] = useState<string[]>([]);
  const [searching, setSearching] = useState(false);
  const [selection, setSelection] = useState(0);
  const [path, setPath] = useState<string | null>(request);
  const [file, setFile] = useState<{ path: string; view: FileView } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [source, setSource] = useState(false);
  const [currentHeading, setCurrentHeading] = useState(0);
  const prose = useRef<HTMLDivElement>(null);
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => input.current?.focus(), []);

  useEffect(() => {
    let live = true;
    setSearching(false);
    const timer = window.setTimeout(() => {
      setSearching(true);
      api<{ files: string[] }>(`/api/workspaces/${encodeURIComponent(workspace.id)}/files${query.trim() ? `?q=${encodeURIComponent(query.trim())}` : ""}`).then(
        result => {
          if (!live) return;
          setMatches(documentMatches(result.files, query));
          setSelection(0);
          setSearching(false);
        },
        () => { if (live) { setMatches([]); setSearching(false); } },
      );
    }, 90);
    return () => { live = false; window.clearTimeout(timer); };
  }, [query, workspace.id]);

  useEffect(() => {
    if (!path) return;
    let live = true;
    setError(null);
    api<FileView>(`/api/workspaces/${encodeURIComponent(workspace.id)}/file?path=${encodeURIComponent(path)}`).then(
      view => { if (live) setFile({ path, view }); },
      e => { if (live) { setFile(null); setError(errorText(e)); } },
    );
    return () => { live = false; };
  }, [path, workspace.id]);

  const view = file?.path === path ? file.view : null;
  const text = view?.text ?? "";
  const kind = path ? documentKind(path) : null;
  const outlines = useMemoHeadings(kind?.format === "markdown" ? text : "");
  useLayoutEffect(() => {
    const reader = prose.current;
    if (!reader) return;
    const positions = [...reader.querySelectorAll<HTMLElement>("h1, h2, h3, h4, h5, h6")].map(heading => heading.getBoundingClientRect().top - reader.getBoundingClientRect().top + reader.scrollTop);
    setCurrentHeading(activeHeading(outlines, positions, reader.scrollTop + 4));
  }, [file, outlines]);
  const showingSource = source || (kind?.format !== "markdown" && kind?.format !== "table");
  const visibleMatches = matches.slice(0, 12);
  useEffect(() => {
    const reader = prose.current;
    if (!reader) return;
    const mark = () => {
      // The reader starts where the next heading begins, so its neighbour remains visible beside it.
      const positions = [...reader.querySelectorAll<HTMLElement>("h1, h2, h3, h4, h5, h6")].map(heading => heading.getBoundingClientRect().top - reader.getBoundingClientRect().top + reader.scrollTop);
      setCurrentHeading(activeHeading(outlines, positions, reader.scrollTop + 4));
    };
    reader.addEventListener("scroll", mark, { passive: true });
    return () => { reader.removeEventListener("scroll", mark); };
  }, [outlines]);

  const select = (next: string) => { setPath(next); setQuery(""); setMatches([]); setSource(false); setError(null); };
  const onSearchKeys = (event: React.KeyboardEvent<HTMLInputElement>) => {
    if (event.key === "Escape") {
      if (visibleMatches.length > 0 || query) event.preventDefault();
      return;
    }
    if (visibleMatches.length === 0) return;
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      setSelection(i => Math.max(0, Math.min(visibleMatches.length - 1, i + (event.key === "ArrowDown" ? 1 : -1))));
    } else if (event.key === "Enter") {
      event.preventDefault();
      const selected = visibleMatches[selection];
      if (selected) select(selected);
    }
  };
  return <section className={`document-reader${motion}`}  aria-label="Project document" onKeyDown={e => { if (e.key === "Escape" && !query) { e.stopPropagation(); onClose(); } }}>
    {resizer}
    <header className="document-head">
      <IconFile size={16} />
      <h2>{path || "Read a document"}</h2>
      <button type="button" className="icon-btn document-close" aria-label="Close document" onClick={onClose}><IconX size={16} /></button>
    </header>
    <label className="document-search"><IconSearch size={14} /><input ref={input} type="search" aria-label="Search project documents" aria-expanded={visibleMatches.length > 0} aria-controls="document-matches" aria-activedescendant={visibleMatches.length > 0 ? `document-match-${selection}` : undefined} placeholder="README.md, docs/api…" value={query} onKeyDown={onSearchKeys} onChange={e => { setQuery(e.target.value); if (!e.target.value) setPath(null); }} /></label>
    <div className="document-filters" aria-label="Document formats">Markdown · Text · JSON · CSV · TSV</div>
    {visibleMatches.length > 0 ? <ul id="document-matches" className="document-search-results" role="listbox" aria-label="Matching project documents">{visibleMatches.map((m, i) => <li key={m} role="option" id={`document-match-${i}`} aria-selected={i === selection}><button type="button" className={i === selection ? "is-active" : undefined} aria-label={`Open ${m}`} tabIndex={-1} onClick={() => select(m)}><IconFile size={13} /><span>{m}</span></button></li>)}</ul> : null}
    {!path ? <div className="document-empty">
      <p>Choose an indexed Markdown, text, JSON, CSV, or TSV file to read beside this conversation.</p>
      <p className="muted">Only the project’s own listed files are available. Source stays read-only; Mention adds the file path to your draft.</p>
      {searching ? <span className="muted"><Spinner size={12} /> Finding files…</span> : query && matches.length === 0 ? <span className="document-hint" role="status">No supported listed documents match “{query}”. Try a Markdown or text path.</span> : <span className="document-hint">Try “README”, “docs/”, “package.json”, or “data.csv”.</span>}
    </div> : null}
    {path && !error && view ? <div className="document-meta">
      <span>{kind?.kind ?? "Unsupported"} {formatByteCount(view.size)}</span>
      {view.truncated ? <span title="The server returns a bounded first portion of a file">First {formatByteCount(text.length)}</span> : null}
      {documentKind(path)?.format === "markdown" ? <span className="viewer-toggle" role="group" aria-label="Document view">
        <button type="button" aria-pressed={!showingSource} onClick={() => setSource(false)}>Preview</button>
        <button type="button" aria-pressed={showingSource} onClick={() => setSource(true)}>Source</button>
      </span> : null}
      <CopyButton className="btn btn-small btn-ghost" label="Copy path" icon={<IconFile size={13} />} onCopy={() => navigator.clipboard.writeText(path)} />
      <button type="button" className="btn btn-small btn-ghost" onClick={() => addToDraft(`@${path}`)}>Mention</button>
    </div> : null}
    {error ? <div className="document-empty is-error" role="alert"><p>{error}</p><button type="button" className="btn btn-small" onClick={() => { setPath(null); setError(null); }}>Choose another document</button></div> : null}
    {path && !error && !view ? <div className="document-empty"><Spinner size={16} /> Opening {path}…</div> : null}
    {path && view ? <div className={`document-body${!showingSource && outlines.length > 0 ? " has-outline" : ""}`}>
      {!showingSource && outlines.length > 0 ? <nav className="document-outline" aria-label="Document outline"><span className="document-outline-title"><IconSidebar size={13} /> In this document</span>{outlines.map((h, i) => <button key={`${h.line}-${i}`} type="button" className={i === currentHeading ? "is-active" : undefined} aria-current={i === currentHeading ? true : undefined} style={{ "--heading-indent": h.level - 1 } as React.CSSProperties} title={h.text} onClick={() => { if (prose.current) scrollToHeading(prose.current, h.line); }}>{h.text}</button>)}</nav> : null}
      <div ref={prose} className="document-content" data-source={text} role="region" aria-label={showingSource ? `Source of ${path}` : `Document ${path}`} aria-busy={false}>
        {view.binary ? <p className="document-empty">Binary files are not shown as text. Open the file in your project editor instead.</p> : !kind ? <div className="document-empty"><p>Preview is not supported for this format. Nothing has been modified.</p><button type="button" className="btn btn-small" onClick={() => setPath(null)}>Choose another document</button></div> : kind.format === "markdown" && !showingSource ? <Markdown text={text} allowRun={false} /> : kind.format === "table" && !showingSource ? <SourceTable text={text} separator={path.endsWith(".tsv") ? "\t" : ","} /> : <pre className="document-source">{text}</pre>}
        {view.truncated ? <p className="document-bounded">This file is bounded by the server. The end is not included here; open it in your project editor for the full file.</p> : null}
      </div>
    </div> : null}

  </section>;
}

function useMemoHeadings(text: string) {
  // A document has a small, read-only payload; this memo preserves the outline during editor keystrokes elsewhere.
  const ref = useRef<{ text: string; headings: DocumentHeading[] } | null>(null);
  if (ref.current?.text !== text) ref.current = { text, headings: documentHeadings(text) };
  return ref.current.headings;
}
