// A right-hand reading/action column for a chat's actual state. A fixed jump row reaches
// the real groups without duplicating the chat header's shortcuts. It shares the outer
// chat column; an existing file/chat/terminal/Github panel remains untouched beside it.
// On a phone the detail is a modal instead of squeezing a second side panel.
/* Active work stays in what this chat's own snapshots already describe. Other
 * contexts fetched are bounded readings of its own project; ownership/actions
 * go through the host chat's native APIs, not via a second session model. */
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { ChatSnapshot, DelegatedTaskView, RaceSummary, ReviewThread, SecondOpinion, SideChatSummary } from "../../shared/protocol.js";
import { api, errorText } from "../api.js";
import { save, load } from "../storage.js";
import { motionOff } from "../morph.js";
import { IconAgents, IconChat, IconChevronRight, IconEdit, IconFlask, IconFork, IconMenu, IconSidebar, IconSpark, IconSplit, IconStop, IconTerminal, IconTool, IconWarning } from "../icons.js";
import { chapters, type ChapterMark } from "../chapters.js";
import { MIN_PROMPTS } from "../turn-spy.js";
import { buildTurns } from "../turns.js";
import { Dialog } from "./Dialog.js";
import { ConfirmButton } from "./ConfirmButton.js";
import { ContextGroup, ContextList, ContextRow, ContextRowButton, ContextStatus } from "./ContextRows.js";
import { ContextPie } from "./ContextRing.js";
import { contextTone } from "../context-tone.js";
import { delegatedUsage } from "../context-insight.js";
import { setDockSlot, useDockContents, useStatusInPanel } from "../status-place.js";
import { contextSummary, jobEntries, jobInLatestTurn, jobReadout, raceCount, runEntries, runReadout, sideChatReadout, sideChatWantsAttention, summaryBadge, taskAttention, taskReadout, tokenCount, validatedFolds, type ContextSectionId } from "../context-panel.js";

export interface ContextActions {
  onOpenChat: (chatId: string) => void;
  /** Open one side chat of this chat, through the parent-scoped route that keeps it hidden. */
  onSide: (side: SideChatSummary) => void;
  onCancelTask: (task: DelegatedTaskView) => void;
  onReview: (thread?: ReviewThread) => void;
  onRace: (raceId: string | null) => void;
  onOpinion: (opinion: SecondOpinion) => void;
  onUsage: () => void;
  /** Scroll the conversation to a request without auto-approving it. */
  onQuestions: () => void;
  onSubagents: (toolId: string) => void;
}

export interface ContextRailProps extends ContextActions {
  chat: ChatSnapshot;
  /** The prompt turn in view (Conversation's one scroll answer); the chapters card marks it current. */
  activeChapterId?: string | null;
  /** Jump to a prompt: Conversation owns the scroll and the reveal of a turn not drawn yet. */
  onChapter?: (id: string) => void;
  mode?: "inline" | "sheet";
  expanded?: boolean;
  onClose: () => void;
  /** The frame around the same real cards. Pin owns layout, while `presentation` changes only the container. */
  pinned?: boolean;
  onPin?: () => void;
  /** Float (default) or pinned: same cards, scroller and fold model, only the frame's geometry. */
  presentation?: "floating" | "pinned";
  pinAvailable?: boolean;
  pinReason?: string;
  /** The pane's arrival or exit class when its header button opens or shuts it (App's usePane); the inline panel only. */
  motion?: string;
  /** The handle on the expanded detail's inner edge (App's PaneResizer). */
  resizer?: React.ReactNode;
}

type Props = ContextRailProps;
type OpenState = Record<ContextSectionId, boolean>;
// The usage card and the questions card are open by default: they are the detail's floor and the
// one kind of work the chat cannot answer itself. Chapters are navigation, so they start open too.
// The other groups start folded; pending, running, or failed work opens its own group, unless
// seeing the group at all is what notes work.
const DEFAULT_OPEN: OpenState = { chapters: true, agents: false, tasks: false, jobs: false, sideChats: true, questions: true, races: false, opinions: false, review: false, memory: true };
const labels: Record<ContextSectionId, string> = { chapters: "Chapters", agents: "Agents and lineage", tasks: "Delegated work", jobs: "Background jobs", sideChats: "Side chats", questions: "Questions and permissions", races: "Comparisons and races", opinions: "Second opinions", review: "Review comments", memory: "Context and usage" };
/**
 * A chapter's one mark. The box is fixed, so a row never moves when a run ends, and each kind has its own
 * shape: a waiting turn is an amber dot with a halo, a run that ended in error a solid red one, and one the
 * user stopped a hollow ring. The words are the hover text and the accessible name; the shape is not colour
 * alone. Nothing here animates, so reduced motion needs no rule.
 */
