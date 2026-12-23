// The work running beside the answer, as Tern's own tray: one card per subagent, delegated worker, and background job of
// the turn in hand, joined to the composer's top edge. We send the cards and their words; Tern lays them out, scrolls and
// folds them (once nothing runs they shrink to dots over the composer) and moves the keyboard through them (← ← in an
// empty composer). Only a terminal that announced the `tray` feature draws one: elsewhere the transcript's rows say it all.
import { span, ui, type Json, type Node } from "@stencil-hq/tern";
import type { ChatItem, DelegatedTaskView, SubagentRun } from "../shared/protocol.js";
import { isBusy } from "../web/session-groups.js";
import { chatJobs, jobElapsed, jobStart, STALE_AFTER_MS, type ChatJob } from "../web/jobs.js";
import { metaText, taskLine } from "../web/delegated-tasks.js";
import { tokens } from "../atui/format.js";
import type { ChatState } from "../web/chat-state.js";

export type TrayStatus = "failed" | "queued" | "running" | "done" | "stopped";

/** What opening a card shows: a worker's review, or the call that started the work. */
export type TrayTarget = { kind: "task"; taskId: string } | { kind: "tool"; toolId: string };

export interface TrayCard {
  /** The id its events carry, unique in the tray. */
  ref: string;
  item: "agent" | "job";
  name: string;
  status: TrayStatus;
  /** What it is doing, or how it ended: one line. */
  line: string;
  /** Why it failed, shown in place of the line. */
  why?: string;
  /** When it began (epoch ms), while it runs, when that is known. */
  startedAt?: number;
  /** How long it ran, once it ended, when that is known. */
  took?: number;
  tools?: number;
  model?: string;
  stats?: string;
  target: TrayTarget;
}

/** The most cards sent: a fan-out of hundreds is read in the transcript, not here. */
const MOST = 24;
/** The order Tern asks for: what needs a look first. */
const ORDER: Record<TrayStatus, number> = { failed: 0, running: 1, queued: 1, done: 2, stopped: 3 };

