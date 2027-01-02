// The other half of the window: a chat beside the main one (T3 Code's split view), to watch two runs at once,
// set two harnesses the same task, or ask a side question. It has its own stream (the URL still names the main
// chat), its conversation, and its composer: send, steer, stop, answer, model and thinking, handoff. What branches
// a chat (Fork, Undo, Edit or Retry where the harness cannot replace a prompt in place) is the main pane's: Make
// main swaps the two.
// Its head is the app's own tab strip (SideTabs.tsx): the side chats of the main chat (`/btw`, Ask about this turn,
// the rail's rows) that are open here, then the ordinary chats opened beside. A tab's close only hides it, since
// the chat itself goes on (Discard is what ends a side chat). A picker tab lists the sessions to open one from.
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { plainTitle } from "../plain-title.js";
import type { ChatSnapshot, HarnessStatus, Bootstrap, ProjectSession, SessionsOverview, SideChatSummary, SideThreadResult, UsageLimits } from "../../shared/protocol.js";
import { api, errorText } from "../api.js";
import { projectScoped } from "../harness-policy.js";
import { chatActions } from "../chat-actions.js";
import { PICK_KEY, besideSession, chatKey, closeSideTab, openSideTab, paneTabs, rememberBeside, sideKey, sideTabsOf, type BesideChat } from "../side-tabs.js";
import { sideQuote } from "../side-quote.js";
import { addToDraft } from "../draft-bus.js";
import { STATUS_LABEL, useChatStream } from "../chat-stream.js";
import type { ChatState } from "../chat-state.js";
import { harnessColor } from "../harness-colors.js";
import { IconSearch, IconSwap, Spinner } from "../icons.js";
import { sentAttachments } from "../images.js";
import { isWorking } from "../session-groups.js";
import { ago, buildTurns, hasConversation } from "../turns.js";
import type { DictationProps } from "./Dictation.js";
import { Composer } from "./Composer.js";
import { Conversation } from "./Conversation.js";
import type { OpenContinuedChat } from "./HandoffDialog.js";
import { dotted } from "./Dot.js";
import { ConfirmButton } from "./ConfirmButton.js";
import { LineageChip } from "./LineageChip.js";
import type { SidebarAction } from "./TabMenu.js";
import { SideTabs } from "./SideTabs.js";

/** Sessions the picker lists at first; a search reaches the rest. */
const PICKS = 30;

/**
 * The side chats open as tabs, by the parent's native session, for the page's life: the pane unmounts when it
 * closes, so its own state would forget them. Never stored: a reload starts with the one chat the URL reopens.
 */
const sideTabs = new Map<string, readonly string[]>();
/** The ordinary chats opened beside, whichever chat is on the left, and the tab last shown: kept as the side tabs are. */
let besideChats: readonly BesideChat[] = [];
let lastShown: string | null = null;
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

