// The head of the pane beside the chat: the app's own tab strip (session-tabs.css, the same tab, mark, ✕ and
// gliding underline), one tab per chat open in the pane, then + and the list of every side chat. What the tabs
// are is side-tabs.ts; this draws them. Keys follow TabStrip: ←/→ and Home/End walk, Enter or Space shows, and
// Delete, Backspace or a middle click closes (the chat itself goes on).
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { SideChatSummary } from "../../shared/protocol.js";
import { sideChatReadout } from "../context-panel.js";
import { harnessColor } from "../harness-colors.js";
import { useDismiss, useLeave } from "../hooks.js";
import { IconChat, IconChevronDown, IconPlus, IconSearch, IconX } from "../icons.js";
import { useMenuKeys } from "../menu-focus.js";
import { plainTitle } from "../plain-title.js";
import { PICK_KEY, sideKey, type BesideChat, type PaneTab } from "../side-tabs.js";
import { ContextStatus } from "./ContextRows.js";
import { SlidingIndicator } from "./SlidingIndicator.js";
import { TabMenu, tabAnchor, type SidebarAction } from "./TabMenu.js";
import { WorkingRing } from "./WorkingRing.js";

/** Waiting on the person: the amber dot. A run in progress is only work. */
const asks = (side: SideChatSummary): boolean => side.status === "needs_attention";

/** A tab's leading mark, in the one slot TabStrip gives it. */
function Mark({ tab, harness }: { tab: PaneTab; harness: string }) {
  if (tab.harnessId === null) return <IconSearch size={13} />;
  if (tab.state === "asking") return <span className="session-asking-dot" role="img" aria-label="Needs you" />;
  if (tab.state === "working") return <WorkingRing harnessId={tab.harnessId} colored />;
  if (tab.state === "failed") return <ContextStatus tone="failed">{null}</ContextStatus>;
  return <span className="harness-dot" role="img" aria-label={harness} />;
}

type SidebarActionFor = (chat: BesideChat) => SidebarAction | undefined;

function Tabs({ sidebarAction, tabs, shown, harnessName, onShow, onClose }: {
  sidebarAction: SidebarActionFor;
  tabs: PaneTab[];
  shown: string | null;
  harnessName: (id: string) => string;
  onShow: (key: string) => void;
  onClose: (key: string) => void;
}) {
  const [menu, setMenu] = useState<ReturnType<typeof tabAnchor> | null>(null);
  const target = tabs.find((tab) => tab.key === menu?.key);
  const action = target?.chat && sidebarAction(target.chat);
  const strip = useRef<HTMLDivElement>(null);
  const onKey = (e: React.KeyboardEvent<HTMLDivElement>, i: number) => {
    // The ✕ is a button of its own: its Enter and Space are not the tab's.
    if (e.target !== e.currentTarget) return;
    const last = tabs.length - 1;
    const key = tabs[i]?.key;
    if (!key) return;
    const focus = (j: number) => strip.current?.querySelectorAll<HTMLElement>('[role="tab"]')[j]?.focus();
    if (e.key === "ArrowRight") focus(i === last ? 0 : i + 1);
    else if (e.key === "ArrowLeft") focus(i === 0 ? last : i - 1);
    else if (e.key === "Home") focus(0);
    else if (e.key === "End") focus(last);
    else if (e.key === "Enter" || e.key === " ") onShow(key);
    else if (e.key === "Delete" || e.key === "Backspace") {
      focus(i === last ? i - 1 : i + 1);
      onClose(key);
    } else return;
    e.preventDefault();
  };
  const active = tabs.findIndex((tab) => tab.key === shown);
  // Keep the shown tab in view when the strip overflows, also once the pane is dragged narrower (observing tells at once).
  useEffect(() => {
    if (!strip.current) return;
    const observer = new ResizeObserver(() => strip.current?.querySelector<HTMLElement>('[role="tab"][aria-selected="true"]')?.scrollIntoView({ block: "nearest", inline: "nearest" }));
    observer.observe(strip.current);
    return () => observer.disconnect();
  }, [active, tabs.length]);
  return (
    <div className="tab-list" role="tablist" aria-label="Chats beside" ref={strip}>
      {tabs.map((tab, i) => {
        const harness = tab.harnessId === null ? "" : harnessName(tab.harnessId);
        return (
          <div
            key={tab.key}
            role="tab"
            aria-selected={i === active}
            aria-label={tab.word ? `${tab.label} · ${tab.word}` : tab.label}
            tabIndex={i === Math.max(0, active) ? 0 : -1}
            className={`session-tab${i === active ? " is-active" : ""}`}
            style={tab.harnessId === null ? undefined : harnessColor(tab.harnessId)}
            title={harness ? `${tab.label} · ${harness}` : tab.label}
            onClick={() => onShow(tab.key)}
            onContextMenu={(event) => {
              if (tab.chat && sidebarAction(tab.chat)) setMenu(tabAnchor(event, tab.key));
            }}
            onMouseDown={(e) => {
              // Middle-click closes; stop the browser's autoscroll from starting.
              if (e.button === 1) e.preventDefault();
            }}
            onAuxClick={(e) => {
              if (e.button === 1) onClose(tab.key);
            }}
            onKeyDown={(e) => onKey(e, i)}
          >
            <span className="session-tab-mark"><Mark tab={tab} harness={harness} /></span>
            <span className="session-tab-title">{tab.label}</span>
            <button type="button" className="session-tab-close" aria-label={`Close ${tab.label}`} title={tab.key === PICK_KEY ? undefined : "Close the tab; the chat goes on"} tabIndex={-1} onClick={(e) => { e.stopPropagation(); onClose(tab.key); }}>
              <IconX size={12} />
            </button>
          </div>
        );
      })}
      {menu && target && action ? <TabMenu anchor={menu} title={target.label} close={() => setMenu(null)} sidebar={action} /> : null}
      <SlidingIndicator target={strip} active={active} of=".session-tab" className="tab-active-line" />
    </div>
  );
}

