// The chats open in this browser as a list: a section at the top of the sidebar (chosen in Settings → This device;
// always in a phone's drawer, where the strip has no room), and a menu, which the strip's chevron and the chat header's
// button open. A row is the tab it stands for: its harness mark or live state, its whole title, and where it runs.
import { useLayoutEffect, useRef, useState, type KeyboardEvent, type RefObject } from "react";
import { harnessColor } from "../harness-colors.js";
import { useDismiss, useLeave } from "../hooks.js";
import { IconChat, IconCheck, IconChevronDown, IconPin, IconRooms, IconX } from "../icons.js";
import { menuStep, useMenuKeys } from "../menu-focus.js";
import type { OpenChatRow } from "../open-chats.js";
import { load, save } from "../storage.js";
import { Collapse } from "./Collapse.js";
import { SlidingIndicator } from "./SlidingIndicator.js";
import { WorkingRing } from "./WorkingRing.js";

/** The mark in front of a row: a room's glyph, the amber dot, the working ring, or the harness's dot. Decorative: the row's name says it. */
function Mark({ row }: { row: OpenChatRow }) {
  return (
    <span className="open-chat-mark" style={harnessColor(row.harnessId)} aria-hidden="true">
      {row.mark === "room" ? <IconRooms size={13} /> : row.mark === "asking" ? <span className="session-asking-dot" /> : row.mark === "working" ? <WorkingRing harnessId={row.harnessId} colored /> : <span className="harness-dot" />}
    </span>
  );
}

const wordTone = (word: OpenChatRow["word"]) => (word === "Needs you" ? " is-warn" : word === "Finished" ? " is-accent" : "");

export function OpenChatsSection({
  rows,
  onOpen,
  onClose,
  onUnpin,
}: {
  rows: OpenChatRow[];
  onOpen: (index: number) => void;
  onClose: (index: number) => void;
  onUnpin: (index: number) => void;
}) {
  const [open, setOpen] = useState(() => load<boolean>("openChatsOpen", true) !== false);
  const list = useRef<HTMLUListElement>(null);
  /** The row to focus once a closed one is gone. */
  const refocus = useRef<number | null>(null);
  const toggle = () => {
    save("openChatsOpen", !open);
    setOpen(!open);
  };
  const buttons = () => Array.from(list.current?.querySelectorAll<HTMLElement>(".open-chat") ?? []);
  // One tab stop, as the session list is: the row on screen, or wherever the arrows have gone.
  useLayoutEffect(() => {
    const all = buttons();
    if (refocus.current !== null) {
      all[Math.min(refocus.current, all.length - 1)]?.focus();
      refocus.current = null;
    }
    const stop = all.find((el) => el === document.activeElement) ?? all.find((el) => el.getAttribute("aria-current") === "page") ?? all[0];
    for (const el of all) el.tabIndex = el === stop ? 0 : -1;
  });
  const onKey = (e: KeyboardEvent<HTMLUListElement>) => {
    if (e.altKey || e.ctrlKey || e.metaKey || e.shiftKey) return;
    const all = buttons();
    const at = all.indexOf(document.activeElement as HTMLElement);
    const row = rows[at];
    if ((e.key === "Delete" || e.key === "Backspace") && row) {
      e.preventDefault();
      if (row.pinned) return;
      refocus.current = at;
      onClose(row.index);
      return;
    }
    const next = menuStep(e.key, at, all.length, false);
    if (next === null || next === at) return;
    e.preventDefault();
    all[next]?.focus();
    for (const el of all) el.tabIndex = el === all[next] ? 0 : -1;
  };
  return (
    <nav className={`open-chats project-group section-group${open ? " is-open" : ""}`} aria-label="Open chats">
      <div className="project-head" role="heading" aria-level={3}>
        <button type="button" className="project-toggle" aria-expanded={open} aria-label={`Open chats, ${rows.length}`} onClick={toggle}>
          <span className="section-icon" aria-hidden="true">
            <IconChat size={12} />
          </span>
          <span className="project-name section-name">Open chats</span>
          <IconChevronDown size={12} className="fold-chevron group-chevron" />
          <span className="group-count">{rows.length}</span>
        </button>
      </div>
      <Collapse open={open} unfurl>
        <ul className="open-chats-list" ref={list} onKeyDown={onKey}>
          {/* The shown chat's face glides to it, as the settings rail's does. */}
          <SlidingIndicator target={list} active={rows.findIndex((row) => row.current)} of=".open-chat-item" axis="y" className="open-chats-face" />
          {rows.map((row) => (
            <li key={row.key} className={`open-chat-item${row.current ? " is-current" : ""}${row.pinned ? " is-pinned" : ""}`}>
              <button type="button" className="open-chat" aria-current={row.current ? "page" : undefined} aria-label={row.label} title={`${row.title}\n${row.detail}`} onClick={() => onOpen(row.index)}>
                <Mark row={row} />
                <span className="open-chat-title">{row.title}</span>
                <span className="open-chat-detail">{row.detail}</span>
                {row.word ? <span className={`open-chat-word session-state${wordTone(row.word)}`}>{row.word}</span> : null}
              </button>
              {row.pinned ? (
                <button type="button" className="icon-btn open-chat-close" aria-label={`Unpin ${row.title}`} title="Unpin" tabIndex={-1} onClick={() => onUnpin(row.index)}>
                  <IconPin size={12} />
                </button>
              ) : (
                <button type="button" className="icon-btn open-chat-close" aria-label={`Close ${row.title}`} title="Close (the chat goes on)" tabIndex={-1} onClick={() => onClose(row.index)}>
                  <IconX size={12} />
                </button>
              )}
            </li>
          ))}
        </ul>
      </Collapse>
    </nav>
  );
}

