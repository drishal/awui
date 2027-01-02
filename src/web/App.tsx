// The app shell: bootstrap and sign-in, the tabs of open chats and rooms, the
// sidebar, the conversation and its header, the composer, and every dialog. It
// owns which chat is shown (the URL's #chat=, chat-stream.ts streams it over
// SSE) and which room (the URL's #room=, use-room-stream.ts streams it); a room
// opens in a tab of its own beside the chats'. It hands each region its data
// and callbacks; the regions themselves live in components/ and draw from
// props. docs/ui.md maps which part is where.
import type { Bootstrap } from "../shared/protocol.js";
import { openRoomHash, roomIdFromHash, TURN_STATUS_LABEL, useRoomStream } from "./use-room-stream.js";
import {
  answerRoomRequest as postRoomAnswer,
  cancelQueuedTurn as postCancelQueuedTurn,
  downloadRoomExport,
  fetchHistory,
  sendRoomMessage as postRoomMessage,
  starterTeamIo,
  stopRoom as postStopRoom,
  useBots,
  useRooms,
  useRoutines,
} from "./rooms.js";
import { forgetStarterTeam, recordStarterTeam, removeStarterTeam, type StarterCreated } from "./starter-team.js";
import { isLiveTurn, liveInvocations, oldestSeq } from "./room-state.js";
import { ActionSheet } from "./components/ActionSheet.js";
import { HarnessMark } from "./components/HarnessMark.js";
import { RoomHeadActions, RoomHeadSub } from "./components/RoomHeader.js";
import { lazy, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { flushSync } from "react-dom";
import { handoff, landTitle, viewTransition } from "./morph.js";
import { boxOf } from "./measure.js";
import { useLatestCallback, useLeave, usePane, useMediaQuery } from "./hooks.js";
import { startAlignedTimer } from "./aligned-clock.js";
import { useMenuKeys } from "./menu-focus.js";
import type {
  SessionMarkState,
  ChatSnapshot,
  HandoffResult,
  CheckpointPreview,
  CheckpointRestored,
  ConfigPatch,
  DelegatedTaskView,
  ImageAttachment,
  InteractionAnswer,
  RoomInfo,
  BotProfile,
  PinnedPageView,
  AgentInfo, ModelInfo, PermissionModeInfo,
  ProjectSession,
  PushNote,
  RotateResult,
  SecondOpinion,
  SecondOpinionResult,
  SideThreadResult,
  SideChatSummary,
  SendMode,
  ServerSettings,
  ThemeChoice,
  UserItem,
  WorkspaceInfo,
} from "../shared/protocol.js";
import { broughtBackText, BRING_BACK, BRING_BACK_BUSY, continuedRemoteChat } from "../shared/continue-on.js";
import { api, ApiError, errorText, idempotencyKey } from "./api.js";
import { handoffRequestBody, type HandoffOptions } from "../shared/handoff.js";
import { setReadAloudFailure, setSpeakAvailable, stopReading } from "./read-aloud.js";
import { checkForNewBuild, rememberBuild, reloadApp, watchForNewBuild } from "./app-update.js";
import { useBanner } from "./banner.js";
import { useBootstrap } from "./bootstrap.js";
import type { ChatState } from "./chat-state.js";
import { StatusWord } from "./components/StatusWord.js";
import { chatIdFromHash, CONN_BANNER, setHash, STATUS_LABEL, useChatStream } from "./chat-stream.js";
import { chatLink, chatLinkKey, linkedSnapshot, resolveChatKey } from "./chat-link.js";
import { attachmentFields, SIDE_NEEDS_QUESTION } from "./chat-actions.js";
import { appCommand, sideCommand } from "./commands.js";
import { mergeHarnesses, useHarnessRecheck } from "./harness-status.js";
import { Dialog } from "./components/Dialog.js";
import { Composer, releasePastes, type PanelActions } from "./components/Composer.js";
import { Conversation } from "./components/Conversation.js";
import { UpdateBanner } from "./components/UpdateBanner.js";
import { CrashGuard, GuardedSuspense } from "./components/CrashGuard.js";
import { Loader } from "./components/Loader.js";
import { PageActionProvider } from "./components/PageActionProvider.js";
import { PinnedPageDialog } from "./components/PinnedPageDialog.js";
import { fetchPins } from "./page-actions.js";
import { LoginForm } from "./components/LoginForm.js";
import { StartScreen } from "./components/StartScreen.js";
import { ToolStyleContext } from "./tool-style.js";
import { NavigationSidebar as Sidebar, type MarkChange } from "./components/Sidebar.js";
import { SidebarRail } from "./components/SidebarRail.js";
import { SidebarResizer } from "./components/SidebarResizer.js";
import { StatusBar } from "./components/StatusBar.js";
import { Collapse } from "./components/Collapse.js";
import { OpenChatsButton, OpenChatsSection } from "./components/OpenChats.js";
import { TabStrip } from "./components/TabStrip.js";
import { SwitchSplash, type SplashTarget } from "./components/SwitchSplash.js";
import { useDocumentRequests } from "./document-bus.js";
import { LineageChip } from "./components/LineageChip.js";
import { BotGlyph } from "./components/BotGlyph.js";
import { botOf, memoryChipWords } from "./team.js";
import { useManagePrompts } from "./saved-prompts.js";
import { setPreviewWorkspace, useFileRequests, type FileRequest } from "./file-bus.js";
import { isModKey, isNewChatKey, isShortcutsKey, shortcutHint, tabStep } from "./shortcuts.js";
import { attentionCount, badgedIcon, chime, primeAudio, titleWith } from "./attention.js";
import { useEdgeSwipe } from "./gestures.js";
import { launchStartsFresh, useLaunchActions } from "./launch.js";
import { useOverviewStream } from "./overview-stream.js";
import { ToastStack, useToasts } from "./components/ToastStack.js";
import { PairDialog, RenameDialog } from "./dialogs.js";
import { collectChanges } from "./review.js";
import { copyResumeCommand, useResumeCommand } from "./resume-command.js";
import { chatMarkdown, downloadText, exportFileName } from "./export.js";
import { IconEdit, IconFile, IconFolder, IconGauge, IconMenu, IconMore, IconSearch, IconSidebar, IconSplit, IconTerminal, IconBranch, IconWarning } from "./icons.js";
import { applyHarnessAccents, harnessColor } from "./harness-colors.js";
import { moveTab, pinnedCount, setPinned } from "./tab-order.js";
import { draftTitle, hasDraft, StartDrafts, type StartDraft } from "./start-drafts.js";
import { hasOthers, openChatRows, stripShown, useOpenChatsPlace } from "./open-chats.js";
import { addDraft, closeTab, draftTab, isDraft, findRoomTab, findTab, loadTabs, markUnread, placeChat, placeRoomTab, placeTab, runningChats, saveTabs, syncActive, syncRoomTitles, syncTab, type Tab, type TabState } from "./tabs.js";
import { useLimits } from "./limits.js";
import { useNotifications } from "./notify.js";
import { usePresenceReporting } from "./presence.js";
import { isPaletteKey, type PaletteItem } from "./palette.js";
import { projectScoped } from "./harness-policy.js";
import { isBusy, wakeLabel } from "./session-groups.js";
import { pendingImage, sentAttachments, type PendingImage } from "./images.js";
import { CONTEXT_ROW_MIN, contextSurfaceAt, nextContextOpen } from "./context-panel-layout.js";
import { DOCK_GAP, MAIN_MIN, PANE_MIN, layoutPanes, usePaneWidths } from "./pane-widths.js";
import { useHeaderOrder } from "./header-order.js";
import { PaneResizer } from "./components/PaneResizer.js";
import { HeaderTools } from "./components/HeaderTools.js";
import { useSessions } from "./sessions.js";
import type { SidePickBody } from "./side-pick.js";
import { useSidebarLayout } from "./sidebar-layout.js";
import { writeSidebarView } from "./sidebar-view.js";
import { forgetWorkspace, load, rememberWorkspace, save } from "./storage.js";
import { endPreview, previewTheme, themeModeOf, useTheme } from "./theme.js";
import { currentThemeKey, entryInfo, optionLook, themeOptions, useThemeList, type ThemeOption } from "./themes.js";
import { ThemeMenu } from "./components/ThemeMenu.js";
import { ThemeSwatch } from "./components/ThemeSwatch.js";
import { CONTINUE_TEXT, limitStop } from "../shared/limit-stop.js";
import { plainTitle } from "./plain-title.js";
import { agentStatusText } from "./agent-status.js";
import { ago, hasConversation } from "./turns.js";
import { noticeText } from "./notice-name.js";
import { ContextPanel } from "./components/lazy-context-panel.js";
import { setStatusPlace, useDockContents, useDockSlot, useLiveIsland, useStatusInPanel } from "./status-place.js";
import { followSidebarLayout, setSidebarLayout } from "./unified-navigation.js";
import { contextSummary, summaryBadge, tokenCount } from "./context-panel.js";
import { ContextRing } from "./components/ContextRing.js";
import { FileViewer } from "./components/lazy-file-viewer.js";
import { CommandPalette, ProjectSearch, ShortcutSheet, SidePane, WorkspacePicker, warmCommandPalette, warmProjectSearch, warmShortcutSheet, warmSidePane, warmWorkspacePicker } from "./components/lazy-panels.js";

// Heavy auxiliary panels load on first use, keeping the chat/streaming hot path small.
const SettingsDialog = lazy(() => import("./components/SettingsDialog.js").then((m) => ({ default: m.SettingsDialog })));
const SetupScreen = lazy(() => import("./components/SetupScreen.js").then((m) => ({ default: m.SetupScreen })));
const UsageDialog = lazy(() => import("./components/UsageDialog.js").then((m) => ({ default: m.UsageDialog })));
const TimelineDialog = lazy(() => import("./components/TimelineDialog.js").then((m) => ({ default: m.TimelineDialog })));
const RoutinesDialog = lazy(() => import("./components/RoutinesDialog.js").then((m) => ({ default: m.RoutinesDialog })));
const RoomView = lazy(() => import("./components/RoomView.js").then((m) => ({ default: m.RoomView })));
const WorktreePicker = lazy(() => import("./components/WorktreePicker.js").then((m) => ({ default: m.WorktreePicker })));
const CompareDialog = lazy(() => import("./components/CompareDialog.js").then((m) => ({ default: m.CompareDialog })));
const RacePanel = lazy(() => import("./components/RacePanel.js").then((m) => ({ default: m.RacePanel })));
const TerminalPanel = lazy(() => import("./components/TerminalPanel.js").then((m) => ({ default: m.TerminalPanel })));
const GitHubPanel = lazy(() => import("./components/GitHubPanel.js").then((m) => ({ default: m.GitHubPanel })));
const Dashboard = lazy(() => import("./components/Dashboard.js").then((m) => ({ default: m.Dashboard })));
const WorkerPlanEditor = lazy(() => import("./components/WorkerPlanEditor.js").then((m) => ({ default: m.WorkerPlanEditor })));
const RoomEditor = lazy(() => import("./components/RoomEditor.js").then((m) => ({ default: m.RoomEditor })));
const BotEditor = lazy(() => import("./components/BotEditor.js").then((m) => ({ default: m.BotEditor })));
const StarterTeamDialog = lazy(() => import("./components/StarterTeamDialog.js").then((m) => ({ default: m.StarterTeamDialog })));
const ReviewPanel = lazy(() => import("./components/ReviewPanel.js").then((m) => ({ default: m.ReviewPanel })));
const DocumentReader = lazy(() => import("./components/DocumentReader.js").then((m) => ({ default: m.DocumentReader })));
const ChatSearch = lazy(() => import("./components/ChatSearch.js").then((m) => ({ default: m.ChatSearch })));
const SavedPromptsDialog = lazy(() => import("./components/SavedPromptsDialog.js").then((m) => ({ default: m.SavedPromptsDialog })));
const MemoryDialog = lazy(() => import("./components/MemoryDialog.js").then((m) => ({ default: m.MemoryDialog })));
const SecondOpinionDialog = lazy(() => import("./components/SecondOpinionDialog.js").then((m) => ({ default: m.SecondOpinionDialog })));
const SideThreadDialog = lazy(() => import("./components/SideThreadDialog.js").then((m) => ({ default: m.SideThreadDialog })));
const HerdrDialog = lazy(() => import("./components/HerdrDialog.js").then((m) => ({ default: m.HerdrDialog })));
const HandoverDialog = lazy(() => import("./components/HandoverDialog.js").then((m) => ({ default: m.HandoverDialog })));
const RestoreDialog = lazy(() => import("./components/RestoreDialog.js").then((m) => ({ default: m.RestoreDialog })));

// Panels on-demand: a desktop with a dozen idle tabs doesn't need code for every
// project workflow unless someone actually opens one of these dialogs.

function LazyPanel({ children, overlay = false, contextPanel = false }: { children: React.ReactNode; overlay?: boolean; contextPanel?: boolean | string }) {
  return <GuardedSuspense what="This panel" place={overlay ? "floating" : "inline"} fallback={contextPanel ? <aside className={`context-panel is-expanded${typeof contextPanel === "string" ? contextPanel : ""}`} aria-label="Chat context"><Loader label="Opening…" /></aside> : <Loader label="Opening…" overlay={overlay} />}>{children}</GuardedSuspense>;
}

/** The start screen's card and a chat's dock: one surface at two places (morph.ts's "start-card"). */
const START_CARD = ".composer.is-hero > .composer-card";
const DOCK_CARD = ".chat-body > .composer > .composer-card";
/** Leave the card on screen behind for the one that replaces it, exactly where it is painted: a swap mid-flight goes on from there. */
function leaveCard(): void {
  const card = document.querySelector<HTMLElement>(`${START_CARD}, ${DOCK_CARD}`);
  handoff("start-card", card ? boxOf(card) : null);
}

// Lineage is live. The orchestration ledger supplies origin after the chat is reaped.
const isDelegatedSession = (s: ProjectSession) => s.origin === "agent" || Boolean(s.lineage);

/** The tab Back shows when a room has no remembered chat tab: the nearest non-room tab, else none. */
function nonRoomTabToShow(state: TabState, remembered: string | null): number {
  const named = remembered ? state.tabs.findIndex((t) => t.key === remembered && !t.roomId) : -1;
  if (named >= 0) return named;
  if (state.active < 0) return state.tabs.findIndex((t) => !t.roomId);
  for (let d = 1; d <= state.tabs.length; d += 1) {
    const right = state.active + d;
    if (right < state.tabs.length && !state.tabs[right]?.roomId) return right;
    const left = state.active - d;
    if (left >= 0 && !state.tabs[left]?.roomId) return left;
  }
  return -1;
}
export function App() {
  const { banner, setBanner, fail } = useBanner();
  const { themeInfo, initTheme, setThemeMode, setThemeInfo, refreshTheme } = useTheme();
  const [harnessId, setHarnessId] = useState<string | null>(() => load<string | null>("harness", null));
  const [workspace, setWorkspace] = useState<WorkspaceInfo | null>(null);
  const [recent, setRecent] = useState<string[]>(() => load<string[]>("recentWorkspaces", []));

  // A 401 on the live stream flips useBootstrap's signed-out flag (declared on
  // the next line); this closure only runs on an event, long after this render
  // finished, so the forward reference is safe.
  const { chat, setChat, conn } = useChatStream({ onSignedOut: () => setSignedOut(true) });
  const { boot, setBoot, bootError, signedOut, setSignedOut, linkRead } = useBootstrap({
    onTheme: initTheme,
    setHarnessId,
    setWorkspace,
    setRecent,
    setChat,
  });
  const { overview, sessionsError, sessionsLoading, sessionsLoaded, refreshSessions, markSession, orderSessions } = useSessions({ boot, workspace, chat });

  // Rooms are a sibling of chats: the URL's #room= names the shown one, and only
  // that room streams. The sidebar list and the bot profiles are plain fetches.
  const room = useRoomStream({ onSignedOut: () => setSignedOut(true) });
  const { rooms: roomsList, error: roomsError, loading: roomsLoading, refresh: refreshRooms } = useRooms(() => setSignedOut(true));
  const { bots: botsList, refresh: refreshBots } = useBots(() => setSignedOut(true));
  const { routines: routinesList, refresh: refreshRoutines } = useRoutines(() => setSignedOut(true));
  /** The room dialog: creating one, or editing the shown room. */
  const [roomEditor, setRoomEditor] = useState<{ mode: "create" } | { mode: "edit" } | null>(null);
  /** One Team page: the dialog's owner and version are server data. */
  const [pageDialog, setPageDialog] = useState<PinnedPageView | null>(null);
  // The members sheet opens from the pane header, so the header owns whether it is open.
  const [roomMembersOpen, setRoomMembersOpen] = useState(false);
  /** The bot profile dialog: an id, or null for a new one. */
  const [botEditor, setBotEditor] = useState<{ botId: string | null; focus?: "budgets" } | null>(null);
  /** The empty Team view's starter template: nothing is created until its own form is confirmed. */
  const [starterTeamOpen, setStarterTeamOpen] = useState(false);
  /** The bot's card Team brings into view, with the moment it was asked for: the mark a bot thread wears,
   *  and the palette's Open Team, are the way back to a bot. */
  const [teamFocus, setTeamFocus] = useState<{ id: string; at: number } | null>(null);
  /** The palette's bot chooser: one row per profile, since a palette entry cannot ask "which bot". */
  const [botTaskOpen, setBotTaskOpen] = useState(false);
  /** A bot whose task is waiting for a project: the folder picker is open, and its answer starts the chat. */
  const pendingBot = useRef<BotProfile | null>(null);
  const {
    sidebarWidth,
    setSidebarWidth,
    commitSidebarWidth,
    sidebarCollapsed,
    sidebarToggling,
    collapseSidebar,
    drawerOpen,
    setDrawerOpen,
    narrow,
    openedWhileNarrow,
    rail,
  } = useSidebarLayout();

  /**
   * Open a room in a tab of its own and show it. The chats' tabs stay where they
   * are; an already-open room's tab is switched to. `push` adds a Back entry
   * unless the room's hash is already the URL's (a deep link, a reload).
   */
  const openRoom = (id: string, { title, push = true }: { title?: string; push?: boolean } = {}) => {
    rememberShown();
    // Back from a room returns to the tab it was opened from.
    const current = tabsRef.current.tabs[tabsRef.current.active];
    if (current && !current.roomId) {
      originTabKey.current = current.key;
      lastNonRoomTabKey.current = current.key;
    }
    const existingAt = findRoomTab(tabsRef.current, id);
    const name = title ?? roomsList?.find((r) => r.id === id)?.name ?? (room.state?.room.id === id ? room.state.room.name : undefined) ?? tabsRef.current.tabs[existingAt]?.title ?? "Room";
    const next = placeRoomTab(tabsRef.current, { roomId: id, title: name });
    tabsRef.current = next;
    setTabState(next);
    beginOpen(null);
    setOpening(false);
    setChat(null);
    setBanner(null);
    setDrawerOpen(false);
    openRoomHash(id, { push: push && roomIdFromHash() !== id });
  };
  /** The tab a room was opened from, and the last non-room tab shown: Back leaves a room for one of them. */
  const originTabKey = useRef<string | null>(null);
  const lastNonRoomTabKey = useRef<string | null>(null);
  /** Leave the room for whatever the user asked for next (a chat, a project, the start screen). */
  const leaveRoom = () => {
    if (!room.roomId) return;
    // A chat may already own the URL (its hash write does not fire hashchange): drop the room only.
    if (roomIdFromHash() !== null) openRoomHash(null);
    else room.detach();
  };
  const applyRoom = (info: RoomInfo) => {
    room.apply([{ type: "room", room: info }]);
    void refreshRooms();
  };
  const sendToRoom = async (text: string, mentions: string[], clientId: string) => {
    if (!room.roomId) return false;
    try {
      const result = await postRoomMessage(room.roomId, { text, mentions, clientId });
      // The posted turn is queued now; its record arrives as a `record` event.
      room.apply([{ type: "queue", queued: result.queued }]);
      void refreshRooms();
      return true;
    } catch (e) {
      fail(e);
      return false;
    }
  };
  const answerInRoom = (requestId: string, answer: InteractionAnswer, denialReason?: string) => {
    if (!room.roomId) return;
    postRoomAnswer(room.roomId, requestId, answer, denialReason).catch((e: unknown) => fail(e));
  };
  const stopRoom = () => {
    if (!room.roomId) return;
    postStopRoom(room.roomId).catch((e: unknown) => fail(e));
  };
  const cancelQueuedInRoom = (turnId: string) => {
    if (!room.roomId) return;
    postCancelQueuedTurn(room.roomId, turnId)
      .then(({ queued }) => room.apply([{ type: "queue", queued }]))
      .catch((e: unknown) => fail(e));
  };
  const loadOlderRoomRecords = async () => {
    const state = room.state;
    if (!room.roomId || !state) return;
    const before = oldestSeq(state);
    if (before === null) return;
    try {
      const { records } = await fetchHistory(room.roomId, before);
      room.prepend(records);
    } catch (e) {
      fail(e);
    }
  };
  /** The room's workspace path: the wire carries only its name, and tool rows want a path. */
  const roomWorkspacePath = overview.workspaces.find((w) => w.id === room.state?.room.workspaceId)?.path ?? "";
  /** Projects a new room may run in: every registered one, plus the current (even before it has a session). */
  const boardWorkspaces = useMemo(() => {
    const list = workspace ? [workspace, ...overview.workspaces] : overview.workspaces;
    return list.filter((w, i) => list.findIndex((x) => x.id === w.id) === i);
  }, [overview.workspaces, workspace]);

  /** What a share or prompt link put into the start screen's box (it waits there until Send). */
  const [startSeed, setStartSeed] = useState<{ text?: string; images?: PendingImage[]; hidden?: number } | null>(null);
  /** What each draft tab's start screen holds (its words and pictures), by the tab's key, kept while another tab is shown: the screen unmounts, and its box would come back empty. */
  const startDrafts = useRef(new StartDrafts());
  /** The words on the start screen while it belongs to no tab: they get one when the screen is left (keepDraft). */
  const looseDraft = useRef<StartDraft | null>(null);
  /** Bumped when a draft tab's words are put back, so the start screen remounts with them (it reads its words once, on mount). */
  const [restoreSerial, setRestoreSerial] = useState(0);
  /** Bumped when a folder is picked from the start screen: its box takes the focus again. */
  const [startFocus, setStartFocus] = useState(0);

  const [worktreeOpen, setWorktreeOpen] = useState(false);
  const [workerPlanOpen, setWorkerPlanOpen] = useState(false);
  const [compareOpen, setCompareOpen] = useState(false);
  /** The races panel: one comparison by id (just started, or reopened), or the list. */
  const [racesOpen, setRacesOpen] = useState<{ raceId: string | null } | null>(null);
  /** One desktop intent shared by ordinary chats. Work can conceal it, but never rewrites it. */
  const [contextWanted, setContextOpen] = useState(() => load<boolean>("context.open", false) === true);
  // With Live Island chosen the island holds what the panel does, and there is no panel; the wish is kept for the way back.
  const liveIsland = useLiveIsland();
  const contextOpen = contextWanted && !liveIsland;
  const [contextSheet, setContextSheet] = useState(false);
  /** Which mounted right-slot owner is visible. Work restores Context when its request is saved. */
  const [contextSlot, setContextSlot] = useState<"context" | "work">("context");
  const contextRef = useRef<HTMLDivElement | null>(null);
  /** The prompt turn in view, as Conversation's one scroll answer reads it: the Chapters card marks it. */
  const [activeChapter, setActiveChapter] = useState<string | null>(null);
  /** Ask Conversation for a chapter's turn; `nonce` makes a second click on the same chapter jump again. */
  const [chapterJump, setChapterJump] = useState<{ id: string; nonce: number } | null>(null);
  const chapterNonce = useRef(0);
  const [toolPanel, setToolPanel] = useState<null | "terminal" | "github">(null);
  const [toolWorkspace, setToolWorkspace] = useState<WorkspaceInfo | null>(null);
  // No whole-surface swap: the terminal and the GitHub panel are panes with their own arrival, and both still move
  // while a run streams (a view transition would not start then).
  const openTool = (kind: "terminal" | "github" | null, ws = workspace) => {
    if (kind === null) { setContextSlot("work"); setToolPanel(null); }
    else {
      activateWork("work");
      setToolWorkspace(ws);
      setToolPanel(kind);
    }
  };
  const [pickerOpen, setPickerOpen] = useState(false);
  /** Bumped when a folder is picked by hand (the picker, a project's +): the sidebar's list follows that folder. */
  const [folderPicks, setFolderPicks] = useState(0);
  const [pickerError, setPickerError] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const [opening, setOpening] = useState(false);
  const [menuOpen, setMenuOpen] = useState(false);
  /** The chat menu furls back into its ⋯ as it closes (motion.css's .menu-list.is-leaving). */
  const menuLeave = useLeave(menuOpen);
  // Its keys are every menu's (menu-focus.ts): the first item takes the focus, the arrows rove, and Escape from
  // anywhere closes it and hands the focus back to the ⋯.
  const chatMenuList = useRef<HTMLUListElement>(null);
  const chatMenuButton = useRef<HTMLButtonElement>(null);
  const chatMenuKeys = useMenuKeys(chatMenuList, { open: menuOpen, close: () => setMenuOpen(false), opener: chatMenuButton });
  const [renameOpen, setRenameOpen] = useState(false);
  /** The guest link's URL once created (Share); null when the dialog is closed. */
  const [shareUrl, setShareUrl] = useState<string | null>(null);
  const [shareBusy, setShareBusy] = useState(false);
  const [bringBackBusy, setBringBackBusy] = useState(false);
  const [closingChat, setClosingChat] = useState<ChatState | null>(null);
  const [closingBusy, setClosingBusy] = useState(false);
  /** The side chat a discard is being confirmed for. */
  const [discardSide, setDiscardSide] = useState<ChatState | null>(null);
  const [pairOpen, setPairOpen] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState(false);
  /** The first-run screens, asked for again (Settings, or the page with no agent to start). */
  const [setupAgain, setSetupAgain] = useState(false);
  const [memoryOpen, setMemoryOpen] = useState(false);
  /** The section a `?settings=<id>` link asked for; undefined opens the one this browser used last. */
  const [settingsSection, setSettingsSection] = useState<string | undefined>(undefined);
  /** A session open in a herdr pane, being opened here: the choice to make first. */
  const [herdrAsk, setHerdrAsk] = useState<{ s: ProjectSession & { herdr: NonNullable<ProjectSession["herdr"]> }; newTab: boolean; workspace?: WorkspaceInfo } | null>(null);
  /** A session a handover locked, being opened here: the choice to make first. */
  const [handoverAsk, setHandoverAsk] = useState<{ s: ProjectSession & { handover: true }; newTab: boolean; workspace?: WorkspaceInfo } | null>(null);
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [shortcutsOpen, setShortcutsOpen] = useState(false);
  /** What the window-wide shortcuts call, kept current (the listener is added once). */
  const keysRef = useRef<{ step: (step: -1 | 1) => void; reopen: () => void; closeShown: () => void; undo: (() => void) | null; search: () => void; searchAll: () => void }>({
    step: () => {},
    reopen: () => {},
    closeShown: () => {},
    undo: null,
    search: () => {},
    searchAll: () => {},
  });
  /** Search every chat: open, with what it starts holding (the sidebar's query, or nothing). */
  const [chatSearch, setChatSearch] = useState<string | null>(null);
  /** A file viewer: open, on a file (and a line) or on its "Go to file" box. */
  const [viewer, setViewer] = useState<{ request: FileRequest | null } | null>(null);
  useFileRequests((request) => { activateWork("work"); setReadingDocument(null); setViewer({ request }); });
  /** Deliberately read a supported project document beside the conversation (not an implicit second chat). */
  const [readingDocument, setReadingDocument] = useState<{ workspaceId: string; path: string | null } | null>(null);
  useDocumentRequests((path) => { if (chat) { activateWork("document"); setViewer(null); setReadingDocument({ workspaceId: chat.workspace.id, path }); } });
  if (readingDocument && (!chat || chat.workspace.id !== readingDocument.workspaceId || room.roomId)) setReadingDocument(null);
  /** The saved prompts' manager: open, perhaps starting a new prompt from a draft. */
  const [promptsOpen, setPromptsOpen] = useState<{ draft?: string } | null>(null);
  const [usageOpen, setUsageOpen] = useState(false);
  /** The agent dashboard: every project's sessions by what needs you, what works, what is done. */
  const [dashboardOpen, setDashboardOpen] = useState(false);
  const [routinesOpen, setRoutinesOpen] = useState(false);
  const [timelineOpen, setTimelineOpen] = useState(false);
  /** A chat beside the main one (SidePane): what it starts on (null: its picker); `n` remounts it for a new one. */
  const [side, setSide] = useState<{ initial: ChatSnapshot | null; n: number } | null>(null);
  // Main/side are positions, not distinct chat lifetimes. The side composer uses
  // the same draft identity in either position; moving it must not remount or
  // discard an unsent image/file attachment. Quotes still target main.
  // Two chats side by side need the room: below this the pane is not offered (and one open closes).
  const [wide, setWide] = useState(() => window.matchMedia(SPLIT_QUERY).matches);
  const splitRow = useRef<HTMLDivElement>(null);
  const [contextFits, setContextFits] = useState(false);
  const [contextFitsAt, setContextFitsAt] = useState(0);
  useLayoutEffect(() => {
    const split = splitRow.current;
    if (!split) return;
    const measure = () => {
      // The page's whole room, its own panes included: neither they nor an open Context count against the fit.
      const width = pageRoom(split);
      setContextFitsAt(width);
      const fits = window.innerWidth >= 820 && width >= CONTEXT_ROW_MIN;
      setContextFits(fits);
      if (fits) setContextSheet(false);
    };
    measure();
    const observer = new ResizeObserver(measure);
    for (const el of [split, ...split.children]) observer.observe(el);
    const query = window.matchMedia("(min-width: 820px)");
    query.addEventListener("change", measure);
    return () => { observer.disconnect(); query.removeEventListener("change", measure); };
  }, [chat?.chatId]);
  const contextSuspended = contextOpen && contextSlot === "work" && (toolPanel !== null || readingDocument !== null || viewer !== null);
  const contextVisible = contextOpen && !contextSuspended && contextFits;
  const contextSurface = contextSurfaceAt({ viewportWidth: window.innerWidth, availableWidth: contextFitsAt, contextOpen: contextVisible, contextSelected: !contextSuspended });
  const contextPane = usePane(contextSurface.presentation === "column" ? true : null);
  const contextOpener = useRef<HTMLElement | null>(null);
  const returnContextFocus = () => (contextOpener.current?.isConnected ? contextOpener.current : document.querySelector<HTMLButtonElement>(".head-context"))?.focus({ preventScroll: true });
  const closeContext = () => {
    setContextOpen(false);
    // Closing the right slot reveals the work that was parked behind it. It does not destroy either surface.
    setContextSlot(toolPanel !== null || readingDocument !== null || viewer !== null ? "work" : "context");
    setContextOpen(nextContextOpen(contextOpen, "close"));
    save("context.open", false);
    if (contextFits) returnContextFocus();
    else setContextSheet(false);
  };
  useLayoutEffect(() => {
    if (!contextVisible) return;
    const key = (event: KeyboardEvent) => {
      // Owned pickers and dialogs get first refusal; the shell handles Escape everywhere else.
      if (event.key !== "Escape" || event.defaultPrevented || !(event.target instanceof Element) || !contextRef.current?.contains(event.target)) return;
      event.preventDefault();
      event.stopPropagation();
      closeContext();
    };
    document.addEventListener("keydown", key);
    return () => document.removeEventListener("keydown", key);
  }, [contextVisible]);
  useEffect(() => {
    if (!contextVisible || contextPane.motion === " is-pane-out") return;
    // An explicit open focuses Close after lazy mount. Activity and restoration never steal it again.
    if (document.activeElement instanceof HTMLElement && document.activeElement.closest(".head-context")) {
      contextRef.current?.querySelector<HTMLButtonElement>(".context-top .icon-btn")?.focus({ preventScroll: true });
    }
  }, [contextVisible, contextPane.motion, contextPane.render]);
  useEffect(() => {
    if (!contextSheet && toolPanel === null && readingDocument === null && viewer === null) setContextSlot("context");
    setContextSheet(false);
  }, [chat?.chatId]);
  useLayoutEffect(() => {
    // Only work's explicit close changes the selected slot. Suspending a live terminal
    // must not flip this selection back to Context from an effect.
    if (contextSlot === "work" && toolPanel === null && readingDocument === null && viewer === null) setContextSlot("context");
  }, [contextSlot, toolPanel, readingDocument, viewer]);
  // These open from the keyboard too, where nothing is hovered first: their code is fetched once the page has settled,
  // so Ctrl+K and the words typed right after it do not wait for a chunk.
  useEffect(() => {
    const timer = window.setTimeout(() => { warmCommandPalette(); warmProjectSearch(); warmWorkspacePicker(); warmShortcutSheet(); }, 2000);
    return () => window.clearTimeout(timer);
  }, []);
  const workVisible = contextSlot === "work" && (toolPanel !== null || readingDocument !== null || viewer !== null);
  // Every pane on the right is as wide as the person dragged it (pane-widths.ts); the chat takes the rest.
  const panes = usePaneWidths();
  const headerOrder = useHeaderOrder();
  // Activation controls the narrow work-slot winner without reordering the normal row: the newest one opened stays.
  const workActivation = useRef(new Map<string, number>());
  const activationSerial = useRef(0);
  const activateWork = (name: "side" | "work" | "document") => {
    activationSerial.current += 1;
    workActivation.current.set(name, activationSerial.current);
    // The chat beside is the other half of the window, not a pane of this chat: Context keeps its place.
    if (name === "side") return;
    setContextSlot("work");
    setContextSheet(false);
  };
  const [mainWorkBounds, setMainWorkBounds] = useState({ width: 0, workOverflow: false });
  useLayoutEffect(() => {
    const measure = () => {
      const split = splitRow.current;
      if (!split) return;
      const contextReservation = contextVisible ? (document.querySelector<HTMLElement>(".context-panel-host.is-desktop-host")?.offsetWidth ?? 220 + DOCK_GAP * 2) : 0;
      const width = contextVisible ? contextFitsAt - contextReservation : pageRoom(split);
      const openKinds = [toolPanel ? "work" : null, readingDocument ? "document" : null].filter((kind) => kind !== null);
      const usedMinimum = openKinds.reduce((sum, kind) => sum + PANE_MIN[kind === "work" ? toolPanel ?? "terminal" : "document"], MAIN_MIN);
      const overflows = openKinds.length > 1 && width < usedMinimum;
      const next = { width, workOverflow: overflows };
      setMainWorkBounds((current) => current.width === next.width && current.workOverflow === next.workOverflow ? current : next);
    };
    measure();
    // A ResizeObserver keeps this read with the row, not a stale commit's Context reservation.
    const observer = new ResizeObserver(measure);
    const split = splitRow.current;
    for (const el of split ? [split, ...split.children] : []) observer.observe(el);
    return () => observer.disconnect();
  }, [toolPanel, readingDocument, contextVisible, contextFitsAt, mainWorkBounds.width]);
  const openKinds = [toolPanel ? "work" : null, readingDocument ? "document" : null].filter((kind): kind is "work" | "document" => kind !== null);
  // Activity is recorded when a slot first opens, not on every render. Sort a clone: the DOM order stays existing.
  const workLayout = layoutPanes({ viewportWidth: window.innerWidth, availableWidth: mainWorkBounds.width, mainMinimum: MAIN_MIN, panes: openKinds.map((kind) => { const pane = kind === "work" ? toolPanel ?? "terminal" : kind; return { kind: pane, width: PANE_MIN[pane], minimum: PANE_MIN[pane], activeAt: workActivation.current.get(kind) }; }) });
  const crowdedKinds = new Set(workLayout.hidden);
  // The chat beside splits the window with the whole page on the left (T3 Code's split), so its room is decided apart
  // from the panes inside that page. When the two halves cannot both keep their minimum, the one opened last stays.
  const [splitWidth, setSplitWidth] = useState(0);
  useLayoutEffect(() => {
    const row = splitRow.current;
    if (!row) return;
    const measure = () => setSplitWidth(row.clientWidth);
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(row);
    return () => observer.disconnect();
  }, [boot !== null]);
  const pageMinimum = openKinds.reduce((sum, kind) => sum + PANE_MIN[kind === "work" ? toolPanel ?? "terminal" : kind], MAIN_MIN);
  const splitCrowded = side !== null && wide && openKinds.length > 0 && splitWidth > 0 && splitWidth < pageMinimum + PANE_MIN.side;
  const sideNewest = openKinds.every((kind) => (workActivation.current.get(kind) ?? 0) < (workActivation.current.get("side") ?? 0));
  const sideParked = splitCrowded && !sideNewest;
  const workParked = splitCrowded && sideNewest;
  const sideShown = side !== null && wide && !sideParked;
  const visibleToolPanel = window.innerWidth < 820 ? toolPanel : crowdedKinds.has(toolPanel ?? "terminal") ? null : toolPanel;
  // The panes below are all derived from one measured-row layout before their presence hooks run.
  const visibleReadingDocument = window.innerWidth < 820 ? readingDocument : crowdedKinds.has("document") ? null : readingDocument;
  // The panes beside
  const documentPane = usePane(visibleReadingDocument);
  const sidePane = usePane(wide ? side : null);
  const workPane = usePane(visibleToolPanel && toolWorkspace ? { kind: visibleToolPanel, workspace: toolWorkspace } : null);

  const mainDraft = useRef<(() => void) | null>(null);
  const sideDraft = useRef<(() => void) | null>(null);
  useEffect(() => {
    const query = window.matchMedia(SPLIT_QUERY);
    const on = () => setWide(query.matches);
    query.addEventListener("change", on);
    return () => query.removeEventListener("change", on);
  }, []);
  useEffect(() => {
    if (!wide) setSide(null);
    else setSide((v) => v);
  }, [wide]);
  useManagePrompts((draft) => setPromptsOpen(draft ? { draft } : {}));
  /** A chat opened from that search: Find opens in it holding the word, once it is shown. */
  const [findAsk, setFindAsk] = useState<{ query: string; nonce: number; sessionId: string; chatId: string | null } | null>(null);
  const [searchOpen, setSearchOpen] = useState(false);
  const [reviewOpen, setReviewOpen] = useState(false);
  /** The turn whose checkpoint the restore dialog shows. */
  const [restoreTurn, setRestoreTurn] = useState<number | null>(null);
  /** The turns sent to another harness for a second opinion, and whose sheet is open. */
  const [opinions, setOpinions] = useState<SecondOpinion[]>([]);
  const [opinionTurn, setOpinionTurn] = useState<number | null>(null);
  /** The turn a side thread's question is being asked about, while its sheet is open. */
  /** The side-question form: about one turn, or (null) the conversation as it stands. */
  const [sideForm, setSideForm] = useState<{ turn: number | null } | null>(null);

  const newChatAction = useRef<() => void>(() => {});
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (isPaletteKey(e)) {
        e.preventDefault();
        setPaletteOpen((open) => !open);
        return;
      }
      if (isShortcutsKey(e)) {
        e.preventDefault();
        setShortcutsOpen((open) => !open);
        return;
      }
      if (isNewChatKey(e)) {
        e.preventDefault();
        newChatAction.current();
      }
      const step = tabStep(e);
      if (step !== 0) {
        e.preventDefault();
        keysRef.current.step(step);
      } else if (e.altKey && e.shiftKey && !e.ctrlKey && !e.metaKey && e.code === "KeyT") {
        e.preventDefault();
        keysRef.current.reopen();
      } else if (isModKey(e) && !e.shiftKey && !e.altKey && e.code === "KeyW") {
        // Only where the page gets the key at all (the desktop app, an installed app); a browser tab keeps its own Ctrl+W.
        e.preventDefault();
        keysRef.current.closeShown();
      } else if (isModKey(e) && e.shiftKey && !e.altKey && e.code === "KeyF") {
        e.preventDefault();
        keysRef.current.search();
      } else if (isModKey(e) && e.shiftKey && !e.altKey && e.code === "KeyH") {
        e.preventDefault();
        keysRef.current.searchAll();
      } else if (isModKey(e) && !e.altKey && !e.shiftKey && e.code === "KeyZ" && keysRef.current.undo) {
        const target = e.target as HTMLElement | null;
        if (target?.closest("input, textarea, [contenteditable='true']")) return;
        e.preventDefault();
        keysRef.current.undo();
      }
    };
    window.addEventListener("keydown", onKey, { capture: true });
    return () => window.removeEventListener("keydown", onKey, { capture: true });
  }, []);

  // ---- shared look: config.yml rules every device; a save applies here at once ----

  const themeMode = themeModeOf(themeInfo, boot?.ui.theme ?? null);
  // The theme library, shared by the theme menu, the palette, and Settings; read once signed in.
  const themeLib = useThemeList(boot !== null);
  const themeChoices = useMemo(() => themeOptions(themeLib.list), [themeLib.list]);
  const themeKey = currentThemeKey(boot?.ui, themeMode);
  // Another scheme chosen (here, in Settings, or by Undo): the page reads the one /api/theme now serves.
  const servedScheme = useRef(boot?.ui.themeScheme);
  useEffect(() => {
    if (!boot || servedScheme.current === boot.ui.themeScheme) return;
    servedScheme.current = boot.ui.themeScheme;
    void refreshTheme();
  }, [boot?.ui.themeScheme]);
  const textScale = boot?.ui.textScale ?? 1;
  useEffect(() => {
    setThemeMode(themeMode);
  }, [themeMode, setThemeMode]);
  useEffect(() => {
    document.documentElement.style.setProperty("--chat-scale", String(textScale));
  }, [textScale]);
  const chatWidth = boot?.ui.chatWidth ?? null;
  useEffect(() => {
    const root = document.documentElement.style;
    if (chatWidth === "wide") root.setProperty("--chat-col", "1400px");
    else if (chatWidth === "full") root.setProperty("--chat-col", "100%");
    else root.removeProperty("--chat-col");
  }, [chatWidth]);
  // Compact density is an attribute on <html>: tokens.css swaps the spacing tokens under it.
  const density = boot?.ui.density ?? null;
  useEffect(() => {
    if (density === "compact") document.documentElement.setAttribute("data-density", "compact");
    else document.documentElement.removeAttribute("data-density");
  }, [density]);
  // The sidebar's session rows: `sidebar.css` keeps the compact look, the rows older versions had, under
  // its own attribute, so the setting swaps rows and nothing else in the panel.
  const sidebarStyle = boot?.ui.sidebarStyle ?? null;
  useEffect(() => {
    if (sidebarStyle === "compact") document.documentElement.setAttribute("data-sidebar", "compact");
    else document.documentElement.removeAttribute("data-sidebar");
  }, [sidebarStyle]);
  // The tool-call skin is an attribute too (tool-card.css flattens the card under it); the rows that
  // say different words read the same choice from ToolStyleContext.
  const toolStyle = boot?.ui.toolStyle ?? "cards";
  // The sidebar a browser starts with, before its own switch is touched: set ahead of the first drawn sidebar.
  const sidebarLayout = boot?.ui.sidebarLayout ?? null;
  useLayoutEffect(() => setSidebarLayout(sidebarLayout), [sidebarLayout]);
  // Where the composer's status pills sit (config.yml's `status_place`): the composer and the context panel both read it.
  const statusPlace = boot?.ui.statusPlace ?? null;
  useLayoutEffect(() => setStatusPlace(statusPlace), [statusPlace]);
  useEffect(() => {
    if (toolStyle === "lines" || toolStyle === "zen") document.documentElement.setAttribute("data-tool-style", toolStyle);
    else document.documentElement.removeAttribute("data-tool-style");
  }, [toolStyle]);
  // The system font is an attribute as well: tokens.css points the font stacks back at the device's own.
  const uiFont = boot?.ui.font ?? null;
  useEffect(() => {
    if (uiFont === "system") document.documentElement.setAttribute("data-font", "system");
    else document.documentElement.removeAttribute("data-font");
  }, [uiFont]);

  // Every menu that starts work offers only the harnesses that are on (Settings → Agents), in the person's order;
  // Settings itself and the history views (usage, races) still name a turned-off one.
  const offered = useMemo(() => boot?.harnesses.filter((h) => h.enabled !== false) ?? [], [boot]);
  const available = useMemo(() => offered.filter((h) => h.available), [offered]);
  // A harness that comes back after this page loaded (a Hermes gateway finishing its
  // start, a CLI just installed) is asked about again instead of staying greyed out.
  useHarnessRecheck(boot, (rows) => setBoot((prev) => (prev ? mergeHarnesses(prev, rows) : prev)));
  useEffect(() => {
    if (boot) applyHarnessAccents(boot.harnesses);
  }, [boot]);
  // The build this page loaded from, and the three moments a deploy can surface:
  // the stream reconnecting to a restarted server, the page becoming visible again,
  // and a slow poll while it stays visible (see app-update.ts).
  useEffect(() => rememberBuild(boot?.build), [boot]);
  useEffect(() => watchForNewBuild(), []);
  useEffect(() => {
    if (conn === "connected") void checkForNewBuild();
  }, [conn]);
  const chatId = chat?.chatId ?? null;
  const chatStatus = chat?.status ?? null;
  // Another chat, a closed chat, or a room: whatever reply of the old one was still being read stops.
  useEffect(() => {
    stopReading();
  }, [chatId, room.roomId]);

  // ---- session tabs ---------------------------------------------------------------------

  const [tabState, setTabState] = useState<TabState>(loadTabs);
  const tabsRef = useRef(tabState);
  tabsRef.current = tabState;
  useEffect(() => saveTabs(tabState), [tabState]);
  // Back out of a room returns to the last chat tab shown, whatever else moved.
  useEffect(() => {
    const tab = tabState.tabs[tabState.active];
    if (tab && !tab.roomId) lastNonRoomTabKey.current = tab.key;
  }, [tabState]);
  /** Each tab's chat as last shown: switching back shows it at once, and the stream replays what it missed. */
  const tabCache = useRef(new Map<string, ChatState>());
  const chatRef = useRef(chat);
  chatRef.current = chat;
  const rememberShown = () => {
    const { tabs, active } = tabsRef.current;
    const shown = chatRef.current;
    const tab = tabs[active];
    if (shown && tab && tab.chatId === shown.chatId) tabCache.current.set(tab.key, shown);
    keepDraft();
  };
  /**
   * Leaving the start screen never loses what was typed there. A draft tab takes its name from its words; words typed
   * on the screen that belongs to no tab get a draft tab at the end of the row, so no other tab's place moves. A send in
   * flight owns its words until it has landed or failed.
   */
  const keepDraft = () => {
    if (startingRef.current) return;
    const key = startTabKey.current;
    let next = tabsRef.current;
    if (key) {
      const title = draftTitle(startDrafts.current.get(key));
      if (next.tabs.some((t) => t.key === key && isDraft(t) && t.title !== title)) next = { ...next, tabs: next.tabs.map((t) => (t.key === key ? { ...t, title } : t)) };
    } else if (hasDraft(looseDraft.current)) next = withDraftTab(looseDraft.current, harnessId ?? "", workspace?.path ?? "");
    looseDraft.current = null;
    if (next === tabsRef.current) return;
    tabsRef.current = next;
    setTabState(next);
  };
  /** The tabs with a draft tab at their end that holds these words. */
  const withDraftTab = (draft: StartDraft, harness: string, folder: string): TabState => {
    const next = addDraft(tabsRef.current, { ...draftTab(harness, folder), title: draftTitle(draft) });
    const tab = next.tabs[next.tabs.length - 1];
    if (tab) startDrafts.current.set(tab.key, draft);
    return next;
  };

  // Whatever chat is shown lives in a tab: adopt one that arrived another way (the URL hash),
  // and keep the shown tab's title and session in step.
  useEffect(() => {
    if (!chat) return;
    setTabState((st) => {
      const i = findTab(st, chat);
      return i < 0 ? placeChat(st, chat) : i === st.active ? syncActive(st, chat) : st;
    });
  }, [chat?.chatId, chat?.title, chat?.sessionId]);

  // A draft tab carries the harness and folder the start screen shows, so the strip's
  // tint and the tab it becomes stay right until the first send fills it in.
  useEffect(() => {
    if (chat) return;
    setTabState((st) => {
      const tab = st.tabs[st.active];
      if (!tab || tab.roomId || tab.chatId !== null || tab.sessionId !== null) return st;
      const harness = harnessId ?? tab.harnessId;
      const path = workspace?.path ?? tab.workspacePath;
      if (harness === tab.harnessId && path === tab.workspacePath) return st;
      const tabs = st.tabs.slice();
      tabs[st.active] = { ...tab, harnessId: harness, workspacePath: path };
      return { ...st, tabs };
    });
  }, [chat, harnessId, workspace?.path]);

  // A room's tab is named after the room: the snapshot can land after the click,
  // and a rename or a refreshed list renames the tab in place.
  useEffect(() => {
    const id = room.roomId;
    const name = room.state?.room.name;
    if (!id || !name) return;
    setTabState((st) => syncRoomTitles(st, [{ id, name }]));
  }, [room.roomId, room.state?.room.name]);
  useEffect(() => {
    if (!roomsList) return;
    setTabState((st) => syncRoomTitles(st, roomsList));
  }, [roomsList]);

  /** Background notices (a run finished, a question waiting) and mark changes' Undo, stacked. */
  const toasts = useToasts();
  // Only the status route's yes can put Memory into the palette: an unsaved switch must not open a refused reader.
  const [memoryStatus, setMemoryStatus] = useState<{ enabled: boolean } | null>(null);
  useEffect(() => { if (boot) void api<{ enabled: boolean }>("/api/memory/status").then(setMemoryStatus).catch(() => setMemoryStatus({ enabled: false })); }, [boot?.build]);
  const voiceMode = boot?.grants === null || boot?.grants?.includes("chat.write") ? boot?.voiceMode : undefined;
  const voiceProps = {
    voiceMode,
    voiceShortcutBlocked: settingsOpen || paletteOpen || drawerOpen,
    onVoiceError: (text: string) => toasts.push({ key: "dictation", text, ms: 8000, kind: "warn" }),
  };
  // Read aloud stays hidden on a server without a speech model, or for a session that may only read.
  const speakAllowed = boot?.voiceSpeak === true && (boot.grants === null || boot.grants?.includes("chat.write") === true);
  useEffect(() => setSpeakAvailable(speakAllowed), [speakAllowed]);
  useEffect(() => {
    setReadAloudFailure((text) => toasts.push({ key: "read-aloud", text, ms: 8000, kind: "warn" }));
    return () => setReadAloudFailure(null);
  }, [toasts.push]);
  useEffect(() => () => stopReading(), []);

  // The server's own machine (pressure.ts): one quiet toast when it runs hot for a while,
  // one when it eases. A single event each, so nothing chatters.
  useOverviewStream((event) => {
    // A server that just restarted answers with the last run's harness rows and says when its own check replaced them.
    if (event.type === "harnesses") {
      void api<Bootstrap>("/api/bootstrap").then((fresh) => setBoot((prev) => (prev ? mergeHarnesses(prev, fresh.harnesses) : prev)), () => undefined);
      return;
    }
    if (event.type !== "pressure") return;
    toasts.push({ key: `pressure:${event.state}`, text: event.state === "warn" ? "The server is under resource pressure — answers may be slow" : "Resource pressure eased", ms: 9000 });
  });
  // Background tabs: a tab whose run ended while another was shown gets a dot.
  // Only a run counts; a harness starting up (Starting → Idle) is no news.
  const busyBefore = useRef(new Set<string>());
  useEffect(() => {
    const busyNow = runningChats(overview.sessions);
    const finished = new Set([...busyBefore.current].filter((id) => !busyNow.has(id) && id !== chatId));
    busyBefore.current = busyNow;
    setTabState((st) => markUnread(st, finished));
    // The same news as a card that opens the chat; two finishes of one chat are one card.
    for (const id of finished) {
      const s = overview.sessions.find((x) => x.liveChatId === id);
      if (s) toasts.push({ key: `done:${id}`, text: noticeText(s, "finished", overview.sessions, overview.workspaces), sessionId: s.id, ms: 8000, kind: "ok" });
    }
    if (finished.size > 0 && document.hidden) chime();
  }, [overview, chatId]);

  // What needs you, from another tab (attention.ts): a count in the title and on the favicon, and a chime.
  const askingIds = useMemo(() => overview.sessions.flatMap((x) => (x.asking && x.liveChatId ? [x.liveChatId] : [])), [overview]);
  // Chats already asking when the page loads are not news; only a new question chimes. The baseline is the
  // first real list: the overview starts empty, and taking that as the baseline made every chat that was
  // already waiting look new the moment the list arrived (a "needs you" card per chat on every page load).
  const askedBefore = useRef<Set<string> | null>(null);
  useEffect(() => {
    if (!sessionsLoaded) return;
    const before = askedBefore.current;
    askedBefore.current = new Set(askingIds);
    if (!before) return;
    const fresh = askingIds.filter((id) => !before.has(id));
    if (fresh.length > 0 && (document.hidden || fresh.some((id) => id !== chatId))) chime();
    for (const id of fresh) {
      const s = id === chatId ? undefined : overview.sessions.find((x) => x.liveChatId === id);
      if (s) toasts.push({ key: `ask:${id}`, text: noticeText(s, "needs you", overview.sessions, overview.workspaces), sessionId: s.id, ms: 12000, kind: "warn" });
    }
  }, [askingIds, sessionsLoaded]);

  // A notice about the chat you are reading is news you already have: opening that chat takes its cards
  // away (they were raised a moment before you arrived, and it is the approval card or the answer itself
  // that needs your eye now).
  const activeSessionId = chat?.sessionId ?? null;
  useEffect(() => {
    if (!activeSessionId) return;
    for (const t of toasts.stack) if (!t.leaving && t.sessionId === activeSessionId) toasts.dismiss(t.id);
  }, [activeSessionId, toasts.stack, toasts.dismiss]);
  useEffect(() => primeAudio(), []);
  const attention = attentionCount(
    askingIds,
    tabState.tabs.flatMap((t) => (t.unread && t.chatId ? [t.chatId] : [])),
  );
  // The browser tab follows what is shown: a room's name, a chat's title, or awui.
  const shownTab = tabState.tabs[tabState.active];
  const roomName = room.roomId ? plainTitle(room.state?.room.name ?? (shownTab?.roomId ? shownTab.title : "")) : "";
  const pageTitle = titleWith(attention, room.roomId ? `${roomName || "Room"} · awui` : chat ? `${plainTitle(chat.title) || "New chat"} · awui` : "awui");
  useEffect(() => {
    document.title = pageTitle;
  }, [pageTitle]);
  // The favicon carries the count too: drawn from the app's icon, put back when nothing is waiting.
  useEffect(() => {
    const icons = [...document.querySelectorAll<HTMLLinkElement>('link[rel="icon"]')];
    for (const link of icons) link.dataset.plain ??= link.href;
    if (attention === 0) {
      for (const link of icons) link.href = link.dataset.plain ?? link.href;
      return;
    }
    let cancelled = false;
    const color = getComputedStyle(document.documentElement).getPropertyValue("--danger").trim() || "#c81e1e";
    void badgedIcon("/icon-192.png", attention, color).then((url) => {
      if (cancelled || !url) return;
      for (const link of icons) link.href = url;
    });
    return () => {
      cancelled = true;
    };
  }, [attention]);

  const changes = useMemo(() => (chat ? collectChanges(chat.items, chat.workspace.path) : []), [chat?.items, chat?.workspace.path]);
  const changedFiles = changes.length;
  /** The header's chat menu is shown (a live chat, not a room); phones fold the header's tools into it. */
  const chatMenu = chat !== null && !room.roomId && chat.status !== "disposed";

  // Runs the shown chat finished: the limits meter re-reads after each.
  const [settledRuns, setSettledRuns] = useState(0);
  const shownStatus = useRef<string | null>(null);
  useEffect(() => {
    const status = chat?.status ?? null;
    if (status === "idle" && shownStatus.current === "running") setSettledRuns((n) => n + 1);
    shownStatus.current = status;
  }, [chat?.status]);
  const { limits, refresh: refreshLimits } = useLimits(Boolean(boot), settledRuns);

  const [openPlace] = useOpenChatsPlace();
  const strip = usePane(stripShown(openPlace, tabState, narrow) ? true : null);
  // The strip can go while the keyboard is in it (Delete on the last tab but one): the message box takes it.
  useEffect(() => {
    if (strip.motion === " is-pane-out" && document.activeElement?.closest(".tab-strip")) focusComposer(25, tabState.tabs[tabState.active]?.chatId ?? undefined);
  }, [strip.motion]);

  // Keep the full overview for chat lookup, search and activity. Only the sidebar opts children out.
  const [shownChildren, setShownChildren] = useState(() => {
    const ids = load<unknown>("sidebarChildren", []);
    return new Set<string>(Array.isArray(ids) ? ids.filter((id) => typeof id === "string") : []);
  });
  const sidebarOverview = useMemo(() => {
    if (!overview.sessions.some(isDelegatedSession)) return overview;
    // The shared inbox normally excludes idle children. Opt them in only on this device.
    const sessions: ProjectSession[] = [];
    for (const session of overview.sessions) {
      if (!isDelegatedSession(session)) sessions.push(session);
      else if (shownChildren.has(session.id)) sessions.push({ ...session, inbox: true });
    }
    return { ...overview, sessions };
  }, [overview, shownChildren]);
  const sidebarAction = useCallback((tab: Pick<Tab, "sessionId" | "chatId">) => {
    const child = overview.sessions.find((s) => s.id === tab.sessionId || (tab.chatId !== null && s.liveChatId === tab.chatId));
    if (!child || !isDelegatedSession(child)) return undefined;
    const shown = shownChildren.has(child.id);
    const toggle = () => {
      const next = new Set(shownChildren);
      if (shown) next.delete(child.id);
      else next.add(child.id);
      setShownChildren(next);
      save("sidebarChildren", [...next]);
    };
    return { shown, toggle };
  }, [overview.sessions, shownChildren]);

  const tabStatus = useCallback(
    (tab: Tab) =>
      chatId !== null && tab.chatId === chatId ? chatStatus : (overview.sessions.find((x) => x.liveChatId !== undefined && x.liveChatId === tab.chatId)?.status ?? null),
    [chatId, chatStatus, overview.sessions],
  );
  const tabAsking = useCallback((tab: Tab) => tab.chatId !== null && askingIds.includes(tab.chatId), [askingIds]);
  const tabHarnessName = useCallback((id: string) => boot?.harnesses.find((h) => h.id === id)?.displayName ?? id, [boot?.harnesses]);

  // ---- opening a chat at once -----------------------------------------------------------

  const titleRef = useRef<HTMLHeadingElement>(null);
  useLayoutEffect(() => {
    if (!chat?.chatId) return;
    // A session title clicked in the rail lands in the header, not in a second copy of itself.
    landTitle("sidebar-title", titleRef.current);
  }, [chat?.chatId]);

  const [viewSwap, setViewSwap] = useState(false);
  /** A live chat working anywhere: what the dashboard's own rows stream from. */
  const anyWorking = useMemo(() => runningChats(overview.sessions).size > 0, [overview.sessions]);

  /**
   * Whether a surface on screen is streaming. A view transition photographs the page, so a run's rows would
   * freeze under the photograph of themselves; every surface that can show one counts, not only the two chats
   * beside the main pane: the Board room's live turn, and the dashboard's working rows while it is open.
   */
  const surfaceStreams = () =>
    isBusy(chat?.status) ||
    isBusy(side?.initial?.status ?? "idle") ||
    isLiveTurn(room.state?.activeTurn ?? null) ||
    (room.state !== null && liveInvocations(room.state).length > 0) ||
    (dashboardOpen && anyWorking);

  /** Swap a whole surface only while nothing on it streams. The marker class leaves when the transition ends. */
  const surfaceSwap = (action: () => void, cardMoves = false) => {
    // Between a chat and a start screen, the one's card glides in from the other's box: a view transition
    // photographs the swap and would hide that glide, so this swap commits plain and the card's own spring carries it.
    const leavingStart = document.querySelector(START_CARD) !== null;
    const transition = viewTransition(() => {
      flushSync(() => {
        setViewSwap(true);
        action();
      });
    }, { busy: surfaceStreams() || leavingStart || cardMoves });
    if (!transition) {
      setViewSwap(false);
      return;
    }
    void transition.finished.finally(() => setViewSwap(false));
  };

  // screen show while the snapshot comes, and the screen fades once the chat has drawn.
  // Each open takes a number, so a slow earlier one landing after a later click is dropped.
  const nav = useRef(0);
  /** The latest thing asked for, a tab or an open: a tab's swap can wait for a frame, and one that has been overtaken by then is dropped. */
  const asked = useRef(0);
  const [splash, setSplash] = useState<{ target: SplashTarget; leaving: boolean } | null>(null);
  const splashFor = (tab: Pick<Tab, "title" | "harnessId" | "workspacePath">): SplashTarget => ({
    title: tab.title || "Chat",
    harnessId: tab.harnessId,
    harnessName: boot?.harnesses.find((h) => h.id === tab.harnessId)?.displayName ?? tab.harnessId,
    project: projectScoped(boot?.harnesses ?? [], tab.harnessId) ? (tab.workspacePath.split(/[\\/]/).filter(Boolean).pop() ?? null) : null,
  });
  /** Start an open: later ones win. With a target, its loading screen shows until showChat. */
  const beginOpen = (target: SplashTarget | null): number => {
    nav.current += 1;
    asked.current += 1;
    setSplashReady(false);
    setSplash(target ? { target, leaving: false } : null);
    return nav.current;
  };
  const [splashReady, setSplashReady] = useState(false);
  useEffect(() => {
    if (!splash?.target || splash.leaving) {
      setSplashReady(false);
      return;
    }
    // One loader per surface, and only after a short wait. The old thread never joins the opening hero.
    const timer = window.setTimeout(() => setSplashReady(true), 150);
    return () => window.clearTimeout(timer);
  }, [splash]);
  useEffect(() => {
    if (!splash?.leaving) return;
    const t = window.setTimeout(() => setSplash(null), 260);
    return () => window.clearTimeout(t);
  }, [splash]);

  /** What opening a session needs: its project (registered with the server again if need be) and its chat, live or resumed from the file. */
  const fetchSession = async (s: ProjectSession, target: WorkspaceInfo, ignoreHerdr = false, reclaim = false): Promise<{ ws: WorkspaceInfo; snapshot: ChatSnapshot }> => {
    const ws = target.id === workspace?.id ? Promise.resolve(target) : api<WorkspaceInfo>("/api/workspaces/open", { body: { path: target.path } });
    if (s.liveChatId) {
      const [opened, snapshot] = await Promise.all([ws, api<ChatSnapshot>(`/api/chats/${s.liveChatId}`)]);
      return { ws: opened, snapshot };
    }
    const opened = await ws;
    const body = { harnessId: s.harnessId, workspaceId: opened.id, sessionId: s.id, ...(ignoreHerdr ? { ignoreHerdr: true } : {}), ...(reclaim ? { reclaim: true } : {}) };
    return { ws: opened, snapshot: await api<ChatSnapshot>("/api/chats/resume", { body }) };
  };

  /**
   * Opens started before the click: on a mouse press (the click lands ~100 ms
   * later), and on hover for a live chat, whose read has no side effects. A
   * resume starts the harness, so it waits for a press. Used once, or dropped.
   */
  const early = useRef(new Map<string, { at: number; result: ReturnType<typeof fetchSession> }>());
  const EARLY_MS = 10_000;
  const warmSession = (s: ProjectSession, why: "hover" | "press") => {
    if (why === "hover" && !s.liveChatId) return;
    // A herdr pane runs it: opening asks first, so nothing starts on the press.
    if (s.herdr && !s.liveChatId) return;
    if (findTab(tabsRef.current, { chatId: s.liveChatId ?? null, sessionId: s.id }) >= 0) return;
    const known = early.current.get(s.id);
    if (known && Date.now() - known.at < EARLY_MS) return;
    const target = overview.workspaces.find((w) => w.id === s.workspaceId);
    if (!target) return;
    const result = fetchSession(s, target);
    // The click reports a failure; one nobody clicks is dropped quietly.
    result.catch(() => undefined);
    early.current.set(s.id, { at: Date.now(), result });
  };
  const takeEarly = (s: ProjectSession) => {
    const known = early.current.get(s.id);
    early.current.delete(s.id);
    return known && Date.now() - known.at < EARLY_MS ? known.result : null;
  };

  // ---- actions -------------------------------------------------------------------------

  const chooseHarness = (id: string) => {
    setHarnessId(id);
    save("harness", id);
    // The Awui harness has no projects; putting it on the home workspace keeps its
    // flat history from filtering to nothing under whatever coding workspace was last.
    if (!projectScoped(boot?.harnesses ?? [], id) && workspace?.path !== boot?.home) {
      void api<WorkspaceInfo>("/api/workspaces/open", { body: { path: boot?.home ?? "/" } }).then(setWorkspace).catch(() => undefined);
    }
  };

  /**
   * The way back to Team: the Awui scope, the saved view written to Team (not only the effective one, so
   * leaving the scope cannot undo it), and that bot's card brought into view. `botId` null lands on Team
   * alone — the palette's Open Team, which keeps whatever bot was last asked for in view.
   */
  const openTeam = (botId: string | null) => {
    chooseHarness("awui");
    writeSidebarView("team");
    // A counter, not the clock alone: two marks pressed in one millisecond must still scroll.
    setTeamFocus((last) => (botId ? { id: botId, at: Math.max(Date.now(), (last?.at ?? 0) + 1) } : last));
  };

  /**
   * The project a bot's task starts in: a harness without projects (Awui) has its home folder, and a coding
   * harness takes the project on screen, else the most recent one used with that harness, else the most
   * recent project this device opened. Null when none of those answers, and the caller opens the folder picker.
   */
  const projectForBot = async (bot: BotProfile): Promise<WorkspaceInfo | null> => {
    if (!projectScoped(boot?.harnesses ?? [], bot.harnessId)) {
      const home = boot?.home;
      return home ? await api<WorkspaceInfo>("/api/workspaces/open", { body: { path: home } }).catch(() => null) : null;
    }
    if (workspace) return workspace;
    const used = overview.sessions.find((s) => s.harnessId === bot.harnessId);
    const last = recent[0];
    const known = (used ? overview.workspaces.find((w) => w.id === used.workspaceId) : null) ?? (last ? overview.workspaces.find((w) => w.path === last) : null);
    if (known) return known;
    return last ? await api<WorkspaceInfo>("/api/workspaces/open", { body: { path: last } }).catch(() => null) : null;
  };

  /**
   * The keyboard in the composer of the chat that just opened. A sheet that asked for the chat hands the focus
   * back on its own, a moment after it unmounts, so this waits for that dialog to be gone first — and leaves
   * the keyboard alone when the dialog on screen is one the person opened. Bounded, so nothing waits forever.
   */
  const focusComposer = (tries = 12, chatId?: string): void => {
    const open = document.querySelector("dialog[open]");
    if (open) {
      if (tries > 0) window.setTimeout(() => focusComposer(tries - 1, chatId), 40);
      return;
    }
    const input = document.querySelector<HTMLElement>('[data-pane="main"] .composer-card .composer-input');
    // The requested chat may still be replacing a held screen or an earlier chat under a slow first commit.
    // Waiting for its identity avoids focusing the old editor as the new one takes over.
    if (!input || (chatId !== undefined && chatRef.current?.chatId !== chatId)) {
      if (tries > 0) window.setTimeout(() => focusComposer(tries - 1, chatId), 40);
      return;
    }
    input.focus();
  };
  /**
   * A bot's new chat in `project` (the caller has switched the scope to the bot's harness): the server creates
   * the chat as that bot, so the session is tagged and the profile's model and mode are set, and the composer
   * takes the focus because the first prompt goes there.
   */
  const openBotChat = async (bot: BotProfile, project: WorkspaceInfo): Promise<void> => {
    const token = beginOpen(null);
    setOpening(true);
    setBanner(null);
    try {
      const ws = await enterWorkspace(project);
      const snapshot = await api<ChatSnapshot>("/api/chats", { body: { harnessId: bot.harnessId, workspaceId: ws.id, botId: bot.id } });
      // A person who went elsewhere while the harness started keeps their screen: the chat takes its own tab.
      if (token === nav.current) showChat(snapshot);
      else setTabState((st) => placeChat(st, snapshot, { newTab: true, background: true }));
      void refreshSessions();
      window.requestAnimationFrame(() => focusComposer(12, snapshot.chatId));
    } catch (e) {
      if (token === nav.current) fail(e);
      setDrawerOpen(false);
    } finally {
      setOpening(false);
    }
  };

  /**
   * Start a task as `bot`, from Team's card or the palette's chooser: its harness becomes the scope, its
   * project is resolved (or picked, when this device knows of none), and the chat opens ready to type in.
   */
  const startBotTask = async (bot: BotProfile): Promise<void> => {
    const harness = boot?.harnesses.find((h) => h.id === bot.harnessId) ?? null;
    if (harness && !harness.available) {
      fail(new Error(`${harness.displayName} is not available${harness.reason ? `: ${harness.reason}` : ""}`));
      return;
    }
    chooseHarness(bot.harnessId);
    const project = await projectForBot(bot);
    if (project) {
      await openBotChat(bot, project);
      return;
    }
    if (!projectScoped(boot?.harnesses ?? [], bot.harnessId)) {
      fail(new Error("The Awui harness has no home folder to start a task in"));
      return;
    }
    // Nothing known to start in: the existing folder picker decides, and the bot's task follows its answer.
    pendingBot.current = bot;
    setPickerError(null);
    setPickerOpen(true);
  };

  /** The by-id form the sidebar uses, so a card hands over its bot's id and not a profile copy. */
  const startBotTaskById = (botId: string): void => {
    const bot = botsList?.find((b) => b.id === botId);
    if (bot) void startBotTask(bot);
  };

  const openWorkspace = async (path: string): Promise<boolean> => {
    setPickerError(null);
    try {
      const ws = await api<WorkspaceInfo>("/api/workspaces/open", { body: { path } });
      setWorkspace(ws);
      setFolderPicks((n) => n + 1);
      setRecent(rememberWorkspace(ws.path));
      setPickerOpen(false);
      // The start screen's chip is the main way in now; picking a folder lands on it, so the drawer closes (as showChat does).
      if (!chatRef.current) {
        setDrawerOpen(false);
        setStartFocus((n) => n + 1);
      }
      // A bot's task that was waiting for a project starts in the one just chosen.
      const bot = pendingBot.current;
      if (bot) {
        pendingBot.current = null;
        void openBotChat(bot, ws);
      }
      return true;
    } catch (e) {
      if (e instanceof ApiError && e.code === "missing_project") setRecent(forgetWorkspace(path));
      setPickerError(errorText(e));
      return false;
    }
  };

  /** Show a chat: in its own tab when it has one, else in the shown tab, or a new tab with `newTab`. */
  /** `keepDrawer`: a tab reattaching (on load, or switched to) leaves the drawer as it is; picking a chat closes it. */
  const showChat = (snapshot: ChatSnapshot, { newTab = false, keepDrawer = false }: { newTab?: boolean; keepDrawer?: boolean } = {}) => {
    // A chat shown while a room's tab was active leaves the room first (its hash would outlive it).
    if (room.roomId) leaveRoom();
    rememberShown();
    setTabState((st) => placeChat(st, snapshot, { newTab }));
    setChat(snapshot);
    // The start screen's tab key is consumed: its draft has become (or lost) this chat.
    startTabKey.current = null;
    setBanner(null);
    setSplash((sp) => (sp ? { ...sp, leaving: true } : sp));
    if (!keepDrawer) setDrawerOpen(false);
  };

  /** Make `ws` the current project, registering it with the server again if needed. */
  const enterWorkspace = async (ws: WorkspaceInfo): Promise<WorkspaceInfo> => {
    if (ws.id === workspace?.id) return ws;
    const opened = await api<WorkspaceInfo>("/api/workspaces/open", { body: { path: ws.path } });
    setWorkspace(opened);
    setRecent(rememberWorkspace(opened.path));
    return opened;
  };

  /** Show the start screen: no chat on screen; the open tabs stay, none active. Nothing starts until a send. */
  const showStart = () => {
    // The dock's box travels with the swap, as newTab's does: the start form lands from where the dock was.
    leaveCard();
    leaveRoom();
    rememberShown();
    setStartSeed(null);
    setRestoreSerial((n) => n + 1);
    startTabKey.current = null;
    setTabState((st) => ({ ...st, active: -1 }));
    setChat(null);
    setHash(null);
    setBanner(null);
    beginOpen(null);
    setDrawerOpen(false);
  };

  /**
   * The strip's +: a tab for a chat nobody has started. The start screen is what the
   * tab shows, and the first prompt fills the same tab in (placeChat takes the shown
   * tab's place, since a draft matches no chat).
   */
  const newTab = (folder = workspace?.path ?? "") => {
    // New tabs share the dock's box with the new start form: outgoing and incoming halves stay the same spring.
    leaveCard();
    leaveRoom();
    rememberShown();
    setStartSeed(null);
    // A screen already showing keeps its instance (and its typed words) unless its key changes: a new tab starts a fresh box.
    setRestoreSerial((n) => n + 1);
    startTabKey.current = null;
    // Placed from the ref, not inside a state updater: React runs an updater later, and the key is read at once.
    const placed = placeTab(tabsRef.current, draftTab(harnessId ?? "", folder), { newTab: true });
    tabsRef.current = placed;
    setTabState(placed);
    startTabKey.current = placed.tabs[placed.active]?.key ?? null;
    setChat(null);
    setHash(null);
    setBanner(null);
    beginOpen(null);
    setDrawerOpen(false);
  };


  /** The tab a start screen's send fills in: the draft tab the strip's + made, or none
   * (the start screen without a tab, a project's +). Kept here, so a create that lands
   * after the user switched tabs fills that same tab in from the background. */
  const startTabKey = useRef<string | null>(null);
  /** A project's +: a fresh draft tab in that folder, preserving the shown chat. */
  const startIn = async (ws: WorkspaceInfo) => {
    const before = workspace;
    // The screen opens on the press, and the server hears about the folder behind it: waiting for that answer left the
    // last chat's box up, where words typed at once were taken for that chat and gone from this one.
    if (ws.id !== before?.id) setWorkspace(ws);
    setFolderPicks((n) => n + 1);
    newTab(ws.path);
    setStartFocus((n) => n + 1);
    if (ws.id === before?.id) return;
    try {
      const opened = await api<WorkspaceInfo>("/api/workspaces/open", { body: { path: ws.path } });
      setWorkspace((now) => (now?.id === ws.id ? opened : now));
      setRecent(rememberWorkspace(opened.path));
    } catch (e) {
      setWorkspace((now) => (now?.id === ws.id ? before : now));
      fail(e);
    }
  };

  /** The sidebar's New chat: the start screen, with the folder picker open over it. */
  const newChatInFolder = () => {
    showStart();
    if (!projectScoped(boot?.harnesses ?? [], harnessId ?? "")) return;
    setPickerError(null);
    setPickerOpen(true);
  };
  // The global shortcut uses the latest folder/harness, not the first render's closure.
  newChatAction.current = newChatInFolder;

  /** The start screen's Send: create the chat, then post the message to its id (the render closure still holds no chat). */
  const [startBusy, setStartBusy] = useState(false);
  const startingRef = useRef(false);
  // A start that landed lets go of the guard only once its swap has rendered. Released in the send's own
  // `finally`, it opened before React drew the chat: on a busy machine a second Enter fell in that gap, found the
  // start screen still holding its words, and made a second chat.
  const releaseStartAfterCommit = useRef(false);
  useEffect(() => {
    if (!releaseStartAfterCommit.current) return;
    releaseStartAfterCommit.current = false;
    startingRef.current = false;
  });
  // One key pair per start attempt: a start retried after a lost answer reuses them, so it can
  // neither make a second chat nor send the prompt twice. Any change to what it would send is a
  // new attempt, with new keys.
  const startAttempt = useRef<{ harness: string; path: string; model: string | null; agent: string | null; thinking: string; text: string; images: PendingImage[]; create: string; send: string } | null>(null);
  // A start's own words, held from the moment its chat is shown until that chat's first prompt has drawn. The
  // snapshot a create returns predates the message, so without the hold the swap is three screens (start,
  // an empty hero, the conversation); with it the start screen stays up and its box and words hand their
  // places to the chat (morph.ts), one commit. `key` keeps the screen from remounting when its seed clears.
  const [landing, setLanding] = useState<{ chatId: string; text: string; images: PendingImage[]; key: string } | null>(null);
  const holding = landing !== null && chat !== null && chat.chatId === landing.chatId && !chat.items.some((i) => i.kind === "user");
  useEffect(() => {
    if (!landing) return;
    if (!holding) {
      setLanding(null);
      return;
    }
    // Never hold forever: a harness that does not echo the prompt falls back to the chat's own hero.
    const timer = window.setTimeout(() => setLanding(null), START_HOLD_MS);
    return () => window.clearTimeout(timer);
  }, [landing, holding]);
  // The start screen's model chip: the harness's models for the folder, read before any chat
  // exists. A pick applies when the chat is created, never to this or the last chat.
  const [startModels, setStartModels] = useState<ModelInfo[]>([]);
  const [startModel, setStartModel] = useState<string | null>(null);
  // The harness's own default for a fresh chat, when it says one: the chip names it instead of "Default model".
  const [startDefault, setStartDefault] = useState<{ model: string; thinkingLevel: string | null } | null>(null);
  // The thinking levels the harness offers a fresh chat, and the one picked here ("" = the harness's default).
  const [startLevels, setStartLevels] = useState<string[]>([]);
  const [startThinking, setStartThinking] = useState<string>("");
  // Primary roles, not worker-agent ids. A null selection deliberately means OpenCode's default.
  const [startAgents, setStartAgents] = useState<AgentInfo[]>([]);
  const [startAgent, setStartAgent] = useState<string | null>(null);
  // The permission modes a fresh chat could start in, the harness's own default, and the pick here (null = the default).
  const [startModes, setStartModes] = useState<PermissionModeInfo[]>([]);
  const [startModeDefault, setStartModeDefault] = useState<string | null>(null);
  const [startPermission, setStartPermission] = useState<string | null>(null);
  const modelFetch = useRef(0);
  const modelsKey = useRef<string | null>(null);
  const loadStartModels = async (forHarness: string, forWs: WorkspaceInfo, refresh = false): Promise<ModelInfo[]> => {
    const seq = ++modelFetch.current;
    try {
      const { models, defaultModel, thinkingLevels, agents, permissionModes, defaultPermissionMode } = await api<{ models: ModelInfo[]; agents?: AgentInfo[]; defaultModel?: { model: string; thinkingLevel: string | null } | null; thinkingLevels?: string[]; permissionModes?: PermissionModeInfo[]; defaultPermissionMode?: string }>(`/api/harnesses/${encodeURIComponent(forHarness)}/models?workspaceId=${encodeURIComponent(forWs.id)}${refresh ? "&refresh=1" : ""}`);
      if (seq === modelFetch.current) {
        setStartModels(models);
        // Only a default that names a model the list actually offers is shown; anything else is no better than "Default model".
        const usable = defaultModel && models.some((m) => m.key === defaultModel.model) ? defaultModel : null;
        setStartDefault(usable);
        setStartLevels(thinkingLevels ?? []);
        // A model the harness no longer lists (another harness, another folder's providers) is no pick.
        setStartModel((picked) => (picked && models.some((m) => m.key === picked) ? picked : null));
        setStartThinking((picked) => (thinkingLevels?.includes(picked) ? picked : ""));
        const roles = agents ?? [];
        setStartAgents(roles);
        setStartAgent((picked) => picked && roles.some((a) => a.id === picked) ? picked : null);
        setStartModes(permissionModes ?? []);
        setStartModeDefault(defaultPermissionMode ?? null);
        setStartPermission((picked) => (picked && permissionModes?.some((m) => m.id === picked) ? picked : null));
      }
      return models;
    } catch {
      if (seq === modelFetch.current) {
        setStartModels([]);
        setStartDefault(null);
        setStartAgents([]);
        setStartLevels([]);
        setStartModes([]);
      }
      return [];
    }
  };
  useEffect(() => {
    // No chip behind a chat, and a chat's start invalidates a list still on its way.
    if (chatId !== null || !harnessId || !workspace) {
      modelFetch.current += 1;
      modelsKey.current = null;
      setStartModels([]);
      setStartDefault(null);
      setStartLevels([]);
      setStartAgents([]);
      setStartAgent(null);
      setStartThinking("");
      setStartModes([]);
      setStartPermission(null);
      return;
    }
    // Another harness or folder: the list on screen belongs to the old one, so drop it (and the
    // pick in it) before asking for the new one, rather than offering models this chat cannot use.
    const key = `${harnessId}\0${workspace.id}`;
    if (modelsKey.current !== key) {
      modelsKey.current = key;
      setStartModels([]);
      setStartModel(null);
      setStartDefault(null);
      setStartLevels([]);
      setStartAgents([]);
      setStartAgent(null);
      setStartThinking("");
      setStartModes([]);
      setStartPermission(null);
    }
    void loadStartModels(harnessId, workspace);
  }, [chatId, harnessId, workspace?.id]);
  const refreshStartModels = async (): Promise<void> => {
    if (!harnessId || !workspace) return;
    await loadStartModels(harnessId, workspace, true);
  };
  const startSend = async (text: string, images: PendingImage[]): Promise<boolean> => {
    stopReading();
    // Two quick presses (a double Enter) must make one chat: the ref guards before state can re-render.
    if (!harnessId || startingRef.current) return false;
    startingRef.current = true;
    const target = !projectScoped(boot?.harnesses ?? [], harnessId ?? "") && boot && boot.home ? ({ id: "__home", path: boot.home, name: "home" } as WorkspaceInfo) : workspace;
    if (!target) {
      startingRef.current = false;
      return false;
    }
    const token = beginOpen(null);
    // A picker left open over the start screen closes before the swap: the glide is the only motion it should show.
    setPickerOpen(false);
    // What the chat's first prompt will read, and which start screen sent it (for the hold above).
    const sent = text || (images.length > 0 ? "Look at the attached image." : " ");
    const startKey = `${startSeed ? "seeded" : "plain"}${restoreSerial ? `:${restoreSerial}` : ""}`;
    // Start ownership belongs to this submission, not whichever view next consumes the shared draft key.
    const originKey = startTabKey.current;
    /** The user went elsewhere and the start failed: words that had no tab get one, so they wait among the open chats. */
    const keepUnsent = () => {
      if (originKey || !hasDraft({ text, images })) return;
      const kept = withDraftTab({ text, images }, startHarness, target.path);
      tabsRef.current = kept;
      setTabState(kept);
    };
    const startHarness = harnessId;
    const prior = startAttempt.current;
    const retry = prior !== null && prior.harness === startHarness && prior.path === target.path && prior.model === startModel && prior.agent === startAgent && prior.thinking === startThinking && prior.text === text && prior.images === images;
    const keys = retry ? prior : { harness: startHarness, path: target.path, model: startModel, agent: startAgent, thinking: startThinking, text, images, create: idempotencyKey(), send: idempotencyKey() };
    startAttempt.current = keys;
    setStartBusy(true);
    setBanner(null);
    let landed = false;
    try {
      const ws = await enterWorkspace(target);
      const body: Record<string, string | boolean> = { harnessId: startHarness, workspaceId: ws.id };
      if (startModel) body.model = startModel;
      if (startThinking) body.thinkingLevel = startThinking;
      // An empty pick from the creation chip is the harness default: send no agent override.
      if (startAgent) body.agent = startAgent;
      const snapshot = await api<ChatSnapshot>("/api/chats", { body, idempotencyKey: keys.create });
      // The permission pick applies to the chat just made, before its first prompt runs; a refusal leaves the harness's own mode.
      if (startPermission && startPermission !== startModeDefault) await api(`/api/chats/${snapshot.chatId}/config`, { method: "PATCH", body: { permissionMode: startPermission } }).catch(() => undefined);
      // A create is never undone by the user going elsewhere while it ran (a tab
      // switch, another open): the chat keeps its tab and its prompt, landing in
      // the background below. startingRef already guarantees one create at a time,
      // so there is nothing to dispose this one against.
      try {
        await api(`/api/chats/${snapshot.chatId}/messages`, {
          body: {
            text: sent,
            mode: "normal",
            ...(images.length > 0 ? { images: images.map(({ mimeType, data }) => ({ mimeType, data })) } : {}),
          },
          idempotencyKey: keys.send,
        });
        startAttempt.current = null;
      } catch (e) {
        // The chat exists but has no message: open it with the text as its draft, so the words are not lost.
        save(`draft.${snapshot.chatId}`, text);
        looseDraft.current = null;
        if (originKey) startDrafts.current.drop(originKey);
        if (token === nav.current) showChat(snapshot);
        else setTabState((current) => placeChat(current, snapshot, { background: true, ...(originKey ? { forKey: originKey } : {}) }));
        fail(e);
        return false;
      }
      setStartSeed(null);
      looseDraft.current = null;
      if (originKey) startDrafts.current.drop(originKey);
      // The chat took the picks; a next New chat starts on the harness's defaults again.
      setStartModel(null);
      setStartAgent(null);
      setStartThinking("");
      setStartPermission(null);
      if (token !== nav.current) {
        // The user went elsewhere while the harness spawned: the chat keeps its tab —
        // the draft that sent it, else a background one after the view — and does not
        // steal the screen or get dropped for the detour.
        const from = originKey;
        // The create snapshot predates the message: read it back once the run has
        // taken it, so the background tab carries its title (and items) at once.
        const fresh = await api<ChatSnapshot>(`/api/chats/${snapshot.chatId}`).catch(() => snapshot);
        setTabState((st) => placeChat(st, fresh, { background: true, ...(from ? { forKey: from } : {}) }));
      } else {
        setLanding({ chatId: snapshot.chatId, text: sent, images, key: startKey });
        // A drawer opened while the harness started was opened on purpose: the chat arrives behind it.
        showChat(snapshot, { keepDrawer: true });
        // The create snapshot predates the message, so it carries neither the title the prompt gives the
        // chat nor its session. Read the chat back once and name its tab: a user who switches tabs before
        // the stream's first snapshot would otherwise keep a tab called "New chat" for a named chat.
        void api<ChatSnapshot>(`/api/chats/${snapshot.chatId}`)
          .then((fresh) => setTabState((st) => syncTab(st, fresh)))
          .catch(() => undefined);
      }
      void refreshSessions();
      landed = true;
      return true;
    } catch (e) {
      if (token !== nav.current) keepUnsent();
      fail(e);
      return false;
    } finally {
      // setStartBusy always schedules a render, so the effect above is sure to run after this one commits.
      if (landed) releaseStartAfterCommit.current = true;
      else startingRef.current = false;
      setStartBusy(false);
    }
  };

  /** An immediate new chat (Ctrl+Alt+Enter from a composer): the start screen is the ordinary path, this one skips it. */
  const newChat = async (target: WorkspaceInfo | null = workspace, { newTab = false, harness, reportFailure = true }: { newTab?: boolean; harness?: string; reportFailure?: boolean } = {}): Promise<ChatSnapshot | null> => {
    // The Awui harness's history is global; a new chat belongs on the home workspace, not wherever a coding chat left the picker.
    if (!projectScoped(boot?.harnesses ?? [], harnessId ?? "") && boot && target?.path !== boot.home) {
      target = boot.home ? ({ id: "__home", path: boot.home, name: "home" } as WorkspaceInfo) : target;
    }
    const harnessKey = harness ?? harnessId;
    if (!target || !harnessKey) return null;
    const token = beginOpen(null);
    setOpening(true);
    setBanner(null);
    try {
      const ws = await enterWorkspace(target);
      const snapshot = await api<ChatSnapshot>("/api/chats", { body: { harnessId: harnessKey, workspaceId: ws.id } });
      if (token !== nav.current) {
        // The user went elsewhere while the harness spawned: the chat keeps its tab
        // (a background one after the view), not dropped for the detour.
        setTabState((st) => placeChat(st, snapshot, { newTab: true, background: true }));
        void refreshSessions();
        return snapshot;
      }
      showChat(snapshot, { newTab });
      void refreshSessions();
      return snapshot;
    } catch (e) {
      // The settings pane owns its inline failure; the composer path reports through the app banner.
      if (token === nav.current && reportFailure) fail(e);
      setDrawerOpen(false);
      return null;
    } finally {
      setOpening(false);
    }
  };

  /** A new native session on the harness's default primary role: model and effort carry only when the
      harness supports them, and the previous chat's explicit role stays untouched. A new session is
      the supported inverse; there is no role-clearing write. */
  const defaultChatBusy = useRef(false);
  const newDefaultChat = async (quiet = false): Promise<void> => {
    if (!chat || defaultChatBusy.current) return;
    const caps = chat.capabilities;
    if (!caps.supportsAgentSelection) return;
    const carry: ConfigPatch = {};
    if (caps.supportsModelSelection && chat.config.model) carry.model = chat.config.model;
    if (caps.supportsThinkingLevel && chat.config.thinkingLevel) carry.thinkingLevel = chat.config.thinkingLevel;
    const previous = chat;
    defaultChatBusy.current = true;
    try {
      // The start-screen path creates the session with no explicit primary agent; the harness's own default applies.
      const created = await newChat(previous.workspace, { newTab: true, harness: previous.harnessId, reportFailure: !quiet });
      if (!created) throw new Error("Could not start a new chat on the harness default.");
      if (carry.model !== undefined || carry.thinkingLevel !== undefined) {
        // A new native session exists; a carry failure is reported, never silently dropped.
        await api(`/api/chats/${created.chatId}/config`, { method: "PATCH", body: carry }).catch((error) => { fail(error); });
      }
      // The old chip/dialog owner is detached with the previous chat. If closing it left focus on
      // body, the new composer is the only sensible owner for the next prompt.
      window.requestAnimationFrame(() => {
        if (document.activeElement === document.body) document.querySelector<HTMLElement>(".composer-card .composer-input")?.focus();
      });
    } finally {
      defaultChatBusy.current = false;
    }
  };

  // The installed app's shortcuts and shares (?new, ?sessions, ?share), and phones' swipe for the drawer.
  useLaunchActions({
    booted: Boolean(boot),
    ready: Boolean(boot && workspace && harnessId),
    hasChat: chat !== null,
    newChat: () => newChat(),
    openSessions: () => setDrawerOpen(true),
    openSettings: (section) => {
      surfaceSwap(() => {
        setSettingsSection(section || undefined);
        setSettingsOpen(true);
      });
    },
    seed: (s) => setStartSeed(s),
  });
  useEdgeSwipe(drawerOpen, setDrawerOpen);

  /**
   * Reattach a tab to its chat, or resume its session once the server no longer
   * holds the chat (a restart, or the idle reaper). A tab with neither is dropped.
   */
  const loadTab = async (tab: Tab) => {
    // A room's tab shows its room; a stale one (its tab gone from the strip) reopens it.
    if (tab.roomId) {
      const at = findRoomTab(tabsRef.current, tab.roomId);
      if (at >= 0) activateTab(at);
      else openRoom(tab.roomId, { title: tab.title, push: false });
      return;
    }
    if (!tab.chatId && !tab.sessionId) {
      // A draft tab (the strip's +): the start screen is what it shows, and it is not a
      // stale tab to close when its chat is gone.
      beginOpen(null);
      setOpening(false);
      // The words typed here before another tab was shown come back with it, and a send fills this tab in.
      const kept = startDrafts.current.get(tab.key);
      setStartSeed(kept ? { text: kept.text, images: kept.images } : null);
      setRestoreSerial((n) => n + 1);
      startTabKey.current = tab.key;
      setChat(null);
      setHash(null);
      setBanner(null);
      if (!tab.workspacePath || tab.workspacePath === workspace?.path) return;
      // By its path, not from the sidebar's list: a tab restored on load is here before that list is.
      const at = nav.current;
      try {
        const opened = await api<WorkspaceInfo>("/api/workspaces/open", { body: { path: tab.workspacePath } });
        if (at !== nav.current) return;
        setWorkspace(opened);
        setRecent(rememberWorkspace(opened.path));
      } catch (error) {
        if (at === nav.current) fail(error);
      }
      return;
    }
    const token = beginOpen(splashFor(tab));
    // Clear the old thread up front; the new session's one loading surface appears after 150 ms.
    setChat(null);
    setBanner(null);
    try {
      if (tab.chatId) {
        try {
          const live = await api<ChatSnapshot>(`/api/chats/${tab.chatId}`);
          if (token !== nav.current) return;
          setWorkspace(live.workspace);
          showChat(live, { keepDrawer: true });
          return;
        } catch (e) {
          if (!(e instanceof ApiError && e.status === 404)) throw e;
        }
      }
      if (token !== nav.current) return;
      if (!tab.sessionId) {
        setSplash(null);
        setTabState((st) => {
          const i = st.tabs.findIndex((t) => t.key === tab.key);
          return i < 0 ? st : closeTab(st, i);
        });
        return;
      }
      const ws = await api<WorkspaceInfo>("/api/workspaces/open", { body: { path: tab.workspacePath } });
      const snapshot = await api<ChatSnapshot>("/api/chats/resume", { body: { harnessId: tab.harnessId, workspaceId: ws.id, sessionId: tab.sessionId } });
      if (token !== nav.current) return;
      setWorkspace(ws);
      showChat(snapshot, { keepDrawer: true });
    } catch (e) {
      if (token !== nav.current) return;
      setSplash(null);
      fail(e);
    } finally {
      if (token === nav.current) setOpening(false);
    }
  };

  const activateTabNow = (index: number) => {
    const tab = tabsRef.current.tabs[index];
    if (!tab) {
      leaveRoom();
      return;
    }
    // A room's tab shows its room through the hash, with no chat to load.
    if (tab.roomId) {
      if (index === tabsRef.current.active && room.roomId === tab.roomId) return;
      rememberShown();
      setTabState((st) => ({ active: index, tabs: st.tabs.map((t, i) => (i === index && t.unread ? { ...t, unread: undefined } : t)) }));
      beginOpen(null);
      setOpening(false);
      setChat(null);
      setBanner(null);
      openRoomHash(tab.roomId, { push: false });
      return;
    }
    leaveRoom();
    if (index === tabsRef.current.active && chat?.chatId === tab.chatId) return;
    rememberShown();
    setTabState((st) => ({ active: index, tabs: st.tabs.map((t, i) => (i === index && t.unread ? { ...t, unread: undefined } : t)) }));
    const cached = tabCache.current.get(tab.key);
    if (cached && cached.chatId === tab.chatId && cached.status !== "disposed") {
      beginOpen(null);
      setOpening(false);
      setWorkspace(cached.workspace);
      setChat(cached);
      setBanner(null);
      return;
    }
    void loadTab(tab);
  };

  const activateTab = (index: number) => {
    const tab = tabsRef.current.tabs[index];
    // A draft tab shows the start screen, whose card is the dock's at another place, as a chat's is the start screen's.
    const toStart = tab !== undefined && !tab.chatId && !tab.sessionId && !tab.roomId;
    if (toStart || document.querySelector(START_CARD)) leaveCard();
    const ask = ++asked.current;
    surfaceSwap(() => {
      if (ask === asked.current) activateTabNow(index);
    }, toStart);
  };

  /** Closed tabs, newest last, for Alt+Shift+T (the browser keeps Ctrl+Shift+T). */
  const closedTabs = useRef<Tab[]>([]);
  const reopenClosedTab = () => {
    const last = closedTabs.current[closedTabs.current.length - 1];
    if (last) reopenTab(last);
  };
  const reopenTab = (popped: Tab) => {
    closedTabs.current = closedTabs.current.filter((t) => t.key !== popped.key);
    // Back unpinned, whatever it was: it is not among the pinned ones at the left any more.
    const tab = { ...popped, pinned: undefined };
    const open = findTab(tabsRef.current, tab);
    if (open >= 0) {
      activateTab(open);
      return;
    }
    rememberShown();
    const words = isDraft(tab) ? startDrafts.current.get(tab.key) : null;
    if (words) startDrafts.current.set(tab.key, words);
    const at = Math.max(tabsRef.current.active + 1, pinnedCount(tabsRef.current.tabs));
    const next = { tabs: [...tabsRef.current.tabs.slice(0, at), tab, ...tabsRef.current.tabs.slice(at)], active: at };
    tabsRef.current = next;
    setTabState(next);
    void loadTab(tab);
  };

  /** Reorder the strip (a drag, or Alt+Shift+←/→); the shown tab stays the shown tab. */
  const moveTabTo = (from: number, to: number) => {
    const next = moveTab(tabsRef.current, from, to);
    tabsRef.current = next;
    setTabState(next);
  };
  const pinTabAt = (index: number, pinned: boolean) => {
    const next = setPinned(tabsRef.current, index, pinned);
    tabsRef.current = next;
    setTabState(next);
  };

  const closeTabAt = (index: number) => {
    const closing = tabsRef.current.tabs[index];
    if (!closing) return;
    // A room's tab closes locally: there is no chat to dispose, and the shown
    // room's hash must go before its neighbour (or the start screen) takes over.
    if (closing.roomId) {
      // The hash may already name the page's room before the hook's state catches up.
      if (closing.roomId === room.roomId || closing.roomId === roomIdFromHash()) {
        openRoomHash(null);
        setChat(null);
      }
      finishClosedTab(closing);
      return;
    }
    if (isDraft(closing)) {
      const draft = startDrafts.current.get(closing.key);
      const named = { ...closing, title: draftTitle(draft) };
      finishClosedTab(named);
      if (hasDraft(draft)) toasts.push({ key: `closed-draft:${closing.key}`, text: draft.text.trim() === "" ? "Unsent chat closed." : `Unsent chat “${named.title}” closed.`, action: { label: "Undo", run: () => stableReopenTab(named) }, kind: "undo", ms: 12_000 });
      return;
    }
    // A closed tab only puts its chat away: a run goes on, and the server lets go of an idle chat after half an hour.
    // One where nothing was ever said has nothing to come back to, so its harness is let go of now.
    const state = closing.chatId === null ? null : closing.chatId === chat?.chatId ? chat : (tabCache.current.get(closing.key) ?? null);
    if (state && releaseUnused(state)) {
      finishClosedTab(closing, { forget: true });
      return;
    }
    const asking = tabAsking(closing);
    const running = isBusy(closing.chatId === chat?.chatId ? chat?.status : tabStatus(closing));
    finishClosedTab(closing);
    if (asking || running) {
      const title = plainTitle(closing.title) || "New chat";
      toasts.push({ key: `put-away:${closing.key}`, text: asking ? `“${title}” is still waiting for your answer.` : `“${title}” keeps running.`, action: { label: "Reopen", run: () => stableReopenTab(closing) }, ms: 8000 });
    }
  };
  /** Stop a tab's chat for good, from its menu. Read fresh from the server: a background tab's own copy is as old as its last visit. */
  const stopTabAt = async (index: number) => {
    const tab = tabsRef.current.tabs[index];
    if (!tab?.chatId) return;
    if (tab.chatId === chat?.chatId) {
      await closeChat(chat);
      return;
    }
    try {
      await closeChat(await api<ChatSnapshot>(`/api/chats/${tab.chatId}`));
    } catch (e) {
      if (e instanceof ApiError && e.status === 404) finishClosedTab(tab);
      else fail(e);
    }
  };
  const finishClosedTab = (closing: Tab, { forget = false }: { forget?: boolean } = {}) => {
    const words = isDraft(closing) && hasDraft(startDrafts.current.get(closing.key));
    if (!forget && (closing.chatId || closing.sessionId || words)) {
      const kept = [...closedTabs.current.filter((t) => t.key !== closing.key), closing];
      for (const gone of kept.slice(0, -10)) startDrafts.current.drop(gone.key);
      closedTabs.current = kept.slice(-10);
    }
    tabCache.current.delete(closing.key);
    if (words) startDrafts.current.park(closing.key);
    else startDrafts.current.drop(closing.key);
    const before = tabsRef.current;
    const after = closeTab(before, before.tabs.findIndex((t) => t.key === closing.key));
    if (after === before) return;
    tabsRef.current = after;
    setTabState(after);
    const oldActive = before.tabs[before.active];
    if (oldActive && after.tabs[after.active]?.key === oldActive.key) return;
    const next = after.tabs[after.active];
    if (next) activateTab(after.active);
    else {
      leaveCard();
      // The start screen that comes back belongs to no tab, and not to the draft just closed.
      startTabKey.current = null;
      if (words) {
        setStartSeed(null);
        setRestoreSerial((n) => n + 1);
      }
      beginOpen(null);
      setChat(null);
      setHash(null);
    }
  };

  // A page that goes away while words sit on the start screen with no tab: they are stored as the shown draft tab, so
  // the reload opens on them. A page brought back from the browser's cache still has its box, and drops that copy.
  const leftWith = useRef<string | null>(null);
  const pageHandler = useRef<(e: PageTransitionEvent) => void>(() => {});
  pageHandler.current = (e) => {
    if (e.type === "pageshow") {
      if (!e.persisted || !leftWith.current) return;
      startDrafts.current.drop(leftWith.current);
      leftWith.current = null;
      saveTabs(tabsRef.current);
      return;
    }
    if (chatRef.current || startingRef.current || startTabKey.current || !hasDraft(looseDraft.current)) return;
    const kept = withDraftTab(looseDraft.current, harnessId ?? "", workspace?.path ?? "");
    leftWith.current = kept.tabs[kept.tabs.length - 1]?.key ?? null;
    saveTabs({ ...kept, active: kept.tabs.length - 1 });
  };
  useEffect(() => {
    const on = (e: PageTransitionEvent) => pageHandler.current(e);
    window.addEventListener("pagehide", on);
    window.addEventListener("pageshow", on);
    return () => {
      window.removeEventListener("pagehide", on);
      window.removeEventListener("pageshow", on);
    };
  }, []);

  // Browser Back/Forward: the URL names the target, so the tabs follow it. Each
  // hash write in this app uses pushState/replaceState plus a synthetic
  // hashchange, which fires no popstate, so only real traversal reaches here.
  const popHandler = useRef<() => void>(() => {});
  popHandler.current = () => {
    const hashRoom = roomIdFromHash();
    if (hashRoom) {
      const at = findRoomTab(tabsRef.current, hashRoom);
      if (at >= 0) activateTab(at);
      else openRoom(hashRoom, { push: false });
      return;
    }
    const hashChat = chatIdFromHash();
    if (hashChat) {
      // Followed while the page is still starting: the start opens it, and opening it here too would show it in both panes.
      if (!linkRead.current) return;
      const at = tabsRef.current.tabs.findIndex((t) => t.chatId === hashChat || t.sessionId === hashChat);
      if (at >= 0) {
        activateTab(at);
        return;
      }
      // A key no open tab holds: resolve it (a live chat id, or the stable session id a
      // reopen moved to a new chat id). A key nothing answers to renders inert.
      void openChatKey(hashChat);
      return;
    }
    // No room in the URL any more: a room tab leaves for the chat tab it came
    // from (or the nearest one), and only the start screen is left when there is none.
    const active = tabsRef.current.tabs[tabsRef.current.active];
    if (!active?.roomId) return;
    const fallback = nonRoomTabToShow(tabsRef.current, lastNonRoomTabKey.current ?? originTabKey.current);
    if (fallback >= 0) activateTab(fallback);
    else showStart();
  };
  useEffect(() => {
    const onPop = () => popHandler.current();
    window.addEventListener("popstate", onPop);
    return () => window.removeEventListener("popstate", onPop);
  }, []);

  // Back and forward through the chats shown (Ctrl+[ and Ctrl+], as in an editor).
  const visits = useRef<{ list: Tab[]; at: number; moving: boolean }>({ list: [], at: -1, moving: false });
  useEffect(() => {
    if (!chat) return;
    const v = visits.current;
    const here = v.list[v.at];
    if (here && (here.chatId === chat.chatId || (chat.sessionId !== null && here.sessionId === chat.sessionId))) return;
    if (v.moving) {
      v.moving = false;
      return;
    }
    const tab = tabsRef.current.tabs[tabsRef.current.active];
    const entry: Tab = tab && tab.chatId === chat.chatId ? tab : { key: `v${Date.now()}`, chatId: chat.chatId, sessionId: chat.sessionId, harnessId: chat.harnessId, workspacePath: chat.workspace.path, title: chat.title };
    v.list = [...v.list.slice(0, v.at + 1), entry].slice(-50);
    v.at = v.list.length - 1;
  }, [chat?.chatId]);
  const stepVisits = (step: -1 | 1) => {
    const v = visits.current;
    const target = v.list[v.at + step];
    if (!target) return;
    v.at += step;
    v.moving = true;
    const open = findTab(tabsRef.current, target);
    if (open >= 0) activateTab(open);
    else {
      const shown = tabsRef.current.tabs[tabsRef.current.active];
      void loadTab({ ...target, key: shown?.key ?? target.key });
    }
  };

  // A shown chat the server dropped (restart, idle reaper) comes back through its tab's session.
  const resumedGone = useRef(new Set<string>());
  useEffect(() => {
    if (!chat?.gone) return;
    const tab = tabsRef.current.tabs[tabsRef.current.active];
    if (!tab || tab.chatId !== chat.chatId || !tab.sessionId || resumedGone.current.has(chat.chatId)) return;
    resumedGone.current.add(chat.chatId);
    void loadTab({ ...tab, chatId: null });
  }, [chat?.gone]);

  // On load, the shown tab reattaches unless the URL already names a chat; a room
  // hash (a deep link) or a room tab restores that room instead.
  // A launch that writes something new (the home-screen's New chat, a share, a prompt link) keeps the start screen:
  // the restored chat would land over it. Read at mount, since the launch drops its query once it has run.
  const [fresh] = useState(() => launchStartsFresh(window.location.search));
  const restored = useRef(false);
  useEffect(() => {
    if (!boot || restored.current) return;
    restored.current = true;
    const hashRoom = roomIdFromHash();
    const tab = tabsRef.current.tabs[tabsRef.current.active];
    if (hashRoom) openRoom(hashRoom, { push: false });
    else if (fresh && !chatIdFromHash()) setTabState((st) => ({ ...st, active: -1 }));
    else if (tab?.roomId && !chatIdFromHash()) openRoom(tab.roomId, { title: tab.title, push: false });
    else if (tab && !chatIdFromHash()) void loadTab(tab);
  }, [boot]);

  // Opening a chat while a room is shown leaves the room: the URL names one target,
  // and the chat's own hash write (replaceState) never reports a hashchange.
  const lastChatId = useRef<string | null>(null);
  useEffect(() => {
    const id = chat?.chatId ?? null;
    const previous = lastChatId.current;
    lastChatId.current = id;
    if (id !== null && id !== previous && room.roomId) leaveRoom();
  }, [chat?.chatId, room.roomId]);

  /**
   * A chat's second opinions: read when the chat is shown, and again every few seconds
   * while a card waits for the other agent's reply (that reply lands in its own chat,
   * which this tab's stream says nothing about).
   */
  const opinionChatId = chat?.chatId ?? null;
  const loadOpinions = useCallback(
    async (chatId: string) => {
      try {
        const body = await api<{ opinions: SecondOpinion[] }>(`/api/chats/${chatId}/second-opinion`);
        setOpinions(body.opinions);
      } catch {
        // No opinions yet, or none readable: the transcript simply has no cards.
      }
    },
    [],
  );
  useEffect(() => {
    setOpinions([]);
    if (opinionChatId) void loadOpinions(opinionChatId);
  }, [opinionChatId, loadOpinions]);
  const waitingOpinions = opinions.some((opinion) => opinion.report === null);
  useEffect(() => {
    if (!opinionChatId || !waitingOpinions) return;
    // Pauses while the tab is hidden, and reads once on return.
    return startAlignedTimer(() => void loadOpinions(opinionChatId), 4000);
  }, [opinionChatId, waitingOpinions, loadOpinions]);

  /**
   * Put a chat that has just arrived beside the main one, or in the main column where there is no room for two; true when
   * it went beside. The width is read here, not from `wide`: every caller awaited the chat, and a window narrowed
   * meanwhile has already closed its side pane, so a chat sent there would show nowhere.
   */
  const showBeside = (snapshot: ChatSnapshot, { newTab = true }: { newTab?: boolean } = {}): boolean => {
    if (!window.matchMedia(SPLIT_QUERY).matches) {
      showChat(snapshot, { newTab });
      return false;
    }
    activateWork("side");
    setSide((v) => ({ initial: snapshot, n: (v?.n ?? 0) + 1 }));
    return true;
  };

  /** Open a chat beside the main one: `s` at once, or the pane's picker. */
  const openBeside = async (s?: ProjectSession) => {
    if (!s) {
      return setSide((v) => { activateWork("side"); return { initial: null, n: (v?.n ?? 0) + 1 }; });
    }
    const target = overview.workspaces.find((w) => w.id === s.workspaceId);
    if (!target) return;
    try {
      const { snapshot } = await fetchSession(s, target);
      showBeside(snapshot);
    } catch (e) {
      fail(e);
    }
  };
  /** The split button and the palette: shut the chat beside, bring back one parked behind a pane, or open the pane. */
  const toggleBeside = () => {
    if (sideShown) return setSide(null);
    if (!side) return void openBeside();
    activateWork("side");
    setSide({ ...side });
  };
  /** A new chat for the pane beside, in the shown chat's harness and project. */
  const besideHarness = chat?.harnessId ?? harnessId;
  const besideWorkspace = chat?.workspace ?? workspace;
  const newChatBeside = async (): Promise<ChatSnapshot> => {
    const snapshot = await api<ChatSnapshot>("/api/chats", { body: { harnessId: besideHarness, workspaceId: besideWorkspace?.id } });
    void refreshSessions();
    return snapshot;
  };
  /** Let go of a chat where nothing was ever said, or drafted: its harness has nothing to come back to. */
  const releaseUnused = (state: ChatState): boolean => {
    if (state.status !== "idle" || state.items.length > 0 || state.side || load(`draft.${state.chatId}`, "") !== "") return false;
    void disposeChat(state.chatId).then(refreshSessions, () => undefined);
    return true;
  };
  /** Swap the two: the mounted side pane adopts the former main, then both targets change. */
  const makeMain = (beside: ChatState) => {
    const was = chat;
    mainDraft.current?.();
    sideDraft.current?.();
    setSide((v) => v ? { initial: was && was.status !== "disposed" ? was : null, n: v.n + 1 } : v);
    setWorkspace(beside.workspace);
    showChat(beside);
  };

  /**
   * Show another chat by id — a delegated child, or the parent a child names: beside this one where
   * there is room (both are chats like any other), else in a tab of its own, since a phone has one
   * column and there is no second pane to put it in.
   */
  const openChatById = async (chatId: string) => {
    try {
      const snapshot = await api<ChatSnapshot>(`/api/chats/${chatId}`);
      showBeside(snapshot);
    } catch (e) {
      fail(e);
    }
  };

  /** A completed transfer opens its proxy in the main chat, as a local handoff's result does. */
  const openContinuedChat = async (chatId: string, given?: ChatSnapshot): Promise<void> => {
    const snapshot = given ?? await api<ChatSnapshot>(`/api/chats/${chatId}`);
    showChat(snapshot);
    setWorkspace(snapshot.workspace);
    void refreshSessions();
  };

  /** Fetch the work a continued-on chat did on the linked computer back as one ref (its menu and its notice row both ask). */
  const bringBack = async (chatId = chat?.chatId): Promise<void> => {
    if (!chatId || bringBackBusy) return;
    setBringBackBusy(true);
    try {
      const result = await api<{ ref: string; size?: number }>(`/api/chats/${encodeURIComponent(chatId)}/bring-back`, { body: {} });
      setMenuOpen(false);
      toasts.push({ key: `brought-back:${chatId}`, text: broughtBackText(result), kind: "ok", ms: 8000 });
    } catch (e) {
      setMenuOpen(false);
      fail(e);
    } finally {
      setBringBackBusy(false);
    }
  };
  /** A `#chat=` deep link's key: a live chat id, or the stable session id (chat-link.ts).
   *  A key nothing answers to renders inert: the hash clears, the start screen shows, no error. */
  const openChatKey = async (key: string) => {
    const target = await resolveChatKey(key);
    const snapshot = target ? await linkedSnapshot(target) : null;
    if (!snapshot) {
      setHash(null);
      showStart();
      return;
    }
    showBeside(snapshot, { newTab: false });
  };

  /** A delegated task's child chat, from the panel above the composer. */
  const openDelegated = async (task: DelegatedTaskView) => {
    if (task.childChatId !== null) await openChatById(task.childChatId);
  };

  /** Stop a delegated task from the panel; the row changes when the server's `task` event lands. */
  const cancelDelegated = async (task: DelegatedTaskView) => {
    try {
      await api(`/api/chats/${task.parentChatId}/tasks/${task.id}/cancel`, { body: {} });
    } catch (e) {
      fail(e);
    }
  };

  /** `workspace`: the session's project, when the caller knows it (a search reaches sessions the sidebar's list may not hold). */
  const openSession = async (
    s: ProjectSession,
    { newTab = false, workspace: known, ignoreHerdr = false, reclaim = false }: { newTab?: boolean; workspace?: WorkspaceInfo; ignoreHerdr?: boolean; reclaim?: boolean } = {},
  ) => {
    leaveRoom();
    // Opening it here is reading it: no toast, the dot just goes. Awaited, so the
    // overview refresh that opening triggers cannot land first and put it back.
    if (s.unread) {
      const mark = await api<SessionMarkState>("/api/sessions/marks", { body: { sessionId: s.id, unread: false } }).catch(() => null);
      if (mark) markSession(s.id, mark);
      void refreshSessions();
    }
    const open = findTab(tabsRef.current, { chatId: s.liveChatId ?? null, sessionId: s.id });
    if (open >= 0) {
      activateTab(open);
      setDrawerOpen(false);
      return;
    }
    // A herdr pane runs its harness: a resume here would be a second writer, so ask (HerdrDialog).
    if (s.herdr && !s.liveChatId && !ignoreHerdr) {
      setHerdrAsk({ s: { ...s, herdr: s.herdr }, newTab, ...(known ? { workspace: known } : {}) });
      setDrawerOpen(false);
      return;
    }
    // A handover locked this session (its resume line was copied for a terminal): resuming
    // it here during the handover would be a second writer, so ask (HandoverDialog).
    if (s.handover && !s.liveChatId && !reclaim) {
      setHandoverAsk({ s: { ...s, handover: s.handover }, newTab, ...(known ? { workspace: known } : {}) });
      setDrawerOpen(false);
      return;
    }
    const target = known ?? overview.workspaces.find((w) => w.id === s.workspaceId);
    if (!target) return;
    // Its tab and loading screen first; the snapshot fills the same tab in.
    const tab = { chatId: s.liveChatId ?? null, sessionId: s.id, harnessId: s.harnessId, workspacePath: target.path, title: s.title };
    const token = beginOpen(splashFor(tab));
    rememberShown();
    const before = tabsRef.current;
    // The draft the user is composing in (a start screen's tab) is never taken
    // over: opening a past session beside it keeps the new chat they are about
    // to start. Anything else still takes the shown tab's place.
    const composing = startTabKey.current !== null && before.active >= 0 && before.tabs[before.active]?.key === startTabKey.current;
    const placed = placeTab(before, tab, { newTab: newTab || composing });
    tabsRef.current = placed;
    setTabState(placed);
    setDrawerOpen(false);
    setOpening(true);
    setBanner(null);
    try {
      const { ws, snapshot } = await (takeEarly(s) ?? fetchSession(s, target, ignoreHerdr, reclaim)).catch((e: unknown) => {
        // The list can still call a chat live that was closed a moment ago: its file is all there is, so open that.
        if (!s.liveChatId || s.herdr || s.handover || !(e instanceof ApiError && e.status === 404) || token !== nav.current) throw e;
        const { liveChatId: _closed, ...filed } = s;
        return fetchSession(filed, target, ignoreHerdr, reclaim);
      });
      if (token !== nav.current) return;
      if (ws.id !== workspace?.id) {
        setWorkspace(ws);
        setRecent(rememberWorkspace(ws.path));
      }
      showChat(snapshot);
    } catch (e) {
      if (token !== nav.current) return;
      setSplash(null);
      // The tab goes back to what it showed.
      if (tabsRef.current === placed) {
        tabsRef.current = before;
        setTabState(before);
      }
      fail(e);
      void refreshSessions();
    } finally {
      if (token === nav.current) setOpening(false);
    }
  };

  /** A notification was clicked: show its chat, or resume its session once the server no longer holds the chat. */
  const openNote = async (note: PushNote) => {
    if (note.roomId) {
      openRoom(note.roomId);
      return;
    }
    if (!note.chatId) return;
    const tab = findTab(tabsRef.current, { chatId: note.chatId, sessionId: note.sessionId });
    if (tab >= 0) {
      activateTab(tab);
      return;
    }
    const token = beginOpen(null);
    try {
      const live = await api<ChatSnapshot>(`/api/chats/${note.chatId}`);
      if (token !== nav.current) return;
      setWorkspace(live.workspace);
      showChat(live, { newTab: true });
    } catch (e) {
      if (token !== nav.current) return;
      const session = note.sessionId ? overview.sessions.find((x) => x.id === note.sessionId) : undefined;
      if (session) void openSession(session, { newTab: true });
      else fail(e);
    }
  };
  const openNoteRef = useRef(openNote);
  openNoteRef.current = openNote;
  const { notify, toggleNotify, testNotify } = useNotifications(Boolean(boot), (note) => void openNoteRef.current(note));

  // The server skips a notification for a chat or room some tab visibly focuses (src/server/presence.ts).
  usePresenceReporting(Boolean(boot), room.roomId ? null : chatId, room.roomId ?? null);
  const send = async (text: string, mode: SendMode, images: ImageAttachment[] = [], options: { compactFirst?: boolean; attachments?: string[]; idempotencyKey?: string } = {}): Promise<boolean> => {
    stopReading();
    if (!chat) return false;
    // A side-chat command comes before the send mode, the images, and the attachments: a `/btw` typed
    // while this chat runs must start a side chat, never be steered into this one (B2).
    const side = sideCommand(text);
    if (side) {
      const attached = attachmentFields(images, options.attachments);
      if (!side.arg && Object.keys(attached).length > 0) {
        fail(new Error(SIDE_NEEDS_QUESTION));
        return false;
      }
      return sideAsk(side, attached);
    }
    const command = mode === "normal" && images.length === 0 && (options.attachments?.length ?? 0) === 0 ? appCommand(text) : null;
    if (command) return runAppCommand(command.name, command.arg);
    try {
      await api(`/api/chats/${chat.chatId}/messages`, {
        body: {
          text,
          mode,
          ...attachmentFields(images, options.attachments),
          ...(options.compactFirst ? { compactFirst: true } : {}),
        },
        ...(options.idempotencyKey ? { idempotencyKey: options.idempotencyKey } : {}),
      });
      setBanner(null);
      return true;
    } catch (e) {
      fail(e);
      return false;
    }
  };

  const refreshModels = async (): Promise<void> => {
    if (!chat) return;
    try {
      // The new list arrives as a config event.
      await api(`/api/chats/${chat.chatId}/models/refresh`, { body: {} });
    } catch (e) {
      fail(e);
    }
  };

  /** /new, /compact [focus], /rename <title>: the app's own commands, for every harness. */
  const runAppCommand = async (name: string, arg: string): Promise<boolean> => {
    if (!chat) return false;
    try {
      if (name === "new") {
        showStart();
        return true;
      }
      else if (name === "compact") await api(`/api/chats/${chat.chatId}/compact`, { body: arg ? { instructions: arg } : {} });
      else if (name === "rename") {
        if (arg) await api(`/api/chats/${chat.chatId}/rename`, { body: { name: arg } });
        else setRenameOpen(true);
      }
      return true;
    } catch (e) {
      fail(e);
      return false;
    }
  };

  const stop = () => {
    if (!chat) return;
    setChat((prev) => (prev && prev.status !== "idle" ? { ...prev, status: "stopping" } : prev));
    api(`/api/chats/${chat.chatId}/abort`, { body: {} }).catch((e: unknown) => fail(e));
  };

  /** Branch the chat after its Nth turn into a new session, and open the copy. */
  const forkChat = async (through: number): Promise<void> => {
    if (!chat) return;
    try {
      showChat(await api<ChatSnapshot>(`/api/chats/${chat.chatId}/fork`, { body: { through } }));
    } catch (e) {
      fail(e);
    }
  };

  /** Put files back as they were before turn `through`; the banner offers to put them back again. */
  const restoreFiles = async (through: number, paths: string[], alsoFork: boolean): Promise<void> => {
    if (!chat) return;
    const chatId = chat.chatId;
    try {
      const done = await api<CheckpointRestored>(`/api/chats/${chatId}/checkpoints/${through}/restore`, { body: { paths } });
      setRestoreTurn(null);
      const n = done.files.length;
      const putBack = async () => {
        try {
          await api<CheckpointRestored>(`/api/chats/${chatId}/checkpoints/put-back`, { body: { tree: done.undo, paths: done.files.map((f) => f.path) } });
          setBanner({ level: "info", text: `Put ${n} ${n === 1 ? "file" : "files"} back as they were` });
        } catch (e) {
          fail(e);
        }
      };
      if (alsoFork) await forkChat(through - 1);
      setBanner({
        level: "info",
        text: `Undid changes to ${n} ${n === 1 ? "file" : "files"} from turn ${through} on${alsoFork ? ", and forked the chat before it" : ". The agent was not told"}`,
        action: { label: "Put back", run: () => void putBack() },
      });
    } catch (e) {
      setRestoreTurn(null);
      fail(e);
    }
  };

  /**
   * Retry or edit prompt `through`: replaced in place where the harness can
   * (Hermes), else run in a branch from before it (a fork; a fresh chat for
   * the first prompt), keeping the model. `undoFiles` first puts the files
   * back as they were before that prompt.
   */
  const rerun = async (through: number, item: UserItem, text: string, undoFiles: boolean): Promise<boolean> => {
    if (!chat) return false;
    const from = chat;
    try {
      if (undoFiles && from.checkpoints.includes(through)) {
        const preview = await api<CheckpointPreview>(`/api/chats/${from.chatId}/checkpoints/${through}`);
        if (preview.files.length > 0) await api(`/api/chats/${from.chatId}/checkpoints/${through}/restore`, { body: { paths: preview.files.map((f) => f.path) } });
      }
      const images = item.images?.length ? await sentAttachments(item.images) : [];
      const withImages = images.length > 0 ? { images } : {};
      if (from.capabilities.supportsRewind) {
        await api(`/api/chats/${from.chatId}/rewind`, { body: { turn: through, text, ...withImages } });
        setBanner(undoFiles ? { level: "info", text: `Undid the file changes from message ${through} on` } : null);
        return true;
      }
      const next =
        through > 1
          ? await api<ChatSnapshot>(`/api/chats/${from.chatId}/fork`, { body: { through: through - 1 } })
          : await api<ChatSnapshot>("/api/chats", { body: { harnessId: from.harnessId, workspaceId: from.workspace.id } });
      const patch: ConfigPatch = {};
      if (from.capabilities.supportsModelSelection && from.config.model && next.config.model !== from.config.model && next.config.models.some((m) => m.key === from.config.model)) {
        patch.model = from.config.model;
      }
      if (from.capabilities.supportsThinkingLevel && from.config.thinkingLevel && next.config.thinkingLevel !== from.config.thinkingLevel) {
        patch.thinkingLevel = from.config.thinkingLevel;
      }
      const mode = from.config.permissionMode;
      if (from.capabilities.supportsPermissionMode && mode && next.config.permissionMode !== mode && next.config.permissionModes?.some((m) => m.id === mode)) {
        patch.permissionMode = mode;
      }
      if (patch.model || patch.thinkingLevel || patch.permissionMode) await api(`/api/chats/${next.chatId}/config`, { method: "PATCH", body: patch }).catch(() => undefined);
      showChat(next);
      await api(`/api/chats/${next.chatId}/messages`, { body: { text, mode: "normal", ...withImages } });
      setBanner({
        level: "info",
        text: `Branched from before message ${through}${undoFiles ? ", with its file changes undone" : ""}; the original chat is still in the sidebar`,
      });
      void refreshSessions();
      return true;
    } catch (e) {
      fail(e);
      return false;
    }
  };

  /**
   * Continue this chat in another harness, the way the dialog chose; the draft (if any) seeds its first turn.
   * It throws what the server said, for the dialog to show beside the chat it left unchanged; `key` is the
   * confirmation's own, so a retry after a lost answer returns the same new chat.
   */
  const handoffChat = async (harnessId: string, draft: string, opts: HandoffOptions, key: string): Promise<void> => {
    if (!chat) return;
    const prompt = draft.trim() ? draft : undefined;
    let result: HandoffResult;
    try {
      result = await api<HandoffResult>(`/api/chats/${chat.chatId}/handoff`, { body: handoffRequestBody(harnessId, opts, prompt), idempotencyKey: key });
    } catch (e) {
      // It went through and the new chat has closed since: the list is where it is now.
      if (e instanceof ApiError && e.code === "handoff_chat_gone") void refreshSessions();
      throw e;
    }
    // The new chat says where it came from (the server's own notice, at its top), and this one says where it went.
    showChat(result.snapshot);
    void refreshSessions();
  };

  /** Shares this chat as an expiring guest link; the URL is shown once for copying. */
  const shareChat = async (): Promise<void> => {
    if (!chat?.sessionId) return;
    setShareBusy(true);
    try {
      const native = chat.sessionId.includes(":") ? chat.sessionId.slice(chat.sessionId.indexOf(":") + 1) : chat.sessionId;
      const out = await api<{ url: string }>(`/api/guests/${chat.harnessId}/${encodeURIComponent(native)}`, { body: { workspaceId: chat.workspace.id } });
      setShareUrl(out.url);
      setMenuOpen(false);
    } catch (e) {
      fail(e);
    } finally {
      setShareBusy(false);
    }
  };
  const answer = async (requestId: string, a: InteractionAnswer, denialReason?: string) => {
    if (!chat) return;
    try {
      await api(`/api/chats/${chat.chatId}/requests/${encodeURIComponent(requestId)}`, { body: { answer: a, ...(denialReason ? { denialReason } : {}) } });
    } catch (e) {
      // 409 = already resolved (another client answered): drop the card and say
      // so quietly. Any other failure may still be pending: keep the card.
      const resolved = e instanceof ApiError && e.status === 409;
      fail(e, resolved ? "info" : "error");
      if (resolved) setChat((prev) => (prev ? { ...prev, pending: prev.pending.filter((p) => p.id !== requestId) } : prev));
    }
  };

  const configure = async (patch: ConfigPatch) => {
    if (!chat) return;
    try {
      await api(`/api/chats/${chat.chatId}/config`, { method: "PATCH", body: patch });
    } catch (e) {
      throw e;
    }
  };

  /** A fresh harness process on the same session (after a config, skill, or MCP change). */
  const restartChat = async () => {
    if (!chat) return;
    try {
      showChat(await api<ChatSnapshot>(`/api/chats/${chat.chatId}/restart`, { method: "POST" }));
    } catch (e) {
      fail(e);
    }
  };
  /** A fresh session seeded from this chat's transcript (the rotation offer), opened beside as its own tab. */
  const rotateChat = async () => {
    if (!chat) return;
    try {
      showChat((await api<RotateResult>(`/api/chats/${chat.chatId}/rotate`, { body: {} })).snapshot, { newTab: true });
    } catch (e) {
      fail(e);
    }
  };

  /** Ask another harness about a turn; its reply runs in an ordinary chat, opened beside this one. */
  const askOpinion = async (harness: string, ask: string) => {
    if (!chat || opinionTurn === null) return;
    const turn = opinionTurn;
    const result = await api<SecondOpinionResult>(`/api/chats/${chat.chatId}/second-opinion`, { body: { turn, harness, ...(ask ? { ask } : {}) } });
    setOpinions((list) => [result.opinion, ...list.filter((opinion) => opinion.id !== result.opinion.id)]);
    setOpinionTurn(null);
    showBeside(result.snapshot);
  };

  /** Ask the form's side question: the answer arrives in a chat of its own, opened beside this one. */
  const askSideThread = async (question: string, pick: SidePickBody) => {
    if (!chat || sideForm === null) return;
    const result = await api<SideThreadResult>(`/api/chats/${chat.chatId}/side`, { body: { ...(sideForm.turn !== null ? { turn: sideForm.turn } : {}), question, ...pick }, idempotencyKey: idempotencyKey() });
    setSideForm(null);
    showBeside(result.snapshot);
  };

  /**
   * `/btw [question]` and `/side [question]`: a new side chat in the parent's own harness, or the
   * most recently used one when the command has no question (none yet: the form asks for one). It opens beside this chat on a wide
   * window and in a new tab on a narrow one; the parent keeps running either way.
   */
  const sideAsk = async (command: { name: "btw" | "side"; arg: string }, attached: ReturnType<typeof attachmentFields> = {}): Promise<boolean> => {
    if (!chat) return false;
    try {
      const result = await api<SideThreadResult>(`/api/chats/${chat.chatId}/side`, {
        body: command.arg ? { question: command.arg, ...attached } : {},
        // A retried create asks for the same child; an open has nothing to duplicate.
        ...(command.arg ? { idempotencyKey: idempotencyKey() } : {}),
      });
      setBanner(null);
      showBeside(result.snapshot);
      return true;
    } catch (e) {
      if (e instanceof ApiError && e.code === "no_side_thread") {
        setSideForm({ turn: null });
        return true;
      }
      fail(e);
      return false;
    }
  };

  const compact = async () => {
    setMenuOpen(false);
    if (!chat) return;
    try {
      await api(`/api/chats/${chat.chatId}/compact`, { body: {} });
    } catch (e) {
      fail(e);
    }
  };

  /** Mark changes show an Undo (and Ctrl+Z) while their card does. */
  const showToast = (text: string, undo: () => void) => toasts.push({ key: "undo", text, ms: 8000, action: { label: "Undo", run: undo }, kind: "undo" });
  /**
   * Taking a starter team back, now through the toast or later from the room's own form: its room is archived (Board
   * has no room delete) and exactly the bots the template created are deleted. A failure is said, not swallowed,
   * and the record stays so the removal can be asked for again.
   */
  const removeStarter = async (created: StarterCreated) => {
    const { failedBots, roomFailed } = await removeStarterTeam(created, starterTeamIo());
    void refreshBots();
    void refreshRooms();
    if (failedBots.length === 0 && !roomFailed) forgetStarterTeam(created.roomId);
    else fail(new Error(`The starter team was only partly removed: ${failedBots.length} of ${created.botIds.length} bots${roomFailed ? " and its room" : ""} could not be.`));
  };
  const undoToast = toasts.stack.find((t) => t.action && !t.leaving);

  const searchWorkspace = chat?.workspace ?? workspace;
  // A file link's hover preview reads from the same project the viewer opens in.
  useEffect(() => {
    setPreviewWorkspace(searchWorkspace?.id ?? null);
  }, [searchWorkspace?.id]);
  keysRef.current = {
    step: (step) => stepVisits(step),
    reopen: () => reopenClosedTab(),
    closeShown: () => {
      // A pinned tab has no ✕ and stays until it is unpinned.
      const at = tabsRef.current.active;
      if (at >= 0 && !tabsRef.current.tabs[at]?.pinned) closeTabAt(at);
    },
    undo: undoToast?.action
      ? () => {
          undoToast.action?.run();
          toasts.dismiss(undoToast.id);
        }
      : null,
    search: () => searchWorkspace && setSearchOpen(true),
    searchAll: () => setChatSearch((q) => (q === null ? "" : null)),
  };

  const markSessionAs = async (s: ProjectSession, change: MarkChange) => {
    const before: SessionMarkState = {
      ...(s.pinned ? { pinned: true } : {}),
      ...(s.archived ? { archived: true } : {}),
      ...(s.settled ? { settled: true } : {}),
      ...(s.snoozedUntil ? { snoozedUntil: s.snoozedUntil } : {}),
    };
    try {
      markSession(s.id, await api<SessionMarkState>("/api/sessions/marks", { body: { sessionId: s.id, ...change } }));
      showToast(markToast(change, s.title), () => {
        void api<SessionMarkState>("/api/sessions/marks", { body: { sessionId: s.id, ...before, replace: true } }).then(
          (mark) => markSession(s.id, mark),
          (e: unknown) => fail(e),
        );
      });
    } catch (e) {
      fail(e);
    }
  };

  /** One change for a selection: one bulk call, one toast, and an undo that puts each back. */
  const markMany = async (ids: string[], change: MarkChange) => {
    if (ids.length === 0) return;
    const before = ids.map((id) => overview.sessions.find((x) => x.id === id));
    try {
      const result = await api<{ marks: Record<string, SessionMarkState> }>("/api/sessions/marks/bulk", { body: { ids, ...change } });
      for (const [id, mark] of Object.entries(result.marks)) markSession(id, mark);
      showToast(`${ids.length} ${ids.length === 1 ? "session" : "sessions"} updated`, () => {
        // A bulk replace cannot restore different before-marks, so undo is one call each.
        ids.forEach((id, index) => {
          const s = before[index];
          const mark: SessionMarkState = {
            ...(s?.pinned ? { pinned: true } : {}),
            ...(s?.archived ? { archived: true } : {}),
            ...(s?.settled ? { settled: true } : {}),
            ...(s?.snoozedUntil ? { snoozedUntil: s.snoozedUntil } : {}),
          };
          void api<SessionMarkState>("/api/sessions/marks", { body: { sessionId: id, ...mark, replace: true } })
            .then((restored) => markSession(id, restored))
            .catch(() => undefined);
        });
      });
    } catch (e) {
      fail(e);
    }
  };

  const exportChat = () => {
    setMenuOpen(false);
    if (!chat) return;
    const name = boot?.harnesses.find((h) => h.id === chat.harnessId)?.displayName ?? chat.harnessId;
    downloadText(exportFileName(chat.title), chatMarkdown(chat, name));
  };

  /**
   * The shared look, as Settings saves it: config.yml's theme (and, for a scheme, `theme_scheme`), for every
   * device. It shows here before the save answers, and goes back if the save is refused.
   */
  const chooseTheme = async (option: ThemeOption) => {
    const before = boot ? { theme: boot.ui.theme, themeScheme: boot.ui.themeScheme } : null;
    const scheme = option.theme === "base16";
    if (option.entry) {
      servedScheme.current = option.themeScheme;
      setThemeInfo(entryInfo(option.entry));
    }
    setBoot((b) => (b ? { ...b, ui: { ...b.ui, theme: option.theme, ...(scheme ? { themeScheme: option.themeScheme } : {}) } } : b));
    try {
      const next = await api<ServerSettings>("/api/settings", { method: "PUT", body: { theme: option.theme, ...(scheme ? { themeScheme: option.themeScheme } : {}) } });
      setBoot((b) => (b ? { ...b, ui: { ...b.ui, theme: next.values.theme, themeScheme: next.values.themeScheme } } : b));
      if (scheme) void refreshTheme();
    } catch (e) {
      if (before) setBoot((b) => (b ? { ...b, ui: { ...b.ui, ...before } } : b));
      void refreshTheme();
      fail(e);
    }
  };

  /** The first-run screens closed: what they saved (nothing when skipped) is what the page shows from here. */
  const setupDone = async (saved: ServerSettings | null) => {
    setSetupAgain(false);
    setBoot((b) => (b ? { ...b, setup: undefined, ...(saved ? { ui: { ...b.ui, theme: saved.values.theme, sidebarLayout: saved.values.sidebarLayout } } : {}) } : b));
    if (!saved) return;
    // The answer is the one this browser follows too, over a switch it may have kept from before.
    followSidebarLayout();
    try {
      const fresh = await api<Bootstrap>("/api/bootstrap");
      setBoot((b) => (b ? { ...b, harnesses: fresh.harnesses, startHarness: fresh.startHarness } : b));
      const current = fresh.harnesses.find((h) => h.id === harnessId);
      const first = fresh.harnesses.find((h) => h.enabled !== false && h.available);
      if (first && (!current?.available || current.enabled === false)) chooseHarness(first.id);
    } catch (e) {
      fail(e);
    }
  };

  /** Settings at Appearance, where the theme library is managed. */
  const openThemeSettings = () => {
    surfaceSwap(() => {
      setSettingsSection("look");
      setSettingsOpen(true);
      setDrawerOpen(false);
    });
  };

  const paletteItems = (): PaletteItem[] => {
    if (!boot) return [];
    const items: PaletteItem[] = [];
    const harnessName = (id: string) => boot.harnesses.find((h) => h.id === id)?.displayName ?? id;
    const busy = chat ? isBusy(chat.status) : false;
    const idle = chat ? chat.status === "idle" || chat.status === "error" : false;
    const waitIdle = idle ? undefined : "Wait until the agent is idle";
    // Three sections in the order the palette draws them: the chat you are in, the work around it
    // (its project, its other sessions), then the app itself.
    items.push({ id: "new", section: "Chat", label: "New chat", hint: workspace?.name, run: () => showStart() });
    items.push({
      id: "new-tab",
      section: "Chat",
      label: "New chat in a new tab",
      disabled: newChatDisabled ?? undefined,
      searchOnly: true,
      run: newTab,
    });
    if (chat && chat.status !== "disposed") {
      if (busy) items.push({ id: "stop", section: "Chat", label: "Stop", run: stop });
      if (chat.capabilities.supportsRename) items.push({ id: "rename", section: "Chat", label: "Rename chat", run: () => setRenameOpen(true) });
      items.push({
        id: "chat-link",
        section: "Chat",
        label: "Copy chat link",
        hint: "A link that reopens this chat",
        keywords: "share url deep link",
        run: () => void navigator.clipboard?.writeText(chatLink(window.location.origin, chatLinkKey(chat))),
      });
      if (chat.capabilities.supportsCompact) items.push({ id: "compact", section: "Chat", label: "Compact context", disabled: chat.status === "idle" ? undefined : "Wait until the agent is idle", run: () => void compact() });
      items.push({ id: "restart", section: "Chat", label: "Restart agent session", hint: "New process, same conversation", disabled: chat.status === "idle" || chat.status === "error" ? undefined : "Wait until the agent is idle", run: () => void restartChat() });
      items.push({ id: "review", section: "Chat", label: "Review changes", hint: changedFiles > 0 ? `${changedFiles} ${changedFiles === 1 ? "file" : "files"}` : undefined, disabled: changedFiles > 0 ? undefined : "No files changed yet", run: () => setReviewOpen(true) });
      items.push({
        id: "timeline",
        section: "Chat",
        label: "File timeline",
        hint: chat.checkpoints.length > 0 ? `${chat.checkpoints.length} ${chat.checkpoints.length === 1 ? "checkpoint" : "checkpoints"}` : undefined,
        keywords: "checkpoints compare history diff",
        disabled: chat.checkpoints.length > 0 ? undefined : "No checkpoints yet (one is taken before each prompt in a git repository)",
        run: () => setTimelineOpen(true),
      });
      // The chat on screen has a find of its own, and its key was the one binding no palette row named.
      items.push({ id: "find", section: "Chat", label: "Find in this chat", hint: shortcutHint("find"), keys: true, keywords: "search conversation transcript", disabled: hasTurns ? undefined : "Nothing to find yet", run: () => setFindAsk({ query: "", nonce: Date.now(), sessionId: chat.sessionId ?? "", chatId: chat.chatId }) });
      if (!chat.side) items.push({ id: "side", section: "Chat", label: "New side chat…", keywords: "btw side question ask beside model", disabled: hasTurns ? undefined : "Send a message first", run: () => setSideForm({ turn: null }) });
      items.push({ id: "export", section: "Chat", label: "Export as Markdown", disabled: hasTurns ? undefined : "Nothing to export yet", run: exportChat });
      items.push({ id: "close", section: "Chat", label: isBusy(chat.status) ? "Stop and close chat" : "Close chat", run: () => void closeChat() });
    }
    items.push({
      id: "beside",
      section: "Chat",
      label: sideShown ? "Close the chat beside" : "Open a chat beside this one",
      hint: "split",
      keywords: "split side by side compare two",
      disabled: wide ? undefined : "Needs a wider window",
      run: toggleBeside,
    });
    if (chat && chat.status !== "disposed" && chat.capabilities.supportsModelSelection) {
      for (const m of chat.config.models) {
        items.push({ id: `m:${m.key}`, section: "Chat", label: m.name, hint: m.provider, keywords: m.key, searchOnly: true, current: m.key === chat.config.model, disabled: waitIdle, run: () => void configure({ model: m.key }) });
      }
    }
    if (chat && chat.status !== "disposed" && chat.capabilities.supportsThinkingLevel) {
      for (const level of chat.config.thinkingLevels) {
        items.push({ id: `t:${level}`, section: "Chat", label: `Thinking: ${level}`, searchOnly: true, current: level === chat.config.thinkingLevel, disabled: waitIdle, run: () => void configure({ thinkingLevel: level }) });
      }
    }
    // Mid-run too, unlike model and thinking.
    if (chat && chat.status !== "disposed" && chat.capabilities.supportsPermissionMode) {
      for (const mode of chat.config.permissionModes ?? []) {
        items.push({
          id: `p:${mode.id}`,
          section: "Chat",
          label: `Permissions: ${mode.label}`,
          keywords: `${mode.id} ${mode.description}`,
          searchOnly: true,
          current: mode.id === chat.config.permissionMode,
          run: () => void configure({ permissionMode: mode.id }),
        });
      }
    }

    if (workspace) {
      items.push({ id: "worker-plan", section: "Work", label: "Worker plan…", hint: "Edit tasks, dependencies, and write scopes; only confirm starts workers", searchOnly: true, run: () => setWorkerPlanOpen(true) });
      items.push({ id: "worktrees", section: "Work", label: "Worktrees…", hint: "Create or open an isolated checkout", searchOnly: true, run: () => setWorktreeOpen(true) });
      items.push({ id: "terminal", section: "Work", label: "Terminal", hint: workspace.name, searchOnly: true, run: () => openTool("terminal") });
      items.push({ id: "github", section: "Work", label: "GitHub and pull requests…", hint: workspace.name, searchOnly: true, run: () => openTool("github") });
      items.push({ id: "compare", section: "Work", label: "Compare agents in isolated worktrees…", disabled: available.length < 2 ? "Need two available harnesses" : undefined, searchOnly: true, run: () => setCompareOpen(true) });
      items.push({ id: "races", section: "Work", label: "Races: compare a prompt's results…", searchOnly: true, run: () => setRacesOpen({ raceId: null }) });
    }
    // The other chats open here, by name: the only place to search an unsent one.
    tabState.tabs.forEach((tab, i) => {
      if (i === tabState.active) return;
      const label = plainTitle(tab.title) || "New chat";
      items.push({ id: `open:${tab.key}`, section: "Work", label: `Open chat: ${label}`, hint: isDraft(tab) ? "Not sent yet" : tab.roomId ? "Room" : harnessName(tab.harnessId), keywords: "tab switch", searchOnly: true, run: () => activateTab(i) });
    });
    // Pinned first, then newest; the eight at the top show before anything is typed.
    const sessions = [...overview.sessions.filter((x) => x.pinned), ...overview.sessions.filter((x) => !x.pinned)];
    sessions.forEach((x, i) => {
      const project = overview.workspaces.find((w) => w.id === x.workspaceId)?.name ?? "";
      items.push({
        id: `s:${x.id}`,
        section: "Work",
        label: x.title,
        hint: project,
        keywords: `${harnessName(x.harnessId)}${x.pinned ? " pinned" : ""}${x.archived ? " archived" : ""}`,
        searchOnly: i >= 8 || x.archived,
        current: (chat?.sessionId !== null && chat?.sessionId === x.id) || (x.liveChatId !== undefined && x.liveChatId === chat?.chatId),
        run: () => void openSession(x),
      });
    });
    items.push({ id: "open-file", section: "Work", label: "Open a file…", hint: searchWorkspace?.name, keywords: "view read go to", disabled: searchWorkspace ? undefined : "Choose a project first", run: () => { activateWork("work"); setViewer({ request: null }); } });
    items.push({
      id: "search",
      section: "Work",
      label: "Search in project",
      hint: shortcutHint("search"), keys: true,
      disabled: searchWorkspace ? undefined : "Choose a project first",
      run: () => setSearchOpen(true),
    });
    items.push({ id: "search-all", section: "Work", label: "Browse sessions", hint: shortcutHint("history-search"), keys: true, keywords: "search every chat history find old sessions resume", run: () => setChatSearch("") });
    items.push({ id: "folder", section: "Work", label: "Choose project folder…", run: () => setPickerOpen(true) });
    items.push({ id: "prompts", section: "Work", label: "Saved prompts…", hint: "#", keys: true, keywords: "templates snippets", run: () => setPromptsOpen({}) });
    if (memoryStatus?.enabled) items.push({ id: "memory", section: "Work", label: "Memory", hint: "Your shared note book", keywords: "remember chapters notes project knowledge", run: () => setMemoryOpen(true) });
    items.push({ id: "routines", section: "Work", label: "Routines…", hint: "scheduled prompts", keywords: "schedule cron jobs recurring", run: () => setRoutinesOpen(true) });
    // The command palette keeps New room reachable when the empty section is hidden.
    items.push({ id: "new-room", section: "Work", label: "New room", run: () => setRoomEditor({ mode: "create" }) });
    items.push({ id: "dashboard", section: "Work", label: "All work…", hint: "needs you · working · done", keywords: "agent dashboard board kanban overview agents progress", run: () => surfaceSwap(() => setDashboardOpen(true)) });
    // A task started as a bot: the Team card's own action, reached from the keyboard. It asks which bot
    // because one palette entry cannot; the chooser is the sheet drawn at the app's end.
    items.push({
      id: "new-task-with-bot",
      section: "Work",
      label: "New task with a bot…",
      hint: "pick a bot",
      keywords: "bot agents team start task new chat",
      disabled: botsList === null ? "Loading bots…" : botsList.length === 0 ? "Create a bot in Team first" : undefined,
      run: () => setBotTaskOpen(true),
    });
    const awui = boot.harnesses.find((h) => h.id === "awui");
    items.push({
      id: "open-team",
      section: "Work",
      label: "Open Team",
      hint: "bots, their threads, rooms",
      keywords: "bot agents team rooms board",
      disabled: awui?.available ? undefined : (awui?.reason ?? "The Awui harness is not installed"),
      run: () => openTeam(null),
    });

    items.push({ id: "usage", section: "App", label: "Usage across chats", hint: "tokens, cost", keywords: "spend dashboard stats", run: () => setUsageOpen(true) });
    for (const h of offered) {
      items.push({
        id: `h:${h.id}`,
        section: "App",
        label: `Harness: ${h.displayName}`,
        hint: "for new chats",
        searchOnly: true,
        current: h.id === harnessId,
        disabled: h.available ? undefined : (h.reason ?? "Not available"),
        run: () => chooseHarness(h.id),
      });
    }
    // Each theme with its swatch; the highlighted one shows on the page until the palette moves on or closes.
    for (const option of themeChoices) {
      const look = optionLook(option);
      items.push({
        id: `theme:${option.key}`,
        section: "App",
        label: `Theme: ${option.label}`,
        hint: option.note ?? "every device",
        keywords: option.entry ? "base16 scheme" : undefined,
        searchOnly: true,
        current: option.key === themeKey,
        icon: <ThemeSwatch option={option} size="sm" />,
        preview: () => previewTheme(look.mode, look.info),
        run: () => void chooseTheme(option),
      });
    }
    // The way back from a dragged header: offered only once something has moved.
    if (headerOrder.custom) items.push({ id: "header-order-reset", section: "App", label: "Reset the header's icon order", keywords: "rearrange toolbar icons default", searchOnly: true, run: headerOrder.reset });
    items.push({ id: "settings", section: "App", label: "Settings", run: () => surfaceSwap(() => setSettingsOpen(true)) });
    items.push({ id: "shortcuts", section: "App", label: "Keyboard shortcuts", hint: shortcutHint("shortcuts"), keys: true, keywords: "keys help", run: () => setShortcutsOpen(true) });
    items.push({ id: "sidebar", section: "App", label: collapsed ? "Show sidebar" : "Hide sidebar", searchOnly: true, run: () => collapseSidebar(!collapsed) });
    items.push({ id: "back", section: "App", label: "Back to the previous chat", hint: shortcutHint("back"), keys: true, searchOnly: true, disabled: visits.current.at > 0 ? undefined : "Nothing before this", run: () => stepVisits(-1) });
    items.push({ id: "forward", section: "App", label: "Forward to the next chat", hint: shortcutHint("forward"), keys: true, searchOnly: true, disabled: visits.current.at < visits.current.list.length - 1 ? undefined : "Nothing after this", run: () => stepVisits(1) });
    items.push({ id: "reopen", section: "App", label: "Reopen closed tab", hint: shortcutHint("reopen"), keys: true, disabled: closedTabs.current.length ? undefined : "No tab closed yet", searchOnly: true, run: reopenClosedTab });
    // Mod+Z undoes the pin, archive or snooze whose toast is still up; the row names it while it is there.
    items.push({ id: "undo-mark", section: "App", label: "Undo the last change", hint: shortcutHint("undo-mark"), keys: true, keywords: "pin archive snooze settle", disabled: undoToast ? undefined : "Nothing to undo", searchOnly: true, run: () => { undoToast?.action?.run(); if (undoToast) toasts.dismiss(undoToast.id); } });
    const shownTab = tabState.tabs[tabState.active];
    if (shownTab) {
      items.push({
        id: "pin-tab",
        section: "App",
        label: shownTab.pinned ? "Unpin tab" : "Pin tab",
        hint: "this tab",
        keywords: "tabs keep left strip",
        searchOnly: true,
        run: () => pinTabAt(tabState.active, !shownTab.pinned),
      });
    }
    items.push({ id: "reload-app", section: "App", label: "Reload the app", hint: "after an update", keywords: "refresh update deploy new build", run: () => void reloadApp() });
    items.push({ id: "pair", section: "App", label: "Pair a phone", searchOnly: true, run: () => setPairOpen(true) });
    items.push({ id: "theme:manage", section: "App", label: "Manage themes…", hint: "upload, make, edit", keywords: "base16 scheme theme library", searchOnly: true, run: () => openThemeSettings() });
    return items;
  };

  const closeChat = async (snapshot = chat) => {
    setMenuOpen(false);
    if (!snapshot) return;
    if (isBusy(snapshot.status)) {
      setClosingChat(snapshot);
      return;
    }
    await disposeAndClose(snapshot);
  };

  /** Dispose a chat. One the server no longer has (reaped idle, or a restart) is already closed. */
  const disposeChat = async (chatId: string) => {
    try {
      await api(`/api/chats/${chatId}/dispose`, { body: {} });
    } catch (e) {
      if (!(e instanceof ApiError && e.status === 404)) throw e;
    }
  };

  /**
   * Discard a side chat: the server hides its native session and closes the writer, then its tab
   * goes. The files it changed were never checkpointed, which the confirmation says.
   */
  const discardSideChat = async (snapshot: ChatState) => {
    if (!snapshot.side) return;
    try {
      // The side chat discards itself: its own chat id is the one this tab holds.
      await api(`/api/chats/${snapshot.chatId}/side`, { method: "DELETE" });
    } catch (e) {
      fail(e);
      return;
    }
    resumedGone.current.add(snapshot.chatId);
    const index = tabsRef.current.tabs.findIndex((t) => t.chatId === snapshot.chatId);
    if (index >= 0) finishClosedTab(tabsRef.current.tabs[index]!);
    else if (snapshot.chatId === chat?.chatId) {
      setChat(null);
      setHash(null);
    }
  };

  /**
   * Open one row of the Side chats rail: the parent-scoped route attaches to a live child or
   * resumes its session with its own attachment. Wide: beside this chat. Narrow: a new tab, and
   * the context sheet closes so the parent stays where it was.
   */
  const openSide = async (side: SideChatSummary) => {
    if (!chat) return;
    try {
      const result = await api<SideThreadResult>(`/api/chats/${chat.chatId}/side`, { body: { sideId: side.id } });
      if (!showBeside(result.snapshot)) setContextSheet(false);
    } catch (e) {
      fail(e);
    }
  };

  const disposeAndClose = async (snapshot: ChatState, handedOver = false) => {
    setClosingBusy(true);
    resumedGone.current.add(snapshot.chatId);
    try {
      // A genuine failure is not an "already gone" success: keep the tab and
      // pending request visible so the user can resolve or retry it.
      if (!handedOver) await disposeChat(snapshot.chatId);
      setClosingChat(null);
      for (const paste of releasePastes(snapshot.chatId)) {
        await api(`/api/chats/${snapshot.chatId}/pastes/${paste.id}`, { method: "DELETE" }).catch(() => undefined);
      }
      const index = tabsRef.current.tabs.findIndex((t) => t.chatId === snapshot.chatId);
      if (index >= 0) finishClosedTab(tabsRef.current.tabs[index]!);
      else {
        if (snapshot.chatId === chat?.chatId) {
          setChat(null);
          setHash(null);
        }
      }
      void refreshSessions();
      const title = snapshot.title || "New chat";
      if (snapshot.sessionId && !handedOver) {
        const s = overview.sessions.find((item) => item.id === snapshot.sessionId);
        if (s) toasts.push({
          key: `closed:${snapshot.chatId}`,
          text: `“${title}” closed. The harness kept its session file.`,
          action: { label: "Reopen session", run: () => void openSession(s, { workspace: snapshot.workspace }) },
          ms: 30_000,
        });
      }
    } catch (e) {
      fail(e);
    } finally {
      setClosingBusy(false);
    }
  };

  // ---- render ---------------------------------------------------------------------------

  const collapsed = sidebarCollapsed || (narrow && !openedWhileNarrow && (boot?.ui.autocollapseSidebar ?? true));
  // Wide enough to keep a 44 px rail when folded; narrower, the sidebar hides completely.
  const railed = collapsed && rail;

  // Above the early returns: a hook must run on every render.
  const resumable = chat?.capabilities.supportsResumeCommand && chat.sessionId ? { harnessId: chat.harnessId, sessionId: chat.sessionId, workspaceId: chat.workspace.id } : null;
  const { resume, why: noResume } = useResumeCommand(menuOpen ? resumable : null);
  const copyResume = () => {
    if (!resume) return;
    setMenuOpen(false);
    void copyResumeCommand(resume).then((text) =>
      setBanner({
        level: "info",
        text: resume.held ? `${text} — the session is handed over: sending here is blocked until it is reclaimed.` : text,
        ...(resume.live ? { action: { label: "Hand to terminal", run: () => {
          if (!resumable || !chat) return;
          // Handover disposes the writer before the HTTP response. Its SSE event must
          // not reopen the session while the CLI is taking ownership.
          resumedGone.current.add(chat.chatId);
          void api<{ command: string }>("/api/sessions/handover", { body: { ...resumable } }).then(async ({ command }) => {
            await disposeAndClose(chat, true);
            setBanner({ level: "info", text: `${command} — handed to the terminal; bring it back from the session list.` });
          }).catch((error: unknown) => {
            resumedGone.current.delete(chat.chatId);
            fail(error);
          });
        } } } : {}),
      }),
    );
  };

  // Stable props for the memoized sidebar, rail, and tab strip: the streaming chat state must not redraw them.
  const stableMarkMany = useLatestCallback((ids: string[], change: MarkChange) => { void markMany(ids, change); });
  const stableOpenRoom = useLatestCallback((id: string) => { openRoom(id); });
  const stableNewRoom = useLatestCallback(() => setRoomEditor({ mode: "create" }));
  const stableRefreshRooms = useLatestCallback(() => { void refreshRooms(); });
  const stableNewBot = useLatestCallback(() => setBotEditor({ botId: null }));
  const stableStarterTeam = useLatestCallback(() => setStarterTeamOpen(true));
  const stableStartTask = useLatestCallback((botId: string) => startBotTaskById(botId));
  const stableOpenBot = useLatestCallback((botId: string) => openTeam(botId));
  const stableOpenSession = useLatestCallback((s: ProjectSession, newTab: boolean) => { leaveRoom(); void openSession(s, { newTab }); });
  const stableWarmSession = useLatestCallback((s: ProjectSession, why: "hover" | "press") => warmSession(s, why));
  const stableOpenBeside = useLatestCallback((s: ProjectSession) => { leaveRoom(); void openBeside(s); });
  const stableMarkSession = useLatestCallback((s: ProjectSession, change: MarkChange) => { void markSessionAs(s, change); });
  const stableReclaimSession = useLatestCallback((s: ProjectSession) => { void openSession(s, { reclaim: true }); });
  const stableReorderSessions = useLatestCallback((harnessId: string, workspaceId: string, ids: string[]) => {
    const before = overview.orders?.[`${harnessId}:${workspaceId}`];
    orderSessions(`${harnessId}:${workspaceId}`, ids);
    api<{ ids: string[] }>("/api/sessions/order", { body: { harnessId, workspaceId, ids } }).catch((e: unknown) => {
      orderSessions(`${harnessId}:${workspaceId}`, before ?? []);
      fail(e);
    });
  });
  const stableNotice = useLatestCallback((text: string) => setBanner({ level: "info", text }));
  const stableRefresh = useLatestCallback(() => { void refreshSessions(); });
  const stableSettings = useLatestCallback(() => { setSettingsOpen(true); setDrawerOpen(false); });
  const stableOpenAwuiSettings = useLatestCallback(() => { setSettingsSection("awui"); setSettingsOpen(true); setDrawerOpen(false); });
  const stableClose = useLatestCallback(() => setDrawerOpen(false));
  const stableCollapse = useLatestCallback(() => collapseSidebar(true));
  const stableHarness = useLatestCallback((id: string) => chooseHarness(id));
  const stableNewChat = useLatestCallback(() => newChatInFolder());
  const stableNewChatIn = useLatestCallback((ws: WorkspaceInfo) => { void startIn(ws); });
  const stableSearchAll = useLatestCallback((q: string) => { setChatSearch(q); setDrawerOpen(false); });
  const stableExpand = useLatestCallback(() => collapseSidebar(false));
  const stableSearch = useLatestCallback(() => setPaletteOpen(true));
  const stableBrowse = useLatestCallback(() => setChatSearch(""));
  const stableUsage = useLatestCallback(() => setUsageOpen(true));
  const stableUsageInDrawer = useLatestCallback(() => { setUsageOpen(true); setDrawerOpen(false); });
  const stableRailSettings = useLatestCallback(() => setSettingsOpen(true));
  const stableOpenSessionRail = useLatestCallback((s: ProjectSession) => { leaveRoom(); void openSession(s); });
  const stableActivateTab = useLatestCallback((index: number) => activateTab(index));
  const stableCloseTab = useLatestCallback((index: number) => closeTabAt(index));
  const stableReopenTab = useLatestCallback((tab: Tab) => reopenTab(tab));
  const stableStopTab = useLatestCallback((index: number) => void stopTabAt(index));
  const stableMoveTab = useLatestCallback((from: number, to: number) => moveTabTo(from, to));
  const stablePinTab = useLatestCallback((index: number, pinned: boolean) => pinTabAt(index, pinned));
  const stableNewTab = useLatestCallback(() => newTab());
  const stableTabBeside = useLatestCallback((index: number) => {
    const tab = tabState.tabs[index];
    const session = tab && overview.sessions.find((s) => (tab.chatId !== null && s.liveChatId === tab.chatId) || (tab.sessionId !== null && s.id === tab.sessionId));
    if (session) void openBeside(session);
    else if (tab?.chatId) void openChatById(tab.chatId);
  });
  const stableChooseTheme = useLatestCallback((option: ThemeOption) => { void chooseTheme(option); });
  const stableManageTheme = useLatestCallback(() => openThemeSettings());
  const stableThemeRefresh = useLatestCallback(() => { void themeLib.refresh(); });
  const stableCommitSidebarWidth = useLatestCallback((w: number) => commitSidebarWidth(w));
  const themeMenu = useMemo(
    () => (boot ? <ThemeMenu options={themeChoices} current={themeKey} onOpen={stableThemeRefresh} onChoose={stableChooseTheme} onManage={stableManageTheme} /> : null),
    [boot, themeChoices, themeKey, stableThemeRefresh, stableChooseTheme, stableManageTheme],
  );
  const sidebarFooter = useMemo(
    () => (
      <button type="button" className="usage-link" onClick={stableUsageInDrawer}>
        <IconGauge size={13} />
        <span className="usage-link-label">Usage</span>
      </button>
    ),
    [stableUsageInDrawer],
  );
  const sidebarResizer = useMemo(
    () => <SidebarResizer width={sidebarWidth} onResize={setSidebarWidth} onCommit={stableCommitSidebarWidth} />,
    [sidebarWidth, setSidebarWidth, stableCommitSidebarWidth],
  );
  const openRows = useMemo(
    () => openChatRows(tabState, { statusOf: tabStatus, askingOf: tabAsking, harnessName: tabHarnessName, inProject: (id) => boot?.harnesses.find((h) => h.id === id)?.capabilities.supportsProjectFolders !== false }),
    [tabState, tabStatus, tabAsking, tabHarnessName, boot?.harnesses],
  );
  const listsOpenChats = Boolean(boot) && hasOthers(tabState);
  // A phone's drawer lists them whatever was chosen (the strip has no room there); elsewhere the strip does, unless
  // the sidebar was asked to.
  const phone = useMediaQuery("(hover: none) and (max-width: 640px)");
  const listedAside = listsOpenChats && (phone || openPlace === "sidebar");
  const sidebarTabs = useMemo(
    () => (
      <div className="open-chats-slot">
        <Collapse open={listedAside} unfurl>
          <OpenChatsSection
            rows={openRows}
            onOpen={(index) => {
              stableActivateTab(index);
              setDrawerOpen(false);
            }}
            onClose={stableCloseTab}
            onUnpin={(index) => stablePinTab(index, false)}
          />
        </Collapse>
      </div>
    ),
    [listedAside, openRows, stableActivateTab, stableCloseTab, stablePinTab],
  );
  if (signedOut) {
    return <LoginForm />;
  }
  if (bootError) {
    return (
      <div className="fullscreen-message">
        <h1>Cannot reach the server</h1>
        <p>{bootError}</p>
        <button type="button" className="btn" onClick={() => window.location.reload()}>
          Retry
        </button>
      </div>
    );
  }
  if (!boot) {
    return (
      <div className="fullscreen-message">
        <Loader label="Connecting to the server" />
      </div>
    );
  }

  const currentHarness = boot.harnesses.find((h) => h.id === harnessId);
  // The start screen needs no folder to show; only a missing harness keeps a new chat from starting.
  const newChatDisabled = !currentHarness
    ? "No harness is available."
    : !currentHarness.available
      ? (currentHarness.reason ?? `${currentHarness.displayName} is not installed.`)
      : null;
  const chatHarness = chat ? boot.harnesses.find((h) => h.id === chat.harnessId) : undefined;
  // A run stopped on a usage limit has the composer's own recovery banner ("continue now", "continue at reset"),
  // so the transcript never offers a second control for the same stop.
  const turnRetryAllowed = chat ? limitStop(chat.items, chat.status, limits ?? null, chatHarness?.displayName ?? chat.harnessId) === null : false;
  // The agent's own status line comes from the sidebar's row (the overview stream patches it
  // in place), so it shows in the header too without a second request.
  const chatStatusLine = chat
    ? overview.sessions.find((x) => (chat.sessionId !== null && x.id === chat.sessionId) || x.liveChatId === chat.chatId)?.agentStatus
    : undefined;
  const hasTurns = chat ? hasConversation(chat.items) : false;
  /** The chat being opened names the header until it is shown. */
  const heading = splash && !splash.leaving ? splash.target : null;
  // The app's name is the sidebar's. The header names the open chat, a chosen folder, or the new chat
  // being composed. A phone without a folder still needs that context instead of a lone drawer button.
  const headerTitle = chat ? plainTitle(chat.title) || "New chat" : workspace?.name ?? "New chat";
  // The bot the shown chat belongs to, read from the listing's own tag: the header's mark is the same way
  // back to Team a row's mark is.
  const headerBot = chat?.sessionId ? botOf({ bot: overview.sessions.find((s) => s.id === chat.sessionId)?.bot }, botsList) : null;
  // Its memory's size, on the same line: the profile the mark came from carries the bytes, and the
  // chip goes as soon as memory is off or empty, so the row never wears a placeholder.
  const headerMemory = memoryChipWords(headerBot && !headerBot.deleted ? botsList?.find((b) => b.id === headerBot.id) : null);

  // What the Active work cards do, wherever they are drawn: the panel beside the chat, its sheet, or the status island.
  const contextActions: PanelActions = {
    harnessName: tabHarnessName,
    activeChapterId: activeChapter,
    onChapter: (id) => {
      // The sheet is a modal over the transcript: a pick closes it and lets Conversation make the jump.
      setContextSheet(false);
      setChapterJump({ id, nonce: ++chapterNonce.current });
    },
    onClose: closeContext,
    onOpenChat: (id) => void openChatById(id),
    onSide: (side) => void openSide(side),
    onNewSide: () => setSideForm({ turn: null }),
    onCancelTask: (task) => void cancelDelegated(task),
    onReview: () => setReviewOpen(true),
    onRace: (raceId) => setRacesOpen({ raceId }),
    onOpinion: (opinion) => void openChatById(opinion.chatId),
    onUsage: () => {
      // Ask the current usage owner in its mounted wrapper, whether it is in the composer or the header fallback.
      const button = document.querySelector<HTMLButtonElement>('[data-pane="main"] [data-testid="context-ring"], .head-context-group [data-testid="header-context-usage"]');
      button?.dispatchEvent(new CustomEvent("awui:context-details", { bubbles: true }));
    },
    onQuestions: () => {
      setContextSheet(false);
      const cards = [...document.querySelectorAll<HTMLElement>('[data-pane="main"] [data-testid="approval-card"]')];
      const current = cards[0];
      if (!current) return;
      current.scrollIntoView({ block: "center", behavior: "smooth" });
      (current.querySelector<HTMLElement>("button, input, select, textarea") ?? current).focus({ preventScroll: true });
    },
    onSubagents: (toolId) => {
      const row = document.querySelector<HTMLElement>(`[data-tool-id="${CSS.escape(toolId)}"]`);
      const button = row?.querySelector<HTMLButtonElement>(".tool-head[aria-expanded=\"false\"]");
      if (button) button.click();
      (row ?? button)?.scrollIntoView?.({ block: "center", behavior: "smooth" });
    },
  };

  return (
    <ToolStyleContext.Provider value={toolStyle}>
    <div
      className={`app${collapsed ? " is-collapsed" : ""}${railed ? " is-railed" : ""}${sidebarToggling ? " is-toggling" : ""}${boot && !boot.ui.showStatusBar ? " no-status-bar" : ""}`}
      style={{ ["--sidebar-w" as string]: `${sidebarWidth}px` }}
    >
      {railed ? (
        <SidebarRail
          overview={sidebarOverview}
          harnesses={offered}
          harnessId={harnessId}
          onHarness={stableHarness}
          onExpand={stableExpand}
          onNewChat={stableNewChat}
          onSearch={stableSearch}
          onBrowse={stableBrowse}
          newChatLabel="New chat"
          onOpenSession={stableOpenSessionRail}
          onUsage={stableUsage}
          onSettings={stableRailSettings}
          themeMenu={themeMenu}
        />
      ) : null}
      <CrashGuard what="The sidebar">
      <Sidebar
        home={boot.home}
        picked={folderPicks}
        limits={limits}
        onMarkMany={stableMarkMany}
        resizer={sidebarResizer}
        footer={sidebarFooter}
        themeMenu={themeMenu}
        tabs={sidebarTabs}
        open={drawerOpen}
        harnesses={offered}
        harnessId={harnessId}
        onHarness={stableHarness}
        workspace={workspace}
        onNewChat={stableNewChat}
        newChatDisabled={newChatDisabled}
        canStartChat={Boolean(currentHarness?.available) && !opening}
        onNewChatIn={stableNewChatIn}
        overview={sidebarOverview}
        sessionsError={sessionsError}
        sessionsLoading={sessionsLoading}
        query={query}
        onQuery={setQuery}
        onSearchAll={stableSearchAll}
        // While a chat opens, its row is the current one already (its tab is in place). A room is not a session row.
        activeSessionId={room.roomId ? null : heading ? (tabState.tabs[tabState.active]?.sessionId ?? null) : (chat?.sessionId ?? null)}
        activeChatId={room.roomId ? null : heading ? (tabState.tabs[tabState.active]?.chatId ?? null) : chatId}
        activeStatus={room.roomId ? null : heading ? null : chatStatus}
        rooms={roomsList}
        roomsError={roomsError}
        roomsLoading={roomsLoading}
        activeRoomId={room.roomId}
        onOpenRoom={stableOpenRoom}
        onNewRoom={stableNewRoom}
        onRefreshRooms={stableRefreshRooms}
        bots={botsList}
        routines={routinesList}
        onNewBot={stableNewBot}
        onStarterTeam={stableStarterTeam}
        onOpenPage={setPageDialog}
        onStartTask={stableStartTask}
        onOpenBot={stableOpenBot}
        focusBot={teamFocus}
        onOpenSession={stableOpenSession}
        onWarmSession={stableWarmSession}
        onOpenBeside={wide ? stableOpenBeside : undefined}
        onMarkSession={stableMarkSession}
        onReclaimSession={stableReclaimSession}
        onReorderSessions={stableReorderSessions}
        onNotice={stableNotice}
        onRefresh={stableRefresh}
        onSettings={stableSettings}
        onOpenAwuiSettings={stableOpenAwuiSettings}
        onClose={stableClose}
        onCollapse={stableCollapse}
      />
      </CrashGuard>
      {routinesOpen && boot ? <GuardedSuspense what="Routines" fallback={<Loader label="Opening routines…" overlay />}><RoutinesDialog harnesses={available} workspaces={overview.workspaces} bots={botsList ?? []} rooms={roomsList ?? []} onClose={() => { setRoutinesOpen(false); void refreshRoutines(); }} onOpenChat={(id) => void openChatById(id)} /></GuardedSuspense> : null}
      {setupAgain || boot.setup === "pending" ? (
        <GuardedSuspense what="Setup" fallback={null}>
          <SetupScreen
            harnesses={boot.harnesses}
            themeInfo={themeInfo}
            theme={boot.ui.theme}
            sidebarLayout={boot.ui.sidebarLayout ?? "agents"}
            again={boot.setup !== "pending"}
            onHarness={(row) => setBoot((b) => (b ? { ...b, harnesses: b.harnesses.map((h) => (h.id === row.id ? row : h)) } : b))}
            onDone={(saved) => void setupDone(saved)}
          />
        </GuardedSuspense>
      ) : null}
      {settingsOpen ? (
        <GuardedSuspense what="Settings" fallback={<Loader label="Opening settings…" overlay />}>
        <SettingsDialog
          themes={themeLib}
          onThemeFile={(id) => {
            if (id === boot.ui.themeScheme) void refreshTheme();
          }}
          section={settingsSection}
          harnesses={boot.harnesses}
          workspaceId={workspace?.id ?? overview.workspaces[0]?.id ?? null}
          workspaces={overview.workspaces}
          onAgentsChanged={() => void refreshBots()}
          onHarnessMark={(id, src) => setBoot((b) => (b ? { ...b, harnesses: b.harnesses.map((h) => (h.id === id ? { ...h, icon: src ?? undefined } : h)) } : b))}
          onOpenMemory={() => { setSettingsOpen(false); setMemoryOpen(true); }}
          onRunSetup={() => { setSettingsOpen(false); setSetupAgain(true); }}
          onHarnessesSaved={(harnesses) => {
            setBoot((b) => (b ? { ...b, harnesses } : b));
            // The shown harness was turned off: the page moves to the first one still on, as a fresh page would.
            const current = harnesses.find((h) => h.id === harnessId);
            if (!current || current.enabled === false) {
              const next = harnesses.find((h) => h.enabled !== false && h.available) ?? harnesses.find((h) => h.enabled !== false);
              if (next) chooseHarness(next.id);
            }
          }}
          onPair={() => {
            setSettingsOpen(false);
            setPairOpen(true);
          }}
          signedInAs={boot.auth.mode === "password" ? boot.auth.username : null}
          onSignOut={() => {
            void api("/api/logout", { body: {} }).finally(() => window.location.reload());
          }}
          version={boot.version}
          notify={notify}
          onToggleNotify={toggleNotify}
          onTestNotify={testNotify}
          onVoiceSaved={() => {
            void api<Bootstrap>("/api/bootstrap").then(({ voiceMode, voiceSpeak }) => {
              setBoot((b) => b ? { ...b, voiceMode, voiceSpeak: voiceSpeak ? true : undefined } : b);
            }).catch(fail);
          }}
          onUiSaved={(ui) => setBoot((b) => (b ? { ...b, ui: { ...b.ui, ...ui } } : b))}
          onMemorySaved={(enabled) => setMemoryStatus({ enabled })}
          busy={surfaceStreams()}
          onClose={() => {
            surfaceSwap(() => {
              setSettingsOpen(false);
              setSettingsSection(undefined);
            });
          }}
        />
        </GuardedSuspense>
      ) : null}

      {/* A phone's sidebar is a modal: with the drawer open, the chat behind it is inert (no focus, no clicks). */}
      <div ref={splitRow} className={`main-split${sideShown ? " has-side" : ""}${strip.value ? " has-strip" : ""}${contextVisible || workParked ? " is-work-parked" : ""}${workPane.value && !contextVisible ? ` has-work-panel is-${visibleToolPanel ?? workPane.value.kind}` : ""}${documentPane.value && workspace && !contextVisible ? " has-document-panel" : ""}`} data-work-overflow={mainWorkBounds.workOverflow ? true : undefined} style={panes.style}>
      <main className={`main${viewSwap ? " is-swapping" : ""}`} inert={drawerOpen || undefined}>
        {strip.render ? (
          <TabStrip
            sidebarAction={sidebarAction}
            motion={strip.motion}
            rows={openRows}
            tabs={tabState.tabs}
            active={tabState.active}
            statusOf={tabStatus}
            askingOf={tabAsking}
            harnessName={tabHarnessName}
            onActivate={stableActivateTab}
            onClose={stableCloseTab}
            onStop={stableStopTab}
            onMove={stableMoveTab}
            onPin={stablePinTab}
            onNew={stableNewTab}
            onBeside={wide ? stableTabBeside : null}
            newDisabled={newChatDisabled !== null}
          />
        ) : null}
        <header className="chat-header">
          <button type="button" className="icon-btn drawer-open" aria-label="Open menu" aria-expanded={drawerOpen} onClick={() => setDrawerOpen(true)}>
            <IconMenu size={18} />
          </button>
          {collapsed && !railed ? (
            <button type="button" className="icon-btn sidebar-expand" aria-label="Expand sidebar" title="Expand sidebar" onClick={() => collapseSidebar(false)}>
              <IconSidebar size={16} />
            </button>
          ) : null}
          {/* The list lives in the sidebar, which is folded: the way to the other chats stays on the page. */}
          {openPlace === "sidebar" && collapsed && listsOpenChats ? <OpenChatsButton rows={openRows} onOpen={stableActivateTab} /> : null}
          {/* Where the chat lives, then what it is called, then its facts: the crumb and the title share one size
              and one line-height, and .chat-sub keeps the same line-height, so the whole row has one baseline. */}
          <div className="chat-title">
            {room.roomId ? (
              <>
                {room.state ? (
                  <span className="chat-path" title="Every bot runs in this project">
                    {room.state.room.workspaceName}
                  </span>
                ) : null}
                {room.state ? <span className="chat-crumb-sep" aria-hidden="true">/</span> : null}
                <h1>{room.state?.room.name ?? "Room"}</h1>
                <div className="chat-sub">
                  {room.state ? <RoomHeadSub state={room.state} /> : null}
                  <span className="badge badge-room">Room</span>
                  {room.state?.room.archived ? <span className="room-tag is-archived">Archived</span> : null}
                </div>
              </>
            ) : heading ? (
              <>
                {heading.project ? <span className="chat-path">{heading.project}</span> : null}
                {heading.project ? <span className="chat-crumb-sep" aria-hidden="true">/</span> : null}
                <h1>{heading.title}</h1>
                <div className="chat-sub">
                  {/* The state comes first and the harness after it, as in a chat: the shape of the header never
                      changes while a chat is opening. */}
                  <span className="status status-starting">Opening</span>
                  <span className="badge badge-harness" style={harnessColor(heading.harnessId)}>
                    {heading.harnessName}
                  </span>
                </div>
              </>
            ) : (
              <>
                {chat?.capabilities.supportsProjectFolders ? (
                  /* The project's name starts a chat in it, the way the sidebar's project + does: a new tab, so the chat
                     being read stays where it is. */
                  <button type="button" className="chat-path chat-path-link" aria-label={`New chat in ${chat.workspace.name}`} title={`New chat in ${chat.workspace.path}`} onClick={() => void startIn(chat.workspace)}>
                    {chat.workspace.name}
                  </button>
                ) : null}
                {chat?.capabilities.supportsProjectFolders ? <span className="chat-crumb-sep" aria-hidden="true">/</span> : null}
                {headerTitle ? <h1 ref={titleRef} title={headerTitle}>{headerTitle}</h1> : null}
                {chat ? (
                  <div className="chat-sub">
                    {/* The status word is the header's one live fact, so a dropped stream says so here rather than
                        in a bar of its own: while the server is unreachable nothing else on this line is true either. */}
                    <span className={`status status-${chat.status}${chat.pending.length > 0 ? " is-asking" : ""}${conn === "disconnected" || conn === "reconnecting" ? " is-offline" : ""}`} data-testid="chat-status">
                      <StatusWord text={conn === "disconnected" ? "Offline" : conn === "reconnecting" ? "Reconnecting" : chat.pending.length > 0 ? "Needs you" : STATUS_LABEL[chat.status] ?? chat.status} />
                    </span>
                    <span className="badge badge-harness" style={harnessColor(chat.harnessId)}>
                      {chatHarness?.displayName ?? chat.harnessId}
                    </span>
                    {headerBot ? <BotGlyph bot={headerBot} harnessId={chat.harnessId} onOpen={() => openTeam(headerBot.id)} /> : null}
                    {/* What that bot's memory holds: a quiet chip, since the mark beside it already says whose
                        thread this is, and no chip at all while memory is off or empty (memoryChipWords). */}
                    {headerMemory ? <span className="badge badge-memory" title="Memory is injected with every message; Team edits it">{headerMemory}</span> : null}
                    {chat.lineage ? <LineageChip lineage={chat.lineage} onOpen={(id) => void openChatById(id)} /> : null}
                    {chatStatusLine ? (
                      <span className={`chat-agent-status is-${chatStatusLine.state}`} title={`The agent set this ${ago(chatStatusLine.at)}`}>
                        {agentStatusText(chatStatusLine)}
                      </span>
                    ) : null}
                    {chat.viewers >= 2 ? (
                      // Count only on screen; the full sentence stays for assistive technology.
                      <span className="chat-viewers" data-testid="chat-viewers" aria-label={`${chat.viewers} devices`} title={`${chat.viewers} devices have this chat open; you see the same run on each`}>
                        {chat.viewers}
                      </span>
                    ) : null}
                  </div>
                ) : null}
              </>
            )}
          </div>
          {/* Set apart by space alone: the worded call to action leads (Review, or a room's actions), then the icon row
              in the person's order. A group with nothing in it is not drawn. */}
          <div className="head-actions">
            {room.roomId && room.state ? (
              <div className="head-group">
                <RoomHeadActions
                  membersOpen={roomMembersOpen}
                  onMembers={() => setRoomMembersOpen(true)}
                  onEdit={() => setRoomEditor({ mode: "edit" })}
                  onExport={() => {
                    if (room.roomId) downloadRoomExport(room.roomId);
                  }}
                  onCopyLink={() => {
                    if (room.roomId) void navigator.clipboard?.writeText(`${window.location.origin}/#room=${encodeURIComponent(room.roomId)}`);
                  }}
                />
              </div>
            ) : null}
            {chat && !room.roomId && changedFiles > 0 ? (
              <div className="head-group">
                <button type="button" className="btn btn-small review-open" title="Review the changes and comment on them" onClick={() => setReviewOpen(true)}>
                  {/* A phone draws the file mark and "Diff" (banners-dialogs.css): a bare pencil beside the title read as
                      "rename", while the word "Review" stays in the accessible name on every device. */}
                  <IconEdit size={14} className="review-icon-edit" />
                  <IconFile size={14} className="review-icon-file" />
                  <span className="review-label">Review</span>
                  <span className="review-label-short" aria-hidden="true">Diff</span>
                  <span className="review-count">{changedFiles}</span>
                </button>
              </div>
            ) : null}
            {/* The icons drag into any order (HeaderTools, header-order.ts); each entry is drawn only where it applies. */}
            <HeaderTools
              order={headerOrder.order}
              onMove={headerOrder.move}
              items={{
                // On a phone the project tools fold into the chat menu (header-tool), so the title keeps its room. Each opens
                // its pane beside the chat and closes it again.
                document: workspace && chatMenu ? <button type="button" className={`icon-btn header-tool${readingDocument && workVisible ? " is-on" : ""}`} aria-label="Read a project document" aria-pressed={readingDocument !== null && workVisible} title="Read Markdown, text, JSON or CSV beside chat" onClick={() => { activateWork("document"); setReadingDocument(readingDocument ? null : { workspaceId: workspace.id, path: null }); }}><IconFile size={16} /></button> : undefined,
                terminal: workspace && chatMenu ? <button type="button" className={`icon-btn header-tool${toolPanel === "terminal" && workVisible ? " is-on" : ""}`} aria-label="Terminal" aria-pressed={toolPanel === "terminal" && workVisible} title="Open a project terminal" onClick={() => { if (toolPanel === "terminal" && workVisible) openTool(null); else openTool("terminal"); }}><IconTerminal size={16} /></button> : undefined,
                github: workspace && chatMenu ? <button type="button" className={`icon-btn header-tool${toolPanel === "github" && workVisible ? " is-on" : ""}`} aria-label="GitHub and pull requests" aria-pressed={toolPanel === "github" && workVisible} title="Push or create a pull request" onClick={() => { if (toolPanel === "github" && workVisible) openTool(null); else openTool("github"); }}><IconBranch size={16} /></button> : undefined,
                context: !room.roomId && chat ? <ContextButton chat={chat} live={liveIsland} wide={contextSurface.presentation !== "sheet"} closed={!contextVisible} fallbackUsage={(chat.pending.length > 0 || toolPanel !== null || readingDocument !== null || viewer !== null) && chat.context !== null ? <ContextRing onRefresh={refreshModels} context={chat.context} usage={chat.usage} delegated={chat.delegated ?? []} draft={{ text: "", images: 0 }} canCompact={chat.capabilities.supportsCompact} history={chat.contextHistory} compacting={chat.status === "compacting"} timing={{ items: chat.items, status: chat.status, workspace: chat.workspace.path }} header /> : null} onClick={(event: React.MouseEvent<HTMLButtonElement>) => {
                contextOpener.current = event.currentTarget;
                if (contextVisible) closeContext();
                else {
                  if (contextSurface.presentation === "sheet" && !contextFits) setContextSheet(true);
                  else setContextSheet(false);
                  // An explicit expand keeps its intent when a resize turns the sheet into the desktop column.
                  setContextOpen(true);
                  save("context.open", true);
                  setContextSlot("context");
                }
              }} /> : undefined,
                split: !room.roomId && wide && (chat || side) ? (
                  <button
                    type="button"
                    className={`icon-btn split-toggle${sideShown ? " is-on" : ""}`}
                    aria-label={sideShown ? "Close the chat beside" : "Open a chat beside"}
                    aria-pressed={sideShown}
                    title={sideShown ? "Close the chat beside" : "Open a chat beside this one"}
                    onPointerEnter={warmSidePane}
                    onClick={toggleBeside}
                  >
                    <IconSplit size={16} />
                  </button>
                ) : undefined,
                commands: (
                  <button type="button" className="icon-btn palette-open" aria-label="Commands" title={`Commands (${shortcutHint("palette")})`} onPointerEnter={warmCommandPalette} onClick={() => setPaletteOpen(true)}>
                    <IconSearch size={16} />
                  </button>
                ),
                menu: chatMenu ? (
                  <div className="menu">
                    <button ref={chatMenuButton} type="button" className="icon-btn" aria-label="Chat actions" aria-expanded={menuOpen} aria-haspopup="menu" onClick={() => setMenuOpen((v) => !v)}>
                      <IconMore size={18} />
                    </button>
                    {menuLeave.render ? (
                      <>
                        {menuOpen ? <div className="menu-backdrop" onClick={() => setMenuOpen(false)} aria-hidden="true" /> : null}
                        <ul ref={chatMenuList} className={`menu-list${menuLeave.leaving ? " is-leaving" : ""}`} role="menu" onKeyDown={chatMenuKeys.onKeyDown}>
                          {chat.capabilities.supportsRename ? (
                            <li role="none">
                              <button
                                type="button"
                                role="menuitem"
                                onClick={() => {
                                  setMenuOpen(false);
                                  setRenameOpen(true);
                                }}
                              >
                                Rename
                              </button>
                            </li>
                          ) : null}
                          {chat.capabilities.supportsCompact ? (
                            <li role="none">
                              <button type="button" role="menuitem" disabled={chat.status !== "idle"} onClick={() => void compact()}>
                                Compact context
                              </button>
                            </li>
                          ) : null}
                          {chat.side ? (
                            <li role="none">
                              <button
                                type="button"
                                role="menuitem"
                                onClick={() => {
                                  setMenuOpen(false);
                                  setDiscardSide(chat);
                                }}
                              >
                                Discard side chat
                              </button>
                            </li>
                          ) : null}
                          <li role="none" className="menu-phone-only">
                            <button
                              type="button"
                              role="menuitem"
                              onClick={() => {
                                setMenuOpen(false);
                                setPaletteOpen(true);
                              }}
                            >
                              Search and commands
                            </button>
                          </li>
                          {workspace ? (
                            <>
                              <li role="none" className="menu-phone-only">
                                <button type="button" role="menuitem" onClick={() => { setMenuOpen(false); activateWork("document"); if (!readingDocument) setReadingDocument({ workspaceId: workspace.id, path: null }); }}>
                                  Read a project document
                                </button>
                              </li>
                              <li role="none" className="menu-phone-only">
                                <button
                                  type="button"
                                  role="menuitem"
                                  onClick={() => {
                                    setMenuOpen(false);
                                    openTool("terminal");
                                  }}
                                >
                                  Terminal
                                </button>
                              </li>
                              <li role="none" className="menu-phone-only">
                                <button
                                  type="button"
                                  role="menuitem"
                                  onClick={() => {
                                    setMenuOpen(false);
                                    openTool("github");
                                  }}
                                >
                                  GitHub and pull requests
                                </button>
                              </li>
                            </>
                          ) : null}
                          {chat.checkpoints.length > 0 ? (
                            <li role="none">
                              <button
                                type="button"
                                role="menuitem"
                                onClick={() => {
                                  setMenuOpen(false);
                                  setTimelineOpen(true);
                                }}
                              >
                                File timeline
                              </button>
                            </li>
                          ) : null}
                          {chat.sessionId ? (
                            <li role="none">
                              <button type="button" role="menuitem" disabled={shareBusy} onClick={() => void shareChat()}>
                                Share as guest link
                              </button>
                            </li>
                          ) : null}
                          {continuedRemoteChat(chat) ? (
                            <li role="none">
                              <button type="button" role="menuitem" disabled={bringBackBusy} onClick={() => void bringBack()}>{bringBackBusy ? BRING_BACK_BUSY : BRING_BACK}</button>
                            </li>
                          ) : null}
                          <li role="none">
                            <button type="button" role="menuitem" disabled={!hasTurns} onClick={exportChat}>
                              Export as Markdown
                            </button>
                          </li>
                          {resumable ? (
                            <li role="none">
                              <button type="button" role="menuitem" disabled={!resume} title={resume?.command ?? noResume ?? undefined} onClick={copyResume}>
                                Copy resume command
                              </button>
                            </li>
                          ) : null}
                          <li role="none">
                            <button type="button" role="menuitem" onClick={() => void closeChat()}>
                              {isBusy(chat.status) ? "Stop and close chat" : "Close chat"}
                            </button>
                          </li>
                        </ul>
                      </>
                    ) : null}
                  </div>
                ) : undefined,
              }}
            />
          </div>
        </header>

        {chat && conn !== "connected" && conn !== "connecting" ? (
          <div className={`conn-banner conn-${conn}`} role="status">
            {CONN_BANNER[conn]}…
          </div>
        ) : null}
        {discardSide?.side ? <Dialog title="Discard side chat?" onClose={() => setDiscardSide(null)}>
        <p>Discard this side chat? Its native transcript stays hidden. Any file changes it made were not checkpointed. Review the worktree before using parent file restore.</p>
        <div className="dialog-actions">
          <button type="button" className="btn btn-quiet" onClick={() => setDiscardSide(null)}>Keep it</button>
          <button type="button" className="btn btn-danger" onClick={() => { const going = discardSide; setDiscardSide(null); if (going) void discardSideChat(going); }}>Discard</button>
        </div>
      </Dialog> : null}
        {closingChat ? <Dialog title="Stop and close chat" onClose={() => { if (!closingBusy) setClosingChat(null) }}>
        <p>This stops {isBusy(closingChat.status) ? "the running turn and " : ""}closes the chat. Tools already ran may have changed files; closing never reverts those changes.</p>
        <p className="muted">The harness keeps its session file. You can reopen the session from the next notice or the sidebar.</p>
        <div className="dialog-actions">
          <button type="button" className="btn btn-quiet" disabled={closingBusy} onClick={() => setClosingChat(null)}>Keep chat open</button>
          <button type="button" className="btn btn-danger" disabled={closingBusy} onClick={() => void disposeAndClose(closingChat)}>Stop and close</button>
        </div>
      </Dialog> : null}
      <UpdateBanner />
        {chat && chat.status !== "starting" && chat.config.models.length === 0 && chat.capabilities.supportsModelSelection ? (
          <div className="banner banner-warning">
            {chat.harnessId === "awui" ? (
              // Its providers are its own, kept apart from the ones `pi` logs in to.
              <>
                <span>No models are available. Awui keeps its own providers: add one, or share your Pi login, then reopen this chat.</span>
                <button type="button" className="btn btn-small banner-action" onClick={stableOpenAwuiSettings}>
                  Open settings
                </button>
              </>
            ) : chatHarness?.setupCommand ? (
              <>
                No models are available. Run <code>{chatHarness.setupCommand}</code> in a terminal and log in to a provider.
              </>
            ) : (
              <>No models are available. Log in to a provider for {chatHarness?.displayName ?? chat.harnessId}, then reopen this chat.</>
            )}
          </div>
        ) : null}
        {banner ? (
          <div className={`banner banner-${banner.level}`} role={banner.level === "error" ? "alert" : "status"}>
            <span>{banner.text}</span>
            {banner.action ? (
              <button type="button" className="btn btn-small banner-action" onClick={banner.action.run}>
                {banner.action.label}
              </button>
            ) : null}
            <button type="button" className="icon-btn" aria-label="Dismiss" onClick={() => setBanner(null)}>
              ✕
            </button>
          </div>
        ) : null}

        <div className="context-work" data-main-min={mainWorkBounds.width} style={panes.style}>
          <div className="chat-body" data-pane="main">
            {splash && !splash.leaving ? null : room.roomId ? (
              <GuardedSuspense what="Room" place="inline" fallback={<Loader label="Opening room…" />}>
              <RoomView
                key={room.roomId}
                roomId={room.roomId}
                state={room.state}
                gone={room.gone}
                conn={room.conn}
                boot={boot}
                bots={botsList}
                workspacePath={roomWorkspacePath}
                onSend={sendToRoom}
                onAnswer={answerInRoom}
                onStop={stopRoom}
                onCancelQueued={cancelQueuedInRoom}
                onLoadOlder={loadOlderRoomRecords}
                membersOpen={roomMembersOpen}
                onCloseMembers={() => setRoomMembersOpen(false)}
                onRoom={applyRoom}
                onNotice={(text) => setBanner({ level: "info", text })}
                onNewBot={() => setBotEditor({ botId: null })}
                onEditBot={(botId) => setBotEditor({ botId })}
                onRaiseBudget={(action) => {
                  // A room's own cap is in the room editor, which edits the room on screen.
                  if (action.roomId !== undefined && action.roomId === room.state?.room.id) setRoomEditor({ mode: "edit" });
                  else if (action.botId !== undefined) setBotEditor({ botId: action.botId, focus: "budgets" });
                }}
                onLeave={() => {
                  // The room is gone: close its tab, or clear the hash when no tab names it.
                  const at = room.roomId ? findRoomTab(tabsRef.current, room.roomId) : -1;
                  if (at >= 0) closeTabAt(at);
                  else {
                    openRoomHash(null);
                    setChat(null);
                    setTabState((st) => ({ ...st, active: -1 }));
                  }
                }}
              />
              </GuardedSuspense>
            ) : chat && !hasTurns && !holding ? (
              <div className="hero">
                <div className="hero-inner">
                  {chat.items.length > 0 ? (
                    <div className="hero-notices">
                      {chat.items.map((item) =>
                        item.kind === "notice" ? (
                          <div key={item.id} className={`notice-row notice-${item.level}`}>
                            <span className="notice-text">{item.text}</span>
                          </div>
                        ) : null,
                      )}
                    </div>
                  ) : null}
                  <h2 className="hero-title">
                    {chat.capabilities.readOnlyHarness ? (
                      <>Ask anything</>
                    ) : (
                      <>
                        What should {chatHarness?.displayName ?? "the agent"} do in <span className="hero-project"><IconFolder size={32} className="hero-project-icon" />{chat.workspace.name}</span>?
                      </>
                    )}
                  </h2>
                  <p className="hero-sub muted">{chat.capabilities.readOnlyHarness ? "It reads, searches, and computes — it never edits your files." : "It runs with its normal tools, as you, in this folder."}</p>
                  {chat.gone ? <div className="banner banner-info">{chat.gone}</div> : null}
                  <Composer
                    {...voiceProps}
                    key={chat.chatId}
                    hero
                    chat={chat}
                    harnesses={offered}
                    maxChars={boot.limits.maxMessageChars}
                    placeholder={`Ask ${chatHarness?.displayName ?? "the agent"} to…`}
                    onSend={send}
                    onRefreshModels={refreshModels}
                    onStop={stop}
                    onCompact={() => void compact()}
                    onAnswer={answer}
                    onConfig={configure}
                    onConfigError={fail}
                    onHandoff={handoffChat}
                    openContinued={openContinuedChat}
                    draftTransfer={mainDraft}
                    onNewChat={() => void newChat(chat.workspace, { newTab: true })}
                    onDefaultChat={(quiet) => newDefaultChat(quiet)}
                    limits={limits}
                    followupMode={boot.ui.followupMode}
                  />
                </div>
              </div>
            ) : chat && !holding ? (
              <>
                <PageActionProvider surface={headerBot ? { kind: "chat", chatId: chat.chatId, botId: headerBot.id } : null} bot={headerBot?.deleted ? null : botsList?.find((bot) => bot.id === headerBot?.id) ?? null} rooms={roomsList}>
                <CrashGuard what="This conversation" resetKey={chat.chatId}>
                <Conversation
                  chatId={chat.chatId}
                  items={chat.items}
                  status={chat.status}
                  runStartedAt={chat.runStartedAt}
                  side={chat.side}
                  workspace={chat.workspace.path}
                  canFork={chat.capabilities.supportsFork}
                  onFork={forkChat}
                  models={chat.config.models}
                  checkpoints={chat.checkpoints ?? []}
                  onRestore={setRestoreTurn}
                  onSend={(text) => void send(text, "normal")}
                  onRetryTurn={turnRetryAllowed ? () => void send(CONTINUE_TEXT, "normal") : null}
                  asking={chat.pending.length > 0}
                  findRequest={
                    findAsk && (chat.sessionId === findAsk.sessionId || chat.chatId === findAsk.chatId) ? { query: findAsk.query, nonce: findAsk.nonce, chatId: chat.chatId } : null
                  }
                  promptActions={{
                    inPlace: chat.capabilities.supportsRewind,
                    retry: (through, item) => void rerun(through, item, item.text, false),
                    edit: (through, item, text, undoFiles) => rerun(through, item, text, undoFiles),
                  }}
                  {...(chat.capabilities.supportsHandoff || available.filter((h) => h.id !== chat.harnessId).length > 0
                    ? { onOpinion: (through: number) => setOpinionTurn(through) }
                    : {})}
                  opinionsFor={(through) => opinions.filter((opinion) => opinion.turn === through)}
                  nameOfHarness={(harnessId) => boot.harnesses.find((h) => h.id === harnessId)?.displayName ?? harnessId}
                  onOpenOpinion={(chatId) => void openChatById(chatId)}
                  onOpenChat={(chatId) => void openChatById(chatId)}
                  onRaiseBudget={(action) => setBotEditor({ botId: action.botId ?? null, focus: "budgets" })}
                  onBringBack={(chatId) => void bringBack(chatId)}
                  onSideThread={(through) => setSideForm({ turn: through })}
                  onReview={() => setReviewOpen(true)}
                  onActiveChapter={setActiveChapter}
                  chapterJump={chapterJump}
                />
                </CrashGuard>
                {chat.gone ? <div className="banner banner-info">{chat.gone}</div> : null}
                <CrashGuard what="The composer" resetKey={chat.chatId}>
                <Composer
                  {...voiceProps}
                  key={chat.chatId}
                  chat={chat}
                  harnesses={offered}
                  maxChars={boot.limits.maxMessageChars}
                  onSend={send}
                  onRefreshModels={refreshModels}
                  onStop={stop}
                  onCompact={() => void compact()}
                  onRotate={() => void rotateChat()}
                  onAnswer={answer}
                  onConfig={configure}
                    onConfigError={fail}
                  onHandoff={handoffChat}
                  openContinued={openContinuedChat}
                  onNewChat={() => void newChat(chat.workspace, { newTab: true })}
                  onDefaultChat={(quiet) => newDefaultChat(quiet)}
                  onOpenTask={(task) => void openDelegated(task)}
                  onCancelTask={(task) => void cancelDelegated(task)}
                  onReview={() => setReviewOpen(true)}
                  panelActions={contextActions}
                  limits={limits}
                  followupMode={boot.ui.followupMode}
                />
                </CrashGuard>
                </PageActionProvider>
              </>
            ) : available.length === 0 ? (
              <div className="empty empty-main">
                <h2>No agent is ready yet</h2>
                <p className="muted">awui works with the coding agents on this computer. See which ones it found, and where to get another.</p>
                <button type="button" className="btn btn-primary" onClick={() => setSetupAgain(true)}>Set up agents</button>
              </div>
            ) : (
              <CrashGuard what="The new chat screen">
              <StartScreen
                {...voiceProps}
                key={landing ? landing.key : `${startSeed ? "seeded" : "plain"}${restoreSerial ? `:${restoreSerial}` : ""}`}
                landing={holding ? landing : null}
                harnesses={offered}
                harnessId={harnessId}
                onHarness={chooseHarness}
                models={startModels}
                model={startModel}
                defaultModel={startDefault}
                thinkingLevels={startLevels}
                thinking={startThinking}
                onThinking={setStartThinking}
                onModel={setStartModel}
                onRefreshModels={refreshStartModels}
                agents={startAgents}
                agent={startAgent}
                onAgent={setStartAgent}
                permissionModes={startModes}
                permission={startPermission ?? startModeDefault}
                onPermission={setStartPermission}
                workspace={projectScoped(boot?.harnesses ?? [], harnessId ?? "") ? workspace : null}
                recent={recent}
                onPickFolder={() => {
                  setPickerError(null);
                  setPickerOpen(true);
                }}
                onOpenRecent={(p) => void openWorkspace(p)}
                onShowSessions={narrow ? () => setDrawerOpen(true) : undefined}
                autoFocus={!window.matchMedia("(pointer: coarse)").matches}
                focusKey={startFocus}
                maxChars={boot.limits.maxMessageChars}
                busy={startBusy}
                initialText={startSeed?.text ?? ""}
                initialImages={startSeed?.images}
                initialLinkedHidden={startSeed?.hidden ?? null}
                onSend={startSend}
                onDraft={(text, images) => {
                  const key = startTabKey.current;
                  if (key) startDrafts.current.set(key, { text, images });
                  else looseDraft.current = { text, images };
                }}
              />
              </CrashGuard>
            )}
            {splash && (splash.leaving || splashReady) ? <SwitchSplash target={splash.target} leaving={splash.leaving} /> : null}
          </div>
          {chat && ((contextSheet && !contextFits && !liveIsland) || contextPane.render) && !room.roomId ? <div className={`context-panel-host${contextPane.motion}${contextFits ? " is-desktop-host" : ""}${contextPane.motion === " is-pane-out" ? " is-leaving" : ""}`} ref={contextRef} inert={!contextVisible && !contextSheet || undefined}><LazyPanel contextPanel={contextPane.motion}><ContextPanel chat={chat} motion={contextPane.motion} resizer={contextFits ? <PaneResizer kind="context" label="Resize the context panel" width={panes.widths.context ?? null} onCommit={panes.commit} /> : null} mode={contextFits ? "inline" : "sheet"} {...contextActions} /></LazyPanel></div> : null}
        </div>
      </main>
      {/* The page's own panes: splits of the window like the chat beside, level with the page's first row. */}
      {toolPanel && toolWorkspace && chat ? <div className={`work-panel-slot is-${toolPanel}${workPane.motion}`} data-work-active={activationSerial.current - (workActivation.current.get("work") ?? 0)} inert={drawerOpen || contextVisible || workParked || (window.innerWidth >= 820 && crowdedKinds.has(toolPanel))} aria-hidden={contextVisible || undefined}>
        <PaneResizer kind={toolPanel} label={toolPanel === "github" ? "Resize the GitHub panel" : "Resize the terminal"} width={panes.widths[toolPanel] ?? null} onCommit={panes.commit} />
        <div className="work-pane-face"><LazyPanel>{toolPanel === "github"
          ? <GitHubPanel workspace={toolWorkspace} chat={chat} agentName={boot.harnesses.find((h) => h.id === chat.harnessId)?.displayName ?? chat.harnessId} onOpen={(snapshot) => showChat(snapshot, { keepDrawer: true })} onClose={() => openTool(null)} />
          : <TerminalPanel workspace={toolWorkspace} onClose={() => openTool(null)} />}</LazyPanel></div>
      </div> : null}
      {(() => {
        // A leaving reader keeps its own project's folder: a chat switch to another project closes it, and the
        // new chat's folder must not be asked for the old document while it slides out.
        const doc = documentPane.value;
        const where = doc ? overview.workspaces.find((w) => w.id === doc.workspaceId) ?? workspace : null;
        return doc && where ? <GuardedSuspense what="Document" fallback={<Loader label="Opening the document…" overlay />}><div className={`document-pane-slot${documentPane.motion}`} data-work-active={activationSerial.current - (workActivation.current.get("document") ?? 0)} inert={drawerOpen || contextVisible || workParked || (window.innerWidth >= 820 && crowdedKinds.has("document"))} aria-hidden={contextVisible || undefined}><DocumentReader key={`${doc.workspaceId}:${doc.path ?? "picker"}`} workspace={where} request={doc.path} motion="" resizer={<PaneResizer kind="document" label="Resize the document" width={panes.widths.document ?? null} onCommit={panes.commit} />} onClose={() => setReadingDocument(null)} /></div></GuardedSuspense> : null;
      })()}
      {sidePane.value ? (
        <div inert={sideParked || undefined} className={`side-slot-presence${sideParked ? " is-parked" : ""}`}>
        <CrashGuard what="The chat beside">
        <GuardedSuspense what="The chat beside" fallback={<Loader label="Opening the chat beside…" />}>
        <SidePane
          sidebarAction={sidebarAction}
          voice={voiceProps}
          initial={sidePane.value.initial}
          generation={sidePane.value.n}
          motion={sidePane.motion}
          resizer={<PaneResizer kind="side" label="Resize the chat beside" width={panes.widths.side ?? null} onCommit={panes.commit} />}
          overview={overview}
          harnesses={offered}
          maxChars={boot.limits.maxMessageChars}
          limits={limits}
          followupMode={boot.ui.followupMode}
          main={{ chatId: chat?.chatId ?? null, sessionId: chat?.sessionId ?? null, harnessId: chat?.harnessId ?? null, snapshot: chat }}
          openSnapshot={async (s) => {
            const target = overview.workspaces.find((w) => w.id === s.workspaceId);
            if (!target) throw new Error("That chat's project is not open on the server");
            return (await fetchSession(s, target)).snapshot;
          }}
          draftRef={sideDraft}
          onNewSideChat={() => setSideForm({ turn: null })}
          onNewChat={besideHarness && besideWorkspace ? newChatBeside : null}
          onUnused={releaseUnused}
          onMakeMain={makeMain}
          onOpenChat={(id) => void openChatById(id)}
          onBringBack={(id) => void bringBack(id)}
          openContinued={openContinuedChat}
          onClose={() => setSide(null)}
          onSignedOut={() => setSignedOut(true)}
        />
        </GuardedSuspense>
        </CrashGuard>
        </div>
      ) : null}
      </div>
      <ToastStack
        toasts={toasts}
        onOpen={(t) => {
          const s = overview.sessions.find((x) => x.id === t.sessionId);
          if (s) void openSession(s);
        }}
      />
      <StatusBar
        conn={conn}
        chat={chat}
        room={
          room.roomId
            ? {
                conn: room.conn,
                name: room.state?.room.name ?? "Room",
                workspace: room.state?.room.workspaceName ?? "",
                status: room.state?.activeTurn ? (TURN_STATUS_LABEL[room.state.activeTurn.state] ?? room.state.activeTurn.state) : "Idle",
              }
            : null
        }
        version={boot.version}
      />

      {pickerOpen ? <GuardedSuspense what="Project picker" fallback={<Loader label="Opening the project picker…" overlay />}><WorkspacePicker worktrees={workspace && !room.roomId ? () => setWorktreeOpen(true) : undefined} recent={recent} onOpen={async (p) => { await openWorkspace(p); }} onClose={() => setPickerOpen(false)} error={pickerError} /></GuardedSuspense> : null}
      {workerPlanOpen && chat ? <LazyPanel overlay><WorkerPlanEditor chatId={chat.chatId} plan={chat.plan ?? null} harnesses={offered} leadHarness={chat.harnessId} models={chat.config.models} workspaceId={chat.workspace.id} onClose={() => setWorkerPlanOpen(false)} onPlan={(plan) => {
        setChat((current) => current && current.chatId === chat.chatId ? { ...current, plan: plan ?? undefined } : current);
      }} /></LazyPanel> : null}
      {worktreeOpen && workspace ? <LazyPanel overlay><WorktreePicker workspace={workspace} onOpen={async (path) => { await openWorkspace(path); }} onCompare={() => setCompareOpen(true)} onClose={() => setWorktreeOpen(false)} onSeeded={(text) => toasts.push({ key: "worktree-seeded", text, ms: 8000 })} /></LazyPanel> : null}
      {compareOpen && workspace ? <LazyPanel overlay><CompareDialog workspace={workspace} harnesses={offered} initialHarness={harnessId} initialModel={startModel} onClose={() => setCompareOpen(false)} onDone={(snapshots, raceId) => {
        const first = snapshots[0];
        if (first) showChat(first, { newTab: true });
        const second = snapshots[1];
        if (second && first) { activateWork("side"); setSide((current) => ({ initial: second, n: (current?.n ?? 0) + 1 })); }
        for (const snapshot of snapshots.slice(2)) setTabState((current) => placeChat(current, snapshot, { newTab: true, background: true }));
        // The comparison just started is the one to watch: its panel opens over the chats.
        if (raceId) setRacesOpen({ raceId });
      }} /></LazyPanel> : null}
      {racesOpen ? <LazyPanel><RacePanel initialRaceId={racesOpen.raceId} harnesses={boot.harnesses} breakdown={boot.breakdown} onOpenChat={(chatId) => void openChatById(chatId)} onClose={() => setRacesOpen(null)} /></LazyPanel> : null}

      {roomEditor ? (
        <GuardedSuspense what="Room editor" fallback={<Loader label="Opening the room editor…" overlay />}>
        <RoomEditor
          room={roomEditor.mode === "edit" ? room.state?.room ?? null : null}
          bots={botsList}
          workspaces={boardWorkspaces}
          onCreated={(snapshot) => {
            void refreshRooms();
            openRoom(snapshot.room.id, { title: snapshot.room.name });
          }}
          onSaved={applyRoom}
          onNewBot={() => setBotEditor({ botId: null })}
          onPickFolder={() => {
            setPickerError(null);
            setPickerOpen(true);
          }}
          onNotice={(text) => setBanner({ level: "info", text })}
          onStarterTeamRemoved={() => {
            void refreshBots();
            void refreshRooms();
            setRoomEditor(null);
          }}
          onClose={() => setRoomEditor(null)}
        />
        </GuardedSuspense>
      ) : null}
      {starterTeamOpen ? (
        <GuardedSuspense what="Starter team" fallback={<Loader label="Opening the starter team…" overlay />}>
        <StarterTeamDialog
          harnesses={offered}
          workspaces={boardWorkspaces}
          defaultWorkspaceId={room.state?.room.workspaceId ?? workspace?.id ?? null}
          onCreated={(created) => {
            recordStarterTeam(created);
            void refreshBots();
            void refreshRooms();
            showToast("Starter team created", () => void removeStarter(created));
          }}
          onNotice={(text) => setBanner({ level: "info", text })}
          onClose={() => setStarterTeamOpen(false)}
        />
        </GuardedSuspense>
      ) : null}
      {pageDialog ? (
        <PinnedPageDialog
          page={pageDialog}
          onClose={() => setPageDialog(null)}
          onChanged={async (changed) => {
            if (changed === null) { setPageDialog(null); return; }
            const pins = await fetchPins(changed.owner);
            void refreshRooms();
            setPageDialog(pins.find((page) => page.renderId === changed.renderId) ?? changed);
          }}
        />
      ) : null}
      {botEditor ? (
        <GuardedSuspense what="Bot editor" fallback={<Loader label="Opening the bot editor…" overlay />}>
        <BotEditor
          bot={botEditor.botId ? botsList?.find((b) => b.id === botEditor.botId) ?? null : null}
          focus={botEditor.focus ?? null}
          bots={botsList ?? []}
          harnesses={offered}
          workspaces={boardWorkspaces}
          defaultWorkspaceId={room.state?.room.workspaceId ?? workspace?.id ?? null}
          onSaved={() => void refreshBots()}
          onDeleted={() => void refreshBots()}
          onNotice={(text) => setBanner({ level: "info", text })}
          onClose={() => setBotEditor(null)}
        />
        </GuardedSuspense>
      ) : null}
      {/* Which bot starts the task the palette asked for: one row per profile, with its harness's mark. */}
      {botTaskOpen ? (
        <ActionSheet
          title="New task with a bot"
          actions={(botsList ?? []).map((bot) => ({
            label: bot.name,
            icon: <HarnessMark harness={bot.harnessId} size={14} />,
            run: () => void startBotTask(bot),
          }))}
          onClose={() => setBotTaskOpen(false)}
        />
      ) : null}
      {renameOpen && chat ? (
        <RenameDialog
          initial={chat.title}
          onClose={() => setRenameOpen(false)}
          onSave={async (name) => {
            try {
              await api(`/api/chats/${chat.chatId}/rename`, { body: { name } });
              setRenameOpen(false);
            } catch (e) {
              fail(e);
              setRenameOpen(false);
            }
          }}
        />
      ) : null}
      {shareUrl ? (
        <Dialog title="Guest link" onClose={() => setShareUrl(null)}>
          <p>Anyone with this link sees this chat's text (replies included) for 24 hours, and can queue a message you send yourself. Messages never run before you release them.</p>
          <p className="muted">The link is bound to the first browser that opens it; a second is refused.</p>
          <div className="dialog-actions">
            <code className="share-url">{shareUrl}</code>
            <button type="button" className="btn" onClick={() => void navigator.clipboard?.writeText(new URL(shareUrl, location.origin).toString())}>
              Copy link
            </button>
            <button type="button" className="btn btn-quiet" onClick={() => setShareUrl(null)}>
              Done
            </button>
          </div>
        </Dialog>
      ) : null}
      {herdrAsk ? (
        <GuardedSuspense what="Herdr dialog" fallback={<Loader label="Opening the herdr dialog…" overlay />}>
        <HerdrDialog
          session={herdrAsk.s}
          harnessName={boot.harnesses.find((h) => h.id === herdrAsk.s.harnessId)?.displayName ?? herdrAsk.s.harnessId}
          local={boot.auth.mode === "local"}
          onOpenHere={() => void openSession(herdrAsk.s, { newTab: herdrAsk.newTab, ignoreHerdr: true, ...(herdrAsk.workspace ? { workspace: herdrAsk.workspace } : {}) })}
          onClose={() => {
            setHerdrAsk(null);
            void refreshSessions();
          }}
        />
        </GuardedSuspense>
      ) : null}
      {handoverAsk ? (
        <GuardedSuspense what="Handover dialog" fallback={<Loader label="Opening the handover dialog…" overlay />}>
        <HandoverDialog
          session={handoverAsk.s}
          harnessName={boot.harnesses.find((h) => h.id === handoverAsk.s.harnessId)?.displayName ?? handoverAsk.s.harnessId}
          command={handoverAsk.s.handoverCommand ?? null}
          onReclaim={() => void openSession(handoverAsk.s, { newTab: handoverAsk.newTab, reclaim: true, ...(handoverAsk.workspace ? { workspace: handoverAsk.workspace } : {}) })}
          onClose={() => {
            setHandoverAsk(null);
            void refreshSessions();
          }}
        />
        </GuardedSuspense>
      ) : null}
      {sideForm !== null && chat ? <GuardedSuspense what="Side thread" fallback={<Loader label="Opening the side thread…" overlay />}><SideThreadDialog key={chat.chatId} turn={sideForm.turn} chat={chat} harnesses={offered} onSubmit={askSideThread} onClose={() => setSideForm(null)} /></GuardedSuspense> : null}
      {opinionTurn !== null && chat ? (
        <GuardedSuspense what="Second opinion" fallback={<Loader label="Opening the second opinion…" overlay />}>
        <SecondOpinionDialog
          turn={opinionTurn}
          from={chat.harnessId}
          harnesses={offered}
          onSubmit={askOpinion}
          onClose={() => setOpinionTurn(null)}
        />
        </GuardedSuspense>
      ) : null}
      {restoreTurn !== null && chat ? (
        <RestoreDialog
          chatId={chat.chatId}
          through={restoreTurn}
          canFork={chat.capabilities.supportsFork}
          onRestore={(paths, alsoFork) => restoreFiles(restoreTurn, paths, alsoFork)}
          onClose={() => setRestoreTurn(null)}
        />
      ) : null}
      {reviewOpen && chat ? (
        <GuardedSuspense what="Review panel" fallback={<Loader label="Opening the review panel…" overlay />}>
        <ReviewPanel
          key={chat.chatId}
          chatId={chat.chatId}
          items={chat.items}
          workspace={chat.workspace.path}
          workspaceId={chat.workspace.id}
          harnessId={chat.harnessId}
          status={chat.status}
          followUp={chat.capabilities.supportsFollowUp}
          harnesses={offered}
          onSent={(targetChatId) => {
            // The batch went elsewhere: show that chat beside this one, and leave the review open here.
            void api<ChatSnapshot>(`/api/chats/${targetChatId}`)
              .then((snapshot) => setTabState((current) => placeChat(current, snapshot, { newTab: true, background: true })))
              .catch(() => undefined);
            void refreshSessions();
          }}
          onClose={() => setReviewOpen(false)}
        />
        </GuardedSuspense>
      ) : null}
      {paletteOpen ? <GuardedSuspense what="Commands" fallback={<Loader label="Opening commands…" overlay />}><CommandPalette items={paletteItems()} onClose={() => setPaletteOpen(false)} onPreviewEnd={endPreview} /></GuardedSuspense> : null}
      {shortcutsOpen ? <GuardedSuspense what="Keyboard shortcuts" fallback={<Loader label="Opening keyboard shortcuts…" overlay />}><ShortcutSheet onClose={() => setShortcutsOpen(false)} /></GuardedSuspense> : null}
      {promptsOpen ? <GuardedSuspense what="Saved prompts" fallback={<Loader label="Opening saved prompts…" overlay />}><SavedPromptsDialog {...promptsOpen} onClose={() => setPromptsOpen(null)} /></GuardedSuspense> : null}
      {memoryOpen ? <GuardedSuspense what="Memory" fallback={<Loader label="Opening memory…" overlay />}><MemoryDialog at={chat ? `chatId=${chat.chatId}` : workspace ? `workspaceId=${workspace.id}` : null} onClose={() => setMemoryOpen(false)} onToast={toasts.push} /></GuardedSuspense> : null}
      {timelineOpen && chat ? (
        <GuardedSuspense what="File timeline" fallback={<Loader label="Opening file timeline…" overlay />}>
        <TimelineDialog
          key={chat.chatId}
          chatId={chat.chatId}
          onUndo={(turn) => {
            setTimelineOpen(false);
            setRestoreTurn(turn);
          }}
          onClose={() => setTimelineOpen(false)}
        />
        </GuardedSuspense>
      ) : null}
      {usageOpen ? (
        <GuardedSuspense what="Usage" fallback={<Loader label="Opening usage…" overlay />}>
        <UsageDialog harnesses={boot.harnesses} limits={limits} onRefresh={refreshLimits} onOpenSession={(s, ws) => void openSession(s, ws ? { workspace: ws } : {})} onClose={() => setUsageOpen(false)} />
        </GuardedSuspense>
      ) : null}
      {dashboardOpen ? (
        <GuardedSuspense what="Dashboard" fallback={<Loader label="Opening the dashboard…" overlay />}>
        <Dashboard
          overview={overview}
          rooms={roomsList}
          bots={botsList}
          harnesses={offered}
          onOpenSession={(s, ws) => {
            // The board reaches every harness, so the scope follows the card it opens, as Team's does.
            if (s.harnessId !== harnessId) chooseHarness(s.harnessId);
            surfaceSwap(() => setDashboardOpen(false));
            void openSession(s, ws ? { workspace: ws } : {});
          }}
          onOpenRoom={(roomId) => {
            surfaceSwap(() => setDashboardOpen(false));
            openRoom(roomId);
          }}
          onClose={() => surfaceSwap(() => setDashboardOpen(false))}
        />
        </GuardedSuspense>
      ) : null}
      {viewer && searchWorkspace ? <GuardedSuspense what="File viewer" fallback={<Loader label="Opening the file viewer…" overlay />}><FileViewer workspace={searchWorkspace} request={viewer.request} changes={chat ? changes : []} onClose={() => setViewer(null)} /></GuardedSuspense> : null}
      {chatSearch !== null ? (
        <GuardedSuspense what="Chat search" fallback={<Loader label="Opening chat search…" overlay />}>
        <ChatSearch
          harnesses={available}
          initialQuery={chatSearch}
          overview={overview}
          onOpen={(r, word, ws) => {
            setFindAsk({ query: word, nonce: Date.now(), sessionId: r.session.id, chatId: r.session.liveChatId ?? null });
            void openSession(r.session, ws ? { workspace: ws } : {});
          }}
          onClose={() => setChatSearch(null)}
        />
        </GuardedSuspense>
      ) : null}
      {searchOpen && searchWorkspace ? <GuardedSuspense what="Project search" fallback={<Loader label="Opening project search…" overlay />}><ProjectSearch workspace={searchWorkspace} onClose={() => setSearchOpen(false)} /></GuardedSuspense> : null}
      {pairOpen ? <PairDialog urls={boot.pairing.urls} username={boot.auth.username} onClose={() => setPairOpen(false)} /> : null}
    </div>
    </ToolStyleContext.Provider>
  );
}

