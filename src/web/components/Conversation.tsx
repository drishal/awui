// The transcript, grouped into turns. Design borrowed (MIT) from:
//  - DeepSeek Harness: plain answers, user bubbles, the "Worked for …" process
//    fold, 24px disclosure rows, the I/O card, the turn rail;
//  - OpenCode: tool counts on the fold line, changed files per turn;
//  - Hermes Desktop: flat-not-boxed, pinned prompts, red only for failures.
import { createContext, Fragment, memo, startTransition, useCallback, useContext, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { BRING_BACK } from "../../shared/continue-on.js";
import type { AssistantItem, ChatItem, ChatStatus, ImageRef, NoticeAction, NoticeItem, RequestItem, SecondOpinion, SideChatSummary, ToolCategory, ToolItem, UserItem } from "../../shared/protocol.js";
import { IconAlertCircle, IconArchive, IconChat, IconCheck, IconChevronDown, IconChevronUp, IconChevronRight, IconClock, IconCopy, IconEdit, IconFile, IconFork, IconImage, IconInfo, IconLink, IconMore, IconRefresh, IconReply, IconSearch, IconSidebar, IconSpark, IconSpeaker, IconStop, IconTool, IconUndo, IconWarning, IconX, RaySpinner, Spinner, ToolIcon } from "../icons.js";
import { ownTurns } from "../side-history.js";
import { api, errorText } from "../api.js";
import { promptLink } from "../prompt-link.js";
import { findRanges, findTurns, foldsToOpen, highlights as paint, stepMatch, thoughtsWith } from "../find.js";
import { useToolStyle } from "../tool-style.js";
import { setBackdropSource } from "../backdrop-live.js";
import {
  buildTurns,
  changeStatLabel,
  countParts,
  countSummary,
  formatDuration,
  isCompactionNotice,
  isEmojiOnly,
  isPreamble,
  latestThought,
  modelName,
  modelSwitches,
  relativePath,
  sameChangeStat,
  saysSomething,
  segmentStartsOpen,
  toolLabel,
  type ChangeStat,
  type Turn,
  workAfterSegment,
  workSegments,
  type WorkSegment,
} from "../turns.js";
import { CrashGuard } from "./CrashGuard.js";
import { Dot } from "./Dot.js";
import { useDismiss, useLeave, useNow, usePane } from "../hooks.js";
import { callDuration, isScriptCall, jobEndSentence, TOOK_AFTER_MS, toolSentence } from "../../shared/tool-row.js";
import { testProgress } from "../../shared/output-facts.js";
import { withoutImageNotes } from "../../shared/image-note.js";
import { TestMeter } from "./TestMeter.js";
import { JobCard } from "./JobCard.js";
import { chatJobs } from "../jobs.js";
import { phaseDelay, waitingOnYou, workingPhase } from "../working-phase.js";
import { iconStack, monogram, rowMark, scriptCallChips, serverHue, toolKind, toolKinds, usedLabel, type ToolKindChip } from "../tool-kinds.js";
import { SecondOpinionCard } from "./SecondOpinionCard.js";
import { Rolling } from "./Rolling.js";
import { Arrivals, ArrivalsContext, useArrival } from "../arrivals.js";
import { glide, handheld, land, motionOff, pending, type Box } from "../morph.js";
import { claimLanding } from "../queue-glide.js";
import { Markdown } from "./Markdown.js";
import { QuoteButton } from "./QuoteButton.js";
import { addToDraft, asQuote, quoteParts, replyQuote } from "../draft-bus.js";
import { useLongPress } from "../gestures.js";
import { ActionSheet, type SheetAction } from "./ActionSheet.js";
import { LinkifiedText } from "./LinkifiedText.js";
import { formatFullWhen, formatWhen, timingLabel, turnTiming } from "../turn-time.js";
import { resetsIn } from "../limit-words.js";
import { turnMarkdown as turnMarkdownOf } from "../turn-markdown.js";
import { DiffBadge, ToolBody } from "./ToolBody.js";
import { OutputPanel } from "./OutputPanel.js";
import { FileLink } from "./FileLink.js";
import { HtmlRenderFrame } from "./HtmlRenderFrame.js";
import { Collapse, firstGlyph } from "./Collapse.js";
import { CopyButton } from "./CopyButton.js";
import { AgentsCard, ChatIdContext, TranscriptSheet } from "./Subagents.js";
import { ImageViewer, imageSize } from "./ImageViewer.js";
import { TurnRail } from "./TurnRail.js";
import { delegateReport } from "../delegate-report.js";
import { StickyPrompt } from "./StickyPrompt.js";
import { scrollTurnIntoView } from "./scroll-into-turn.js";
import { IMPLEMENT_TEXT, PlanCard } from "./PlanCard.js";
import { TurnTiming } from "./TurnTiming.js";
import { MIN_PROMPTS, watchTurns, sameTurnReading, type TurnReading } from "../turn-spy.js";
import { isModKey } from "../shortcuts.js";
import { toggleReading, useReading, useSpeakAvailable } from "../read-aloud.js";

const PIN_DISTANCE_PX = 96;
/**
 * A chat opens at its end: the last few turns are drawn at once, and the older
 * ones go in above them a batch at a time (a transition, so typing and clicks
 * win), out of sight while the view sits at the bottom. A long session then
 * shows in a frame instead of after every turn's Markdown has been laid out.
 */
const FIRST_TURNS = 6;
const MORE_TURNS = 12;

/** One quiet line that expands: stable category glyph, title · summary, then one end chevron. */
function DisclosureRow({
  icon,
  title,
  summary,
  after,
  aside,
  tone,
  children,
  defaultOpen = false,
  autoOpen,
  hideSummaryWhenOpen = false,
  rowId = "",
  testId,
}: {
  icon: React.ReactNode;
  title: React.ReactNode;
  summary?: React.ReactNode;
  /** Kept whole right after the summary (a call's time), however long the summary. */
  after?: React.ReactNode;
  /** Kept whole at the end of the line (a diff count), however long the summary. */
  aside?: React.ReactNode;
  tone?: "error" | "warn";
  children?: React.ReactNode;
  defaultOpen?: boolean;
  /** Open by itself while this is true (a thought still streaming); a click takes over from it. */
  autoOpen?: boolean;
  /** The summary previews the body (thought's first line): hide it once open. */
  hideSummaryWhenOpen?: boolean;
  /** The row's id, so the choice it carries survives the remount a streaming turn's moves make (RowOpenContext). */
  rowId?: string;
  testId?: string;
}) {
  // Nobody has touched it: follows `autoOpen` (a thought that is streaming), unless a click said otherwise.
  const [open, setOpen] = useRowOpen(rowId, autoOpen ?? defaultOpen);
  const expandable = children !== undefined && children !== null && children !== false;
  // Where the folded preview's words were, read as the row opens: the body's first line expands down from there.
  const preview = useRef<HTMLSpanElement>(null);
  const from = useRef<DOMRect | null>(null);
  return (
    <div className={`drow drow-disclosure${open ? " is-open" : ""}${tone ? ` tone-${tone}` : ""}`} data-testid={testId}>
      <button
        type="button"
        className="drow-head process-row-head"
        aria-expanded={expandable ? open : undefined}
        disabled={!expandable}
        onClick={() => {
          from.current = !open && hideSummaryWhenOpen ? firstGlyph(preview.current) : null;
          setOpen(!open);
        }}
      >
        <span className="drow-lead">
          <span className="drow-icon">{icon}</span>
        </span>
        <span className="drow-title">{title}</span>
        {summary && !(open && hideSummaryWhenOpen) ? (
          <>
            <Dot />
            <span className="drow-summary" ref={preview}>{summary}</span>
          </>
        ) : null}
        {after ? <span className="drow-after">{after}</span> : null}
        {aside ? <span className="drow-aside">{aside}</span> : null}
        {expandable ? <IconChevronDown size={14} className="fold-chevron drow-chevron" aria-hidden="true" /> : null}
      </button>
      {expandable ? (
        <Collapse open={open} unfurl fill from={hideSummaryWhenOpen ? from : undefined} anchor={hideSummaryWhenOpen ? preview : undefined}>
          <div className="drow-body">{children}</div>
        </Collapse>
      ) : null}
    </div>
  );
}

function firstLine(text: string): string {
  return text.trim().split("\n").find((l) => l.trim()) ?? "";
}

/** A thought's one-line summary: the first line with the markers its body renders as style taken out. The summary
 *  previews the words, so "render **markdown** an" reads as "render markdown an"; the opened body keeps them. Inline
 *  code stays code: the opened body draws it as a chip, and the folded line glides into the body's first line (and back),
 *  so a preview of bare words would change shape on the way. */
function summaryLine(text: string): React.ReactNode {
  const parts = firstLine(text).replace(/(\*\*|__)/g, "").split(/(`[^`]+`)/);
  if (parts.length === 1) return parts[0];
  return parts.map((part, i) => (part.length > 2 && part.startsWith("`") && part.endsWith("`") ? <code key={i}>{part.slice(1, -1)}</code> : part.replace(/`/g, "")));
}

/** What a waiting request is about, in a row that sits above the card saying the whole of it: "read" rather than
 *  "Allow tool: read", so the line and the card do not say the same thing twice, one above the other. */
function requestSubject(title: string): string {
  const line = firstLine(title);
  const subject = line.replace(/^(?:allow|approve|confirm)\s+(?:tool:?\s*)?/i, "").trim();
  return subject || line;
}

/** Past this many lines a call's output scrolls in its panel, and "Full output" opens it in a sheet. */
const FULL_OUTPUT_LINES = 16;

/** How long a settled thought ran, once that is worth saying: under the threshold a duration is noise ("Thought · 0.2s"
 *  on every passing idea), so it takes the same floor a call's row takes. */
function thoughtTook(at: number | undefined, endedAt: number | undefined): string | undefined {
  if (at === undefined || endedAt === undefined) return undefined;
  const ms = endedAt - at;
  return ms >= TOOK_AFTER_MS ? formatDuration(ms) : undefined;
}

/** A thought reads itself out while it streams, then folds to its first line once the agent moves on, and says how
 *  long it took — the live pill above had a clock, and a settled row that dropped it lost the one thing a long
 *  think costs. */
const ThoughtRow = memo(function ThoughtRow({ id, thinking, streaming, at, endedAt }: { id: string; thinking: string; streaming: boolean; at?: number | undefined; endedAt?: number | undefined }) {
  const took = streaming ? undefined : thoughtTook(at, endedAt);
  const body = useRef<HTMLDivElement>(null);
  // Its body is capped, so a long thought scrolls itself: the newest words stay in view as they arrive, but only while the
  // reader is at the bottom. Scrolling up to reread lets go of it (the old unconditional pin snapped back on every chunk);
  // scrolling back to the end picks it up again.
  const follow = useRef(true);
  const onScroll = useCallback(() => {
    const el = body.current;
    if (el) follow.current = el.scrollHeight - el.scrollTop - el.clientHeight < 24;
  }, []);
  useEffect(() => {
    const el = body.current;
    if (streaming && el && follow.current) el.scrollTop = el.scrollHeight;
  }, [thinking, streaming]);
  return (
    <DisclosureRow
      icon={<IconSpark size={14} />}
      title={streaming ? "Thinking" : took ? `Thought · ${took}` : "Thought"}
      summary={<span className="drow-prose">{summaryLine(thinking)}</span>}
      autoOpen={streaming}
      hideSummaryWhenOpen
      rowId={id}
      testId="thought-row"
    >
      <div className="thought-body" ref={body} onScroll={onScroll}>
        {/* Keep the same safe Markdown as a reply, with no tool actions or diagram viewers inside a thought.
            In particular, numbered findings and inline identifiers must not leak as raw Markdown syntax. */}
        <Markdown text={thinking} streaming={streaming} />
      </div>
    </DisclosureRow>
  );
});


/** A call's kind as a 20px chip: the category's glyph, or an MCP server's monogram in a hue drawn from the theme. */
function KindChip({ kind, running = false }: { kind: ToolKindChip; running?: boolean }) {
  return (
    <span className={`kind-chip${kind.server ? ` is-server hue-${serverHue(kind.server)}` : ""}${kind.test ? " is-test" : ""}`} aria-hidden="true">
      {running ? <Spinner size={14} /> : kind.server ? <span className="kind-mono">{monogram(kind.server)}</span> : <ToolIcon {...rowMark(kind)} size={14} />}
    </span>
  );
}

const STATUS_WORD = { running: "running", done: "done", error: "failed" } as const;

