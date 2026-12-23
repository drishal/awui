// The file viewer: one of the project's files, read-only, in a sheet on the
// right (Review's). Coloured for its language (highlight.ts), with line
// numbers, the lines this chat's edits added marked in the gutter, and a line
// to point at: a click on its number marks it, and Mention puts `@path:line`
// into your message. "Go to file" at the top finds another by name. The server
// shows only the project's own files (what git tracks or does not ignore),
// bounded (file-view.ts).
import { useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import type { FileView, WorkspaceInfo } from "../../shared/protocol.js";
import { api, errorText } from "../api.js";
import { addToDraft } from "../draft-bus.js";
import type { FileRequest } from "../file-bus.js";
import { highlightLines, languageOf } from "../highlight.js";
import { IconCopy, IconFile, IconSearch, IconWrap, IconX, Spinner } from "../icons.js";
import { isModKey } from "../shortcuts.js";
import { useSheetClose } from "../hooks.js";
import { POUR_BACK_MS, usePourStart, useSheetPour } from "../sheet-pour.js";
import { extensionOf, languageMarkOf } from "../language-mark.js";
import { onWrap, setWrap, wrapNow } from "./CodeBlock.js";
import { Segmented } from "./Segmented.js";
import type { FileChanges } from "../review.js";
import { DiffBadge } from "./ToolBody.js";
import { Markdown } from "./Markdown.js";
import { CopyButton } from "./CopyButton.js";
import { openDocument } from "../document-bus.js";
import { documentKind } from "../document-reader.js";
import { previewKind } from "../preview.js";
import { uploadToProject } from "../upload.js";
import { fileFacts } from "../file-facts.js";

/** Rows drawn per block; a block off screen is skipped by the browser (content-visibility). */
const CHUNK = 200;
/** Past this many lines, the file shows uncoloured: colouring it would stall the page. */
const MAX_COLOURED = 20_000;

function bytes(n: number): string {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(n < 10 * 1024 ? 1 : 0)} KB`;
  return `${(n / 1024 / 1024).toFixed(1)} MB`;
}

/** The header's leading mark (the web twin of code_ui.rs's `leading_mark`): a 20 px monogram
 *  tile for a recognised language, or the generic file glyph with the raw extension beside it —
 *  never a guessed icon. The tooltip and accessible name carry the full language. */
function FileMark({ path }: { path: string }) {
  const mark = languageMarkOf(path);
  if (mark) {
    return (
      <span className="viewer-mark" role="img" aria-label={mark.name} title={mark.name}>
        <span className={mark.small ? "viewer-mark-text is-small" : "viewer-mark-text"}>{mark.mark}</span>
      </span>
    );
  }
  const extension = extensionOf(path);
  const name = extension ? `Plain text file, ${extension}` : "Plain text file";
  return (
    <span className="viewer-file" role="img" aria-label={name} title={name}>
      <span className="viewer-mark">
        <IconFile size={12} />
      </span>
      {extension ? <span className="viewer-extension">{extension}</span> : null}
    </span>
  );
}

/** The lines this chat's edits added to `path`, by their number in the edit's result. */
function addedLines(changes: FileChanges | undefined): Set<number> {
  const out = new Set<number>();
  for (const edit of changes?.edits ?? []) for (const l of edit.tool.diff?.lines ?? []) if (l.kind === "add" && l.line !== undefined) out.add(l.line);
  return out;
}

/** "Go to file": the project's files matching what is typed, from the @mention list. */
function GoToFile({ workspace, onPick, onClose: close, autoFocus }: { workspace: WorkspaceInfo; onPick: (path: string) => void; onClose: () => void; autoFocus: boolean }) {
  const [query, setQuery] = useState("");
  const [found, setFound] = useState<string[]>([]);
  const [active, setActive] = useState(0);
  const [open, setOpen] = useState(false);
  useEffect(() => {
    const q = query.trim();
    if (!q) {
      setFound([]);
      return;
    }
    let live = true;
    const t = window.setTimeout(() => {
      api<{ files: string[] }>(`/api/workspaces/${encodeURIComponent(workspace.id)}/files?q=${encodeURIComponent(q)}`).then(
        (r) => {
          if (!live) return;
          setFound(r.files.slice(0, 12));
          setActive(0);
        },
        () => live && setFound([]),
      );
    }, 90);
    return () => {
      live = false;
      window.clearTimeout(t);
    };
  }, [query, workspace.id]);
  const pick = (path: string) => {
    onPick(path);
    setQuery("");
    setOpen(false);
  };
  return (
    <div className="viewer-goto">
      <label className="viewer-goto-box">
        <IconSearch size={13} />
        <input
          type="search"
          autoFocus={autoFocus}
          aria-label="Go to file"
          placeholder="Go to file…"
          value={query}
          onFocus={() => setOpen(true)}
          onBlur={() => window.setTimeout(() => setOpen(false), 120)}
          onChange={(e) => {
            setQuery(e.target.value);
            setOpen(true);
          }}
          onKeyDown={(e) => {
            if (e.key === "ArrowDown" || e.key === "ArrowUp") {
              e.preventDefault();
              setActive((i) => Math.max(0, Math.min(found.length - 1, i + (e.key === "ArrowDown" ? 1 : -1))));
            } else if (e.key === "Enter" && found[active]) {
              e.preventDefault();
              pick(found[active] as string);
            } else if (e.key === "Escape") {
              // The field takes the press first (a word typed is cleared, an empty field
              // closes); the dialog must not mistake it for a wish to leave.
              e.preventDefault();
              e.stopPropagation();
              if (!query) close();
              else setQuery("");
            }
          }}
        />
      </label>
      {open && found.length > 0 ? (
        <ul className="viewer-goto-list" role="listbox" aria-label="Files">
          {found.map((f, i) => {
            const cut = f.lastIndexOf("/") + 1;
            return (
              <li
                key={f}
                role="option"
                aria-selected={i === active}
                className={i === active ? "is-active" : undefined}
                onPointerMove={() => setActive(i)}
                onMouseDown={(e) => {
                  e.preventDefault();
                  pick(f);
                }}
              >
                <IconFile size={12} />
                <span className="viewer-goto-name">{f.slice(cut)}</span>
                <span className="viewer-goto-dir">{f.slice(0, cut)}</span>
              </li>
            );
          })}
        </ul>
      ) : null}
    </div>
  );
}

export function FileViewer({ workspace, request, changes, onClose: closed }: { workspace: WorkspaceInfo; request: FileRequest | null; changes: FileChanges[]; onClose: () => void }) {
  const ref = useRef<HTMLDialogElement>(null);
  const shell = useRef<HTMLDivElement>(null);
  const body = useRef<HTMLDivElement>(null);
  const start = usePourStart();
  const { leaving, close: onClose } = useSheetClose(closed, start ? POUR_BACK_MS : undefined);
  const code = useRef<HTMLDivElement>(null);
  const [shown, setShown] = useState<FileRequest | null>(request);
  const [marked, setMarked] = useState<number | null>(request?.line ?? null);
  const [file, setFile] = useState<{ path: string; view: FileView } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [uploading, setUploading] = useState(false);
  // The path shown rendered rather than as source (the toggle): keyed by path, so
  // another file opens as source.
  const [rendered, setRendered] = useState<string | null>(null);
  // The header's Search icon has expanded the Go-to-file field (Rune's behaviour: the field is
  // hidden until asked for, by the icon or Mod+P). A viewer opened bare starts in it.
  const [searchOpen, setSearchOpen] = useState(shown === null);
  // Wrap is the device's one choice, shared with every code block on the page.
  const wrap = useSyncExternalStore(onWrap, wrapNow, () => false);

  useLayoutEffect(() => {
    const el = ref.current;
    if (el && !el.open) el.showModal();
    return () => el?.close();
  }, []);
  useSheetPour(start, ref, shell, body, leaving);
  // Another link clicked while it is open: that file, that line.
  useEffect(() => {
    if (!request) return;
    setShown(request);
    setMarked(request.line ?? null);
  }, [request]);

  useEffect(() => {
    if (!shown) return;
    let live = true;
    setError(null);
    api<FileView>(`/api/workspaces/${encodeURIComponent(workspace.id)}/file?path=${encodeURIComponent(shown.path)}`).then(
      (view) => live && setFile({ path: shown.path, view }),
      (e: unknown) => {
        if (!live) return;
        setFile(null);
        setError(errorText(e));
      },
    );
    return () => {
      live = false;
    };
  }, [shown, workspace.id]);

  const view = file?.view ?? null;
  const loading = shown !== null && !error && file?.path !== shown.path;
  const language = view ? languageOf(view.path) : null;
  const lines = useMemo(() => {
    if (!view?.text && view?.text !== "") return [];
    const text = view.text.endsWith("\n") ? view.text.slice(0, -1) : view.text;
    return highlightLines(text, view.lines <= MAX_COLOURED ? language : null);
  }, [view, language]);
  const mine = changes.find((c) => c.path === view?.path);
  const added = useMemo(() => addedLines(mine), [mine]);
  const chunks = useMemo(() => Array.from({ length: Math.ceil(lines.length / CHUNK) }, (_, i) => i * CHUNK), [lines.length]);

  // The asked-for line, brought to the middle once its file is drawn.
  useEffect(() => {
    if (loading || !view || !shown?.line) return;
    window.requestAnimationFrame(() => code.current?.querySelector(`[data-line="${shown.line}"]`)?.scrollIntoView({ block: "center" }));
  }, [loading, view, shown]);

  const path = view?.path ?? shown?.path ?? "";
  const preview = view ? previewKind(view.path) : null;
  const showPreview = (preview === "markdown" || preview === "html") && rendered === path && Boolean(view?.text) && !view?.binary;
  const cut = path.lastIndexOf("/") + 1;
  /** A file dropped on the viewer: added to the project (new names only), then opened. */
  const upload = async (files: FileList | null) => {
    const file = files?.[0];
    if (!file) return;
    setUploading(true);
    setError(null);
    try {
      const added = await uploadToProject(workspace.id, file);
      setShown({ path: added });
      setMarked(null);
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : String(failure));
    } finally {
      setUploading(false);
    }
  };

  const mention = () => {
    addToDraft(`@${path}${marked ? `:${marked}` : ""}`);
    onClose();
  };

  // Mod+P opens the Go-to-file field, the chord the palette does not use.
  useEffect(() => {
    const press = (e: KeyboardEvent) => {
      if (!isModKey(e) || e.shiftKey || e.altKey || e.code !== "KeyP") return;
      e.preventDefault();
      setSearchOpen(true);
    };
    window.addEventListener("keydown", press);
    return () => window.removeEventListener("keydown", press);
  }, []);

  return (
    <dialog
      ref={ref}
      className={`viewer${start ? " is-poured" : ""}${leaving ? " is-leaving" : ""}`}
      inert={leaving || undefined}
      aria-label={path ? `File ${path}` : "Open a file"}
      onDragOver={(e) => e.preventDefault()}
      onDrop={(e) => {
        e.preventDefault();
        void upload(e.dataTransfer.files);
      }}
      onCancel={(e) => {
        e.preventDefault();
        onClose();
      }}
      onClick={(e) => {
        if (e.target === ref.current) onClose();
      }}
    >
      {start ? <div className="sheet-shell" ref={shell} aria-hidden="true" /> : null}
      <div className="viewer-body" ref={body}>
        <header className="viewer-head">
          {/* Row 1: the language mark, the path (dimmed dir, strong name), then the icon-only
              Search / Copy path / Close. Identity left, controls right, one row. */}
          <div className="viewer-row">
            <FileMark path={path} />
            <div className="viewer-title">
              {path ? (
                <h2 title={path}>
                  <span className="viewer-dir">{path.slice(0, cut)}</span>
                  <span className="viewer-name">{path.slice(cut)}</span>
                </h2>
              ) : (
                <h2>Open a file</h2>
              )}
            </div>
            <div className="viewer-tools">
              <button type="button" className="code-action is-icon" aria-label="Search" aria-expanded={searchOpen} title="Go to file (Mod+P)" onClick={() => setSearchOpen((open) => !open)}>
                <IconSearch size={13} />
              </button>
              <CopyButton className="code-action is-icon" label="Copy path" title="Copy path" icon={<IconCopy size={13} />} iconSize={13} onCopy={() => navigator.clipboard?.writeText(path)} />
              <button type="button" className="code-action is-icon" aria-label="Close" title="Close" onClick={onClose}>
                <IconX size={14} />
              </button>
            </div>
          </div>
          {searchOpen ? (
            <div className="viewer-search-row">
              <GoToFile
                workspace={workspace}
                autoFocus
                onClose={() => setSearchOpen(false)}
                onPick={(p) => {
                  setShown({ path: p });
                  setMarked(null);
                  setSearchOpen(false);
                }}
              />
            </div>
          ) : null}
          {/* Row 2: the Code | Preview toggle at the left; the compact facts and the Code view's
              icon-only Wrap and Copy code at the right. The old chips are one fact now. */}
          {view ? (
            <div className="viewer-meta">
              {preview === "markdown" || preview === "html" ? (
                <Segmented
                  label="View"
                  value={showPreview ? "preview" : "code"}
                  options={[
                    { value: "code", label: "Code" },
                    { value: "preview", label: "Preview" },
                  ]}
                  onChange={(to) => setRendered(to === "preview" ? path : null)}
                />
              ) : null}
              <span className="viewer-facts" title={fileFacts(view.lines, view.size).spoken}>
                {fileFacts(view.lines, view.size).compact}
              </span>
              {!showPreview && !view.binary && view.text !== undefined ? (
                <>
                  <button type="button" className="code-action is-icon" aria-label="Wrap" aria-pressed={wrap} title={wrap ? "Scroll long lines sideways" : "Wrap long lines"} onClick={() => setWrap(!wrap)}>
                    <IconWrap size={13} />
                  </button>
                  <CopyButton className="code-action is-icon" label="Copy code" title="Copy code" icon={<IconCopy size={13} />} iconSize={13} onCopy={() => navigator.clipboard?.writeText((view.text ?? "").replace(/\n$/, ""))} />
                </>
              ) : null}
              {mine ? (
                <span className="viewer-chip is-changed" title="The lines this chat's edits added are marked">
                  Changed in this chat <DiffBadge added={mine.added} removed={mine.removed} />
                </span>
              ) : null}
              {documentKind(path) ? <button type="button" className="btn btn-small btn-ghost" onClick={() => { onClose(); openDocument(path); }}>Read beside chat</button> : null}
              <button type="button" className="btn btn-small btn-primary" onClick={mention} title="Put this file, or the marked line, into your message">
                Mention {marked ? `line ${marked}` : "file"}
              </button>
            </div>
          ) : null}
        </header>
        <div className={`viewer-code${showPreview ? " is-prose" : ""}`} ref={code} role="region" aria-label={path ? `Contents of ${path}` : "File"} aria-busy={loading}>
          {shown === null ? (
            <p className="viewer-empty muted">{uploading ? "Adding the file to the project…" : "Type a name above, or drop a file here."}</p>
          ) : error ? (
            <p className="viewer-empty is-error">{error}</p>
          ) : loading || !view ? (
            <p className="viewer-empty muted">
              <Spinner size={13} /> Opening…
            </p>
          ) : showPreview ? (
            preview === "html" ? (
              // No allow-scripts: a project page must not run with this origin.
              <iframe className="viewer-frame" sandbox="" title={path} srcDoc={view.text ?? ""} />
            ) : (
              <div className="viewer-prose">
                <Markdown text={view.text ?? ""} />
              </div>
            )
          ) : preview === "image" ? (
            <div className="viewer-prose">
              <img className="viewer-image" alt={path} src={`/api/workspaces/${encodeURIComponent(workspace.id)}/media?path=${encodeURIComponent(path)}`} />
            </div>
          ) : view.binary ? (
            <p className="viewer-empty muted">A binary file ({bytes(view.size)}): nothing to show as text.</p>
          ) : (
            <>
              {chunks.map((from) => (
                <div key={from} className="vl-chunk" style={{ ["--rows" as string]: Math.min(CHUNK, lines.length - from) }}>
                  {lines.slice(from, from + CHUNK).map((tokens, i) => {
                    const n = from + i + 1;
                    return (
                      <div key={n} data-line={n} className={`vl${added.has(n) ? " is-added" : ""}${marked === n ? " is-marked" : ""}`}>
                        <button type="button" className="vl-num" aria-label={`Line ${n}`} aria-pressed={marked === n} onClick={() => setMarked(marked === n ? null : n)}>
                          {n}
                        </button>
                        <span className="vl-text">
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
                      </div>
                    );
                  })}
                </div>
              ))}
              {view.truncated ? <p className="viewer-cut muted">The rest of the file ({bytes(view.size)} in all) is not shown.</p> : null}
            </>
          )}
        </div>
      </div>
    </dialog>
  );
}
