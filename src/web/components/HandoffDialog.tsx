// Handing a chat off: which way it continues (copy the turns, or send a summary) and which model the new chat
// starts on. The form is one piece drawn twice: in this dialog on a wide screen, and as a pane inside the phone's
// settings sheet. It only collects the choices; the caller makes the request, and the source is not touched until
// "Hand off" is pressed. The words come from shared/handoff.ts, the same ones atui and Tern use. Under "Send a
// summary" a box has a model write it: who writes it (the chat's own harness and model, or the target's once the chat
// is limited) is preselected and can be changed, the request shows the time it has taken, and Stop cancels it.
import { useEffect, useId, useRef, useState } from "react";
import {
  cannotCopyReason,
  canCopy,
  handoffAnswered,
  handoffBlocked,
  handoffFailureText,
  HANDOFF_BUSY,
  HANDOFF_HINTS,
  HANDOFF_LABELS,
  HANDOFF_STOP,
  HANDOFF_STOPPING,
  HANDOFF_TOO_LATE,
  handoffStopPath,
  handoffWriting,
  howFor,
  limitedHarnessNames,
  planWriter,
  writerHarnesses,
  type HandoffHow,
  type HandoffOptions,
  type HandoffSource,
} from "../../shared/handoff.js";
import type { ChatSnapshot, HarnessStatus, ModelInfo, UsageLimits } from "../../shared/protocol.js";
import { CONTINUE_BUSY, CONTINUE_DESTINATION, CONTINUE_ELSEWHERE, CONTINUE_THIS_HARNESS, continueDestinations, continueHarnessMissing, continueRequestBody } from "../../shared/continue-on.js";
import { api, ApiError, errorText, idempotencyKey } from "../api.js";
import { startAlignedTimer } from "../aligned-clock.js";
import type { Computer, ComputersResponse } from "../api.js";
import { Collapse } from "./Collapse.js";
import { load, save } from "../storage.js";
import { Dialog } from "./Dialog.js";
import { ModelPicker } from "./ModelPicker.js";

/** Makes the request. Resolves once the new chat is open; throws what the server said otherwise. */
export type RunHandoff = (harnessId: string, opts: HandoffOptions, key: string) => Promise<void>;
/** Opens a continued remote chat's proxy from the transfer's own snapshot (or fetches it). Only supplied by the app's handoff surfaces. */
export type OpenContinuedChat = (chatId: string, snapshot?: ChatSnapshot) => Promise<void>;

/** What the dialog and the phone pane are called: the chat's own harness can only be continued on another computer. */
export function handoffTitle(target: HarnessStatus, harnessId: string): string {
  return target.id === harnessId ? CONTINUE_ELSEWHERE : `Hand off to ${target.displayName}`;
}

interface FormProps {
  target: HarnessStatus;
  /** The chat being handed off: who would write a summary, whether there is anything to hand over, what Stop cancels. */
  source: HandoffSource;
  /** Every harness, for the writer to be chosen among. */
  harnesses: HarnessStatus[];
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
  /** Drawn inside the phone's settings sheet, which has its own way back. */
  pane?: boolean;
  /** Offer where it continues: this computer, or a linked one. */
  destinations?: boolean;
  openContinued?: OpenContinuedChat;
}

