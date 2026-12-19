// One collapsible stack above the composer for the harness's own status line,
// queued messages, and todos (after Hermes Desktop's composer status stack).
// The status line is what the harness says it is doing when that is not plain
// thinking: Hermes's "Provider temporarily unavailable — retrying in 69s", so
// a long "Working" has a reason. Pi extensions' status lines are not shown:
// they are written for pi's terminal footer (ANSI colours, terse labels) and
// read as noise here. Hiding is per chat. Where the harness can take its queue
// back, a queued message can be edited or removed before it runs (T3 Code's);
// an edit whose message ran meanwhile goes to the composer instead of being lost.
// Under the queue, the chain: what the server runs after this run (a message,
// a handoff), each step removable, with Resume and Clear when it is paused.
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";

import { addToDraft } from "../draft-bus.js";
import { openFile } from "../file-bus.js";
import type { ComposeRecap, WorkEvidence } from "../work-recap.js";
import type { ChainStep, QueueState, TodoItem, ChatItem } from "../../shared/protocol.js";
import { recapCounts } from "../work-recap.js";
import { useMediaQuery } from "../hooks.js";
import { IconAgents, IconAlertCircle, IconChevronDown, IconClock, IconEdit, IconFile, IconFlask, IconQueue, IconSteer, IconSwap, IconWarning, IconX, Spinner } from "../icons.js";
import { jobLine, type JobProgress } from "../job-progress.js";
import { announceLanding, ranFromQueue, type Spot } from "../queue-glide.js";
import { load, save } from "../storage.js";
import { TodoTree } from "./TodoTree.js";
import { JobCard } from "./JobCard.js";
import { Collapse } from "./Collapse.js";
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
  recentItems,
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
}: {
  chatId: string;
  workspaceId: string;
  /** The harness's own status line (`<harness>:status`), when it has one. */
  notice?: string | null;
  /** Put a changed queue in place of the harness's; given only where it can take its queue back. */
  onEditQueue?: (queue: QueueState) => Promise<boolean>;
  readOnlySteering?: boolean;
  /** Recent user items consumed from this chat's live queue; only shared IDs of parent chat items must rotate records. */
  recentItems?: ChatItem[];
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
  /** Drawn in the context panel (status-place.ts), not above the composer: always open, and no hide chip, since the panel is what folds it. */
  inPanel?: boolean;
  /** What the stack holds: the panel's idle check, and the header's badge while the cards are out of sight. */
  onContents?: (contents: DockContents) => void;
}) {
  const key = `stack.${chatId}`;
  const [hiddenSaved, setHidden] = useState(() => load<boolean>(key, false));
  // The panel is the fold there: a stack someone hid above the composer still shows in it.
  const hidden = !inPanel && hiddenSaved;
  // A phone's dock is a shelf: a card starts shut on its head (the title and its count) and opens on a tap, so the
  // conversation keeps the screen. A desk has the height to open its groups, but its todos wait for a run to work:
  // the head's count says all a settled chat needs, and the transcript keeps the height.
  const phone = useMediaQuery("(max-width: 600px)");
  // A desk's pointer can hover, so its chip can wait out of sight and answer a hover; a finger's cannot, and its chip
  // keeps a row of its own (status-stack.css). The folded chip's idle fade is the desk's alone, too.
  const fine = useMediaQuery("(hover: hover) and (pointer: fine)");
  useEffect(() => setHidden(load<boolean>(key, false)), [key]);
  const queued = [...queue.steering.map((t, i) => ({ t, k: "Steer now", i })), ...queue.followUp.map((t, i) => ({ t, k: "Queue (follow-up)", i }))];
  const [editing, setEditing] = useState<{ k: string; i: number; original: string; draft: string } | null>(null);
  const [lost, setLost] = useState(false);
  // Where each queued row is, and which messages the user took out, so one that left because it ran
  // can glide from its row into the prompt it became (queue-glide.ts). Measured after every render:
  // the rows sit inside the stack card's Collapse, which mounts its content a frame after the queue
  // gains its first row, so a capture keyed on the texts alone would see an empty list and lose the spot.
  const queueList = useRef<HTMLUListElement>(null);
  const last = useRef<{ texts: string[]; spots: Map<string, Spot> }>({ texts: [], spots: new Map() });
  const taken = useRef(new Set<string>());
  const sources = useRef(new Map<string, { text: string; spot: Spot }>());
  const serial = useRef(0);
  const useDepartures = recentItems?.filter((entry): entry is Extract<ChatItem, { kind: "user" }> => entry.kind === "user") ?? [];
  const delivered = useRef(new Set<string>());
  useLayoutEffect(() => {
    const texts = queued.map((q) => q.t);
    const gone = ranFromQueue(last.current.texts, texts, taken.current);
    taken.current.clear();
    const rows = [...(queueList.current?.children ?? [])];
    const shown = new Map<string, Spot>();
    texts.forEach((text, i) => {
      const box = rows[i]?.getBoundingClientRect();
      if (box && !shown.has(text)) shown.set(text, { left: box.left, top: box.top });
    });
    for (const text of gone) {
      const spot = shown.get(text) ?? last.current.spots.get(text);
      if (spot) {
        if (sources.current.size >= 64) sources.current.delete(sources.current.keys().next().value!);
        sources.current.set(`queue-${serial.current++}`, { text, spot });
        if (delivered.current.size >= 64) delivered.current.delete(delivered.current.values().next().value!);
      }
    }
    for (const item of useDepartures) {
      if (!item.queueId || delivered.current.has(item.id)) continue;
      for (const [id, source] of sources.current) {
        if (source.text !== item.text) continue;
        sources.current.delete(id);
        delivered.current.add(item.id);
        announceLanding(item.queueId, source.spot);
        break;
      }
    }
    last.current = { texts, spots: shown.size > 0 || texts.length === 0 ? shown : last.current.spots };
  });
  /** The queue with this message changed (or, with null, removed), from the queue as it is now. */
  const change = async (k: string, i: number, original: string, next: string | null) => {
    const field = k === "Steer now" ? "steering" : "followUp";
    taken.current.add(original);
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
    if (await (onEditQueue?.({ ...queue, [field]: replaced }) ?? Promise.resolve(false))) setEditing(null);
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
  // The card grows in when something first arrives and shrinks away when the last thing goes, showing what it
  // last held while it shrinks. One already there when the chat opens is simply there.
  const lastCard = useRef<React.ReactNode>(null);
  const [shownAtMount] = useState(!empty);
  const [entered, setEntered] = useState(!empty);
  const [lingering, setLingering] = useState(!empty);
  useEffect(() => {
    if (!empty) {
      setLingering(true);
      const frame = requestAnimationFrame(() => setEntered(true));
      return () => cancelAnimationFrame(frame);
    }
    setEntered(false);
    const t = window.setTimeout(() => setLingering(false), STACK_SHRINK_MS);
    return () => window.clearTimeout(t);
  }, [empty]);
  // The folded dock's chip on a desk: a way back to the dock, not a row of the page. It shows first (a chip that
  // faded before it was ever seen is a chip nobody finds), fades a few idle seconds later, and comes back when the
  // pointer nears its place, on hover or focus, or when the count changes (the dock has something new to show).
  const chipRef = useRef<HTMLButtonElement>(null);
  const [peek, setPeek] = useState(true);
  // A count change firms the chip's face for the same moment the idle clock keeps it visible (GRO-56 Phase 3).
  // Cleared with the idle clock; hover/focus already firm the face through CSS, so this is only the extra signal.
  const [countPeek, setCountPeek] = useState(false);
  // Held while the pointer is on the chip or a keyboard is in it: the idle clock may pass, the chip stays.
  const held = useRef(false);
  const idle = useRef<number | undefined>(undefined);
  const showChip = useCallback(() => {
    setPeek(true);
    window.clearTimeout(idle.current);
    idle.current = window.setTimeout(() => {
      if (!held.current) {
        setPeek(false);
        setCountPeek(false);
      }
    }, CHIP_IDLE_MS);
  }, []);
  useEffect(() => {
    if (!hidden || !fine) {
      // Open (or on a finger, where the chip never fades): shown, and no clock running.
      setPeek(true);
      setCountPeek(false);
      window.clearTimeout(idle.current);
      return;
    }
    showChip();
    return () => window.clearTimeout(idle.current);
  }, [hidden, fine, showChip]);
  // The count is the dock's own news: a todo, a recap row, a finished job. A change is a reason to look again.
  // Firm the face only when the count itself changed, not when the dock is first folded or the effect remounts.
  const lastCount = useRef(count);
  useEffect(() => {
    const changed = lastCount.current !== count;
    lastCount.current = count;
    if (hidden && fine) {
      if (changed) setCountPeek(true);
      showChip();
    }
  }, [count, hidden, fine, showChip]);
  useEffect(() => {
    if (!hidden || !fine) return;
    let box: DOMRect | null = null;
    let readAt = 0;
    const nearChip = (e: PointerEvent) => {
      const chip = chipRef.current;
      if (!chip) return;
      // The chip sits still, so its box is read a few times a second rather than on every move of the pointer.
      const now = performance.now();
      if (!box || now - readAt > 200) {
        box = chip.getBoundingClientRect();
        readAt = now;
      }
      const dx = Math.max(box.left - e.clientX, 0, e.clientX - box.right);
      const dy = Math.max(box.top - e.clientY, 0, e.clientY - box.bottom);
      if (dx * dx + dy * dy <= CHIP_NEAR_PX * CHIP_NEAR_PX) showChip();
    };
    window.addEventListener("pointermove", nearChip, { passive: true });
    return () => window.removeEventListener("pointermove", nearChip);
  }, [hidden, fine, showChip]);
  const done = todos.filter((t) => /done|complete/.test(t.status)).length;
  // An evidence row opens its tool row or file in the transcript: a file path goes to the
  // viewer, anything else expands the turn's folds and scrolls to the row (the old recap's
  // behavior, kept). The turn may not be drawn yet — a long session draws its last 6 — so a
  // missing target just leaves the row where it is.
  const recallEvidence = (evidence: WorkEvidence) => {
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

  // The dock's one hide/show control. The same chip is the lone lane's and the folded dock's, so the dock always has
  // the same way back. The chevron points down while the dock is open and up while it is folded, where the words
  // beside it name what it does. It is the stack's own child, never the body's: a body that shuts transforms its
  // content, which would drag an absolutely placed chip with it (status-stack.css).
  const chip = (
    <button
      ref={chipRef}
      type="button"
      className="stack-chip"
      aria-expanded={!hidden}
      aria-label={hidden ? "Show status" : "Hide status"}
      title={hidden ? "Show status" : "Hide status"}
      onPointerEnter={() => {
        held.current = true;
        showChip();
      }}
      onPointerLeave={() => {
        held.current = false;
        showChip();
      }}
      onFocus={() => {
        held.current = true;
        showChip();
      }}
      onBlur={() => {
        held.current = false;
        showChip();
      }}
      onClick={() => {
        setHidden(!hidden);
        save(key, !hidden);
      }}
    >
      <span className="chip-face">
        <IconChevronDown size={12} className="fold-chevron chip-chevron" aria-hidden="true" />
        {hidden ? <span className="chip-label">Show status</span> : null}
        {hidden && count > 0 ? <span className="chip-count">{count}</span> : null}
      </span>
    </button>
  );

  const card = empty ? null : (
    <>
      <Collapse open={!hidden} unfurl>
        {top ? <div className="stack-top">{top}</div> : null}
        <div className="stack-body">
          {jobs ? (
            <div className="stack-row stack-jobs" role="status" aria-live="polite" data-testid="job-progress">
              <span className="stack-icon">{jobs.mode === "background" ? <IconAgents size={13} /> : <Spinner size={12} />}</span>
              <span className="stack-text">{jobLine(jobs).label}</span>
              <span className="stack-meta">{jobLine(jobs).meta}</span>
            </div>
          ) : null}
          {background.length > 0 ? (
            <Group title="Background" meta={runningJobs > 0 ? `${runningJobs} running` : "finished"} open={!phone}>
              <div className="job-list" data-testid="background-jobs">
                {background.map((job) => (
                  <JobCard key={job.id} job={job} />
                ))}
              </div>
            </Group>
          ) : null}
          {notice ? (
            <div className="stack-row stack-notice" role="status" data-testid="harness-status">
              <span className="stack-icon">
                <IconClock size={13} />
              </span>
              <span className="stack-text">{notice}</span>
            </div>
          ) : null}
          {lost ? (
            <div className="stack-row stack-notice" role="status">
              <span className="stack-text">That message ran before the edit was saved; the edit is in the composer.</span>
              <button type="button" className="icon-btn" aria-label="Dismiss" onClick={() => setLost(false)}>
                <IconX size={11} />
              </button>
            </div>
          ) : null}
          {queued.length > 0 ? (
            <ul ref={queueList} className="stack-queue" aria-label="Queued messages">
              {queued.map((q) => {
                const open = editing && editing.k === q.k && editing.i === q.i ? editing : null;
                return (
                  <li key={`${q.k}${q.i}`} className={`stack-row${open ? " is-editing" : ""}`} data-testid="queue-row">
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
          ) : null}
          {chain.length > 0 ? (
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
          ) : null}
          {recap ? (
            <Group title="Work recap" meta={recapCounts(recap.recap)} open={!phone && working} className="work-recap">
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
            </Group>
          ) : null}
          {showTasks ? (
            <Group title="Delegated" meta={tasksMeta(tasks) ?? undefined} open={!phone}>
              <DelegatedTasks tasks={tasks} chatId={chatId} workspaceId={workspaceId} harnessName={harnessName} onOpen={onOpenTask} onCancel={onCancelTask} />
            </Group>
          ) : null}
          {todos.length > 0 ? (
            <Group title="Todos" meta={`${done}/${todos.length}`} open={!phone && working}>
              <TodoTree todos={todos} working={working} jobs={jobsById} />
            </Group>
          ) : null}
        </div>
      </Collapse>
    </>
  );
  if (card) lastCard.current = card;
  if (empty && !lingering && !base && !top) return null;

  return (
    <div className={`status-stack${inPanel ? " is-in-panel" : ""}${empty ? " is-base-only" : ""}${hidden ? " is-hidden" : ""}${hidden && !peek ? " is-idle" : ""}${countPeek ? " is-count-peek" : ""}`} data-testid={empty ? undefined : "status-stack"}>
      {inPanel ? null : <div className="stack-chip-slot">{chip}</div>}
      {!empty || lingering ? (
        <Collapse open={!empty && (shownAtMount || entered)}>
          <div className="stack-panel">{card ?? lastCard.current}</div>
        </Collapse>
      ) : null}
      {/* The git row folds with the rest on the chip. */}
      {base || (empty && top) ? (
        <Collapse open={!hidden} unfurl>
          {empty && top ? <div className="stack-top">{top}</div> : null}
          {base}
        </Collapse>
      ) : null}
    </div>
  );
}

/** How long the stack's card takes to shrink away (Collapse's grow), before it leaves the page. */
const STACK_SHRINK_MS = 320;

/** How long the folded dock's chip stays in view on a desk before it fades, and how near the pointer must come to
 *  bring it back. Not a setting: the chip is a way back to the dock, not a thing to configure. */
const CHIP_IDLE_MS = 3000;
const CHIP_NEAR_PX = 28;
