// Pure selectors for the right panel: the harness snapshot and current records decide what exists.
import type { ChatSnapshot, ContextUsage, DelegatedTaskView, GitStatus, InteractionKind, RaceSummary, ReviewThread, SecondOpinion, SideChatStatus, SideChatSummary } from "../shared/protocol.js";
import { buildTurns, turnOfTool, type Turn } from "./turns.js";

export type ContextSectionId = "chapters" | "agents" | "tasks" | "jobs" | "sideChats" | "questions" | "races" | "opinions" | "review" | "memory";

const SECTION_IDS = ["chapters", "agents", "tasks", "jobs", "sideChats", "questions", "races", "opinions", "review", "memory"] as const;
export function validatedFolds(raw: Partial<Record<ContextSectionId, boolean>>): Partial<Record<ContextSectionId, boolean>> {
  const out: Partial<Record<ContextSectionId, boolean>> = {};
  for (const id of SECTION_IDS) {
    if (typeof raw[id] === "boolean") out[id] = raw[id];
  }
  return out;
}
export type RunSummary = { key: string; toolId: string; id: string; label: string; agent: string; status: "pending" | "running" | "done" | "failed" | "stopped"; activity?: string | undefined };


export interface JobSummary { key: string; toolId: string; id: string; kind: "shell" | "task"; label: string; status: "running" | "done" | "failed" | "stopped"; detail?: string | undefined; }

export function runEntries(items: ChatSnapshot["items"]): RunSummary[] {
  const byKey = new Map<string, RunSummary>();
  // One job can be renamed on a later wait tool call. Keep the latest while preserving the first meaningful failure.
  for (const item of items) {
    if (item.kind !== "tool" || !item.subagents?.runs) continue;
    for (const run of item.subagents.runs) {
      const key = run.ref ?? run.id;
      const previous = byKey.get(key);
      if (previous && previous.status === run.status && previous.label === run.task) continue;
      byKey.set(key, { key, toolId: item.id, id: run.id, label: run.task, agent: run.agent, status: run.status, activity: run.activity?.[0], ...(run.error ? { failed: true } : {}) });
    }
  }
  return [...byKey.values()];
}

export function jobEntries(items: ChatSnapshot["items"]): JobSummary[] {
  const out = new Map<string, JobSummary>();
  for (const item of items) {
    if (item.kind !== "tool" || !item.jobs) continue;
    for (const job of item.jobs) {
      const key = `${item.id}/${job.id}`;
      if (out.has(key) && out.get(key)?.status === job.status) continue;
      out.set(key, { key, toolId: item.id, id: job.id, kind: job.kind, label: job.title || job.label, status: job.status, detail: job.output?.split("\n", 1)[0] });
    }
  }
  return [...out.values()];
}

/**
 * Whether a row's call is in the chat's latest turn. A failed background job outlives the call that started
 * it and can fail after the turn settled, so it is attention only while that call is the newest work: an old
 * failed job must not keep a dot for the life of the chat.
 */
export function jobInLatestTurn(job: JobSummary, turns: readonly Turn[]): boolean {
  const list = turns as Turn[];
  return list.length > 0 && turnOfTool(list, job.toolId) === list.length - 1;
}

/** The turns a chat's items make, for a caller that needs to place a row's call (the job rule above). */
export const turnsOfItems = (items: ChatSnapshot["items"]): Turn[] => buildTurns(items, "idle");

export function taskAttention(tasks: DelegatedTaskView[]): number {
  return tasks.filter((task) => task.state !== "result_available").length;
}

export function raceCount(races: RaceSummary[] | null, workspaceId: string): number {
  return (races ?? []).filter((race) => race.workspaceId === workspaceId && !race.winnerChatId).length;
}

/** How a row's status reads: its tone picks the dot's colour, its word says the same thing in text. */
export type StatusTone = "working" | "waiting" | "done" | "failed" | "quiet";
export interface StatusReadout {
  tone: StatusTone;
  word: string;
}

export function runReadout(status: RunSummary["status"]): StatusReadout {
  switch (status) {
    case "pending":
      return { tone: "waiting", word: "Queued" };
    case "running":
      return { tone: "working", word: "Working" };
    case "done":
      return { tone: "done", word: "Done" };
    case "failed":
      return { tone: "failed", word: "Failed" };
    case "stopped":
      return { tone: "quiet", word: "Stopped" };
  }
}

