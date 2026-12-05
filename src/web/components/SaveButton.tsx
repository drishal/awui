// The footer's one Save, wherever a save lives in Settings (the form's, and the Awui providers'): after an
// attempt it wears the result itself for a beat — a check and the word on the success face, with the family's
// gloss — then settles back to the ordinary button. The live status beside it (`settings-foot-state`,
// role="status") is what a screen reader hears; this face is for the eyes, so a save is never a few grey words
// in a corner. Reduced motion drops the pop and the sweep (tokens.css) and keeps the two states.
//
// Two rules hold the button still while it changes face. Every label shares one grid cell, so the button is
// always as wide as its longest one and the footer's status and Discard never shift sideways. And a face that
// may not be pressed is held with `aria-disabled` instead of `disabled`: a button that becomes disabled loses
// focus in Chromium, so a keyboard user who pressed Enter would have to find the retry button again after
// "Couldn't save" appeared. Only a form with nothing to save takes the real `disabled`.
import { IconCheck } from "../icons.js";

/** What the footer's Save is doing: an attempt, or the short-lived face it leaves behind. */
export type SaveFace = "idle" | "saving" | "saved" | "failed";

export function SaveButton({ face, disabled, form, onClick }: {
  face: SaveFace;
  disabled?: boolean;
  /** Set by a submit inside the form; left out by a button that saves on its own. */
  form?: string;
  onClick?: () => void;
}) {
  const saved = face === "saved";
  const failed = face === "failed";
  // Holding still: the attempt and its success face. A failed one stays live, because the retry is this button.
  const held = face === "saving" || saved;
  /** One label in the shared grid cell; the ones that are not the current face keep their room but not their ink. */
  const label = (own: SaveFace, text: React.ReactNode) => (
    <span className={`save-face${face === own ? "" : " is-off"}`} aria-hidden={face === own ? undefined : true}>
      {text}
    </span>
  );
  return (
    <button
      type={form ? "submit" : "button"}
      className={`btn btn-small btn-primary save-btn${saved ? " is-saved" : failed ? " is-failed" : ""}`}
      // Which face is showing, so a bar can tell what the button already says (settings.css).
      data-face={face}
      form={form}
      disabled={disabled}
      // Held, not disabled: focus stays on the button for the retry, and a press is ignored below.
      aria-disabled={held || undefined}
      onClick={(e) => {
        if (held) {
          e.preventDefault();
          return;
        }
        onClick?.();
      }}
    >
      {label("idle", "Save")}
      {label("saving", "Saving…")}
      {label("saved", <>
        {/* The draw is keyed to the face: the label is always mounted, so a check drawn at open would have finished
            before "Saved" showed. Same size either way, so the shared grid cell holds the button's width. */}
        {saved ? <IconCheck size={13} draw /> : <IconCheck size={13} />} Saved
      </>)}
      {label("failed", "Couldn't save")}
    </button>
  );
}
