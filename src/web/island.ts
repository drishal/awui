// The composer's status island, as rules without a page: which live thing it names, which one waits in the bubble
// beside it, and which changes earn a moment's peek. StatusIsland.tsx draws it; the Rune client follows the same order.
//
// One surface replaced a column of cards, so the island has to choose. The order is how much a thing needs the person:
// a question, then something stuck, then other agents at work, the plan, what waits to be sent, and last what is merely
// true (the last turn's changes, the branch). Everything it does not name is still one press away, in its sections.
import type { ChainStep, DelegatedTaskView, GitStatus, QueueState, SideChatSummary, TodoItem } from "../shared/protocol.js";
import type { ChatJob } from "./jobs.js";
import type { JobProgress } from "./job-progress.js";
import { recapCounts, type ComposeRecap } from "./work-recap.js";

export type IslandSection = "activity" | "queue" | "plan" | "recap" | "git" | "context";
export const SECTION_LABEL: Record<IslandSection, string> = { activity: "Activity", queue: "Queue", plan: "Plan", recap: "Recap", git: "Git", context: "Context" };

export type IslandMark = "ask" | "warn" | "busy" | "progress" | "done" | "failed" | "queue" | "recap" | "git" | "env" | "context" | "full" | "voice";

/** One thing the island can say, as its pill or as the bubble beside it. */
export interface IslandNote {
  /** Stable while it is the same thing: words that change under one id change in place, a new id crossfades. */
  id: string;
  /** The section a press opens. */
  section: IslandSection;
  mark: IslandMark;
  label: string;
  detail?: string;
  /** What the bubble says, where there is room for a word or two. */
  short: string;
  progress?: { done: number; total: number };
}

export interface IslandInput {
  /** A request waits for the person; its card, right below, is where it is answered. */
  asking: boolean;
  working: boolean;
  notice: string | null;
  /** A queued message ran while it was being edited. */
  lost: boolean;
  queue: QueueState;
  chain: readonly ChainStep[];
  chainPaused: string | null;
  jobs: JobProgress | null;
  background: readonly ChatJob[];
  tasks: readonly DelegatedTaskView[];
  todos: readonly TodoItem[];
  recap: ComposeRecap | null;
  git: Pick<GitStatus, "branch" | "head" | "files" | "more" | "counts" | "operation"> | null;
  /** direnv loads an environment here. */
  env: boolean;
  /** What the Active work panel would hold, where the island stands in for it (`status_place: composer`, "Live Island"); null elsewhere. */
  panel: IslandPanel | null;
}

export interface IslandPanel {
  /** Rows only the panel lists: agent runs, the parent chat, ended jobs, side chats, comparisons, second opinions, review comments. */
  more: number;
  sides: readonly Pick<SideChatSummary, "id" | "title" | "status" | "interrupted">[];
  /** The share of the context window in use, 0 to 100; null where the harness reports none. */
  percent: number | null;
}

/** Dictation while it lasts: the island turns into its face (VoiceFace.tsx), and what it said before waits in the bubble. */
export const VOICE_NOTE: IslandNote = { id: "voice", section: "activity", mark: "voice", label: "Dictating", short: "Dictating" };

/** From here on the context ring turns amber, and reaching it is news. */
export const CONTEXT_FULL = 80;
const contextShare = (input: IslandInput): number | null => (input.panel?.percent == null ? null : Math.round(input.panel.percent));

export const todoDone = (todo: TodoItem): boolean => /done|complete/.test(todo.status);
const todoActive = (todo: TodoItem): boolean => /progress|active|running/.test(todo.status);
const taskLive = (task: DelegatedTaskView): boolean => task.state !== "result_available";
const plural = (n: number, one: string, many = `${one}s`): string => `${n} ${n === 1 ? one : many}`;
const oneLine = (text: string): string => text.trim().split("\n")[0]!.slice(0, 160);

const sideLive = (input: IslandInput) => (input.panel?.sides ?? []).filter((side) => side.status === "running");

/** How many other agents and jobs are at work: subagents, delegated tasks, side chats, background commands. */
export function liveWorkers(input: IslandInput): { agents: number; jobs: number } {
  const inline = input.jobs?.mode === "inline" ? input.jobs.active : 0;
  const strip = input.jobs?.mode === "background" ? input.jobs.active : 0;
  return { agents: inline + input.tasks.filter(taskLive).length + sideLive(input).length, jobs: Math.max(strip, input.background.filter((job) => job.status === "running").length) };
}

