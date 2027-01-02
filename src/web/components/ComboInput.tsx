// A text field with suggestions: free text, and the app's own menu of what would fit, instead of a native <datalist>
// whose popup the OS draws. The menu is Select's (same rows, same motion). It only ever proposes: what was typed is the
// value until a row is picked, and Enter with no row marked still submits the form around it.
import { useEffect, useId, useRef, useState, type InputHTMLAttributes, type KeyboardEvent } from "react";
import { useDismiss, useLeave } from "../hooks.js";
import { usePopupMorph } from "../model-morph.js";
import { SelectRow, type SelectOption } from "./Select.js";

export function ComboInput({ value, options, menuLabel, onChange, ...input }: Omit<InputHTMLAttributes<HTMLInputElement>, "value" | "onChange" | "list"> & {
  value: string;
  options: SelectOption[];
  /** The suggestions' accessible name. */
  menuLabel: string;
  onChange: (value: string) => void;
}) {
  const [open, setOpen] = useState(false);
  const [active, setActive] = useState(-1);
  const wrap = useRef<HTMLDivElement>(null);
  const field = useRef<HTMLInputElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const baseId = useId();
  const look = value.trim().toLowerCase();
  // A whole suggestion already in the field hides nothing: the others are still one press away.
  const whole = options.some((o) => o.value === value);
  const shown = look === "" || whole ? options : options.filter((o) => `${o.label} ${o.value}`.toLowerCase().includes(look));
  const visible = open && shown.length > 0 && !input.disabled;
  const { render, leaving } = useLeave(visible);
  const close = () => {
    setOpen(false);
    setActive(-1);
  };
  useDismiss(wrap, open, close);
  usePopupMorph(field, list, render, leaving, true);
  useEffect(() => {
    if (active >= 0) document.getElementById(`${baseId}-${active}`)?.scrollIntoView({ block: "nearest" });
  }, [active, baseId]);
  const pick = (i: number) => {
    const option = shown[i];
    if (!option) return;
    onChange(option.value);
    close();
    field.current?.focus();
  };
  const onKeyDown = (e: KeyboardEvent<HTMLInputElement>) => {
    if (e.nativeEvent.isComposing) return;
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      if (shown.length === 0) return;
      e.preventDefault();
      if (!open) setOpen(true);
      setActive((a) => (e.key === "ArrowDown" ? (a + 1) % shown.length : (a <= 0 ? shown.length : a) - 1));
    } else if (e.key === "Enter" && visible && active >= 0) {
      e.preventDefault();
      pick(active);
    } else if (e.key === "Escape" && visible) {
      e.preventDefault();
      e.stopPropagation();
      close();
    } else if (e.key === "Tab") close();
  };
  return (
    <div className="harness-menu-wrap is-row select-wrap is-wide" ref={wrap}>
      <input
        {...input}
        ref={field}
        className="input"
        role="combobox"
        aria-autocomplete="list"
        aria-expanded={visible}
        aria-controls={render ? `${baseId}-list` : undefined}
        aria-activedescendant={visible && active >= 0 ? `${baseId}-${active}` : undefined}
        autoComplete="off"
        value={value}
        onChange={(e) => { onChange(e.target.value); setOpen(true); setActive(-1); }}
        onClick={() => setOpen(true)}
        onKeyDown={onKeyDown}
      />
      {render ? (
        // A press on the menu must not take the focus from the field being typed in.
        <div ref={list} id={`${baseId}-list`} className={`harness-menu${leaving ? " is-leaving" : ""}`} role="listbox" aria-label={menuLabel} onMouseDown={(e) => e.preventDefault()}>
          {shown.map((option, i) => (
            <SelectRow key={option.value} id={`${baseId}-${i}`} option={option} active={i === active} selected={option.value === value} onHover={() => setActive(i)} onPick={() => pick(i)} />
          ))}
        </div>
      ) : null}
    </div>
  );
}
