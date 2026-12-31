// Context occupancy ring, for every harness that reports its own figure (Pi,
// omp, Hermes, Claude Code, Codex, Grok, DeepSeek Harness, OpenCode). Its
// popover holds the whole picture, in DeepSeek Harness's sections: what fills
// the context window, the session's tokens, and model timing. On a phone the
// popover is the same body drawn as a bottom sheet (Dialog); the desktop keeps
// the anchored popover. Its foot opens the full view — the same sections at a
// dialog's width, plus the space left and the latest turn's time (TimingView).
// Hidden until the harness reports a percentage (context-tone.ts holds that
// rule and the amber/red lines). Beside it, the draft's estimated size once it
// is worth a mention (token-estimate.ts), which stays even where the ring is
// hidden; the panel adds what sending it does to the context.
import { type CSSProperties, useDeferredValue, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { ChatItem, ChatStatus, ContextPoint, ContextUsage, DelegatedTaskView, SessionUsage } from "../../shared/protocol.js";
import { cacheExpiry, capacityMix, visibleShare } from "../usage.js";
import { tokenCount } from "../context-panel.js";
import { delegatedUsage } from "../context-insight.js";
import { Collapse } from "./Collapse.js";
import { ContextCapacity } from "./ContextCapacity.js";
import { CONTEXT_DANGER_PERCENT, CONTEXT_WARN_PERCENT, contextTone, hasContextFigure, ringPercent } from "../context-tone.js";
import { contextSwatch } from "../context-swatch.js";
import { coarse } from "../gestures.js";
import { useDismiss, useLeave, useNow } from "../hooks.js";
import { usePopupMorph } from "../model-morph.js";
import { sparkline, SPARK_H, SPARK_W } from "../sparkline.js";
import { type DraftSize, draftRow, draftSize, draftWarning } from "../token-estimate.js";
import { buildTurns, type Turn } from "../turns.js";
import { ContextList, ContextRow } from "./ContextRows.js";
import { RefreshButton } from "./RefreshButton.js";
import { Dialog } from "./Dialog.js";
import { IconChevronRight, Spinner } from "../icons.js";
import { TimingView } from "./TimingView.js";
import { Dot } from "./Dot.js";
import { Rolling } from "./Rolling.js";

function compact(n: number): string {
  if (n >= 1_000_000) return `${(n / 1_000_000).toFixed(n >= 10_000_000 ? 0 : 1).replace(/\.0$/, "")}M`;
  if (n >= 1000) return `${(n / 1000).toFixed(n >= 10_000 ? 0 : 1).replace(/\.0$/, "")}K`;
  return String(n);
}

const full = (n: number) => n.toLocaleString("en-US");

function duration(ms: number): string {
  if (ms < 1000) return `${ms}ms`;
  const s = ms / 1000;
  if (s < 60) return `${s.toFixed(s < 10 ? 1 : 0)}s`;
  return `${Math.floor(s / 60)}m ${Math.round(s % 60)}s`;
}

function Row({
  label,
  value,
  color,
  title,
  hover,
  state,
}: {
  label: string;
  value: string;
  color?: string | undefined;
  title?: string;
  /** Makes the row focusable and reports it being looked at (pointer or keyboard); null when it is left. */
  hover?: (on: boolean) => void;
  /** "dim" while another row is looked at; "busy" while the harness works on it (compacting). */
  state?: "dim" | "busy" | undefined;
}) {
  return (
    <div
      className="usage-row"
      title={title}
      data-state={state}
      tabIndex={hover ? 0 : undefined}
      onMouseEnter={hover ? () => hover(true) : undefined}
      onMouseLeave={hover ? () => hover(false) : undefined}
      onFocus={hover ? () => hover(true) : undefined}
      onBlur={hover ? () => hover(false) : undefined}
    >
      <span className="usage-label">
        {color ? <span className="usage-swatch" style={{ background: color }} aria-hidden="true" /> : null}
        {label}
      </span>
      <span className="usage-value">{value}</span>
    </div>
  );
}

/** A share of the window as the headline writes it. */
const share = (pct: number) => (pct < 1 ? "<1%" : `${Math.round(pct)}%`);

/**
 * The sections, for the anchored popover and the phone's bottom sheet; `onShowMore`
 * adds the foot that opens the full view (DetailsBody, below).
 */
function UsageBody({
  context,
  usage,
  draft,
  canCompact,
  history,
  compacting,
  compacted,
  onRefresh,
  onShowMore,
}: {
  context: ContextUsage;
  usage: SessionUsage | null;
  draft: DraftSize | null;
  canCompact: boolean;
  history: ContextPoint[];
  compacting: boolean;
  compacted: boolean;
  /** Asks the harness for the figure again (and its models, whose windows it is measured against). */
  onRefresh: () => Promise<void>;
  /** The compact view's foot: opens the full dialog. */
  onShowMore?: (() => void) | undefined;
}) {
  const pct = Math.max(0, Math.min(100, context.percent ?? 0));
  const categories = context.categories?.filter((x) => x.tokens > 0) ?? [];
  // Looking at a row (hover or focus) puts that part in the headline and dims the others.
  const [look, setLook] = useState<string | null>(null);
  const looked = categories.find((x) => x.id === look) ?? null;
  const headline = looked ? share((looked.tokens / context.window) * 100) : share(pct);
  const spark = useMemo(() => sparkline(history), [history]);
  const warning = draft ? draftWarning(draft, canCompact) : null;

  const uncached = usage ? usage.input + usage.cacheWrite : 0;
  const inputTotal = usage ? uncached + usage.cachedInput : 0;
  const cap = capacityMix(context);
  const expiry = usage ? cacheExpiry(usage) : "No live expiry";
  const cacheHit = inputTotal > 0 && usage ? `${Math.round((usage.cachedInput / inputTotal) * 100)}%` : "—";
  const timed = usage !== null && (usage.llmMs !== null || usage.tokensPerSecond !== null);
  // A fresh session has nothing to report but zeros; show those sections after its first model call.
  const used = usage !== null && usage.steps > 0 ? usage : null;

  return (
    <>
      <section className="usage-section" aria-label="Context">
        <div className="usage-head">
          <span>
            <strong data-testid="context-headline">
              <Rolling text={headline} />
            </strong>{" "}
            {looked ? looked.label : "of context used"}
          </span>
          <span className="usage-head-end">
            <span className="usage-value">{context.tokens !== null ? `${compact(context.tokens)} / ${compact(context.window)}` : compact(context.window)}</span>
            <RefreshButton onRefresh={onRefresh} size={14} label="Refresh context" />
          </span>
        </div>
        {spark ? (
          <svg className="usage-spark" viewBox={`0 0 ${SPARK_W} ${SPARK_H}`} width={SPARK_W} height={SPARK_H} role="img" aria-label={spark.label} data-testid="context-sparkline">
            <line className="usage-spark-warn" x1="0" x2={SPARK_W} y1={spark.warnY} y2={spark.warnY} />
            <path className="usage-spark-line" d={spark.path} fill="none" />
            {spark.points.map((p, i) => (p.drop ? <circle key={i} className="usage-spark-drop" cx={p.x} cy={p.y} r="2.5" /> : null))}
          </svg>
        ) : null}
        <ContextCapacity mix={cap} />
        <span className="context-expiry-label" title={expiry === "No live expiry" ? "No live provider expiry is reported here; this does not mean that the cache is expired." : undefined}>Cache: {expiry}</span>
        <div className="usage-bar" aria-hidden="true">
          {categories.length > 0 ? (
            categories.map((x, i) => (
              <span key={x.id} className={look !== null && look !== x.id ? "is-dim" : undefined} style={{ width: `${(x.tokens / context.window) * 100}%`, background: contextSwatch(x, i) }} />
            ))
          ) : (
            <span style={{ width: `${pct}%`, background: "currentColor" }} />
          )}
        </div>
        {categories.map((x, i) => (
          <Row
            key={x.id}
            label={x.label}
            value={compact(x.tokens)}
            color={contextSwatch(x, i)}
            title={`${full(x.tokens)} tokens (estimated)`}
            hover={(on) => setLook((cur) => (on ? x.id : cur === x.id ? null : cur))}
            state={compacting && x.id === "messages" ? "busy" : look !== null && look !== x.id ? "dim" : undefined}
          />
        ))}
        {compacting ? (
          <p className="usage-note usage-compacting" role="status" data-testid="compacting-context">
            <Spinner size={12} /> <strong>Compacting context…</strong>
            <span className="usage-compacting-detail">The current size stays until the harness reports the new one.</span>
          </p>
        ) : null}
        {compacted ? (
          <p className="usage-note usage-compacted" role="status" data-testid="compacted">
            Compacted ✓
          </p>
        ) : null}
        {draft ? (
          <p className={`usage-note usage-draft${draft.near ? " is-near" : ""}`} data-testid="draft-row">
            {draftRow(draft)}
            {warning ? <strong>{warning}</strong> : null}
          </p>
        ) : null}
      </section>

      {used ? (
        <section className="usage-section" aria-label="Tokens">
          <div className="usage-head">
            <span>Tokens this session</span>
            <span className="usage-value">{full(inputTotal + used.output)}</span>
          </div>
          <Row label="Cache hit" value={cacheHit} />
          <Row label="Uncached input" value={full(uncached)} />
          <Row label="Cached input" value={full(used.cachedInput)} />
          <Row label="Output" value={full(used.output)} />
          {used.cost !== null ? <Row label="Cost" value={`$${used.cost.toFixed(used.cost < 1 ? 4 : 2)}`} /> : null}
        </section>
      ) : null}

      {used ? (
        <section className="usage-section" aria-label="Session">
          <div className="usage-head">
            <span>Session</span>
            <span className="usage-value">
              {used.turns} {used.turns === 1 ? "turn" : "turns"}
              <Dot />
              {used.steps} {used.steps === 1 ? "step" : "steps"}
            </span>
          </div>
          <Row label="LLM time" value={used.llmMs !== null ? duration(used.llmMs) : "—"} />
          <Row label="Avg time to first token" value={used.ttftMs !== null ? duration(used.ttftMs) : "—"} />
          <Row label="Tokens per second" value={used.tokensPerSecond !== null ? `${used.tokensPerSecond} tok/s` : "—"} />
          {!timed ? <p className="usage-note">Timing is measured from runs this server watches.</p> : null}
        </section>
      ) : null}

      {onShowMore ? (
        <button type="button" className="usage-more" data-testid="usage-more" onClick={onShowMore}>
          Show more
          <IconChevronRight size={13} />
        </button>
      ) : null}
    </>
  );
}

/** Per-element sizes and colours travel as custom properties set through the style prop (CSSOM, so the strict CSP allows them). */
const vars = (v: Record<string, string | number>) => v as CSSProperties;

/** A figure and its unit apart ("46s" → 46 and s), for the tiles; anything else stays whole. */
function figureUnit(text: string): { figure: string; unit: string } {
  const m = /^(\d+(?:\.\d+)?)(ms|s)$/.exec(text);
  return m ? { figure: m[1] as string, unit: m[2] as string } : { figure: text, unit: "" };
}

const sharePct = (n: number, whole: number) => {
  if (whole <= 0) return "—";
  const p = (n / whole) * 100;
  return p > 0 && p < 0.1 ? "<0.1%" : p < 10 ? `${p.toFixed(1)}%` : `${Math.round(p)}%`;
};

/**
 * The full view's body: the window as a hero (its headline, history, a meter of every part, and the
 * legend that is also the interactive rows), the session's tokens and timing as cards, and the latest
 * turn's waterfall. The popover and the phone sheet keep UsageBody's plainer list; this is only for the
 * dialog, which has the room. Every hook the list had survives (the headline's test id, the dimming rows,
 * the sparkline's label, the draft note), so the two read the same to a test or a screen reader.
 */
function DetailsBody({
  context,
  usage,
  delegated,
  draft,
  canCompact,
  history,
  compacting,
  compacted,
  turn,
  onRefresh,
  workspace,
}: {
  context: ContextUsage;
  usage: SessionUsage | null;
  /** Exact results children reported, different from the parent's context window. */
  delegated: DelegatedTaskView[];
  draft: DraftSize | null;
  canCompact: boolean;
  history: ContextPoint[];
  compacting: boolean;
  compacted: boolean;
  /** The latest turn of the chat, for its waterfall; null where there is none (or none with times). */
  turn: Turn | null;
  onRefresh: () => Promise<void>;
  workspace: string;
}) {
  const pct = Math.max(0, Math.min(100, context.percent ?? 0));
  const capacity = capacityMix(context);
  const categories = context.categories?.filter((x) => x.tokens > 0) ?? [];
  const [look, setLook] = useState<string | null>(null);
  const looked = categories.find((x) => x.id === look) ?? null;
  const spark = useMemo(() => sparkline(history), [history]);
  const warning = draft ? draftWarning(draft, canCompact) : null;
  const inUse = context.tokens ?? categories.reduce((n, x) => n + x.tokens, 0);
  const free = context.tokens !== null ? Math.max(0, context.window - context.tokens) : null;
  const headline = looked ? share((looked.tokens / context.window) * 100) : share(pct);

  const uncached = usage ? usage.input + usage.cacheWrite : 0;
  const inputTotal = usage ? uncached + usage.cachedInput : 0;
  const used = usage !== null && usage.steps > 0 ? usage : null;
  const tokenTotal = used ? inputTotal + used.output : 0;
  const cacheHit = inputTotal > 0 && used ? Math.round((used.cachedInput / inputTotal) * 100) : null;
  const timed = usage !== null && (usage.llmMs !== null || usage.tokensPerSecond !== null);
  const llm = figureUnit(used?.llmMs != null ? duration(used.llmMs) : "—");
  const ttft = figureUnit(used?.ttftMs != null ? duration(used.ttftMs) : "—");
  const expiry = cacheExpiry(usage ?? { turns: 0, steps: 0, input: 0, cachedInput: 0, cacheWrite: 0, output: 0, cost: null, llmMs: null, ttftMs: null, tokensPerSecond: null });
  const childUsage = delegatedUsage(delegated);
  const mix = used
    ? [
        { id: "cached", label: "Cached input", note: "Read back from the cache", n: used.cachedInput, color: "var(--info)" },
        { id: "uncached", label: "Uncached input", note: "Sent fresh or written to cache", n: uncached, color: "var(--orange)" },
        { id: "output", label: "Output", note: "Written by the model", n: used.output, color: "var(--ok)" },
      ]
    : [];

  return (
    <div className="usage-dash">
      <section className="usage-section usage-hero" aria-label="Context" data-tone={contextTone(pct)} style={vars({ "--s": 0 })}>
        <div className="usage-hero-top">
          <div>
            <div className="usage-card-head usage-head-tight">
              <span className="usage-eyebrow">Context window</span>
              {compacted ? (
                <span className="usage-pill usage-compacted" role="status" data-testid="compacted">
                  Compacted ✓
                </span>
              ) : null}
              <RefreshButton onRefresh={onRefresh} size={14} label="Refresh context" />
            </div>
            <div className="usage-figure">
              <strong className="usage-big" data-testid="context-headline">
                <Rolling text={headline} />
              </strong>
              <div className="usage-figure-words">
                <span className="usage-figure-label">{looked ? looked.label : "of context used"}</span>
                <span className="usage-figure-sub">
                  {looked ? (
                    <>
                      <b>{compact(looked.tokens)}</b> tokens · {share((looked.tokens / Math.max(1, inUse)) * 100)} of what is used
                    </>
                  ) : context.tokens !== null ? (
                    <>
                      <b>{compact(context.tokens)}</b> of {compact(context.window)} tokens{free !== null ? ` · ${compact(free)} free` : ""}
                    </>
                  ) : (
                    <>{compact(context.window)} token window</>
                  )}
                </span>
              </div>
            </div>
          </div>
          {spark ? (
            <div className="usage-trend">
              <span className="usage-eyebrow">Per turn</span>
              <svg className="usage-spark" viewBox={`0 0 ${SPARK_W} ${SPARK_H}`} width={SPARK_W} height={SPARK_H} role="img" aria-label={spark.label} data-testid="context-sparkline">
                <path className="usage-spark-area" d={spark.area} />
                <line className="usage-spark-warn" x1="0" x2={SPARK_W} y1={spark.warnY} y2={spark.warnY} />
                <path className="usage-spark-line" d={spark.path} fill="none" pathLength="1" />
                {spark.points.map((p, i) => (p.drop ? <circle key={i} className="usage-spark-drop" cx={p.x} cy={p.y} r="2.5" /> : null))}
                <circle className="usage-spark-halo" cx={spark.end.x} cy={spark.end.y} r="4" />
                <circle className="usage-spark-end" cx={spark.end.x} cy={spark.end.y} r="1.8" />
              </svg>
            </div>
          ) : null}
        </div>

        {/* The legend only: the segmented window meter under it is this card's one bar. */}
        <ContextCapacity mix={capacity} bar={false} />
        <div className="usage-meter-wrap">
          {/* The one bar: the harness's slices, with the shared fluid edge at the used share (fluid-progress.css). */}
          <div className="usage-bar usage-meter fluid-fill is-partial" aria-hidden="true" style={vars({ "--filled": `${visibleShare(capacity.filledShare)}%` })}>
            <div className="usage-meter-fill">
              {categories.length > 0 ? (
                categories.map((x, i) => <span key={x.id} className={look !== null && look !== x.id ? "is-dim" : undefined} style={vars({ "--w": `${(x.tokens / context.window) * 100}%`, "--c": contextSwatch(x, i) as string })} />)
              ) : (
                <span style={vars({ "--w": `${pct}%`, "--c": "var(--accent)" })} />
              )}
            </div>
          </div>
          <span className="usage-mark" data-mark="warn" data-label={`${CONTEXT_WARN_PERCENT}%`} style={vars({ "--at": `${CONTEXT_WARN_PERCENT}%` })} aria-hidden="true" />
          <span className="usage-mark" data-mark="danger" data-label={`${CONTEXT_DANGER_PERCENT}%`} style={vars({ "--at": `${CONTEXT_DANGER_PERCENT}%` })} aria-hidden="true" />
        </div>

        <div className="usage-parts">
          {categories.map((x, i) => (
            <div
              key={x.id}
              className="usage-row"
              title={`${full(x.tokens)} tokens (estimated)`}
              data-state={compacting && x.id === "messages" ? "busy" : look !== null && look !== x.id ? "dim" : undefined}
              style={vars({ "--c": contextSwatch(x, i) as string, "--share": `${(x.tokens / Math.max(1, inUse)) * 100}%`, "--i": i })}
              tabIndex={0}
              onMouseEnter={() => setLook(x.id)}
              onMouseLeave={() => setLook((cur) => (cur === x.id ? null : cur))}
              onFocus={() => setLook(x.id)}
              onBlur={() => setLook((cur) => (cur === x.id ? null : cur))}
            >
              <span className="usage-swatch" aria-hidden="true" />
              <span className="usage-label">{x.label}</span>
              <span className="usage-value">{compact(x.tokens)}</span>
              <span className="usage-pct">{share((x.tokens / Math.max(1, inUse)) * 100)}</span>
              <span className="usage-share" aria-hidden="true" />
            </div>
          ))}
          {free !== null ? (
            <div className="usage-row" title={`${full(free)} tokens left of ${full(context.window)}`}>
              <span className="usage-swatch is-free" aria-hidden="true" />
              <span className="usage-label">Free space</span>
              <span className="usage-value">{compact(free)}</span>
              <span className="usage-pct">{share((free / context.window) * 100)}</span>
            </div>
          ) : null}
        <dl className="context-insight-facts" aria-label="Cache and delegated work">
          <div><dt>Cache</dt><dd>{expiry}</dd></div>
          <div><dt>Delegates</dt><dd>{childUsage ? `${full(childUsage.tokens)} tokens · ${childUsage.children} completed ${childUsage.children === 1 ? "child" : "children"} · ${full(childUsage.cachedInput)} cached input` : "Recorded child sessions, separately"}</dd></div>
          <p className="context-window-note">Window slices are estimates of one context, not parent-versus-agent session totals.</p>
        </dl>
        </div>

        {draft ? (
          <p className={`usage-note usage-draft${draft.near ? " is-near" : ""}`} data-testid="draft-row">
            {draftRow(draft)}
            {warning ? <strong>{warning}</strong> : null}
          </p>
        ) : null}
      </section>

      {used ? (
        <section className="usage-section" aria-label="Tokens" style={vars({ "--s": 1 })}>
          <div className="usage-card-head">
            <span className="usage-eyebrow">Tokens this session</span>
            {cacheHit !== null ? (
              <span className="usage-pill" title={`${full(used.cachedInput)} of ${full(inputTotal)} input tokens read from the cache`}>
                {cacheHit}% cache hit
              </span>
            ) : null}
          </div>
          <div className="usage-total">
            <span className="usage-total-figure">{full(tokenTotal)}</span>
            <span className="usage-total-unit">tokens</span>
          </div>
          <div className="usage-mix" aria-hidden="true">
            {mix.map((m) => (m.n > 0 ? <span key={m.id} style={vars({ "--w": `${(m.n / Math.max(1, tokenTotal)) * 100}%`, "--c": m.color })} /> : null))}
          </div>
          <ul className="usage-mix-list">
            {mix.map((m) => (
              <li key={m.id}>
                <span className="usage-swatch" style={vars({ "--c": m.color })} aria-hidden="true" />
                <span className="usage-label">
                  {m.label}
                  <small>{m.note}</small>
                </span>
                <span className="usage-value">{full(m.n)}</span>
                <span className="usage-pct">{sharePct(m.n, tokenTotal)}</span>
              </li>
            ))}
          </ul>
          {used.cost !== null ? (
            <div className="usage-cost">
              <span className="usage-eyebrow">Cost</span>
              <span className="usage-cost-figure">${used.cost.toFixed(used.cost < 1 ? 4 : 2)}</span>
            </div>
          ) : null}
        </section>
      ) : null}

      {used ? (
        <section className="usage-section" aria-label="Session" style={vars({ "--s": 2 })}>
          <div className="usage-card-head">
            <span className="usage-eyebrow">Session</span>
            <span className="usage-meta">{timed ? "Measured by this server" : "Timing is measured from runs this server watches"}</span>
          </div>
          <dl className="usage-tiles">
            <div className="usage-tile is-surface">
              <dt>{used.turns === 1 ? "Turn" : "Turns"}</dt>
              <dd>
                {used.turns}
                <small>
                  {used.steps} {used.steps === 1 ? "step" : "steps"}
                </small>
              </dd>
            </div>
            <div className="usage-tile is-surface">
              <dt>LLM time</dt>
              <dd>
                {llm.figure}
                {llm.unit ? <span className="usage-unit">{llm.unit}</span> : null}
                <small>model working</small>
              </dd>
            </div>
            <div className="usage-tile is-surface">
              <dt>First token</dt>
              <dd>
                {ttft.figure}
                {ttft.unit ? <span className="usage-unit">{ttft.unit}</span> : null}
                <small>average</small>
              </dd>
            </div>
            <div className="usage-tile is-surface">
              <dt>Throughput</dt>
              <dd>
                {used.tokensPerSecond !== null ? used.tokensPerSecond : "—"}
                {used.tokensPerSecond !== null ? <span className="usage-unit">tok/s</span> : null}
                <small>output</small>
              </dd>
            </div>
          </dl>
        </section>
      ) : null}

      <section className="usage-section" aria-label="This turn" style={vars({ "--s": 3 })}>
        <div className="usage-card-head">
          <span className="usage-eyebrow">Latest turn</span>
          {turn ? (
            <ul className="usage-key" aria-hidden="true">
              <li style={vars({ "--c": "var(--thinking)" })}>Thinking</li>
              <li style={vars({ "--c": "var(--accent)" })}>Tool call</li>
              <li style={vars({ "--c": "var(--ok)" })}>Reply</li>
              <li style={vars({ "--c": "var(--warn)" })}>Slowest</li>
            </ul>
          ) : null}
        </div>
        {turn ? <TimingView turn={turn} workspace={workspace} /> : <p className="usage-note" data-testid="usage-timing-empty">No times reported for this chat yet.</p>}
      </section>
    </div>
  );
}

/**
 * The context pie as a drawing of its own: a faint disc, and the used share as a stroke as wide as
 * its own diameter (r 3.5, width 7), so it fills a sector out to the disc's edge and never reads as
 * a loader. Segments (the harness's categories, in the same swatch as the capacity bar's slices) split
 * that share; the part the harness did not name keeps the track's quiet tone. Without segments the whole
 * share is drawn in the caller's colour: the chip's `tone-*` classes, or the rail's own accent. The arc is
 * drawn in tenths of a percent, so a token tick never repaints it, and its last point carries the liquid
 * meniscus (fluid-progress.css hides it when the setting or motion is off).
 */
export function ContextPie({ percent, size = 16, segments = [] }: { percent: number; size?: number; segments?: Array<{ share: number; color: string }> }) {
  const pct = ringPercent(percent);
  const r = 3.5;
  const c = 2 * Math.PI * r;
  // No segments means the whole share is one arc in the caller's tone, not a "rest" in the track's colour.
  const named = segments.length > 0 ? segments.reduce((n, s) => n + s.share, 0) : 0;
  const rest = Math.max(0, pct - named);
  // The arc ends where its parts do (a rounded percent can sit a little short of their sum).
  const drawn = segments.length > 0 ? Math.min(pct, named) : pct;
  let start = 0;
  const arcs = segments
    .filter((s) => s.share > 0)
    .map((s) => {
      const arc = { ...s, start };
      start += s.share;
      return arc;
    });
  const arc = (share: number, at: number, color: string, key: string) => (
    <circle
      key={key}
      className="context-arc"
      cx="8"
      cy="8"
      r={r}
      fill="none"
      stroke={color}
      strokeWidth={r * 2}
      strokeDasharray={`${(share / 100) * c} ${c}`}
      strokeDashoffset={`${-(at / 100) * c}`}
      transform="rotate(-90 8 8)"
    />
  );
  // The meniscus sits on the arc's end, at the angle the share has reached (0 at the top, clockwise), in the
  // colour of the part it ends.
  const angle = ((drawn / 100) * 360 - 90) * (Math.PI / 180);
  const edge = drawn > 0 && drawn < 100 ? { x: 8 + r * Math.cos(angle), y: 8 + r * Math.sin(angle), color: rest > 0 ? "var(--muted-text)" : (arcs[arcs.length - 1]?.color ?? "currentColor") } : null;
  return (
    <span className="context-pie-wrap" style={{ "--pie-size": `${size}px` } as CSSProperties}>
      <svg width={size} height={size} viewBox="0 0 16 16" aria-hidden="true">
        <circle className="context-disc" cx="8" cy="8" r="7" fill="currentColor" fillOpacity="0.2" />
        <g className="context-slices">
          {arcs.map((a) => arc(a.share, a.start, a.color, String(a.start)))}
          {rest > 0 ? arc(rest, named, "var(--muted-text)", "rest") : null}
          {arcs.length === 0 && rest === 0 ? arc(pct, 0, "currentColor", "share") : null}
        </g>
      </svg>
      {edge ? (
        <span
          className="context-meniscus"
          style={{ "--ex": edge.x, "--ey": edge.y, "--meniscus-color": edge.color } as CSSProperties}
        />
      ) : null}
    </span>
  );
}

/**
 * The full view as the status island's Context section (`status_place: composer`): the Active work panel's own row until
 * it is pressed, then the report unfolds under it and the island grows with it. It is a row again each time the
 * section opens, and the report is only worked out while it shows.
 */
export function ContextUsageSection(props: UsageSectionProps) {
  const [open, setOpen] = useState(false);
  const { context } = props;
  const percent = context.percent ?? 0;
  return (
    <div className="context-details is-in-island island-usage">
      <ContextList>
        <ContextRow
          className="context-usage-row"
          icon={<span className={`context-pie tone-${contextTone(percent)}`}><ContextPie percent={percent} size={18} /></span>}
          title="Context used"
          meta={`${tokenCount(context.tokens)} of ${tokenCount(context.window)} tokens`}
          expanded={open}
          onClick={() => setOpen(!open)}
          aside={<span className="context-row-chevron" aria-hidden="true"><IconChevronRight size={12} className="fold-chevron" /></span>}
        />
      </ContextList>
      <Collapse open={open} unfurl within=".stack-body"><UsageReport {...props} /></Collapse>
    </div>
  );
}

interface UsageSectionProps { context: ContextUsage; usage: SessionUsage | null; delegated: DelegatedTaskView[]; canCompact: boolean; history: ContextPoint[]; compacting: boolean; timing: { items: ChatItem[]; status: ChatStatus; workspace: string }; onRefresh: () => Promise<void> }

/** The full view without its dialog. */
function UsageReport({ context, usage, delegated, canCompact, history, compacting, timing, onRefresh }: UsageSectionProps) {
  const { items, status, workspace } = timing;
  const turn = useMemo(() => buildTurns(items, status).at(-1) ?? null, [items, status]);
  return (
    <div className="usage-details usage-section-inline">
      <DetailsBody context={context} usage={usage} delegated={delegated} draft={null} canCompact={canCompact} history={history} compacting={compacting} compacted={false} turn={turn} onRefresh={onRefresh} workspace={workspace} />
    </div>
  );
}

/** The chip's full view: mounted only while it is open, so a closed chip never folds the chat into turns. */
function ContextDetails({
  context,
  usage,
  delegated,
  draft,
  canCompact,
  history,
  compacting,
  compacted,
  timing,
  onRefresh,
  onClose,
  focusTarget,
}: {
  context: ContextUsage;
  delegated: DelegatedTaskView[];
  usage: SessionUsage | null;
  draft: DraftSize | null;
  canCompact: boolean;
  history: ContextPoint[];
  compacting: boolean;
  compacted: boolean;
  timing: { items: ChatItem[]; status: ChatStatus; workspace: string } | null;
  onRefresh: () => Promise<void>;
  onClose: () => void;
  focusTarget?: () => HTMLElement | null;
}) {
  const items = timing?.items;
  const status = timing?.status;
  const turn = useMemo(() => {
    if (!items || !status) return null;
    const turns = buildTurns(items, status);
    return turns[turns.length - 1] ?? null;
  }, [items, status]);
  return (
    <Dialog title="Context, usage, and timing" onClose={onClose} focusTarget={focusTarget} className="usage-details">
      <DetailsBody context={context} usage={usage} delegated={delegated} draft={draft} canCompact={canCompact} history={history} compacting={compacting} compacted={compacted} turn={turn} onRefresh={onRefresh} workspace={timing?.workspace ?? ""} />
    </Dialog>
  );
}

/** `draft` is the composer's text and image count, for the figure of what sending adds; `canCompact` whether the harness can answer a full window with Compact. */
export function ContextRing({
  context,
  usage,
  delegated,
  draft,
  canCompact,
  history,
  compacting,
  timing,
  onRefresh,
  header = false,
}: {
  context: ContextUsage | null;
  usage: SessionUsage | null;
  /** Completed child-result usage only; running children don't pretend to a known total. */
  delegated: DelegatedTaskView[];
  draft: { text: string; images: number };
  canCompact: boolean;
  history: ContextPoint[];
  compacting: boolean;
  /** The chat's items and status, for the full view's turn timing; null where there is no chat to time. */
  timing: { items: ChatItem[]; status: ChatStatus; workspace: string } | null;
  onRefresh: () => Promise<void>;
  /** A header invocation keeps its own control mounted for both the fallback and the usage dialog. */
  header?: boolean;
}) {
  const [open, setOpen] = useState(false);
  const [details, setDetails] = useState(false);
  const lastInvoker = useRef<HTMLElement | null>(null);
  const { render: showPop, leaving } = useLeave(open);
  const wrap = useRef<HTMLDivElement>(null);
  const pop = useRef<HTMLDivElement>(null);
  const ring = useRef<HTMLButtonElement>(null);
  // Every composer picker takes the one measured glide (model-morph.ts). This panel anchors and clamps itself
  // below, so it borrows the motion alone and the hook never moves it.
  usePopupMorph(ring, pop, showPop, leaving, true, true);

  useDismiss(wrap, open, () => setOpen(false), { escape: true });

  // The context panel's "Open context and timings" row asks this ring (the main pane's own, so a split
  // pane's is untouched) for the full view, not the small popover a click gives. App.tsx sends the event.
  // Context's usage event belongs to this mounted owner. A pending approval cannot discard that listener or its ring.
  useEffect(() => {
    const el = wrap.current;
    if (!el) return undefined;
    const show = () => {
      const active = document.activeElement;
      lastInvoker.current = active instanceof HTMLElement && el.contains(active) ? active : ring.current;
      setOpen(false);
      setDetails(true);
    };
    el.addEventListener("awui:context-details", show);
    return () => el.removeEventListener("awui:context-details", show);
  }, []);

  // The ring sits anywhere in the composer's wrapped control row, so the panel
  // pulls itself back inside the viewport and inside the room above the ring.
  // Measured from the layout box, since the opening animation scales the
  // painted one. (Desktop only; a phone draws the panel as a sheet.)
  useLayoutEffect(() => {
    const el = pop.current;
    const anchor = wrap.current?.getBoundingClientRect();
    if (!open || !el || !anchor) return;
    el.style.removeProperty("--usage-shift");
    el.style.removeProperty("--usage-max-h");
    const room = anchor.top - 16; // its gap above the pill, then its own margin
    if (el.offsetHeight > room) el.style.setProperty("--usage-max-h", `${Math.max(120, room)}px`);
    const left = anchor.right - el.offsetWidth;
    const slack = window.innerWidth - 8 - anchor.right;
    const shift = Math.min(Math.max(0, 8 - left), Math.max(0, slack));
    if (shift > 0) el.style.setProperty("--usage-shift", `${shift}px`);
  }, [open]);

  // "Compacted ✓" for two seconds after a compaction ends; the numbers roll down on their own.
  const [compacted, setCompacted] = useState(false);
  const was = useRef(false);
  useEffect(() => {
    if (compacting) setCompacted(false);
    if (was.current && !compacting) {
      setCompacted(true);
      const t = setTimeout(() => setCompacted(false), 2000);
      was.current = compacting;
      return () => clearTimeout(t);
    }
    was.current = compacting;
    return undefined;
  }, [compacting]);

  // The estimate lags a keystroke rather than holding one up: a draft can be a huge paste.
  const text = useDeferredValue(draft.text);
  const size = useMemo(() => draftSize(text, draft.images, context), [text, draft.images, context]);
  const figure = size ? (
    <span className={`draft-size${size.near ? " is-near" : ""}`} title={draftRow(size)} data-testid="draft-size">
      {size.label}
    </span>
  ) : null;

  // The ring's sectors are the capacity bar's slices: one share list, one swatch. Tenths of a percent are
  // the smallest change the arc can show, so a token tick leaves it alone.
  const slices = useMemo(
    () => (context === null ? [] : capacityMix(context).categories.map((c, i) => ({ share: visibleShare(c.share), color: contextSwatch(c, i) }))),
    [context],
  );

  // Hidden until the harness itself knows how full the window is: an empty ring reads like a spinner.
  // No known percentage stays quiet in the composer. The header still gives a null report its usage action.
  if (context === null || !(header || hasContextFigure(context))) return figure ? <div className="context-ring-wrap" ref={wrap}>{figure}</div> : null;
  const pct = context.percent === null ? 0 : Math.max(0, Math.min(100, context.percent));
  const tone = contextTone(pct);
  const detail = context.percent === null ? "Open context and model usage" : `${compacting ? "Compacting context. " : ""}Context used: ${Math.round(pct)}% of ${compact(context.window)}${context.tokens !== null ? ` · ${compact(context.tokens)} tokens used` : ""}`;
  const peek = { context, usage, draft: size, canCompact, history, compacting, compacted, onRefresh };
  return (
    <div className="context-ring-wrap" ref={wrap}>
      {figure}
      <button
        ref={ring}
        type="button"
        className={`icon-btn context-ring tone-${tone}${compacting ? " is-compacting" : ""}${timing?.status === "running" || compacting ? " is-live" : ""}${header ? " head-usage" : ""}`}
        aria-label={detail}
        aria-expanded={open}
        aria-haspopup="dialog"
        data-testid={header ? "header-context-usage" : "context-ring"}
        onClick={(event) => { lastInvoker.current = event.currentTarget; if (header) { setOpen(false); setDetails(true); } else setOpen((value) => !value); }}
      >
        <ContextPie percent={pct} size={16} segments={slices} />
        {!header ? <span className="context-pct">
          <Rolling text={`${Math.round(pct)}%`} />
        </span> : null}
      </button>
      {showPop && !coarse() ? (
        <div className={`usage-pop${leaving ? " is-leaving" : ""}`} ref={pop} role="dialog" aria-label="Context and usage" data-testid="usage-panel">
          <UsageBody {...peek} onShowMore={() => { lastInvoker.current = ring.current; setOpen(false); setDetails(true); }} />
        </div>
      ) : null}
      {open && coarse() ? (
        <Dialog title="Context and usage" onClose={() => setOpen(false)} className="usage-sheet">
          <UsageBody {...peek} onShowMore={() => { lastInvoker.current = ring.current; setOpen(false); setDetails(true); }} />
        </Dialog>
      ) : null}
      {/* The dialog closed on its own terms: focus comes back to the chip, since the foot that opened it is gone. */}
      {details ? (
        <ContextDetails
          {...peek}
          delegated={delegated}
          timing={timing}
          onClose={() => setDetails(false)}
          focusTarget={() => {
            if (lastInvoker.current?.isConnected) return lastInvoker.current;
            if (ring.current?.isConnected) return ring.current;
            // The header owner unmounted after the work pane brought the composer back. Find its replacement,
            // but never restore focus to another (side) chat's ring.
            return document.querySelector<HTMLButtonElement>('[data-pane="main"] [data-testid="context-ring"], .head-context-group [data-testid="header-context-usage"]');
          }}
        />
      ) : null}
    </div>
  );
}