export function HandoffForm({ target, source, harnesses, workspaceId, running, draft, run, onClose, onDetachedError, onBusy, pane = false, destinations = false, openContinued }: FormProps) {
  const copyable = canCopy(target);
  const [how, setHow] = useState<HandoffHow>(howFor(target));
  const [model, setModel] = useState<string | null>(null);
  const [catalog, setCatalog] = useState<{ models: ModelInfo[]; defaultModel: { model: string; thinkingLevel: string | null } | null } | null>(null);
  /** The box is the one thing remembered, per device: who writes always starts from the default. */
  const [write, setWrite] = useState<boolean>(() => load<boolean>("handoffWrite", false));
  const [pick, setPick] = useState<{ harness: string; model: string | null } | null>(null);
  const [writerCatalog, setWriterCatalog] = useState<{ id: string; models: ModelInfo[]; defaultModel: { model: string; thinkingLevel: string | null } | null } | null>(null);
  const [limits, setLimits] = useState<UsageLimits | null>(null);
  const [busy, setBusy] = useState(false);
  /** When a written handoff started, and the clock the progress line reads. */
  const [since, setSince] = useState<number | null>(null);
  const [now, setNow] = useState(() => Date.now());
  const [stopping, setStopping] = useState(false);
  /** Stop came too late: the request in flight is already making the new chat, and the note says so. */
  const [late, setLate] = useState(false);
  const [error, setError] = useState<string | null>(null);
  /** The new chat is gone already, so a retry would help nobody. */
  const [gone, setGone] = useState(false);
  const alive = useRef(true);
  const submit = useRef<HTMLButtonElement>(null);
  /** The key of the confirmation in flight: kept for a retry of the same one, so a dropped answer cannot make a second chat. */
  const attempt = useRef<{ signature: string; key: string } | null>(null);
  const baseId = useId();
  const withModel = target.capabilities.supportsModelSelection;
  /** The chat's own harness was picked: this computer already runs it, so only a linked one is offered. */
  const own = target.id === source.harnessId;
  /** Whether "Continue on…" is chosen; the computer id rides separately so it survives an empty computer list. */
  const [linked, setLinked] = useState(own);
  const [computer, setComputer] = useState("");
  const [computers, setComputers] = useState<Computer[]>([]);
  const [computersRead, setComputersRead] = useState(false);
  const [targetRepo, setTargetRepo] = useState("");
  /** The harnesses the chosen computer can start, or null until its catalogue is read. */
  const [remoteHarnesses, setRemoteHarnesses] = useState<string[] | null>(null);
  const [remoteFolders, setRemoteFolders] = useState<Array<{ id: string; name: string; path: string }>>([]);
  // The choice only appears where the host can open a linked chat (the main composer, the phone sheet and the chat beside).
  const offersComputers = destinations && openContinued !== undefined;
  const remote = offersComputers && linked;
  const destinationsList = continueDestinations(computers);
  const firstAllowed = destinationsList.find((choice) => choice.blocked === null)?.id ?? "";
  const destination = computer === "" ? null : computers.find((row) => row.id === computer);
  const reachable = remote && destination != null && destinationsList.some((choice) => choice.id === destination.id && choice.blocked === null);
  /** The picked harness is not on that computer: said, never swapped for another one. */
  const missing = remote && destination && remoteHarnesses && !remoteHarnesses.includes(target.id) ? continueHarnessMissing(target.displayName, destination.nickname?.trim() || destination.name) : null;
  const repoId = `${baseId}-repo`;
  useEffect(() => {
    alive.current = true;
    // The dialog is open by the next frame; Hand off takes focus there, so Enter confirms.
    const frame = requestAnimationFrame(() => submit.current?.focus());
    return () => {
      alive.current = false;
      cancelAnimationFrame(frame);
    };
  }, []);

  // Linked computers stay visible even when a grant refuses them; no list on the older Node server offers none.
  useEffect(() => {
    if (!offersComputers) return;
    let live = true;
    void api<ComputersResponse>("/api/computers").then(
      (answer) => { if (live) { setComputers(answer.computers); setComputersRead(true); } },
      () => { if (live) setComputersRead(true); },
    );
    return () => { live = false; };
  }, [offersComputers]);

  // A linked destination defaults to the first computer its outbound grant allows, once the list arrives.
  useEffect(() => {
    if (!remote || computer !== "" || firstAllowed === "") return;
    setComputer(firstAllowed);
  }, [remote, computer, firstAllowed]);

  // A linked destination offers its configured folders as suggestions; a different repository path remains valid input.
  useEffect(() => {
    setTargetRepo("");
    setRemoteFolders([]);
    setRemoteHarnesses(null);
    if (computer === "") return;
    let live = true;
    void api<{ folders: Array<{ id: string; name: string; path: string }>; harnesses: Array<{ id: string; available: boolean }> }>(`/api/computers/${encodeURIComponent(computer)}/catalog`).then((answer) => {
      if (!live) return;
      setRemoteFolders(answer.folders);
      setRemoteHarnesses(answer.harnesses.filter((harness) => harness.available).map((harness) => harness.id));
      if (answer.folders[0]) setTargetRepo(answer.folders[0].path);
    }).catch(() => undefined);
    return () => { live = false; };
  }, [computer]);

  // Only a handoff on this computer chooses a model: a linked one starts the harness on its own default.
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

  // Who is limited decides who writes by default; a failed read leaves everyone unlimited, and the server decides anyway.
  useEffect(() => {
    let live = true;
    void api<UsageLimits>("/api/limits").then(
      (answer) => live && setLimits(answer),
      () => undefined,
    );
    return () => {
      live = false;
    };
  }, []);

  // The target has no run of its own here, so only the limits report can say it is limited.
  const plan = planWriter({
    source,
    limits,
    target: { id: target.id, displayName: target.displayName, model, limited: limitedHarnessNames(limits).has(target.displayName) },
    harnesses,
    includeWebOnly: true,
  });
  const writers = writerHarnesses(harnesses, { includeWebOnly: true });
  /** The writer in force: the user's pick, else the default (null when no one can write). */
  const writer = pick ?? (plan.ok ? plan.writer : null);
  const writing = write && how === "summary" && plan.ok;
  const writerHarness = writer ? harnesses.find((h) => h.id === writer.harness) : undefined;
  const writerModels = writerHarness?.capabilities.supportsModelSelection === true;

  // The chosen writer's models, for its model picker.
  useEffect(() => {
    if (!writing || !writer || !writerModels) return;
    let live = true;
    const id = writer.harness;
    void api<{ models: ModelInfo[]; defaultModel?: { model: string; thinkingLevel: string | null } | null }>(`/api/harnesses/${encodeURIComponent(id)}/models?workspaceId=${encodeURIComponent(workspaceId)}`).then(
      (answer) => live && setWriterCatalog({ id, models: answer.models, defaultModel: answer.defaultModel ?? null }),
      () => live && setWriterCatalog({ id, models: [], defaultModel: null }),
    );
    return () => {
      live = false;
    };
  }, [writing, writer?.harness, workspaceId, writerModels]);

  // The time a written handoff has taken: there is no stream to show, only the clock.
  useEffect(() => {
    if (!busy || since === null) return;
    return startAlignedTimer(() => setNow(Date.now()), 1000);
  }, [busy, since]);

  const blocked = handoffBlocked({ hasSession: source.hasSession, turns: source.turns, hasDraft: draft.trim() !== "" });

  const stop = async () => {
    if (stopping) return;
    setStopping(true);
    setLate(false);
    // The handoff's own request answers 409 handoff_stopped; this only asks.
    const refused = await api(handoffStopPath(source.chatId), { method: "DELETE" }).then(
      () => false,
      (e: unknown) => e instanceof ApiError && e.code === "no_handoff_writer",
    );
    // Nothing was left to stop: the handoff is already making the new chat, and its own answer says how that went.
    if (refused && alive.current) {
      setStopping(false);
      setLate(true);
    }
  };

  const confirm = async () => {
    if (busy || gone || blocked || missing) return;
    // A box left at its default sends `{}`: the server picks, and knows about limits better than a page read a moment ago.
    const asked = writing ? (pick ? { harness: pick.harness, ...(pick.model ? { model: pick.model } : {}) } : {}) : undefined;
    const opts: HandoffOptions = { how: asked ? "summary" : how, ...(model && !remote ? { model } : {}), ...(asked ? { writer: asked } : {}) };
    const signature = JSON.stringify({ opts, computer: remote ? computer : "", targetRepo: targetRepo.trim() });
    if (attempt.current?.signature !== signature) attempt.current = { signature, key: idempotencyKey() };
    setBusy(true);
    onBusy?.(true);
    setError(null);
    setStopping(false);
    setLate(false);
    setSince(Date.now());
    setNow(Date.now());
    try {
      if (reachable && destination) {
        const made = await api<{ chatId: string; snapshot?: ChatSnapshot }>(`/api/chats/${encodeURIComponent(source.chatId)}/computers/${encodeURIComponent(destination.id)}/continue`, {
          body: continueRequestBody(opts, targetRepo, draft.trim() ? draft : undefined, target.id),
          idempotencyKey: attempt.current.key,
        });
        if (!openContinued) throw new Error("Opening a linked chat is not available here");
        await openContinued(made.chatId, made.snapshot);
      } else await run(target.id, opts, attempt.current.key);
      if (alive.current) onClose();
    } catch (e) {
      const failure = e instanceof ApiError ? { status: e.status, code: e.code, message: e.message } : { status: 0, code: "network", message: errorText(e) };
      // An answer settles the key; a lost one keeps it, so asking again returns the same chat.
      if (handoffAnswered(failure)) attempt.current = null;
      if (!alive.current) onDetachedError?.(e);
      else {
        if (failure.code === "handoff_chat_gone") setGone(true);
        setError(remote ? errorText(e) : handoffFailureText(target.displayName, failure, running));
      }
    } finally {
      // The host outlives the form (a closed dialog's request still ends), so it is always told.
      onBusy?.(false);
      if (alive.current) {
        setBusy(false);
        setStopping(false);
      }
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
      {offersComputers ? (
        <fieldset className="handoff-how" disabled={busy}>
          <legend className="handoff-label">Destination</legend>
          {own ? null : <label className={`handoff-option${!remote ? " is-checked" : ""}`}>
            <input type="radio" name={`${baseId}-destination`} value="here" checked={!remote} aria-describedby={`${baseId}-here`} onChange={() => setLinked(false)} />
            <span className="handoff-option-main">
              <span className="handoff-option-name">{CONTINUE_THIS_HARNESS}</span>
              <span className="handoff-option-hint" id={`${baseId}-here`}>{target.displayName}, in this chat's project.</span>
            </span>
          </label>}
          <label className={`handoff-option${remote ? " is-checked" : ""}`}>
            <input type="radio" name={`${baseId}-destination`} value="remote" checked={remote} aria-describedby={`${baseId}-remote`} disabled={busy || !computersRead || firstAllowed === ""} onChange={() => { setLinked(true); setComputer((current) => current !== "" ? current : firstAllowed); }} />
            <span className="handoff-option-main">
              <span className="handoff-option-name">{CONTINUE_DESTINATION}</span>
              <span className="handoff-option-hint" id={`${baseId}-remote`}>{computersRead ? (computers.length > 0 ? "A linked computer picks the repository." : "No linked computer yet. Link one in Settings → Computers.") : "Reading the linked computers…"}</span>
            </span>
          </label>
          <Collapse open={remote}>
            <div className="handoff-repository">
              <div className="handoff-repo-field">
                <label className="handoff-label" htmlFor={`${baseId}-computer`}>Computer</label>
                <select id={`${baseId}-computer`} className="select" value={computer === "" ? firstAllowed : computer} disabled={busy || !computersRead || destinationsList.length === 0} onChange={(event) => setComputer(event.target.value)}>
                  {destinationsList.map((choice) => <option key={choice.id} value={choice.id} disabled={choice.blocked !== null}>{choice.name}{choice.blocked ? ` (${choice.blocked})` : ""}</option>)}
                </select>
              </div>
              <div className="handoff-repo-field">
                <label className="handoff-label" htmlFor={repoId}>Repository</label>
                <input id={repoId} className="input" list={`${repoId}-folders`} value={targetRepo} placeholder="/home/you/project" disabled={busy || !reachable} required onChange={(event) => setTargetRepo(event.target.value)} />
                <datalist id={`${repoId}-folders`}>{remoteFolders.map((folder) => <option key={folder.id} value={folder.path}>{folder.name}</option>)}</datalist>
              </div>
            </div>
          </Collapse>
        </fieldset>
      ) : null}
      {withModel && !remote ? (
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
        <label className={`handoff-option${!copyable ? " is-disabled" : ""}${how === "copy" ? " is-checked" : ""}`}>
          <input type="radio" name={`${baseId}-how`} value="copy" checked={how === "copy"} disabled={!copyable} aria-describedby={`${baseId}-copy`} onChange={() => setHow("copy")} />
          <span className="handoff-option-main">
            <span className="handoff-option-name">{HANDOFF_LABELS.copy}</span>
            <span className="handoff-option-hint" id={`${baseId}-copy`}>{reason}</span>
          </span>
        </label>
        <label className={`handoff-option${how === "summary" ? " is-checked" : ""}`}>
          <input type="radio" name={`${baseId}-how`} value="summary" checked={how === "summary"} aria-describedby={`${baseId}-summary`} onChange={() => setHow("summary")} />
          <span className="handoff-option-main">
            <span className="handoff-option-name">{HANDOFF_LABELS.summary}</span>
            <span className="handoff-option-hint" id={`${baseId}-summary`}>{HANDOFF_HINTS.summary}</span>
          </span>
        </label>
        {how === "summary" ? (
          <div className="handoff-write">
            <label className={`handoff-check${!plan.ok ? " is-disabled" : ""}`}>
              <input
                type="checkbox"
                checked={writing}
                disabled={!plan.ok}
                aria-describedby={`${baseId}-write`}
                onChange={(e) => {
                  setWrite(e.target.checked);
                  save("handoffWrite", e.target.checked);
                }}
              />
              <span className="handoff-option-main">
                <span className="handoff-option-name">{HANDOFF_LABELS.written}</span>
                <span className="handoff-option-hint" id={`${baseId}-write`}>{plan.ok ? HANDOFF_HINTS.written : plan.reason}</span>
              </span>
            </label>
            {writing && writer ? (
              <div className="handoff-writer" role="group" aria-label="Writer">
                <span className="handoff-label">Writer</span>
                <select
                  className="select select-small"
                  aria-label="Writer harness"
                  value={writer.harness}
                  disabled={busy}
                  onChange={(e) => {
                    setWriterCatalog(null);
                    setPick({ harness: e.target.value, model: null });
                  }}
                >
                  {writers.map((h) => (
                    <option key={h.id} value={h.id}>
                      {h.displayName}
                    </option>
                  ))}
                </select>
                {writerModels ? (
                  <ModelPicker
                    models={writerCatalog?.id === writer.harness ? writerCatalog.models : []}
                    current={writer.model}
                    defaultModel={writerCatalog?.id === writer.harness ? writerCatalog.defaultModel : null}
                    harnessId={writer.harness}
                    disabled={busy || writerCatalog?.id !== writer.harness || writerCatalog.models.length === 0}
                    loading={writerCatalog?.id !== writer.harness}
                    emptyLabel="Default model"
                    onSelect={(key) => setPick({ harness: writer.harness, model: key })}
                    onRefresh={async () => undefined}
                  />
                ) : null}
                {plan.ok && plan.note && !pick ? <p className="handoff-note">{plan.note}</p> : null}
              </div>
            ) : null}
          </div>
        ) : null}
      </fieldset>
      {blocked ? <p className="handoff-note">{blocked}</p> : null}
      {missing ? <p className="handoff-note" role="status">{missing}</p> : null}
      {draft.trim() ? <p className="handoff-note">Your draft goes with it as the first request.</p> : null}
      {running ? <p className="handoff-note">This stops the current run. Open questions are cancelled.</p> : null}
      {error ? (
        <p className="notice notice-error" role="alert">
          {error}
        </p>
      ) : null}
      {late ? (
        <p className="handoff-note">{HANDOFF_TOO_LATE}</p>
      ) : null}
      <p className="visually-hidden" role="status" aria-live="polite">
        {late ? HANDOFF_TOO_LATE : busy ? (writing ? (stopping ? HANDOFF_STOPPING : handoffWriting(now - (since ?? now))) : remote ? CONTINUE_BUSY : HANDOFF_BUSY) : ""}
      </p>
      <div className="dialog-actions handoff-actions">
        {pane ? null : (
          <button type="button" className="btn btn-small" onClick={onClose}>
            Cancel
          </button>
        )}
        {busy && writing && !remote ? (
          <button type="button" className="btn btn-small" disabled={stopping} onClick={() => void stop()}>
            {stopping ? HANDOFF_STOPPING : HANDOFF_STOP}
          </button>
        ) : null}
        <button ref={submit} type="submit" className="btn btn-small btn-primary" disabled={busy || gone || blocked !== null || (remote && (!reachable || missing !== null || targetRepo.trim() === ""))} aria-busy={busy || undefined}>
          {busy ? (writing && !remote ? handoffWriting(now - (since ?? now)) : remote ? CONTINUE_BUSY : HANDOFF_BUSY) : remote ? CONTINUE_DESTINATION : "Hand off"}
        </button>
      </div>
    </form>
  );
}

/** The desktop dialog: "Hand off to <Target>", or "Continue on another computer" for the chat's own harness. */
export function HandoffDialog({ target, onClose, ...rest }: Omit<FormProps, "pane" | "onBusy"> & { onBusy?: (busy: boolean) => void }) {
  return (
    <Dialog title={handoffTitle(target, rest.source.harnessId)} onClose={onClose} className="handoff-dialog">
      <HandoffForm target={target} onClose={onClose} {...rest} />
    </Dialog>
  );
}
