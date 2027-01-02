// A form's select: the app's own menu instead of a native <select>, whose OS
// popup ignores the theme and dumps every option at once (the workspace list
// over a home directory). The trigger is the composer's pill chip, sized to what
// it says; the listbox reuses the harness menu's classes, so it looks and keys
// like every other menu here: an agent's mark, a hint, a check on the selected row.
// Letters typed on it jump to the option they begin, as they do on a native one.
// It holds one value from a list; for a field that also takes free text, ComboInput.
import { useEffect, useId, useRef, useState, type KeyboardEvent } from "react";
import type { HarnessStatus } from "../../shared/protocol.js";
import { harnessColor } from "../harness-colors.js";
import { useDismiss, useLeave } from "../hooks.js";
import { usePopupMorph } from "../model-morph.js";
import { IconCheck, IconChevronDown } from "../icons.js";
import { HarnessMark } from "./HarnessMark.js";

export interface SelectOption {
  value: string;
  label: string;
  /** A line after the label: a version, a note, or why it cannot be picked. */
  hint?: string;
  disabled?: boolean;
  /** The agent this option stands for: its mark leads the row, and the trigger once it is chosen. */
  harness?: HarnessStatus | undefined;
}

/** An agent as an option, the same in every form that lists them. */
export function agentOption(harness: HarnessStatus, rest: Partial<SelectOption> = {}): SelectOption {
  return { value: harness.id, label: harness.displayName, harness, ...rest };
}

/** How long a pause ends the word being typed on a select. */
const TYPE_MS = 700;

/** One row of a form's menu: the mark, the name, the hint at the right, the check when it is the chosen one. */
export function SelectRow({ id, option, active, selected, onHover, onPick }: { id: string; option: SelectOption; active: boolean; selected: boolean; onHover: () => void; onPick: () => void }) {
  return (
    <div
      id={id}
      role="option"
      aria-label={option.label}
      aria-selected={selected}
      aria-disabled={option.disabled === true}
      className={`harness-option${active ? " is-active" : ""}${option.disabled ? " is-blocked" : ""}`}
      title={option.hint}
      onMouseMove={() => option.disabled || onHover()}
      onClick={() => option.disabled || onPick()}
    >
      <OptionMark option={option} />
      <span className="harness-option-name">{option.label}</span>
      {option.hint ? <span className="harness-option-meta">{option.hint}</span> : null}
      {selected ? <IconCheck size={13} className="harness-option-check" /> : null}
    </div>
  );
}

function OptionMark({ option }: { option: SelectOption | undefined }) {
  return option?.harness ? <span className="harness-dot" style={harnessColor(option.harness.id)}><HarnessMark harness={option.harness} /></span> : null;
}

