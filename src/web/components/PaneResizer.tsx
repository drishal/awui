// The handle on a right-side pane's inner edge: the sidebar's resizer, mirrored. It lives inside the pane (the pane
// is its parent, so it arrives and leaves with the pane's own motion) and resizes it by pointer drag, arrow keys
// (Shift for larger steps), Home/End, and Enter or a double-click for the default width.
// A drag writes the pane's CSS variable straight onto the row that carries its width (`.main-split`, or `.context-work`
// for Active work's detail), so a move re-lays-out the panes without rendering the app; the settled width goes through `onCommit` once.
import { useEffect, useRef, useState } from "react";
import { clampPane, paneBounds, paneKey, type PaneKind } from "../pane-widths.js";

interface Props {
  kind: PaneKind;
  /** The accessible name, "Resize the terminal". */
  label: string;
  /** The stored width, or null while the stylesheet's default applies. */
  width: number | null;
  onCommit: (kind: PaneKind, width: number | null) => void;
}

function scopeOf(handle: HTMLElement): { pane: HTMLElement; scope: HTMLElement; main: HTMLElement | null; inset: number } | null {
  const pane = handle.parentElement;
  if (!pane) return null;
  const context = handle.closest<HTMLElement>(".context-work");
  // Active work's stationary slot carries its gutter. The face slides inside it and must not supply drag measurements.
  if (context) return { pane: pane.parentElement!, scope: context, main: context.querySelector<HTMLElement>('[data-pane="main"]'), inset: pane.parentElement!.classList.contains("is-desktop-host") ? 24 : 0 };
  // Every other pane is a split of the window's row, beside the whole page. Its slot is that row's own child.
  const split = handle.closest<HTMLElement>(".main-split");
  const slot = handle.closest<HTMLElement>(".side-pane-slot, .document-pane-slot, .work-panel-slot");
  return split && slot ? { pane: slot, scope: split, main: split.querySelector<HTMLElement>(":scope > .main"), inset: 0 } : null;
}

export function PaneResizer({ kind, label, width, onCommit }: Props) {
  const handle = useRef<HTMLDivElement>(null);
  const drag = useRef<{ x: number; start: number; last: number; bounds: { min: number; max: number }; scope: HTMLElement } | null>(null);
  const [dragging, setDragging] = useState(false);
  // The width actually drawn (a default is a share of the room, not a stored number), for the separator's value.
  const [drawn, setDrawn] = useState<number | null>(width);
  useEffect(() => {
    const pane = handle.current ? scopeOf(handle.current)?.pane : null;
    if (!pane) return;
    // offsetWidth, never a bounding box: a running spring includes translation in that box.
    const measure = () => {
      const pane = handle.current ? scopeOf(handle.current)?.pane : null;
      setDrawn(pane ? pane.offsetWidth - (scopeOf(handle.current!)?.inset ?? 0) : 0);
    };
    const observer = new ResizeObserver(measure);
    observer.observe(pane);
    return () => observer.disconnect();
  }, []);
  useEffect(() => () => document.body.classList.remove("is-resizing"), []);

  const bounds = () => {
    const at = handle.current ? scopeOf(handle.current) : null;
    if (!at) return null;
    return { ...at, width: at.pane.offsetWidth - at.inset, bounds: paneBounds(kind, at.pane.offsetWidth - at.inset, at.main?.offsetWidth ?? 0) };
  };
  const end = (event: React.PointerEvent<HTMLDivElement>) => {
    const d = drag.current;
    if (!d) return;
    drag.current = null;
    if (event.currentTarget.hasPointerCapture(event.pointerId)) event.currentTarget.releasePointerCapture(event.pointerId);
    document.body.classList.remove("is-resizing");
    setDragging(false);
    if (d.last !== d.start || width !== null) onCommit(kind, d.last);
    // A click on the handle is not a choice of width: the default stays the stylesheet's share of the room.
    else d.scope.style.removeProperty(`--pane-${kind}`);
  };
  const reset = () => {
    // The default is the stylesheet's: drop the inline variable a drag may have left before React's own update.
    (handle.current ? scopeOf(handle.current) : null)?.scope.style.removeProperty(`--pane-${kind}`);
    onCommit(kind, null);
  };

  return <div
    ref={handle}
    className={`pane-resizer${dragging ? " is-dragging" : ""}`}
    role="separator"
    aria-orientation="vertical"
    aria-label={label}
    aria-valuenow={drawn ?? undefined}
    aria-valuetext={drawn ? `${drawn} pixels wide` : undefined}
    tabIndex={0}
    title="Drag to resize · arrows · Shift for large steps · double-click or Enter to reset"
    onPointerDown={(event) => {
      if (event.button !== 0) return;
      const at = bounds();
      if (!at) return;
      event.preventDefault();
      event.currentTarget.setPointerCapture(event.pointerId);
      drag.current = { x: event.clientX, start: at.width, last: at.width, bounds: at.bounds, scope: at.scope };
      document.body.classList.add("is-resizing");
      setDragging(true);
    }}
    onPointerMove={(event) => {
      const d = drag.current;
      if (!d) return;
      // The handle is on the pane's left edge: moving left widens it.
      d.last = clampPane(d.start - (event.clientX - d.x), d.bounds);
      d.scope.style.setProperty(`--pane-${kind}`, `${d.last}px`);
    }}
    onPointerUp={end}
    onPointerCancel={end}
    onLostPointerCapture={end}
    onDoubleClick={reset}
    onKeyDown={(event) => {
      const at = bounds();
      if (!at) return;
      const next = paneKey(event.key, at.width, at.bounds, event.shiftKey);
      if (next === null) return;
      event.preventDefault();
      event.stopPropagation();
      if (next === "reset") reset();
      else onCommit(kind, next);
    }}
  />;
}
