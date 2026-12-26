// Git in the composer (Hermes Desktop's coding row): the branch, upstream sync and
// what changed in one line, and the details behind it: upstream, last commit,
// stashes, and every changed file by group, each opening to its diff against HEAD.
// The status island grows into those details; the context panel's row opens them
// as a sheet.
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { DirenvState, GitFileDiff, GitStatus } from "../../shared/protocol.js";
import { api, errorText } from "../api.js";
import { GROUP_LABEL, branchWords, commitWords, countsLine, groupFiles, OPERATION_LABEL, stateLetter, stateTone, syncWordsOf, type GroupedFile } from "../../shared/git-words.js";
import { ago } from "../turns.js";
import { useNow, useSheetClose } from "../hooks.js";
import { POUR_BACK_MS, usePourStart, useSheetPour } from "../sheet-pour.js";
import { IconBranch, IconCheck, IconChevronDown, IconChevronRight, IconDirenv, IconRefresh, IconX } from "../icons.js";
import { Collapse } from "./Collapse.js";
import { DiffBadge, DiffView } from "./ToolBody.js";
import { Dot, dotted } from "./Dot.js";

function Sync({ git }: { git: GitStatus }) {
  if (!git.upstream) return <span className="git-sync is-none">not pushed</span>;
  if (git.ahead === 0 && git.behind === 0)
    return (
      <span className="git-sync is-even" title={`Even with ${git.upstream}`}>
        <IconCheck size={11} />
      </span>
    );
  return (
    <span className="git-sync" title={`${git.ahead} ahead of, ${git.behind} behind ${git.upstream}`}>
      {git.ahead > 0 ? <span>↑{git.ahead}</span> : null}
      {git.behind > 0 ? <span>↓{git.behind}</span> : null}
    </span>
  );
}

function Counts({ git }: { git: GitStatus }) {
  if (git.files.length === 0) return <span className="git-count is-clean">clean</span>;
  return <>{countsLine(git).split(" · ").map((word, i) => <span key={i} className={`git-count-word${/changed|conflict|staged/.test(word) ? " is-changed" : ""}${/new|untracked/.test(word) ? " is-untracked" : ""}`}>{i > 0 ? " · " : ""}{word}</span>)}</>;
}

/** The branch in one line, for the status island's pill: the same words as the row, none of its width. */
export function GitWords({ git, env = false }: { git: GitStatus; /** direnv loads an environment here: a mark at the end, its row one press away. */ env?: boolean }) {
  return (
    <>
      <IconBranch size={14} className="git-branch-icon" />
      <span className="git-branch">{branchWords(git)}</span>
      {git.operation ? <span className="git-op">{OPERATION_LABEL[git.operation]}</span> : null}
      <Sync git={git} />
      <span className="git-counts">
        <Counts git={git} />
      </span>
      <DiffBadge added={git.added} removed={git.removed} />
      {env ? <span className="git-env" role="img" aria-label="direnv environment loaded" title="direnv environment loaded" data-testid="git-env"><IconDirenv size={16} /></span> : null}
    </>
  );
}

export function GitRow({ git, onOpen }: { git: GitStatus; onOpen: () => void }) {
  return (
    <button type="button" className="git-row" onClick={onOpen} data-testid="git-row" title="Git status: open for files and diffs">
      <GitWords git={git} />
      <IconChevronRight size={13} className="git-open" />
    </button>
  );
}

/** The project's environment as direnv loaded it (the row beside the git one): shown only when direnv says so. */
export function DirenvRow({ direnv }: { direnv: DirenvState }) {
  if (direnv.rcPath === null || direnv.blocked || direnv.allowed !== true) return null;
  const slash = direnv.rcPath.lastIndexOf("/");
  return (
    <div className="direnv-row" data-testid="direnv-row" title={`direnv loads ${direnv.rcPath} into every agent this project starts`}>
      <IconDirenv size={16} className="direnv-row-icon" />
      <span className="direnv-row-text">direnv</span>
      <span className="direnv-row-file">{direnv.rcPath.slice(slash + 1)}</span>
      <IconCheck size={13} className="direnv-row-check" />
    </div>
  );
}