export function SidePane({
  initial,
  generation,
  overview,
  harnesses,
  maxChars,
  limits,
  followupMode,
  main,
  sidebarAction,
  draftRef,
  openSnapshot,
  onMakeMain,
  onOpenChat,
  openContinued,
  onBringBack,
  onClose,
  onSignedOut,
  onNewSideChat,
  onNewChat,
  onUnused,
  motion = "",
  resizer = null,
  voice,
}: {
  /** A chat to show at once (Open beside); none: the picker. */
  initial: ChatSnapshot | null;
  /** Bumped each time `initial` is handed over again; with a null `initial` it returns the pane to its picker. */
  generation: number;
  sidebarAction: (chat: BesideChat) => SidebarAction | undefined;
  overview: SessionsOverview;
  harnesses: HarnessStatus[];
  maxChars: number;
  limits: UsageLimits | null;
  followupMode?: Bootstrap["ui"]["followupMode"];
  main: { chatId: string | null; sessionId: string | null; harnessId: string | null; snapshot: ChatSnapshot | null };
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
  /** Start a chat of its own in the main one's project and harness; null when there is no project for it. */
  onNewChat: (() => Promise<ChatSnapshot>) | null;
  /** An ordinary chat's tab was closed: one where nothing was ever said is let go of. */
  onUnused: (chat: ChatState) => void;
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
  const pane = useRef<HTMLElement>(null);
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
  /** A side chat asked from a chat beside is that chat's, not the main one's. */
  const foreign = useRef<string | null>(null);
  // A side chat handed to the pane (a new question, the rail's row, a bare /btw) becomes a tab.
  useLayoutEffect(() => {
    if (!chat?.side || chat.side.id === foreign.current) return;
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
    setTurningTo(null);
    setChat(null);
  };

  const fail = (e: unknown) => setError(errorText(e));
  const actions = chat ? chatActions(chat, setChat, { fail, onReplaced: (next) => setChat(next), onSideOpened: (next) => {
    foreign.current = ownSide ? null : (next.side?.id ?? null);
    setChat(next);
  } }) : null;
  const tabs = paneTabs({
    sides: sideTabsOf(sides, ownSide, openTabs()),
    beside: besideChats,
    shown: chat && !ownSide ? chat : null,
    main,
    sessions: overview.sessions,
    picking: chat === null && turningTo === null,
  });
  const chatTab = chat === null ? PICK_KEY : ownSide ? sideKey(ownSide.id) : chatKey(chat.chatId);
  const shown = turningTo ?? chatTab;
  useEffect(() => {
    if (shown !== PICK_KEY) lastShown = shown;
  }, [shown]);
  // An ordinary chat on show keeps a tab; its own title and session id follow it.
  useEffect(() => {
    if (!chat || chat.side) return;
    const next = rememberBeside(besideChats, { chatId: chat.chatId, sessionId: chat.sessionId, title: chat.title, harnessId: chat.harnessId });
    if (next === besideChats) return;
    besideChats = next;
    redrawTabs((n) => n + 1);
  }, [chat?.chatId, chat?.sessionId, chat?.title, chat?.harnessId, chat?.side]);
  /** Bring a tab's chat to the pane: `open` attaches to it live or resumes it. The tab chosen last wins. */
  const turnTo = async (key: string, open: () => Promise<ChatSnapshot>) => {
    const seq = ++picking.current;
    setError(null);
    setOpening(null);
    if (chat !== null && key === chatTab) return setTurningTo(null);
    setTurningTo(key);
    try {
      const snapshot = await open();
      if (seq === picking.current) setChat(snapshot);
    } catch (e) {
      if (seq !== picking.current) return;
      fail(e);
      // Its tab may have been the one just closed: the chat still on show keeps one.
      if (ownSide) keepTabs(openSideTab(openTabs(), ownSide.id));
    } finally {
      if (seq === picking.current) setTurningTo(null);
    }
  };
  const showSide = (id: string) => {
    keepTabs(openSideTab(openTabs(), id));
    return turnTo(sideKey(id), async () => (await api<SideThreadResult>(`/api/chats/${main.chatId}/side`, { body: { sideId: id } })).snapshot);
  };
  const showTab = (key: string) => {
    if (key === PICK_KEY) return clear();
    const side = sides.find((side) => sideKey(side.id) === key);
    if (side) return void showSide(side.id);
    const open = besideChats.find((open) => chatKey(open.chatId) === key);
    if (!open) return void turnTo(key, () => api<ChatSnapshot>(`/api/chats/${key.slice(chatKey("").length)}`));
    const session = besideSession(open, overview.sessions);
    // A chat that has not been listed yet (nothing was said in it) is only reachable while it is live.
    void turnTo(key, () => (session ? openSnapshot(session) : api<ChatSnapshot>(`/api/chats/${open.chatId}`)));
  };
  /** Close a tab: its chat goes on. The shown one gives way to its neighbour, the last one to the pane's end. */
  const closeTab = (key: string) => {
    const { show } = closeSideTab(tabs.map((tab) => tab.key), key);
    keepTabs(openTabs().filter((id) => sideKey(id) !== key));
    besideChats = besideChats.filter((open) => chatKey(open.chatId) !== key);
    if (chat && !chat.side && chat.chatId !== main.chatId && chatKey(chat.chatId) === key) onUnused(chat);
    if (key !== shown) return;
    if (show) showTab(show);
    else onClose();
  };
  const handed = useRef(-1);
  const swapped = useRef(false);
  useEffect(() => {
    picking.current += 1;
    setOpening(null);
    setTurningTo(null);
    foreign.current = null;
    // Opened again with nothing named: the tab it was closed on, else the last one, else the picker (`tabs` still
    // holds what was there before this hand-over, the picker's own tab among it).
    const back = initial === null && (handed.current === -1 || handed.current === generation) ? tabs.filter((tab) => tab.key !== PICK_KEY) : [];
    handed.current = generation;
    swapped.current = true;
    const last = back.find((tab) => tab.key === lastShown) ?? back.at(-1);
    if (last) showTab(last.key);
    else setChat(initial);
  }, [initial, generation]);
  // The chat on show here was opened on the left as well: one chat, one place, so its tab here goes.
  useEffect(() => {
    // Make main hands over the other chat in the same commit, before `chat` has caught up with it.
    const swap = swapped.current;
    swapped.current = false;
    if (!swap && chat && chat.chatId === main.chatId) closeTab(chatTab);
  }, [main.chatId, generation]);
  const newChat = async () => {
    if (!onNewChat) return;
    const seq = ++picking.current;
    setError(null);
    setTurningTo(null);
    try {
      const snapshot = await onNewChat();
      if (seq !== picking.current) return onUnused(snapshot);
      setChat(snapshot);
    } catch (e) {
      if (seq === picking.current) fail(e);
    }
  };
  // A chat with nothing said in it yet is there to be written to.
  const blank = chat !== null && chat.items.length === 0;
  useEffect(() => {
    if (blank) pane.current?.querySelector<HTMLElement>(".composer-card .composer-input")?.focus();
  }, [blank, chat?.chatId]);
  /** Discard this side chat: its record and native session stay hidden, and its tab goes. */
  const discardSide = async () => {
    if (!chat?.side) return;
    try {
      // The side chat names itself: its own chat id is the one this pane has.
      await api(`/api/chats/${chat.chatId}/side`, { method: "DELETE" });
      closeTab(chatTab);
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
    <section ref={pane} className="side-pane" data-pane="side" aria-label="Chat beside">
      {resizer}
      <SideTabs
        sidebarAction={sidebarAction}
        tabs={tabs}
        shown={shown}
        sides={sides}
        harnessName={(id) => harnesses.find((h) => h.id === id)?.displayName ?? id}
        onShow={showTab}
        onClose={closeTab}
        onOpenSide={(id) => void showSide(id)}
        onNewSideChat={onNewSideChat}
        noSideChat={!main.snapshot || !hasConversation(main.snapshot.items) ? "Send a message in the main chat first" : main.snapshot.side ? "The main chat is a side chat itself" : null}
        onNewChat={onNewChat ? () => void newChat() : null}
        onPick={clear}
        onClosePane={onClose}
      />
      {chat ? (
        <div className="side-sub">
          {/* The tab shows both already: these are for a reader that is inside the chat, not on its tab. */}
          <h2 className="visually-hidden">{plainTitle(chat.title || (chat.side ? "Side chat" : "New chat"))}</h2>
          <span className="visually-hidden" data-testid="side-status">{STATUS_LABEL[chat.status] ?? chat.status}</span>
          <span className="badge badge-harness" style={harnessColor(chat.harnessId)}>{harness?.displayName ?? chat.harnessId}</span>
          {chat.lineage ? <LineageChip lineage={chat.lineage} onOpen={onOpenChat} /> : null}
          <span className="side-sub-facts" title={chat.side ? readOnlyNote(chat.side) : chat.workspace.path}>
            {dotted([...(chat.side ? [chat.side.readOnly ? "Read-only" : "Prompt-only", chat.side.contextMode] : [chat.workspace.name]), conn !== "connected" && conn !== "connecting" ? conn : null])}
          </span>
          <span className="side-sub-actions">
            {ownSide ? (
              <button type="button" className="btn btn-small" disabled={quote === null} title={quote === null ? "It has no finished answer to add yet" : "Quote its answer in this chat's message; nothing is sent"} onClick={() => quote && addToDraft(quote)}>
                Add to chat
              </button>
            ) : null}
            <button type="button" className="icon-btn" aria-label="Make main" title="Swap: this chat on the left, the left one here" onClick={() => {
              besideChats = besideChats.filter((open) => open.chatId !== chat.chatId);
              onMakeMain(chat);
            }}>
              <IconSwap size={14} />
            </button>
            {chat.side ? <ConfirmButton label="Discard" confirmLabel="Discard" danger className="btn btn-small btn-ghost" onConfirm={() => void discardSide()} /> : null}
          </span>
        </div>
      ) : null}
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
          turningTo !== null ? null : <Picker overview={overview} harnesses={harnesses} taken={main} onPick={(s) => void pick(s)} />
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