export function Select({
  label,
  value,
  options,
  onChange,
  placeholder = "Choose…",
  disabled = false,
  wide = false,
  id,
}: {
  /** The field's name: the trigger's accessible name and the menu's. */
  label: string;
  value: string;
  options: SelectOption[];
  onChange: (value: string) => void;
  placeholder?: string;
  disabled?: boolean;
  /** Fill the row instead of fitting the chosen label (a long list of folders). */
  wide?: boolean;
  /** The trigger's id, for a visible label that points at it. */
  id?: string;
}) {
  const [open, setOpen] = useState(false);
  const { render: showMenu, leaving } = useLeave(open);
  const [active, setActive] = useState(-1);
  const wrap = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const baseId = useId();
  const current = options.find((o) => o.value === value);
  const enabled = (i: number) => options[i] !== undefined && !options[i].disabled;
  const canOpen = !disabled && options.length > 0;

  const typed = useRef({ text: "", at: 0 });

  const close = (refocus: boolean) => {
    setOpen(false);
    setActive(-1);
    if (refocus) trigger.current?.focus();
  };
  useDismiss(wrap, open, () => close(false));
  // A form's menu opens on the same measured path as the composer's pickers (model-morph.ts): a short travel
  // toward its chip, the leave reversing it, and placement clamped inside the dialog that owns the field. It is
  // local, so it never inherits the composer card's coordinates.
  usePopupMorph(trigger, list, showMenu, leaving, true);

  const show = () => {
    if (!canOpen) return;
    const selected = options.findIndex((o) => o.value === value);
    const first = options.findIndex((o) => !o.disabled);
    setActive(selected >= 0 && enabled(selected) ? selected : first);
    setOpen(true);
  };
  // Focus moves into the list as soon as it renders (the harness menu's own rule).
  useEffect(() => {
    if (open) list.current?.focus({ preventScroll: true });
  }, [open]);
  // The marked row stays in sight: a long list (folders, models) scrolls under the keys, and opens at its chosen row.
  useEffect(() => {
    const box = list.current;
    const row = open && active >= 0 ? box?.querySelector<HTMLElement>(`#${CSS.escape(`${baseId}-${active}`)}`) : null;
    if (!box || !row) return;
    if (row.offsetTop < box.scrollTop) box.scrollTop = row.offsetTop - 6;
    else if (row.offsetTop + row.offsetHeight > box.scrollTop + box.clientHeight) box.scrollTop = row.offsetTop + row.offsetHeight - box.clientHeight + 6;
  }, [open, active, baseId]);

  const pick = (i: number) => {
    const option = options[i];
    if (!option || option.disabled) return;
    close(true);
    onChange(option.value);
  };
  /** The next pickable option from `from` in `step` direction, wrapping. */
  const move = (from: number, step: 1 | -1): number => {
    for (let k = 1; k <= options.length; k += 1) {
      const i = (from + step * k + options.length * 2) % options.length;
      if (enabled(i)) return i;
    }
    return from;
  };
  /** Typing a name: the next option that begins with it, from the marked row on (one letter again moves to the next). */
  const typeTo = (key: string, from: number): number => {
    const now = Date.now();
    const word = now - typed.current.at > TYPE_MS ? key : typed.current.text + key;
    typed.current = { text: word, at: now };
    const same = [...word].every((c) => c === word[0]);
    const look = (same ? word[0]! : word).toLowerCase();
    for (let k = same ? 1 : 0; k <= options.length; k += 1) {
      const i = (Math.max(from, same ? -1 : 0) + k + options.length) % options.length;
      if (enabled(i) && options[i]!.label.toLowerCase().startsWith(look)) return i;
    }
    return from;
  };
  const letter = (e: KeyboardEvent<HTMLElement>) => e.key.length === 1 && e.key !== " " && !e.ctrlKey && !e.metaKey && !e.altKey;
  const onListKey = (e: KeyboardEvent<HTMLElement>) => {
    if (letter(e)) {
      e.preventDefault();
      e.stopPropagation();
      return setActive((a) => typeTo(e.key, a));
    }
    const keys: Record<string, () => void> = {
      ArrowDown: () => setActive((a) => move(a, 1)),
      ArrowUp: () => setActive((a) => move(a, -1)),
      Home: () => setActive(move(-1, 1)),
      End: () => setActive(move(0, -1)),
      Enter: () => pick(active),
      " ": () => pick(active),
      Escape: () => close(true),
    };
    if (e.key === "Tab") return close(false);
    const action = keys[e.key];
    if (!action) return;
    e.preventDefault();
    e.stopPropagation();
    action();
  };
  // Keys that reach the trigger while the list is open act on the list.
  const onTriggerKey = (e: KeyboardEvent<HTMLButtonElement>) => {
    if (open) return onListKey(e);
    if (letter(e) && canOpen) {
      e.preventDefault();
      show();
      setActive(typeTo(e.key, options.findIndex((o) => o.value === value)));
      return;
    }
    if (!["ArrowDown", "ArrowUp"].includes(e.key)) return;
    e.preventDefault();
    show();
  };

  return (
    <div className={`harness-menu-wrap is-row select-wrap${wide ? " is-wide" : ""}`} ref={wrap}>
      <button
        ref={trigger}
        type="button"
        id={id}
        className="pill-trigger select-trigger"
        aria-label={label}
        data-value={value}
        aria-haspopup="listbox"
        aria-expanded={open}
        disabled={!canOpen}
        onClick={() => (open ? close(false) : show())}
        onKeyDown={onTriggerKey}
      >
        <OptionMark option={current} />
        <span className="pill-label">{current?.label ?? placeholder}</span>
        <IconChevronDown size={12} />
      </button>
      {showMenu ? (
        <div
          ref={list}
          className={`harness-menu${leaving ? " is-leaving" : ""}`}
          role="listbox"
          tabIndex={-1}
          aria-label={label}
          aria-activedescendant={active >= 0 ? `${baseId}-${active}` : undefined}
          onKeyDown={onListKey}
        >
          {options.map((option, i) => (
            <SelectRow key={option.value} id={`${baseId}-${i}`} option={option} active={i === active} selected={option.value === value} onHover={() => setActive(i)} onPick={() => pick(i)} />
          ))}
        </div>
      ) : null}
    </div>
  );
}
