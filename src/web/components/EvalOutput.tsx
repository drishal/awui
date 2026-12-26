// What an omp eval cell printed, in the pieces shared/eval-output.ts finds in it: text as it came, a value it showed as
// a tree, `commit`'s file listing as rows, and `commit.show()`'s hunks on the transcript's own diff view. Drawn inside
// ScriptBody's Output section, which owns the scrolling, so nothing in here scrolls by itself.
import { useMemo, type ReactNode } from "react";
import type { EvalFile, EvalPiece } from "../../shared/eval-output.js";
import { IconCheck, IconCircle, IconDot } from "../icons.js";
import { parseJsonContainer } from "../json-tree.js";
import { FileLink } from "./FileLink.js";
import { JsonTree } from "./JsonTree.js";
import { DiffBadge, DiffView } from "./ToolBody.js";

/** Whether a listed file goes into the commit, as a mark and in words. */
const SELECTED: Record<EvalFile["selected"], { mark: ReactNode; words: string }> = {
  all: { mark: <IconCheck size={13} />, words: "selected" },
  some: { mark: <IconDot size={13} />, words: "partly selected" },
  none: { mark: <IconCircle size={13} />, words: "not selected" },
};

function Files({ files }: { files: EvalFile[] }) {
  return (
    <ul className="eval-files" aria-label="Files">
      {files.map((file, i) => (
        <li key={`${i}:${file.path}`} className={`eval-file is-${file.selected}`}>
          <span className="eval-file-mark" role="img" aria-label={SELECTED[file.selected].words}>{SELECTED[file.selected].mark}</span>
          <span className="eval-file-path"><FileLink path={file.path} /></span>
          {file.note ? <span className="eval-file-note" title={file.note}>{file.note}</span> : null}
          <DiffBadge added={file.added} removed={file.removed} />
        </li>
      ))}
    </ul>
  );
}

function Json({ json }: { json: string }) {
  const value = useMemo(() => parseJsonContainer(json), [json]);
  return value ? <JsonTree value={value} raw={json} label="Shown value as JSON" /> : <pre className="io-text">{json}</pre>;
}

function Diff({ piece }: { piece: Extract<EvalPiece, { kind: "diff" }> }) {
  const diff = useMemo(() => ({ lines: piece.lines, added: piece.added, removed: piece.removed }), [piece]);
  return (
    <div className="eval-diff">
      <div className="tool-card-head">
        <span className="tool-card-title"><FileLink path={piece.path} /></span>
        <span className="tool-card-meta">
          {piece.note ? <span>{piece.note}</span> : null}
          <DiffBadge added={piece.added} removed={piece.removed} />
        </span>
      </div>
      <DiffView diff={diff} file={piece.path} />
    </div>
  );
}

export function EvalPieces({ pieces }: { pieces: EvalPiece[] }) {
  return (
    <div className="script-results">
      {pieces.map((piece, i) => {
        if (piece.kind === "files") return <Files key={i} files={piece.files} />;
        if (piece.kind === "diff") return <Diff key={i} piece={piece} />;
        if (piece.kind === "json") return <Json key={i} json={piece.json} />;
        return <pre key={i} className="io-text">{piece.text}</pre>;
      })}
    </div>
  );
}