/** A side chat's status in words: the same four words its row and its pane use. */
export function sideChatReadout(status: SideChatStatus): StatusReadout {
  switch (status) {
    case "running":
      return { tone: "working", word: "Running" };
    case "done":
      return { tone: "done", word: "Done" };
    case "error":
      return { tone: "failed", word: "Error" };
    case "needs_attention":
      return { tone: "waiting", word: "Needs attention" };
  }
}

/**
 * What the Active work panel holds beyond what the status island already shows (island.ts): delegated tasks, questions
 * and the jobs in `shown` have rows of their own there. Null when the island does not stand in for the panel.
 */
export function islandPanel(chat: Pick<ChatSnapshot, "items" | "lineage" | "sideChats" | "workspace" | "context">, work: { races: RaceSummary[] | null; opinions: SecondOpinion[] | null; threads: ReviewThread[] | null }, shown: ReadonlySet<string>): { more: number; sides: SideChatSummary[]; percent: number | null } {
  const sides = chat.sideChats ?? [];
  const more = runEntries(chat.items).length + (chat.lineage ? 1 : 0) + endedJobs(chat.items, shown).length + sides.length
    + (work.races ?? []).filter((race) => race.workspaceId === chat.workspace.id).length + (work.opinions?.length ?? 0) + (work.threads?.length ?? 0);
  return { more, sides, percent: chat.context?.percent ?? null };
}

/** The jobs the island has no row for: over, and no longer among those it still shows. */
export const endedJobs = (items: ChatSnapshot["items"], shown: ReadonlySet<string>): JobSummary[] => jobEntries(items).filter((job) => job.status !== "running" && !shown.has(job.id));

/** Whether a side chat's row wants the person: a run in progress or one waiting on them. */
export const sideChatWantsAttention = (side: SideChatSummary): boolean => side.status === "running" || side.status === "needs_attention";

/** The harness a side chat runs on: the part of its namespaced session id before the first ":" (an ACP or native id carries colons of its own after it). */
export function sideChatHarnessId(side: Pick<SideChatSummary, "sessionId">): string | null {
  const id = side.sessionId;
  if (id === null) return null;
  const at = id.indexOf(":");
  return at > 0 ? id.slice(0, at) : null;
}

/**
 * A side chat row's small print. A side chat on another harness than its parent's says which one, since the
 * answer came from somewhere else; one on the parent's own harness does not, as the rail's row never did.
 */
export function sideChatMeta(side: SideChatSummary, parentHarnessId: string, harnessName: (id: string) => string): string {
  const own = sideChatHarnessId(side);
  if (side.interrupted) return "Stopped when awui restarted.";
  // With no parent harness to compare against (an older snapshot, a fixture) nothing can be "another" one.
  const other = own !== null && parentHarnessId !== "" && own !== parentHarnessId ? `${harnessName(own)} · ` : "";
  return `${other}${side.readOnly ? "Read-only" : "Prompt-only"}`;
}

/** The header's one summary badge: questions first, then active work, then hidden status news. */
export interface ContextSummary {
  requests: number;
  work: number;
  status: number;
  priority: "requests" | "work" | "status" | null;
  count: number;
  name: string;
  description: string;
}

/** One badge never combines questions with active work; the description exposes every displaced count. */
export function contextSummary(chat: Pick<ChatSnapshot, "items" | "pending" | "delegated" | "sideChats">, hiddenStatus: number): ContextSummary {
  const requests = chat.pending.length;
  const work = taskAttention(chat.delegated ?? [])
    + runEntries(chat.items).filter((run) => run.status === "running" || run.status === "pending").length
    + jobEntries(chat.items).filter((job) => job.status === "running").length
    + (chat.sideChats ?? []).filter(sideChatWantsAttention).length;
  const status = hiddenStatus;
  const priority = requests > 0 ? "requests" : work > 0 ? "work" : status > 0 ? "status" : null;
  const count = requests > 0 ? requests : work > 0 ? work : status;
  const name = requests > 0
    ? countWords(requests, "request") + " awaiting your answer"
    : work > 0 ? `${work} active`
      : status > 0 ? `${status} in status`
        : "";
  const descriptions = [
    requests > 0 ? countWords(requests, "request") + " awaiting your answer" : null,
    work > 0 ? `${countWords(work, "active work item")}` : null,
    status > 0 ? `${countWords(status, "hidden status item")}` : null,
  ].filter((line): line is string => line !== null);
  return { requests, work, status, priority, count, name, description: descriptions.join("; ") };
}

