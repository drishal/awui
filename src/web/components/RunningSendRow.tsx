// A running composer's one send: the effective Steer/Queue action, every
// alternative in one menu, and Stop kept visually separate from sending.
import { useCallback, useRef, useState } from "react";
import type { FollowupMode, HarnessStatus, SendMode } from "../../shared/protocol.js";
import { effectiveFollowupMode } from "../../shared/followup-mode.js";
import { IconArrowUp, IconChevronDown, IconChevronRight, IconStop, Spinner } from "../icons.js";
import { keyHint } from "../shortcuts.js";
import { useDismiss, useLeave } from "../hooks.js";
import { useMenuKeys } from "../menu-focus.js";

type Sending = Extract<SendMode, "steer" | "followUp" | "stopAndSend">;

export function RunningSendRow({
  preference,
  steer,
  followUp,
  stopping,
  asking = false,
  sending,
  disabled,
  currentHarness,
  lastHandoff,
  harnesses,
  onSubmit,
  onThen,
  onStop,
}: {
  preference: FollowupMode | null | undefined;
  /** A harness without steering may still queue while it settles. */
  steer: boolean;
  followUp: boolean;
  stopping: boolean;
  /** The orbit takes the attention tone while a request waits (main approval cards replace this row). */
  asking?: boolean;
  sending: boolean;
  disabled: boolean;
  currentHarness: string;
  lastHandoff: string | null;
  harnesses: HarnessStatus[];
  onSubmit: (mode: Sending) => void;
  onThen: (harness?: string) => void;
  onStop: () => void;
}) {
  const [open, setOpen] = useState(false);
  const { render, leaving } = useLeave(open);
  const outside = useRef<HTMLSpanElement>(null);
  useDismiss(outside, open, () => { setOpen(false); setHandoffs(false); }, { outside: true });
  const [handoffs, setHandoffs] = useState(false);
  const handoffButton = useRef<HTMLButtonElement>(null);
  const handoffMenu = useRef<HTMLUListElement>(null);
  const { render: renderHandoffs, leaving: handoffLeaving } = useLeave(handoffs);
  const handoffKeys = useMenuKeys(handoffMenu, { open: handoffs, close: () => { setHandoffs(false); handoffButton.current?.focus(); }, opener: handoffButton });
  const trigger = useRef<HTMLButtonElement>(null);
  const menu = useRef<HTMLUListElement>(null);
  const keys = useMenuKeys(menu, { open: open && !handoffs, close: () => { setOpen(false); setHandoffs(false); }, opener: trigger });
  const orbit = useLeave(!stopping);
  const effective = effectiveFollowupMode(preference, { supportsSteer: steer, supportsFollowUp: followUp });
  const primary: string = effective === "followUp" ? "Queue (follow-up)" : "Steer now";
  const fallback = effective === "followUp" && preference !== "queue" ? " · required" : "";
  const close = useCallback(() => { setOpen(false); setHandoffs(false); }, []);
  const send = (mode: Sending) => { trigger.current?.focus(); close(); onSubmit(mode); };
  const then = (harness?: string) => { trigger.current?.focus(); close(); onThen(harness); };
  const targets = harnesses.filter((h) => h.available && h.id !== currentHarness && !h.capabilities.readOnlyHarness);
  const targetName = lastHandoff ? harnesses.find((h) => h.id === lastHandoff)?.displayName ?? lastHandoff : null;
  const choices = [
    { action: "steer", label: "Steer now", supported: steer, enabled: !disabled && !stopping },
    { action: "queue", label: "Queue (follow-up)", supported: followUp, enabled: !disabled && !stopping },
  ] as const;
  return (
    <span ref={outside} className="running-send">
      <span className="running-send-label" aria-live="polite">
        {primary}<span className="muted"> · Enter{fallback}</span>
      </span>
      <span className="running-send-actions">
      <button type="button" className="pill-btn running-send-primary" aria-label={primary} disabled={disabled || sending || stopping} title={`${primary} (Enter)`} onClick={() => onSubmit(effective)}>
        <IconArrowUp size={14} /><span>{effective === "followUp" ? "Queue (follow-up)" : "Steer now"}</span>
      </button>
      <span className="then-split running-send-more">
        <button ref={trigger} type="button" className="pill-btn then-more" aria-label="More send actions" aria-haspopup="menu" aria-expanded={open} onClick={() => { if (open) keys.leave(); else setOpen(true); }}>
          <IconChevronDown size={12} />
        </button>
        {render ? (
          <>
            <div className="menu-backdrop" onClick={close} aria-hidden="true" />
            <ul ref={menu} className={`menu-list then-menu running-send-menu${leaving ? " is-leaving" : ""}`} role="menu" aria-label="Send actions" onKeyDown={keys.onKeyDown}>
              {choices.map(({ action, label, supported, enabled }) => (
                <li key={action} role="none">
                  <button type="button" role="menuitem" aria-label={label} disabled={!supported || !enabled} title={!supported ? "This harness cannot do that" : undefined} onClick={() => send(action === "steer" ? "steer" : "followUp")}>
                    <span>{label}</span>
                    <kbd>{!supported ? "" : effective === action ? "Default" : "One time"}</kbd>
                  </button>
                </li>
              ))}
              <li role="none" className="running-send-submenu">
                <button ref={handoffButton} type="button" role="menuitem" aria-label="Then…" aria-haspopup="menu" aria-expanded={handoffs} onClick={() => setHandoffs(!handoffs)}>
                  <span>Then…</span><IconChevronRight size={13} className="fold-chevron" />
                </button>
                {renderHandoffs ? (
                  <ul ref={handoffMenu} className={`menu-list then-menu running-send-handoffs${handoffLeaving ? " is-leaving" : ""}`} inert={!handoffs} role="menu" aria-label="Then hand off to" onKeyDown={handoffKeys.onKeyDown}>
                    <li className="then-menu-head muted" role="none">After the run, even with the page closed, hand off to…</li>
                    <li role="none"><button type="button" role="menuitem" disabled={disabled} onClick={() => then()}><span>Then, after the run{targetName ? ` → ${targetName}` : ""}</span><span className="menu-choice-note muted">{keyHint("Mod+Shift+Enter")}</span></button></li>
                    {targets.map((h) => <li key={h.id} role="none"><button type="button" role="menuitem" aria-label={h.displayName} onClick={() => then(h.id)}><span>{h.displayName}</span><span className="menu-choice-note muted">With this message</span></button></li>)}
                  </ul>
                ) : <span className="muted">After the run, even with the page closed</span>}
              </li>
              <li role="none">
                <button type="button" role="menuitem" disabled={disabled || sending || stopping} onClick={() => send("stopAndSend")}>
                  <span>Stop and send</span><span className="muted menu-choice-note" aria-hidden="true">Interrupt this run</span>
                </button>
              </li>
            </ul>
          </>
        ) : null}
      </span>
      {orbit.render ? <button type="button" className={`round-btn is-stop${asking ? " is-asking" : ""}${orbit.leaving ? " is-settling" : ""}`} onClick={onStop} disabled={stopping} aria-label="Stop the agent">
        {stopping ? <Spinner size={14} /> : <IconStop size={14} />}
      </button> : null}
      </span>
    </span>
  );
}