const ToolRow = memo(function ToolRow({ item, workspace }: { item: ToolItem; workspace: string }) {
  const lines = useToolStyle() !== "cards";
  const failed = item.status === "error";
  const running = item.status === "running";
  // Stopwatch: ticks while the call runs and stays as the call's duration once
  // it settles, either only past the shared threshold (tool-row.ts's callDuration).
  const now = useNow(running && item.at !== undefined);
  const time = callDuration(item, now) ?? null;
  const sentence = toolSentence(item, workspace);
  const kind = toolKind(item);
  // A script row wears the inner calls' icons, not the braces; the process-card stack still treats the script as one script.
  const scriptChips = isScriptCall(item) ? scriptCallChips(item) : [];
  const leadKind = scriptChips.length >= 1 ? (scriptChips[0] as ToolKindChip) : kind;
  const leadStack = scriptChips.length > 1 ? iconStack(scriptChips) : null;
  const arrival = useArrival(item.id);
  // Seen running: its status mark draws in when the spinner gives way.
  const [live] = useState(item.status === "running");
  // A call that holds background jobs (a wait, a list, the command that started one) draws them as
  // cards, not its raw output: the command that left a job running is where the job began.
  const watchedJobs = useMemo(() => (item.jobs ? chatJobs([item]) : null), [item]);
  // Agents seen working start open, so their progress shows as it happens; so does a wait on jobs.
  // (A wait learns its jobs from its first update, after it is drawn: its name is what says so at the start.)
  const [auto, setAuto] = useState((Boolean(item.subagents) || watchedJobs !== null || /^(wait|await)$/i.test(item.name)) && live);
  // The user's own choice outlives a remount of the row (a fold that turns from an inline thought into a card).
  const [open, setOpen, toggled] = useRowOpen(item.id, auto);
  // A call that spawns agents from inside itself (omp's eval) only says so once they start: open it then,
  // unless the user has already chosen for this row.
  useEffect(() => {
    if (!toggled && running && item.subagents) setAuto(true);
  }, [toggled, running, item.subagents]);
  // The full-output sheet, which follows the item as its output streams in.
  const [full, setFull] = useState(false);
  const factText = sentence.facts.join(" · ");
  // A call fails two ways: the harness reports an error, or the result itself did (a test run with a failure).
  const outcomeFailed = failed || sentence.failed === true;
  // A failed call states it once: the exit code when the harness reported one, otherwise the word. Two of them
  // ("failed" beside "exit 1") were the same fact in two fonts, and a third arrived as the row's red mark.
  const exitFact = sentence.facts.some((fact) => /^exit \d+$/i.test(fact));
  const saysFailed = sentence.facts.some((fact) => /\bfailed\b/i.test(fact));
  const status = STATUS_WORD[item.status];
  // A test run that announced its total shows how far it has got while it runs.
  const progress = useMemo(() => (running && item.category === "command" && item.output ? testProgress(item.output) : null), [running, item.category, item.output]);
  // The reason rides inside the row, where the label would otherwise hide it from a screen reader.
  const label = `${sentence.text}${factText ? `, ${factText}` : ""}${sentence.error ? `, ${sentence.error}` : ""}${time ? `, ${time}` : ""}, ${status}`;
  return (
    <div className={`tool-row${arrival}${live ? " is-live" : ""}${failed ? " is-failed" : ""}${open ? " is-open" : ""}`} id={`tool-${item.id}`} data-tool-id={item.id} data-testid="tool-row" data-outcome={sentence.failed ? "fail" : undefined} data-category={scriptChips.length === 1 ? leadKind.category : item.category} data-tool={item.name} data-status={item.status}>
      <div className="drow tool-line">
        <div className="tool-row-line">
          <button
            type="button"
            className="drow-head tool-head process-row-head"
            aria-expanded={open}
            aria-label={label}
            onClick={() => setOpen(!open)}
          >
            {lines ? (
              // The line skin: the icon alone, no chip around it, as the flat list drew it.
              <span className="tool-plain-lead" aria-hidden="true">
                {running ? <Spinner size={13} /> : <ToolIcon {...rowMark(leadKind)} size={14} />}
              </span>
            ) : leadStack ? (
              <span className="kind-stack" data-testid="kind-stack" aria-hidden="true">
                {leadStack.shown.map((chip) => (
                  <KindChip key={chip.key} kind={chip} />
                ))}
                {leadStack.more > 0 ? <span className="kind-chip kind-more" title={`${leadStack.more} more kinds of tool`}>+{leadStack.more}</span> : null}
              </span>
            ) : (
              <KindChip kind={leadKind} running={lines && running} />
            )}
            <span className="tool-sentence">
              <span className="tool-verb">{sentence.verb}</span>
              {sentence.target ? <> <span className={sentence.code ? "tool-target is-code" : "tool-target"}>{sentence.target}</span></> : null}
              {sentence.rest ? (sentence.rest.startsWith(":") ? sentence.rest : <> {sentence.rest}</>) : null}
              {sentence.error ? (
                <span className="tool-error" data-testid="tool-error">
                  {sentence.error}
                </span>
              ) : null}
            </span>
            <span className="tool-facts">
              {/* One danger chip, and only when the counts do not already carry it: a failure with an exit code
                  says "exit 1" in red, and a second "failed" beside it is the same fact twice. */}
              {outcomeFailed && !saysFailed && !exitFact ? <span className="tool-outcome">failed</span> : null}
              {item.diffStat ? <span className="drow-aside"><DiffBadge added={item.diffStat.added} removed={item.diffStat.removed} /></span> : sentence.facts.length > 0 ? <span className="tool-fact">{sentence.facts.map((fact, i) => <Fragment key={i}><span className={(sentence.failed || kind.script) && /\bfailed\b/i.test(fact) ? "is-failed" : /^exit \d+$/i.test(fact) ? "tool-exit" : undefined}>{fact}</span>{i < sentence.facts.length - 1 ? " · " : null}</Fragment>)}</span> : null}
              {time ? <span className="tool-time"><Rolling text={time} /></span> : null}
            </span>
            {/* One mark at the row's end, and only while it matters. A running call spins; a failed one keeps one
                small muted mark, because the agent reads the error and corrects it in the same turn, so the row
                states the fact without asking for anything. A call that finished cleanly draws nothing, but the
                slot stays, so the rows' columns never move. */}
            <span className="tool-status" role="img" aria-label={outcomeFailed ? "failed" : status}>
              {running ? <Spinner size={14} /> : outcomeFailed ? <IconAlertCircle size={12} /> : null}
            </span>
            <IconChevronDown size={14} className="fold-chevron tool-chevron" />
          </button>
        </div>
        {progress ? <TestMeter progress={progress} /> : null}
        <Collapse open={open} unfurl fill>
          <div className="drow-body">
            {item.subagents ? (
              <AgentsCard item={item} renderItem={(it) => <ProcessItem item={it} workspace={workspace} />} />
            ) : watchedJobs ? (
              <div className="tool-jobs">
                {watchedJobs.map((job) => (
                  <JobCard key={job.id} job={job} variant="flat" />
                ))}
              </div>
            ) : (
              <div className="tool-body">
                {/* A picture the call returned (a read of a screenshot): the same numbered thumbnails a prompt's
                    images get, opening in the same viewer, since the row is where the call's result lives. */}
                {item.images && item.images.length > 0 ? (
                  <div className="tool-images">
                    <SentImages images={item.images} />
                  </div>
                ) : null}
                <ToolBody item={item} workspace={workspace} bare />
                {/* Only when there is more than the panel shows: a short output is all here already. */}
                {item.output && (item.truncated || item.output.split("\n").length > FULL_OUTPUT_LINES) ? (
                  <div className="tool-body-foot">
                    <button
                      type="button"
                      className="btn btn-small btn-ghost tool-full"
                      onClick={(e) => {
                        e.stopPropagation();
                        setFull(true);
                      }}
                    >
                      Full output
                    </button>
                  </div>
                ) : null}
              </div>
            )}
          </div>
        </Collapse>
      </div>
      {full ? <OutputPanel title={toolLabel(item.name)} output={item.output ?? ""} onClose={() => setFull(false)} /> : null}
    </div>
  );
});

/** The conversation from before a compaction, for reading. `find` marks a word in it and steps through its places; the thoughts in `opened` start open, so theirs are drawn. */
function EarlierSheet({ workspace, find, opened, onClose }: { workspace: string; find?: string; opened?: Record<string, boolean>; onClose: () => void }) {
  // Its rows keep an open state of their own: an id here can be one on the page behind.
  const [rowOpen, setRowOpen] = useState<Record<string, boolean>>(opened ?? {});
  const rows = useMemo(() => ({ values: rowOpen, set: (id: string, open: boolean) => setRowOpen((prev) => ({ ...prev, [id]: open })) }), [rowOpen]);
  return (
    <RowOpenContext.Provider value={rows}>
      <TranscriptSheet
        path="/earlier"
        label="Earlier conversation"
        icon={<IconArchive size={15} />}
        title="Earlier conversation"
        detail="Before the compaction, for reading only"
        prompt="You"
        empty="The session holds nothing from before the compaction."
        {...(find ? { find } : {})}
        renderItem={(it) => (it.kind === "user" ? it.images?.length ? <SentImages images={it.images} /> : null : <ProcessItem item={it} workspace={workspace} />)}
        onClose={onClose}
      />
    </RowOpenContext.Provider>
  );
}

function CompactionDivider({ item, workspace }: { item: NoticeItem; workspace: string }) {
  const [reading, setReading] = useState(false);
  const title = item.text.startsWith("Earlier") ? "Earlier conversation compacted" : item.text;
  // A separator's children are not read out, so one that holds a button is a group.
  return (
    <div className="compaction-marker" role={item.earlier ? "group" : "separator"} aria-label={title} data-testid="compaction-marker">
      <IconArchive size={14} />
      <span className="compaction-title">{title}</span>
      <span className="compaction-detail">The agent continued from a summary</span>
      {item.earlier ? (
        <button type="button" className="link-btn compaction-earlier" onClick={() => setReading(true)}>
          Show earlier conversation
        </button>
      ) : null}
      {reading ? <EarlierSheet workspace={workspace} onClose={() => setReading(false)} /> : null}
    </div>
  );
}

/** The harness has no success item yet: the current chat's operation is live. */
function CompactionLive() {
  return (
    <div className="compaction-live" role="status" data-testid="compaction-live">
      <Spinner size={13} />
      <span>Compacting context…</span>
    </div>
  );
}

function FallbackCard({ id, fallback }: { id: string; fallback: NonNullable<NoticeItem["fallback"]> }) {
  const chatId = useContext(ChatIdContext);
  const openChat = useContext(OpenChatContext);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const now = useNow(fallback.resetsAt !== null, 1000);
  const canWait = fallback.resetsAt !== null && fallback.resetsAt > now;
  const answer = async (action: "handoff" | "wait") => {
    if (!chatId || busy) return;
    setBusy(true);
    setError(null);
    try {
      const reply = await api<{ chatId?: string }>(`/api/chats/${encodeURIComponent(chatId)}/fallback`, { body: { id, action } });
      if (reply.chatId) openChat?.(reply.chatId);
    } catch (error) {
      setError(errorText(error));
    } finally {
      setBusy(false);
    }
  };
  return (
    <section className="approval-card fallback-card" aria-label="Usage limit reached">
      <header className="approval-strip"><IconWarning size={14} /> Usage limit reached</header>
      <p className="approval-message">{canWait ? `The limit resets ${resetsIn(fallback.resetsAt, now)}.` : "No upcoming reset time is known."}</p>
      {error ? <p className="approval-message" role="alert">{error}</p> : null}
      <div className="approval-actions">
        <button type="button" className="btn approval-deny" disabled={!canWait || busy} onClick={() => void answer("wait")}>Wait until reset</button>
        <button type="button" className="btn btn-primary approval-approve" disabled={busy} onClick={() => void answer("handoff")}>Continue with {fallback.target}</button>
      </div>
    </section>
  );
}

/** A background task's end among the calls: the call row's own markup (so every tool style draws it), with nothing to open. */
function JobEndRow({ item, sentence }: { item: NoticeItem; sentence: NonNullable<ReturnType<typeof jobEndSentence>> }) {
  const arrival = useArrival(item.id);
  const lines = useToolStyle() !== "cards";
  const category = sentence.agent ? "agent" : "command";
  return (
    <div className={`tool-row is-told${arrival}`} data-testid="job-end-row" data-outcome={sentence.failed ? "fail" : undefined} data-category={category} title={item.text}>
      <div className="drow tool-line">
        <div className="tool-row-line">
          <div className="drow-head tool-head process-row-head">
            {lines ? <span className="tool-plain-lead" aria-hidden="true"><ToolIcon category={category} size={14} /></span> : <KindChip kind={{ key: category, category }} />}
            <span className="tool-sentence">
              <span className="tool-verb">{sentence.verb}</span> <span className="tool-target">{sentence.target}</span>
              {sentence.rest ? ` ${sentence.rest}` : null}
              {sentence.error ? <span className="tool-error">{sentence.error}</span> : null}
            </span>
            <span className="tool-facts">
              <span className="tool-fact">{sentence.facts.map((fact, i) => <Fragment key={fact}>{i > 0 ? " · " : null}<span className={fact.startsWith("exit") ? "tool-exit" : undefined}>{fact}</span></Fragment>)}</span>
            </span>
            {/* The status and chevron slots stay, empty but for a failure's mark, so the facts keep the rows' column. */}
            <span className="tool-status" aria-hidden="true">{sentence.failed ? <IconAlertCircle size={12} /> : null}</span>
            <span className="tool-chevron" aria-hidden="true" />
          </div>
        </div>
      </div>
    </div>
  );
}

/** `among`: a row of the work, between calls. It is part of the record there, so it has no dismiss. */
function NoticeRow({ item, workspace, among = false }: { item: NoticeItem; workspace: string; among?: boolean }) {
  const openChat = useContext(OpenChatContext);
  const raiseBudget = useContext(RaiseBudgetContext);
  const bringBack = useContext(BringBackContext);
  const [dismissed, setDismissed] = useState(false);
  // Every hook runs before the first early return: dismissing re-renders this row with `dismissed` set, and a
  // hook after `return null` made React throw "rendered fewer hooks", which blanked the whole app.
  const arrival = useArrival(item.id);
  // Hide this row only for the current view; never mutate the harness transcript.
  if (item.fallback) return <FallbackCard id={item.id} fallback={item.fallback} />;
  if (isCompactionNotice(item)) return <CompactionDivider item={item} workspace={workspace} />;
  if (dismissed) return null;
  const ended = among && !item.detail ? jobEndSentence(item.text) : null;
  if (ended) return <JobEndRow item={item} sentence={ended} />;
  const icon = item.level === "error" ? <IconWarning size={14} /> : item.level === "warning" ? <IconWarning size={14} /> : <IconInfo size={14} />;
  // An extension's message (a memory recall, say): just its label, opening to the full text.
  if (item.detail) {
    return (
      <div className={`notice-row notice-detail${arrival}`} data-testid="extension-message">
        <DisclosureRow icon={icon} title={item.title ?? "Extension"} rowId={item.id}>
          {item.detailFormat === "markdown" ? (
            <div className="notice-markdown">
              <Markdown text={item.detail} />
            </div>
          ) : (
            <pre className="thought-body">{item.detail}</pre>
          )}
        </DisclosureRow>
      </div>
    );
  }
  // A notice that names a chat (where a handoff went) opens it, where there is somewhere to open it.
  const chatId = item.chatId;
  return (
    <div className={`notice-row notice-${item.level}${arrival}`} role={item.level === "error" ? "alert" : undefined}>
      <span className="notice-icon">{icon}</span>
      <span className="notice-text">{item.text}</span>
      {openChat !== null && chatId !== undefined ? (
        <button type="button" className="notice-open" onClick={() => openChat(chatId)} aria-label="Open the chat this one continued in">
          Open
        </button>
      ) : null}
      {item.action !== undefined && item.action.kind === "bring-back" && bringBack !== null && chatId !== undefined ? (
        <button type="button" className="notice-open" onClick={() => bringBack(chatId)} aria-label="Bring back the work this chat did there as a ref">
          {BRING_BACK}
        </button>
      ) : null}
      {item.action !== undefined && item.action.kind === "raise-budget" && raiseBudget !== null ? (
        <button type="button" className="notice-open" onClick={() => raiseBudget(item.action as NoticeAction)} aria-label="Raise budget: open the editor at its spend caps">
          Raise budget
        </button>
      ) : null}
      {!among ? (
        <button type="button" className="icon-btn notice-dismiss" aria-label="Dismiss notice" title="Dismiss notice" onClick={() => setDismissed(true)}>
          <IconX size={12} />
        </button>
      ) : null}
    </div>
  );
}

