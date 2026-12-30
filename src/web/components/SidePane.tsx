// A chat beside the main one (T3 Code's split view): to watch two runs at
// once, or set two harnesses the same task. It has its own stream (the URL
// still names the main chat), its conversation, and its composer: send,
// steer, stop, answer, model and thinking, handoff. What branches a chat
// (Fork, Undo, Edit or Retry where the harness cannot replace a prompt in
// place) is the main pane's: Make main swaps the two. Empty, it lists the
// sessions to pick one from.
// A side chat of the main chat (`/btw`, Ask about this turn, the rail's rows)
// opens as one tab among its siblings: the header's strip lists every one open
// in this pane, and a tab's close only hides it, since the side chat itself
// goes on (Discard is what ends one).
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { plainTitle } from "../plain-title.js";
import type { ChatSnapshot, HarnessStatus, Bootstrap, ProjectSession, SessionsOverview, SideChatSummary, SideThreadResult, UsageLimits } from "../../shared/protocol.js";
import { api, errorText } from "../api.js";
import { projectScoped } from "../harness-policy.js";
import { chatActions } from "../chat-actions.js";
import { sideChatReadout } from "../context-panel.js";
import { closeSideTab, openSideTab, sideTabsOf } from "../side-tabs.js";
import { sideQuote } from "../side-quote.js";
import { addToDraft } from "../draft-bus.js";
import { useDismiss, useLeave } from "../hooks.js";
import { useMenuKeys } from "../menu-focus.js";
import { StatusWord } from "./StatusWord.js";
import { STATUS_LABEL, useChatStream } from "../chat-stream.js";
import type { ChatState } from "../chat-state.js";
import { harnessColor } from "../harness-colors.js";
import { IconChevronDown, IconPlus, IconSearch, IconSwap, IconX, Spinner } from "../icons.js";
import { sentAttachments } from "../images.js";
import { isWorking } from "../session-groups.js";
import { ago, buildTurns, hasConversation } from "../turns.js";
import type { DictationProps } from "./Dictation.js";
import { Composer } from "./Composer.js";
import { Conversation } from "./Conversation.js";
import type { OpenContinuedChat } from "./HandoffDialog.js";
import { Dot, dotted } from "./Dot.js";
import { ConfirmButton } from "./ConfirmButton.js";
import { LineageChip } from "./LineageChip.js";
import { ContextStatus } from "./ContextRows.js";
import { SlidingIndicator } from "./SlidingIndicator.js";

/** Sessions the picker lists at first; a search reaches the rest. */
const PICKS = 30;

/**
 * The side chats open as tabs, by the parent's native session, for the page's life: the pane unmounts when it
 * closes, so its own state would forget them. Never stored: a reload starts with the one chat the URL reopens.
 */
const sideTabs = new Map<string, readonly string[]>();
/** Waiting on the person: the amber dot. A run in progress is only work. */
const asks = (side: SideChatSummary): boolean => side.status === "needs_attention";
/** What the read-only word stands for, on hover. */
const readOnlyNote = (side: Pick<SideChatSummary, "readOnly">): string =>
  side.readOnly ? "This harness enforces read-only: the side chat has no writing or running tools." : "Read-only is requested in the prompt, but this harness can still offer write or command tools.";

