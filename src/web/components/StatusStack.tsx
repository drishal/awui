// What a chat has going besides its transcript: the harness's own status line,
// queued messages, jobs, todos, the last turn's recap, and the branch. Above the
// composer it is the status island's sections (StatusIsland.tsx); in the context
// panel it is a column of cards (after Hermes Desktop's composer status stack).
// The status line is what the harness says it is doing when that is not plain
// thinking: Hermes's "Provider temporarily unavailable — retrying in 69s", so
// a long "Working" has a reason. Pi extensions' status lines are not shown:
// they are written for pi's terminal footer (ANSI colours, terse labels) and
// read as noise here. Where the harness can take its queue
// back, a queued message can be edited or removed before it runs (T3 Code's);
// an edit whose message ran meanwhile goes to the composer instead of being lost.
// Under the queue, the chain: what the server runs after this run (a message,
// a handoff), each step removable, with Resume and Clear when it is paused.
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";

import { addToDraft } from "../draft-bus.js";
import { openFile } from "../file-bus.js";
import type { ComposeRecap, WorkEvidence } from "../work-recap.js";
import type { ChainStep, GitStatus, QueueState, TodoItem } from "../../shared/protocol.js";
import { recapCounts } from "../work-recap.js";
import { useMediaQuery } from "../hooks.js";
import { IconAgents, IconAlertCircle, IconChevronDown, IconClock, IconEdit, IconFile, IconFlask, IconQueue, IconSteer, IconSwap, IconWarning, IconX, Spinner } from "../icons.js";
import { jobLine, type JobProgress } from "../job-progress.js";
import type { IslandInput, IslandPanel } from "../island.js";
import { announceLanding, type Spot } from "../queue-glide.js";
import { TodoTree } from "./TodoTree.js";
import { JobCard } from "./JobCard.js";
import { Collapse } from "./Collapse.js";
import { warmFileViewer } from "./lazy-file-viewer.js";
import { GitWords } from "./GitStatusView.js";
import type { Dictation } from "./Dictation.js";
import { StatusIsland } from "./StatusIsland.js";
import { pourFrom, pressedIn } from "../sheet-pour.js";
import type { ChatJob } from "../jobs.js";
import { DelegatedTasks } from "./DelegatedTasks.js";
import { tasksMeta } from "../delegated-tasks.js";
import type { DockContents } from "../status-place.js";
import type { DelegatedTaskView } from "../../shared/protocol.js";

/** The kind word a recap row carries as its accessible name's first word: the group header counts the rows, so
 *  the rows never repeat a column of labels ("Issue" four times under "4 issues"). */
const EVIDENCE_WORD: Record<WorkEvidence["kind"], string> = { edit: "File", test: "Check", waiting: "Needs you", error: "Issue" };

/** A recap row's accessible name: its kind word, its words, and the numbers the row shows — a mark's colour is the
 *  only visible cue that a check failed (WCAG 1.4.1), and a file's `+N −M` is text a name must not drop. */
function evidenceName(evidence: WorkEvidence): string {
  const kind = evidence.kind === "test" && evidence.failed ? "Check failed" : EVIDENCE_WORD[evidence.kind];
  const counts = evidence.added !== undefined ? ` +${evidence.added} −${evidence.removed ?? 0}` : "";
  return `${kind}: ${evidence.label}${counts}`;
}

/** A recap row's leading mark, and the only place the row carries severity: the message stays --text-2 so both
 *  schemes keep it legible (amber text on a light surface fails contrast). */
function evidenceMark(evidence: WorkEvidence) {
  if (evidence.kind === "edit") return <IconFile size={13} />;
  if (evidence.kind === "test") return <IconFlask size={13} />;
  if (evidence.kind === "waiting") return <span className="session-asking-dot" aria-hidden="true" />;
  return <IconAlertCircle size={13} />;
}