function RequestRow({ item }: { item: RequestItem }) {
  const arrival = useArrival(item.id);
  const outcome = item.outcome ?? "Waiting for you…";
  const tone = /Denied|Cancelled|Dismissed/.test(outcome) ? "warn" : undefined;
  // Waiting, the card below is the state ("Waiting for approval", the whole title, the decisions): the row need
  // only name what is being asked about, with a still amber dot for a mark — the card already pulses, and a
  // spinner here would say a run is going while the run waits on a person. Answered, the row is the record, so
  // it says the outcome it took.
  const waiting = item.outcome === undefined;
  return (
    <div className={`request-row${arrival}`} id={`request-${item.request.id}`} data-request-id={item.request.id} data-testid="request-row">
      <DisclosureRow
        icon={item.outcome ? (tone ? <IconX size={14} /> : <IconCheck size={14} />) : <span className="request-wait-dot" aria-hidden="true" />}
        title={item.request.kind === "form" ? "Form" : item.request.kind === "confirm" || item.request.options?.includes("Approve") ? "Approval" : "Question"}
        summary={
          waiting ? (
            <span data-testid="request-subject">{requestSubject(item.request.title)}</span>
          ) : (
            <>
              {firstLine(item.request.title)} <span className="request-outcome">→ {outcome}</span>
            </>
          )
        }
        {...(tone ? { tone } : {})}
        rowId={item.id}
      >
        <pre className="thought-body">
          {[item.request.title, item.request.message, item.denialReason ? `Denial reason: ${item.denialReason}` : undefined].filter(Boolean).join("\n\n")}
        </pre>
      </DisclosureRow>
    </div>
  );
}

/** Thinking and interim text between tool calls. Thinking always folds into a Thought row, however much it looks like prose. */
function ProcessAssistant({ item, thoughtOnly = false }: { item: AssistantItem; thoughtOnly?: boolean }) {
  const arrival = useArrival(item.id);
  // A reply between tool calls is drawn as a reply after its stretch of work; here only its thought.
  const text = !thoughtOnly && saysSomething(item.text);
  const thinking = item.thinking.trim();
  if (!text && !thinking) return null;
  return (
    <div className={`process-step${arrival}`}>
      {/* A thought between calls has a clock: its item's own span, from its first token to the call that followed. */}
      {thinking ? <ThoughtRow id={item.id} thinking={thinking} streaming={item.streaming && !text} at={item.at} endedAt={item.endedAt} /> : null}
      {text ? (
        <div className="process-text">
          <Markdown text={item.text} />
        </div>
      ) : null}
    </div>
  );
}

export function ProcessItem({ item, workspace, thoughtOnly = false }: { item: ChatItem; workspace: string; thoughtOnly?: boolean }) {
  switch (item.kind) {
    case "assistant":
      return <ProcessAssistant item={item} thoughtOnly={thoughtOnly} />;
    case "tool":
      return <ToolRow item={item} workspace={workspace} />;
    case "notice":
      return <NoticeRow item={item} workspace={workspace} among />;
    case "request":
      return <RequestRow item={item} />;
    default:
      return null;
  }
}

/** A prompt's or a call's images as numbered thumbnails, opening in the viewer. */
function SentImages({ images }: { images: ImageRef[] }) {
  const [viewing, setViewing] = useState<number | null>(null);
  const [sizes, setSizes] = useState<Record<number, { width: number; height: number }>>({});
  // A picture the server no longer holds (it keeps a budget of the newest, and a restart empties it) answers 404.
  // Its thumbnail goes rather than standing there as a broken picture; with every one gone, the row shows none.
  const [gone, setGone] = useState<ReadonlySet<number>>(new Set());
  const thumbs = useRef(new Map<number, HTMLElement>());
  const view = images.map((ref, i) => ({ src: `/api/images/${ref.id}`, width: sizes[i]?.width ?? null, height: sizes[i]?.height ?? null }));
  const shown = images.map((_, i) => i).filter((i) => !gone.has(i));
  if (shown.length === 0) return null;
  return (
    <>
      <ul className={`sent-images${shown.length === 1 ? " is-single" : ""}`} aria-label="Images">
        {shown.map((i) => {
          const ref = images[i] as ImageRef;
          const size = imageSize(view[i] as { width: number | null; height: number | null });
          return (
            <li key={`${i}:${ref.id}`} className="sent-image">
              <button
                type="button"
                className="sent-image-open"
                aria-label={`View image #${i + 1}`}
                ref={(el) => {
                  if (el) thumbs.current.set(i, el);
                  else thumbs.current.delete(i);
                }}
                onClick={() => setViewing(i)}
              >
                <img
                  src={view[i]?.src}
                  alt={`Image #${i + 1}`}
                  loading="lazy"
                  onLoad={(e) => {
                    const { naturalWidth: width, naturalHeight: height } = e.currentTarget;
                    setSizes((s) => (s[i] ? s : { ...s, [i]: { width, height } }));
                  }}
                  onError={() => setGone((g) => (g.has(i) ? g : new Set(g).add(i)))}
                />
              </button>
              <span className="image-label" aria-hidden="true">
                <strong>#{i + 1}</strong>
                {size ? <span>{size}</span> : null}
              </span>
            </li>
          );
        })}
      </ul>
      {viewing !== null ? (
        <ImageViewer
          images={shown.map((i) => view[i] as { src: string; width: number | null; height: number | null })}
          start={Math.max(0, shown.indexOf(viewing))}
          thumbnail={(at) => thumbs.current.get(shown[at] ?? -1) ?? null}
          onClose={() => setViewing(null)}
        />
      ) : null}
    </>
  );
}

/** Retry and Edit replace a prompt in place (where the harness can), else branch from before it; App does the work. */
export interface PromptActions {
  /** The chat replaces prompts in place rather than branching. */
  inPlace: boolean;
  retry: (through: number, item: UserItem) => void;
  /** Resolves true once the edited prompt went out (the editor then closes). */
  edit: (through: number, item: UserItem, text: string, undoFiles: boolean) => Promise<boolean>;
}