function Picker({
  overview,
  harnesses,
  taken,
  onPick,
}: {
  overview: SessionsOverview;
  harnesses: HarnessStatus[];
  /** The main chat's session: it is already on screen. */
  taken: { chatId: string | null; sessionId: string | null };
  onPick: (s: ProjectSession) => void;
}) {
  const [query, setQuery] = useState("");
  const name = (id: string) => harnesses.find((h) => h.id === id)?.displayName ?? id;
  const project = (id: string) => overview.workspaces.find((w) => w.id === id)?.name ?? "";
  const list = useMemo(() => {
    const q = query.trim().toLowerCase();
    const live = (s: ProjectSession) => (s.liveChatId ? (isWorking(s.status ?? "idle") ? 0 : 1) : 2);
    return overview.sessions
      .filter((s) => projectScoped(harnesses, s.harnessId) && !s.archived && (!q || `${s.title} ${name(s.harnessId)} ${project(s.workspaceId)}`.toLowerCase().includes(q)))
      .sort((a, b) => live(a) - live(b) || (b.updatedAt ?? "").localeCompare(a.updatedAt ?? ""))
      .slice(0, q ? 80 : PICKS);
  }, [overview, query]);
  return (
    <div className="side-picker">
      <h2>Open a chat beside</h2>
      <p className="muted">Watch two runs at once, or give two harnesses the same task.</p>
      <label className="side-picker-search">
        <IconSearch size={14} />
        <input type="search" autoFocus aria-label="Find a chat to open beside" placeholder="Find a chat…" value={query} onChange={(e) => setQuery(e.target.value)} />
      </label>
      <ul className="side-picker-list" aria-label="Chats">
        {list.map((s) => {
          const here = (taken.sessionId !== null && s.id === taken.sessionId) || (s.liveChatId !== undefined && s.liveChatId === taken.chatId);
          return (
            <li key={s.id} style={harnessColor(s.harnessId)}>
              <button type="button" disabled={here} title={here ? "Already open on the left" : undefined} onClick={() => onPick(s)}>
                <span className={`side-pick-dot${s.liveChatId ? (isWorking(s.status ?? "idle") ? " is-busy" : " is-live") : ""}`} aria-hidden="true" />
                <span className="side-pick-title">{s.title || "New chat"}</span>
                <span className="side-pick-meta">
                  <span className="badge badge-harness">{name(s.harnessId)}</span>
                  {dotted([project(s.workspaceId), s.updatedAt ? ago(Date.parse(s.updatedAt)) : null])}
                </span>
              </button>
            </li>
          );
        })}
        {list.length === 0 ? <li className="side-picker-none muted">No chat matches</li> : null}
      </ul>
    </div>
  );
}

/**
 * The tabs of the side pane's header: one per side chat of the main chat open in this pane, in the order
 * they were opened. A tab is the app's own session tab in miniature (session-tabs.css): mark slot, title and ✕,
 * the same accent underline gliding to the shown one; its mark is the state dot of the rail's row. The strip
 * scrolls sideways inside itself; the buttons beside it never move. Keys follow the app's tab strip: ←/→ and
 * Home/End walk, Enter or Space shows, and Delete or Backspace closes (the side chat itself goes on).
 */
function SideTabStrip({ tabs, shown, onShow, onClose }: {
  tabs: SideChatSummary[];
  /** The side chat on show, or the one being opened. */
  shown: string | null;
  onShow: (id: string) => void;
  onClose: (id: string) => void;
}) {
  const strip = useRef<HTMLDivElement>(null);
  const onKey = (e: React.KeyboardEvent<HTMLDivElement>, i: number) => {
    // The ✕ is a button of its own: its Enter and Space are not the tab's.
    if (e.target !== e.currentTarget) return;
    const last = tabs.length - 1;
    const id = tabs[i]?.id;
    if (!id) return;
    const focus = (j: number) => strip.current?.querySelectorAll<HTMLElement>('[role="tab"]')[j]?.focus();
    if (e.key === "ArrowRight") focus(i === last ? 0 : i + 1);
    else if (e.key === "ArrowLeft") focus(i === 0 ? last : i - 1);
    else if (e.key === "Home") focus(0);
    else if (e.key === "End") focus(last);
    else if (e.key === "Enter" || e.key === " ") onShow(id);
    else if (e.key === "Delete" || e.key === "Backspace") {
      focus(i === last ? i - 1 : i + 1);
      onClose(id);
    } else return;
    e.preventDefault();
  };
  const active = tabs.findIndex((tab) => tab.id === shown);
  // Keep the shown tab in view when the strip overflows, also once the pane is dragged narrower (observing tells at once).
  useEffect(() => {
    if (!strip.current) return;
    const observer = new ResizeObserver(() => strip.current?.querySelector<HTMLElement>('[role="tab"][aria-selected="true"]')?.scrollIntoView({ block: "nearest", inline: "nearest" }));
    observer.observe(strip.current);
    return () => observer.disconnect();
  }, [active, tabs.length]);
  return (
    <div className="side-tab-list" role="tablist" aria-label="Side chats" ref={strip}>
      {tabs.map((tab, i) => {
        const readout = sideChatReadout(tab.status);
        const label = plainTitle(tab.title || "Side chat");
        return (
          <div
            key={tab.id}
            role="tab"
            aria-selected={i === active}
            aria-label={`${label} · ${readout.word}`}
            tabIndex={i === Math.max(0, active) ? 0 : -1}
            className={`side-tab${i === active ? " is-active" : ""}`}
            title={label}
            onClick={() => onShow(tab.id)}
            onKeyDown={(e) => onKey(e, i)}
          >
            <span className="session-tab-mark"><ContextStatus tone={readout.tone}>{null}</ContextStatus></span>
            <span className="session-tab-title">{label}</span>
            <button type="button" className="session-tab-close" aria-label={`Close ${label}`} title="Close the tab; the side chat goes on" tabIndex={-1} onClick={(e) => { e.stopPropagation(); onClose(tab.id); }}>
              <IconX size={12} />
            </button>
          </div>
        );
      })}
      <SlidingIndicator target={strip} active={active} of=".side-tab" className="tab-active-line" />
    </div>
  );
}