/** One button of the strip with its menu hung under it. */
function StripMenu({ label, name, icon, waiting = false, className = "", children }: {
  /** The button's accessible name; the menu's is `name`. */
  label: string;
  name: string;
  icon: React.ReactNode;
  waiting?: boolean;
  className?: string;
  /** The menu's rows, given what closes it and returns the focus. */
  children: (close: () => void) => React.ReactNode;
}) {
  const root = useRef<HTMLSpanElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  const list = useRef<HTMLUListElement>(null);
  const [open, setOpen] = useState(false);
  const close = () => setOpen(false);
  const menu = useLeave(open);
  useDismiss(root, open, close);
  const keys = useMenuKeys(list, { open, close, opener: button });
  // It opens to the right of its button, unless the window ends first: with a few tabs the + stands near that edge.
  const [flip, setFlip] = useState(false);
  useLayoutEffect(() => {
    if (open && root.current && list.current) setFlip(root.current.getBoundingClientRect().left + list.current.offsetWidth > window.innerWidth - 8);
  }, [open]);
  return (
    <span className="side-menu" ref={root}>
      <button ref={button} type="button" className="icon-btn" aria-label={label} title={name} aria-haspopup="menu" aria-expanded={open} onClick={() => setOpen(!open)}>
        {icon}
        {waiting ? <span className="session-asking-dot side-menu-dot" aria-hidden="true" /> : null}
      </button>
      {menu.render ? (
        <ul ref={list} className={`menu-list ${className}${flip ? " is-flipped" : ""}${menu.leaving ? " is-leaving" : ""}`} role="menu" aria-label={name} onKeyDown={keys.onKeyDown}>
          {children(() => { keys.leave(); close(); })}
        </ul>
      ) : null}
    </span>
  );
}

export function SideTabs({ sidebarAction, tabs, shown, sides, harnessName, onShow, onClose, onOpenSide, onNewSideChat, noSideChat, onNewChat, onPick, onClosePane }: {
  tabs: PaneTab[];
  sidebarAction: SidebarActionFor;
  /** The tab on show, or the one being opened. */
  shown: string | null;
  /** Every side chat of the main chat, open here or not. */
  sides: SideChatSummary[];
  harnessName: (id: string) => string;
  onShow: (key: string) => void;
  onClose: (key: string) => void;
  onOpenSide: (id: string) => void;
  onNewSideChat: () => void;
  /** Why the main chat can have no side chat now; null when it can. */
  noSideChat: string | null;
  /** Start a chat of its own beside this one; null when no project is open for it. */
  onNewChat: (() => void) | null;
  onPick: () => void;
  onClosePane: () => void;
}) {
  const waiting = sides.some((side) => sideKey(side.id) !== shown && asks(side));
  return (
    <header className="side-strip">
      <Tabs sidebarAction={sidebarAction} tabs={tabs} shown={shown} harnessName={harnessName} onShow={onShow} onClose={onClose} />
      <StripMenu label="Open another chat here" name="Open another chat here" icon={<IconPlus size={14} />}>
        {(close) => (
          <>
            <li role="none">
              <button type="button" role="menuitem" disabled={noSideChat !== null} title={noSideChat ?? "Ask beside the main chat, with its context"} onClick={() => { close(); onNewSideChat(); }}>
                <IconChat size={14} /> New side chat
              </button>
            </li>
            <li role="none">
              <button type="button" role="menuitem" disabled={onNewChat === null} title={onNewChat === null ? "Open a project first" : "A chat of its own in the same project"} onClick={() => { close(); onNewChat?.(); }}>
                <IconPlus size={14} /> New chat
              </button>
            </li>
            <li role="none">
              <button type="button" role="menuitem" onClick={() => { close(); onPick(); }}>
                <IconSearch size={14} /> Open a chat…
              </button>
            </li>
          </>
        )}
      </StripMenu>
      {sides.length > 0 ? (
        <StripMenu label={waiting ? "All side chats, one needs you" : "All side chats"} name="All side chats" icon={<IconChevronDown size={14} />} waiting={waiting} className="side-chats-menu">
          {(close) => sides.map((side) => {
            const readout = sideChatReadout(side.status);
            const here = sideKey(side.id) === shown;
            return (
              <li key={side.id} role="none">
                <button type="button" role="menuitem" className={here ? "is-current" : undefined} aria-current={here ? "true" : undefined} onClick={() => { close(); onOpenSide(side.id); }}>
                  <span className="session-tab-title">{plainTitle(side.title || "Side chat")}</span>
                  <ContextStatus tone={readout.tone}>{side.interrupted ? "Stopped" : readout.word}</ContextStatus>
                </button>
              </li>
            );
          })}
        </StripMenu>
      ) : null}
      <button type="button" className="icon-btn side-close" aria-label="Close the chat beside" title="Close the chat beside" onClick={onClosePane}>
        <IconX size={15} />
      </button>
    </header>
  );
}