function PromptEditor({
  item,
  hasCheckpoint,
  inPlace,
  onSend,
  onCancel,
}: {
  item: UserItem;
  hasCheckpoint: boolean;
  inPlace: boolean;
  onSend: (text: string, undoFiles: boolean) => Promise<boolean>;
  onCancel: () => void;
}) {
  const [text, setText] = useState(item.text);
  const [undoFiles, setUndoFiles] = useState(hasCheckpoint);
  const [sending, setSending] = useState(false);
  const ref = useRef<HTMLTextAreaElement>(null);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${Math.min(el.scrollHeight, window.innerHeight * 0.5)}px`;
  }, [text]);
  useEffect(() => {
    const el = ref.current;
    el?.focus();
    el?.setSelectionRange(el.value.length, el.value.length);
  }, []);
  const send = async () => {
    if (!text.trim() || sending) return;
    setSending(true);
    if (!(await onSend(text, undoFiles))) setSending(false);
  };
  return (
    <div className="prompt-editor">
      <textarea
        ref={ref}
        className="prompt-editor-input"
        aria-label="Edit message"
        value={text}
        onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Escape") {
            e.preventDefault();
            onCancel();
          } else if (e.key === "Enter" && isModKey(e)) {
            e.preventDefault();
            void send();
          }
        }}
      />
      <div className="prompt-editor-foot">
        {hasCheckpoint ? (
          <label className="prompt-editor-check">
            <input type="checkbox" checked={undoFiles} onChange={(e) => setUndoFiles(e.target.checked)} />
            Undo file changes from here too
          </label>
        ) : (
          <span className="prompt-editor-note">{inPlace ? "Replaces this message and everything after it" : "Sends as a new branch; this chat stays as it is"}</span>
        )}
        <button type="button" className="btn btn-small btn-ghost" onClick={onCancel} disabled={sending}>
          Cancel
        </button>
        <button type="button" className="btn btn-small btn-primary" onClick={() => void send()} disabled={sending || !text.trim()}>
          {sending ? "Sending…" : "Send"}
        </button>
      </div>
    </div>
  );
}

function UserPrompt({
  item,
  through,
  canBranch,
  hasCheckpoint,
  actions,
}: {
  item: UserItem;
  through: number;
  /** Retry and Edit are offered (the agent is idle, and the chat can branch here). */
  canBranch: boolean;
  hasCheckpoint: boolean;
  actions: PromptActions;
}) {
  const reaction = isEmojiOnly(item.text);
  const [editing, setEditing] = useState(false);
  const [retried, setRetried] = useState(0);
  const [sheet, setSheet] = useState(false);
  const press = useLongPress(() => setSheet(true));
  // A link that opens a new chat with this prompt ready to read and send (prompt-link.ts).
  const copyLink = () => navigator.clipboard?.writeText(promptLink(window.location.origin, item.text));
  const arrival = useArrival(item.id);
  const bubble = useRef<HTMLDivElement>(null);
  // The first prompt of a chat a start screen just sent: its words lift out of that screen's box (morph.ts) and
  // gather a bubble as they go. It mounts with the chat, so it is no arrival (useArrival); the handoff is the sign.
  useLayoutEffect(() => {
    const key = `start-prompt:${item.text.trim()}`;
    if (!pending(key)) return;
    const el = bubble.current;
    const small = handheld();
    const run = land(key, el, { spring: true, duration: small ? 300 : 460, delay: small ? 0 : 40, from: { opacity: 0.6 } });
    if (!run || !el) return;
    el.classList.add("is-lifting");
    const done = () => el.classList.remove("is-lifting");
    run.addEventListener("finish", done);
    run.addEventListener("cancel", done);
  }, []);
  // Only an actually drained queue item's server-assigned ID gets a handoff. Equal words cannot invent one.
  useEffect(() => {
    if (!arrival || !item.queueId) return;
    return claimLanding(item.queueId, (spot) => {
      const el = bubble.current;
      if (!el || motionOff()) return;
      // The default turn-in starts 6px below the destination. A queue flight
      // replaces that entrance, so measure the untransformed bubble.
      for (const animation of el.getAnimations()) {
        if (animation instanceof CSSAnimation && animation.animationName === "turn-in") animation.cancel();
      }
      const target = el.getBoundingClientRect();
      const from: Box = { left: spot.left, top: spot.top, width: target.width, height: target.height };
      // Existing morph spring (380 ms). The queue's visible row is not an accessible duplicate: only the bubble remains.
      glide(from, el, { id: "morph:queue", duration: 380, spring: true, from: { opacity: 0.6 } });
      el.classList.add("is-landed");
      window.setTimeout(() => el.classList.remove("is-landed"), 1800);
    });
  }, [arrival, item.queueId]);
  // A long press on a phone: the hover actions as a sheet a thumb can use.
  const sheetActions: SheetAction[] = [
    ...(canBranch
      ? [
          { label: "Retry", icon: <IconRefresh size={16} />, run: () => actions.retry(through, item) },
          { label: "Edit", icon: <IconEdit size={16} />, run: () => setEditing(true) },
        ]
      : []),
    { label: "Copy", icon: <IconCopy size={16} />, run: () => void navigator.clipboard?.writeText(item.text) },
    { label: "Copy prompt link", icon: <IconLink size={16} />, run: () => void copyLink() },
  ];
  return (
    // A steer or follow-up sent while a run was going is an ordinary prompt bubble: it is what the user said, so it reads as such.
    <div className={`turn-prompt${arrival}${editing ? " is-editing" : ""}`}>
      {sheet ? <ActionSheet title={item.at ? `Message · ${formatWhen(item.at)}` : "Message"} actions={sheetActions} onClose={() => setSheet(false)} /> : null}
      <div className="bubble-stack">
        {item.images?.length ? <SentImages images={item.images} /> : null}
        {editing ? (
          <PromptEditor
            item={item}
            hasCheckpoint={hasCheckpoint}
            inPlace={actions.inPlace}
            onCancel={() => setEditing(false)}
            onSend={async (text, undoFiles) => {
              const ok = await actions.edit(through, item, text, undoFiles);
              if (ok) setEditing(false);
              return ok;
            }}
          />
        ) : (
          // An emoji-only prompt is a reaction: small and round, still an ordinary message.
          <div ref={bubble} className={reaction ? "reaction" : "bubble"} data-testid={reaction ? "reaction" : "user-prompt"} data-queue-id={item.queueId} {...press}>
            {reaction ? (
              <span className="reaction-emoji">{item.text.trim()}</span>
            ) : (
              quoteParts(withoutImageNotes(item.text)).map((part, i) =>
                part.quote ? (
                  <blockquote key={i} className="bubble-quote">
                    {part.text}
                  </blockquote>
                ) : (
                  <span key={i} className="bubble-text">
                    <LinkifiedText text={part.text} />
                  </span>
                ),
              )
            )}
          </div>
        )}
        {item.imageCount && item.imageCount > (item.images?.length ?? 0) ? (
          <span className="bubble-meta bubble-images">
            <IconImage size={13} /> {item.images?.length ? `+${item.imageCount - item.images.length} more` : `${item.imageCount} ${item.imageCount === 1 ? "image" : "images"}`}
          </span>
        ) : null}
        {!editing ? (
          <div className="prompt-actions" data-testid="prompt-actions">
            {item.at ? (
              <span className="prompt-time" title={formatFullWhen(item.at)}>
                {formatWhen(item.at)}
              </span>
            ) : null}
            {item.source ? (
              <span className="prompt-source" title={item.source === "guest" ? "Released from a guest link by this chat's owner, not typed here" : "Sent by another agent or a routine, not typed here"}>
                {item.source}
              </span>
            ) : null}
            {canBranch ? (
              <>
                <button
                  type="button"
                  className="ghost-icon"
                  aria-label="Retry"
                  title={actions.inPlace ? "Retry: run this again, replacing what followed (files stay as they are)" : "Retry: run this again as a new branch (files stay as they are)"}
                  onClick={() => {
                    setRetried((n) => n + 1);
                    actions.retry(through, item);
                  }}
                >
                  {/* Keyed by the press count, so each press starts the half turn over. */}
                  <span key={retried} className={retried > 0 ? "turn-once" : undefined} aria-hidden="true">
                    <IconRefresh size={14} />
                  </span>
                </button>
                <button
                  type="button"
                  className="ghost-icon"
                  aria-label="Edit"
                  title={actions.inPlace ? "Edit: change this and run it again, replacing what followed" : "Edit: change this and run it as a new branch"}
                  onClick={() => setEditing(true)}
                >
                  <IconEdit size={14} />
                </button>
              </>
            ) : null}
            <CopyButton label="Copy message" title="Copy" icon={<IconCopy size={14} />} onCopy={() => navigator.clipboard?.writeText(item.text)} />
            <CopyButton label="Copy prompt link" doneLabel="Link copied" title="Copy a link that opens a new chat with this prompt, ready to send" icon={<IconLink size={14} />} onCopy={copyLink} />
          </div>
        ) : null}
      </div>
    </div>
  );
}

/** Reply writes into the main pane's composer (`addToDraft`), so only an answer in that pane offers it: not a side chat's, nor a room's run. */
const ReplyContext = createContext(false);

function Answer({
  item,
  through,
  canFork,
  onFork,
  canRestore,
  onRestore,
  timing = null,
  turnMarkdown,
  onTiming,
  onOpinion,
  onSideThread,
}: {
  item: AssistantItem;
  through: number;
  canFork: boolean;
  onFork: (through: number) => void;
  /** Ask another harness about this turn; absent where there is none to ask. */
  onOpinion?: ((through: number) => void) | undefined;
  /** Ask a side question about this turn (a chat of its own, beside this one); absent in a pane without room. */
  onSideThread?: ((through: number) => void) | undefined;
  /** The files as they were before this turn's prompt can be put back. */
  canRestore: boolean;
  onRestore: (through: number) => void;
  /** How fast the turn went ("24s · first token 1.2s"), shown after the time it was written; null when nothing is known. */
  timing?: string | null;
  /** The whole turn (prompt, work, answer) as Markdown, for pasting into an issue; null where there is no prompt to copy it with. */
  turnMarkdown?: (() => string) | null;
  /** Opens the turn's Timing view. Absent where there is no turn to time. */
  onTiming?: () => void;
}) {

  const copyTurn = () => navigator.clipboard?.writeText(turnMarkdown?.() ?? "");
  const readingId = useReading();
  const canSpeak = useSpeakAvailable();
  const speaking = canSpeak && readingId === item.id;
  const toggleSpeak = () => toggleReading(item.id, item.text);
  const canReply = useContext(ReplyContext);
  const answeredAt = item.endedAt ?? item.at;
  const [sheet, setSheet] = useState(false);
  const press = useLongPress(() => {
    if (!item.streaming && item.text) setSheet(true);
  });
  const stopped = item.error === "Stopped";
  const arrival = useArrival(item.id);
  const sheetActions: SheetAction[] = [
    { label: "Copy", icon: <IconCopy size={16} />, run: () => void navigator.clipboard?.writeText(item.text) },
    ...(canSpeak ? [{ label: speaking ? "Stop reading" : "Read aloud", icon: speaking ? <IconStop size={16} /> : <IconSpeaker size={16} />, run: toggleSpeak }] : []),
    ...(turnMarkdown ? [{ label: "Copy turn as Markdown", icon: <IconFile size={16} />, run: () => void copyTurn() }] : []),
    // Selecting a passage to quote is fiddly on a phone; this quotes the whole reply.
    { label: "Quote in message", icon: <IconEdit size={16} />, run: () => addToDraft(asQuote(item.text)) },
    ...(onTiming ? [{ label: "Timing", icon: <IconClock size={16} />, run: onTiming }] : []),
    ...(onOpinion ? [{ label: "Second opinion", icon: <IconSpark size={16} />, run: () => onOpinion(through) }] : []),
    ...(onSideThread ? [{ label: "Ask about this turn", icon: <IconSidebar size={16} />, run: () => onSideThread(through) }] : []),
    ...(canFork ? [{ label: "Fork from here", icon: <IconFork size={16} />, run: () => onFork(through) }] : []),
    ...(canRestore ? [{ label: "Undo file changes from here", icon: <IconUndo size={16} />, run: () => onRestore(through) }] : []),
  ];
  // What the row keeps is what a reader does with a reply; everything else is one ⋯ away (and on the sheet above).
  const more: SheetAction[] = [
    ...(onTiming ? [{ label: "Timing", icon: <IconClock size={14} />, run: onTiming }] : []),
    ...(onSideThread ? [{ label: "Ask about this turn", icon: <IconSidebar size={14} />, run: () => onSideThread(through) }] : []),
    ...(onOpinion ? [{ label: "Second opinion", icon: <IconSpark size={14} />, run: () => onOpinion(through) }] : []),
    ...(canFork ? [{ label: "Fork from here", icon: <IconFork size={14} />, run: () => onFork(through) }] : []),
    ...(canRestore ? [{ label: "Undo file changes from here", icon: <IconUndo size={14} />, run: () => onRestore(through) }] : []),
  ];
  // The menu is placed against the button's box, the way the sidebar's row menus are, so it opens upward from a row
  // that is often at the bottom of the conversation.
  const moreButton = useRef<HTMLButtonElement>(null);
  const [at, setAt] = useState<DOMRect | null>(null);
  // Kept mounted, at the box it opened from, through its exit.
  const menu = usePane(at);
  const menuBox = useRef<HTMLDivElement>(null);
  // Focus stays on the button when the list opens, so Escape is heard on the page rather than inside the list.
  useDismiss(menuBox, at !== null, () => setAt(null), { escape: true, escapeFocus: () => moreButton.current?.focus() });
  return (
    <div className={`answer${arrival}${item.streaming ? " is-streaming" : ""}`} data-testid="answer" {...press}>
      {sheet ? <ActionSheet title={timing ? `Reply · ${timing}` : "Reply"} actions={sheetActions} onClose={() => setSheet(false)} /> : null}

      {item.text ? <div className="answer-prose"><Markdown text={item.text} allowRun={!item.streaming} streaming={item.streaming} /></div> : null}
      {item.streaming && !item.text ? <span className="typing" aria-label="Writing">…</span> : null}
      {stopped ? <span className="stopped-pill">Stopped</span> : null}
      {item.error && !stopped ? <p className="answer-error">{item.error}</p> : null}
      {!item.streaming && item.text ? (
        <div className="answer-actions">
          <CopyButton label="Copy reply" icon={<IconCopy size={14} />} onCopy={() => navigator.clipboard?.writeText(item.text)} />
          {canReply ? (
            <button type="button" className="ghost-icon" aria-label="Reply" title="Reply: quote this in your message" onClick={() => addToDraft(replyQuote(item.text))}>
              <IconReply size={14} />
            </button>
          ) : null}
          {canSpeak ? (
            <button
              type="button"
              className={`ghost-icon${speaking ? " is-on" : ""}`}
              aria-label={speaking ? "Stop reading" : "Read aloud"}
              aria-pressed={speaking}
              title={speaking ? "Stop reading" : "Read aloud"}
              onClick={toggleSpeak}
            >
              {speaking ? <IconStop size={14} /> : <IconSpeaker size={14} />}
            </button>
          ) : null}
          {turnMarkdown ? (
            <CopyButton
              label="Copy turn as Markdown"
              doneLabel="Turn copied"
              title="Copy this turn as Markdown: the prompt, a line per tool call, and the answer"
              icon={<IconFile size={14} />}
              onCopy={copyTurn}
            />
          ) : null}
          {/* The rest leave the row: five more 32px buttons made seven, and seven quiet icons read as a toolbar over
              the reply. They are one ⋯ away, in the same list the sidebar's row menus use. */}
          {more.length > 0 ? (
            <div className="menu answer-menu" ref={menuBox}>
              <button
                ref={moreButton}
                type="button"
                className={`ghost-icon${at ? " is-open" : ""}`}
                aria-label="More actions for this reply"
                aria-haspopup="true"
                aria-expanded={at !== null}
                title="More actions"
                onClick={() => setAt(at ? null : (moreButton.current?.getBoundingClientRect() ?? null))}
              >
                <IconMore size={14} />
              </button>
              {menu.render && menu.value ? (
                <>
                  {at ? <div className="menu-backdrop" aria-hidden="true" onClick={() => setAt(null)} /> : null}
                  <ul
                    className={`menu-list answer-menu-list${at ? "" : " is-leaving"}`}
                    role="menu"
                    aria-label="More actions for this reply"
                    style={{
                      position: "fixed",
                      left: Math.max(8, Math.min(menu.value.left, window.innerWidth - 240)),
                      // .menu-list hangs from its trigger's right edge; with a left as well, a fixed list would
                      // stretch from here to the edge of the window.
                      right: "auto",
                      maxHeight: "min(360px, calc(100vh - 16px))",
                      overflowY: "auto",
                      // Under half the screen the list hangs below the row; lower down, where a reply's actions usually
                      // sit, it rises above them. top must be "auto" in that case: .menu-list's CSS top would
                      // otherwise keep the fixed list below the viewport.
                      ...(menu.value.top > window.innerHeight / 2
                        ? { top: "auto", bottom: window.innerHeight - menu.value.top + 6 }
                        : { top: menu.value.bottom + 6, bottom: "auto" }),
                    }}
                  >
                    {more.map((action) => (
                      <li key={action.label}>
                        <button
                          type="button"
                          role="menuitem"
                          onClick={() => {
                            setAt(null);
                            action.run();
                          }}
                        >
                          {action.icon}
                          {action.label}
                        </button>
                      </li>
                    ))}
                  </ul>
                </>
              ) : null}
            </div>
          ) : null}
          {answeredAt ? (
            <span className="answer-time" title={formatFullWhen(answeredAt)}>
              {formatWhen(answeredAt)}
            </span>
          ) : null}
          {timing ? (
            <span className="answer-timing" data-testid="answer-timing">
              <span className="answer-timing-full">{timing}</span><span className="answer-timing-short">{timing.split(" · ")[0]}</span>
            </span>
          ) : null}
        </div>
      ) : null}
    </div>
  );
}

/** "+42 −7", added in the diff's green and removed in its red; a "+" after a number marks a lower bound (an edit that reported no count). */
function ChangeCounts({ stat, withFiles = false }: { stat: ChangeStat; withFiles?: boolean }) {
  const more = stat.partial ? "+" : "";
  return (
    <span className="diff-stat change-stat" data-testid="change-stat" aria-label={changeStatLabel(stat, withFiles)}>
      {stat.added > 0 ? <span className="diff-added">+{stat.added}{more}</span> : null}
      {stat.added > 0 && stat.removed > 0 ? " " : null}
      {stat.removed > 0 ? <span className="diff-removed">−{stat.removed}{more}</span> : null}
      {withFiles && stat.files > 0 ? <span className="change-files"> · {stat.files} {stat.files === 1 ? "file" : "files"}</span> : null}
    </span>
  );
}

/**
/**
 * The files a turn changed, as one small card under its answer: how many and how much on its head, the paths
 * under that, and the way into the review panel beside them. A long list shows four and keeps the rest behind
 * one more click, so a turn that touched twelve files still reads as a card and not as a wall.
 */
function ChangedFiles({ id, files, workspace, stat, lines, onReview }: { id: string; files: string[]; workspace: string; stat: ChangeStat | null; lines: Record<string, { added: number; removed: number }>; onReview?: (() => void) | undefined }) {
  // Each row keeps the path it was given: the counts are keyed by that path, and the row shows the project-relative one.
  const rows = files.map((path) => ({ path, rel: relativePath(path, workspace) }));
  const [open, setOpen] = useRowOpen(id, false);
  const shown = open ? rows : rows.slice(0, 4);
  const rest = rows.length - shown.length;
  return (
    <div className="changed-files" data-testid="changed-files">
      <div className="changed-card">
        <div className="changed-head">
          <IconEdit size={13} aria-hidden="true" />
          <span className="changed-title">
            Edited {rows.length} {rows.length === 1 ? "file" : "files"}
          </span>
          {stat ? <ChangeCounts stat={stat} /> : null}
          {onReview ? (
            <button type="button" className="btn btn-small changed-review" title="Open the review panel: the diffs, with comments on the lines" onClick={onReview}>
              Review
            </button>
          ) : null}
        </div>
        <ul className="changed-list">
          {shown.map(({ path, rel }) => {
            // The file's own name carries the row; its folder is context, so it goes quieter.
            const cut = rel.lastIndexOf("/");
            const own = lines[path];
            return (
              <li key={path}>
                <div className="changed-row">
                  <FileLink path={rel}>
                    <IconFile size={13} />
                    <code>
                      {cut > 0 ? <span className="changed-dir">{rel.slice(0, cut + 1)}</span> : null}
                      <span className="changed-base">{rel.slice(cut + 1)}</span>
                    </code>
                  </FileLink>
                </div>
                {/* Its own lines, where a call reported them: scanning four files needs to know which one was a
                    rewrite and which a line, and the head's total says only the sum. */}
                {own ? <DiffBadge added={own.added} removed={own.removed} /> : null}
              </li>
            );
          })}
          {rest > 0 ? (
            <li>
              <button type="button" className="changed-more" aria-expanded={false} onClick={() => setOpen(true)}>
                +{rest} more
              </button>
            </li>
          ) : null}
          {open && rows.length > 4 ? (
            <li>
              <button type="button" className="changed-more" aria-expanded onClick={() => setOpen(false)}>
                Show fewer
              </button>
            </li>
          ) : null}
        </ul>
      </div>
    </div>
  );
}

/**
 * The fold over a turn's work: the whole turn's when no reply came between tool
 * calls, else one stretch of it (`segment`, at `place` among them). The first
 * stretch carries how long the turn took; the last, while the turn runs, the
 * spinner and the live thought; the others name what they ran.
 */
/**
 * Folds a user opened or closed, by fold: a turn whose agent wrote replies between its calls has
 * one fold per stretch of work, and each opens on its own. A fold nobody touched follows its turn.
 */
const FoldContext = createContext<Record<string, boolean>>({});
/**
 * Rows a user opened or closed, by row id. A row is remounted as a turn's parts move between its folds
 * while it streams (the answer's thought from its own step to the fold's end, a stretch from an inline
 * thought to a card), and a state kept inside the row would forget the choice and fold the row back up.
 */
export const RowOpenContext = createContext<{ values: Record<string, boolean>; set: (id: string, open: boolean) => void } | null>(null);
/**
 * Showing another chat from a row inside this one: a notice that names a chat (where a handoff went) offers to open
 * it. Absent where there is no second place to put it, and the row then reads as plain text.
 */
const OpenChatContext = createContext<((chatId: string) => void) | null>(null);
/**
 * Doing the one thing an awui-posted notice offers (a hit budget's "Raise budget"): the app owns the
 * editors, so a row only hands the action back. Absent where there is nothing to open.
 */
const RaiseBudgetContext = createContext<((action: NoticeAction) => void) | null>(null);
/**
 * Bringing a continued-on chat's work back as one ref: the app owns the request and its toast, so the
 * notice row only hands the chat id back. Absent leaves the line plain.
 */
const BringBackContext = createContext<((chatId: string) => void) | null>(null);

/** No choices yet: one object, so a chat that has none keeps the context value it had (and its rows unmoved). */
const NO_ROWS: Record<string, boolean> = {};

/** A row's open state: the user's choice if they made one (in RowOpenContext, so a remount keeps it), else `auto`. */
function useRowOpen(id: string, auto: boolean): [open: boolean, set: (open: boolean) => void, touched: boolean] {
  const store = useContext(RowOpenContext);
  const [own, setOwn] = useState<boolean | undefined>(undefined);
  // Without a store (or an id to keep it under), the row keeps its choice itself, as it always did.
  const chosen = store !== null && id !== "" ? store.values[id] : own;
  const set = useCallback((open: boolean) => (store !== null && id !== "" ? store.set(id, open) : setOwn(open)), [store, id]);
  return [chosen ?? auto, set, chosen !== undefined];
}

/** The phase to show: a new one waits out the hold since the last change (the first shows at once), so fast calls do not flicker. */
function useSteadyPhase(wanted: string): string {
  const [shown, setShown] = useState(wanted);
  const changedAt = useRef(0);
  useEffect(() => {
    if (wanted === shown) return;
    const timer = window.setTimeout(() => {
      changedAt.current = Date.now();
      setShown(wanted);
    }, phaseDelay(changedAt.current, Date.now()));
    return () => window.clearTimeout(timer);
  }, [wanted, shown]);
  return shown;
}

/**
 * The working phase's text. A new phase rises in (the keyed inner span), and the label glides from
 * the old text's width to the new one with a single Web Animation, so what follows it slides rather
 * than jumps. Skipped under reduced motion, which CSS cannot switch off for this.
 */
function PhaseLabel({ phase }: { phase: string }) {
  const box = useRef<HTMLSpanElement>(null);
  const before = useRef(0);
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    el.getAnimations().forEach((a) => a.cancel());
    const to = el.getBoundingClientRect().width;
    const from = before.current;
    before.current = to;
    if (from === 0 || Math.abs(from - to) < 2 || typeof el.animate !== "function" || window.matchMedia("(prefers-reduced-motion: reduce)").matches) return;
    el.animate({ width: [`${from}px`, `${to}px`] }, { duration: 180, easing: getComputedStyle(el).getPropertyValue("--ease-out") || "ease-out" });
  }, [phase]);
  return (
    <span className="phase-glide" ref={box}>
      <span className="phase" role="status" key={phase}>
        {phase || "Working"}
      </span>
    </span>
  );
}

function ProcessFold({
  turn,
  open: turnOpen,
  onToggle,
  workspace,
  segment,
  place,
}: {
  turn: Turn;
  open: boolean;
  onToggle: (id: string, open: boolean) => void;
  workspace: string;
  segment?: WorkSegment;
  place?: "first" | "middle" | "last";
}) {
  const folds = useContext(FoldContext);
  const lines = useToolStyle() !== "cards";
  // Keyed by the stretch of work it holds; a turn's only fold is the turn (Find opens it by that id).
  const foldId = segment?.key ?? turn.id;
  const items = segment?.items ?? turn.process;
  // A fold nobody touched follows its turn: the stretch still running is open, one that ended in a reply folds
  // away as the reply lands. A failed call does not hold it open: the agent reads the error and carries on.
  const open = segment === undefined ? turnOpen : (folds[foldId] ?? segmentStartsOpen(turnOpen, segment));
  const live = turn.live && (place === undefined || place === "last");
  const now = useNow(live);
  const phase = useSteadyPhase(live ? workingPhase(turn, workspace) : "");
  // Held by a question: the status column wears the still amber dot the request row below it wears, not the
  // working mark, so the fold, the row and the card name one state with one mark.
  const waiting = live && waitingOnYou(turn);
  const answerAt = segment ? segment.answerAt : turn.answerAt;
  const toolCount = items.filter((item) => item.kind === "tool").length;
  const stack = iconStack(toolKinds(items));
  // One call is its own card, live or settled: a header saying "Running npm test… · Used 1 tool" over the row that
  // says the same thing would only say it twice. Two or more calls get the header, which carries the phase and clock.
  const single = toolCount === 1 && items.every((item) => item.kind === "tool" || item.kind === "assistant");
  const duration =
    turn.startedAt !== undefined ? formatDuration((turn.live ? now : (turn.endedAt ?? turn.startedAt)) - turn.startedAt) : null;
  const leading = place === undefined || place === "first";
  const compacted = items.some((item) => isCompactionNotice(item));
  const label = live ? <PhaseLabel phase={phase} /> : leading ? (duration ? `Worked for ${duration}` : "Worked") : null;
  const answerThinking = answerAt >= 0 && turn.answer?.thinking ? turn.answer : null;
  // The pill is for a folded fold: a one-call card is open, and its own thought row is in the body.
  const thought = live && !open && !single ? latestThought(turn) : null;
  const bodyId = `fold-${foldId}`;
  // A stretch with no tool and no header to show (a middle stretch of notices between replies)
  // fold keeps its card — its header says "Worked", and Find opens it by that id.
  if (!live && toolCount === 0 && !label) {
    const inlineThought = answerThinking ? <ThoughtRow id={answerThinking.id} thinking={answerThinking.thinking} streaming={answerThinking.streaming && !answerThinking.text} /> : null;
    return (
      <div className="process-inline">
        {items.map((item, i) => (
          <Fragment key={item.id}>
            {i === answerAt ? inlineThought : null}
            <ProcessItem item={item} workspace={workspace} />
          </Fragment>
        ))}
        {answerAt >= items.length ? inlineThought : null}
      </div>
    );
  }
  return (
    <div className={`process process-card${open || single ? " is-open" : ""}${single ? " is-single" : ""}${live ? " is-live" : ""}`}>
      {single ? null : <div className="process-bar">
        <button type="button" className="process-head" aria-expanded={open} aria-controls={bodyId} onClick={() => onToggle(foldId, open)} data-testid="process-toggle">
          {!lines && stack.shown.length > 0 ? (
            <span className="kind-stack" data-testid="kind-stack" aria-hidden="true">
              {stack.shown.map((kind) => (
                <KindChip key={kind.key} kind={kind} />
              ))}
              {stack.more > 0 ? <span className="kind-chip kind-more" title={`${stack.more} more kinds of tool`}>+{stack.more}</span> : null}
            </span>
          ) : null}
          <span className="process-label">
            {label}
            {live && duration ? (
              <span className="process-time">
                <Dot />
                <Rolling text={duration} />
              </span>
            ) : null}
            {toolCount > 0 ? (
              <span className="process-counts" title={countSummary(segment?.counts ?? turn.counts)}>
                {label ? <Dot /> : null}
                {lines ? (
                  // The line skin's old wording: what the run ran, by kind ("3 commands, 1 edit").
                  countSummary(segment?.counts ?? turn.counts)
                ) : (
                  <>
                    {/* The number rolls like the stopwatch; the words beside it do not. */}
                    Used <Rolling text={String(toolCount)} /> {toolCount === 1 ? "tool" : "tools"}
                  </>
                )}
              </span>
            ) : null}
          </span>
          {compacted ? <span className="process-compacted" data-testid="compact-fold"><IconArchive size={12} />Compacted</span> : null}
          {/* Outside the label, which ellipsises: the count stays whole on a narrow screen, and shows with the fold closed.
              The ChangedFiles row below the answer repeats it when it renders, so a settled turn with files shows one. */}
          {leading && turn.changeStat && (turn.live || turn.changedFiles.length === 0) ? <ChangeCounts stat={turn.changeStat} /> : null}
          {/* The run's status sits in the rows' status column, as a row's does: the icon stack then lines up with the
              rows' icons, and the spinner giving way to the check moves nothing. */}
          {live || waiting ? (
            <span className="process-status" data-testid="process-status" aria-hidden="true">
              {waiting ? <span className="request-wait-dot" /> : <RaySpinner size={14} />}
            </span>
          ) : null}
          <IconChevronDown size={14} className="fold-chevron process-chevron" />
        </button>
      </div>}
      {thought ? (
        <div className="process-thought" data-testid="live-thought">
          <IconSpark size={12} />
          <span className="process-thought-label">Thought{duration ? ` · ${duration}` : ""}</span>
          <span className="process-thought-text">{thought}</span>
        </div>
      ) : null}
      <Collapse open={open || single} unfurl fill>
        <div className="process-body" id={bodyId}>
          {(() => {
            // The answer's own thought sits where the answer came, before any work that followed it.
            const answerThought = answerThinking ? <ThoughtRow id={answerThinking.id} thinking={answerThinking.thinking} streaming={answerThinking.streaming && !answerThinking.text} /> : null;
            return (
              <>
                {items.map((item, i) => (
                  <Fragment key={item.id}>
                    {i === answerAt ? answerThought : null}
                    <ProcessItem item={item} workspace={workspace} thoughtOnly={segment !== undefined} />
                  </Fragment>
                ))}
                {answerAt >= items.length ? answerThought : null}
              </>
            );
          })()}
        </div>
      </Collapse>
    </div>
  );
}

/** A reply the agent wrote between tool calls: the answer's look, without the answer's actions (those are the turn's). */
function InterimReply({ item }: { item: AssistantItem }) {
  const arrival = useArrival(item.id);
  return (
    <div className={`answer answer-interim${arrival}${item.streaming ? " is-streaming" : ""}`} data-testid="interim-reply">
      <Markdown text={item.text} allowRun={!item.streaming} streaming={item.streaming} />
    </div>
  );
}

/**
 * A turn whose replies came between tool calls, in order: each stretch of work
 * folded (or, when it is only thinking, its thought rows as they are), then the
 * reply after it. All the stretches open and close together.
 */
function SegmentedWork({ turn, segments, open, onToggle, workspace }: { turn: Turn; segments: WorkSegment[]; open: boolean; onToggle: (id: string, open: boolean) => void; workspace: string }) {
  // While the turn runs on after a reply, a live fold follows it for what comes next — unless the work
  // after the answer already owns the spinner below the reply.
  const ended = segments[segments.length - 1]?.reply !== null;
  const all: WorkSegment[] =
    turn.live && ended && turn.workAfter.length === 0 ? [...segments, { key: `${turn.id}#live`, items: [], reply: null, counts: {}, answerAt: -1 }] : segments;
  const lastIndex = all.length - 1;
  const live = (n: number) => turn.live && n === lastIndex && turn.workAfter.length === 0;
  const shape = all.map((segment, n) =>
    segment.items.length === 0 && !live(n) ? "none" : segment.items.every((item) => item.kind === "assistant") && !live(n) ? "thought" : "fold",
  );
  // The first fold carries how long the turn took, the live one the spinner.
  const firstFold = shape.indexOf("fold");
  return (
    <>
      {all.map((segment, n) => {
        const place = live(n) ? "last" : n === firstFold ? "first" : "middle";
        const work =
          shape[n] === "none" ? null : shape[n] === "thought" ? (
            <div className="process-inline">
              {segment.items.map((item) => (
                <ProcessItem key={item.id} item={item} workspace={workspace} thoughtOnly />
              ))}
              {segment.answerAt >= 0 && turn.answer?.thinking ? <ThoughtRow id={turn.answer.id} thinking={turn.answer.thinking} streaming={turn.answer.streaming && !turn.answer.text} /> : null}
            </div>
          ) : (
            <ProcessFold turn={turn} open={open} onToggle={onToggle} workspace={workspace} segment={segment} place={place} />
          );
        return (
          <Fragment key={segment.key}>
            {work}
            {segment.reply ? <InterimReply item={segment.reply} /> : null}
          </Fragment>
        );
      })}
    </>
  );
}