/** The header's compact badge, with every exact count retained in its name and description. */
export function summaryBadge(count: number): string { return count > 9 ? "9+" : String(count); }

/** One usage target for the composer and the header fallback. Its null percentage has no pie. */
export function usageAction(context: Pick<ContextUsage, "percent" | "window"> | null): { label: string; percent: number | null } | null {
  if (!context) return null;
  const hasFigure = context.percent !== null && context.percent >= 0.5;
  return { label: !hasFigure ? "Open context and model usage" : `Context used: ${Math.round(context.percent ?? 0)}% of ${tokenCount(context.window)}`, percent: hasFigure ? context.percent : null };
}

/** Plural words that a control exposes, without turning display counts into their accessible names. */
export function countWords(count: number, singular: string, plural = `${singular}s`): string { return `${count} ${count === 1 ? singular : plural}`; }

export function jobReadout(status: JobSummary["status"]): StatusReadout {
  switch (status) {
    case "running":
      return { tone: "working", word: "Working" };
    case "done":
      return { tone: "done", word: "Done" };
    case "failed":
      return { tone: "failed", word: "Failed" };
    case "stopped":
      return { tone: "quiet", word: "Stopped" };
  }
}

/**
 * A delegated task's one status word. "Result available" is the protocol's state, not a
 * person's: the outcome says whether that result is a finished job or a failure.
 */
export function taskReadout(task: Pick<DelegatedTaskView, "state" | "outcome">): StatusReadout {
  switch (task.state) {
    case "working":
      return { tone: "working", word: "Working" };
    case "waiting_for_user":
      return { tone: "waiting", word: "Waiting for you" };
    case "waiting_for_children":
      return { tone: "waiting", word: "Waiting" };
    case "result_available":
      switch (task.outcome) {
        case "failed":
          return { tone: "failed", word: "Failed" };
        case "cancelled":
          return { tone: "quiet", word: "Cancelled" };
        case "interrupted":
          return { tone: "quiet", word: "Interrupted" };
        default:
          return { tone: "done", word: "Done" };
      }
  }
}

/** The project line the panel's summary card draws: the branch, the files it would show in review, and any operation under way. */
export interface GitSummary {
  branch: string;
  files: number;
  operation: GitStatus["operation"];
  /** Lines against HEAD, as the diff badges draw them. */
  added: number;
  removed: number;
}

export function gitSummary(status: GitStatus | null): GitSummary | null {
  if (!status) return null;
  return {
    branch: status.branch ?? `detached at ${status.head ?? "?"}`,
    files: status.files.length + status.more,
    operation: status.operation,
    added: status.added,
    removed: status.removed,
  };
}

/** A token count as the panel writes it: 840 stays "840", 8 400 becomes "8.4k", never a raw six-digit figure. */
export function tokenCount(value: number | null): string {
  if (value === null) return "unknown";
  if (value < 1000) return String(value);
  if (value < 10_000) return `${(value / 1000).toFixed(1)}k`;
  if (value < 1_000_000) return `${Math.round(value / 1000)}k`;
  return `${(value / 1_000_000).toFixed(1)}M`;
}

/** The words a rail card's heading uses, so both terminal clients and the browser name a group the same way. */
export const CONTEXT_LABELS: Record<ContextSectionId, string> = {
  chapters: "Chapters",
  agents: "Agents and lineage",
  tasks: "Delegated work",
  jobs: "Background jobs",
  sideChats: "Side chats",
  questions: "Questions and permissions",
  races: "Comparisons and races",
  opinions: "Second opinions",
  review: "Review comments",
  memory: "Context and usage",
};

/** How a pending request reads under its title: an approval asks for a yes, the rest ask for words. */
const REQUEST_NOUN: Record<InteractionKind, string> = { confirm: "Approval", select: "Choice", input: "Question", editor: "Editor", form: "Form" };

/**
 * Where a rail row goes when it is opened. The clients draw their own screens, so the row
 * names the thing (a chat, a call, a comment) and each client maps it to the screen it has.
 */
export type ContextTarget =
  | { kind: "chat"; chatId: string }
  /** A side chat, opened through its parent's own route by this durable id. */
  | { kind: "side"; sideId: string }
  | { kind: "tool"; toolId: string }
  | { kind: "review"; threadId: string }
  | { kind: "race"; raceId: string }
  | { kind: "usage" }
  | { kind: "questions" };