function Group({
  title,
  meta,
  open: follows,
  className,
  children,
}: {
  title: string;
  meta?: string;
  /** The state the group takes until the user picks one: an idle chat leaves its todos to the head's count. */
  open: boolean;
  /** One extra mark for the group's own look (the recap's evidence rows). */
  className?: string;
  children: React.ReactNode;
}) {
  const [picked, setPicked] = useState<boolean | null>(null);
  const open = picked ?? follows;
  return (
    <div className={`stack-group${className ? ` ${className}` : ""}${open ? " is-open" : ""}`}>
      <button type="button" className="stack-group-head" aria-expanded={open} onClick={() => setPicked(!open)}>
        <IconChevronDown size={12} className="fold-chevron stack-chevron" />
        <span>{title}</span>
        {meta ? <span className="stack-meta">{meta}</span> : null}
      </button>
      <Collapse open={open} unfurl>
        <div className="stack-group-body">{children}</div>
      </Collapse>
    </div>
  );
}

export function StatusStack({
  chatId,
  workspaceId,
  queue,
  todos,
  notice,
  onEditQueue,
  readOnlySteering = false,
  chain = [],
  chainPaused = null,
  harnessName = (id) => id,
  onChain,
  top,
  base,
  working = false,
  jobs = null,
  background = [],
  recap,
  onReview,
  allJobs = [],
  tasks = [],
  onOpenTask,
  onCancelTask,
  inPanel = false,
  onContents,
  git = null,
  gitSection,
  env = false,
  asking = false,
  onAsk,
  panel = null,
  work,
  usage,
  left: ways = 0,
  onOpen,
  voice = null,
}: {
  chatId: string;
  workspaceId: string;
  /** The harness's own status line (`<harness>:status`), when it has one. */
  notice?: string | null;
  /** Put a changed queue in place of the harness's; given only where it can take its queue back. */
  onEditQueue?: (queue: QueueState) => Promise<boolean>;
  readOnlySteering?: boolean;

  queue: QueueState;
  todos: TodoItem[];
  /** What runs after this run (the server's chain), and why it waits, if it does. */
  chain?: ChainStep[];
  chainPaused?: string | null;
  harnessName?: (id: string) => string;
  /** Put a changed chain in place; `resume` lets a paused one go on. */
  onChain?: (steps: ChainStep[], resume?: boolean) => Promise<boolean>;
  /** A row held above everything else in the stack (the direnv indicator); with nothing else to show it leads the base. */
  top?: React.ReactNode;
  /** Always shown under the rest, even when it is hidden (the git row). */
  base?: React.ReactNode;
  /** The chat is running now: an in-progress todo spins only then. */
  working?: boolean;
  /** Live delegated runs across the chat's tools (omp's TUI strip: "2 agents · 1 running, 1 done"). */
  jobs?: JobProgress | null;
  /** Background jobs to show now (jobs.ts shownJobs): running ones, and one that just ended. */
  background?: ChatJob[];
  /** Every job the chat knows, so a todo that names one can show its state. */
  allJobs?: ChatJob[];
  /** The newest turn's evidence, shown as one of the composer's status groups. */
  recap?: ComposeRecap | null;
  /** Open the review panel from the recap's changed-files evidence. */
  onReview?: (() => void) | undefined;
  /** The tasks this chat delegated to other agents (snapshot.delegated, kept current by `task` events). */
  tasks?: DelegatedTaskView[];
  /** Open a task's child chat; Cancel stops it. Both absent where there is no room for a third chat. */
  onOpenTask?: (task: DelegatedTaskView) => void;
  onCancelTask?: (task: DelegatedTaskView) => void;
  /** Drawn in the context panel (status-place.ts) as a column of cards; above the composer it is the island (StatusIsland.tsx). */
  inPanel?: boolean;
  /** What the stack holds: the panel's idle check, and the header's badge while the cards are out of sight. */
  onContents?: (contents: DockContents) => void;
  /** The branch, for the island's words; `base` is its row. */
  git?: GitStatus | null;
  /** The branch's files and commit row, as the island's own section; the panel has `base` for it. */
  gitSection?: React.ReactNode;
  /** direnv loads an environment here; `top` is its row. */
  env?: boolean;
  /** A request waits for the person, and what takes them to its card. */
  asking?: boolean;
  onAsk: () => void;
  /** With Live Island chosen: what the Active work panel holds, its work cards, and the Context section. */
  panel?: IslandPanel | null;
  work?: React.ReactNode;
  usage?: React.ReactNode;
  /** Presses in those that led elsewhere, and what to do as the island opens (StatusIsland.tsx). */
  left?: number;
  onOpen?: (() => void) | undefined;
  /** Dictation, which the island turns into while it lasts. */
  voice?: Dictation | null;
}) {
  // The panel's cards start shut on a phone (a title and its count), so the sheet shows what there is before it scrolls.
  const phone = useMediaQuery("(max-width: 600px)");
  const queued = [...queue.steering.map((t, i) => ({ t, k: "Steer now", i })), ...queue.followUp.map((t, i) => ({ t, k: "Queue (follow-up)", i }))];
  const [editing, setEditing] = useState<{ k: string; i: number; original: string; draft: string } | null>(null);
  const [lost, setLost] = useState(false);
  const [left, setLeft] = useState(0);
  // Queue and prompt events can arrive in either order. Only the prompt carrying
  // the exact ID can claim a departing row's box, including after a reconnect.
  const spots = useRef(new Map<string, Spot>());
  const ids = queue.ids?.length === queued.length && new Set(queue.ids).size === queued.length ? queue.ids : [];
  // A message whose row is out of sight in the shut island leaves from the pill instead.
  const pill = useRef<HTMLButtonElement>(null);
  const known = useRef<readonly string[]>([]);
  useLayoutEffect(() => {
    const present = new Set(ids);
    const box = known.current.some((id) => !present.has(id) && !spots.current.has(id)) ? pill.current?.getBoundingClientRect() : undefined;
    if (box?.width) for (const id of known.current) if (!present.has(id) && !spots.current.has(id)) announceLanding(id, { left: box.left, top: box.top });
    known.current = ids;
    for (const [id, spot] of spots.current) {
      if (!present.has(id)) {
        spots.current.delete(id);
        announceLanding(id, spot);
      }
    }
  });
  // React detaches the ref before removing the DOM node. Read the final position
  // after the stack's entrance animation and any intervening scroll.
  const track = (row: HTMLLIElement | null) => {
    const id = row?.dataset.queueId;
    if (!row || !id) return;
    return () => {
      const box = row.getBoundingClientRect();
      if (box.width && box.height) spots.current.set(id, { left: box.left, top: box.top });
    };
  };
  /** The queue with this message changed (or, with null, removed), from the queue as it is now. */
  const change = async (k: string, i: number, original: string, next: string | null) => {
    const field = k === "Steer now" ? "steering" : "followUp";
    const list = queue[field];
    const at = list[i] === original ? i : list.indexOf(original);
    if (at < 0) {
      // It ran (or went) while being edited: the edit is not thrown away.
      if (next) addToDraft(next);
      setLost(Boolean(next));
      setEditing(null);
      return;
    }
    const replaced = next === null || !next.trim() ? list.filter((_, j) => j !== at) : list.map((t, j) => (j === at ? next : t));
    if (await (onEditQueue?.({ steering: queue.steering, followUp: queue.followUp, [field]: replaced }) ?? Promise.resolve(false))) setEditing(null);
  };
  // The message being edited ran (or was removed elsewhere): the edit moves to the composer.
  useEffect(() => {
    if (!editing) return;
    const list = editing.k === "Steer now" ? queue.steering : queue.followUp;
    if (list.includes(editing.original)) return;
    if (editing.draft.trim() && editing.draft !== editing.original) {
      addToDraft(editing.draft);
      setLost(true);
    }
    setEditing(null);
  }, [queue, editing]);
  const jobsById = useMemo(() => new Map(allJobs.map((j) => [j.id, j])), [allJobs]);
  const runningJobs = background.filter((j) => j.status === "running").length;
  // A chat with no room for its tasks' rows (a pane beside the main one) still counts them, so the
  // dock does not hide what is running.
  const showTasks = tasks.length > 0 && onOpenTask !== undefined && onCancelTask !== undefined;
  const count = (background.length > 0 ? 1 : 0) + (jobs ? 1 : 0) + (notice ? 1 : 0) + queued.length + (todos.length > 0 ? 1 : 0) + (lost ? 1 : 0) + chain.length + (tasks.length > 0 ? 1 : 0) + (recap ? 1 : 0);
  const empty = count === 0;
  // The newest turn's recap is not news: it is there after almost every turn, and a badge that never leaves says nothing.
  const news = count - (recap ? 1 : 0);
  const present = !empty || Boolean(base) || Boolean(top);
  useEffect(() => onContents?.({ news, present }), [news, present, onContents]);
  const done = todos.filter((t) => /done|complete/.test(t.status)).length;
  // A changed file's row opens the viewer, which is a chunk of its own: fetched now, so it pours out of the row at once.
  const edited = (recap?.recap.files.length ?? 0) > 0;
  useEffect(() => {
    if (edited) warmFileViewer();
  }, [edited]);
  // An evidence row opens its tool row or file in the transcript: a file path goes to the
  // viewer, anything else expands the turn's folds and scrolls to the row (the old recap's
  // behavior, kept). The turn may not be drawn yet — a long session draws its last 6 — so a
  // missing target just leaves the row where it is.
  const recallEvidence = (evidence: WorkEvidence) => {
    setLeft((n) => n + 1);
    if (evidence.kind === "edit" && evidence.path) { openFile({ path: evidence.path }); return; }
    const target = document.getElementById(`turn-${recap?.turnId}`);
    if (target) {
      const head = Array.from(target.querySelectorAll<HTMLButtonElement>('.process-head[aria-expanded="false"]'));
      head.forEach(button => button.click());
      window.requestAnimationFrame(() => {
        const node = evidence.kind === "waiting" ? target.querySelector<HTMLElement>(`[data-request-id="${CSS.escape(evidence.itemId ?? "")}"]`) : Array.from(target.querySelectorAll<HTMLElement>("[data-tool-id]")).find(row => row.dataset.toolId === evidence.itemId);
        if (!node) { target.scrollIntoView({ block: "center", behavior: "smooth" }); return; }
        node.scrollIntoView({ block: "center", behavior: "smooth" });
        node.querySelector<HTMLElement>('button, input, select, textarea')?.focus({ preventScroll: true });
      });
    }
  };

  // Each part once, for whichever place draws it: the panel's column of cards, or the island's sections.
  const jobsRow = jobs ? (
            <div className="stack-row stack-jobs" role="status" aria-live="polite" data-testid="job-progress">
              <span className="stack-icon">{jobs.mode === "background" ? <IconAgents size={13} /> : <Spinner size={12} />}</span>
              <span className="stack-text">{jobLine(jobs).label}</span>
              <span className="stack-meta">{jobLine(jobs).meta}</span>
            </div>
          ) : null;
  const backgroundJobs = background.length > 0 ? (
            <Group title="Background" meta={runningJobs > 0 ? `${runningJobs} running` : "finished"} open={!phone}>
              <div className="job-list" data-testid="background-jobs">
                {background.map((job) => (
                  <JobCard key={job.id} job={job} />
                ))}
              </div>
            </Group>
          ) : null;
  const noticeRow = notice ? (
            <div className="stack-row stack-notice" role="status" data-testid="harness-status">
              <span className="stack-icon">
                <IconClock size={13} />
              </span>
              <span className="stack-text">{notice}</span>
            </div>
          ) : null;
  const lostRow = lost ? (
            <div className="stack-row stack-notice" role="status">
              <span className="stack-text">That message ran before the edit was saved; the edit is in the composer.</span>
              <button type="button" className="icon-btn" aria-label="Dismiss" onClick={() => setLost(false)}>
                <IconX size={11} />
              </button>
            </div>
          ) : null;
  const queueList = queued.length > 0 ? (
            <ul className="stack-queue" aria-label="Queued messages">
              {queued.map((q, index) => {
                const open = editing && editing.k === q.k && editing.i === q.i ? editing : null;
                return (
                  <li ref={track} data-queue-id={ids[index]} key={ids[index] ?? `${q.k}${q.i}`} className={`stack-row${open ? " is-editing" : ""}`} data-testid="queue-row">
                    <span className="stack-icon">{q.k === "Steer now" ? <IconSteer size={13} /> : <IconQueue size={13} />}</span>
                    <span className="stack-kind" title={q.k}>{q.k}</span>
                    {open ? (
                      <textarea
                        className="stack-edit"
                        aria-label={`Edit the queued ${q.k.toLowerCase()}`}
                        autoFocus
                        rows={Math.min(6, open.draft.split("\n").length)}
                        value={open.draft}
                        onChange={(e) => setEditing({ ...open, draft: e.target.value })}
                        onKeyDown={(e) => {
                          if (e.key === "Escape") {
                            e.preventDefault();
                            setEditing(null);
                          } else if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
                            e.preventDefault();
                            void change(q.k, q.i, open.original, open.draft);
                          }
                        }}
                      />
                    ) : (
                      <span className="stack-text">{q.t}</span>
                    )}
                    {onEditQueue && !open && !(readOnlySteering && q.k === "Steer now") ? (
                      <span className="stack-actions">
                        <button type="button" className="icon-btn" aria-label={`Edit the queued ${q.k.toLowerCase()}`} onClick={() => setEditing({ k: q.k, i: q.i, original: q.t, draft: q.t })}>
                          <IconEdit size={12} />
                        </button>
                        <button type="button" className="icon-btn" aria-label={`Remove the queued ${q.k.toLowerCase()}`} onClick={() => void change(q.k, q.i, q.t, null)}>
                          <IconX size={12} />
                        </button>
                      </span>
                    ) : null}
                  </li>
                );
              })}
            </ul>
          ) : null;
  const chainList = chain.length > 0 ? (
            <div className={`stack-chain${chainPaused ? " is-paused" : ""}`} data-testid="chain">
              {chainPaused ? (
                <div className="stack-row stack-paused" role="status">
                  <span className="stack-icon">
                    <IconWarning size={13} />
                  </span>
                  <span className="stack-text">Paused: {chainPaused}</span>
                  <span className="stack-actions is-shown">
                    <button type="button" className="btn btn-small" onClick={() => void onChain?.(chain, true)}>
                      Resume
                    </button>
                    <button type="button" className="btn btn-small btn-ghost" onClick={() => void onChain?.([])}>
                      Clear
                    </button>
                  </span>
                </div>
              ) : null}
              <ol className="stack-queue" aria-label="Then">
                {chain.map((step, n) => (
                  <li key={step.id} className="stack-row chain-row" data-testid="chain-row">
                    <span className="stack-icon">{step.kind === "send" ? <IconQueue size={13} /> : <IconSwap size={13} />}</span>
                    <span className="stack-kind">{n === 0 ? "Then, after the run" : "and then"}</span>
                    <span className="stack-text">{step.kind === "send" ? step.text : `Hand off to ${harnessName(step.harness)}${step.prompt?.trim() ? `: ${step.prompt}` : ""}`}</span>
                    {onChain ? (
                      <span className="stack-actions">
                        <button type="button" className="icon-btn" aria-label={`Remove step ${n + 1} of the chain`} onClick={() => void onChain(chain.filter((s) => s.id !== step.id))}>
                          <IconX size={12} />
                        </button>
                      </span>
                    ) : null}
                  </li>
                ))}
              </ol>
            </div>
          ) : null;
  const recapRows = recap ? (
              <div className="stack-list" aria-label="Work recap">
                {[
                  ...recap.recap.files,
                  ...recap.recap.tests,
                  ...recap.recap.issues,
                  ...recap.recap.pending,
                ].map(evidence => (
                  <button
                    type="button"
                    className={`stack-row work-evidence is-${evidence.kind}${evidence.failed ? " is-failed" : ""}`}
                    key={evidence.id}
                    aria-label={evidenceName(evidence)}
                    onClick={() => recallEvidence(evidence)}
                  >
                    <span className="stack-icon">{evidenceMark(evidence)}</span>
                    <span className="stack-text" title={evidence.path ?? evidence.label}>{evidence.label}{evidence.added !== undefined ? <small> +{evidence.added} −{evidence.removed ?? 0}</small> : null}</span>
                  </button>
                ))}
              </div>
          ) : null;
  const recapCard = recap ? (
            <Group title="Work recap" meta={recapCounts(recap.recap)} open={!phone && working} className="work-recap">
              {recapRows}
            </Group>
          ) : null;
  const taskCard = showTasks ? (
            <Group title="Delegated" meta={tasksMeta(tasks) ?? undefined} open={!phone}>
              <DelegatedTasks tasks={tasks} chatId={chatId} workspaceId={workspaceId} harnessName={harnessName} onOpen={(task) => {
                setLeft((n) => n + 1);
                onOpenTask(task);
              }} onCancel={onCancelTask} />
            </Group>
          ) : null;
  const todoCard = todos.length > 0 ? (
            <Group title="Todos" meta={`${done}/${todos.length}`} open={!phone && working}>
              <TodoTree todos={todos} working={working} jobs={jobsById} />
            </Group>
          ) : null;

  const island = useMemo<IslandInput>(
    () => ({ asking, working, notice: notice ?? null, lost, queue, chain, chainPaused, jobs, background, tasks, todos, recap: recap ?? null, git, env, panel }),
    [asking, working, notice, lost, queue, chain, chainPaused, jobs, background, tasks, todos, recap, git, env, panel],
  );

  if (inPanel) {
    if (!present) return null;
    return (
      <div className="status-stack is-in-panel" onClickCapture={(e) => pourFrom(pressedIn(e.target))} data-testid={empty ? undefined : "status-stack"}>
        {top ? <div className="stack-top">{top}</div> : null}
        {empty ? null : (
          <div className="stack-body">
            {jobsRow}
            {backgroundJobs}
            {noticeRow}
            {lostRow}
            {queueList}
            {chainList}
            {recapCard}
            {taskCard}
            {todoCard}
          </div>
        )}
        {base}
      </div>
    );
  }
  const activity = jobsRow || backgroundJobs || noticeRow || lostRow || taskCard || work;
  return (
    <StatusIsland
      input={island}
      sections={{
        activity: activity ? <>{lostRow}{noticeRow}{jobsRow}{taskCard}{backgroundJobs}{work}</> : null,
        queue: queueList || chainList ? <>{queueList}{chainList}</> : null,
        plan: todos.length > 0 ? <TodoTree todos={todos} working={working} jobs={jobsById} /> : null,
        recap: recapRows,
        git: git || env ? <>{top}{gitSection}</> : null,
        context: usage,
      }}
      git={git ? <GitWords git={git} env={env} /> : null}
      onAsk={onAsk}
      editing={editing !== null}
      left={left + ways}
      onOpen={onOpen}
      voice={voice}
      pillRef={pill}
    />
  );
}