function sameArray<T>(a: readonly T[], b: readonly T[]): boolean {
  return a.length === b.length && a.every((value, i) => value === b[i]);
}

/** A function that keeps its identity across renders and calls the newest one given; undefined while none is. */
function useLatest<A extends unknown[], R>(fn: ((...args: A) => R) | undefined): ((...args: A) => R) | undefined {
  const latest = useRef(fn);
  latest.current = fn ?? latest.current;
  const stable = useCallback((...args: A) => (latest.current as (...args: A) => R)(...args), []);
  return fn ? stable : undefined;
}

/** Structural equality, so a streamed rebuild reuses the previous Turn object when nothing it renders changed. */
function turnUnchanged(a: Turn, b: Turn): boolean {
  const countKeys = Object.keys(a.counts) as ToolCategory[];
  return (
    a.id === b.id &&
    a.index === b.index &&
    a.through === b.through &&
    a.live === b.live &&
    a.ending?.kind === b.ending?.kind &&
    a.ending?.reason === b.ending?.reason &&
    a.startedAt === b.startedAt &&
    a.endedAt === b.endedAt &&
    a.model === b.model &&
    a.prompt === b.prompt &&
    a.answer === b.answer &&
    sameArray(a.process, b.process) &&
    sameArray(a.workAfter, b.workAfter) &&
    sameArray(a.errors, b.errors) &&
    sameArray(a.after, b.after) &&
    sameArray(a.changedFiles, b.changedFiles) &&
    sameChangeStat(a.changeStat, b.changeStat) &&
    countKeys.length === Object.keys(b.counts).length &&
    countKeys.every((key) => a.counts[key] === b.counts[key])
  );
}

