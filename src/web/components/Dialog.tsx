import { useEffect, useRef, useState } from "react";
import { useSwipeDown } from "../gestures.js";
import { motionOff } from "../morph.js";
import { boxOf } from "../measure.js";

/** A phone's sheet rises out of the chip that opened it; this is how long that one move takes. */
const SHEET_GROW_MS = 280;

/** Whether a dialog is a bottom sheet here (styles/phones.css): a narrow, touch-only screen, where nothing
 *  travels sideways. A mouse at 390 px wide still gets a dialog, so it takes no sheet motion. */
function sheetLayout(): boolean {
  return window.matchMedia?.("(hover: none) and (max-width: 640px)").matches ?? false;
}

/**
 * Native modal <dialog>: focus trap, Escape, and inert background for free.
 * On a phone it is a bottom sheet (styles/phones.css): a handle on top, and a drag
 * down on the handle or the title closes it.
 */
export function Dialog({ title, subtitle, onClose, children, className, closeLocked = false, ownerRef, returnFocus, focusTarget, morphFrom }: {
  title: string;
  /** One line under the title saying what the dialog decides; most dialogs need none. */
  subtitle?: string;
  onClose: () => void;
  children: React.ReactNode;
  className?: string;
  /** An awaited child mutation keeps its native modal owner until it settles. */
  closeLocked?: boolean;
  /** The caller animates measured geometry only within this one native dialog. */
  ownerRef?: { current: HTMLDialogElement | null };
  /** The invoker outside this dialog, when a nested view changes its original inner focus owner. */
  returnFocus?: { current: HTMLElement | null };
  /** The current invoker or its replacement, resolved only after the native top layer is finally closed. */
  focusTarget?: () => HTMLElement | null;
  /** The chip that opened this sheet: on a phone the sheet grows out of its box (a wide screen ignores it). */
  morphFrom?: { current: HTMLElement | null };
}) {
  const ref = useRef<HTMLDialogElement>(null);
  const body = useRef<HTMLDivElement>(null);
  const grip = useRef<HTMLDivElement>(null);
  const [leaving, setLeaving] = useState(false);
  const closing = useRef(false);
  const deadline = useRef(0);
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;
  const closeLockedRef = useRef(closeLocked);
  closeLockedRef.current = closeLocked;
  const finish = () => {
    if (closing.current || closeLockedRef.current) return false;
    closing.current = true;
    if (motionOff()) { onCloseRef.current(); return; }
    setLeaving(true);
    const generation = ++deadline.current;
    window.setTimeout(() => { if (generation === deadline.current) onCloseRef.current(); }, 120);
  };
  useSwipeDown(grip, body, finish);
  // A sheet opened by a long press must not close on the tap the browser may send when the finger lifts.
  const openedAt = useRef(0);
  useEffect(() => {
    const el = ref.current;
    openedAt.current = Date.now();
    closing.current = false;
    deadline.current += 1;
    setLeaving(false);
    if (el && !el.open) el.showModal();
    // A phone's sheet grows out of the chip that opened it. The card the eye reads is the <dialog> itself — its
    // background, its top radius and its shadow — and its height comes from its content, so growing the body's
    // height also moves the body's layout top and would count the move twice. A clip on the dialog instead leaves
    // layout alone: chrome and content are revealed together, from the chip's row up, on the compositor. With
    // motion off, or on a screen where this is a dialog rather than a sheet, the sheet is simply there.
    const sheet = body.current;
    const card = el;
    const chip = morphFrom?.current;
    if (sheet && card && chip && !motionOff() && sheetLayout()) {
      // The marker turns the sheet's own rise off *before* anything is measured: that rise carries an 18px
      // translate, and a box read through it would place the clip 18px off. It stays only while the clip runs, so
      // a sheet that ends up not morphing keeps the ordinary rise.
      sheet.dataset.morph = "sheet";
      // A pressed chip is drawn scaled while its layout box is where it will stay (measure.ts).
      const chipBox = boxOf(chip);
      const cardBox = card.getBoundingClientRect();
      const reveal = Math.round(chipBox.top - cardBox.top);
      // A chip above the sheet's own top has nothing to uncover: the sheet's ordinary rise plays instead.
      if (chipBox.width <= 0 || chipBox.height <= 0 || reveal <= 0) {
        delete sheet.dataset.morph;
      } else {
        const radius = getComputedStyle(card).borderTopLeftRadius || "0";
        const easing = getComputedStyle(card).getPropertyValue("--ease-out").trim() || "ease-out";
        const run = card.animate(
          [
            { clipPath: `inset(${reveal}px 0 0 0 round ${radius} ${radius} 0 0)` },
            { clipPath: `inset(0 0 0 0 round ${radius} ${radius} 0 0)` },
          ],
          { id: "morph:sheet", duration: SHEET_GROW_MS, easing },
        );
        // The marker tells the stylesheet the measured move owns the entrance (no second rise) and tells a test the
        // sheet arrived this way; it goes when the move ends, so nothing keeps treating a settled sheet as mid-morph.
        run.onfinish = run.oncancel = () => {
          delete sheet.dataset.morph;
        };
      }
    }
    const previous = document.activeElement as HTMLElement | null;
    return () => {
      ++deadline.current;
      el?.close();
      if (focusTarget) focusTarget()?.focus();
      else if (returnFocus?.current?.isConnected) returnFocus.current.focus();
      else if (previous?.isConnected) previous.focus();
    };
  }, []);
  return (
    <dialog
      ref={(element) => { ref.current = element; if (ownerRef) ownerRef.current = element; }}
      className={`dialog${className ? ` ${className}` : ""}${leaving ? " is-leaving" : ""}`}
      aria-label={title}
      inert={leaving || undefined}
      // Closing without a processed cancel still needs the owner's callback.
      // Native close follows the same bounded leave as explicit finish before invoking its owner.
      onClose={() => { if (!closing.current) void finish(); }}
      onCancel={(e) => {
        e.preventDefault();
        finish();
      }}
      onClick={(e) => {
        if (e.target === ref.current && Date.now() - openedAt.current > 350) finish();
      }}
    >
      <div className="dialog-body" ref={body}>
        <div ref={grip} className="sheet-grip">
          <div className="sheet-handle" aria-hidden="true" />
          <header className="dialog-head">
            <div className="dialog-head-text">
              <h2>{title}</h2>
              {subtitle ? <p className="dialog-subtitle">{subtitle}</p> : null}
            </div>
            <button type="button" className="icon-btn" aria-label="Close" title={closeLocked ? "Close when saving finishes" : "Close"} aria-disabled={closeLocked || undefined} disabled={closeLocked} onClick={finish}>
              ✕
            </button>
          </header>
        </div>
        {children}
      </div>
    </dialog>
  );
}