/** Everything the island could say, the most pressing first. `seen` are the ended jobs and agents the person has opened it on: they keep their rows and are not named again. */
export function islandNotes(input: IslandInput, seen: ReadonlySet<string> = NONE): IslandNote[] {
  const notes: IslandNote[] = [];
  if (input.asking) notes.push({ id: "ask", section: "activity", mark: "ask", label: "Waiting for your answer", short: "Asking" });
  const childAsks = input.tasks.find((task) => taskLive(task) && task.asking);
  if (childAsks) notes.push({ id: `task-ask:${childAsks.id}`, section: "activity", mark: "ask", label: `${childAsks.title} needs an answer`, detail: oneLine(childAsks.asking ?? ""), short: "Asking" });
  const sideAsks = input.panel?.sides.find((side) => side.status === "needs_attention" && !side.interrupted);
  if (sideAsks) notes.push({ id: `side-ask:${sideAsks.id}`, section: "activity", mark: "ask", label: `${sideAsks.title || "Side chat"} needs you`, short: "Asking" });
  if (input.chainPaused && input.chain.length > 0) notes.push({ id: "paused", section: "queue", mark: "warn", label: "Next steps paused", detail: oneLine(input.chainPaused), short: "Paused" });
  if (input.lost) notes.push({ id: "lost", section: "activity", mark: "warn", label: "Your edit is in the composer", detail: "The message ran first", short: "Edit" });
  if (input.notice) notes.push({ id: "notice", section: "activity", mark: "warn", label: oneLine(input.notice), short: "Waiting" });
  // A run a restart cut has nothing to answer: below what does, above what only runs.
  const sideCut = input.panel?.sides.find((side) => side.interrupted);
  if (sideCut) notes.push({ id: `side-cut:${sideCut.id}`, section: "activity", mark: "warn", label: oneLine(sideCut.title) || "Side chat", detail: "Stopped when awui restarted", short: "Stopped" });
  const { agents, jobs } = liveWorkers(input);
  if (agents + jobs > 0) {
    const words = [agents > 0 ? plural(agents, "agent") : "", jobs > 0 ? plural(jobs, "job") : ""].filter(Boolean).join(", ");
    // A lone worker is named; a crowd is counted.
    const only = agents + jobs === 1 ? (input.tasks.find(taskLive)?.title ?? (sideLive(input)[0] ? sideLive(input)[0]!.title || "Side chat" : undefined) ?? input.background.find((job) => job.status === "running")?.label) : undefined;
    notes.push({ id: "workers", section: "activity", mark: "busy", label: only ? oneLine(only) : `${words} running`, ...(only ? { detail: agents > 0 ? "Agent running" : "Job running" } : {}), short: words });
  }
  const done = input.todos.filter(todoDone).length;
  const total = input.todos.length;
  const open = done < total;
  const plan: IslandNote | null =
    total > 0
      ? {
          id: "plan",
          section: "plan",
          mark: open ? "progress" : "done",
          label: open ? oneLine((input.todos.find(todoActive) ?? input.todos.find((todo) => !todoDone(todo)))!.text) : "Plan finished",
          detail: `${done}/${total}`,
          short: `${done}/${total}`,
          progress: { done, total },
        }
      : null;
  if (plan && open) {
    // The plan is what the person asked for; its helpers wait in the bubble, unless one of them needs something.
    const at = notes.findIndex((note) => note.id === "workers");
    if (at >= 0 && input.working) notes.splice(at, 0, plan);
    else notes.push(plan);
  }
  const waiting = [...input.queue.steering, ...input.queue.followUp];
  const held = waiting.length + input.chain.length;
  if (held > 0) {
    const first = waiting[0] ?? chainWords(input.chain[0]!);
    notes.push({ id: "queue", section: "queue", mark: "queue", label: held === 1 ? "Up next" : `${held} up next`, detail: oneLine(first), short: `${held} queued` });
  }
  if (input.recap) {
    const failed = input.recap.recap.issues.length > 0 || input.recap.recap.tests.some((test) => test.failed);
    notes.push({ id: "recap", section: "recap", mark: failed ? "failed" : "recap", label: "Last turn", detail: recapCounts(input.recap.recap), short: "Recap" });
  }
  if (plan && !open) notes.push(plan);
  if (agents + jobs === 0) {
    const ended = endedNote(input, seen);
    if (ended) notes.push(ended);
  }
  if (input.git) notes.push(gitNote(input.git));
  if (input.panel) {
    const share = contextShare(input);
    notes.push({
      id: "context",
      section: "context",
      mark: share !== null && share >= CONTEXT_FULL ? "full" : "context",
      label: "Context",
      detail: share === null ? "Usage not reported" : `${share}% used`,
      short: share === null ? "Context" : `${share}%`,
      progress: { done: share ?? 0, total: 100 },
    });
  }
  // A branch carries its environment as a mark in its own words (StatusStack); without one, direnv says it here.
  if (input.env && !input.git) notes.push({ id: "env", section: "git", mark: "env", label: "direnv", detail: "Environment loaded", short: "direnv" });
  return notes;
}

