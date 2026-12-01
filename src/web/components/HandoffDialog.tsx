// Handing a chat off: which way it continues (copy the turns, or send a summary) and which model the new chat
// starts on. The form is one piece drawn twice: in this dialog on a wide screen, and as a pane inside the phone's
// settings sheet. It only collects the choices; the caller makes the request, and the source is not touched until
// "Hand off" is pressed. The words come from shared/handoff.ts, the same ones atui and Tern use.
import { useEffect, useId, useRef, useState } from "react";
import { cannotCopyReason, canCopy, handoffAnswered, handoffFailureText, HANDOFF_BUSY, HANDOFF_HINTS, HANDOFF_LABELS, howFor, type HandoffHow, type HandoffOptions } from "../../shared/handoff.js";
import type { HarnessStatus, ModelInfo } from "../../shared/protocol.js";
import { api, ApiError, errorText, idempotencyKey } from "../api.js";
import { Dialog } from "./Dialog.js";
import { ModelPicker } from "./ModelPicker.js";

/** Makes the request. Resolves once the new chat is open; throws what the server said otherwise. */
export type RunHandoff = (harnessId: string, opts: HandoffOptions, key: string) => Promise<void>;

interface FormProps {
  target: HarnessStatus;
  /** The workspace the chat is in: the target's models are read for it. */
  workspaceId: string;
  /** Whether the source is mid-run, which the request will stop. */
  running: boolean;
  /** The composer's text: it goes with the handoff as the new chat's first request. */
  draft: string;
  run: RunHandoff;
  /** Leave the form: Cancel, or after the new chat opened. */
  onClose: () => void;
  /** A failure that came after the form was gone (a closed sheet does not cancel the request): the caller shows it. */
  onDetachedError?: (error: unknown) => void;
  /** Tells the host a request is in flight (the phone pane disables Back while it is). */
  onBusy?: (busy: boolean) => void;
  /** The phone pane: Hand off is full width and there is no Cancel (Back is above). */
  pane?: boolean;
}