function FileRow({
  chatId,
  entry,
  onWrite,
  busy,
}: {
  chatId: string;
  entry: GroupedFile;
  onWrite: (kind: "stage" | "unstage", paths: string[]) => void;
  busy: boolean;
}) {
  const { file, state, lines, side } = entry;
  const [open, setOpen] = useState(false);
  const [diff, setDiff] = useState<GitFileDiff | null>(null);
  const [error, setError] = useState<string | null>(null);
  const slash = file.path.lastIndexOf("/");
  const dir = slash >= 0 ? file.path.slice(0, slash + 1) : "";
  const name = file.path.slice(slash + 1);

  const toggle = () => {
    setOpen(!open);
    if (!open && !diff) {
      api<GitFileDiff>(`/api/chats/${chatId}/git/diff?path=${encodeURIComponent(file.path)}&side=${side}`)
        .then(setDiff)
        .catch((e: unknown) => setError(errorText(e)));
    }
  };

  return (
    <li className={`git-file${open ? " is-open" : ""}`}>
      <button type="button" className="git-file-head" aria-expanded={open} onClick={toggle}>
        <IconChevronDown size={12} className="fold-chevron git-file-chevron" />
        <span className={`git-state tone-${stateTone(state)}`} title={state}>
          {stateLetter(state)}
        </span>
        <span className="git-file-path" title={file.from ? `${file.from} → ${file.path}` : file.path}>
          {file.from && side !== "unstaged" ? <span className="git-file-from">{file.from} → </span> : null}
          {/* The span is rtl so its head ellipsises; the bdi keeps the text itself left-to-right, or the trailing "/" jumps to the front. */}
          <span className="git-file-dir">
            <bdi dir="ltr">{dir}</bdi>
          </span>
          <span className="git-file-name">{name}</span>
        </span>
        {lines && lines.added !== null && lines.removed !== null ? (
          <DiffBadge added={lines.added} removed={lines.removed} />
        ) : (
          <span className="git-file-note">{state === "untracked" ? "new" : state === "conflict" ? "conflict" : lines ? "binary" : ""}</span>
        )}
      </button>
      <button
        type="button"
        className="git-file-write"
        title={side === "staged" ? `Unstage ${file.path}` : `Stage ${file.path}`}
        aria-label={`${side === "staged" ? "Unstage" : "Stage"} ${file.path}`}
        disabled={busy}
        onClick={() => onWrite(side === "staged" ? "unstage" : "stage", [file.path])}
      >
        {side === "staged" ? "Unstage" : "Stage"}
      </button>
      <Collapse open={open} unfurl>
        <div className="git-file-body">
          {error ? <p className="git-file-msg is-error">{error}</p> : null}
          {!diff && !error ? <p className="git-file-msg">Loading…</p> : null}
          {diff?.diff ? <DiffView diff={diff.diff} /> : null}
          {diff && !diff.diff ? <p className="git-file-msg">{diff.note ?? "No changes to show"}</p> : null}
        </div>
      </Collapse>
    </li>
  );
}

/** A commit message still being written, by chat: the island shuts on a press elsewhere, and opens again with it. */
const drafts = new Map<string, string>();

