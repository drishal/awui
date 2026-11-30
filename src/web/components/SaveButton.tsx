// The footer's one Save, wherever a save lives in Settings (the form's, and the Awui providers'): after an
// attempt it wears the result itself for a beat — a check and the word on the success face, with the family's
// gloss — then settles back to the ordinary button. The live status beside it (`settings-foot-state`,
// role="status") is what a screen reader hears; this face is for the eyes, so a save is never a few grey words
// in a corner. Reduced motion drops the pop and the sweep (tokens.css) and keeps the two states.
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
  return (
    <button
      type={form ? "submit" : "button"}
      className={`btn btn-small btn-primary save-btn${saved ? " is-saved" : failed ? " is-failed" : ""}`}
      form={form}
      // Saving and the success face both hold the button still; a failed one stays usable for the retry.
      disabled={disabled || face === "saving" || saved}
      onClick={onClick}
    >
      {saved ? (
        <>
          <IconCheck size={13} draw /> Saved
        </>
      ) : failed ? (
        "Couldn't save"
      ) : face === "saving" ? (
        "Saving…"
      ) : (
        "Save"
      )}
    </button>
  );
}