/**
 * The one Retry a chat offers after a run ended in error. It sends "Continue from where you stopped." as an
 * ordinary prompt, so the work the run already did is kept: re-running the prompt would throw a good partial
 * patch away. It sends once, and enables again only if the send is refused; the button goes away when the new
 * prompt arrives, because the turn is then no longer the last one. A usage limit is the composer's banner.
 */
function TurnEndRetry({ onRetry }: { onRetry: () => void | Promise<void> }) {
  const [sent, setSent] = useState(false);
  return (
    <button
      type="button"
      className="btn btn-small btn-ghost turn-retry"
      aria-label="Retry: continue after the error"
      title="Ask the agent to continue from where it stopped"
      disabled={sent}
      onClick={() => {
        setSent(true);
        void Promise.resolve(onRetry()).catch(() => setSent(false));
      }}
    >
      {/* Keyed by the press, so each press starts the half turn over. */}
      <span key={sent ? "sent" : "idle"} className={sent ? "turn-once" : undefined} aria-hidden="true">
        <IconRefresh size={13} />
      </span>
      Retry
    </button>
  );
}

/** A turn after its prompt: the work folded into "Worked for …" lines, the pages and plans it made, the answer, any
    work after the answer, its errors and changed files. The latest turn's evidence recap draws in the composer's
    status stack instead; a Board room draws each bot's run with it alone (RunTranscript). */
const TurnBody = function TurnBody({
  turn,
  open,
  onToggle,
  workspace,
  canFork,
  onFork,
  canRestore,
  onRestore,
  onImplement,
  onTiming,
  timing,
  opinions,
  nameOfHarness,
  onOpinion,
  onSideThread,
  onOpenOpinion,
  onReview,
  canRetryTurn = false,
  onRetryTurn = null,
}: {
  turn: Turn;
  open: boolean;
  onToggle: (id: string, open: boolean) => void;
  workspace: string;
  canFork: boolean;
  onFork: (through: number) => void;
  canRestore: boolean;
  onRestore: (through: number) => void;
  onImplement: (() => void) | null;
  /** Second opinions asked about this turn: one card each, under the answer. */
  opinions?: SecondOpinion[] | undefined;
  /** A harness id as its display name, for the cards' from → to line. */
  nameOfHarness?: ((harnessId: string) => string) | undefined;
  /** Ask another harness about this turn; absent where there is none to ask. */
  onOpinion?: ((through: number) => void) | undefined;
  /** Ask a side question about this turn, in a chat of its own. */
  onSideThread?: ((through: number) => void) | undefined;
  /** Open the chat an opinion runs in. */
  onOpenOpinion?: ((chatId: string) => void) | undefined;
  /** Opens the turn's Timing view; absent where there is none (a room's run). */
  onTiming?: () => void;
  /** Opens the review panel from the changed-files card; absent where there is none. */
  onReview?: (() => void) | undefined;
  /** Replaces the answer row's quiet timing line (a room's run puts its usage there); absent, the turn's own timing. */
  timing?: string | null;
  /** This turn is the last one and it ended in an error the user can continue past: one Retry at its end. */
  canRetryTurn?: boolean;
  onRetryTurn?: (() => void) | null;
}) {
  const hasProcess = turn.process.length > 0 || Boolean(turn.answer?.thinking);
  const chatId = useContext(ChatIdContext);
  const segments = hasProcess ? workSegments(turn) : [];
  const split = segments.some((segment) => segment.reply !== null);
  // Work the agent did after writing its reply draws below it, as its own fold.
  const afterWork = workAfterSegment(turn);
  return (
    <>
      {split ? (
        <SegmentedWork turn={turn} segments={segments} open={open} onToggle={onToggle} workspace={workspace} />
      ) : hasProcess ? (
        // With work after the reply, this fold holds only what came before it, so its counts are its own.
        <ProcessFold turn={turn} open={open} onToggle={onToggle} workspace={workspace} {...(afterWork ? { segment: segments[0], place: "first" as const } : {})} />
      ) : null}
      {turn.renders.length > 0 && chatId !== null ? (
        <div className="turn-renders">
          {turn.renders.map((render) => (
            <HtmlRenderFrame key={render.id} chatId={chatId} render={render} />
          ))}
        </div>
      ) : null}
      {turn.plans.map((p) => (
        <PlanCard key={p.id} plan={p.plan} onImplement={onImplement} />
      ))}
      {turn.answer ? (
        <Answer item={turn.answer} through={turn.through} canFork={canFork && turn.through > 0} onFork={onFork} canRestore={canRestore} onRestore={onRestore} timing={turn.live ? null : timing !== undefined ? timing : timingLabel(turnTiming(turn))} turnMarkdown={turn.prompt ? () => turnMarkdownOf(turn, workspace) : null} {...(onTiming ? { onTiming } : {})} {...(onOpinion ? { onOpinion } : {})} {...(onSideThread ? { onSideThread } : {})} />
      ) : null}
      {opinions && opinions.length > 0
        ? opinions.map((opinion) => (
            <SecondOpinionCard
              key={opinion.id}
              opinion={opinion}
              nameOf={nameOfHarness ?? ((id) => id)}
              onOpen={() => onOpenOpinion?.(opinion.chatId)}
            />
          ))
        : null}
      {afterWork ? (
        <div className="turn-work-after" data-testid="work-after">
          <ProcessFold turn={turn} open={open} onToggle={onToggle} workspace={workspace} segment={afterWork} place="last" />
        </div>
      ) : null}
      {!hasProcess && !turn.answer && turn.live ? (
        <div className="process is-live">
          <span className="process-head is-static">
            <Spinner size={13} />
            <span className="process-label">Working</span>
          </span>
        </div>
      ) : null}
      {turn.errors.map((item) => (
        <NoticeRow key={item.id} item={item} workspace={workspace} />
      ))}
      {canRetryTurn && onRetryTurn ? <TurnEndRetry onRetry={onRetryTurn} /> : null}
      {turn.changedFiles.length > 0 && !turn.live ? <ChangedFiles id={`changed-${turn.id}`} files={turn.changedFiles} workspace={workspace} stat={turn.changeStat} lines={turn.changedLines} {...(onReview ? { onReview } : {})} /> : null}
      {turn.after.length > 0 ? (
        <div className="turn-after">
          {turn.after.map((item) => (
            <NoticeRow key={item.id} item={item} workspace={workspace} />
          ))}
        </div>
      ) : null}
    </>
  );
}

const TurnView = memo(function TurnView({
  turn,
  open,
  onToggle,
  workspace,
  canFork,
  onFork,
  canRestore,
  onRestore,
  canBranch,
  hasCheckpoint,
  promptActions,
  onImplement,
  canRetryTurn = false,
  onRetryTurn = null,
  opinions,
  nameOfHarness,
  onOpinion,
  onSideThread,
  onOpenOpinion,
  onReview,
}: {
  turn: Turn;
  open: boolean;
  onToggle: (id: string, open: boolean) => void;
  workspace: string;
  canFork: boolean;
  onFork: (through: number) => void;
  canRestore: boolean;
  onRestore: (through: number) => void;
  canBranch: boolean;
  hasCheckpoint: boolean;
  promptActions: PromptActions;
  /** This turn's second opinions, the harnesses' names, and how to ask for another. */
  opinions?: SecondOpinion[] | undefined;
  nameOfHarness?: ((harnessId: string) => string) | undefined;
  onOpinion?: ((through: number) => void) | undefined;
  onSideThread?: ((through: number) => void) | undefined;
  onOpenOpinion?: ((chatId: string) => void) | undefined;
  /** Opens the review panel from the turn's changed files; absent where there is none. */
  onReview?: (() => void) | undefined;
  /** The latest turn's plan can be acted on (idle, nothing asked): Implement sends it on. */
  onImplement: (() => void) | null;
  /** The latest turn ended in an error nothing else is handling: it offers one Retry. */
  canRetryTurn?: boolean;
  onRetryTurn?: (() => void) | null;
}) {
  const [timingOpen, setTimingOpen] = useState(false);
  const openTiming = () => setTimingOpen(true);
  const timingDialog = timingOpen ? <TurnTiming turn={turn} workspace={workspace} onClose={() => setTimingOpen(false)} /> : null;
  if (isPreamble(turn)) {
    // What comes before any prompt (startup notices, a compaction's divider): plain rows, no fold, and the
    // reply among them in its place (buildTurns takes it out of the process, so it is drawn here or not at all).
    return (
      <section className="turn turn-preamble">
        {turn.process.map((item) => (
          item.kind === "notice" ? <NoticeRow key={item.id} item={item} workspace={workspace} /> : <ProcessItem key={item.id} item={item} workspace={workspace} />
        ))}
        {turn.answer ? <Answer item={turn.answer} through={turn.through} canFork={false} onFork={onFork} canRestore={false} onRestore={onRestore} /> : null}
        {[...turn.workAfter, ...turn.errors, ...turn.after].map((item) => (
          item.kind === "notice" ? <NoticeRow key={item.id} item={item} workspace={workspace} /> : <ProcessItem key={item.id} item={item} workspace={workspace} />
        ))}
        {timingDialog}
      </section>
    );
  }
  const report = turn.prompt && delegateReport(turn.prompt);
  return (
    <section className="turn" id={`turn-${turn.id}`} data-turn-id={turn.id} data-testid="turn">
      {report && turn.prompt ? (
        <div className="turn-prompt notice-row notice-detail">
          <DisclosureRow icon={<IconInfo size={14} />} title={report.label} summary={report.summary} rowId={turn.prompt.id}>
            <div className="notice-markdown"><Markdown text={turn.prompt.text} /></div>
          </DisclosureRow>
        </div>
      ) : turn.prompt ? <UserPrompt item={turn.prompt} through={turn.through} canBranch={canBranch} hasCheckpoint={hasCheckpoint} actions={promptActions} /> : null}
      <TurnBody turn={turn} open={open} onToggle={onToggle} workspace={workspace} canFork={canFork} onFork={onFork} canRestore={canRestore} onRestore={onRestore} onImplement={onImplement} onTiming={openTiming} canRetryTurn={canRetryTurn} onRetryTurn={onRetryTurn} {...(opinions ? { opinions } : {})} {...(nameOfHarness ? { nameOfHarness } : {})} {...(onOpinion ? { onOpinion } : {})} {...(onSideThread ? { onSideThread } : {})} {...(onOpenOpinion ? { onOpenOpinion } : {})} {...(onReview ? { onReview } : {})} />
      {timingDialog}
    </section>
  );
});

/**
 * One run's items drawn as a chat turn without its prompt: the thinking and tool calls folded into one "Worked for …"
 * line that is open while the run works and folds away when it settles, then the reply as prose. A Board room draws
 * each bot's run with it, so the room reads like a chat instead of a log. Forking, restoring and timing belong to a
 * chat's own session, so a run offers none of them.
 */
export function RunTranscript({ items, live, workspace, meta }: { items: ChatItem[]; live: boolean; workspace: string; /** The run's usage line, shown where a chat answer shows its timing. */ meta?: string | null }) {
  const turns = useMemo(() => buildTurns(items, live ? "running" : "idle"), [items, live]);
  const [overrides, setOverrides] = useState<Record<string, boolean>>({});
  // As in a chat: `open` is what the fold shows now, so a fold that was following its run flips from what it showed.
  const onToggle = useCallback((id: string, open: boolean) => setOverrides((prev) => ({ ...prev, [id]: !open })), []);
  const [rowOpen, setRowOpen] = useState<Record<string, boolean>>({});
  const rows = useMemo(
    () => ({ values: rowOpen, set: (id: string, open: boolean) => setRowOpen((prev) => ({ ...prev, [id]: open })) }),
    [rowOpen],
  );
  return (
    <RowOpenContext.Provider value={rows}>
      <FoldContext.Provider value={overrides}>
        {turns.map((turn, i) => (
          <TurnBody
            key={turn.id}
            turn={turn}
            open={overrides[turn.id] ?? turn.live}
            onToggle={onToggle}
            workspace={workspace}
            canFork={false}
            onFork={ignoreThrough}
            canRestore={false}
            onRestore={ignoreThrough}
            onImplement={null}
            {...(meta !== undefined && i === turns.length - 1 ? { timing: meta } : {})}
          />
        ))}
      </FoldContext.Provider>
    </RowOpenContext.Provider>
  );
}

const ignoreThrough = (_through: number) => {};