const NONE: ReadonlySet<string> = new Set();

/** What is over and still listed. */
export const endedIds = (input: IslandInput): string[] => [...input.tasks.filter((task) => !taskLive(task)), ...input.background.filter((job) => job.status !== "running")].map((one) => one.id);

/** Work that is over still has its rows (an answer to open, an output to read), so something has to lead to them until they were looked at. */
function endedNote(input: IslandInput, seen: ReadonlySet<string>): IslandNote | null {
  const over = [
    ...input.tasks.filter((task) => !seen.has(task.id)).map((task) => ({ what: "Agent", label: task.title, how: task.outcome === "done" || task.outcome === "failed" ? task.outcome : "stopped" })),
    ...input.background.filter((job) => !seen.has(job.id)).map((job) => ({ what: "Job", label: job.label, how: job.status === "done" || job.status === "failed" ? job.status : "stopped" })),
  ];
  if (over.length === 0) return null;
  const failed = over.filter((one) => one.how === "failed").length;
  const stopped = over.filter((one) => one.how === "stopped").length;
  const count = (what: string) => over.filter((one) => one.what === what).length;
  const words = [count("Agent") > 0 ? plural(count("Agent"), "agent") : "", count("Job") > 0 ? plural(count("Job"), "job") : ""].filter(Boolean).join(", ");
  const only = over.length === 1 ? over[0]! : null;
  return {
    id: "ended",
    section: "activity",
    mark: failed > 0 ? "failed" : stopped > 0 ? "warn" : "done",
    label: only ? oneLine(only.label) : `${words} finished`,
    ...(only ? { detail: `${only.what} ${only.how === "done" ? "finished" : only.how}` } : failed > 0 ? { detail: `${failed} failed` } : stopped > 0 ? { detail: `${stopped} stopped` } : {}),
    short: failed > 0 ? "Failed" : stopped > 0 ? "Stopped" : "Done",
  };
}

function chainWords(step: ChainStep): string {
  return step.kind === "send" ? step.text : `Hand off${step.prompt?.trim() ? `: ${step.prompt}` : ""}`;
}

function gitNote(git: NonNullable<IslandInput["git"]>): IslandNote {
  const files = git.files.length + git.more;
  const branch = git.branch ?? git.head ?? "No commits";
  const state = git.counts.conflicts > 0 ? plural(git.counts.conflicts, "conflict") : git.operation ? `${git.operation} under way` : files > 0 ? `${plural(files, "file")} changed` : "clean";
  return { id: "git", section: "git", mark: "git", label: branch, detail: state, short: git.counts.conflicts > 0 ? state : files > 0 ? String(files) : "" };
}

/** What the bubble holds: the branch when nothing else waits, so git is always one press away; never the pill's own section twice. */
export function islandBubble(notes: readonly IslandNote[]): IslandNote | null {
  const main = notes[0];
  if (!main) return null;
  // Dictation opens nothing, and a question's press goes to its card, so its own section is only reached from here. The composer's own ring already
  // says how full the context is, so its note waits here only once that is worth saying twice.
  return notes.slice(1).find((note) => note.mark !== "context" && (note.section !== main.section || main.id === "ask" || main.id === "voice")) ?? null;
}

/** The sections that hold something, in their one order. */
export function islandSections(input: IslandInput): IslandSection[] {
  const has: Record<IslandSection, boolean> = {
    activity: input.jobs !== null || input.background.length > 0 || input.tasks.length > 0 || input.notice !== null || input.lost || (input.panel?.more ?? 0) > 0,
    queue: input.queue.steering.length + input.queue.followUp.length + input.chain.length > 0,
    plan: input.todos.length > 0,
    recap: input.recap !== null,
    git: input.git !== null || input.env,
    context: input.panel !== null,
  };
  return (Object.keys(SECTION_LABEL) as IslandSection[]).filter((section) => has[section]);
}

