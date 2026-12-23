// The context panel's one row language. Each section is one complete card — its header and
// its rows inside the same face — and every row has the same shape: a leading icon in a
// fixed column, a label, an optional second line, and a right-aligned status or action, so a
// run, a job and a review comment read as one system.
// Presentational only: the panel owns the data, the wording lives in context-panel.ts.
import type { ReactNode } from "react";
import { IconChevronDown } from "../icons.js";
import type { ContextSectionId, StatusTone } from "../context-panel.js";
import { Collapse } from "./Collapse.js";

/**
 * One collapsible group. The section is the card — its header, count, and open rows share one
 * face, hairline, and radius — and the body is only the content region inside it, separated
 * from the header by one hairline. A folded group is that same card, its header alone.
 * The body unfurls like a tool card's (Collapse.tsx): its measured height grows on the open spring
 * (--dur-open / --spring) while the moving edge uncovers it laid out whole, and it shuts the same way.
 * A group that loads open mounts at its height and never travels.
 */
export function ContextGroup({ id, label, summary, count, open, attention = false, onToggle, children }: { id: ContextSectionId; label: string; /** The actual pending request, named while the card is its compact pill. */ summary?: string | undefined; count?: number | undefined; open: boolean; attention?: "accent" | "warn" | false; onToggle: (id: ContextSectionId) => void; children: ReactNode }) {
  return <section className={`context-section context-section-${id}${open ? " is-open" : ""}${attention ? " is-attention" : ""}`}>
    <button type="button" className="context-section-head" aria-expanded={open} aria-label={summary ? `${summary}, ${label}, ${open ? "open" : "folded"}` : undefined} onClick={() => onToggle(id)}>
      <h3 title={summary}>{summary ?? label}</h3>
      {attention ? <span className={`context-attention${attention === "warn" ? " is-warn" : ""}`} aria-hidden="true" /> : null}
      {count ? <span className="context-count">{count}</span> : null}
      <IconChevronDown size={12} className="fold-chevron context-fold" />
    </button>
    {/* The body stays the one content region inside the card (tests and styles key on its class), held
        whole in the collapse so a fold uncovers it instead of mounting it empty and filling it in. */}
    <Collapse open={open} unfurl closeMs={id === "questions" ? 120 : undefined}>
      <div className="context-section-body" aria-label={label}>{children}</div>
    </Collapse>
  </section>;
}

export function ContextList({ children }: { children: ReactNode }) {
  return <ul className="context-list">{children}</ul>;
}

/**
 * One row of a card. `note` is a third line for a caveat that would otherwise be a
 * paragraph (a task whose review lives in the status stack); it is rare on purpose.
 * With `onClick` the row is one button (the whole row is the target, not a chevron inside it); the button
 * carries the row's own grid, so the face, height and radius are the list's, never a second chrome.
 */
export function ContextRow({ icon, title, meta, note, aside, actions, harness, className, onClick, expanded, label, current = false, anchorId }: { icon?: ReactNode; title: string; meta?: ReactNode; note?: ReactNode; aside?: ReactNode; actions?: ReactNode; harness?: string | null; /** A row with more room than the list's default (the usage row). */ className?: string; /** The row itself is the control. */ onClick?: () => void; /** The control opens a body under itself: whether it stands open. */ expanded?: boolean; /** What a control row is called and says on hover, when its words are not the name (the usage row: "Open context and timings"). */ label?: string; /** This row is the one in view (a chapter): `aria-current` and a visible mark, never colour alone. */ current?: boolean; /** A DOM anchor a caller can scroll to (`data-chapter`), for a list that follows the reading position. */ anchorId?: string }) {
  const style = harness ? ({ "--harness": `var(--harness-${harness}, var(--accent))` } as React.CSSProperties) : undefined;
  const face = <>
    {icon ? <span className="context-row-icon" aria-hidden="true">{icon}</span> : null}
    <span className="context-row-text">
      <span className="context-row-title" title={title}>{title}</span>
      {meta ? <span className="context-row-meta">{meta}</span> : null}
      {note ? <span className="context-row-note">{note}</span> : null}
    </span>
    {(aside || actions) ? <span className="context-row-aside">{aside}{actions}</span> : null}
  </>;
  if (!onClick) return <li className={`context-row${className ? ` ${className}` : ""}${current ? " is-current" : ""}`} style={style} {...(anchorId ? { "data-chapter": anchorId } : {})} aria-current={current ? "true" : undefined}>{face}</li>;
  return <li className="context-row-slot">
    <button type="button" className={`context-row${className ? ` ${className}` : ""}${current ? " is-current" : ""}`} style={style} {...(anchorId ? { "data-chapter": anchorId } : {})} aria-current={current ? "true" : undefined} aria-expanded={expanded} onClick={onClick} {...(label ? { "aria-label": label, title: label } : {})}>{face}</button>
  </li>;
}

/** A status word with its dot: colour repeats the word, never carries it alone. */
export function ContextStatus({ tone, children }: { tone: StatusTone; children: ReactNode }) {
  return <span className={`context-status is-${tone}`}><span className="context-status-dot" aria-hidden="true" />{children}</span>;
}

/** An icon button on a row: the label is the tooltip and the accessible name. */
export function ContextRowButton({ label, onClick, danger = false, children }: { label: string; onClick: () => void; danger?: boolean; children: ReactNode }) {
  return <button type="button" className={`context-row-button${danger ? " is-danger" : ""}`} aria-label={label} title={label} onClick={onClick}>{children}</button>;
}