/** The open chats as a menu hung from `at`, the box of the button that opened it. */
export function OpenChatsMenu({
  rows,
  label,
  at,
  align,
  opener,
  onOpen,
  close,
  leaving,
}: {
  rows: OpenChatRow[];
  label: string;
  at: DOMRect;
  /** Which edge of its button it hangs from: the side with room. */
  align: "left" | "right";
  opener: RefObject<HTMLButtonElement | null>;
  onOpen: (index: number) => void;
  close: () => void;
  leaving: boolean;
}) {
  const menu = useRef<HTMLUListElement>(null);
  const keys = useMenuKeys(menu, { open: !leaving, close, opener });
  return (
    <>
      {leaving ? null : (
        <div
          className="menu-backdrop"
          onClick={close}
          onContextMenu={(e) => {
            e.preventDefault();
            close();
          }}
          aria-hidden="true"
        />
      )}
      <ul
        ref={menu}
        className={`menu-list open-chats-menu${align === "left" ? " is-left" : ""}${leaving ? " is-leaving" : ""}`}
        role="menu"
        aria-label={label}
        style={align === "right" ? { top: at.bottom + 4, right: Math.max(8, window.innerWidth - at.right), left: "auto" } : { top: at.bottom + 4, left: Math.max(8, at.left), right: "auto" }}
        onKeyDown={keys.onKeyDown}
      >
        {rows.map((row) => (
          <li key={row.key} role="none">
            <button
              type="button"
              role="menuitem"
              className={row.current ? "is-current" : undefined}
              aria-current={row.current ? "true" : undefined}
              aria-label={row.label}
              title={`${row.title}\n${row.detail}`}
              onClick={() => {
                keys.leave();
                onOpen(row.index);
              }}
            >
              <Mark row={row} />
              <span className="open-chat-title">{row.title}</span>
              <span className="open-chat-detail">{row.detail}</span>
              {row.word ? <span className={`open-chat-word session-state${wordTone(row.word)}`}>{row.word}</span> : null}
              {row.current ? <IconCheck size={13} /> : null}
            </button>
          </li>
        ))}
      </ul>
    </>
  );
}

/** The chat header's button for the same list, for when neither the strip nor the sidebar shows it. */
export function OpenChatsButton({ rows, onOpen }: { rows: OpenChatRow[]; onOpen: (index: number) => void }) {
  const button = useRef<HTMLButtonElement>(null);
  const root = useRef<HTMLSpanElement>(null);
  const [at, setAt] = useState<DOMRect | null>(null);
  const [open, setOpen] = useState(false);
  const { render, leaving } = useLeave(open);
  const close = () => setOpen(false);
  useDismiss(root, open, close);
  const asking = rows.some((row) => row.mark === "asking");
  return (
    <span className="open-chats-anchor" ref={root}>
      <button
        ref={button}
        type="button"
        className={`icon-btn open-chats-button${open ? " is-on" : ""}`}
        aria-label={`Open chats, ${rows.length}${asking ? ", one needs you" : ""}`}
        title="Open chats"
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => {
          setAt(button.current?.getBoundingClientRect() ?? null);
          setOpen(!open);
        }}
      >
        <IconChat size={16} />
        <span className="open-chats-count">{rows.length}</span>
        {asking ? <span className="session-asking-dot" aria-hidden="true" /> : null}
      </button>
      {render && at ? <OpenChatsMenu rows={rows} label="Open chats" at={at} align="left" opener={button} onOpen={onOpen} close={close} leaving={leaving} /> : null}
    </span>
  );
}