/** A change worth a moment: `urgent` ones ignore the quiet after a run of peeks. */
export interface IslandEvent extends IslandNote {
  urgent?: boolean;
}

/** What just changed between two readings of one chat, the most pressing first; null when nothing is news. */
export function islandEvent(before: IslandInput, now: IslandInput): IslandEvent | null {
  const failedJobs = settledSince(before.background, now.background, (job) => job.status !== "running").filter((job) => job.status === "failed");
  const endedTasks = settledSince(before.tasks, now.tasks, (task) => !taskLive(task));
  const failedTasks = endedTasks.filter((task) => task.outcome === "failed");
  const failed = [...failedTasks.map((task) => task.title), ...failedJobs.map((job) => job.label)];
  if (failed.length > 0) return { id: `failed:${failed.join("|")}`, section: "activity", mark: "failed", label: failed.length === 1 ? "Failed" : `${failed.length} failed`, detail: oneLine(failed[0]!), short: "Failed", urgent: true };
  const finished = [
    ...endedTasks.filter((task) => task.outcome === "done").map((task) => task.title),
    ...settledSince(before.background, now.background, (job) => job.status !== "running").filter((job) => job.status === "done").map((job) => job.label),
  ];
  if (finished.length > 0) return { id: `finished:${finished.join("|")}`, section: "activity", mark: "done", label: finished.length === 1 ? "Finished" : `${finished.length} finished`, detail: oneLine(finished[0]!), short: "Done" };
  const waitingBefore = [...before.queue.steering, ...before.queue.followUp];
  const waitingNow = [...now.queue.steering, ...now.queue.followUp];
  if (waitingNow.length > waitingBefore.length) {
    const added = waitingNow.find((text) => !waitingBefore.includes(text)) ?? waitingNow.at(-1)!;
    return { id: `queued:${waitingNow.length}:${added.slice(0, 40)}`, section: "queue", mark: "queue", label: now.queue.steering.includes(added) ? "Steering" : "Queued", detail: oneLine(added), short: "Queued" };
  }
  // The same plan with one more step done. A plan replaced by another says nothing about a step.
  if (before.todos.length > 0 && now.todos.length === before.todos.length) {
    const step = now.todos.findLast((todo, i) => todoDone(todo) && before.todos[i]!.text === todo.text && !todoDone(before.todos[i]!));
    if (step) {
      const done = now.todos.filter(todoDone).length;
      return { id: `step:${done}:${step.text}`, section: "plan", mark: "done", label: oneLine(step.text), detail: `${done}/${now.todos.length}`, short: `${done}/${now.todos.length}` };
    }
  }
  const [was, share] = [contextShare(before), contextShare(now)];
  if (was !== null && share !== null && was < CONTEXT_FULL && share >= CONTEXT_FULL) {
    return { id: "context-full", section: "context", mark: "full", label: "Context is filling up", detail: `${share}% used`, short: `${share}%`, progress: { done: share, total: 100 } };
  }
  return null;
}

/** The entries of `now` that have ended and had not when last seen. One never seen running is history, not news. */
function settledSince<T extends { id: string }>(before: readonly T[], now: readonly T[], ended: (one: T) => boolean): T[] {
  const live = new Set(before.filter((one) => !ended(one)).map((one) => one.id));
  return now.filter((one) => live.has(one.id) && ended(one));
}

/** How long one peek stays; changes this close together are one; a run of peeks ends here, and then it is quiet. */
export const PEEK_MS = 2800;
export const COALESCE_MS = 180;
export const PEEK_RUN_MS = 5000;
export const PEEK_QUIET_MS = 3000;

export interface PeekClock {
  /** When the run of peeks now showing began, or null when none is. */
  since: number | null;
  until: number;
  quietUntil: number;
}
export const NO_PEEK: PeekClock = { since: null, until: 0, quietUntil: 0 };

/** The clock after an event asks to show at `now`, or null when it has to be let go: a busy run must not turn the island into a ticker. */
export function peekAt(clock: PeekClock, now: number, urgent = false): PeekClock | null {
  if (!urgent && now < clock.quietUntil) return null;
  const since = clock.since !== null && now < clock.until ? clock.since : now;
  if (urgent) return { since: now, until: now + PEEK_MS, quietUntil: now + PEEK_MS };
  const until = Math.min(now + PEEK_MS, since + PEEK_RUN_MS);
  if (until <= now) return null;
  return { since, until, quietUntil: until >= since + PEEK_RUN_MS ? until + PEEK_QUIET_MS : 0 };
}
