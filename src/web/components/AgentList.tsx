// Settings → Agents' list of harnesses: each row its mark, name, and state, a switch that turns it on or off, and a
// grip that drags it into a new place (the header's icon row's drag, turned on its side: a few px before it lifts,
// the rows it passes step aside on the spring, Escape lets go). The grip's ↑/↓ moves a row by one. A pointer
// drop glides each surviving row for 180 ms (FLIP); keyboard and assistive reorders are immediate. The first row
// that is on and available is where a new page starts, and says so. The order and the switches are part of the
// dialog's draft and saved with the rest of the form; the server applies them without a restart. Each row's Check
// again asks that
// harness's row also opens its launch (command, arguments, environment) under it, on the unfurl spring; those are
// part of the draft, and take effect after a restart.
import { useLayoutEffect, useRef, useState, type KeyboardEvent, type PointerEvent } from "react";
import type { HarnessLaunchSettings, HarnessStatus } from "../../shared/protocol.js";
import { harnessLine, moveId, startHarnessOf } from "../agent-order.js";
import { clampToolDrag, toolShift, toolSlot, type ToolRect } from "../header-order.js";
import { harnessColor } from "../harness-colors.js";
import { IconGrip, IconRefresh, IconSettings } from "../icons.js";
import type { LaunchDraft } from "../launch-draft.js";
import { Collapse } from "./Collapse.js";
import { LaunchEditor } from "./LaunchEditor.js";
import { motionOff } from "../morph.js";
import { HarnessMark } from "./HarnessMark.js";
import { Switch } from "./Switch.js";

interface Props {
  /** Every harness, in the draft's order (turned-off ones included). */
  harnesses: readonly HarnessStatus[];
  off: readonly string[];
  disabled: boolean;
  onOrder: (ids: readonly string[]) => void;
  onToggle: (id: string, on: boolean) => void;
  /** Ask this harness again now; resolves once the new status is in the page. */
  onCheck: (id: string) => Promise<void>;
  /** The built-in harnesses' launch (by id) and the draft of each; absent, no row offers its launch. */
  launch?: {
    settings: Readonly<Record<string, HarnessLaunchSettings>>;
    drafts: Readonly<Record<string, LaunchDraft>>;
    issues: Readonly<Record<string, string | null>>;
    editable: boolean;
    onChange: (id: string, draft: LaunchDraft) => void;
  };
}

interface Press {
  id: number;
  y: number;
  from: number;
  rects: ToolRect[];
  started: boolean;
}