export function Conversation({
  chatId,
  items,
  status,
  runStartedAt = null,
  side = null,
  parentTitle = null,
  workspace,
  canFork,
  onFork,
  checkpoints,
  onRestore,
  promptActions,
  models,
  onSend,
  asking = false,
  onRetryTurn = null,
  findRequest = null,
  pane = "main",
  onOpinion,
  onSideThread,
  opinionsFor,
  nameOfHarness,
  onOpenOpinion,
  onOpenChat,
  onRaiseBudget,
  onBringBack,
  onReview,
  onActiveChapter,
  chapterJump = null,
  dock = true,
}: {
  chatId: string;
  items: ChatItem[];
  status: ChatStatus;
  /** When the run the chat is busy with was accepted (the server's clock), so only its own turn draws live. */
  runStartedAt?: number | null;
  /** A side chat: the turns it took from its parent are one line at the top, "Context from …", never drawn again. */
  side?: SideChatSummary | null;
  /** The parent's title for that line, where the parent is on screen. */
  parentTitle?: string | null;
  workspace: string;
  canFork: boolean;
  onFork: (through: number) => void;
  /** Turns whose files can be put back as they were before the prompt. */
  checkpoints: number[];
  onRestore: (through: number) => void;
  promptActions: PromptActions;
  /** The chat's models, to name the one a turn switched to. */
  models: ReadonlyArray<{ key: string; id: string; name: string }>;
  /** Send a message as the user (a plan's Implement). */
  onSend?: (text: string) => void;
  /** The harness is asking something (an approval, a question): a plan's buttons wait. */
  asking?: boolean;
  /** Continue a run that ended in an error, from where it stopped. Absent where the composer already handles it
   *  (a usage limit) and where the chat cannot send; the conversation adds the rest of the conditions. */
  onRetryTurn?: (() => void) | null;
  /** Open Find with this word (a chat opened from Search every chat); each new `nonce` asks again. */
  findRequest?: { query: string; nonce: number; chatId: string } | null;
  /** Which pane it is in, with a chat beside the main one: Ctrl+F finds in the pane that has the focus (the main one otherwise). */
  pane?: "main" | "side";
  /** Ask another harness about a settled turn: the sheet's harness picker sends it. */
  onOpinion?: (through: number) => void;
  /** Ask a side question about a turn, in a chat of its own beside this one. */
  onSideThread?: (through: number) => void;
  /** A turn's second opinions, by turn: what each answer's cards show. */
  opinionsFor?: (through: number) => SecondOpinion[];
  /** A harness id as its display name, for the cards' from → to line. */
  nameOfHarness?: (harnessId: string) => string;
  /** Open the chat an opinion runs in (the card's Open chat). */
  onOpenOpinion?: (chatId: string) => void;
  /** Show another chat a row names (the new chat a handoff went to). Absent: the row says it without a way to open it. */
  onOpenChat?: (chatId: string) => void;
  /** Do what an awui-posted notice offers (a hit budget's Raise budget). Absent leaves the line plain. */
  onRaiseBudget?: (action: NoticeAction) => void;
  /** Continue on's "Bring back": a notice in a continued-on chat asks the app to fetch the work as one ref. Absent leaves the line plain. */
  onBringBack?: (chatId: string) => void;
  /** Open the review panel: the files a turn changed lead to it. Absent in a room's run. */
  onReview?: (() => void) | undefined;
  /** The chapter in view, as the Active work panel draws it (it owns the list, not the scroll). */
  onActiveChapter?: (id: string | null) => void;
  /** Jump to this chapter's prompt: a card row in the Active work panel; each new `nonce` jumps again. */
  chapterJump?: { id: string; nonce: number } | null;
  /** A composer stands under it: the transcript runs on beneath the dock and fades out there. */
  dock?: boolean;
}) {
  const [arrivals] = useState(() => new Arrivals());
  arrivals.update(chatId, items);
  const scroller = useRef<HTMLDivElement>(null);
  const pinned = useRef(true);
  const [showJump, setShowJump] = useState(false);
  // The arrow stays drawn through its exit, so leaving is a quick sink, not a cut.
  const jumpShown = useLeave(showJump);
  const [overrides, setOverrides] = useState<Record<string, boolean>>({});
  const cache = useRef(new Map<string, Turn>());
  const turns = useMemo(() => {
    const fresh = ownTurns(side, items, buildTurns(items, status, runStartedAt));
    const previous = cache.current;
    const next = new Map<string, Turn>();
    const stable = fresh.map((turn) => {
      const kept = previous.get(turn.id);
      const result = kept !== undefined && turnUnchanged(kept, turn) ? kept : turn;
      next.set(turn.id, result);
      return result;
    });
    cache.current = next;
    return stable;
  }, [items, status, runStartedAt, side]);
  const switches = useMemo(() => modelSwitches(turns), [turns]);
  const promptedIds = useMemo(() => turns.filter((t) => t.prompt !== null).map((t) => t.id), [turns]);
  // One batch feeds the chapter rail and the sticky prompt, so neither measures the turns a second time.
  const [reading, setReading] = useState<TurnReading>({ chapter: null, sticky: null });
  const turnsRef = useRef(turns);
  turnsRef.current = turns;

  // Rows a user opened or closed, by row id: ids are only unique inside one chat, so a chat switch starts afresh.
  const [rowOwner, setRowOwner] = useState<{ chatId: string; values: Record<string, boolean> }>({ chatId, values: {} });
  const rowValues = rowOwner.chatId === chatId ? rowOwner.values : NO_ROWS;
  const setRowOpen = useCallback(
    (id: string, open: boolean) => setRowOwner((prev) => ({ chatId, values: { ...(prev.chatId === chatId ? prev.values : {}), [id]: open } })),
    [chatId],
  );
  const rows = useMemo(() => ({ values: rowValues, set: setRowOpen }), [rowValues, setRowOpen]);

  // Turns before `from` are not drawn yet; a new chat starts near its end.
  const [drawn, setDrawn] = useState({ chatId: "", from: 0 });
  let from = drawn.from;
  if (drawn.chatId !== chatId) {
    from = Math.max(0, turns.length - FIRST_TURNS);
    setDrawn({ chatId, from });
  }
  from = Math.min(from, Math.max(0, turns.length - FIRST_TURNS));
  useEffect(() => {
    if (from <= 0) return;
    const frame = window.requestAnimationFrame(() => startTransition(() => setDrawn((d) => (d.chatId === chatId ? { chatId, from: Math.max(0, d.from - MORE_TURNS) } : d))));
    return () => window.cancelAnimationFrame(frame);
  }, [from, chatId]);
  // The rail can aim at a turn not drawn yet: draw the rest, then go there.
  const revealing = useRef<string | null>(null);
  const reveal = useCallback(
    (id: string) => {
      revealing.current = id;
      setDrawn({ chatId, from: 0 });
    },
    [chatId],
  );
  useLayoutEffect(() => {
    const id = revealing.current;
    if (from > 0 || !id) return;
    revealing.current = null;
    window.clearTimeout(travelTimer.current);
    travelling.current = true;
    pinned.current = false;
    jumpingRef.current = false;
    travelTimer.current = window.setTimeout(() => { travelling.current = false; }, 1500);
    const node = document.getElementById(`turn-${id}`);
    if (scroller.current && node) scrollTurnIntoView(scroller.current, node, "auto");
  }, [from]);

  // `open` is what the fold shows now, so a fold that was following its turn flips from what it showed.
  const onToggle = useCallback((id: string, open: boolean) => {
    setOverrides((prev) => ({ ...prev, [id]: !open }));
  }, []);

  // App re-creates forkChat per render; keep a stable identity for memoized TurnViews.
  const onForkRef = useRef(onFork);
  onForkRef.current = onFork;
  const fork = useCallback((through: number) => onForkRef.current(through), []);
  const onRestoreRef = useRef(onRestore);
  onRestoreRef.current = onRestore;
  const restore = useCallback((through: number) => onRestoreRef.current(through), []);
  const idle = status === "idle" || status === "error";
  // A run changes the transcript under every open menu, so the page's frosted menus drop to their solid face for
  // as long as it lasts (backdrop-live.ts). The status is the app state both a streaming answer and a live process
  // row read, so it is the one fact to watch; it is named per pane, because a split view holds two conversations
  // and either of them may be the one moving.
  useEffect(() => {
    const name = `thread:${pane}`;
    setBackdropSource(name, status === "running" || status === "stopping" || status === "compacting" || status === "starting");
    return () => setBackdropSource(name, false);
  }, [pane, status]);
  const actionsRef = useRef(promptActions);
  actionsRef.current = promptActions;
  const inPlace = promptActions.inPlace;
  const actions = useMemo<PromptActions>(
    () => ({ inPlace, retry: (t, i) => actionsRef.current.retry(t, i), edit: (t, i, text, undo) => actionsRef.current.edit(t, i, text, undo) }),
    [inPlace],
  );
  // The App hands these over as new functions on every render. Passed on as they are, they made every turn on the
  // page draw again for each streamed word; the turns get one that never changes and calls the latest.
  const askOpinion = useLatest(onOpinion);
  const askAside = useLatest(onSideThread);
  const openOpinion = useLatest(onOpenOpinion);
  const harnessName = useLatest(nameOfHarness);
  const review = useLatest(onReview);
  const openChat = useLatest(onOpenChat);
  const raiseBudget = useLatest(onRaiseBudget);
  const bringBack = useLatest(onBringBack);
  const opinionLists = useRef(new Map<number, SecondOpinion[]>());
  const opinionsOf = (through: number): SecondOpinion[] | undefined => {
    const next = opinionsFor?.(through);
    if (!next || next.length === 0) return undefined;
    const before = opinionLists.current.get(through);
    if (before && sameArray(before, next)) return before;
    opinionLists.current.set(through, next);
    return next;
  };
  const sendRef = useRef(onSend);
  sendRef.current = onSend;
  const implement = useCallback(() => sendRef.current?.(IMPLEMENT_TEXT), []);
  const lastTurn = turns[turns.length - 1];
  // One Retry, at the end of the last turn, and only when that turn ended in an error: a user stop, a timed-out
  // request and a failed call all leave it out, and so does an earlier turn, whose next prompt already answered it.
  const retryTurn = Boolean(onRetryTurn) && idle && !asking && lastTurn !== undefined && lastTurn.prompt !== null && lastTurn.ending?.kind === "error";
  const canImplement = Boolean(onSend) && idle && !asking;

  // A smooth scroll aims at the scrollHeight of the moment it starts, and the
  // delta handler / ResizeObserver force-scrolling would cancel it, so while
  // one runs jumpingRef holds them off. It ends on scrollend (or once scrolling
  // has been still for a moment, for browsers without scrollend), or when the
  // user takes over with the wheel, pointer, or keys.
  const jumpingRef = useRef(false);
  const settleTimer = useRef(0);
  const wrap = useRef<HTMLDivElement>(null);

  // Follow growth, not resize notifications or content folding back above the end.
  const followHeight = useRef(0);
  /** Where the view last stood, so a scroll event can tell the reader going back from the reply growing. */
  const lastTop = useRef(0);
  const follow = useCallback((el: HTMLDivElement) => {
    if (el.scrollHeight > followHeight.current) {
      el.scrollTop = el.scrollHeight;
      lastTop.current = el.scrollTop;
    }
    followHeight.current = el.scrollHeight;
  }, []);
  const reducedMotion = () => window.matchMedia?.("(prefers-reduced-motion: reduce)").matches ?? false;

  // Land a glide; if the reply grew while it ran, cover the rest instantly.
  const settle = useCallback(() => {
    window.clearTimeout(settleTimer.current);
    const el = scroller.current;
    if (!el || !jumpingRef.current || travelling.current) {
      if (travelling.current) {
        jumpingRef.current = false;
        setShowJump(true);
        return;
      }
      return;
    }
    jumpingRef.current = false;
    follow(el);
    pinned.current = true;
    setShowJump(false);
  }, [follow]);

  const armSettle = useCallback(() => {
    window.clearTimeout(settleTimer.current);
    settleTimer.current = window.setTimeout(settle, 300);
  }, [settle]);

  const glide = useCallback(
    (el: HTMLDivElement) => {
      jumpingRef.current = true;
      pinned.current = true;
      el.scrollTo({ top: el.scrollHeight, behavior: "smooth" });
      armSettle();
    },
    [armSettle],
  );

  // Going back to a turn (the rail, the sticky prompt) leaves the end, and the end must not pull the view
  // back before the glide gets going: a row still settling at the end shrinks the thread and clamps
  // scrollTop, that scroll read as "at the end" again, and the next resize snapped the view down,
  // cancelling the glide. The trip ends once the view has left the end (from there, pinning is right
  // again), or on a timer when the turn was already near the end and the view never leaves it.
  const travelling = useRef(false);
  const travelTimer = useRef(0);
  const leaveEnd = useCallback(() => {
    pinned.current = false;
    jumpingRef.current = false;
    travelling.current = true;
    window.clearTimeout(travelTimer.current);
    travelTimer.current = window.setTimeout(() => {
      travelling.current = false;
    }, 1500);
  }, []);

  // The chapters card draws this chapter as current: the panel is the App's, so the answer goes up.
  useEffect(() => {
    onActiveChapter?.(reading.chapter);
  }, [reading.chapter, onActiveChapter]);
  // A chapter picked in that card: the same jump the outline used, with the reveal a turn not drawn yet needs.
  useEffect(() => {
    if (!chapterJump) return;
    const node = document.getElementById(`turn-${chapterJump.id}`);
    if (node && scroller.current) {
      leaveEnd();
      scrollTurnIntoView(scroller.current, node, "auto");
    } else reveal(chapterJump.id);
  }, [chapterJump, leaveEnd, reveal]);
  const onScroll = useCallback(() => {
    const el = scroller.current;
    if (!el) return;
    const distance = el.scrollHeight - el.scrollTop - el.clientHeight;
    const away = distance > PIN_DISTANCE_PX;
    const back = el.scrollTop < lastTop.current - 1;
    lastTop.current = el.scrollTop;
    // A scroll to the end is reported a frame later, and a fast reply has grown past it by then. Only the reader
    // going back leaves the end: read as that, the growth stopped the view following for the rest of the reply.
    if (away && pinned.current && !back && !jumpingRef.current) return follow(el);
    if (away) travelling.current = false;
    pinned.current = !travelling.current && !away;
    if (jumpingRef.current) armSettle();
    setShowJump(!pinned.current && !jumpingRef.current);
  }, [armSettle, follow]);

  const jump = useCallback(() => {
    const el = scroller.current;
    if (!el) return;
    setShowJump(false);
    if (reducedMotion()) {
      el.scrollTop = el.scrollHeight;
      pinned.current = true;
    } else {
      glide(el);
    }
  }, [glide]);

  // Smooth scroll only when a new turn appears (the chat's "alive" beat);
  // token deltas and window resizes stay instant.
  const turnCountRef = useRef(0);

  // Another chat: it opens at its end, whatever this one was scrolled to, and settles in.
  const shownChat = useRef<string | null>(null);
  useLayoutEffect(() => {
    if (shownChat.current === chatId) return;
    shownChat.current = chatId;
    pinned.current = true;
    followHeight.current = 0;
    jumpingRef.current = false;
    travelling.current = false;
    turnCountRef.current = turnsRef.current.length;
    setShowJump(false);
    const thread = scroller.current?.firstElementChild;
    // Not under a start screen's handoff: its words lift out of the box into the first prompt, and a fading thread would dim them
    // (and put them under the dock) just as they set off.
    if (thread && !reducedMotion() && !pending("start-card")) {
      thread.animate([{ opacity: 0, transform: "translateY(6px)" }, { opacity: 1, transform: "none" }], { duration: 220, easing: "cubic-bezier(0.2, 0.8, 0.2, 1)" });
    }
  }, [chatId]);

  // The scroller can change while a chat loads or a pane switches; a callback ref owns the subscription.
  const idsKey = promptedIds.join(",");
  const readScroller = useCallback((el: HTMLDivElement | null) => {
    scroller.current = el;
    return watchTurns(el, idsKey ? idsKey.split(",") : [], (next) => setReading((value) => sameTurnReading(value, next) ? value : next));
  }, [idsKey]);
  useLayoutEffect(() => {
    if (pinned.current) {
      const el = scroller.current;
      if (!el) return;
      const grew = turnsRef.current.length > turnCountRef.current;
      turnCountRef.current = turnsRef.current.length;
      if (jumpingRef.current) return;
      // Loading a transcript or switching tabs also adds turns; only a short
      // stretch (a turn just appended) is worth animating.
      const below = el.scrollHeight - el.scrollTop - el.clientHeight;
      if (grew && below > 1 && below <= el.clientHeight && !reducedMotion()) {
        glide(el);
      } else {
        follow(el);
      }
    } else {
      turnCountRef.current = turnsRef.current.length;
      if (!jumpingRef.current) setShowJump(true);
    }
    // A chat that opens with its turns already in hand (a restored tab, a switch) changes no
    // items, and drawing the turns before `from` re-renders the ones above: both are reasons
    // to land at the end again, before the browser reports the shifted content as a scroll.
  }, [items, glide, chatId, from, follow]);

  // The thread's own height keeps the end in view while pinned: rows arrive, images load, a
  // call's panel opens. Attached by the node's ref, since a loading chat replaces the thread
  // and an element observed once would never report the new one's growth.
  const reflow = useRef<ResizeObserver | null>(null);
  const watchThread = useCallback((node: HTMLDivElement | null) => {
    reflow.current ??= new ResizeObserver(() => {
      const el = scroller.current;
      if (el && pinned.current && !jumpingRef.current) follow(el);
    });
    reflow.current.disconnect();
    if (node) reflow.current.observe(node);
  }, [follow]);
  useEffect(() => () => reflow.current?.disconnect(), []);
  useEffect(() => {
    const el = scroller.current;
    const outer = wrap.current;
    if (!el || !outer) return;
    const observer = new ResizeObserver(() => {
      if (pinned.current && !jumpingRef.current) follow(el);
    });
    observer.observe(el);
    // Listen on the wrap so a turn-rail click also takes over from a glide.
    const takeOver = () => {
      jumpingRef.current = false;
      travelling.current = false;
    };
    // A disclosure is an explicit reading action, not streamed content. Let the rows settle in place instead of
    // interpreting the user's own height change as a reason to snap to the newest output. Live work still follows.
    const inspect = (event: Event) => {
      if (!(event.target instanceof Element)) return;
      if (event.type === "keydown" && !(event instanceof KeyboardEvent && (event.key === "Enter" || event.key === " "))) return;
      const control = event.target.closest("button");
      if (!control?.matches(".process-head, .drow-head, .tool-head")) return;
      if (control.closest(".process.is-live, .process-card.is-live, .answer.is-streaming") && control.matches(".process-head, .drow-head, .tool-head")) return;
      pinned.current = false;
      // The same leaveEnd as turn-rail navigation: a bottom scroll event on the next layout
      // pass must not re-pin and yank the just-opened history back under the latest reply.
      travelling.current = true;
      window.clearTimeout(travelTimer.current);
      setShowJump(true);
    };
    outer.addEventListener("click", inspect);
    outer.addEventListener("keydown", inspect);
    outer.addEventListener("wheel", takeOver, { passive: true });
    outer.addEventListener("pointerdown", takeOver);
    outer.addEventListener("keydown", takeOver);
    el.addEventListener("scrollend", settle);
    return () => {
      observer.disconnect();
      outer.removeEventListener("click", inspect);
      outer.removeEventListener("keydown", inspect);
      outer.removeEventListener("wheel", takeOver);
      outer.removeEventListener("pointerdown", takeOver);
      outer.removeEventListener("keydown", takeOver);
      el.removeEventListener("scrollend", settle);
      window.clearTimeout(settleTimer.current);
      window.clearTimeout(travelTimer.current);
    };
  }, [settle]);

  // ---- find in chat (find.ts) ----
  // Ctrl+F opens a find bar over the thread; pressed again while its box has the focus, the
  // browser's own find opens. A query draws every turn and opens the folds that hold a match,
  // then the drawn text is searched and painted with the CSS Custom Highlight API.
  const [find, setFind] = useState<{ query: string; current: number } | null>(null);
  const [matchCount, setMatchCount] = useState(0);
  const ranges = useRef<Range[]>([]);
  const findInput = useRef<HTMLInputElement>(null);
  const clearPaint = useCallback(() => {
    paint?.delete("awui-find");
    paint?.delete("awui-find-current");
  }, []);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!isModKey(e) || e.altKey || e.shiftKey || e.code !== "KeyF") return;
      if (document.activeElement === findInput.current || (e.target as HTMLElement | null)?.closest("dialog")) return;
      const focused = (document.activeElement as HTMLElement | null)?.closest("[data-pane]")?.getAttribute("data-pane") ?? "main";
      if (focused !== pane) return;
      e.preventDefault();
      const picked = window.getSelection()?.toString().trim() ?? "";
      setFind((f) => f ?? { query: picked.includes("\n") ? "" : picked.slice(0, 100), current: -1 });
      window.requestAnimationFrame(() => {
        findInput.current?.focus();
        findInput.current?.select();
      });
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [pane]);
  // Asked from outside (Search every chat, the palette's Find): the bar opens holding the word, the box takes
  // the focus a palette row left behind, and its first place comes into view.
  useEffect(() => {
    if (!findRequest || findRequest.chatId !== chatId) return;
    setFind({ query: findRequest.query, current: -1 });
    window.requestAnimationFrame(() => findInput.current?.focus());
  }, [findRequest?.nonce, chatId]);
  const query = find?.query.trim() ?? "";
  const [searched, setSearched] = useState("");
  useEffect(() => {
    const t = window.setTimeout(() => setSearched(query), query ? 120 : 0);
    return () => window.clearTimeout(t);
  }, [query]);
  // A chat reopened after a compaction starts at its summary: what came before is read once, for the first word looked for.
  const cut = items[0]?.kind === "notice" && items[0].earlier === true;
  const [earlier, setEarlier] = useState<{ chatId: string; items: ChatItem[]; turns: Turn[] } | null>(null);
  const [readingEarlier, setReadingEarlier] = useState(false);
  const wanted = cut && searched !== "";
  useEffect(() => {
    if (!wanted) return;
    let stopped = false;
    // A failed read leaves the bar to the transcript it has; the divider's own sheet says what went wrong.
    void api<{ items: ChatItem[] }>(`/api/chats/${encodeURIComponent(chatId)}/earlier`).then((res) => !stopped && setEarlier({ chatId, items: res.items, turns: buildTurns(res.items, "idle") }), () => undefined);
    return () => {
      stopped = true;
    };
  }, [wanted, chatId]);
  const earlierCount = useMemo(
    () => (wanted && earlier?.chatId === chatId ? findTurns(earlier.turns, searched, 0, workspace).reduce((sum, turn) => sum + turn.count, 0) : 0),
    [wanted, earlier, chatId, searched, workspace],
  );
  // A query reaches what is not drawn or folded: every turn, and the folds holding a match.
  useEffect(() => {
    if (!searched) return;
    setDrawn((d) => (d.chatId === chatId && d.from === 0 ? d : { chatId, from: 0 }));
    const open = foldsToOpen(turnsRef.current, searched, workspace);
    if (open.length > 0) setOverrides((prev) => (open.every((id) => prev[id]) ? prev : { ...prev, ...Object.fromEntries(open.map((id) => [id, true])) }));
  }, [searched, chatId, workspace]);
  useEffect(() => {
    const thread = scroller.current?.querySelector(".thread");
    if (!searched || !thread) {
      ranges.current = [];
      setMatchCount(0);
      clearPaint();
      return;
    }
    const frame = window.requestAnimationFrame(() => {
      const found = findRanges(thread, searched);
      ranges.current = found;
      setMatchCount(found.length);
      paint?.set("awui-find", new Highlight(...found));
      setFind((f) => (f ? { ...f, current: found.length === 0 ? -1 : Math.min(Math.max(f.current, 0), found.length - 1) } : f));
    });
    return () => window.cancelAnimationFrame(frame);
  }, [searched, from, overrides, items, clearPaint]);
  // The current match: painted apart, and brought into view a third of the way down.
  const current = find?.current ?? -1;
  useEffect(() => {
    const range = current >= 0 ? ranges.current[current] : undefined;
    if (!range) {
      paint?.delete("awui-find-current");
      return;
    }
    paint?.set("awui-find-current", new Highlight(range));
    const el = scroller.current;
    if (!el) return;
    const box = range.getBoundingClientRect();
    const view = el.getBoundingClientRect();
    if (box.top < view.top + 48 || box.bottom > view.bottom - 48) {
      pinned.current = false;
      jumpingRef.current = false;
      el.scrollTop += box.top - view.top - view.height / 3;
    }
  }, [current, matchCount]);
  const closeFind = () => {
    setFind(null);
    clearPaint();
  };
  useEffect(() => () => clearPaint(), [clearPaint]);
  const stickyShown = find === null && turns.some((turn) => turn.id === reading.sticky && turn.prompt !== null);
  const step = (by: 1 | -1) => setFind((f) => (f ? { ...f, current: stepMatch(f.current, ranges.current.length, by) } : f));

  return (
    <div className={`conversation-wrap${dock ? " has-dock" : ""}${stickyShown ? " has-sticky" : ""}${asking ? " is-asking" : ""}`} ref={wrap}>
      {find ? (
        <div className="find-bar" role="search" aria-label="Find in chat">
          <IconSearch size={13} />
          <input
            ref={findInput}
            className="find-input"
            type="search"
            aria-label="Find in chat"
            placeholder="Find in chat"
            value={find.query}
            onChange={(e) => setFind({ query: e.target.value, current: -1 })}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                e.preventDefault();
                step(e.shiftKey ? -1 : 1);
              } else if (e.key === "Escape") {
                e.preventDefault();
                closeFind();
              }
            }}
          />
          <span className="find-count" data-testid="find-count" aria-live="polite">
            {searched ? (matchCount > 0 ? `${current + 1} of ${matchCount}` : "No matches") : ""}
          </span>
          {earlierCount > 0 ? (
            <button type="button" className="link-btn find-earlier" aria-label={`${earlierCount} in the earlier conversation`} onClick={() => setReadingEarlier(true)}>
              {earlierCount} earlier
            </button>
          ) : null}
          <button type="button" className="icon-btn" aria-label="Previous match" disabled={matchCount === 0} onClick={() => step(-1)}>
            <IconChevronUp size={14} />
          </button>
          <button type="button" className="icon-btn" aria-label="Next match" disabled={matchCount === 0} onClick={() => step(1)}>
            <IconChevronDown size={14} />
          </button>
          <button type="button" className="icon-btn" aria-label="Close find" onClick={closeFind}>
            <IconX size={12} />
          </button>
        </div>
      ) : null}
      {readingEarlier ? (
        <ChatIdContext.Provider value={chatId}>
          <EarlierSheet workspace={workspace} find={searched} opened={thoughtsWith(earlier?.items ?? [], searched)} onClose={() => setReadingEarlier(false)} />
        </ChatIdContext.Provider>
      ) : null}
      <div className="conversation" ref={readScroller} onScroll={onScroll} role="log" aria-live="polite" aria-relevant="additions">
        <ChatIdContext.Provider value={chatId}>
          <ReplyContext.Provider value={pane === "main"}>
          <OpenChatContext.Provider value={openChat ?? null}>
            <RaiseBudgetContext.Provider value={raiseBudget ?? null}>
            <BringBackContext.Provider value={bringBack ?? null}>
            <ArrivalsContext.Provider value={arrivals}>
              <RowOpenContext.Provider value={rows}>
              <FoldContext.Provider value={overrides}>
              <div className="thread" ref={watchThread}>
                {side ? (
                  <p className="side-context" title={parentTitle ?? undefined}>
                    <IconChat size={14} />
                    <span>Context from {parentTitle ? <strong>{parentTitle}</strong> : "another chat"}</span>
                  </p>
                ) : null}
                {(from > 0 ? turns.slice(from) : turns).map((turn) => (
                  <Fragment key={turn.id}>
                    {switches.has(turn.id) ? (
                      <div className="model-switch" role="separator" data-testid="model-switch">
                        <span>Switched to {modelName(switches.get(turn.id) as string, models)}</span>
                      </div>
                    ) : null}
                    <CrashGuard what="This turn" resetKey={turn.live}>
                    <TurnView
                      turn={turn}
                      open={overrides[turn.id] ?? turn.live}
                      onToggle={onToggle}
                      workspace={workspace}
                      canFork={canFork}
                      onFork={fork}
                      canRestore={idle && turn.through > 0 && checkpoints.includes(turn.through)}
                      onRestore={restore}
                      canBranch={idle && turn.through > 0 && (inPlace || turn.through === 1 || canFork)}
                      hasCheckpoint={turn.through > 0 && checkpoints.includes(turn.through)}
                      promptActions={actions}
                      onImplement={canImplement && turn === lastTurn && turn.plans.length > 0 ? implement : null}
                      {...(turn === lastTurn && retryTurn && onRetryTurn ? { canRetryTurn: true, onRetryTurn } : {})}
                      opinions={opinionsOf(turn.through)}
                      nameOfHarness={harnessName}
                      onOpinion={askOpinion}
                      onSideThread={askAside}
                      onOpenOpinion={openOpinion}
                      onReview={review}
                    />
                    </CrashGuard>
                  </Fragment>
                ))}
                {status === "compacting" ? <CompactionLive /> : null}
              </div>
              </FoldContext.Provider>
              </RowOpenContext.Provider>
            </ArrivalsContext.Provider>
            </BringBackContext.Provider>
            </RaiseBudgetContext.Provider>
          </OpenChatContext.Provider>
          </ReplyContext.Provider>
        </ChatIdContext.Provider>
      </div>
      <QuoteButton scope={scroller} />
      <TurnRail
        turns={turns}
        active={promptedIds.length < MIN_PROMPTS ? null : reading.chapter}
        scroller={scroller}
        onReveal={reveal}
        onBeforeGo={leaveEnd}
      />

      {/* The find bar owns the top corner while it is open; going back leaves the end of the chat, so the end stops pulling the view down. */}
      <StickyPrompt
        turns={turns}
        turnId={reading.sticky}
        scroller={scroller}
        hidden={find !== null}
        onBeforeGo={leaveEnd}
      />
      {jumpShown.render ? (
        <button type="button" className={`jump${jumpShown.leaving ? " is-leaving" : ""}`} aria-label="Jump to latest" title="Jump to latest" tabIndex={jumpShown.leaving ? -1 : undefined} onClick={jump}>
          <IconChevronDown size={14} aria-hidden="true" />
        </button>
      ) : null}
    </div>
  );
}
