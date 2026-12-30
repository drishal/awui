// The notice stack, drawn: cards behind one another, newest in front, fanned out
// into a list while the pointer or focus is on it. All the deciding (order, cap,
// merging, timers) is toast-stack.ts; this holds the state and the one timer,
// and a sideways swipe on a phone (gestures.ts) dismisses a card.
import { useCallback, useEffect, useRef, useState } from "react";
import { releaseIntent, sample, type Sample } from "../release-motion.js";
import { springBack } from "../gesture-return.js";
import { IconX } from "../icons.js";
import { dismissToast, DOCK_GAP, holdToasts, layoutToasts, nextDeadline, pushToast, releaseToasts, stackInset, stackOffset, sweepToasts, type Toast, type ToastInput } from "../toast-stack.js";

/** What a stack on a wide screen hangs below: the main chat's sticky prompt, and the head of whichever pane is open beside it. */
const HEADS = '[data-pane="main"] .sticky-prompt, .side-pane-slot :is(.side-strip, .side-sub), .document-pane-slot .document-head, .work-pane-face :is(.terminal-head, .github-head)';

export interface Toasts {
  stack: Toast[];
  push: (input: ToastInput) => void;
  dismiss: (id: string) => void;
  hold: () => void;
  release: () => void;
}

/** The stack's state and its timer. A pushed notice while the stack is held waits with the others. */
export function useToasts(): Toasts {
  const [stack, setStack] = useState<Toast[]>([]);
  const held = useRef(false);
  useEffect(() => {
    const next = nextDeadline(stack);
    if (next === null) return;
    const timer = window.setTimeout(() => setStack((s) => sweepToasts(s, Date.now())), Math.max(0, next - Date.now()) + 5);
    return () => window.clearTimeout(timer);
  }, [stack]);
  const push = useCallback((input: ToastInput) => setStack((s) => pushToast(s, input, Date.now(), held.current)), []);
  const dismiss = useCallback((id: string) => setStack((s) => dismissToast(s, id, Date.now())), []);
  const hold = useCallback(() => {
    held.current = true;
    setStack((s) => holdToasts(s, Date.now()));
  }, []);
  const release = useCallback(() => {
    held.current = false;
    setStack((s) => releaseToasts(s, Date.now()));
  }, []);
  return { stack, push, dismiss, hold, release };
}

export function ToastStack({ toasts, onOpen }: { toasts: Toasts; onOpen: (t: Toast) => void }) {
  const { cards, hidden } = layoutToasts(toasts.stack);
  // Fanned while the pointer is over it or focus is in it; the +N button also toggles it, for touch.
  const [pointer, setPointer] = useState(false);
  const [focus, setFocus] = useState(false);
  const [pinned, setPinned] = useState(false);
  const open = pointer || focus || pinned;
  const holding = pointer || focus || pinned;
  const { hold, release } = toasts;
  const frame = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const root = frame.current;
    if (!root) return;
    // Everything the dock can grow with (the status stack above the box, an approval card taking the box's
    // place): a notice must clear the topmost of them, and each is watched, so an approval arriving under
    // a notice pushes it up instead of being covered. The opaque sticky prompt is part of that clearance.
    const dock = ['[data-pane="main"] .status-stack', '[data-pane="main"] [data-testid="approval-card"]', '[data-pane="main"] .composer', '[data-pane="main"] .sticky-prompt'];
    const place = () => {
      const tops = dock.flatMap((selector) => [...document.querySelectorAll<HTMLElement>(selector)].map((el) => el.getBoundingClientRect().top));
      const fan = open ? cards.length * 50 : 6 * (cards.length - 1);
      if (tops.length > 0) root.style.setProperty("--toast-bottom", `${stackOffset(window.innerHeight, Math.min(...tops), fan)}px`);
      // A wide screen follows only the opaque sticky prompt and the head of a pane beside the chat (its Close is
      // there); changing the fan then cannot make the top move out from under a hovering pointer. The CSS fallback
      // keeps it below the top chrome.
      const heads = [...document.querySelectorAll<HTMLElement>(HEADS)].map((el) => el.getBoundingClientRect().bottom).filter((bottom) => bottom > 0);
      if (heads.length > 0) root.style.setProperty("--toast-top", `${DOCK_GAP + Math.max(...heads)}px`);
      // The surface must be visible and stationary; a departing or remounting card never becomes a layout basis.
      const panels = [...document.querySelectorAll<HTMLElement>(".context-panel.is-expanded:not(.is-pane-out)")];
      const visible = panels.find((el) => {
        const rect = el.getBoundingClientRect();
        if (rect.width === 0 || rect.height === 0) return false;
        return getComputedStyle(el).visibility !== "hidden";
      });
      const width = visible?.getBoundingClientRect().width ?? 0;
      root.style.setProperty("--toast-right", `${stackInset(width)}px`);
    };
    if (typeof ResizeObserver === "undefined") {
      place();
      return;
    }
    const observer = new ResizeObserver(place);
    const watch = () => {
      for (const selector of [...dock, "[data-pane=\"main\"] .conversation-wrap", ".context-panel"]) {
        for (const el of document.querySelectorAll(selector)) observer.observe(el);
      }
    };
    watch();
    observer.observe(document.documentElement);
    place();
    // The rail, the dock and the approval card come and go as chats open and close, and a notice raised
    // before one of them mounted would otherwise keep measuring what was there when it arrived (a card
    // raised on the start screen sat over the rail of the chat opened a second later). One animation frame
    // after the page's structure changes, watch what is new and place again; observing an element twice is a no-op.
    let frameId = 0;
    const mutations = new MutationObserver(() => {
      if (frameId) return;
      frameId = requestAnimationFrame(() => {
        frameId = 0;
        watch();
        place();
      });
    });
    mutations.observe(document.body, { childList: true, subtree: true });
    return () => {
      observer.disconnect();
      mutations.disconnect();
      if (frameId) cancelAnimationFrame(frameId);
    };
  }, [cards.length, open]);
  useEffect(() => (holding ? hold() : release()), [holding, hold, release]);
  useEffect(() => {
    if (toasts.stack.length === 0) setPinned(false);
  }, [toasts.stack.length]);
  if (cards.length === 0) return null;
  return (
    <div
      className="toast-stack"
      data-testid="toast-stack"
      ref={frame}
      // One live region for the whole stack. The cards are its contents, so a status role inside each
      // card would make every notice announce itself twice.
      role="status"
      data-open={open}
      style={{ "--n": cards.length } as React.CSSProperties}
      onPointerEnter={(e) => e.pointerType === "mouse" && setPointer(true)}
      onPointerLeave={() => setPointer(false)}
      onFocus={() => setFocus(true)}
      onBlur={(e) => !e.currentTarget.contains(e.relatedTarget) && setFocus(false)}
    >
      {cards.map(({ toast, slot }) => (
        <ToastCard key={toast.id} toast={toast} slot={slot} onOpen={() => onOpen(toast)} onDismiss={() => toasts.dismiss(toast.id)} />
      ))}
      {hidden > 0 ? (
        <button type="button" className="toast-more" aria-pressed={pinned} aria-label={`${hidden} more notices`} onClick={() => setPinned((v) => !v)}>
          +{hidden}
        </button>
      ) : null}
    </div>
  );
}