/** What the panel holds, wherever it stands: the commit row, the facts, and the changed files by group. */
function GitBody({ chatId, git, onRefresh, now }: { chatId: string; git: GitStatus; onRefresh: () => Promise<void>; now: number }) {
  const { counts } = git;
  const groups = groupFiles(git.files);

  // Writing git: stage or unstage files, then commit what is staged. The server
  // answers with the fresh status; the row re-reads from it.
  const [message, setMessage] = useState(() => drafts.get(chatId) ?? "");
  useEffect(() => {
    if (message) drafts.set(chatId, message);
    else drafts.delete(chatId);
  }, [chatId, message]);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const write = async (kind: "stage" | "unstage" | "commit", body: object) => {
    setBusy(kind);
    setError(null);
    try {
      await api(`/api/chats/${chatId}/git/${kind}`, { body });
      if (kind === "commit") setMessage("");
      await onRefresh();
    } catch (failure) {
      setError(errorText(failure));
    } finally {
      setBusy(null);
    }
  };
  const canCommit = counts.staged > 0 && message.trim().length > 0 && busy === null;
  const unstaged = git.files.filter((f) => f.unstaged || f.staged === "conflict");
  const staged = git.files.filter((f) => f.staged);

  return (
    <>
      <div className="git-write" data-testid="git-write">
        <input
          className="git-write-message"
          aria-label="Commit message"
          placeholder={counts.staged > 0 ? "Commit message" : "Stage a change, then commit"}
          value={message}
          disabled={counts.staged === 0 || busy !== null}
          onChange={(e) => setMessage(e.target.value)}
          onKeyDown={(e) => {
            if (e.key !== "Enter" || !canCommit) return;
            e.preventDefault();
            void write("commit", { message });
          }}
        />
        <button type="button" className="btn btn-small" disabled={!canCommit} onClick={() => void write("commit", { message })}>
          Commit{counts.staged > 0 ? ` ${counts.staged}` : ""}
        </button>
        <button
          type="button"
          className="btn btn-small btn-ghost"
          disabled={busy !== null || unstaged.length === 0}
          onClick={() => void write("stage", { paths: unstaged.map((f) => f.path) })}
        >
          Stage all
        </button>
        {staged.length > 0 ? (
          <button
            type="button"
            className="btn btn-small btn-ghost"
            disabled={busy !== null}
            onClick={() => void write("unstage", { paths: staged.map((f) => f.path) })}
          >
            Unstage all
          </button>
        ) : null}
      </div>
      {error ? (
        <p className="git-write-error" role="alert">
          {error}
        </p>
      ) : null}
      <div className="review-files">
        <dl className="git-facts">
          <dt>Branch</dt>
          <dd>
            <code>{branchWords(git)}</code>
            {git.operation ? <span className="git-op">{OPERATION_LABEL[git.operation]}</span> : null}
          </dd>
          <dt>Upstream</dt>
          <dd>
            {git.upstream ? (
              <>
                <code>{git.upstream}</code>
                <span className="git-fact-meta">
                  {git.ahead === 0 && git.behind === 0 ? "up to date" : dotted([`${git.ahead} ahead`, `${git.behind} behind`])}
                </span>
              </>
            ) : (
              <span className="muted">none: this branch has not been pushed</span>
            )}
          </dd>
          <dt>Last commit</dt>
          <dd>
            {git.lastCommit ? (
              <span className="git-commit">
                <code>{git.lastCommit.hash}</code>
                <span className="git-commit-subject">{commitWords(git.lastCommit, now)}</span>
              </span>
            ) : (
              <span className="muted">no commits yet</span>
            )}
          </dd>
          <dt>Changes</dt>
          <dd>
            {git.files.length === 0 ? (
              <span className="muted">working tree clean</span>
            ) : (
              <span className="git-fact-counts">
                <code>{countsLine(git)}</code>
                <DiffBadge added={git.added} removed={git.removed} />
              </span>
            )}
          </dd>
          {git.stashes > 0 ? (
            <>
              <dt>Stashes</dt>
              <dd>{git.stashes}</dd>
            </>
          ) : null}
        </dl>
        {git.files.length === 0 ? (
          <p className="git-clean">
            <IconCheck size={14} /> Nothing to commit
          </p>
        ) : null}
        {groups.map(({ group, files }) => (
          <section key={group} className={`git-group is-${group}`}>
            <h3 className="git-group-head">
              {GROUP_LABEL[group]} <span className="git-group-count">{files.length}</span>
            </h3>
            <ul className="git-files">
              {files.map((entry) => (
                <FileRow key={`${group}:${entry.file.path}`} chatId={chatId} entry={entry} busy={busy !== null} onWrite={(kind, paths) => void write(kind, { paths })} />
              ))}
            </ul>
          </section>
        ))}
        {git.more > 0 ? <p className="muted git-more">and {git.more} more files</p> : null}
      </div>
    </>
  );
}