export function HandoffForm({ target, workspaceId, running, draft, run, onClose, onDetachedError, onBusy, pane = false }: FormProps) {
  const copyable = canCopy(target);
  const [how, setHow] = useState<HandoffHow>(howFor(target));
  const [model, setModel] = useState<string | null>(null);
  const [catalog, setCatalog] = useState<{ models: ModelInfo[]; defaultModel: { model: string; thinkingLevel: string | null } | null } | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  /** The new chat is gone already, so a retry would help nobody. */
  const [gone, setGone] = useState(false);
  const alive = useRef(true);
  const submit = useRef<HTMLButtonElement>(null);
  /** The key of the confirmation in flight: kept for a retry of the same one, so a dropped answer cannot make a second chat. */
  const attempt = useRef<{ signature: string; key: string } | null>(null);
  const baseId = useId();
  const withModel = target.capabilities.supportsModelSelection;

  useEffect(() => {
    alive.current = true;
    // The dialog is open by the next frame; Hand off takes focus there, so Enter confirms.
    const frame = requestAnimationFrame(() => submit.current?.focus());
    return () => {
      alive.current = false;
      cancelAnimationFrame(frame);
    };
  }, []);

  // The target's own models and default for this project, as the start screen reads them.
  useEffect(() => {
    if (!withModel) return;
    let live = true;
    void api<{ models: ModelInfo[]; defaultModel?: { model: string; thinkingLevel: string | null } | null }>(`/api/harnesses/${encodeURIComponent(target.id)}/models?workspaceId=${encodeURIComponent(workspaceId)}`).then(
      (answer) => {
        if (!live) return;
        const defaultModel = answer.defaultModel && answer.models.some((m) => m.key === answer.defaultModel?.model) ? answer.defaultModel : null;
        setCatalog({ models: answer.models, defaultModel });
      },
      () => live && setCatalog({ models: [], defaultModel: null }),
    );
    return () => {
      live = false;
    };
  }, [target.id, workspaceId, withModel]);

  const confirm = async () => {
    if (busy || gone) return;
    const opts: HandoffOptions = { how, ...(model ? { model } : {}) };
    const signature = JSON.stringify(opts);
    if (attempt.current?.signature !== signature) attempt.current = { signature, key: idempotencyKey() };
    setBusy(true);
    onBusy?.(true);
    setError(null);
    try {
      await run(target.id, opts, attempt.current.key);
      if (alive.current) onClose();
    } catch (e) {
      const failure = e instanceof ApiError ? { status: e.status, code: e.code, message: e.message } : { status: 0, code: "network", message: errorText(e) };
      // An answer settles the key; a lost one keeps it, so asking again returns the same chat.
      if (handoffAnswered(failure)) attempt.current = null;
      if (!alive.current) onDetachedError?.(e);
      else {
        if (failure.code === "handoff_chat_gone") setGone(true);
        setError(handoffFailureText(target.displayName, failure, running));
      }
    } finally {
      // The host outlives the form (a closed dialog's request still ends), so it is always told.
      onBusy?.(false);
      if (alive.current) setBusy(false);
    }
  };

  const reason = copyable ? HANDOFF_HINTS.copy : cannotCopyReason(target.displayName);
  return (
    <form
      className={`handoff-form${pane ? " is-pane" : ""}`}
      onSubmit={(e) => {
        e.preventDefault();
        void confirm();
      }}
    >
      {withModel ? (
        <div className="handoff-field">
          <span className="handoff-label" id={`${baseId}-model`}>Model</span>
          <ModelPicker
            models={catalog?.models ?? []}
            current={model}
            defaultModel={catalog?.defaultModel ?? null}
            harnessId={target.id}
            disabled={busy || !catalog || catalog.models.length === 0}
            loading={catalog === null}
            emptyLabel="Default model"
            onSelect={setModel}
            onRefresh={async () => undefined}
          />
        </div>
      ) : null}
      <fieldset className="handoff-how" disabled={busy}>
        <legend className="handoff-label">How</legend>
        <label className={`handoff-option${!copyable ? " is-disabled" : ""}`}>
          <input type="radio" name={`${baseId}-how`} value="copy" checked={how === "copy"} disabled={!copyable} aria-describedby={`${baseId}-copy`} onChange={() => setHow("copy")} />
          <span className="handoff-option-main">
            <span className="handoff-option-name">{HANDOFF_LABELS.copy}</span>
            <span className="handoff-option-hint" id={`${baseId}-copy`}>{reason}</span>
          </span>
        </label>
        <label className="handoff-option">
          <input type="radio" name={`${baseId}-how`} value="summary" checked={how === "summary"} aria-describedby={`${baseId}-summary`} onChange={() => setHow("summary")} />
          <span className="handoff-option-main">
            <span className="handoff-option-name">{HANDOFF_LABELS.summary}</span>
            <span className="handoff-option-hint" id={`${baseId}-summary`}>{HANDOFF_HINTS.summary}</span>
          </span>
        </label>
      </fieldset>
      {draft.trim() ? <p className="handoff-note">Your draft goes with it as the first request.</p> : null}
      {running ? <p className="handoff-note">This stops the current run. Open questions are cancelled.</p> : null}
      {error ? (
        <p className="notice notice-error" role="alert">
          {error}
        </p>
      ) : null}
      <p className="visually-hidden" role="status" aria-live="polite">
        {busy ? HANDOFF_BUSY : ""}
      </p>
      <div className="dialog-actions handoff-actions">
        {pane ? null : (
          <button type="button" className="btn btn-small" onClick={onClose}>
            Cancel
          </button>
        )}
        <button ref={submit} type="submit" className="btn btn-small btn-primary" disabled={busy || gone} aria-busy={busy || undefined}>
          {busy ? HANDOFF_BUSY : "Hand off"}
        </button>
      </div>
    </form>
  );
}

/** The desktop dialog: "Hand off to <Target>". */
export function HandoffDialog({ target, onClose, ...rest }: Omit<FormProps, "pane" | "onBusy"> & { onBusy?: (busy: boolean) => void }) {
  return (
    <Dialog title={`Hand off to ${target.displayName}`} onClose={onClose} className="handoff-dialog">
      <HandoffForm target={target} onClose={onClose} {...rest} />
    </Dialog>
  );
}