/** The strip's chevron and its menu: every side chat of the main chat with its state, the shown one marked. */
function AllSideChats({ sides, shown, onOpen }: { sides: SideChatSummary[]; shown: string | null; onOpen: (id: string) => void }) {
  const root = useRef<HTMLSpanElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  const list = useRef<HTMLUListElement>(null);
  const [open, setOpen] = useState(false);
  const close = () => setOpen(false);
  const menu = useLeave(open);
  useDismiss(root, open, close);
  const keys = useMenuKeys(list, { open, close, opener: button });
  const waiting = sides.some((side) => side.id !== shown && asks(side));
  return (
    <span className="side-all" ref={root}>
      <button ref={button} type="button" className="icon-btn" aria-label={waiting ? "All side chats, one needs you" : "All side chats"} title="All side chats" aria-haspopup="menu" aria-expanded={open} onClick={() => setOpen(!open)}>
        <IconChevronDown size={14} />
        {waiting ? <span className="session-asking-dot side-all-dot" aria-hidden="true" /> : null}
      </button>
      {menu.render ? (
        <ul ref={list} className={`menu-list side-chats-menu${menu.leaving ? " is-leaving" : ""}`} role="menu" aria-label="All side chats" onKeyDown={keys.onKeyDown}>
          {sides.map((side) => {
            const readout = sideChatReadout(side.status);
            return (
              <li key={side.id} role="none">
                <button type="button" role="menuitem" className={side.id === shown ? "is-current" : undefined} aria-current={side.id === shown ? "true" : undefined} onClick={() => { keys.leave(); close(); onOpen(side.id); }}>
                  <span className="session-tab-title">{plainTitle(side.title || "Side chat")}</span>
                  <ContextStatus tone={readout.tone}>{side.interrupted ? "Stopped" : readout.word}</ContextStatus>
                </button>
              </li>
            );
          })}
        </ul>
      ) : null}
    </span>
  );
}