/** Wide enough for a chat beside the main one. */
/** The longest a start screen waits for its chat's first prompt before the chat shows as it is. */
const START_HOLD_MS = 3000;

const SPLIT_QUERY = "(min-width: 1180px)";

/** What the chat beside leaves the page and the page's own panes, in the row that holds them all. */
const pageRoom = (split: HTMLElement) => split.clientWidth - (split.querySelector<HTMLElement>(".side-pane-slot")?.offsetWidth ?? 0);

/**
 * The header's context button. Where the composer's status pills live in the context panel (status-place.ts), it is
 * also the way to them, so while the panel is not showing its cards it carries their count: a queued message or a
 * running job moved out of the dock, and the badge says it is there. Its own component, so a pill's count re-renders
 * this button rather than the whole app.
 */
function ContextButton({ chat, live, wide, closed, fallbackUsage, onClick }: { chat: ChatSnapshot; /** The island holds the panel: only the usage fallback is left here. */ live: boolean; wide: boolean; closed: boolean; fallbackUsage: React.ReactNode; onClick: (event: React.MouseEvent<HTMLButtonElement>) => void }) {
  const chatId = chat.chatId;
  const inPanel = useStatusInPanel();
  const showing = useDockSlot(chatId) !== null;
  const { news } = useDockContents(chatId);
  const summary = contextSummary(chat, inPanel && !showing ? news : 0);
  const label = !wide ? "Expand chat context" : closed ? "Show chat context" : "Hide chat context";
  if (live) return fallbackUsage ? <span className="head-context-group">{fallbackUsage}</span> : null;
  return (<span className={`head-context-group${fallbackUsage ? " has-usage" : ""}`}>
    {fallbackUsage}
    <button type="button" className={`icon-btn head-context${wide && !closed ? " is-on" : ""}${summary.priority === "requests" ? " is-asking" : ""}`} aria-label={summary.name ? `${label}, ${summary.name}` : label} aria-description={summary.description || undefined} aria-expanded={wide ? !closed : undefined} aria-controls={wide && !closed ? "chat-context-panel" : undefined} title={summary.description || "Active work, agent runs and review context"} onClick={onClick}>
      {summary.priority === "requests" ? <IconWarning size={16} /> : <IconSidebar size={16} />}
      {summary.count > 0 ? <span className="head-badge" aria-hidden="true">{summaryBadge(summary.count)}</span> : null}
    </button>
  </span>);
}

/** What a mark change did, for its toast. */
function markToast(change: MarkChange, title: string): string {
  const name = `“${title.length > 40 ? `${title.slice(0, 39)}…` : title}”`;
  if (change.pinned !== undefined) return `${change.pinned ? "Pinned" : "Unpinned"} ${name}`;
  if (change.archived !== undefined) return `${change.archived ? "Archived" : "Unarchived"} ${name}`;
  if (change.settled !== undefined) return `${change.settled ? "Settled" : "Unsettled"} ${name}`;
  if (change.snoozedUntil) return `Snoozed ${name} until ${wakeLabel(change.snoozedUntil)}`;
  return `Woke ${name}`;
}