function ToastCard({ toast, slot, onOpen, onDismiss }: { toast: Toast; slot: number; onOpen: () => void; onDismiss: () => void }) {
  const drag = useRef<{ id: number; x: number; y: number; samples: Sample[] } | null>(null);
  const { action, sessionId } = toast;
  const text = (
    <>
      {toast.text}
      {toast.count > 1 && !action ? <span className="toast-count"> ×{toast.count}</span> : null}
    </>
  );
  const stop = useRef<(() => void) | undefined>(undefined);
  const offset = useRef(0);
  useEffect(() => {
    if (toast.leaving) stop.current?.();
    return () => stop.current?.();
  }, [toast.leaving]);
  const write = (el: HTMLElement, dx: number) => {
    offset.current = dx;
    if (dx) el.style.setProperty("--dx", `${dx}px`);
    else el.style.removeProperty("--dx");
  };
  const finish = (e: React.PointerEvent<HTMLElement>) => {
    const active = drag.current;
    if (!active || e.pointerId !== active.id) return;
    drag.current = null;
    const el = e.currentTarget;
    const cancelled = e.type === "pointercancel";
    if (!cancelled) sample(active.samples, { dx: e.clientX - active.x, dy: e.clientY - active.y, at: e.timeStamp });
    const decision = releaseIntent(active.samples, undefined, cancelled);
    if (decision.action === "dismiss") {
      delete el.dataset.dragging;
      onDismiss();
      return;
    }
    stop.current = springBack(offset.current, offset.current ? decision.vx * 1000 : 0, dx => {
      write(el, dx);
      if (!dx) delete el.dataset.dragging;
    });
  };
  return (
    <div
      className="toast"
      // An Undo card is "toast" (what the mark-change specs look for); a news card is "notice", so one of each never clashes.
      // The card itself carries no status role: the stack above is the one live region.
      data-testid={action ? "toast" : "notice"}
      data-kind={toast.kind ?? (action ? "undo" : null)}
      data-leaving={toast.leaving ? "" : undefined}
      // The slot is an attribute as well as a custom property: the stylesheet hides a back card's accent
      // rule by it, which a `style` string selector would make brittle.
      data-slot={slot}
      style={{ "--slot": slot } as React.CSSProperties}
      onKeyDown={(e) => e.key === "Escape" && onDismiss()}
      // A sideways swipe on a touch screen sends it away; a short one springs back.
      onPointerDown={(e) => {
        if (e.pointerType === "mouse" || drag.current) return;
        stop.current?.();
        drag.current = { id: e.pointerId, x: e.clientX - offset.current, y: e.clientY, samples: [{ dx: offset.current, dy: 0, at: e.timeStamp }] };
        e.currentTarget.dataset.dragging = "";
      }}
      onPointerMove={(e) => {
        if (!drag.current || e.pointerId !== drag.current.id) return;
        const dx = e.clientX - drag.current.x;
        const dy = e.clientY - drag.current.y;
        sample(drag.current.samples, { dx, dy, at: e.timeStamp });
        if (Math.abs(dx) > Math.abs(dy)) write(e.currentTarget, dx);
      }}
      onPointerUp={finish}
      onPointerCancel={finish}
    >
      {sessionId ? (
        <a
          className="toast-text"
          href="#"
          onClick={(e) => {
            e.preventDefault();
            onOpen();
            onDismiss();
          }}
        >
          {text}
        </a>
      ) : (
        <span className="toast-text">{text}</span>
      )}
      {action ? (
        <button
          type="button"
          className="btn btn-small btn-ghost"
          onClick={() => {
            action.run();
            onDismiss();
          }}
        >
          {action.label} <kbd>Ctrl+Z</kbd>
        </button>
      ) : null}
      <button type="button" className="icon-btn toast-close" aria-label="Dismiss" onClick={onDismiss}>
        <IconX size={12} />
      </button>
    </div>
  );
}