/** One row of a rail card: a title, the small print under it, its status word, and its target. */
export interface ContextCardRow {
  key: string;
  title: string;
  meta: string;
  status: StatusReadout;
  target: ContextTarget;
  /** A third line for a caveat that would otherwise be a paragraph (rare on purpose). */
  note?: string;
  /** The delegated task this row is about, when the client can open its review from here. */
  taskId?: string;
}

/** One card of the rail: a group of rows with the count its heading carries. */
export interface ContextCard {
  id: ContextSectionId;
  label: string;
  count: number;
  /** A dot beside the heading when something inside wants attention. */
  attention: "accent" | "warn" | false;
  rows: ContextCardRow[];
}

export interface ContextCardsInput {
  /** `harnessId` names the parent's harness, for a side chat row that runs on another one; the fixtures that
   *  predate side chats on other harnesses leave it out. */
  chat: Pick<ChatSnapshot, "items" | "pending" | "delegated" | "lineage" | "workspace" | "context" | "sideChats"> & { harnessId?: string };
  /** The project's comparisons as `/api/races` answered, or null before the read comes back. */
  races: RaceSummary[] | null;
  opinions: SecondOpinion[] | null;
  threads: ReviewThread[] | null;
}

/** Rows a card draws before it leaves the rest to its own screen (the transcript's tool call, the review). */
const CARD_ROWS = 8;

/**
 * The rail as groups of rows, for a client that draws cards instead of the browser's sections:
 * the same snapshot, records, and words as ContextPanel.tsx, and nothing of its own. A group
 * with nothing in it is left out; only the context card always stands, as it does in the browser.
 */