function ChapterMarkView({ mark }: { mark: ChapterMark }) {
  return (
    <span className={`chapter-mark is-${mark.kind}`} role="img" aria-label={mark.text} title={mark.text}>
      <span className="chapter-mark-dot" />
    </span>
  );
}

export function ContextPanel({ chat, motion = "", resizer = null, expanded = true, activeChapterId = null, onChapter, mode, onClose, onOpenChat, onSide, onCancelTask, onReview, onRace, onOpinion, onUsage, onQuestions, onSubagents, pinned = false, presentation = "floating", onPin, pinAvailable = true, pinReason: pinDisabledReason }: Props) {
  // Activity changes groups and badges, not whether the surface covers the work beside it.
  const panelRef = useRef<HTMLElement | null>(null);
  const pinTransition = useRef<{ rect: DOMRect; scrollTop: number } | null>(null);
  // Both pin directions keep one keyed content tree. Only this outer face clips between its two
  // measured presentations; text and its scroll position never scale or remount.
  useLayoutEffect(() => {
    const switchTo = pinTransition.current;
    const panel = panelRef.current;
    const scroller = scrollerRef.current;
    if (switchTo && scroller) scroller.scrollTop = switchTo.scrollTop;
    if (panel && switchTo && presentation === (pinned ? "pinned" : "floating")) {
      const before = switchTo.rect;
      const after = panel.getBoundingClientRect();
      const dx = before.x - after.x;
      const dy = before.y - after.y;
      const total = Number.parseFloat(getComputedStyle(document.documentElement).getPropertyValue("--dur-spring")) * 1000;
      if (!motionOff() && (dx !== 0 || dy !== 0 || before.width !== after.width || before.height !== after.height)) {
        panel.animate([
          { clipPath: `inset(0 ${Math.max(0, before.width - after.width)}px ${Math.max(0, before.height - after.height)}px 0 round 16px)`, transform: `translate(${dx}px, ${dy}px)`, opacity: 1 },
          { clipPath: "inset(0 round 16px)", transform: "translate(0, 0)", opacity: 1 },
        ], { id: "context-pin-frame", duration: total, easing: getComputedStyle(document.documentElement).getPropertyValue("--spring") });
      }
    }
    pinTransition.current = null;
  }, [pinned, presentation]);
  // Groups that have been there while this panel was mounted; a new one may open for live work,
  // but a person's later fold of it stays put. An explicit saved fold has the same precedence.
  const seenGroups = useRef<Partial<OpenState>>({});
  const savedFolds = useRef<Partial<OpenState>>(validatedFolds(load<Partial<OpenState>>("context.folds", {})));
  const [open, setOpen] = useState<OpenState>(() => ({ ...DEFAULT_OPEN, ...savedFolds.current }));
  const [races, setRaces] = useState<RaceSummary[] | null>(null);
  const [opinions, setOpinions] = useState<SecondOpinion[] | null>(null);
  const [threads, setThreads] = useState<ReviewThread[] | null>(null);
  const chatId = chat.chatId;
  const runs = useMemo(() => runEntries(chat.items), [chat.items]);
  // The same outline the transcript's own prompt turns make, computed here because the card draws it:
  // no second summary and no second store. Three prompts is the threshold the jump row and the chapters card keep.
  const turns = useMemo(() => buildTurns(chat.items, chat.status, chat.runStartedAt ?? null), [chat.items, chat.status, chat.runStartedAt]);
  const chapterItems = useMemo(() => chapters(turns), [turns]);
  const hasChapters = chapterItems.length >= MIN_PROMPTS;
  const jobs = useMemo(() => jobEntries(chat.items), [chat.items]);
  const tasks = chat.delegated ?? [];
  // A parent's side chats arrive with its snapshot and the server's own side_chats events: no fetch here.
  const sides = chat.sideChats ?? [];
  const hasQuestions = chat.pending.length > 0;
  const workCount = contextSummary(chat, 0).count;
  const numberOfRaces = raceCount(races, chat.workspace.id);
  const inWorkspace = (races ?? []).filter((race) => race.workspaceId === chat.workspace.id);
  // Nothing above the usage card: an empty rail says so once, in words, instead of leaving a silence
  // that reads like a panel still loading. The groups keep their rule — no empty group, no zero count.
  // Where the composer's pills live here (status-place.ts) they lead the cards; while they draw anything, the panel
  // is not idle: it opens for them on a desk, and the sheet does not say "nothing here" over them.
  const inPanel = useStatusInPanel();
  const dock = useDockContents(inPanel ? chatId : null);
  const dockRef = useCallback((element: HTMLDivElement | null) => setDockSlot(chatId, element), [chatId]);
  const idle = !dock.present && runs.length === 0 && !chat.lineage && tasks.length === 0 && jobs.length === 0 && sides.length === 0 && !hasQuestions && inWorkspace.length === 0 && (opinions?.length ?? 0) === 0 && (threads?.length ?? 0) === 0;
  // The same actual widgets fill a transient float or a full-height dock. This is not a second demo surface.
  const detail = expanded;
  // Only a side chat that runs or waits on the person is attention; a finished one is only a row.

  const [noteError, setNoteError] = useState<string | null>(null);
  const [reviewError, setReviewError] = useState<string | null>(null);

  useEffect(() => {
    let active = true;
    setNoteError(null);
    setOpinions(null);
    void api<{ opinions: SecondOpinion[] }>(`/api/chats/${chatId}/second-opinion`).then((answer) => { if (active) setOpinions(answer.opinions); }).catch((e: unknown) => { if (active) setNoteError(errorText(e)); });
    return () => { active = false; };
  }, [chatId]);
  // Read even while collapsed: the jump button counts unresolved comparisons, so the count has to
  // be known before the detail is opened.
  useEffect(() => {
    let active = true;
    setRaces(null);
    void api<{ races: RaceSummary[] }>("/api/races").then((answer) => { if (active) setRaces(answer.races); }).catch((e: unknown) => { if (active) setNoteError(errorText(e)); });
    return () => { active = false; };
  }, [chat.workspace.id]);
  // Read whether or not the detail is open: a chat whose only active work is a review comment has to know
  // about it before Context can open into its existing details; no separate badge is required for this fetch.
  useEffect(() => {
    let active = true;
    setThreads(null);
    setReviewError(null);
    void api<{ threads: ReviewThread[] }>(`/api/chats/${chatId}/review-threads`).then((answer) => { if (active) setThreads(answer.threads); }).catch((e: unknown) => { if (active) setReviewError(errorText(e)); });
    return () => { active = false; };
  }, [chatId]);
  // A row landing is what the width is for, so it overrules a fold made while the rail was empty. A busy
  // rail folded away stays folded until it empties and fills again: the ask outranks the rows, not the reverse.

  // A group's count is what announces work waiting on the person: it opens once, when the group
  // appears. A person's fold of it afterwards is a choice, so the group's being there (not the
  // work's state) is what opens it; the effect also runs when the panel is folded away. A failed
  // agent run is the parent call's own error, so it opens nothing; a failed job can fail after the
  // turn that started it settled, so it opens the group only while that call is the latest work.
  useEffect(() => {
    const hasLive = {
      chapters: false,
      agents: runs.some((run) => run.status === "pending" || run.status === "running"),
      tasks: tasks.some((task) => task.state !== "result_available" || task.outcome === "failed"),
      jobs: jobs.some((job) => job.status === "running" || (job.status === "failed" && jobInLatestTurn(job, turns))),
      sideChats: sides.some(sideChatWantsAttention),
      questions: hasQuestions,
      races: false,
      opinions: false,
      review: false,
      memory: true,
    };
    let next: OpenState | null = null;
    for (const id of Object.keys(hasLive) as ContextSectionId[]) {
      const exists = id === "chapters" ? hasChapters
        : id === "agents" ? runs.length > 0 || chat.lineage !== null
        : id === "tasks" ? tasks.length > 0
        : id === "jobs" ? jobs.length > 0
        : id === "sideChats" ? sides.length > 0
        : id === "questions" ? hasQuestions
        : id === "memory" ? chat.context !== null
        : false;
      const seen = seenGroups.current[id];
      seenGroups.current[id] = exists;
      if (exists && !seen && hasLive[id] && !open[id] && savedFolds.current[id] !== false) {
        if (!next) next = { ...open };
        next[id] = true;
      }
    }
    if (next) setOpen(next);
  }, [runs, tasks, jobs, sides, hasQuestions, hasChapters, chat.lineage, chat.context, turns, open]);

  const toggle = (id: ContextSectionId) => {
    const next = { ...open, [id]: !open[id] };
    setOpen(next);
    save("context.folds", next);
  };
  const reveal = (id: ContextSectionId) => {
    if (open[id]) return false;
    const next = { ...open, [id]: true };
    setOpen(next);
    save("context.folds", next);
    return true;
  };
  const jump = (id: ContextSectionId) => {
    const wasOpen = !reveal(id);
    let remaining = motionOff() || wasOpen ? 0 : 400;
    const focus = () => {
      const target = scrollerRef.current?.querySelector<HTMLButtonElement>(`.context-section-${id} > .context-section-head`);
      if (!target) return;
      if (mode === "sheet") {
        target.scrollIntoView({ block: "nearest", behavior: motionOff() ? "instant" : "smooth" });
      } else {
        const scroller = scrollerRef.current;
        if (!scroller) return;
        const top = scroller.getBoundingClientRect().top;
        const current = target.getBoundingClientRect().top;
        scroller.scrollTo({ top: Math.max(0, scroller.scrollTop + current - top), behavior: motionOff() ? "instant" : "smooth" });
      }
      target.focus({ preventScroll: true });
    };
    if (motionOff()) {
      requestAnimationFrame(focus);
      return;
    }
    // Focus after the disclosure has grown, not before its target has a useful box.
    const timer = window.setInterval(() => {
      const settled = wasOpen || scrollerRef.current?.querySelector(".collapse.is-unfurl.is-settled");
      if (!settled && remaining > 0) { remaining -= 20; return; }
      window.clearInterval(timer);
      requestAnimationFrame(focus);
    }, 20);
  };
  const jumpToWork = () => {
    if (hasQuestions) { onQuestions(); return; }
    const first = (["agents", "tasks", "jobs", "sideChats"] as const).find((id) => {
      if (id === "agents") return runs.length > 0 || chat.lineage;
      if (id === "tasks") return tasks.length > 0;
      if (id === "jobs") return jobs.length > 0;
      return sides.length > 0;
    });
    jump(first ?? "memory");
  };
  // The outline can be 80 rows, so the chapter in view might sit below the card: the detail scrolls to it
  // when the reading position moves, never on a fold or a sheet open.
  const scrollerRef = useRef<HTMLDivElement>(null);
  const [scrolled, setScrolled] = useState(false);
  useEffect(() => { if (!detail) setScrolled(false); }, [detail]);
  useEffect(() => {
    if (!activeChapterId || !detail || !open.chapters) return;
    scrollerRef.current?.querySelector<HTMLElement>(`[data-chapter="${CSS.escape(activeChapterId)}"]`)?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [activeChapterId, detail, open.chapters, presentation]);
  const error = noteError ?? reviewError;

  const cards = (
    <>
      {/* The slot first: where the composer's status pills live in the panel (status-place.ts: git, the queue, todos,
          jobs), it draws them here, the live state of this chat, ahead of the cards. Otherwise it stays empty and
          takes no room. Mounted only while the cards show, so a folded rail sends them to the header's badge. */}
      {inPanel ? <div className="context-dock" ref={dockRef} /> : null}

      {/* Navigation first: one row per genuine prompt, oldest to newest, the chapter in view marked current.
          The list is the readable outline (the most recent 80); the transcript's tick rail reaches the rest. */}
      {hasChapters ? <ContextGroup id="chapters" label={labels.chapters} count={chapterItems.length} open={open.chapters} onToggle={toggle}>
        <ContextList>
          {chapterItems.map((chapter) => <ContextRow key={chapter.id} className="is-chapter" anchorId={chapter.id} icon={<span className="chapter-ordinal">{String(chapter.ordinal).padStart(2, "0")}</span>} title={chapter.label} current={chapter.id === activeChapterId} {...(onChapter ? { onClick: () => onChapter(chapter.id) } : {})} aside={chapter.mark ? <ChapterMarkView mark={chapter.mark} /> : undefined} />)}
        </ContextList>
      </ContextGroup> : null}

      {idle ? <p className="context-idle">No agents, jobs or comments.</p> : null}

      {runs.length > 0 || chat.lineage ? <ContextGroup id="agents" label={labels.agents} count={runs.length || undefined} open={open.agents} attention={false} onToggle={toggle}>
        <ContextList>
          {chat.lineage ? <ContextRow icon={<IconFork size={13} />} title={`Delegated from ${chat.lineage.parentTitle ?? "another chat"}`} meta={`Depth ${chat.lineage.depth}`} actions={<ContextRowButton label="Open parent" onClick={() => onOpenChat(chat.lineage?.parentChatId ?? "")}><IconChevronRight size={13} /></ContextRowButton>} /> : null}
          {runs.slice(-8).map((run) => {
            const readout = runReadout(run.status);
            return <ContextRow key={run.key} icon={<IconAgents size={13} />} title={run.label || run.agent} meta={`Agent · ${run.agent}${run.activity ? ` · ${run.activity}` : ""}`} aside={<ContextStatus tone={readout.tone}>{readout.word}</ContextStatus>} actions={<ContextRowButton label={`Open ${run.agent} run`} onClick={() => onSubagents(run.toolId)}><IconChevronRight size={13} /></ContextRowButton>} />;
          })}
        </ContextList>
      </ContextGroup> : null}

      {tasks.length > 0 ? <ContextGroup id="tasks" label={labels.tasks} count={tasks.length} open={open.tasks} attention={taskAttention(tasks) > 0 ? "accent" : false} onToggle={toggle}>
        <ContextList>
          {tasks.map((task) => {
            const readout = taskReadout(task);
            const childChatId = task.childChatId;
            return <ContextRow key={task.id} icon={<IconAgents size={13} />} title={task.title || task.id} meta={`Agent · ${task.harnessId ?? "delegated"}`} harness={task.harnessId ?? null}
              note={task.reviewable && task.state === "result_available" ? "Worktree review actions live with the task on the composer/status stack." : undefined}
              aside={<ContextStatus tone={readout.tone}>{readout.word}</ContextStatus>}
              actions={<>
                {childChatId ? <ContextRowButton label="Open chat" onClick={() => onOpenChat(childChatId)}><IconChevronRight size={13} /></ContextRowButton> : null}
                {task.state !== "result_available" ? <ConfirmButton label={`Cancel ${task.id}`} className="context-row-button is-danger" onConfirm={() => onCancelTask(task)} danger iconOnly><IconStop size={12} /></ConfirmButton> : null}
              </>} />;
          })}
        </ContextList>
      </ContextGroup> : null}

      {jobs.length > 0 ? <ContextGroup id="jobs" label={labels.jobs} count={jobs.length} open={open.jobs} attention={jobs.some((job) => job.status === "failed" && jobInLatestTurn(job, turns)) ? "accent" : false} onToggle={toggle}>
        <ContextList>
          {jobs.slice(-8).map((job) => {
            const readout = jobReadout(job.status);
            return <ContextRow key={job.key} icon={job.kind === "shell" ? <IconTerminal size={13} /> : <IconTool size={13} />} title={job.label} meta={job.kind === "shell" ? "Shell job" : "Task job"} aside={<ContextStatus tone={readout.tone}>{readout.word}</ContextStatus>} actions={<ContextRowButton label="Open reported output" onClick={() => onSubagents(job.toolId)}><IconChevronRight size={13} /></ContextRowButton>} />;
          })}
        </ContextList>
      </ContextGroup> : null}

      {sides.length > 0 ? <ContextGroup id="sideChats" label={labels.sideChats} count={sides.length} open={open.sideChats} attention={sides.some(sideChatWantsAttention) ? "accent" : false} onToggle={toggle}>
        <ContextList>
          {sides.map((side) => {
            const readout = sideChatReadout(side.status);
            return <ContextRow key={side.id} icon={<IconChat size={13} />} title={side.title || "Side chat"} meta={side.interrupted ? "Stopped when awui restarted." : side.readOnly ? "Read-only" : "Prompt-only"} aside={<ContextStatus tone={readout.tone}>{readout.word}</ContextStatus>} actions={<ContextRowButton label={`Open ${side.title || "side chat"}`} onClick={() => onSide(side)}><IconChevronRight size={13} /></ContextRowButton>} />;
          })}
        </ContextList>
      </ContextGroup> : null}

      {hasQuestions ? <ContextGroup id="questions" summary={chat.pending[0]?.kind === "confirm"
        ? `Approval: ${(chat.pending[0].title.split("\n")[0] ?? "request").trim() || "request"}`
        : `Request: ${(chat.pending[0]?.title.split("\n")[0] ?? "request").trim() || "request"}`}
        label={labels.questions} count={chat.pending.length} open={open.questions} attention="warn" onToggle={toggle}>
        <div className="context-question">
          <p><IconWarning size={13} /><span>{chat.pending[0]?.message || "This chat needs a human answer before it can proceed."}</span></p>
          <button type="button" className="context-foot-button" onClick={onQuestions}>Jump to the request<IconChevronRight size={12} /></button>
        </div>
      </ContextGroup> : null}

      {inWorkspace.length > 0 ? <ContextGroup id="races" label={labels.races} count={numberOfRaces || undefined} open={open.races} onToggle={toggle}>
        <ContextList>
          {inWorkspace.slice(0, 8).map((race) => {
            const readout = race.winnerChatId ? { tone: "done" as const, word: "Chosen" } : race.members.some((member) => member.status === "running") ? { tone: "working" as const, word: "Working" } : { tone: "waiting" as const, word: "Awaiting review" };
            return <ContextRow key={race.id} icon={<IconSplit size={13} />} title={race.prompt || "Comparison"} meta={`${race.members.length} chats`} aside={<ContextStatus tone={readout.tone}>{readout.word}</ContextStatus>} actions={<ContextRowButton label="Open comparison" onClick={() => onRace(race.id)}><IconChevronRight size={13} /></ContextRowButton>} />;
          })}
        </ContextList>
      </ContextGroup> : null}

      {opinions && opinions.length > 0 ? <ContextGroup id="opinions" label={labels.opinions} count={opinions.length} open={open.opinions} onToggle={toggle}>
        <ContextList>
          {opinions.map((opinion) => <ContextRow key={opinion.id} icon={<IconSpark size={13} />} title={opinion.ask || `Second opinion from turn ${opinion.turn}`} meta={`Asked ${opinion.to}`} aside={<ContextStatus tone={opinion.report ? "done" : "working"}>{opinion.report ? "Replied" : "Working"}</ContextStatus>} actions={<ContextRowButton label="View opinion" onClick={() => onOpinion(opinion)}><IconChevronRight size={13} /></ContextRowButton>} />)}
        </ContextList>
      </ContextGroup> : null}

      {threads && threads.length > 0 ? <ContextGroup id="review" label={labels.review} count={threads.length} open={open.review} onToggle={toggle}>
        <ContextList>
          {threads.slice(0, 12).map((thread) => <ContextRow key={thread.id} icon={<IconEdit size={13} />} title={`${thread.anchor.path}:${thread.anchor.line ?? "?"}`} meta={thread.notes?.[0]?.text ?? "Comment thread"} aside={<ContextStatus tone={thread.status === "open" ? "waiting" : "quiet"}>{thread.status === "open" ? "Open" : "Resolved"}</ContextStatus>} actions={<ContextRowButton label={`Open comment on ${thread.anchor.path}:${thread.anchor.line ?? "?"}`} onClick={() => onReview(thread)}><IconChevronRight size={13} /></ContextRowButton>} />)}
        </ContextList>
      </ContextGroup> : null}

      {/* Only a harness that reports a window has anything to say here. The figure lives in the card's own
          ring and second line: the rail keeps its own pie and puts the percentage in that button's accessible name. */}
      {chat.context ? <ContextGroup id="memory" label={labels.memory} open={open.memory} attention={chat.context.percent !== null && chat.context.percent >= 80 ? "warn" : false} onToggle={toggle}>
        <ContextList>
          {(() => {
            const report = delegatedUsage(tasks);
            return report ? <ContextRow icon={<IconAgents size={13} />} title="Delegated work tokens" meta={`${tokenCount(report.tokens)} tokens across ${report.children} ${report.children === 1 ? "child" : "children"} with reported usage · ${tokenCount(report.cachedInput)} cached input`} note="Actual completed child-session totals, separate from the parent's window and session usage. Running or unreported child work is excluded." actions={report.childSessionIds[0] ? <ContextRowButton label="Open delegated child usage" onClick={() => onOpenChat(report.childSessionIds[0] as string)}><IconChevronRight size={13} /></ContextRowButton> : undefined} /> : null;
          })()}
          <ContextRow className="context-usage-row" icon={<span className={`context-pie tone-${contextTone(chat.context.percent ?? 0)}`}><ContextPie percent={chat.context.percent ?? 0} size={24} /></span>} title="Context used" meta={`${tokenCount(chat.context.tokens)} of ${tokenCount(chat.context.window)} tokens`} onClick={onUsage} label="Open context and timings" aside={<span className="context-row-chevron" aria-hidden="true"><IconChevronRight size={13} /></span>} />
        </ContextList>
      </ContextGroup> : null}
      {error ? <p className="context-error" role="alert">{error}</p> : null}
    </>
  );
  // One stack of cards for the inline panel and the phone sheet alike: each group is a complete
  // card, and the 6px gap between them is what separates one group from the next.
  const details = <div className="context-details">{cards}</div>;

  if (mode === "sheet") {
    // The sheet's own face is the panel's near tone, so the stack sits on the same well here: a light card has to
    // lift off the region it is in, not off the dialog's face.
    return <Dialog title="Active chat context" onClose={onClose}>
      <nav className="context-jumps" aria-label="Jump to section">
        {hasChapters ? <JumpButton icon={<IconMenu size={16} />} chapters label="Jump to chapters" count={chapterItems.length} onClick={() => jump("chapters")} /> : null}
        <JumpButton icon={<IconAgents size={16} />} label={hasQuestions ? "Jump to the request" : "Jump to active work"} count={workCount} onClick={jumpToWork} />
        <JumpButton icon={<IconFlask size={16} />} label="Inspect project races" count={numberOfRaces} onClick={() => races === null ? undefined : inWorkspace.length === 0 ? onRace(null) : jump("races")} disabled={races === null} />
      </nav>
      <div className="context-sheet" ref={scrollerRef}>{details}</div>
    </Dialog>;
  }
  const closeDetail = () => { onClose(); };
  return <aside
    ref={panelRef}
    className={`context-panel is-expanded${pinned ? " is-pinned" : " is-floating"}${motion}`}
    aria-label="Chat context"
    id={detail ? "chat-context-panel" : undefined}
  >
    {detail ? resizer : null}
    <div className="context-top">
      <h2 className="context-eyebrow">Active work</h2>
      {onPin ? <button type="button" className={`icon-btn context-head-dock${pinned ? " is-on" : ""}`} aria-label={pinned ? "Unpin chat context" : "Pin chat context"} aria-pressed={pinned} disabled={!pinAvailable} aria-description={!pinAvailable ? pinDisabledReason : undefined} title={pinDisabledReason} onClick={() => {
        pinTransition.current = panelRef.current === null ? null : { rect: panelRef.current.getBoundingClientRect(), scrollTop: scrollerRef.current?.scrollTop ?? 0 };
        onPin();
      }}><IconSidebar size={16} className="icon-flip-x" /></button> : null}
      <button type="button" className="icon-btn" aria-label="Close chat context" onClick={closeDetail}><IconStop size={16} /></button>
    </div>
    <nav className="context-jumps" aria-label="Jump to section">
      {hasChapters ? <JumpButton icon={<IconMenu size={16} />} chapters label="Jump to chapters" count={chapterItems.length} onClick={() => jump("chapters")} /> : null}
      <JumpButton icon={<IconAgents size={16} />} label={hasQuestions ? "Jump to the request" : "Jump to active work"} count={workCount} onClick={jumpToWork} />
      <JumpButton icon={<IconFlask size={16} />} label="Inspect project races" count={numberOfRaces} onClick={() => races === null ? undefined : inWorkspace.length === 0 ? onRace(null) : jump("races")} disabled={races === null} />
    </nav>
    {detail ? <div
      className="context-scroller"
      ref={scrollerRef}
      onScroll={(e) => {
        const at = e.currentTarget.scrollTop > 0;
        if (at !== scrolled) setScrolled(at);
      }}
    >{scrolled ? <div className="context-scrim" role="presentation" aria-hidden="true" /> : null}{details}</div> : null}
  </aside>;
}

/** A plain navigation action, not a tab: the count belongs inside its target, and the full total stays in its name. */
function JumpButton({ icon, label, count, onClick, chapters = false, disabled = false }: { icon: React.ReactNode; label: string; count: number; onClick: () => void; chapters?: boolean; disabled?: boolean }) {
  return <button type="button" className={`context-jump${chapters ? " is-chapters" : ""}`} aria-label={count > 0 ? `${label}, ${count}` : label} onClick={onClick} disabled={disabled}>
    {icon}
    {count > 0 ? <span className="context-jump-count" aria-hidden="true">{summaryBadge(count)}</span> : null}
  </button>;
}
