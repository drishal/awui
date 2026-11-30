import { useEffect, useRef, useState } from "react";
import { useSwipeDown } from "../gestures.js";
import { glide, motionOff } from "../morph.js";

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
export function Dialog({ title, onClose, children, className, closeLocked = false, ownerRef, returnFocus, morphFrom }: {
  title: string;
  onClose: () => void;
  children: React.ReactNode;
  className?: string;
  /** An awaited child mutation keeps its native modal owner until it settles. */
  closeLocked?: boolean;
  /** The caller animates measured geometry only within this one native dialog. */
  ownerRef?: { current: HTMLDialogElement | null };
  /** The invoker outside this dialog, when a nested view changes its original inner focus owner. */
  returnFocus?: { current: HTMLElement | null };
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
    if (closing.current || closeLockedRef.current) return;
    closing.current = true;
    if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) { onCloseRef.current(); return; }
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
    // A phone's sheet grows out of the chip that opened it: the body's box is measured with the dialog already
    // open (so its sheet geometry is the one it will keep) and travels up from the chip's row while its height
    // grows into place. The marker tells the stylesheet the measured move owns the entrance, and tells a test
    // the sheet arrived this way; with motion off, or on a screen where this is a dialog rather than a sheet,
    // the sheet is simply there.
    const sheet = body.current;
    const chip = morphFrom?.current;
    if (sheet && chip && !motionOff() && sheetLayout()) {
      sheet.dataset.morph = "sheet";
      const chipBox = chip.getBoundingClientRect();
      if (chipBox.width > 0 && chipBox.height > 0) {
        const here = sheet.getBoundingClientRect();
        glide({ left: here.left, top: chipBox.top, width: here.width, height: chipBox.height }, sheet, {
          id: "morph:sheet",
          duration: SHEET_GROW_MS,
          height: true,
          while: "is-sheet-morph",
        });
      }
    }
    const previous = document.activeElement as HTMLElement | null;
    return () => {
      ++deadline.current;
      el?.close();
      if (returnFocus?.current?.isConnected) returnFocus.current.focus();
      else if (previous?.isConnected) previous.focus();
    };
  }, []);
  return (
    <dialog
      ref={(element) => { ref.current = element; if (ownerRef) ownerRef.current = element; }}
      className={`dialog${className ? ` ${className}` : ""}${leaving ? " is-leaving" : ""}`}
      aria-label={title}
      inert={leaving || undefined}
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
            <h2>{title}</h2>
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