export function contextCards(input: ContextCardsInput): ContextCard[] {
  const chat = input.chat;
  const cards: ContextCard[] = [];
  const runs = runEntries(chat.items);
  const jobs = jobEntries(chat.items);
  // Only a failed job in the latest turn is attention; the turns are built for that read alone.
  const jobTurns = jobs.some((job) => job.status === "failed") ? turnsOfItems(chat.items) : [];
  const tasks = chat.delegated ?? [];
  const inWorkspace = (input.races ?? []).filter((race) => race.workspaceId === chat.workspace.id);

  const agents: ContextCardRow[] = [];
  if (chat.lineage) {
    agents.push({
      key: `lineage:${chat.lineage.taskId}`,
      title: `Delegated from ${chat.lineage.parentTitle ?? "another chat"}`,
      meta: `Depth ${chat.lineage.depth}`,
      status: { tone: "quiet", word: "Parent" },
      target: { kind: "chat", chatId: chat.lineage.parentChatId },
    });
  }
  for (const run of runs.slice(-CARD_ROWS)) {
    agents.push({
      key: `run:${run.key}`,
      title: run.label || run.agent,
      meta: `Agent · ${run.agent}${run.activity ? ` · ${run.activity}` : ""}`,
      status: runReadout(run.status),
      target: { kind: "tool", toolId: run.toolId },
    });
  }
  if (agents.length > 0) cards.push({ id: "agents", label: CONTEXT_LABELS.agents, count: agents.length, attention: false, rows: agents });

  if (tasks.length > 0) {
    cards.push({
      id: "tasks",
      label: CONTEXT_LABELS.tasks,
      count: tasks.length,
      attention: taskAttention(tasks) > 0 ? "accent" : false,
      // A worker with a review waiting is a row that opens that review; a running one can be cancelled there.
      rows: tasks.map((task) => ({
        key: `task:${task.id}`,
        title: task.title || task.id,
        meta: `Agent · ${task.harnessId ?? "delegated"}`,
        status: taskReadout(task),
        target: task.childChatId ? { kind: "chat", chatId: task.childChatId } : { kind: "tool", toolId: task.id },
        ...(task.reviewable && task.state === "result_available" ? { note: "Finished in its own checkout: its review applies or keeps the patch." } : {}),
        taskId: task.id,
      })),
    });
  }

  if (jobs.length > 0) {
    cards.push({
      id: "jobs",
      label: CONTEXT_LABELS.jobs,
      count: jobs.length,
      attention: jobs.some((job) => job.status === "failed" && jobInLatestTurn(job, jobTurns)) ? "accent" : false,
      rows: jobs.slice(-CARD_ROWS).map((job) => ({
        key: `job:${job.key}`,
        title: job.label,
        meta: job.kind === "shell" ? "Shell job" : "Task job",
        status: jobReadout(job.status),
        target: { kind: "tool", toolId: job.toolId },
      })),
    });
  }

  const sides = chat.sideChats ?? [];
  if (sides.length > 0) {
    cards.push({
      id: "sideChats",
      label: CONTEXT_LABELS.sideChats,
      count: sides.length,
      attention: sides.some(sideChatWantsAttention) ? "accent" : false,
      rows: sides.slice(0, CARD_ROWS).map((side) => {
        const readout = sideChatReadout(side.status);
        return {
          key: `side:${side.id}`,
          title: side.title || "Side chat",
          meta: sideChatMeta(side, chat.harnessId ?? "", (id) => id),
          status: readout,
          target: { kind: "side", sideId: side.id },
        };
      }),
    });
  }

  if (chat.pending.length > 0) {
    cards.push({
      id: "questions",
      label: CONTEXT_LABELS.questions,
      count: chat.pending.length,
      attention: "accent",
      rows: chat.pending.map((request) => ({
        key: `request:${request.id}`,
        title: request.title,
        meta: REQUEST_NOUN[request.kind],
        status: { tone: "waiting", word: "Needs you" },
        target: { kind: "questions" },
      })),
    });
  }

  if (inWorkspace.length > 0) {
    cards.push({
      id: "races",
      label: CONTEXT_LABELS.races,
      count: inWorkspace.length,
      attention: false,
      rows: inWorkspace.slice(0, CARD_ROWS).map((race) => ({
        key: `race:${race.id}`,
        title: race.prompt || "Comparison",
        meta: `${race.members.length} ${race.members.length === 1 ? "chat" : "chats"}`,
        status: race.winnerChatId
          ? { tone: "done", word: "Chosen" }
          : race.members.some((member) => member.status === "running")
            ? { tone: "working", word: "Working" }
            : { tone: "waiting", word: "Awaiting review" },
        target: { kind: "race", raceId: race.id },
      })),
    });
  }

  const opinions = input.opinions ?? [];
  if (opinions.length > 0) {
    cards.push({
      id: "opinions",
      label: CONTEXT_LABELS.opinions,
      count: opinions.length,
      attention: false,
      rows: opinions.map((opinion) => ({
        key: `opinion:${opinion.id}`,
        title: opinion.ask || `Second opinion from turn ${opinion.turn}`,
        meta: `Asked ${opinion.to}`,
        status: { tone: opinion.report ? "done" : "working", word: opinion.report ? "Replied" : "Working" },
        // The opinion runs in an ordinary chat of this project: that chat holds the reply.
        target: { kind: "chat", chatId: opinion.chatId },
      })),
    });
  }

  const threads = input.threads ?? [];
  if (threads.length > 0) {
    cards.push({
      id: "review",
      label: CONTEXT_LABELS.review,
      count: threads.length,
      attention: false,
      rows: threads.slice(0, 12).map((thread) => ({
        key: `thread:${thread.id}`,
        title: `${thread.anchor.path}:${thread.anchor.line ?? "?"}`,
        meta: thread.notes[0]?.text ?? "Comment thread",
        status: { tone: thread.status === "open" ? "waiting" : "quiet", word: thread.status === "open" ? "Open" : "Resolved" },
        target: { kind: "review", threadId: thread.id },
      })),
    });
  }

  const context = chat.context ?? null;
  cards.push({
    id: "memory",
    label: CONTEXT_LABELS.memory,
    count: 0,
    attention: context?.percent != null && context.percent >= 80 ? "warn" : false,
    rows: [
      {
        key: "usage",
        title: "Context used",
        meta: context ? `${tokenCount(context.tokens)} of ${tokenCount(context.window)} tokens` : "This harness has not reported a context window",
        status: { tone: "quiet", word: context?.percent == null ? "—" : `${Math.round(context.percent)}%` },
        target: { kind: "usage" },
      },
    ],
  });
  return cards;
}

/** How a project line reads: the branch, any operation under way, and the files it would show. */
export function gitSummaryLine(status: GitStatus | null): string | null {
  const summary = gitSummary(status);
  if (!summary) return null;
  const files = summary.files === 0 ? "clean" : `${summary.files} ${summary.files === 1 ? "file" : "files"} +${summary.added} −${summary.removed}`;
  const operation = summary.operation ? ` · ${summary.operation} in progress` : "";
  return `${summary.branch}${operation} · ${files}`;
}