function RefreshButton({ onRefresh, size = 15 }: { onRefresh: () => Promise<void>; size?: number }) {
  const [refreshing, setRefreshing] = useState(false);
  return (
    <button
      type="button"
      className="icon-btn"
      aria-label="Refresh"
      title="Refresh"
      disabled={refreshing}
      onClick={() => {
        setRefreshing(true);
        void onRefresh().finally(() => setRefreshing(false));
      }}
    >
      <IconRefresh size={size} />
    </button>
  );
}

/** The panel as the status island's Git section: the island itself is its surface, so there is no window and no title. */
export function GitSection({ chatId, git, at, onRefresh }: { chatId: string; git: GitStatus; at: number; onRefresh: () => Promise<void> }) {
  const now = useNow(true, 10_000);
  return (
    <>
      <div className="git-where" data-testid="git-where">
        <code title={git.root}><bdi dir="ltr">{git.root}</bdi></code>
        <span>updated {ago(at, now)}</span>
        <RefreshButton onRefresh={onRefresh} size={14} />
      </div>
      <GitBody chatId={chatId} git={git} onRefresh={onRefresh} now={now} />
    </>
  );
}

/** The panel as a sheet of its own, for the row in the context panel (status-place.ts), which is too narrow to grow into it. */
export function GitPanel({ chatId, git, at, onRefresh, onClose: closed }: { chatId: string; git: GitStatus; at: number; onRefresh: () => Promise<void>; onClose: () => void }) {
  const ref = useRef<HTMLDialogElement>(null);
  const shell = useRef<HTMLDivElement>(null);
  const body = useRef<HTMLDivElement>(null);
  // Closing plays the sheet's way out (banners-dialogs.css, or back into the pill it came from) before the panel unmounts.
  const start = usePourStart();
  const { leaving, close: onClose } = useSheetClose(closed, start ? POUR_BACK_MS : undefined);
  const now = useNow(true, 10_000);
  useLayoutEffect(() => {
    const el = ref.current;
    if (el && !el.open) el.showModal();
    return () => el?.close();
  }, []);
  useSheetPour(start, ref, shell, body, leaving);
  return (
    <dialog
      ref={ref}
      className={`review git-sheet${start ? " is-poured" : ""}${leaving ? " is-leaving" : ""}`}
      aria-label="Git status"
      inert={leaving || undefined}
      onCancel={(e) => {
        e.preventDefault();
        onClose();
      }}
      onClick={(e) => {
        if (e.target === ref.current) onClose();
      }}
    >
      {start ? <div className="sheet-shell" ref={shell} aria-hidden="true" /> : null}
      <div className="review-body" ref={body}>
        <header className="review-head">
          <div className="git-title">
            <h2>
              <IconBranch size={16} /> Git
            </h2>
            <p className="muted" title={git.root}>
              {git.root}
              <Dot />
              updated {ago(at, now)}
            </p>
          </div>
          <div className="git-head-actions">
            <RefreshButton onRefresh={onRefresh} />
            <button type="button" className="icon-btn" aria-label="Close" onClick={onClose}>
              <IconX size={16} />
            </button>
          </div>
        </header>
        <GitBody chatId={chatId} git={git} onRefresh={onRefresh} now={now} />
      </div>
    </dialog>
  );
}