/** The first line with words in it (an answer in JSON opens with a bare brace), without Markdown's marks. */
const oneLine = (text: string | undefined, most = 160): string => {
  const line = (text ?? "").split("\n").find((l) => /[\p{L}\p{N}]/u.test(l) && !l.trim().startsWith("```"))?.replace(/^[\s#>]+|\*\*|`/g, "").replace(/\s+/g, " ").trim() ?? "";
  return line.length > most ? `${line.slice(0, most - 1)}…` : line;
};

/** A subagent's card: its brief is the name (three runs are often all "worker"), its latest call the line. */
function runCard(run: SubagentRun, toolId: string, startedAt: number | undefined): TrayCard {
  const live = run.status === "running" || run.status === "pending";
  const line = live ? (run.activity?.at(-1) ?? (run.status === "pending" ? "Queued" : "Starting")) : oneLine(run.output) || (run.status === "stopped" ? "Stopped" : "Done");
  return {
    ref: `run:${run.ref ?? ""}:${run.id}`,
    item: "agent",
    name: oneLine(run.task, 80) || run.agent,
    status: run.status === "pending" ? "queued" : run.status,
    line: oneLine(line),
    ...(run.status === "failed" ? { why: oneLine(run.error) || "Failed" } : {}),
    ...(run.status === "running" && startedAt !== undefined ? { startedAt } : {}),
    ...(!live && run.durationMs !== undefined ? { took: run.durationMs } : {}),
    ...(run.toolCount !== undefined ? { tools: run.toolCount } : {}),
    // Without its provider, as the transcript's row has it: a card is narrow, and the model is what tells two runs apart.
    model: run.model?.replace(/^.*\//, "") ?? run.agent,
    ...(run.tokens ? { stats: `${tokens(run.tokens)} tok` } : {}),
    target: { kind: "tool", toolId },
  };
}

function taskCard(task: DelegatedTaskView, harnessName: (id: string) => string): TrayCard {
  const ended = task.state === "result_available";
  const status: TrayStatus = !ended ? "running" : task.outcome === "done" ? "done" : task.outcome === "failed" ? "failed" : "stopped";
  return {
    ref: `task:${task.id}`,
    item: "agent",
    name: oneLine(task.title, 80) || "Worker",
    status,
    line: oneLine(taskLine(task) ?? undefined) || (ended ? "Finished" : "Working"),
    ...(status === "failed" ? { why: oneLine(task.result?.error ?? undefined) || "Failed" } : {}),
    ...(ended ? { took: Math.max(0, (task.endedAt ?? task.createdAt) - task.createdAt) } : { startedAt: task.createdAt }),
    model: metaText(task, harnessName),
    target: { kind: "task", taskId: task.id },
  };
}

function jobCard(job: ChatJob): TrayCard {
  const start = jobStart(job);
  const took = job.durationMs ?? (job.endedAt !== undefined ? jobElapsed(job, job.endedAt) : undefined);
  // A widget says where it is and its one number; without one, the newest line it printed says most of a command still running.
  const last = job.output?.trimEnd().split("\n").at(-1);
  const { headline, stage } = job.widget ?? {};
  const line = stage || oneLine(last) || oneLine(job.title ? job.label : undefined);
  return {
    ref: `job:${job.id}`,
    item: "job",
    name: oneLine(job.title ?? job.label, 80),
    status: job.status,
    line: oneLine(line) || (job.status === "running" ? "Running" : "Finished"),
    ...(job.status === "failed" ? { why: job.exitCode !== undefined ? `exit ${job.exitCode}` : "Failed" } : {}),
    ...(job.status === "running" ? (start !== undefined ? { startedAt: start } : {}) : took !== undefined ? { took } : {}),
    ...(headline ? { stats: [headline.text, headline.label].filter(Boolean).join(" ") } : {}),
    target: { kind: "tool", toolId: job.toolId },
  };
}

/** How long finished work stays news in a chat nothing has happened in since. */
const NEWS_FOR_MS = 30 * 60_000;

/**
 * The cards for a chat: what still runs, whichever turn began it, and what the latest turn's work came to. The next prompt
 * clears what is finished. A run that says "running" in a turn that is over, and was not sent to the background, lost its
 * report with a stopped harness: it is not live. A chat left alone since then has no news: opened again days later, it said
 * "3 jobs finished" of work long read.
 */
export function trayCards(chat: Pick<ChatState, "items" | "status" | "delegated">, now: number, harnessName: (id: string) => string): TrayCard[] {
  const items: readonly ChatItem[] = chat.items;
  const from = items.findLastIndex((i) => i.kind === "user");
  const prompt = items[from];
  const since = prompt?.kind === "user" ? prompt.at : undefined;
  const busy = isBusy(chat.status);
  const cards = new Map<string, TrayCard>();
  items.forEach((item, at) => {
    if (item.kind !== "tool" || !item.subagents) return;
    for (const run of item.subagents.runs) {
      const card = runCard(run, item.id, item.at);
      const live = card.status === "running" || card.status === "queued";
      // A later look at the same run (a wait, a report) says how it stands now, but the first call is where it opens.
      const prior = cards.get(card.ref);
      if (live ? !(busy && at > from) && !item.subagents.background : at < from && !prior) continue;
      cards.set(card.ref, prior ? { ...card, target: prior.target } : card);
    }
  });
  for (const task of chat.delegated ?? []) {
    if (task.state === "result_available" && !(since !== undefined && (task.endedAt ?? 0) >= since)) continue;
    const card = taskCard(task, harnessName);
    cards.set(card.ref, card);
  }
  const newest = new Set(items.slice(from + 1).map((i) => i.id));
  for (const job of chatJobs(items)) {
    const card = jobCard(job);
    if (job.status === "running" ? now - (card.startedAt ?? now) >= STALE_AFTER_MS : !newest.has(job.toolId) && !(since !== undefined && (job.endedAt ?? 0) >= since)) continue;
    cards.set(card.ref, card);
  }
  // A call is stamped when it began, so its runs' own time is added: an hour's work that has just ended is news.
  const ended = (i: ChatItem) => (i.at ?? 0) + (i.kind === "tool" ? Math.max(0, ...(i.subagents?.runs ?? []).map((run) => run.durationMs ?? 0)) : 0);
  const last = Math.max(0, ...items.slice(Math.max(0, from)).map(ended), ...(chat.delegated ?? []).map((task) => task.endedAt ?? 0), ...chatJobs(items).map((job) => job.endedAt ?? 0));
  if (!busy && last > 0 && now - last > NEWS_FOR_MS && ![...cards.values()].some(live)) return [];
  return [...cards.values()].sort((a, b) => ORDER[a.status] - ORDER[b.status]).slice(0, MOST);
}

/** What the folded tray says beside its dots: "2 agents, 1 job running", "2 agents finished". */
export function trayCaption(cards: readonly TrayCard[]): string {
  const said = (word: string, some: readonly TrayCard[]) => {
    const count = (item: TrayCard["item"]) => some.filter((c) => c.item === item).length;
    const parts = (["agent", "job"] as const).flatMap((item) => (count(item) ? [`${count(item)} ${item}${count(item) === 1 ? "" : "s"}`] : []));
    return parts.length > 0 ? `${parts.join(", ")} ${word}` : null;
  };
  const failed = cards.filter((c) => c.status === "failed");
  return [said("failed", failed), said("running", cards.filter(live)) ?? said("finished", cards.filter((c) => !live(c) && c.status !== "failed"))].filter((w) => w !== null).join(" · ");
}

const live = (card: TrayCard) => card.status === "running" || card.status === "queued";
const TONES: Record<TrayStatus, "accent" | "success" | "error" | "neutral"> = { failed: "error", queued: "neutral", running: "accent", done: "success", stopped: "neutral" };

/** A `col` with the tray's own props, which the SDK's types do not name. */
const col = (props: Record<string, unknown>, ...children: (Node | null)[]): Node => ui.col(props as Parameters<typeof ui.col>[0] & object, ...children);

function cardNode(card: TrayCard, ageOf: TrayCx["age"]): Node {
  const running = card.startedAt !== undefined ? ageOf(`tray:${card.ref}`, card.startedAt) : undefined;
  const time = card.took !== undefined ? { age: Math.round(card.took), stopped: Math.round(card.took) } : running !== undefined ? { age: Math.round(running) } : null;
  return col(
    { key: card.ref, role: "omp.tray.card", item: card.item, ref: card.ref, status: card.status, tone: TONES[card.status], look: false, aria: `${card.name}, ${card.status}, ${card.why ?? card.line}` },
    ui.row(
      { key: "head", role: "omp.tray.head", gap: "xs", align: "center" },
      ui.text({ key: "name", role: "omp.tray.name", text: card.name, wrap: "none", truncate: "end", grow: 1 }),
      time ? ui.elapsed({ key: "time", role: "omp.tray.time", format: "short", ...time }) : null,
      card.tools ? ui.row({ key: "tools", role: "omp.tray.tools", align: "center" }, ui.text({ key: "n", wrap: "none" }, span("/", "dim"), String(card.tools)), ui.icon({ key: "i", name: "gear", tone: "muted" })) : null,
    ),
    ui.text({ key: "doing", role: card.item === "job" ? "omp.tray.out" : "omp.tray.doing", text: card.line, wrap: "none", truncate: "end" }),
    card.model || card.stats
      ? ui.row(
          { key: "meta", role: "omp.tray.meta", gap: "sm", align: "center" },
          card.model ? ui.text({ key: "model", role: "omp.tray.model", text: card.model, wrap: "none", truncate: "end", grow: 1 }) : null,
          card.stats ? ui.text({ key: "stats", role: "omp.tray.stats", text: card.stats, wrap: "none" }) : null,
        )
      : null,
    card.why ? ui.text({ key: "why", role: "omp.tray.why", text: card.why, wrap: "none", truncate: "end", tone: "error" }) : null,
  );
}

export interface TrayCx {
  cards: TrayCard[];
  /** The workers' sheet is open: a tray that keeps the keyboard would take the sheet's Esc, so it steps aside until it closes. */
  away: boolean;
  /** Goes up each time the keyboard is asked into the cards. */
  asks: number;
  /** A running timer's age, kept as first drawn (see ConversationCx.age). */
  age: (key: string, at: number | undefined) => number | undefined;
  open: (card: TrayCard) => void;
  /** The chip a phone shows in the tray's place, and its hub: the active work panel here. */
  openAll: () => void;
}

/**
 * The status row Tern hangs a folded tray's dots in, then the tray. Both are always sent where the feature is there: a tray
 * that came and went with its cards would skip the motion that brings them in.
 */
export function trayNodes(cx: TrayCx): Node[] {
  const pick = (value: Json | undefined) => {
    const card = cx.cards.find((c) => c.ref === value);
    if (card) cx.open(card);
  };
  return [
    ui.row({ key: "act", role: "omp.hud.activity", gap: "sm", align: "center" }, cx.cards.length > 0 ? ui.text({ key: "caption", role: "omp.tray.caption", text: trayCaption(cx.cards), wrap: "none", truncate: "end" }) : null),
    col(
      {
        key: "tray",
        role: "omp.tray",
        // The workers' sheet holds Cancel and the review; the cards only open.
        readonly: true,
        focus: cx.asks,
        ...(cx.cards.length === 0 || cx.away ? { hidden: true } : {}),
        ...(cx.cards.length > 0 && !cx.cards.some((c) => live(c) || c.status === "failed") ? { quiet: true } : {}),
        onAction: { "tray.open": (e: { value?: Json }) => pick(e.value), "tray.thread": (e: { value?: Json }) => pick(e.value), "agents.open": cx.openAll },
      },
      ...cx.cards.map((card) => cardNode(card, cx.age)),
    ),
  ];
}