export function SidePane({
  initial,
  generation,
  overview,
  harnesses,
  maxChars,
  limits,
  followupMode,
  main,
  draftRef,
  openSnapshot,
  onMakeMain,
  onOpenChat,
  openContinued,
  onBringBack,
  onClose,
  onSignedOut,
  onNewSideChat,
  motion = "",
  resizer = null,
  voice,
}: {
  /** A chat to show at once (Open beside); none: the picker. */
  initial: ChatSnapshot | null;
  /** Bumped each time `initial` is handed over again; with a null `initial` it returns the pane to its picker. */
  generation: number;
  overview: SessionsOverview;
  harnesses: HarnessStatus[];
  maxChars: number;
  limits: UsageLimits | null;
  followupMode?: Bootstrap["ui"]["followupMode"];
  main: { chatId: string | null; sessionId: string | null; snapshot: ChatSnapshot | null };
  /** Register the still-mounted side editor's bounded draft save handler. */
  draftRef: { current: (() => void) | null };
  /** A session's chat, live or resumed (App's fetchSession). */
  openSnapshot: (s: ProjectSession) => Promise<ChatSnapshot>;
  /** Swap: this chat to the main pane (and the main one here). */
  onMakeMain: (chat: ChatState) => void;
  /** Show another chat by id: a delegated child's parent, from its header's chip. */
  onOpenChat: (chatId: string) => void;
  /** Continue this pane's chat on a linked computer and show its proxy here. */
  openContinued?: OpenContinuedChat;
  /** Fetch a continued-on chat's work back as one ref (its notice row's Bring back). */
  onBringBack?: (chatId: string) => void;
  onClose: () => void;
  onSignedOut: () => void;
  /** Ask a new side question, with the form that picks who answers. */
  onNewSideChat: () => void;
  /** The outer slot's usePane classes; the face inside never scales its text. */
  motion?: string;
  /** The handle on the pane's inner edge (App's PaneResizer). */
  resizer?: React.ReactNode;
  voice?: DictationProps;
}) {
  const { chat, setChat, conn } = useChatStream({ onSignedOut, hash: false });
  const [opening, setOpening] = useState<ProjectSession | null>(null);
  const [error, setError] = useState<string | null>(null);
  // A slow earlier pick must not replace the chat the user picked next.
  const picking = useRef(0);
  const parentKey = main.sessionId ?? "";
  const [, redrawTabs] = useState(0);
  // Read each time, never captured: a tab closed and its neighbour shown are two writes in one event.
  const openTabs = () => sideTabs.get(parentKey) ?? [];
  const keepTabs = (ids: readonly string[]) => {
    sideTabs.set(parentKey, ids);
    redrawTabs((n) => n + 1);
  };
  /** The main chat whose side chat this pane was handed: once another one is on the left, its tabs are not this chat's. */
  const [sideOwner, setSideOwner] = useState<string | null>(null);
  /** The side chat being opened: its tab is lit at once, and nothing typed meanwhile can reach the one before it. */
  const [turningTo, setTurningTo] = useState<string | null>(null);
  /** The parent's side chats, as its snapshot carries them (kept live by its events). */
  const sides: SideChatSummary[] = main.snapshot?.sideChats ?? [];
  useEffect(() => {
    picking.current += 1;
    setOpening(null);
    setTurningTo(null);
    setChat(initial);
  }, [initial, generation]);
  // A side chat handed to the pane (a new question, the rail's row, a bare /btw) becomes a tab.
  useLayoutEffect(() => {
    if (!chat?.side) return;
    keepTabs(openSideTab(openTabs(), chat.side.id));
    setSideOwner(parentKey);
  }, [chat?.side?.id, generation]);
  const ownSide = chat?.side && sideOwner === parentKey ? chat.side : null;
  useEffect(() => () => void (picking.current += 1), []);

  const pick = async (s: ProjectSession) => {
    const seq = ++picking.current;
    setOpening(s);
    setError(null);
    try {
      const snapshot = await openSnapshot(s);
      if (seq === picking.current) setChat(snapshot);
    } catch (e) {
      if (seq === picking.current) setError(errorText(e));
    } finally {
      if (seq === picking.current) setOpening(null);
    }
  };
  const clear = () => {
    picking.current += 1;
    setOpening(null);
    setChat(null);
  };

  const fail = (e: unknown) => setError(errorText(e));
  const actions = chat ? chatActions(chat, setChat, { fail, onReplaced: (next) => setChat(next), onSideOpened: (next) => setChat(next) }) : null;
  const tabs = ownSide ? sideTabsOf(sides, ownSide, openTabs()) : [];
  /** Show one of the parent's side chats: its own route attaches to a live chat or resumes it. The tab chosen last wins. */
  const showSide = async (id: string) => {
    const seq = ++picking.current;
    setError(null);
    keepTabs(openSideTab(openTabs(), id));
    if (id === chat?.side?.id) return setTurningTo(null);
    setTurningTo(id);
    try {
      const result = await api<SideThreadResult>(`/api/chats/${main.chatId}/side`, { body: { sideId: id } });
      if (seq === picking.current) setChat(result.snapshot);
    } catch (e) {
      if (seq !== picking.current) return;
      fail(e);
      // Its tab may have been the one just closed: the chat still on show keeps one.
      if (chat?.side) keepTabs(openSideTab(openTabs(), chat.side.id));
    } finally {
      if (seq === picking.current) setTurningTo(null);
    }
  };
  /** Close a tab: the side chat goes on. The shown one gives way to its neighbour, the last one to the pane's end. */
  const closeTab = (id: string) => {
    const { ids, show } = closeSideTab(tabs.map((tab) => tab.id), id);
    keepTabs(ids);
    if (id !== (turningTo ?? ownSide?.id)) return;
    if (show) void showSide(show);
    else onClose();
  };
  /** Discard this side chat: its record and native session stay hidden, and its tab goes. */
  const discardSide = async () => {
    if (!chat?.side) return;
    try {
      // The side chat names itself: its own chat id is the one this pane has.
      await api(`/api/chats/${chat.chatId}/side`, { method: "DELETE" });
      if (ownSide) closeTab(ownSide.id);
      else clear();
    } catch (e) {
      fail(e);
    }
  };
  const quote = useMemo(() => (chat && ownSide ? sideQuote({ ...ownSide, interrupted: sides.find((side) => side.id === ownSide.id)?.interrupted }, buildTurns(chat.items, chat.status, chat.runStartedAt)) : null), [chat, ownSide, sides]);

  const harness = chat ? harnesses.find((h) => h.id === chat.harnessId) : undefined;
  const hasTurns = chat ? hasConversation(chat.items) : false;
  // In place (Hermes, Pi and omp through /rewind-to): Edit and Retry work here. Otherwise the main pane branches.
  const inPlace = chat?.capabilities.supportsRewind ?? false;
  const rewind = async (through: number, images: Awaited<ReturnType<typeof sentAttachments>>, text: string): Promise<boolean> => {
    if (!chat) return false;
    try {
      await api(`/api/chats/${chat.chatId}/rewind`, { body: { turn: through, text, ...(images.length > 0 ? { images } : {}) } });
      return true;
    } catch (e) {
      fail(e);
      return false;
    }
  };

  return (
    <div className={`side-pane-slot${motion}`}>
    <section className="side-pane" data-pane="side" aria-label="Chat beside">
      {resizer}
      {chat && ownSide ? (
        <>
          <header className="side-head is-tabs">
            <SideTabStrip tabs={tabs} shown={turningTo ?? ownSide.id} onShow={(id) => void showSide(id)} onClose={closeTab} />
            <button type="button" className="icon-btn" aria-label="New side chat" title="New side chat" onClick={onNewSideChat}>
              <IconPlus size={14} />
            </button>
            <AllSideChats sides={sides} shown={turningTo ?? ownSide.id} onOpen={(id) => void showSide(id)} />
            <button type="button" className="icon-btn side-close" aria-label="Close the chat beside" onClick={onClose}>
              <IconX size={15} />
            </button>
          </header>
          <div className="side-sub">
            {/* The tab shows both already: these are for a reader that is inside the chat, not on its tab. */}
            <h2 className="visually-hidden">{plainTitle(chat.title || "Side chat")}</h2>
            <span className="visually-hidden" data-testid="side-status">{STATUS_LABEL[chat.status] ?? chat.status}</span>
            <span className="badge badge-harness" style={harnessColor(chat.harnessId)}>{harness?.displayName ?? chat.harnessId}</span>
            <span className="side-sub-facts" title={readOnlyNote(ownSide)}>
              {dotted([ownSide.readOnly ? "Read-only" : "Prompt-only", ownSide.contextMode, conn !== "connected" && conn !== "connecting" ? conn : null])}
            </span>
            <span className="side-sub-actions">
              <button type="button" className="btn btn-small" disabled={quote === null} title={quote === null ? "It has no finished answer to add yet" : "Quote its answer in this chat's message; nothing is sent"} onClick={() => quote && addToDraft(quote)}>
                Add to chat
              </button>
              <button type="button" className="icon-btn" aria-label="Make main" title="Swap: this chat on the left, the left one here" onClick={() => onMakeMain(chat)}>
                <IconSwap size={14} />
              </button>
              <ConfirmButton label="Discard" confirmLabel="Discard" danger className="btn btn-small btn-ghost" onConfirm={() => void discardSide()} />
            </span>
          </div>
        </>
      ) : (
      <header className="side-head">
        {chat ? (
          <div className="side-title">
            <h2 title={plainTitle(chat.title || "New chat")}>{plainTitle(chat.title || "New chat")}</h2>
            <div className="chat-sub">
              <span className="badge badge-harness" style={harnessColor(chat.harnessId)}>
                {harness?.displayName ?? chat.harnessId}
              </span>
              <span className={`status status-${chat.status}`} data-testid="side-status">
                <StatusWord text={STATUS_LABEL[chat.status] ?? chat.status} />
              </span>
              {chat.side ? <span className="badge badge-side" title={readOnlyNote(chat.side)}>Side chat · {chat.side.contextMode} · {chat.side.readOnly ? "Read-only" : "Prompt-only"}</span> : null}
              {chat.lineage ? <LineageChip lineage={chat.lineage} onOpen={onOpenChat} /> : null}
              {conn !== "connected" && conn !== "connecting" ? <span className="muted">
                  <Dot />
                  {conn}
                </span> : null}
              <span className="chat-path">{chat.workspace.name}</span>
            </div>
          </div>
        ) : (
          <div className="side-title">
            <h2>Beside</h2>
          </div>
        )}
        {chat?.side ? <ConfirmButton label="Discard" confirmLabel="Discard" danger className="btn btn-small btn-ghost" onConfirm={() => void discardSide()} /> : null}
        {chat ? (
          <button type="button" className="btn btn-small btn-ghost" onClick={() => onMakeMain(chat)} title="Swap: this chat on the left, the left one here">
            <IconSwap size={14} /> Make main
          </button>
        ) : null}
        {chat ? (
          <button type="button" className="icon-btn" aria-label="Pick another chat beside" title="Pick another chat" onClick={clear}>
            <IconSearch size={15} />
          </button>
        ) : null}
        <button type="button" className="icon-btn" aria-label="Close the chat beside" onClick={onClose}>
          <IconX size={15} />
        </button>
      </header>
      )}
      {error ? (
        <div className="banner banner-error" role="alert">
          <span>{error}</span>
          <button type="button" className="icon-btn" aria-label="Dismiss" onClick={() => setError(null)}>
            ✕
          </button>
        </div>
      ) : null}
      <div className="side-body" inert={turningTo !== null || undefined}>
        {opening ? (
          <p className="side-opening muted">
            <Spinner size={13} /> Opening {opening.title || "the chat"}…
          </p>
        ) : !chat ? (
          <Picker overview={overview} harnesses={harnesses} taken={main} onPick={(s) => void pick(s)} />
        ) : (
          <>
            {hasTurns ? (
              <Conversation
                chatId={chat.chatId}
                items={chat.items}
                status={chat.status}
                runStartedAt={chat.runStartedAt}
                side={chat.side}
                parentTitle={ownSide && main.snapshot?.title ? plainTitle(main.snapshot.title) : null}
                workspace={chat.workspace.path}
                canFork={false}
                onFork={() => undefined}
                models={chat.config.models}
                checkpoints={[]}
                onRestore={() => undefined}
                onSend={(text) => void actions?.send(text, "normal")}
                asking={chat.pending.length > 0}
                dock={actions !== null}
                pane="side"
                onOpenChat={onOpenChat}
                onBringBack={onBringBack}
                promptActions={{
                  inPlace,
                  retry: (through, item) => {
                    if (!inPlace) return onMakeMain(chat);
                    void (item.images?.length ? sentAttachments(item.images) : Promise.resolve([])).then((images) => rewind(through, images, item.text));
                  },
                  edit: async (through, item, text) => {
                    if (!inPlace) {
                      onMakeMain(chat);
                      return false;
                    }
                    return rewind(through, item.images?.length ? await sentAttachments(item.images) : [], text);
                  },
                }}
              />
            ) : (
              <div className="side-empty">
                <p className="muted">What should {harness?.displayName ?? "the agent"} do here?</p>
              </div>
            )}
            {actions ? (
              <Composer
                {...voice}
                key={chat.chatId}
                draftTransfer={draftRef}
                side
                chat={chat}
                harnesses={harnesses}
                maxChars={maxChars}
                onSend={actions.send}
                onRefreshModels={actions.refreshModels}
                onStop={actions.stop}
                onAnswer={actions.answer}
                onConfig={actions.configure}
                onConfigError={fail}
                onHandoff={actions.handoff}
                openContinued={openContinued}
                limits={limits}
                followupMode={followupMode}
              />
            ) : null}
          </>
        )}
      </div>
    </section>
    </div>
  );
}
