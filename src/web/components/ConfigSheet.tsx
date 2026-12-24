// Phone settings: actual common work choices come before the rare handoff list.
// A primary-agent choice opens a sub-pane of this same native Dialog, not an
// overlay that can escape the parent sheet. Back restores the settings list.
import { useLayoutEffect, useRef, useState, type KeyboardEvent } from "react";
import { HandoffForm, handoffTitle, type OpenContinuedChat, type RunHandoff } from "./HandoffDialog.js";
import { AgentPicker } from "./AgentPicker.js";
import { AgentOptions } from "./AgentOptions.js";
import { CONTINUE_ELSEWHERE } from "../../shared/continue-on.js";
import type { ChatState } from "../chat-state.js";
import type { ConfigPatch, HarnessStatus } from "../../shared/protocol.js";
import { handoffChoice } from "../handoff.js";
import { handoffSource } from "../../shared/handoff.js";
import { errorText } from "../api.js";
import { motionOff, durationMs } from "../morph.js";
import { branchChange, type ConfigBranch } from "../config-branch.js";
import { sheetFrames } from "../nested-sheet-geometry.js";
import { harnessColor } from "../harness-colors.js";
import { IconArrowLeft, IconCheck } from "../icons.js";
import { HarnessMark } from "./HarnessMark.js";
import { Dialog } from "./Dialog.js";
import { ModelPicker } from "./ModelPicker.js";
import { PermissionPicker } from "./PermissionPicker.js";
import { ThinkingPicker } from "./ThinkingPicker.js";
import { AccountPicker } from "./AccountPicker.js";

function AgentPane({ harnessName, agents, current, disabled, applying, error, onBack, onSelect, onDefault }: { harnessName: string; agents: NonNullable<ChatState["config"]["agents"]>; current: string | null; disabled: boolean; applying: boolean; error: string | null; onBack: () => void; onSelect: (id: string) => void; onDefault: () => void }) {
  const onKey = (event: KeyboardEvent<HTMLElement>) => {
    if (event.key !== "Escape") return;
    event.preventDefault();
    event.stopPropagation();
    onBack();
  };
  return (
    <div className="config-agent-pane" onKeyDown={onKey}>
      <button type="button" className="btn btn-ghost config-back" disabled={applying} title={applying ? "Close when saving finishes" : "Back to chat settings"} onClick={onBack}><IconArrowLeft size={14} />Back to chat settings</button>
      <p className={`config-pane-note${error ? " config-error" : ""}`} aria-live="polite" aria-busy={applying}>{error ?? (applying ? "Saving…" : `${current === null ? "Harness default. " : ""}Role changes how ${harnessName} approaches the prompt; model and permissions stay separate. Tap a role, or use Arrow keys and Enter.`)}</p>
      <AgentOptions agents={agents} current={current} onBack={onBack} pane disabled={disabled} onSelect={onSelect} onDefault={onDefault} />
    </div>
  );
}

/**
 * "Hand off to <harness>" inside this same sheet, as Primary agent opens its own pane: the same form the desktop
 * dialog has, stacked, with Hand off full width. Back returns to the list (the caller puts focus back on the row).
 */
function HandoffPane({ target, chat, harnesses, draft, busy, onBack, onBusy, run, onClose, onError, openContinued }: { target: HarnessStatus; chat: ChatState; harnesses: HarnessStatus[]; draft: string; busy: boolean; onBack: () => void; onBusy: (busy: boolean) => void; run: RunHandoff; onClose: () => void; onError: (error: unknown) => void; openContinued?: OpenContinuedChat }) {
  const onKey = (event: KeyboardEvent<HTMLElement>) => {
    if (event.key !== "Escape" || busy) return;
    event.preventDefault();
    event.stopPropagation();
    onBack();
  };
  return (
    <div className="config-handoff-pane" onKeyDown={onKey}>
      <button type="button" className="btn btn-ghost config-back" disabled={busy} title={busy ? "Wait until the handoff starts" : "Back to chat settings"} onClick={onBack}><IconArrowLeft size={14} />Back to chat settings</button>
      <HandoffForm
        pane
        destinations
        openContinued={openContinued}
        target={target}
        source={handoffSource(chat, harnesses)}
        harnesses={harnesses}
        workspaceId={chat.workspace.id}
        running={chat.status === "running" || chat.status === "compacting" || chat.status === "stopping"}
        draft={draft}
        run={run}
        onBusy={onBusy}
        onClose={onClose}
        onDetachedError={onError}
      />
    </div>
  );
}