export function AgentList({ harnesses, off, disabled, onOrder, onToggle, onCheck, launch }: Props) {
  const list = useRef<HTMLOListElement>(null);
  const [opened, setOpened] = useState<ReadonlySet<string>>(new Set());
  const toggleLaunch = (id: string) =>
    setOpened((s) => {
      const next = new Set(s);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  const [checking, setChecking] = useState<ReadonlySet<string>>(new Set());
  const check = (id: string) => {
    if (checking.has(id)) return;
    setChecking((s) => new Set(s).add(id));
    void onCheck(id).finally(() =>
      setChecking((s) => {
        const next = new Set(s);
        next.delete(id);
        return next;
      }),
    );
  };
  const press = useRef<Press | null>(null);
  const [drag, setDrag] = useState<{ from: number; dy: number; to: number; rects: ToolRect[] } | null>(null);
  const ids = harnesses.map((h) => h.id);
  const key = ids.join(" ");
  const start = startHarnessOf(harnesses, off);
  const onCount = ids.filter((id) => !off.includes(id)).length;

  const rowsOf = () => Array.from(list.current?.querySelectorAll<HTMLElement>(":scope > .agent-row") ?? []);
  // Where each row was drawn before this order, read while the old layout (and a drag's transforms) is still on
  // screen: the render that brings a new order is the last moment the old boxes exist.
  const lastKey = useRef(key);
  const before = useRef<Map<string, number> | null>(null);
  /** Only pointer-driven reorders glide. Keyboard and assistive input changes the order in place. */
  const glideOrder = useRef(true);
  if (lastKey.current !== key) {
    before.current = new Map(rowsOf().map((row) => [row.dataset.harness ?? "", row.getBoundingClientRect().top]));
    lastKey.current = key;
  }
  const refocus = useRef<string | null>(null);

  useLayoutEffect(() => {
    const was = before.current;
    before.current = null;
    const focus = refocus.current;
    refocus.current = null;
    if (focus) list.current?.querySelector<HTMLElement>(`.agent-row[data-harness="${focus}"] .agent-grip`)?.focus();
    if (!was || motionOff() || !glideOrder.current) return;
    const lead = getComputedStyle(list.current ?? document.documentElement).getPropertyValue("--dur-lead").trim() || "180ms";
    const duration = Number.parseFloat(lead) * (lead.endsWith("ms") ? 1 : 1000);
    for (const row of rowsOf()) {
      const from = was.get(row.dataset.harness ?? "");
      if (from === undefined) continue;
      const dy = Math.round(from - row.getBoundingClientRect().top);
      if (dy === 0) continue;
      const easing = getComputedStyle(row).getPropertyValue("--spring").trim() || "ease-out";
      row.animate([{ transform: `translateY(${dy}px)` }, { transform: "none" }], { duration, easing, id: "agent-row-glide" });
    }
  }, [key]);

  // The drag's geometry is the header row's, with each row's top and height standing in for left and width.
  const onPointerDown = (e: PointerEvent<HTMLButtonElement>, from: number) => {
    if (disabled || e.button !== 0) return;
    glideOrder.current = true;
    const rects = rowsOf().map((row) => {
      const r = row.getBoundingClientRect();
      return { left: r.top, width: r.height };
    });
    press.current = { id: e.pointerId, y: e.clientY, from, rects, started: false };
  };
  const onPointerMove = (e: PointerEvent<HTMLButtonElement>) => {
    const p = press.current;
    if (!p || p.id !== e.pointerId) return;
    if (!p.started) {
      if (Math.abs(e.clientY - p.y) < 4) return;
      p.started = true;
      e.currentTarget.setPointerCapture(e.pointerId);
    }
    const dy = clampToolDrag(p.rects, p.from, e.clientY - p.y);
    setDrag({ from: p.from, dy, to: toolSlot(p.rects, p.from, dy), rects: p.rects });
  };
  const onPointerUp = (e: PointerEvent<HTMLButtonElement>) => {
    const p = press.current;
    if (!p || p.id !== e.pointerId) return;
    press.current = null;
    glideOrder.current = p.started;
    if (!p.started) return;
    const to = drag?.to ?? p.from;
    setDrag(null);
    if (to !== p.from) onOrder(moveId(ids, p.from, to));
  };
  const cancel = () => {
    press.current = null;
    glideOrder.current = false;
    setDrag(null);
  };
  const onGripKey = (e: KeyboardEvent<HTMLButtonElement>, i: number) => {
    if (e.key === "Escape" && press.current?.started) {
      e.preventDefault();
      e.stopPropagation();
      cancel();
      return;
    }
    const step = e.key === "ArrowUp" ? -1 : e.key === "ArrowDown" ? 1 : e.key === "Home" ? -i : e.key === "End" ? ids.length - 1 - i : 0;
    glideOrder.current = false;
    if (step === 0 || disabled) return;
    e.preventDefault();
    const next = moveId(ids, i, i + step);
    if (next === ids) return;
    refocus.current = ids[i] ?? null;
    onOrder(next);
  };

  return (
    <ol ref={list} className={`agent-list${drag ? " is-dragging" : ""}`} aria-label="Agents, in menu order">
      {harnesses.map((h, i) => {
        const isOff = off.includes(h.id);
        const lifted = drag !== null && drag.from === i;
        const shift = !drag ? 0 : lifted ? drag.dy : toolShift(drag.rects, i, drag.from, drag.to);
        const lastOn = !isOff && onCount === 1;
        const launchSettings = launch?.settings[h.id];
        const launchDraft = launch?.drafts[h.id];
        const launchOpen = opened.has(h.id);
        return (
          <li
            key={h.id}
            className={`agent-row${isOff ? " is-off" : ""}${!isOff && !h.available ? " is-blocked" : ""}${lifted ? " is-lifted" : ""}`}
            data-harness={h.id}
            style={{ ...harnessColor(h.id), ...(shift !== 0 ? { transform: `translateY(${shift}px)` } : {}) }}
          >
            <div className="agent-row-head">
              <button
                type="button"
                className="agent-grip"
                aria-label={`Move ${h.displayName}, ${i + 1} of ${harnesses.length}`}
                title="Drag, or ↑/↓, to move it · the first one on is where awui starts"
                disabled={disabled}
                onPointerDown={(e) => onPointerDown(e, i)}
                onPointerMove={onPointerMove}
                onPointerUp={onPointerUp}
                onPointerCancel={(e) => {
                  if (press.current?.id === e.pointerId) cancel();
                }}
                onKeyDown={(e) => onGripKey(e, i)}
              >
                <IconGrip size={14} />
              </button>
              <HarnessMark harness={h} size={18} className="agent-mark" />
              <span className="agent-text">
                <span className="agent-name">
                  {h.displayName}
                  {h.id === start ? <span className="agent-default">Default</span> : null}
                </span>
                <span className="agent-line" title={h.versionDetail ?? h.reason ?? undefined}>{harnessLine(h, isOff)}</span>
              </span>
              {isOff ? null : (
                <button
                  type="button"
                  className={`ghost-icon agent-check${checking.has(h.id) ? " is-busy" : ""}`}
                  aria-label={`Check ${h.displayName} again`}
                  aria-busy={checking.has(h.id) || undefined}
                  title="Ask it again now: its version, and whether it can start"
                  disabled={disabled}
                  onClick={() => check(h.id)}
                >
                  <IconRefresh size={14} />
                </button>
              )}
              {launchSettings ? (
                <button
                  type="button"
                  className={`ghost-icon agent-launch${launchOpen ? " is-on" : ""}`}
                  aria-label={`${h.displayName} launch settings`}
                  aria-expanded={launchOpen}
                  title="Its command, arguments and environment"
                  onClick={() => toggleLaunch(h.id)}
                >
                  <IconSettings size={14} />
                </button>
              ) : null}
              <span className="agent-switch" title={lastOn ? "One agent always stays on: a new page needs one to start in" : undefined}>
                <Switch label={`${h.displayName} on`} checked={!isOff} disabled={disabled || lastOn} onChange={(on) => onToggle(h.id, on)} />
              </span>
            </div>
            {launchSettings && launchDraft ? (
              <Collapse open={launchOpen} unfurl>
                <LaunchEditor
                  name={h.displayName}
                  defaultCommand={h.baseId ?? h.id}
                  settings={launchSettings}
                  draft={launchDraft}
                  editable={!disabled && (launch?.editable ?? false)}
                  issue={launch?.issues[h.id] ?? null}
                  onChange={(draft) => launch?.onChange(h.id, draft)}
                />
              </Collapse>
            ) : null}
          </li>
        );
      })}
    </ol>
  );
}