export function ConfigSheet({ chat, harnesses, onConfig, onDefaultChat, draft, onHandoff, onHandoffError, onRefreshModels, onClose, morphFrom, openContinued }: {
  /** The chip that opened this sheet: on a phone the sheet grows out of its box (Dialog). */
  morphFrom?: { current: HTMLElement | null };
  chat: ChatState;
  harnesses: HarnessStatus[];
  onConfig: (patch: ConfigPatch) => Promise<void>;
  /** Starts a fresh native chat on the harness default; only supplied when the harness supports this inverse. */
  onDefaultChat?: () => Promise<void>;
  /** The composer's text: a handoff carries it as the new chat's first request. */
  draft: string;
  onHandoff: RunHandoff;
  /** Opens the chat a linked computer continued; without it only this computer is offered. */
  openContinued?: OpenContinuedChat;
  /** A handoff that fails after this sheet was closed (its request is not cancelled by closing). */
  onHandoffError: (error: unknown) => void;
  onRefreshModels: () => Promise<void>;
  onClose: () => void;
}) {
  const caps = chat.capabilities;
  const { config } = chat;
  const idle = chat.status === "idle" || chat.status === "error";
  /** The harness whose handoff pane is open, and whether its request is in flight (the one pending action). */
  const [handingTo, setHandingTo] = useState<HarnessStatus | null>(null);
  const [handoffBusy, setHandoffBusy] = useState(false);
  const refocusChoice = useRef<string | null>(null);
  const [choosing, setChoosing] = useState(false);
  const primaryRow = useRef<HTMLDivElement>(null);
  const ownerRef = useRef<HTMLDialogElement>(null);
  // The role pane can hide Dialog's own previous focus target. The composer chip is the outside owner.
  const returnFocus = useRef<HTMLElement | null>(document.activeElement instanceof HTMLElement ? document.activeElement : null);
  const restoreRoleFocus = useRef(false);
  useLayoutEffect(() => {
    if (!choosing && restoreRoleFocus.current) {
      restoreRoleFocus.current = false;
      const picker = primaryRow.current?.querySelector<HTMLButtonElement>("[data-testid=agent-picker]");
      if (picker && !picker.disabled) picker.focus();
    }
  }, [choosing]);
  // Back from the handoff pane: focus returns to the row that opened it.
  useLayoutEffect(() => {
    if (handingTo !== null || refocusChoice.current === null) return;
    const id = refocusChoice.current;
    refocusChoice.current = null;
    ownerRef.current?.querySelector<HTMLButtonElement>(`[data-handoff-target="${CSS.escape(id)}"]`)?.focus();
  }, [handingTo]);
  const [applying, setApplying] = useState(false);
  const [configError, setConfigError] = useState<string | null>(null);
  // Role instructions/model affect the next model call: the same idle-only rule as models.
  const agents = caps.supportsAgentSelection && config.agent !== undefined && config.agents !== undefined ? config.agents : null;
  const pick = async (patch: ConfigPatch) => {
    if (applying) return;
    setApplying(true);
    setConfigError(null);
    try {
      await onConfig(patch);
      onClose();
    } catch (error) {
      // Its previous native value remains authoritative. Keep the pane for retry/back.
      setConfigError(errorText(error).slice(0, 180));
    } finally {
      setApplying(false);
    }
  };
  const useDefault = async () => {
    if (applying || !onDefaultChat) return;
    setApplying(true);
    setConfigError(null);
    try {
      await onDefaultChat();
      onClose();
    } catch (error) {
      // The current chat remains authoritative; the pane stays for retry/back.
      setConfigError(errorText(error).slice(0, 180));
    } finally {
      setApplying(false);
    }
  };

  const branch = handingTo ? "handoff" : choosing ? "agent" : "settings";
  const pending = useRef<{ preview: HTMLElement; height: number; direction: "push" | "back" } | null>(null);
  const navigate = (to: ConfigBranch, target?: HarnessStatus) => {
    const direction = branchChange(branch, to, applying || handoffBusy);
    if (!direction) return;
    const body = ownerRef.current?.querySelector<HTMLElement>(".dialog-body");
    const pane = body?.querySelector<HTMLElement>(".config-panes > :first-child");
    if (body && pane && !motionOff()) {
      // Capture before React swaps children. The copy never owns input, focus or ids.
      const preview = pane.cloneNode(true) as HTMLElement;
      preview.inert = true;
      preview.setAttribute("aria-hidden", "true");
      preview.classList.add("config-preview");
      for (const node of preview.querySelectorAll("[id], [data-testid]")) {
        node.removeAttribute("id");
        node.removeAttribute("data-testid");
      }
      const style = getComputedStyle(pane);
      preview.style.transform = style.transform;
      preview.style.opacity = style.opacity;
      pending.current = { preview, height: body.offsetHeight, direction };
    }
    restoreRoleFocus.current = choosing;
    refocusChoice.current = handingTo?.id ?? null;
    setConfigError(null);
    setChoosing(to === "agent");
    setHandingTo(target ?? null);
  };
  const back = () => navigate("settings");

  useLayoutEffect(() => {
    const swap = pending.current;
    pending.current = null;
    const dialog = ownerRef.current;
    const body = dialog?.querySelector<HTMLElement>(".dialog-body");
    if (branch === "handoff") body?.querySelector<HTMLButtonElement>(".config-back")?.focus();
    const panes = body?.querySelector<HTMLElement>(".config-panes");
    if (!swap || !body || !panes || motionOff()) return;
    const { preview, height, direction } = swap;
    const frames = sheetFrames(direction, height, body.offsetHeight, {
      transform: preview.style.transform, opacity: Number(preview.style.opacity),
    });
    const style = getComputedStyle(body);
    const quick = { duration: durationMs(body, "--dur-hover", 120), easing: style.getPropertyValue("--ease-out").trim() };
    const timing = direction === "push"
      ? { duration: durationMs(body, "--dur-open", 380), easing: style.getPropertyValue("--spring").trim() }
      : quick;
    // Fade through the card color within the content area. The sticky header
    // stays live and stationary, and no moving clip crosses a line of text.
    const cover = document.createElement("div");
    cover.className = "config-preview-cover";
    cover.inert = true;
    cover.append(preview);
    panes.append(cover);
    const reveal = cover.animate([{ opacity: 1 }, { opacity: 0 }], {
      ...quick, delay: quick.duration / 2, duration: quick.duration / 2, id: "morph:reveal",
    });
    const exit = preview.animate(frames.preview, { ...quick, duration: quick.duration * 2 / 3, fill: "forwards", id: "morph:preview" });
    reveal.onfinish = reveal.oncancel = exit.oncancel = () => cover.remove();
    const size = frames.height && body.animate(frames.height, { ...timing, id: "morph:pane-size" });
    const pane = panes.firstElementChild;
    const enter = pane?.animate(frames.enter, { ...timing, id: "morph:pane" });
    return () => {
      cover.remove();
      reveal.cancel();
      exit.cancel();
      size?.cancel();
      enter?.cancel();
    };
  }, [branch]);
  return (
    <Dialog title={handingTo ? handoffTitle(handingTo, chat.harnessId) : choosing ? "Primary agent" : "Chat settings"} onClose={onClose} closeLocked={applying} ownerRef={ownerRef} returnFocus={returnFocus} morphFrom={morphFrom} className="config-sheet">
      <div className="config-panes">
        {handingTo ? (
          <HandoffPane target={handingTo} chat={chat} harnesses={harnesses} draft={draft} busy={handoffBusy} onBack={back} onBusy={setHandoffBusy} run={onHandoff} onClose={onClose} onError={onHandoffError} openContinued={openContinued} />
        ) : agents && choosing ? (
          <AgentPane harnessName={harnesses.find(h => h.id === chat.harnessId)?.displayName ?? chat.harnessId} agents={agents} current={config.agent ?? null} disabled={!idle || applying} applying={applying} error={configError} onBack={back} onSelect={(agent) => pick({ agent })} onDefault={useDefault} />
        ) : (
          <div className="config-settings-pane">
            {agents ? (
              <div className="config-row" ref={primaryRow}>
                <span className="config-row-label">Primary agent</span>
                <AgentPicker agents={agents} current={config.agent ?? null} disabled={!idle || applying} onOpen={() => navigate("agent")} onSelect={() => undefined} onDefault={onDefaultChat ? useDefault : undefined} />
              </div>
            ) : null}
            {caps.supportsModelSelection ? (
              <div className="config-row">
                <span className="config-row-label">Model</span>
                <ModelPicker models={config.models} current={config.model} harnessId={chat.harnessId} disabled={!idle || applying} onSelect={(model) => pick({ model })} onRefresh={onRefreshModels} />
              </div>
            ) : null}
            {caps.supportsThinkingLevel && config.thinkingLevels.length > 0 ? (
              <div className="config-row"><span className="config-row-label">Effort</span><ThinkingPicker levels={config.thinkingLevels} current={config.thinkingLevel} sent={config.thinkingSent ?? null}
                defaultLevel={caps.supportsThinkingDefault ? "Default" : undefined} disabled={!idle || applying} onSelect={(thinkingLevel) => pick({ thinkingLevel })} /></div>
            ) : null}
            {caps.supportsAccountSelection ? <AccountPicker chat={chat} /> : null}
            {caps.supportsPermissionMode && config.permissionModes?.length ? (
              <div className="config-row"><span className="config-row-label">Permission</span><PermissionPicker modes={config.permissionModes} current={config.permissionMode ?? null} disabled={chat.status === "disposed" || applying} onSelect={(permissionMode) => pick({ permissionMode })} /></div>
            ) : null}
            {configError || applying ? <p className={`config-pane-note${configError ? " config-error" : ""}`} aria-live="polite" aria-busy={applying}>{configError ?? "Saving…"}</p> : null}
            <h3 className="config-section-title">Hand off to another harness or a linked computer</h3>
            <div className="config-choices">
              {harnesses.map((h) => {
                const choice = handoffChoice(h);
                const here = h.id === chat.harnessId;
                const note = here ? (openContinued ? CONTINUE_ELSEWHERE : "This chat") : (choice.blocked ?? choice.note);
                const refused = here ? openContinued === undefined : choice.blocked !== null;
                return (
                  <button key={h.id} type="button" className="config-choice" disabled={refused || applying} aria-current={here ? "true" : undefined} data-handoff-target={h.id}
                    onClick={() => navigate("handoff", h)}>
                    <span className="harness-dot" style={harnessColor(h.id)}><HarnessMark harness={h} /></span>
                    <span className="config-choice-main"><span className="config-choice-name">{h.displayName}</span><span className="config-choice-note">{note}</span></span>
                    {here ? <IconCheck size={14} /> : null}
                  </button>
                );
              })}
            </div>
          </div>
        )}
      </div>
    </Dialog>
  );
}
