// awui's Tern client: atui's state (the same server calls and Solid signals,
// atui/state.ts) drawn as one Tern surface instead of a terminal grid. The
// surface is `inline`, so the chat lives in the pane's scrollback and stays
// there when the client quits: `main` holds the conversation, `dock` the
// composer Tern pins to the bottom, `layer` the menus and the Usage screen. One Solid effect turns
// the state into a view and hands it to the SDK, which sends only what
// changed, under Tern's flow control. Keys come from the pty (Tern never
// edits our text); clicks and native edits come as events to the handlers the
// view attached. The keys are atui's: C-k commands, C-x then a letter.
import { openDebugLog } from "./debug-log.js";
import { createEffect, createMemo, createRoot, createSignal, on, onCleanup, untrack } from "solid-js";
import { blobId, span, ui, html, type Key, type Node, type Session, type Surface } from "@stencil-hq/tern";
import { canCopy, cannotCopyReason, handoffBlocked, handoffSource, HANDOFF_LABELS, HANDOFF_SHORT_HINTS, HANDOFF_WRITTEN_CHOOSE, HANDOFF_WRITTEN_ROW, handoffWrittenRow, howFor, limitedHarnessNames, planWriter, writerHarnesses } from "../shared/handoff.js";
import type { ChatSnapshot, GitDiffSide, GitFileDiff, GitHubCheckView, HarnessStatus, IntegrationRecord, InteractionRequest, ModelInfo, PrStack, RaceSummary, ReviewThread, SavedPrompt, SecondOpinion, SlashCommand, Tour } from "../shared/protocol.js";
import type { ChatState } from "../web/chat-state.js";
import { buildTurns, ago as agoMs, shortAgo } from "../web/turns.js";
import { turnMarkdown } from "../web/turn-markdown.js";
import { plainTitle } from "../web/plain-title.js";
import { isBusy } from "../web/session-groups.js";
import { phaseDelay, workingPhase } from "../web/working-phase.js";
import { appCommands, isSkill, mergeCommands, sideCommand, skillMenu, skillName, slashMenu } from "../web/commands.js";
import { sentPrompts, recallStep, type Recall } from "../web/prompt-history.js";
import { blanks, matchPrompts, nextBlank, promptGist } from "../web/prompt-blanks.js";
import type { Atui } from "../atui/state.js";
import { accentOf } from "../atui/theme.js";
import { applyMention, ghostCompletion, mentionAt, type News } from "../atui/assist.js";
import { optionsOf } from "../atui/requests.js";
import { isDenial } from "../shared/approval.js";
import { applyEdit, draftState, editKey, insert, lineStep, moveTo, setText, undo as undoDraft, type Draft, type DraftState } from "./draft.js";
import { conversation, firstFailedCall, headNode, PAGE_ID, PAGE_KEY, plural, TURN_WINDOW } from "./view.js";
import { clearSession, CLEAR_STATUS, newsStands, programStatus, sessionReport } from "./status.js";
import { trayCards, type TrayCard } from "./tray.js";
import { ANSWER_ID, dock, EDITOR_ID, inputReady } from "./dock.js";
import { AT_CARET, filterItems, groupPalette, menuNode, moveSelection, sessionRows, SHEETS, type Menu, type MenuItem, type MenuKind } from "./overlays.js";
import { levelTitle } from "../web/config-summary.js";
import { effortFor, harnessRowMark, modelRows, modelScopes, stepEffort, stepScope, type Effort } from "./models.js";
import { stepRange, USAGE_SCROLL_ID, usageNode, type UsageScreen } from "./usage.js";
import { chatWidthLabel, CHAT_WIDTHS, nextChatWidth } from "../shared/chat-width.js";
import { findHits } from "./find.js";
import { TIMING_SCROLL_ID, timingNode } from "./timing.js";
import { CONTEXT_SCROLL_ID, contextNode } from "./context.js";
import { railNode, toolPlace } from "./rail.js";
import { DELEGATED_SCROLL_ID, delegatedNode } from "./delegated.js";
import { boardFilterLine, boardNode, cursorCard, moveCard, moveColumn, nextPrFilter, nextProject, type BoardCursor } from "./board.js";
import { teamNode } from "./team.js";
import { contextCards, gitSummaryLine } from "../web/context-panel.js";
import { railEntries, type RailEntry } from "../atui/rail.js";
import { ACTION_KEYS, moveRow, taskRows, type TaskRow } from "../atui/delegated.js";
import { moveTeam, openThreadReason, teamBotKey, teamFold, teamRows, toggleTeamFold, type TeamRow } from "../atui/team.js";
import { reviewActions, type ReviewAction, type ReviewFacts } from "../web/delegated-tasks.js";
import { BOARD_COLUMNS, boardCards, boardCounts, boardProjects, prStateOf, type PrFilter, type PrState, type PullRequestShape } from "../web/dashboard.js";
import { buildTeam } from "../web/team.js";
import { stylesheet, themeSheet } from "./look.js";
import { SIDEBAR_AUTO_FOLD, sidebarModel, sidebarNode, sidebarRail } from "./sidebar.js";
import { GIT_INPUT_ID, editMessage, gitNode, gitScreen, type GitScreen as GitScreenState } from "./git.js";
import { REVIEW_INPUT_ID, reviewNode, reviewScreen, rowId, type ReviewScreenState } from "./review.js";
import { GITHUB_INPUT_ID, TOUR_SCROLL_ID, editForm, formValue, githubForm, githubNode, githubState, nextField, tourNode, type GithubForm, type GithubState, type GithubStatusView, type TourView } from "./github.js";
import { startExamples, startHeading, startSetup } from "../web/start-screen.js";
import { collectChanges, placeThreads, type FileChanges, type PlacedThread } from "../web/review.js";
import { firstStop, moveCursor, moveFile, reviewRows, type ReviewRow } from "../atui/review.js";
import { anchorOf } from "../shared/review.js";
import { mergeNotes, prNumberOf } from "../shared/github-words.js";
import { editSignature, readMarks, type OriginMarks } from "../atui/attribution.js";

export interface TernOptions {
  /** The server, for links into the web UI. */
  url: string;
  version: string;
  /** The server's theme file's scheme, dark or light: its colours are the palette there (else Tern's own look, with the harness's colour). */
  polarity: "dark" | "light" | null;
  /** Write a sequence to the terminal outside TSP (a title, a notification, the clipboard). */
  write: (data: string) => void;
}

/** Two presses this close together are one gesture (Esc Esc stops, C-c C-c quits). */
const DOUBLE_MS = 800;

/** The C-x keys the Tern client has, in atui's table's words. */
const LEADER: Array<{ key: string; label: string }> = [
  { key: "s", label: "Sessions" },
  { key: "b", label: "Show or hide the sidebar" },
  { key: "n", label: "New chat" },
  { key: "a", label: "New chat in a new tab" },
  { key: "]", label: "Next tab" },
  { key: "[", label: "Previous tab" },
  { key: "w", label: "Close tab" },
  { key: "m", label: "Model" },
  { key: "t", label: "Thinking" },
  { key: "h", label: "Harness or hand off" },
  { key: "c", label: "Compact the context" },
  { key: "z", label: "Put undone files back" },
  { key: "o", label: "Open what the last notice is about" },
  { key: "e", label: "Open or fold all work" },
  { key: "f", label: "Show failed calls" },
  { key: "g", label: "Find in chat" },
  { key: "j", label: "Delegated work" },
  { key: "k", label: "Agents board" },
  { key: "T", label: "Team: bots and their threads" },
  { key: "p", label: "Active work" },
  { key: "l", label: "Chat width" },
  { key: "i", label: "Usage across chats" },
  { key: "y", label: "Copy the last answer" },
  { key: "u", label: "Git" },
  { key: "d", label: "Review changes" },
  { key: "q", label: "Quit" },
];

/** How long a key that was a command stays in the composer before it is taken back: long enough for Tern to draw one frame of it. */
const GIVE_BACK_MS = 34;

const base64 = (text: string) => Buffer.from(text, "utf8").toString("base64");

/** A copy of `set` with `id` in it or out of it. */
const toggled = (set: ReadonlySet<string>, id: string, on: boolean): ReadonlySet<string> => {
  const next = new Set(set);
  if (on) next.add(id);
  else next.delete(id);
  return next;
};

export function createTernApp(session: Session, app: Atui, opts: TernOptions) {
  return createRoot((dispose) => {
    // `closable`: the run lives on the server (C-x q says so), so closing the pane loses nothing and Tern asks
    // nothing before it goes.
    const surface: Surface = session.open({ mode: "inline", title: "awui", role: "awui.chat", closable: true });

    // ---- local state: what only this pane holds -----------------------------------------
    const [draft, setDraft] = createSignal<DraftState>(draftState());
    const [typeahead, setTypeahead] = createSignal(true);
    // What the composer shows for a moment in place of its draft: a key that was a command (see giveBack).
    const [taken, setTaken] = createSignal<Draft | null>(null);
    let takenTimer: ReturnType<typeof setTimeout> | undefined;
    const [answer, setAnswer] = createSignal<DraftState>(draftState());
    const [denying, setDenying] = createSignal(false);
    const [focus, setFocus] = createSignal<"editor" | "answer">("editor");
    const [menu, setMenu] = createSignal<Menu | null>(null);
    const [caretIndex, setCaretIndex] = createSignal(0);
    const [caretDismissed, setCaretDismissed] = createSignal(false);
    const [folds, setFolds] = createSignal<ReadonlyMap<string, boolean>>(new Map());
    const [allWork, setAllWork] = createSignal<boolean | null>(null);
    const [picked, setPicked] = createSignal<string | null>(null);
    const [shown, setShown] = createSignal(TURN_WINDOW);
    const [leader, setLeader] = createSignal(false);
    const [commands, setCommands] = createSignal<SlashCommand[] | null>(null);
    const [saved, setSaved] = createSignal<SavedPrompt[] | null>(null);
    const [files, setFiles] = createSignal<string[]>([]);
    const [notice, setNotice] = createSignal<Notice | null>(null);
    const [blobTick, setBlobTick] = createSignal(0);
    const [todosOpen, setTodosOpen] = createSignal(true);
    // The Usage screen: null while closed.
    const [usage, setUsage] = createSignal<UsageScreen | null>(null);
    // The Timing overlay's turn (an index into the chat's turns): null while closed.
    const [timing, setTiming] = createSignal<number | null>(null);
    // The queued message being edited, and where it is in the harness's queue.
    const [queueEdit, setQueueEdit] = createSignal<{ field: "steering" | "followUp"; index: number } | null>(null);
    // The context panel over the composer's chip; "Compacted ✓" for a moment after a compaction ends.
    const [contextOpen, setContextOpen] = createSignal(false);
    // The sessions sidebar (C-x b): open on a pane as wide as the web UI keeps its sidebar, folded below that,
    // unless toggled; crossing the width again forgets the toggle, as the web UI's narrow-window fold does.
    const [paneCols, setPaneCols] = createSignal(session.caps.cols);
    const [sidebarToggled, setSidebarToggled] = createSignal<boolean | null>(null);
    const sidebarShown = () => sidebarToggled() ?? paneCols() >= SIDEBAR_AUTO_FOLD;
    const [sideFolded, setSideFolded] = createSignal<ReadonlySet<string>>(new Set());
    const [sideExpanded, setSideExpanded] = createSignal<ReadonlySet<string>>(new Set());
    const toggleSidebar = () => setSidebarToggled(!sidebarShown());
    const [compacted, setCompacted] = createSignal(false);
    // The Git screen (C-x j): null while closed; `busy` names the write in flight.
    const [gitting, setGitting] = createSignal<GitScreenState | null>(null);
    const [gitBusy, setGitBusy] = createSignal<string | null>(null);
    // The Review screen (C-x d): the chat's changes, its threads, and the comment being written.
    const [reviewing, setReviewing] = createSignal<ReviewScreenState | null>(null);
    const [reviewMarks, setReviewMarks] = createSignal<{ chatId: string; signature: string; marks: OriginMarks } | null>(null);
    const [sendingReview, setSendingReview] = createSignal(false);
    // The GitHub screen (the palette's "GitHub"): the project's PR, its checks, its stack, and the tour.
    const [githubing, setGithubing] = createSignal<GithubState | null>(null);
    let compactedTimer: ReturnType<typeof setTimeout> | undefined;
    let recall: Recall | null = null;
    let lastEsc = 0;
    let lastLeft = 0;
    let lastCtrlC = 0;
    let noticeN = 0;
    let closed = false;
    let quit: () => void = () => undefined;

    // The latest notice's action (open that chat), for C-x o: the toast's button from the keyboard, and after it is gone.
    let lastAction: NoticeAction | null = null;
    const say = (text: string, tone: "success" | "info" | "error" = "info", action?: NoticeAction) => {
      if (action?.key === "o") lastAction = action;
      setNotice({ n: ++noticeN, text, tone, ...(action ? { action } : {}) });
    };

    // AWUI_TERN_LOG=<file> keeps every key and event the client reads, Tern's errors, and any view that failed, one JSON line each. The file is created 0600 and can hold typed secrets (see debug-log.ts).
    const log = openDebugLog(process.env.AWUI_TERN_LOG);

    // Timers' ages, kept per key (see ConversationCx.age); started over for each chat.
    const ages = new Map<string, number>();
    const ageOf = (key: string, at: number | undefined) => {
      if (at === undefined) return undefined;
      let a = ages.get(key);
      if (a === undefined) {
        a = Math.max(0, Date.now() - at);
        ages.set(key, a);
      }
      return a;
    };

    // Prompt images go to Tern once each, as blobs; a frame names them by id. Tern keeps blobs across a
    // client's restarts, so ask it first (a short wait, so a terminal that never answers still gets the bytes).
    const blobs = new Map<string, string | null>();
    const blobFor = (imageId: string, mimeType: string): string | null => {
      void blobTick();
      if (blobs.has(imageId)) return blobs.get(imageId) ?? null;
      blobs.set(imageId, null);
      void app.image(imageId).then(async (bytes) => {
        if (!bytes || closed) return;
        const id = blobId(bytes);
        const held = await Promise.race([session.blobs([id]), new Promise<string[]>((resolve) => setTimeout(() => resolve([]), 250))]);
        blobs.set(imageId, held.includes(id) ? id : session.blob(bytes, mimeType));
        setBlobTick((n) => n + 1);
      });
      return null;
    };

    // What these effects follow, as memos: `on()` runs again whenever its source's signals change, and the chat
    // signal changes with every streamed event, so it must see a value that changes only when the thing does.
    const chatId = createMemo(() => app.chat()?.chatId);
    const requestId = createMemo(() => app.chat()?.pending[0]?.id);
    const mentionQuery = createMemo(() => mentionAt(draft().draft.text)?.query);
    const toastId = createMemo(() => app.toasts().at(-1)?.id);

    // The turns a chat was drawn with when it opened: they draw still, and only later turns animate in.
    let loadedTurns: Set<string> | null = null;
    const arrived = (turnId: string): boolean => loadedTurns !== null && !loadedTurns.has(turnId);

    // A new chat starts its own folds, window, and timers.
    createEffect(
      on(
        chatId,
        () => {
          loadedTurns = null;
          ages.clear();
          setFolds(new Map());
          setAllWork(null);
          setPicked(null);
          setShown(TURN_WINDOW);
          setCommands(null);
          setTiming(null);
          setQueueEdit(null);
          setContextOpen(false);
          setGitting(null);
          setReviewing(null);
          setReviewMarks(null);
          setGithubing(null);
        },
      ),
    );

    // What the live turn is doing, held steady as the web UI's fold label is (useSteadyPhase): a new phase waits
    // until the last has been up PHASE_HOLD_MS, so a burst of fast calls does not flicker. The clock lives here,
    // not in the view, which is handed the phase shown.
    const wantedPhase = createMemo(() => {
      const c = app.chat();
      const turn = c && isBusy(c.status) ? buildTurns(c.items, c.status, c.runStartedAt).at(-1) : undefined;
      return c && turn?.live ? workingPhase(turn, c.workspace.path) : "";
    });
    const [phase, setPhase] = createSignal("");
    let phaseAt = 0;
    let phaseTimer: ReturnType<typeof setTimeout> | undefined;
    createEffect(
      on(
        wantedPhase,
        (wanted) => {
          clearTimeout(phaseTimer);
          // No phase (the run is over) shows at once and starts the hold afresh, so the next run's first phase is not held back.
          const wait = wanted ? phaseDelay(phaseAt, Date.now()) : 0;
          const show = () => {
            phaseAt = wanted ? Date.now() : 0;
            setPhase(wanted);
          };
          if (wait === 0) show();
          else phaseTimer = setTimeout(show, wait);
        },
      ),
    );
    onCleanup(() => clearTimeout(phaseTimer));

    // "Compacted ✓" for two seconds after a compaction ends, as the web UI's context chip shows it.
    let wasCompacting = false;
    createEffect(() => {
      const compacting = app.chat()?.status === "compacting";
      if (wasCompacting && !compacting) {
        setCompacted(true);
        clearTimeout(compactedTimer);
        compactedTimer = setTimeout(() => setCompacted(false), 2000);
      }
      if (compacting) setCompacted(false);
      wasCompacting = compacting;
    });
    onCleanup(() => clearTimeout(compactedTimer));
    // The dock's git row (and the Git screen) follow a run: the status is read again when one ends, as the web composer does.
    createEffect(
      on(
        () => {
          const c = app.chat();
          return c ? (isBusy(c.status) ? "busy" : c.status) : "";
        },
        (state, before) => {
          if (before === "busy" && state !== "busy") void app.refreshGit();
        },
      ),
    );
    const harness = (): HarnessStatus | null => app.harness();

    // ---- the look: palette by theme and harness, the sheet once ---------------------------
    // The chat width (config.yml's chat_width) sets the page and dock caps, and the sidebar (or its folded rail) moves
    // them right: a change re-sends the sheet under its name.
    createEffect(() => surface.stylesheet("awui", stylesheet(app.boot()?.ui.chatWidth ?? null, sidebarShown() ? "open" : "rail")));
    // Tern's appearance (a `theme` event when it switches): a theme file's scheme is used only in its own.
    const [dark, setDark] = createSignal(session.caps.dark);
    // Counts the times ← ← asked for the tray: each new value moves the keyboard into its cards.
    const [trayAsks, setTrayAsks] = createSignal(0);
    // Another terminal attached to this pane may draw less: Tern then takes a feature back.
    const [hasTray, setHasTray] = createSignal(session.caps.features.includes("tray"));
    createEffect(() => {
      const h = harness();
      surface.stylesheet("awui-theme", themeSheet(app.theme(), accentOf(app.theme(), h?.accent), opts.polarity, dark()));
    });

    // The pane's title follows the chat, as the web UI's tab does; what the chat is doing is Tern's own mark beside it (below).
    createEffect(() => {
      const c = app.chat();
      const title = (c?.title ? plainTitle(c.title) : "awui").replace(/[\u0000-\u001f\u007f-\u009f]/g, " ");
      opts.write(`\x1b]2;${title}\x1b\\`);
    });

    // The pane's state, for Tern's tab marks and inbox (status.ts). `ran` is the chat whose run ended while it was shown.
    let running: string | null = null;
    let ran: string | null = null;
    let reported = "";
    createEffect(() => {
      const c = app.chat();
      if (c && isBusy(c.status)) running = c.chatId;
      else {
        ran = c && (running === c.chatId || ran === c.chatId) ? c.chatId : null;
        running = null;
      }
      const report = programStatus(c, phase(), ran !== null);
      if (report === reported) return;
      reported = report;
      opts.write(report);
    });
    onCleanup(() => opts.write(CLEAR_STATUS));

    // The sessions not shown: each one's news as a record of its own, taken back once it is opened, answered, or running again.
    const told = new Map<string, News["kind"]>();
    let lastNews = 0;
    createEffect(() => {
      for (const t of app.toasts()) {
        if (t.id <= lastNews) continue;
        lastNews = t.id;
        told.set(t.sessionId, t.kind);
        opts.write(sessionReport({ ...t, title: plainTitle(t.title) }));
      }
      const sessions = app.overview().sessions;
      for (const [id, kind] of told) {
        if (newsStands(kind, sessions.find((s) => s.id === id), app.chat()?.sessionId === id)) continue;
        told.delete(id);
        opts.write(clearSession(id));
      }
    });

    // ---- the composer's menus: / and $ and # at the start, @ at the end -------------------
    const caretKind = createMemo((): MenuKind | null => {
      if (focus() !== "editor" || caretDismissed() || menu()) return null;
      const text = draft().draft.text;
      if (/^\/\S*$/.test(text)) return "slash";
      if (/^\$\S*$/.test(text) && (commands() ?? []).some(isSkill)) return "skill";
      if (/^#\S*$/.test(text) && (saved()?.length ?? 0) > 0) return "prompts";
      if (mentionAt(text) && files().length > 0) return "files";
      return null;
    });
    // The menu's text: a caret move alone keeps the row selected.
    const caretText = createMemo(() => caretKind() && draft().draft.text);
    // Commands and skills are asked for when / or $ is first typed; saved prompts on #.
    createEffect(() => {
      const text = draft().draft.text;
      const c = app.chat();
      if ((text.startsWith("/") || text.startsWith("$")) && untrack(commands) === null) {
        // The server's flags gate its app commands: an older one advertises no side chat.
        setCommands(mergeCommands([], app.features()));
        if (c) {
          app.server
            .call<{ commands: SlashCommand[] }>(`/api/chats/${c.chatId}/commands`)
            .then((r) => setCommands(mergeCommands(r.commands, app.features())))
            .catch(() => undefined);
        }
      }
      if (text.startsWith("#") && untrack(saved) === null) {
        setSaved([]);
        app.server
          .call<{ prompts: SavedPrompt[] }>("/api/prompts")
          .then((r) => setSaved(r.prompts))
          .catch(() => undefined);
      }
    });
    let fileTimer: ReturnType<typeof setTimeout> | undefined;
    createEffect(
      on(
        mentionQuery,
        (q) => {
          clearTimeout(fileTimer);
          if (q === undefined) return setFiles([]);
          fileTimer = setTimeout(() => void app.searchFiles(q).then((list) => mentionAt(draft().draft.text)?.query === q && setFiles(list.slice(0, 12))), 80);
        },
      ),
    );
    createEffect(
      on(
        caretText,
        () => setCaretIndex(0),
      ),
    );
    // A menu dismissed with Esc comes back once its trigger is typed again.
    createEffect(on(caretKind, (k) => k === null && setCaretDismissed(false)));

    const caretItems = createMemo((): MenuItem[] => {
      const k = caretKind();
      const text = draft().draft.text;
      const query = text.slice(1);
      const command = (c: SlashCommand, name: string): MenuItem => ({ id: name, label: name, ...(c.description ? { detail: c.description } : {}), ...(c.hint ? { value: c.hint } : {}) });
      if (k === "slash") return slashMenu(commands() ?? appCommands(app.features()), query).slice(0, 30).map((c) => command(c, `/${c.name}`));
      if (k === "skill") return skillMenu(commands() ?? [], query).slice(0, 30).map((c) => command(c, `$${skillName(c)}`));
      if (k === "prompts") return matchPrompts(saved() ?? [], query).slice(0, 30).map((p) => ({ id: p.name, label: `#${p.name}`, detail: promptGist(p) }));
      if (k === "files") return files().map((f) => ({ id: f, label: f, icon: "file" }));
      return [];
    });

    const ghost = () => {
      if (caretKind() !== "slash") return "";
      const best = caretItems()[caretIndex()];
      const c = best ? (commands() ?? appCommands(app.features())).find((x) => `/${x.name}` === best.id) : undefined;
      return ghostCompletion(draft().draft.text, c);
    };

    /** Put a saved prompt in the draft, its first blank selected to type over. */
    const putPrompt = (text: string) => {
      const first = blanks(text)[0];
      setDraft((s) => (first ? setText(s, text, first.end, first.start) : setText(s, text)));
    };

    const completeCaret = (item: MenuItem) => {
      const k = caretKind();
      const text = draft().draft.text;
      if (k === "prompts") {
        const p = (saved() ?? []).find((x) => x.name === item.id);
        if (p) putPrompt(p.text);
      } else if (k === "files") setDraft((s) => setText(s, applyMention(text, item.id)));
      else if (k === "skill") {
        const c = (commands() ?? []).find((x) => isSkill(x) && `$${skillName(x)}` === item.id);
        if (c) setDraft((s) => setText(s, `/${c.name} `));
      } else setDraft((s) => setText(s, `${item.id} `));
    };

    // ---- the explicit menus' rows --------------------------------------------------------
    const sessionItems = (): MenuItem[] =>
      sessionRows(app.overview(), { here: app.workspace()?.id ?? null, current: app.chat()?.sessionId ?? null, harnessName: (id) => app.boot()?.harnesses.find((h) => h.id === id)?.displayName ?? id });

    const modelItems = (scope = "all"): MenuItem[] => modelRows(app.pickerModels(), app.chips().model?.key ?? null, scope);
    /** The model picker's slider: the efforts of the highlighted model, on the one it would run at. */
    const menuEffort = (m: Menu, key: string | undefined): Effort | null => {
      if (!key || !(app.chat()?.capabilities ?? harness()?.capabilities)?.supportsThinkingLevel) return null;
      const steps = key === app.chips().model?.key ? app.pickerLevels() : (app.pickerModels().find((x) => x.key === key)?.levels ?? []);
      return effortFor(steps, m.effort, app.chips().level);
    };
    /** The model picker on another provider, its highlight back on the model in use when that one is there. */
    const setScope = (m: Menu, scope: string) => setMenu({ ...m, scope, selected: Math.max(0, m.query.trim() ? 0 : modelItems(scope).findIndex((i) => i.current)) });

    const thinkingItems = (): MenuItem[] => {
      const current = app.chips().level;
      return app.pickerLevels().map((l) => ({ id: l, label: levelTitle(l), current: l === current }));
    };

    const permissionItems = (): MenuItem[] => {
      const config = app.chat()?.config;
      if (!config?.permissionModes) return [];
      return config.permissionModes.map((m) => ({ id: m.id, label: m.label, detail: m.description, current: m.id === config.permissionMode, ...(m.caution ? { dot: "warning" } : {}) }));
    };

    const harnessItems = (): MenuItem[] =>
      (app.boot()?.harnesses ?? []).map((h) => ({
        id: h.id,
        label: h.displayName,
        mark: harnessRowMark(h),
        detail: app.chat() && h.id !== harness()?.id ? `hand this chat off · ${HANDOFF_SHORT_HINTS[howFor(h)]}` : (h.version ?? ""),
        current: h.id === harness()?.id,
        ...(h.available ? {} : { disabled: h.reason ?? "Not available" }),
      }));

    /** The handoff's target, the model picked for it (null: its default), and its models once read. */
    const [handoffTo, setHandoffTo] = createSignal<HarnessStatus | null>(null);
    const [handoffModel, setHandoffModel] = createSignal<string | null>(null);
    const [handoffModels, setHandoffModels] = createSignal<{ models: ModelInfo[]; defaultModel: { model: string; thinkingLevel: string | null } | null } | null>(null);
    const handoffModelLabel = () => {
      const key = handoffModel() ?? handoffModels()?.defaultModel?.model ?? null;
      return key ? (handoffModels()?.models.find((m) => m.key === key)?.name ?? key) : "default";
    };
    /** The writer the user chose for a model-written summary (null: the default, as the server would pick it), and its models once read. */
    const [writerPick, setWriterPick] = createSignal<{ harness: string; model: string | null } | null>(null);
    const [writerModels, setWriterModels] = createSignal<{ id: string; models: ModelInfo[]; defaultModel: { model: string; thinkingLevel: string | null } | null } | null>(null);
    /** Whether a model can write the summary here and who by default (shared with the web and atui). */
    const writerPlan = () => {
      const c = app.chat();
      const target = handoffTo();
      const harnesses = app.boot()?.harnesses ?? [];
      if (!c || !target) return null;
      return planWriter({
        source: handoffSource(c, harnesses),
        limits: app.limits(),
        target: { id: target.id, displayName: target.displayName, model: handoffModel(), limited: limitedHarnessNames(app.limits()).has(target.displayName) },
        harnesses,
        includeWebOnly: false,
      });
    };
    const effectiveWriter = (): { harness: string; model: string | null } | null => {
      const plan = writerPlan();
      return writerPick() ?? (plan?.ok ? plan.writer : null);
    };
    const writerHarness = () => app.boot()?.harnesses.find((h) => h.id === effectiveWriter()?.harness);
    /** Reads the effective writer's models (once per writer) for its row and its model menu. */
    const readWriterModels = () => {
      const h = writerHarness();
      if (!h?.capabilities.supportsModelSelection || writerModels()?.id === h.id) return;
      void app.handoffCatalog(h.id).then((catalog) => effectiveWriter()?.harness === h.id && setWriterModels({ id: h.id, ...catalog }));
    };
    const writerModelLabel = (): string | null => {
      const key = effectiveWriter()?.model ?? null;
      const known = writerModels()?.id === effectiveWriter()?.harness ? writerModels() : null;
      return key ? (known?.models.find((m) => m.key === key)?.name ?? key) : null;
    };
    /** The second step of a handoff, as atui's second picker: how it continues (from code, or a model writes it), then the model; the first row Enter takes is the target's default way. */
    const handoffItems = (): MenuItem[] => {
      const target = handoffTo();
      if (!target) return [];
      const rows: MenuItem[] = (["copy", "summary"] as const).map((how) => ({
        id: how,
        label: HANDOFF_LABELS[how],
        detail: how === "copy" && !canCopy(target) ? cannotCopyReason(target.displayName) : HANDOFF_SHORT_HINTS[how],
        current: howFor(target) === how,
        ...(how === "copy" && !canCopy(target) ? { disabled: cannotCopyReason(target.displayName) } : {}),
      }));
      const plan = writerPlan();
      const writer = effectiveWriter();
      if (plan && !plan.ok) rows.push({ id: "written", label: HANDOFF_WRITTEN_ROW, detail: plan.reason, disabled: plan.reason });
      else if (plan?.ok && writer) {
        rows.push({ id: "written", label: handoffWrittenRow(writerHarness()?.displayName ?? writer.harness, writerModelLabel()), detail: !writerPick() && plan.note ? "chat limited" : "" });
        rows.push({ id: "written-choose", label: HANDOFF_WRITTEN_CHOOSE, detail: "pick the writer" });
      }
      if (target.capabilities.supportsModelSelection) rows.push({ id: "model", label: `Model: ${handoffModelLabel()} ▸`, detail: "pick one" });
      // A chat with no session, or no prompts and no draft, has nothing to hand over: every way is off, with the reason.
      const c = app.chat();
      const blocked = c ? handoffBlocked({ ...handoffSource(c, app.boot()?.harnesses ?? []), hasDraft: draft().draft.text.trim() !== "" }) : null;
      return blocked ? rows.map((r) => ({ ...r, disabled: blocked })) : rows;
    };
    const handoffModelItems = (): MenuItem[] =>
      (handoffModels()?.models ?? []).map((m) => ({ id: m.key, label: m.name, detail: m.provider, keywords: m.key, current: m.key === (handoffModel() ?? handoffModels()?.defaultModel?.model) }));
    const writerItems = (): MenuItem[] =>
      writerHarnesses(app.boot()?.harnesses ?? [], { includeWebOnly: false }).map((h) => ({ id: h.id, label: h.displayName, detail: h.id === app.chat()?.harnessId ? "this chat's harness" : (h.version ?? ""), current: h.id === effectiveWriter()?.harness }));
    const writerModelItems = (): MenuItem[] => {
      const known = writerModels()?.id === effectiveWriter()?.harness ? writerModels() : null;
      return (known?.models ?? []).map((m) => ({ id: m.key, label: m.name, detail: m.provider, keywords: m.key, current: m.key === (effectiveWriter()?.model ?? known?.defaultModel?.model) }));
    };
    /** Handing a chat off asks first: picking its target opens this step. */
    const openHandoff = (target: HarnessStatus) => {
      setHandoffTo(target);
      setHandoffModel(null);
      setHandoffModels(null);
      setWriterPick(null);
      setWriterModels(null);
      if (target.capabilities.supportsModelSelection) void app.handoffCatalog(target.id).then((catalog) => handoffTo()?.id === target.id && setHandoffModels(catalog));
      readWriterModels();
      const items = handoffItems();
      setMenu({ kind: "handoff", title: `Hand off to ${target.displayName}`, query: "", selected: Math.max(0, items.findIndex((i) => i.current)) });
    };

    const leaderItems = (): MenuItem[] => LEADER.map((k) => ({ id: k.key, label: k.label, value: `C-x ${k.key}` }));

    /** The places the open find menu's query is in the chat, already the rows it shows (not filtered again). */
    const findItems = (query: string): MenuItem[] => {
      const c = app.chat();
      if (!c) return [];
      return findHits(buildTurns(c.items, c.status, c.runStartedAt), PAGE_ID, query).map((hit, i) => ({ id: String(i), label: hit.label, detail: hit.detail, value: `turn ${hit.turn + 1}`, icon: "search" }));
    };

    const paletteItems = (): MenuItem[] => {
      const c = app.chat();
      const idle = c ? !isBusy(c.status) : true;
      const items: MenuItem[] = [
        { id: "x:s", label: "Browse sessions", value: "C-x s", icon: "session" },
        { id: "x:b", label: sidebarShown() ? "Hide the sidebar" : "Show the sidebar", value: "C-x b", icon: "sidebar", keywords: "sessions list projects" },
        { id: "x:n", label: "New chat", value: "C-x n", icon: "plus" },
        { id: "x:a", label: "New chat in a new tab", value: "C-x a", icon: "tabs-h" },
      ];
      if (app.tabs().tabs.length > 1) items.push({ id: "x:]", label: "Next tab", value: "C-x ]", icon: "arrow-right" }, { id: "x:[", label: "Previous tab", value: "C-x [", icon: "arrow-left" });
      if (app.tabs().tabs.length > 0) items.push({ id: "x:w", label: "Close this tab", value: "C-x w", icon: "x" });
      const caps = c?.capabilities ?? harness()?.capabilities;
      if (caps?.supportsModelSelection) items.push({ id: "x:m", label: "Change the model…", value: "C-x m", icon: "model" });
      if (caps?.supportsThinkingLevel) items.push({ id: "x:t", label: "Change the thinking level…", value: "C-x t", icon: "brain" });
      if (caps?.supportsModelSelection) items.push({ id: "models-refresh", label: "Refresh models", icon: "repeat", keywords: "reload default list", ...(idle ? {} : { disabled: "Wait until the agent is idle" }) });
      if (c?.capabilities.supportsPermissionMode && c.config.permissionModes?.length) items.push({ id: "permission", label: "Change the permission mode…", icon: "shield" });
      items.push({ id: "x:h", label: c ? "Hand off to another harness…" : "Choose the harness…", value: "C-x h", icon: c ? "handoff" : "swap" });
      if (c?.capabilities.supportsCompact) items.push({ id: "x:c", label: "Compact the context", value: "C-x c", icon: "compaction", ...(idle ? {} : { disabled: "Wait until the agent is idle" }) });
      if (c && isBusy(c.status)) items.push({ id: "stop", label: "Stop the agent", value: "Esc Esc", icon: "stop" });
      items.push({ id: "x:e", label: allWork() ? "Fold all work" : "Open all work", value: "C-x e", icon: "expand" });
      if (c) items.push({ id: "x:f", label: "Show failed calls", value: "C-x f", icon: "x-circle", ...(c.items.some((i) => i.kind === "tool" && i.status === "error") ? {} : { disabled: "No call has failed in this chat" }) });
      if (c) items.push({ id: "x:g", label: "Find in chat…", value: "C-x g", icon: "search", keywords: "search transcript" });
      // The shared chat width (config.yml's chat_width), as the web UI's Settings dialog sets it (C-x l cycles).
      CHAT_WIDTHS.forEach((w) => items.push({ id: `width:${w}`, label: `Chat width: ${chatWidthLabel(w)}`, icon: "columns", keywords: "column layout measure", current: (app.boot()?.ui.chatWidth ?? null) === w }));
      if (c && buildTurns(c.items, c.status, c.runStartedAt).length > 0) items.push({ id: "timing", label: "Timing of the latest turn", icon: "clock", keywords: "waterfall speed slow" });
      items.push({ id: "x:i", label: "Usage", value: "C-x i", icon: "chart", keywords: "tokens cost limits spend" });
      items.push({ id: "x:k", label: "Agents: every session, by column", value: "C-x k", icon: "kanban", keywords: "dashboard board needs working done" });
      items.push({ id: "x:T", label: "Team: bots and their threads", value: "C-x T", icon: "users", keywords: "bots team threads harness researcher list" });
      if (c) items.push({ id: "x:p", label: "Active work: workers, jobs, questions, context", value: "C-x p", icon: "layers", keywords: "context panel rail" });
      if (c) items.push({ id: "x:j", label: "Delegated work: review a worker…", value: "C-x j", icon: "task", keywords: "task review apply patch", ...(c.delegated && c.delegated.length > 0 ? {} : { disabled: "This chat has delegated nothing" }) });
      // The project's screens need a chat on the server (the git status rides on it); offered with the reason when there is none.
      items.push({ id: "x:u", label: "Git: stage, commit, and the diffs", value: "C-x u", icon: "git", keywords: "branch status stage commit diff", ...(c ? {} : { disabled: "Open a chat first: the git screen reads this chat's project" }) });
      items.push({ id: "review", label: "Review changes…", value: "C-x d", icon: "message", keywords: "comments review pin resolve attribution", ...(c ? {} : { disabled: "No chat to review" }) });
      // The PR screens read the project alone; only the watch and the repair need a chat (their buttons say so).
      items.push({ id: "github", label: "GitHub for this project…", icon: "pr", keywords: "pull request checks push stack merge watch tour ci repair" });
      if (c) items.push({ id: "context", label: "Context and usage", icon: "gauge", keywords: "window tokens cache compact", ...(c.context ? {} : { disabled: "This harness has not reported the context yet" }) });
      if (c) items.push({ id: "x:y", label: "Copy the last answer", value: "C-x y", icon: "copy" });
      if (app.putBackable()) items.push({ id: "x:z", label: "Put the undone files back", value: "C-x z", icon: "undo" });
      if (lastAction) items.push({ id: "x:o", label: `${lastAction.label}: what the last notice is about`, value: "C-x o", icon: "open" });
      if (c) items.push({ id: "web", label: "Copy this chat's link in the web UI", icon: "globe", keywords: "browser open" });
      items.push({ id: "x:q", label: "Quit (the chat keeps running on the server)", value: "C-x q", icon: "log-out" });
      return items;
    };

    const menuItems = createMemo((): MenuItem[] => {
      const m = menu();
      if (!m) return caretItems();
      const rows: Partial<Record<MenuKind, () => MenuItem[]>> = { palette: paletteItems, sessions: sessionItems, model: () => modelItems(m.scope), thinking: thinkingItems, permission: permissionItems, harness: harnessItems, handoff: handoffItems, "handoff-model": handoffModelItems, "handoff-writer": writerItems, "handoff-writer-model": writerModelItems, find: () => findItems(m.query), leader: leaderItems };
      const all = rows[m.kind]?.() ?? [];
      // Find's rows are already the query's hits: filtering them again would drop a row whose label lacks a word.
      if (m.kind === "palette" && !m.query.trim()) return groupPalette(all);
      // A search ranks across providers, so its hits are one list and each says its provider itself.
      if (m.kind === "model" && m.query.trim()) return filterItems(all, m.query).map(({ group, ...i }) => ({ ...i, detail: i.detail ?? group }));
      return m.kind === "find" || !SHEETS.has(m.kind) ? all : filterItems(all, m.query);
    });

    const openMenu = (kind: MenuKind) => {
      setLeader(false);
      // The model and thinking pickers read the chat's config, or the start screen's catalog when no chat exists yet:
      // a pick there is kept and handed to the chat the first message creates.
      const items = kind === "model" ? modelItems() : kind === "thinking" ? thinkingItems() : kind === "permission" ? permissionItems() : kind === "harness" ? harnessItems() : [];
      const current = Math.max(0, items.findIndex((i) => i.current));
      setMenu({ kind, query: "", selected: current });
    };

    // ---- actions ---------------------------------------------------------------------------
    const copy = (text: string) => {
      opts.write(`\x1b]52;c;${base64(text)}\x1b\\`);
      say("Copied", "success");
    };

    const lastAnswer = (): string | null => {
      const c = app.chat();
      if (!c) return null;
      const turns = buildTurns(c.items, c.status, c.runStartedAt);
      for (let i = turns.length - 1; i >= 0; i--) {
        const text = turns[i]?.answer?.text;
        if (text?.trim()) return text;
      }
      return null;
    };

    /** Opens the Timing overlay for the chat's turn at `index` (the palette's and an answer's clock icon). */
    const openTiming = (index: number) => {
      setLeader(false);
      setMenu(null);
      setUsage(null);
      if (index >= 0) setTiming(index);
    };

    /** Opens the context panel over the composer's chip (the web UI's popover). */
    const openContext = () => {
      if (!app.chat()?.context) return say("This harness has not reported the context yet");
      setLeader(false);
      setMenu(null);
      setUsage(null);
      setTiming(null);
      setContextOpen(true);
    };

    // ---- the Git screen: the chat's project's status, staged and committed by hand ---------
    /** The screen's one error goes to the notice toast, which carries the server's own text (a remote device may not write this checkout). */
    const gitWrite = async (kind: "stage" | "unstage", paths: string[]) => {
      const c = app.chat();
      if (!c || gitBusy()) return;
      setGitBusy(kind);
      try {
        await app.server.call(`/api/chats/${c.chatId}/git/${kind}`, { body: { paths } });
        say(kind === "stage" ? "Staged" : "Unstaged", "success");
      } catch (error) {
        say(error instanceof Error ? error.message : String(error), "error");
      } finally {
        setGitBusy(null);
        void app.refreshGit();
      }
    };
    const gitCommit = async () => {
      const c = app.chat();
      const message = gitting()?.message.trim();
      if (!c || !message || gitBusy()) return;
      setGitBusy("commit");
      try {
        await app.server.call(`/api/chats/${c.chatId}/git/commit`, { body: { message } });
        setGitting((s) => (s ? { ...s, message: "", writing: false } : s));
        say(`Committed ${app.git()?.lastCommit?.hash ?? ""} ${app.git()?.lastCommit?.subject ?? ""}`.trim(), "success");
      } catch (error) {
        say(error instanceof Error ? error.message : String(error), "error");
      } finally {
        setGitBusy(null);
        void app.refreshGit();
      }
    };
    const gitDiff = async (path: string, side: GitDiffSide) => {
      const c = app.chat();
      if (!c) return;
      setGitting((s) => (s ? { ...s, diff: { path, side, body: null } } : s));
      try {
        const body = await app.server.call<GitFileDiff>(`/api/chats/${c.chatId}/git/diff?path=${encodeURIComponent(path)}&side=${side}`);
        setGitting((s) => (s && s.diff?.path === path ? { ...s, diff: { path, side, body } } : s));
      } catch (error) {
        setGitting((s) => (s ? { ...s, diff: { path, side, body: { diff: null, note: error instanceof Error ? error.message : String(error) } } } : s));
      }
    };
    /** Opens the screen (the git status is refreshed for it, as the Info tab's is). */
    const openGit = () => {
      if (!app.chat()) return say("Open a chat first: the git screen reads this chat's project");
      setLeader(false);
      setMenu(null);
      setUsage(null);
      setTiming(null);
      void app.refreshGit();
      setGitting(gitScreen());
    };
    /** The Git screen's keys: while the message field has them it takes typing; Esc closes the diff, then the focus, then the screen. */
    const onGitKey = (key: Key): boolean => {
      const g = gitting();
      if (!g) return true;
      const { name, ctrl } = key;
      if (name === "escape" || (ctrl && name === "g")) {
        if (g.diff) setGitting({ ...g, diff: null });
        else if (g.writing) setGitting({ ...g, writing: false });
        else setGitting(null);
        return true;
      }
      if (!g.writing) {
        if (name === "enter" && !key.shift && !ctrl && (app.git()?.counts.staged ?? 0) > 0) setGitting({ ...g, writing: true });
        return true;
      }
      if (name === "enter" && !key.shift && !ctrl) {
        if (g.message.trim() && (app.git()?.counts.staged ?? 0) > 0) void gitCommit();
        return true;
      }
      if (name === "backspace") setGitting({ ...g, message: g.message.slice(0, -1) });
      else if (key.text && !ctrl && !key.alt && !key.meta) setGitting({ ...g, message: g.message + key.text });
      return true;
    };

    // ---- the Review screen: the chat's changes, its threads, one prompt to the agent -------
    const reviewFiles = () => {
      const c = app.chat();
      return c ? collectChanges(c.items, c.workspace.path) : [];
    };
    const openReview = () => {
      const c = app.chat();
      if (!c) return say("No chat to review");
      const files = collectChanges(c.items, c.workspace.path);
      if (files.length === 0) return say("The agent has not edited any files in this chat");
      setLeader(false);
      setMenu(null);
      setUsage(null);
      setTiming(null);
      setGitting(null);
      void app.loadReview(c.chatId);
      // The pins follow the lines the diffs show; a pin whose line moved is queued to the server so a batched prompt names it.
      void app.reanchorReview(c.chatId);
      const signature = editSignature(files);
      if (reviewMarks()?.chatId === c.chatId && reviewMarks()?.signature === signature) {
        setReviewing(reviewScreen(firstStop(reviewRows(files))));
        return;
      }
      setReviewMarks(null);
      setReviewing(reviewScreen(firstStop(reviewRows(files))));
      void readMarks(app.server, c.chatId, files).then((marks) => setReviewMarks({ chatId: c.chatId, signature, marks }));
    };
    const reviewRowsNow = () => reviewRows(reviewFiles());
    const moveCursorBy = (rows: ReviewRow[], by: number) => {
      const s = reviewing();
      if (!s) return;
      const at = moveCursor(rows, Math.min(Math.max(0, s.at), Math.max(0, rows.length - 1)), by);
      setReviewing({ ...s, at });
      if (rows[at]?.kind === "line") surface.reveal(rowId(at), "nearest");
    };
    const moveFileBy = (rows: ReviewRow[], by: 1 | -1) => {
      const s = reviewing();
      if (!s) return;
      const at = moveFile(rows, Math.min(Math.max(0, s.at), Math.max(0, rows.length - 1)), by);
      setReviewing({ ...s, at });
      if (rows[at]?.kind === "line") surface.reveal(rowId(at), "nearest");
    };
    /** The threads the cursor's line carries, placed the way the web panel places them. */
    const threadsAt = (s: ReviewScreenState): { row: Extract<ReviewRow, { kind: "line" }>; threads: PlacedThread[] } | null => {
      const row = reviewRowsNow()[s.at];
      if (!row || row.kind !== "line") return null;
      const c = app.chat();
      const threads = c ? (placeThreads(reviewFiles(), app.reviewComments(c.chatId)).placed.get(row.key) ?? []) : [];
      return { row, threads };
    };
    const startComment = () => {
      const s = reviewing();
      if (!s) return;
      const at = threadsAt(s);
      if (!at) return;
      const existing = at.threads[0];
      setReviewing({ ...s, writing: { key: at.row.key, ...(existing ? { threadId: existing.thread.id } : {}), text: "" } });
    };
    const saveComment = async () => {
      const s = reviewing();
      const c = app.chat();
      const w = s?.writing;
      const at = s ? threadsAt(s) : null;
      if (!s || !c || !w) return;
      const text = w.text.trim();
      if (!text) return;
      setReviewing({ ...s, writing: null });
      if (w.threadId) await app.replyReviewThread(c.chatId, w.threadId, text);
      else if (at) await app.createReviewThread(c.chatId, anchorOf(at.row.path, at.row.line), text);
    };
    const sendReviewComments = async () => {
      const c = app.chat();
      if (!c || sendingReview()) return;
      const threads = app.reviewComments(c.chatId);
      if (threads.filter((t) => t.status === "open").length === 0) return say("No open comments to send");
      const placed = placeThreads(reviewFiles(), threads);
      const stale = [...placed.placed.values()].flat().concat(placed.detached).filter((p) => p.stale).map((p) => p.thread.id);
      setSendingReview(true);
      await app.sendReview(c.chatId, stale);
      setSendingReview(false);
    };
    /** The Review screen's keys: while the comment box has them it takes typing; then the cursor, then the thread keys. */
    const onReviewKey = (key: Key): boolean => {
      const s = reviewing();
      if (!s) return true;
      const { name, ctrl, shift } = key;
      if (s.writing) {
        if (name === "escape" || (ctrl && name === "g")) return setReviewing({ ...s, writing: null }), true;
        if (name === "enter" && !shift && !ctrl) return void saveComment(), true;
        if (name === "backspace") setReviewing({ ...s, writing: { ...s.writing, text: s.writing.text.slice(0, -1) } });
        else if (key.text && !ctrl && !key.alt && !key.meta) setReviewing({ ...s, writing: { ...s.writing, text: s.writing.text + key.text } });
        return true;
      }
      const rows = reviewRowsNow();
      const c = app.chat();
      if (name === "escape" || name === "q" || (ctrl && name === "g")) return setReviewing(null), true;
      if (name === "down" || name === "j") return moveCursorBy(rows, 1), true;
      if (name === "up" || name === "k") return moveCursorBy(rows, -1), true;
      if (name === "pagedown") return moveCursorBy(rows, 8), true;
      if (name === "pageup") return moveCursorBy(rows, -8), true;
      if (name === "]" || name === "n") return moveFileBy(rows, 1), true;
      if (name === "[" || name === "p") return moveFileBy(rows, -1), true;
      if ((name === "enter" || name === "c") && rows[s.at]?.kind === "line") return startComment(), true;
      if (name === "r" || name === "x") {
        const at = threadsAt(s);
        const thread = at?.threads[0]?.thread;
        if (!at || !thread || !c) return true;
        if (name === "r") void app.resolveReviewThread(c.chatId, thread.id, thread.status === "open" ? "resolved" : "open");
        else void app.deleteReviewThread(c.chatId, thread.id);
        return true;
      }
      if (name === "s" && shift) return void sendReviewComments(), true;
      return true;
    };

    // ---- the GitHub screen: the project's PR, its checks, its stack, and the tour ----------
    const githubSay = (error: unknown) => say(error instanceof Error ? error.message : String(error), "error");
    /** Reads the status, then the checks and the current PR beside it (the web panel's order: the status carries why gh cannot be used). */
    const refreshGithub = async () => {
      const ws = app.workspace();
      if (!ws) return say("Start awui tern in a project folder to work there");
      setGithubing((s) => (s ? { ...s, busy: "load" } : s));
      try {
        const status = await app.server.call<GithubStatusView>(`/api/workspaces/${ws.id}/github`);
        if (!status.available) {
          setGithubing((s) => (s ? { ...s, status, checks: [], pr: null, stack: null, busy: null } : s));
          return;
        }
        const [checks, current] = await Promise.allSettled([
          app.server.call<{ checks: GitHubCheckView[] }>(`/api/workspaces/${ws.id}/github/checks`),
          app.server.call<{ pr: { url: string; title: string; state: string; isDraft: boolean } | null }>(`/api/workspaces/${ws.id}/github/pr`),
        ]);
        const stack = await app.server
          .call<{ stacks: PrStack[] }>(`/api/workspaces/${ws.id}/pr-stack`)
          .then((r) => r.stacks[0] ?? null)
          .catch(() => null);
        const c = app.chat();
        const watches = c
          ? await app.server
              .call<{ watches: Array<{ url: string }> }>(`/api/chats/${c.chatId}/pr-watches`)
              .then((r) => r.watches)
              .catch(() => [])
          : [];
        setGithubing((s) =>
          s
            ? {
                ...s,
                status,
                checks: checks.status === "fulfilled" ? checks.value.checks : [],
                pr: current.status === "fulfilled" ? current.value.pr : null,
                stack,
                watchedUrl: watches[0]?.url ?? null,
                busy: null,
              }
            : s,
        );
      } catch (error) {
        setGithubing((s) => (s ? { ...s, busy: null } : s));
        githubSay(error);
      }
    };
    const openGithub = () => {
      setLeader(false);
      setMenu(null);
      setUsage(null);
      setTiming(null);
      setGitting(null);
      setReviewing(null);
      setGithubing(githubState());
      void refreshGithub();
    };
    const githubPush = async () => {
      const ws = app.workspace();
      if (!ws || githubing()?.busy) return;
      setGithubing((s) => (s ? { ...s, busy: "push" } : s));
      try {
        await app.server.call(`/api/workspaces/${ws.id}/github/push`, { body: {} });
        say("Pushed the current branch", "success");
      } catch (error) {
        githubSay(error);
      } finally {
        setGithubing((s) => (s ? { ...s, busy: null } : s));
        void refreshGithub();
      }
    };
    const githubWatch = async (on: boolean) => {
      const c = app.chat();
      const url = githubing()?.pr?.url;
      if (!c || !url || githubing()?.busy) return;
      setGithubing((s) => (s ? { ...s, busy: "watch" } : s));
      try {
        await app.server.call(`/api/chats/${c.chatId}/pr-watch`, on ? { body: { url } } : { method: "DELETE", body: { url } });
        setGithubing((s) => (s ? { ...s, watchedUrl: on ? url : null, busy: null } : s));
        say(on ? "Watching this pull request: a real check or review change prompts you" : "Stopped watching this pull request", "success");
      } catch (error) {
        setGithubing((s) => (s ? { ...s, busy: null } : s));
        githubSay(error);
      }
    };
    /** The CI repair: one new chat of this chat's harness, carrying the failing checks and their evidence. */
    const githubRepair = async () => {
      const c = app.chat();
      const ws = app.workspace();
      const url = githubing()?.pr?.url;
      if (!c || !ws || !url || githubing()?.busy) return;
      setGithubing((s) => (s ? { ...s, busy: "repair" } : s));
      try {
        const done = await app.server.call<{ chat: { title: string; chatId: string } }>(`/api/workspaces/${ws.id}/pr-repair`, { body: { url, harnessId: c.harnessId } });
        void app.refreshSessions();
        setGithubing((s) => (s ? { ...s, busy: null } : s));
        say(`Started the repair chat “${done.chat.title}”: it opens from the session list`, "success");
      } catch (error) {
        setGithubing((s) => (s ? { ...s, busy: null } : s));
        githubSay(error);
      }
    };
    const githubMerge = async () => {
      const ws = app.workspace();
      const stack = githubing()?.stack;
      if (!ws || !stack || githubing()?.busy) return;
      setGithubing((s) => (s ? { ...s, busy: "merge" } : s));
      try {
        const done = await app.server.call<{ stack: PrStack; refusal: { pr: number; message: string } | null; archiveRefusals: Array<{ pr: number; message: string }> }>(`/api/workspaces/${ws.id}/pr-stack/${stack.id}/merge`, { body: { archive: false } });
        setGithubing((s) => (s ? { ...s, stack: done.stack, busy: null } : s));
        const notes = mergeNotes(done);
        if (notes) say(notes, "error");
        else say("Merged the stack, bottom-up", "success");
        void refreshGithub();
      } catch (error) {
        setGithubing((s) => (s ? { ...s, busy: null } : s));
        githubSay(error);
      }
    };
    const githubSubmit = async () => {
      const ws = app.workspace();
      const form = githubing()?.form;
      if (!ws || !form || githubing()?.busy) return;
      setGithubing((s) => (s ? { ...s, busy: "pr" } : s));
      try {
        if (form.kind === "pr") {
          const made = await app.server.call<{ url: string }>(`/api/workspaces/${ws.id}/github/pr`, { body: { base: form.base.trim(), title: form.title.trim(), body: form.body } });
          say(`Created the pull request: ${made.url}`, "success");
        } else {
          const above = Number(form.above);
          const made = await app.server.call<{ stack: PrStack }>(
            `/api/workspaces/${ws.id}/pr-stack`,
            form.above.trim() === "" ? { body: { base: form.base.trim(), title: form.title.trim(), body: form.body, push: false } } : { body: { above, title: form.title.trim(), body: form.body, push: false } },
          );
          setGithubing((s) => (s ? { ...s, stack: made.stack } : s));
          say(`Stacked the pull request${form.above.trim() === "" ? ` on ${form.base.trim()}` : ` above #${form.above.trim()}`}`, "success");
        }
        setGithubing((s) => (s ? { ...s, form: null, busy: null } : s));
        void refreshGithub();
      } catch (error) {
        setGithubing((s) => (s ? { ...s, busy: null } : s));
        githubSay(error);
      }
    };
    /** The guided tour: the PR's reading order, cached by head (an explicit rebuild asks gh again). */
    const githubTour = async (regenerate: boolean) => {
      const ws = app.workspace();
      const pr = prNumberOf(githubing()?.pr?.url ?? "");
      if (!ws || pr === null) return say("No pull request for this branch yet");
      setGithubing((s) => (s ? { ...s, tour: s.tour ? { ...s.tour, loading: true } : ({ tour: { pr, title: "", files: [], head: "", truncated: false }, stale: false, position: 0, loading: true } as TourView) } : s));
      try {
        const next = await app.server.call<{ tour: Tour; stale: boolean }>(`/api/workspaces/${ws.id}/pr-tour?pr=${pr}&regenerate=${regenerate}`);
        setGithubing((s) => (s ? { ...s, tour: { tour: next.tour, stale: next.stale, position: regenerate ? 0 : (s.tour?.position ?? 0), loading: false } } : s));
      } catch (error) {
        setGithubing((s) => (s ? { ...s, tour: null } : s));
        githubSay(error);
      }
    };
    const githubStep = (by: 1 | -1) => {
      setGithubing((s) => (s?.tour ? { ...s, tour: { ...s.tour, position: Math.max(0, s.tour.position + by) } } : s));
    };
    /** The GitHub screen's keys: the tour first, then the form's field, then the actions. */
    const onGithubKey = (key: Key): boolean => {
      const g = githubing();
      if (!g) return true;
      const { name, ctrl } = key;
      if (g.tour) {
        if (name === "escape" || (ctrl && name === "g")) return setGithubing({ ...g, tour: null }), true;
        if (name === "]" || name === "n" || name === "right") return githubStep(1), true;
        if (name === "[" || name === "p" || name === "left") return githubStep(-1), true;
        if (name === "b") return void githubTour(true), true;
        const to = name === "up" || (ctrl && name === "p") ? "line-up" : name === "down" || (ctrl && name === "n") ? "line-down" : name === "page_up" ? "page-up" : name === "page_down" || name === "space" ? "page-down" : name === "home" ? "start" : name === "end" ? "end" : null;
        if (to) surface.scroll(TOUR_SCROLL_ID, to);
        return true;
      }
      if (g.form) {
        if (name === "escape" || (ctrl && name === "g")) return setGithubing({ ...g, form: null }), true;
        if (name === "enter" && !key.shift && !ctrl) {
          const next = nextField(g.form);
          if (next) return setGithubing({ ...g, form: { ...g.form, field: next as GithubForm["field"] } }), true;
          return void githubSubmit(), true;
        }
        if (name === "backspace") return setGithubing({ ...g, form: editForm(g.form, formValue(g.form).slice(0, -1)) }), true;
        if (key.text && !ctrl && !key.alt && !key.meta) return setGithubing({ ...g, form: editForm(g.form, formValue(g.form) + key.text) }), true;
        return true;
      }
      if (name === "escape" || (ctrl && name === "g")) return setGithubing(null), true;
      if (name === "r") return void refreshGithub(), true;
      if (name === "p") return void githubPush(), true;
      if (name === "w") {
        const watched = g.watchedUrl !== null && g.pr !== null && g.watchedUrl === g.pr.url;
        return void githubWatch(!watched), true;
      }
      if (name === "t") return void githubTour(false), true;
      if (name === "m") return void githubMerge(), true;
      if (name === "x") return void githubRepair(), true;
      if (name === "n") return setGithubing({ ...g, form: githubForm("pr") }), true;
      if (name === "s") return setGithubing({ ...g, form: githubForm("stack") }), true;
      return true;
    };

    /** Replaces the harness's whole queue (the web UI's queue edit: an edited or removed message). */
    const putQueue = (queue: { steering: string[]; followUp: string[] }) => {
      const c = app.chat();
      if (!c) return;
      app.server.call(`/api/chats/${c.chatId}/queue`, { method: "PUT", body: queue }).catch((error: unknown) => say(error instanceof Error ? error.message : String(error), "error"));
    };

    /** Puts a queued message in the composer; Enter replaces it in the queue (Esc keeps it as it was). */
    const editQueue = (field: "steering" | "followUp", index: number, text: string) => {
      setQueueEdit({ field, index });
      setDraft(draftState({ text, cursor: text.length, anchor: null }));
      setFocus("editor");
    };

    const removeQueue = (field: "steering" | "followUp", index: number) => {
      const c = app.chat();
      if (!c) return;
      const next = { steering: [...c.queue.steering], followUp: [...c.queue.followUp] };
      next[field].splice(index, 1);
      putQueue(next);
    };

    const toggleAllWork = () => {
      const next = !allWork();
      setAllWork(next);
      const c = app.chat();
      if (!c) return;
      const map = new Map<string, boolean>();
      for (const turn of buildTurns(c.items, c.status, c.runStartedAt)) {
        for (let i = 0; i < 16; i++) map.set(`${turn.id}#${i}`, next);
        map.set(`${turn.id}#after`, next);
      }
      setFolds(map);
    };

    /** Opens the fold holding the first failed call of the latest turn that has one, and brings its row into view. */
    const showFailed = () => {
      const c = app.chat();
      const turns = c ? buildTurns(c.items, c.status, c.runStartedAt) : [];
      const hit = firstFailedCall(turns, PAGE_ID);
      if (!hit) return say("No call has failed in this chat");
      // The fold and the turn's place in the window are drawn first: the op follows the frame that holds them, in order.
      setShown((n) => Math.max(n, turns.length - hit.turn));
      setFolds((m) => new Map(m).set(hit.fold, true));
      surface.reveal(hit.row, "start");
    };

    /** Reads the report for `days` (the one shown stays until it comes); an answer for a range since left is dropped. */
    const readUsage = (days: UsageScreen["days"]) => {
      setUsage((u) => ({ report: null, ...u, days, error: null, busy: true }));
      app.usageReport(days).then(
        (report) => setUsage((u) => (u && u.days === days ? { ...u, report, error: null, busy: false } : u)),
        (error: unknown) => setUsage((u) => (u && u.days === days ? { ...u, report: null, error: error instanceof Error ? error.message : String(error), busy: false } : u)),
      );
    };

    const openUsage = () => {
      setLeader(false);
      setMenu(null);
      void app.refreshLimits();
      readUsage(30);
    };

    /** Sets the shared chat width (config.yml's chat_width) through the server's settings route, and says which; a refusal leaves its reason in a notice. */
    const chooseWidth = async (width: (typeof CHAT_WIDTHS)[number]) => {
      if (await app.setChatWidth(width)) say(`Chat width: ${chatWidthLabel(width)}`, "success");
    };

    const runLeader = (key: string) => {
      setLeader(false);
      setMenu(null);
      const c = app.chat();
      switch (key) {
        case "s":
          void app.refreshSessions();
          return openMenu("sessions");
        case "b":
          return toggleSidebar();
        case "n":
          return app.newChat();
        case "a":
          return app.newChat({ newTab: true });
        case "]":
          return app.stepTab(1);
        case "[":
          return app.stepTab(-1);
        case "w":
          return app.closeTab(app.tabs().active);
        case "m":
          return (c?.capabilities ?? harness()?.capabilities)?.supportsModelSelection ? openMenu("model") : say("This harness has no model choice here");
        case "t":
          return (c?.capabilities ?? harness()?.capabilities)?.supportsThinkingLevel ? openMenu("thinking") : say("This harness has no thinking levels here");
        case "h":
          return openMenu("harness");
        case "c":
          return void app.compact();
        case "z":
          return void app.putBack();
        case "o": {
          const action = lastAction;
          lastAction = null;
          return action ? action.run() : say("No notice to act on");
        }
        case "e":
          return toggleAllWork();
        case "f":
          return showFailed();
        case "g":
          return openMenu("find");
        case "l":
          return void chooseWidth(nextChatWidth(app.boot()?.ui.chatWidth ?? null));
        case "i":
          return openUsage();
        case "j":
          return openDelegated();
        case "k":
          return openBoard();
        case "T":
          return openTeam();
        case "p":
          return openRail();
        case "y": {
          const text = lastAnswer();
          return text ? copy(text) : say("No answer to copy yet");
        }
        case "u":
          return openGit();
        case "d":
          return openReview();
        case "q":
          return quit();
        default:
          return say(`C-x ${key} is not a key here (C-x lists them)`);
      }
    };

    const pick = (item: MenuItem) => {
      const m = menu();
      if (item.disabled) return say(item.disabled);
      if (!m) {
        completeCaret(item);
        return;
      }
      setMenu(null);
      switch (m.kind) {
        case "palette":
          if (item.id.startsWith("x:")) return runLeader(item.id.slice(2));
          if (item.id.startsWith("width:")) {
            const width = CHAT_WIDTHS.find((w) => `width:${w}` === item.id);
            if (width) void chooseWidth(width);
            return;
          }
          if (item.id === "stop") return app.stop();
          if (item.id === "permission") return openMenu("permission");
          if (item.id === "models-refresh") return void app.refreshModels();
          if (item.id === "timing") {
            const c = app.chat();
            if (c) openTiming(buildTurns(c.items, c.status, c.runStartedAt).length - 1);
            return;
          }
          if (item.id === "context") return openContext();
          if (item.id === "review") return openReview();
          if (item.id === "github") return openGithub();
          if (item.id === "web") {
            // A program cannot open a browser through Tern (links open on a click), so the link goes to the clipboard.
            const c = app.chat();
            if (c) {
              opts.write(`\x1b]52;c;${base64(`${opts.url}/#chat=${c.chatId}`)}\x1b\\`);
              say(`Copied the link: ${opts.url}/#chat=${c.chatId}`, "success");
            }
            return;
          }
          return;
        case "sessions": {
          const s = app.overview().sessions.find((x) => x.id === item.id);
          if (s) void app.openSession(s);
          return;
        }
        case "model":
          return void app.pickModel(item.id, m.effort ? menuEffort(m, item.id)?.value : undefined);
        case "thinking":
          return void app.pickThinking(item.id);
        case "permission":
          return void app.configure({ permissionMode: item.id });
        case "harness":
          if (item.id === harness()?.id) return;
          if (!app.chat()) return app.chooseHarness(item.id);
          {
            const target = app.boot()?.harnesses.find((h) => h.id === item.id);
            if (target) openHandoff(target);
          }
          return;
        case "handoff": {
          const target = handoffTo();
          if (!target) return;
          if (item.id === "model") {
            setMenu({ kind: "handoff-model", title: `Model for ${target.displayName}`, query: "", selected: Math.max(0, handoffModelItems().findIndex((i) => i.current)) });
            return;
          }
          if (item.id === "written-choose") {
            setMenu({ kind: "handoff-writer", title: "Writer for the summary", query: "", selected: Math.max(0, writerItems().findIndex((i) => i.current)) });
            return;
          }
          const model = handoffModel();
          if (item.id === "written") {
            const pick = writerPick();
            return void app.handoff(target.id, { how: "summary", ...(model ? { model } : {}), writer: pick ? { harness: pick.harness, ...(pick.model ? { model: pick.model } : {}) } : {} });
          }
          if (item.id !== "copy" && item.id !== "summary") return;
          return void app.handoff(target.id, { how: item.id, ...(model ? { model } : {}) });
        }
        case "handoff-writer": {
          const target = handoffTo();
          const chosen = app.boot()?.harnesses.find((h) => h.id === item.id);
          if (!target || !chosen) return;
          setWriterPick({ harness: chosen.id, model: null });
          setWriterModels(null);
          readWriterModels();
          if (chosen.capabilities.supportsModelSelection) setMenu({ kind: "handoff-writer-model", title: `Model for ${chosen.displayName}`, query: "", selected: 0 });
          else setMenu({ kind: "handoff", title: `Hand off to ${target.displayName}`, query: "", selected: Math.max(0, handoffItems().findIndex((i) => i.id === "written")) });
          return;
        }
        case "handoff-writer-model": {
          const target = handoffTo();
          const writer = effectiveWriter();
          if (writer) setWriterPick({ harness: writer.harness, model: item.id });
          if (target) setMenu({ kind: "handoff", title: `Hand off to ${target.displayName}`, query: "", selected: Math.max(0, handoffItems().findIndex((i) => i.id === "written")) });
          return;
        }
        case "handoff-model": {
          const target = handoffTo();
          setHandoffModel(item.id);
          if (target) {
            const items = handoffItems();
            setMenu({ kind: "handoff", title: `Hand off to ${target.displayName}`, query: "", selected: Math.max(0, items.findIndex((i) => i.id === "model")) });
          }
          return;
        }
        case "find": {
          const c = app.chat();
          if (!c) return;
          const turns = buildTurns(c.items, c.status, c.runStartedAt);
          const hit = findHits(turns, PAGE_ID, m.query)[Number(item.id)];
          if (!hit) return say("That match is gone");
          // The turn's place in the window and its fold are drawn first: the reveal follows the frame that holds them.
          setShown((n) => Math.max(n, turns.length - hit.turn));
          if (hit.foldKey) setFolds((map) => new Map(map).set(hit.foldKey as string, true));
          surface.reveal(hit.node, "start");
          return;
        }
        case "leader":
          return runLeader(item.id);
        default:
          return;
      }
    };

    const sendDraft = async (text = draft().draft.text) => {
      const c = app.chat();
      const editing = app.editing();
      const queued = queueEdit();
      if (queued && c) {
        if (!text.trim()) return say("A queued message cannot be empty", "error");
        const next = { steering: [...c.queue.steering], followUp: [...c.queue.followUp] };
        if (next[queued.field][queued.index] === undefined) {
          setQueueEdit(null);
          setDraft(draftState());
          return say("That queued message already ran or was removed");
        }
        next[queued.field][queued.index] = text;
        setDraft(draftState());
        setQueueEdit(null);
        putQueue(next);
        return;
      }
      if (editing && c) {
        if (!text.trim()) return;
        setDraft(draftState());
        app.setEditing(null);
        const ok = await app.rerun(editing.through, editing.item, text.trim());
        if (!ok) setDraft(draftState({ text, cursor: text.length, anchor: null }));
        return;
      }
      if (!text.trim()) return;
      setDraft(draftState());
      recall = null;
      const ok = await app.send(text);
      if (!ok) setDraft(draftState({ text, cursor: text.length, anchor: null }));
    };

    const answerRequest = (r: InteractionRequest, index: number) => {
      const o = optionsOf(r)[index];
      if (!o) return;
      if (isDenial(r, o.answer)) {
        if (!denying()) setAnswer(draftState());
        setDenying(true);
        setFocus("answer");
        return;
      }
      void app.answer(r.id, o.answer);
    };
    const submitDenial = (r: InteractionRequest) => {
      const deny = optionsOf(r).find((o) => isDenial(r, o.answer));
      if (!deny) return;
      const reason = answer().draft.text.trim();
      setDenying(false);
      setAnswer(draftState());
      setFocus("editor");
      void app.answer(r.id, deny.answer, reason || undefined);
    };
    const submitText = (r: InteractionRequest) => {
      const value = answer().draft.text;
      setAnswer(draftState());
      setFocus("editor");
      void app.answer(r.id, r.kind === "editor" ? { kind: "editor", value } : { kind: "input", value });
    };
    const cancelRequest = (r: InteractionRequest) => {
      setDenying(false);
      setAnswer(draftState());
      setFocus("editor");
      const opts = optionsOf(r);
      // An approval's Esc is its Deny; a question's is a skip.
      const deny = opts.length === 2 && opts[1]?.label === "Deny" ? opts[1].answer : null;
      void app.answer(r.id, deny ?? { kind: "cancel" });
    };

    const setChain = (steps: unknown[], resume = false) => {
      const c = app.chat();
      if (!c) return;
      app.server.call(`/api/chats/${c.chatId}/chain`, { method: "PUT", body: { steps, ...(resume ? { resume: true } : {}) } }).catch((e: unknown) => say(e instanceof Error ? e.message : String(e), "error"));
    };

    // A question that wants text takes the keys while it is shown.
    createEffect(
      on(
        requestId,
        () => {
          const r = app.chat()?.pending[0];
          const wantsText = r && (r.kind === "input" || r.kind === "editor");
          setDenying(false);
          setAnswer(draftState(wantsText && r.prefill ? { text: r.prefill, cursor: r.prefill.length, anchor: null } : undefined));
          setFocus(wantsText ? "answer" : "editor");
        },
      ),
    );

    // An edit started from a prompt puts its text in the composer.
    createEffect(
      on(
        () => app.editing(),
        (e) => {
          if (e) {
            setQueueEdit(null);
            setDraft((s) => setText(s, e.item.text));
          }
        },
      ),
    );

    // The server's toasts (a background session finished or asks) as Tern's own toast.
    createEffect(
      on(
        toastId,
        () => {
          const t = app.toasts().at(-1);
          if (t) {
            // Its button opens that chat, as clicking the web UI's notification does.
            const open = (): void => {
              app.dismissToast(t.id);
              setNotice(null);
              const s = app.overview().sessions.find((x) => x.id === t.sessionId);
              // A side chat is not in the session list: its own chat id is how a notice opens it.
              if (s) void app.openSession(s);
              else if (t.chatId) void app.openChat(t.chatId);
            };
            say(`${t.kind === "asking" ? "Needs you" : t.kind === "failed" ? "Failed" : "Done"}: ${plainTitle(t.title)}`, t.kind === "failed" ? "error" : "info", {
              name: "open",
              label: t.kind === "asking" ? "Answer" : "Open",
              key: "o",
              run: open,
            });
          }
        },
      ),
    );

    // ---- the view ---------------------------------------------------------------------------
    /**
     * The shown chat with the fields a server older than this client may not send (the chain,
     * checkpoints, todos) filled in empty, so a client newer than its server draws what there is.
     */
    const shownChat = createMemo((): ChatState | null => {
      const c = app.chat();
      if (!c) return null;
      return {
        ...c,
        queue: c.queue ?? { steering: [], followUp: [] },
        pending: c.pending ?? [],
        todos: c.todos ?? [],
        checkpoints: c.checkpoints ?? [],
        chain: c.chain ?? [],
        chainPaused: c.chainPaused ?? null,
        contextHistory: c.contextHistory ?? [],
      };
    });

    // ---- the work surfaces: active work, delegated work, the agents board --------------------
    // Each is an overlay in Tern's layer, drawn by its own module; the state, the keys, and the
    // server calls live here, as they do for the Usage and Timing screens.
    const [railOpen, setRailOpen] = createSignal(false);
    const [railSelected, setRailSelected] = createSignal(0);
    const [railRaces, setRailRaces] = createSignal<RaceSummary[] | null>(null);
    const [railOpinions, setRailOpinions] = createSignal<SecondOpinion[] | null>(null);
    const [railThreads, setRailThreads] = createSignal<ReviewThread[] | null>(null);
    const [delegated, setDelegated] = createSignal<{ taskId?: string } | null>(null);
    const [delegatedSelected, setDelegatedSelected] = createSignal(0);
    const [delegatedOpened, setDelegatedOpened] = createSignal<string | null>(null);
    const [delegatedReview, setDelegatedReview] = createSignal<{ record: IntegrationRecord; headsMatch: boolean | null; reason: string | null } | null>(null);
    const [delegatedReading, setDelegatedReading] = createSignal(false);
    const [delegatedChanges, setDelegatedChanges] = createSignal<FileChanges[] | null>(null);
    const [delegatedNote, setDelegatedNote] = createSignal("");
    const [delegatedWriting, setDelegatedWriting] = createSignal(false);
    const [delegatedConfirm, setDelegatedConfirm] = createSignal<{ label: string; run: () => void } | null>(null);
    const [delegatedBusy, setDelegatedBusy] = createSignal(false);
    const [delegatedError, setDelegatedError] = createSignal<string | null>(null);
    const [boardOpen, setBoardOpen] = createSignal(false);
    const [boardCursor, setBoardCursor] = createSignal<BoardCursor>({ column: "needs", at: 0 });
    const [boardProject, setBoardProject] = createSignal<string | null>(null);
    const [boardPr, setBoardPr] = createSignal<PrFilter>("any");
    const [boardPrs, setBoardPrs] = createSignal<Record<string, PullRequestShape | null>>({});
    const [boardReading, setBoardReading] = createSignal(false);
    // The Team listing: read-only bots and their threads, from every harness (the web sidebar's Team view).
    const [teamOpen, setTeamOpen] = createSignal(false);
    const [teamAt, setTeamAt] = createSignal(0);
    const [teamFolded, setTeamFolded] = createSignal<ReadonlySet<string>>(new Set());
    const [clockTick, setClockTick] = createSignal(0);
    const clockTimer = setInterval(() => setClockTick((n) => n + 1), 1000);
    onCleanup(() => clearInterval(clockTimer));

    const harnessName = (id: string) => app.boot()?.harnesses.find((h) => h.id === id)?.displayName ?? id;

    /** The rail's cards, from the chat's snapshot and the records its own project keeps. */
    const railCards = createMemo(() => {
      void clockTick();
      const c = shownChat();
      if (!c) return [];
      return contextCards({ chat: c, races: railRaces(), opinions: railOpinions(), threads: railThreads() });
    });
    const railList = createMemo(() => railEntries(railCards()));

    const openRail = () => {
      const c = app.chat();
      if (!c) return say("No chat for active work yet");
      setLeader(false);
      setMenu(null);
      setUsage(null);
      setTiming(null);
      setContextOpen(false);
      setBoardOpen(false);
      setDelegated(null);
      setRailSelected(0);
      setRailOpen(true);
      setRailRaces(null);
      setRailOpinions(null);
      setRailThreads(null);
      app.server.call<{ races: RaceSummary[] }>("/api/races").then((r) => setRailRaces(r.races), () => setRailRaces([]));
      app.server.call<{ opinions: SecondOpinion[] }>(`/api/chats/${c.chatId}/second-opinion`).then((r) => setRailOpinions(r.opinions), () => setRailOpinions([]));
      app.server.call<{ threads: ReviewThread[] }>(`/api/chats/${c.chatId}/review-threads`).then((r) => setRailThreads(r.threads), () => setRailThreads([]));
    };

    /** Open a tray card: a worker's sheet, or the call that started the work. */
    const openCard = (card: TrayCard) => (card.target.kind === "task" ? openDelegated(card.target.taskId) : revealCall(card.target.toolId));

    /** Show the call that started a run or a job, its fold opened. */
    const revealCall = (toolId: string) => {
      const c = shownChat();
      const turns = c ? buildTurns(c.items, c.status, c.runStartedAt) : [];
      const place = toolPlace(turns, toolId, PAGE_ID);
      if (!place) return say("That call is no longer in this chat's transcript");
      // The fold and the turn's place in the window are drawn first: the reveal follows that frame.
      setShown((n) => Math.max(n, turns.length - place.turn));
      setFolds((map) => new Map(map).set(place.fold, true));
      surface.reveal(place.row, "start");
    };

    /** Open what a rail row is about: a worker's review, a call's turn, a comment, a chat, the context panel. */
    const pickRail = (entry: RailEntry) => {
      const row = entry.row;
      setRailOpen(false);
      if (row.taskId) return openDelegated(row.taskId);
      switch (row.target.kind) {
        case "chat":
          return void app.openChat(row.target.chatId);
        case "tool":
          return revealCall(row.target.toolId);
        case "review":
          return say("Review comments open in the browser or atui: the threads are the server's, so both see the same ones");
        case "race":
          return say("A comparison opens in the browser: its chats and their diffs are the web UI's Race panel");
        case "usage":
          return openContext();
        case "side":
          // A side chat is hidden from every ordinary route: it opens through its parent, which the
          // browser's rail does. The Tern rail names the row rather than offering a dead action.
          return say("A side chat opens in the browser, or with /btw in this chat");
        case "questions":
          return; // The request card is in the dock already.
      }
    };

    const onRailKey = (key: Key) => {
      const { name, ctrl } = key;
      const entries = railList();
      if (name === "escape" || (ctrl && name === "g")) return setRailOpen(false);
      if (name === "up" || name === "k" || (ctrl && name === "p")) return setRailSelected((i) => moveRow(entries.length, i, -1));
      if (name === "down" || name === "j" || (ctrl && name === "n")) return setRailSelected((i) => moveRow(entries.length, i, 1));
      if (name === "page_up") return setRailSelected((i) => moveRow(entries.length, i, -8));
      if (name === "page_down" || name === "space") return setRailSelected((i) => moveRow(entries.length, i, 8));
      if (name === "home") return setRailSelected(0);
      if (name === "end") return setRailSelected(moveRow(entries.length, entries.length, 0));
      const entry = entries[railSelected()];
      if (!entry) return;
      if (name === "enter") return pickRail(entry);
      if (name === "o") {
        if (entry.row.target.kind === "chat") return void app.openChat(entry.row.target.chatId);
        return say("This row is not a chat: Enter opens what it is about");
      }
    };

    /** The facts a worker's review screen reads: the record, whether its heads stand, and why not. */
    const reviewFacts = createMemo((): ReviewFacts | null => {
      const answer = delegatedReview();
      if (!answer) return null;
      return {
        review: answer.record.review ? { decision: answer.record.review.decision, note: answer.record.review.note, by: answer.record.review.by, at: answer.record.review.at } : null,
        appliedAt: answer.record.appliedAt,
        discardedAt: answer.record.discardedAt,
        headsMatch: answer.headsMatch,
        reason: answer.reason,
      };
    });
    const delegatedActions = createMemo(() => {
      const facts = reviewFacts();
      return facts ? reviewActions(facts) : [];
    });
    const delegatedRows = createMemo(() => {
      void clockTick();
      const c = app.chat();
      return c ? taskRows(c.delegated ?? [], Date.now(), harnessName) : [];
    });
    const delegatedRow = createMemo(() => delegatedRows().find((row) => row.key === delegatedOpened()) ?? null);

    const openDelegated = (taskId?: string) => {
      const c = app.chat();
      if (!c) return say("No chat to show delegated work for");
      setLeader(false);
      setMenu(null);
      setUsage(null);
      setTiming(null);
      setContextOpen(false);
      setRailOpen(false);
      setBoardOpen(false);
      setDelegatedError(null);
      setDelegatedNote("");
      setDelegatedConfirm(null);
      setDelegated({ ...(taskId ? { taskId } : {}) });
      setDelegatedOpened(taskId ?? null);
      setDelegatedSelected(0);
      setDelegatedReview(null);
      setDelegatedChanges(null);
      // Opened again later, the worker is read again: its record may have changed while it was closed.
      delegatedReadFor = null;
    };

    /** A worker's record and the changes its chat recorded, read once when its screen opens. */
    const readDelegated = (row: TaskRow) => {
      const c = app.chat();
      if (!c) return;
      setDelegatedReview(null);
      setDelegatedChanges(null);
      setDelegatedNote("");
      if (row.reviewable) {
        setDelegatedReading(true);
        app.server
          .call<{ record: IntegrationRecord; headsMatch: boolean | null; reason: string | null }>(`/api/chats/${c.chatId}/tasks/${row.key}/review`)
          .then(setDelegatedReview, (cause: unknown) => setDelegatedError(cause instanceof Error ? cause.message : String(cause)))
          .finally(() => setDelegatedReading(false));
      }
      if (row.task.childChatId) {
        app.server.call<ChatSnapshot>(`/api/chats/${encodeURIComponent(row.task.childChatId)}`).then(
          (snapshot) => setDelegatedChanges(collectChanges(snapshot.items, snapshot.workspace.path)),
          // A worker's chat is closed once its run settles and nothing holds it; its patch still reviews.
          () => setDelegatedChanges([]),
        );
      } else setDelegatedChanges([]);
    };

    let delegatedReadFor: string | null = null;
    createEffect(() => {
      const row = delegatedRow();
      if (!row || delegatedReadFor === row.key) return;
      delegatedReadFor = row.key;
      readDelegated(row);
    });

    /** One write against a worker: a review decision, a cleanup, or its cancel. */
    const delegatedCall = async (taskId: string, path: string, body?: unknown) => {
      const c = app.chat();
      if (!c || delegatedBusy()) return;
      setDelegatedBusy(true);
      setDelegatedError(null);
      try {
        // Always a POST: a cancel and a cleanup carry no body, and a bodyless call would be read as a GET.
        await app.server.call(`/api/chats/${c.chatId}/tasks/${taskId}/${path}`, { method: "POST", ...(body === undefined ? {} : { body }) });
        const row = delegatedRows().find((r) => r.key === taskId);
        if (row && row.key === delegatedOpened()) {
          delegatedReadFor = row.key;
          readDelegated(row);
        }
      } catch (cause) {
        // A local-only refusal (403 local_only) and a moved head are the server's words, shown as they came.
        setDelegatedError(cause instanceof Error ? cause.message : String(cause));
      } finally {
        setDelegatedBusy(false);
        setDelegatedConfirm(null);
      }
    };

    const delegatedAct = (action: ReviewAction) => {
      const taskId = delegatedOpened();
      if (!taskId) return;
      if (!action.enabled) return setDelegatedError(action.why ?? "That action is not available now");
      setDelegatedError(null);
      const run = () => {
        const workspaceId = delegatedReview()?.record.workspaceId;
        const note = delegatedNote();
        switch (action.id) {
          case "apply":
            return void delegatedCall(taskId, "review", { workspaceId, decision: "apply", ...(note ? { note } : {}) });
          case "discard":
            return void delegatedCall(taskId, "review", { workspaceId, decision: "discard", ...(note ? { note } : {}) });
          case "unreview":
            return void delegatedCall(taskId, "unreview");
          case "cleanup":
            return void delegatedCall(taskId, "review/cleanup");
        }
      };
      if (action.confirms) return setDelegatedConfirm({ label: action.label, run });
      run();
    };

    const delegatedCancel = (row: TaskRow) => {
      if (row.finished) return setDelegatedError(`${row.title} has finished; there is nothing left to cancel`);
      setDelegatedError(null);
      setDelegatedConfirm({ label: `Cancel ${row.title}`, run: () => void delegatedCall(row.key, "cancel") });
    };

    const onDelegatedKey = (key: Key) => {
      const { name, ctrl } = key;
      if (delegatedWriting()) {
        if (name === "escape") {
          setDelegatedWriting(false);
          setDelegatedNote("");
        } else if (name === "enter") setDelegatedWriting(false);
        return;
      }
      const pending = delegatedConfirm();
      if (pending) {
        setDelegatedConfirm(null);
        if (name === "y") return pending.run();
        return setDelegatedError(null);
      }
      if (name === "escape" || (ctrl && name === "g")) {
        const id = delegatedOpened();
        if (id) {
          // Back to the list with the cursor on the worker that was open (its id, read before it is cleared).
          setDelegatedOpened(null);
          setDelegatedSelected(Math.max(0, delegatedRows().findIndex((row) => row.key === id)));
          return;
        }
        return setDelegated(null);
      }
      const row = delegatedRow();
      if (!row) {
        const list = delegatedRows();
        if (name === "down" || name === "j" || (ctrl && name === "n")) return setDelegatedSelected((i) => moveRow(list.length, i, 1));
        if (name === "up" || name === "k" || (ctrl && name === "p")) return setDelegatedSelected((i) => moveRow(list.length, i, -1));
        const current = list[delegatedSelected()];
        if (!current) return;
        if (name === "enter") return setDelegatedOpened(current.key);
        if (name === "o") return current.task.childChatId ? void app.openChat(current.task.childChatId) : setDelegatedError("This worker has no chat of its own yet");
        if (name === "x") return delegatedCancel(current);
        return;
      }
      const to = name === "down" || name === "j" ? "line-down" : name === "up" || name === "k" ? "line-up" : name === "page_down" || name === "space" ? "page-down" : name === "page_up" ? "page-up" : name === "home" ? "start" : name === "end" ? "end" : null;
      if (to) return surface.scroll(DELEGATED_SCROLL_ID, to);
      if (name === "o") return row.task.childChatId ? void app.openChat(row.task.childChatId) : setDelegatedError("This worker has no chat of its own yet");
      if (name === "x") return delegatedCancel(row);
      if (name === "n" && delegatedActions().length > 0) return setDelegatedWriting(true);
      const action = delegatedActions().find((candidate) => ACTION_KEYS[candidate.id] === name);
      if (action) return delegatedAct(action);
    };

    // ---- the agents board -------------------------------------------------------------------

    const boardProjectsList = createMemo(() => boardProjects(app.overview()));
    const boardPrStates = createMemo(() => {
      const out: Record<string, PrState> = {};
      for (const [id, value] of Object.entries(boardPrs())) out[id] = prStateOf(value);
      return out;
    });
    const boardCardsNow = createMemo(() => boardCards(app.overview(), { project: boardProject(), pr: boardPr(), prStates: boardPrStates(), working: (s) => isBusy(s.status) }));
    const boardCountsNow = createMemo(() => boardCounts(boardCardsNow()));
    const boardFilter = createMemo(() => boardFilterLine(boardProject() ? (boardProjectsList().find((w) => w.id === boardProject())?.name ?? null) : null, app.overview().sessions.filter((s) => !s.archived).length, boardPr()));

    const openBoard = () => {
      setLeader(false);
      setMenu(null);
      setUsage(null);
      setTiming(null);
      setContextOpen(false);
      setRailOpen(false);
      setDelegated(null);
      setBoardOpen(true);
      setBoardReading(true);
      // The cursor starts on the first column that holds something, so Enter opens a card at once.
      const cards = boardCardsNow();
      const first = BOARD_COLUMNS.find((id) => cards[id].length > 0);
      if (first) setBoardCursor({ column: first, at: 0 });
      void app.refreshSessions().finally(() => {
        setBoardReading(false);
        const now = boardCardsNow();
        const wanted = BOARD_COLUMNS.find((id) => now[id].length > 0);
        if (wanted) setBoardCursor((cursor) => (now[cursor.column].length > 0 ? cursor : { column: wanted, at: 0 }));
      });
      // Each project's pull request, once: gh is slow and a badge is decoration.
      void (async () => {
        const read: Record<string, PullRequestShape | null> = {};
        for (const project of boardProjectsList().slice(0, 8)) {
          read[project.id] = await app.server.call<{ pr: PullRequestShape | null }>(`/api/workspaces/${project.id}/github/pr`).then((answer) => answer.pr, () => null);
        }
        setBoardPrs(read);
      })();
    };

    const onBoardKey = (key: Key) => {
      const { name, ctrl } = key;
      if (name === "escape" || (ctrl && name === "g")) return setBoardOpen(false);
      const cards = boardCardsNow();
      if (name === "left" || name === "h") return setBoardCursor((cursor) => moveColumn(cards, cursor, -1));
      if (name === "right" || name === "l") return setBoardCursor((cursor) => moveColumn(cards, cursor, 1));
      if (name === "up" || name === "k") return setBoardCursor((cursor) => moveCard(cards, cursor, -1));
      if (name === "down" || name === "j") return setBoardCursor((cursor) => moveCard(cards, cursor, 1));
      if (name === "f") {
        setBoardProject((current) => nextProject(boardProjectsList().map((w) => w.id), current));
        setBoardCursor({ column: boardCursor().column, at: 0 });
        return;
      }
      if (name === "r") {
        setBoardPr((current) => nextPrFilter(current));
        setBoardCursor({ column: boardCursor().column, at: 0 });
        return;
      }
      if (name === "enter") {
        const card = cursorCard(cards, boardCursor());
        if (!card) return say("Nothing in this column to open");
        setBoardOpen(false);
        void app.openSession(card.session);
      }
    };

    // ---- Team (read-only bots and their threads) --------------------------------------------

    const teamModel = createMemo(() => buildTeam({ bots: app.bots(), sessions: app.teamSessions(), rooms: [], harnesses: app.teamHarnesses(), routines: null }));
    const teamListing = createMemo(() => teamRows(teamModel(), teamFolded()));

    /** Open the Team sheet: one surface at a time, and its lists are read fresh (another device may have made a bot). */
    const openTeam = () => {
      setLeader(false);
      setMenu(null);
      setUsage(null);
      setTiming(null);
      setContextOpen(false);
      setRailOpen(false);
      setDelegated(null);
      setBoardOpen(false);
      setTeamOpen(true);
      setTeamAt(0);
      void app.refreshTeam();
    };

    /** Enter on a row: a bot folds its threads, a thread opens in its own harness (or says why it cannot). */
    const activateTeam = (row: TeamRow | undefined) => {
      if (!row) return;
      if (row.kind === "bot") return setTeamFolded((set) => toggleTeamFold(set, row.key));
      const reason = openThreadReason(app.teamHarnesses(), row.thread);
      if (reason) return say(reason);
      setTeamOpen(false);
      void app.openSession(row.thread.session);
    };

    const onTeamKey = (key: Key) => {
      const { name, ctrl } = key;
      if (name === "escape" || (ctrl && name === "g")) return setTeamOpen(false);
      const rows = teamListing();
      if (name === "up" || name === "k") return setTeamAt((i) => moveTeam(rows, i, -1));
      if (name === "down" || name === "j") return setTeamAt((i) => moveTeam(rows, i, 1));
      if (name === "page_up") return setTeamAt((i) => moveTeam(rows, i, -8));
      if (name === "page_down" || name === "space") return setTeamAt((i) => moveTeam(rows, i, 8));
      if (name === "home") return setTeamAt(0);
      if (name === "end") return setTeamAt(moveTeam(rows, rows.length, 0));
      if (name === "r") return void app.refreshTeam();
      // A fold can shorten the list under the cursor: keys act on the row that exists there.
      const row = rows[rows.length === 0 ? 0 : Math.min(teamAt(), rows.length - 1)];
      const bot = row?.kind === "bot" ? row.bot : row?.bot;
      if ((name === "left" || name === "h") && bot) return setTeamFolded((set) => teamFold(set, teamBotKey(bot), false));
      if ((name === "right" || name === "l") && bot) return setTeamFolded((set) => teamFold(set, teamBotKey(bot), true));
      if (name === "enter") return activateTeam(row);
    };

    const view = () => {
      const c = shownChat();
      const h = harness();
      const tabs = app.tabs();
      const main: (Node | null)[] = [];
      // The web's rule: the strip shows from the first tab on a wide pane, and from the second on a narrow one.
      if (tabs.tabs.length >= (paneCols() < SIDEBAR_AUTO_FOLD ? 2 : 1)) {
        main.push(
          ui.row(
            { key: "tabbar", role: "awui.tabbar", align: "center", gap: "xs" },
            ui.tabs({
              key: "tabs",
              role: "awui.tabs",
              grow: 1,
              active: tabs.tabs[tabs.active]?.key ?? "",
              // A plain string always: Tern 1.0 draws a label made of spans twice.
              items: tabs.tabs.map((t) => ({ id: t.key, label: `${t.title ? plainTitle(t.title) : "New chat"}${t.unread ? " ●" : ""}` })),
              onSelect: (e) => void app.switchTab(tabs.tabs.findIndex((t) => t.key === e.item)),
            }),
            ui.button({ key: "close", icon: "x", variant: "quiet", size: "sm", title: "Close this tab (C-x w)", onClick: () => void app.closeTab(app.tabs().active) }),
            ui.button({ key: "add", icon: "plus", variant: "quiet", size: "sm", title: "New chat in a new tab (C-x a)", onClick: () => app.newChat({ newTab: true }) }),
          ),
        );
      }
      const opening = app.opening();
      if (opening) {
        main.push(headNode(null, app.boot()?.harnesses.find((x) => x.id === opening.harnessId) ?? null, opening.title, false));
        main.push(ui.row({ key: "opening", gap: "sm", align: "center" }, ui.spinner({ key: "s" }), ui.shimmer({ key: "t", text: `Opening ${opening.title}…` })));
      } else if (c) {
        loadedTurns ??= new Set(buildTurns(c.items, c.status, c.runStartedAt).map((t) => t.id));
        main.push(headNode(c, h, c.workspace.name, c.pending.length > 0));
        main.push(
          ...conversation({
            arrived,
            chat: c,
            harness: h,
            webUrl: opts.url,
            now: Date.now(),
            phase: phase(),
            age: ageOf,
            supports: (kind) => session.caps.kinds.includes(kind),
            shown: shown(),
            folds: folds(),
            picked: picked(),
            blob: blobFor,
            on: {
              fold: (key, open) => setFolds((m) => new Map(m).set(key, open)),
              pick: setPicked,
              showEarlier: () => setShown((n) => n + TURN_WINDOW),
              retry: (turn) => {
                if (turn.prompt) void app.rerun(turn.through, turn.prompt, turn.prompt.text);
                setPicked(null);
              },
              edit: (turn) => {
                if (turn.prompt) app.setEditing({ through: turn.through, item: turn.prompt });
                setPicked(null);
                setFocus("editor");
              },
              fork: (through) => {
                setPicked(null);
                void app.fork(through);
              },
              undo: (turn) => {
                setPicked(null);
                void app.checkpointPreview(turn.through).then((p) => {
                  if (!p) return;
                  if (p.files.length === 0) return say("Nothing to put back: the files are as they were");
                  void app.restoreFiles(turn.through, p.files.map((f) => f.path)).then((done) => {
                    if (!done) return;
                    // The toast's own button puts them back (C-x z still does), in place of the banner that only names the key.
                    app.setBanner(null);
                    const n = p.files.length;
                    say(`Undid changes to ${plural(n, "file")} from message ${turn.through} on; the agent was not told`, "info", {
                      name: "put-back",
                      label: "Put back",
                      key: "z",
                      run: () => {
                        setNotice(null);
                        void app.putBack();
                      },
                    });
                  });
                });
              },
              copy,
              copyTurn: (turn) => copy(turnMarkdown(turn, c.workspace.path)),
              timing: (turn) => openTiming(buildTurns(c.items, c.status, c.runStartedAt).findIndex((t) => t.id === turn.id)),
              review: openReview,
            },
          }),
        );
      } else main.push(welcome());

      const banner = app.banner();
      const dockNode = dock({
        chat: c,
        harness: h,
        chips: app.chips(),
        git: app.git(),
        limits: app.limits(),
        connected: app.conn() !== "reconnecting",
        version: opts.version,
        handingOff: app.handoffStatus(),
        handoffWriting: app.handoffWriting(),
        typeahead: typeahead(),
        // The folder's name, as the web status bar shows it: the whole path is long and mostly repeated in a strip this small.
        project: app.workspace()?.path.split(/[\\/]/).filter(Boolean).pop() ?? null,
        draft: draft().draft,
        taken: taken(),
        ghost: ghost(),
        editing: app.editing()?.through ?? null,
        queueEdit: queueEdit(),
        answer: answer().draft,
        denying: denying(),
        leader: leader(),
        tray: hasTray() ? { cards: c ? trayCards(c, Date.now(), harnessName) : [], away: delegated() !== null, asks: trayAsks(), age: ageOf, open: openCard, openAll: openRail } : null,
        todosOpen: todosOpen(),
        on: {
          toggleTodos: setTodosOpen,
          send: () => void sendDraft(),
          stop: app.stop,
          openContext,
          answer: answerRequest,
          submitDenial,
          submitText,
          cancel: cancelRequest,
          pickHarness: () => openMenu("harness"),
          pickModel: () => openMenu("model"),
          pickThinking: () => openMenu("thinking"),
          pickPermission: () => openMenu("permission"),
          stopHandoff: () => void app.stopHandoff(),
          sessions: () => openMenu("sessions"),
          palette: () => openMenu("palette"),
          dropStep: (i) => setChain((c?.chain ?? []).filter((_, j) => j !== i).map(({ id: _id, ...rest }) => rest)),
          resumeChain: () => setChain((c?.chain ?? []).map(({ id: _id, ...rest }) => rest), true),
          focusEditor: () => setFocus("editor"),
          focusAnswer: () => setFocus("answer"),
          editQueue,
          removeQueue,
          editDraft: (e) => setDraft((s) => applyEdit(s, e)),
          editAnswer: (e) => setAnswer((s) => applyEdit(s, e)),
          undoDraft: () => setDraft(undoDraft),
          sendText: (text) => void sendDraft(text),
        },
      });

      const layer: (Node | null)[] = [];
      // The sidebar first, so every other sheet and toast draws over it.
      if (sidebarShown()) {
        const now = Date.now();
        layer.push(
          sidebarNode({
            model: sidebarModel(app.overview(), { harnessId: harness()?.id ?? null, here: app.workspace()?.id ?? null, current: c?.sessionId ?? null, folded: sideFolded(), expanded: sideExpanded(), now }),
            harnessName: harness()?.displayName ?? "Sessions",
            current: c?.sessionId ?? null,
            now,
            on: {
              open: (s) => void app.openSession(s),
              newChat: (ws) => app.newChat(ws ? { newTab: true, workspace: ws } : {}),
              fold: (id, folded) => setSideFolded((set) => toggled(set, id, folded)),
              more: (id) => setSideExpanded((set) => toggled(set, id, !set.has(id))),
              sessions: () => runLeader("s"),
              hide: () => setSidebarToggled(false),
              pickHarness: () => openMenu("harness"),
            },
          }),
        );
      } else layer.push(sidebarRail({ show: () => setSidebarToggled(true), newChat: () => app.newChat(), sessions: () => runLeader("s") }, app.overview().sessions.some((s) => s.asking && !s.archived)));
      const m = menu();
      const screen = usage();
      // The Timing overlay's turn, read again each frame so a run still going ends at this frame's now.
      const timed = timing() !== null && c ? buildTurns(c.items, c.status, c.runStartedAt)[timing() as number] : undefined;
      // The context panel: over the chip, with the chat's figures and the draft as it is now.
      const details = contextOpen() && c?.context ? contextNode({ chat: c, draft: draft().draft, compacted: compacted(), supports: (k) => session.caps.kinds.includes(k), on: { close: () => setContextOpen(false) } }) : undefined;
      // The Usage, Timing, context, and work surfaces hold the keys: the composer's menu, whatever its
      // text says, waits behind them.
      const railShown = railOpen() && c ? railNode({ chat: { title: plainTitle(c.title) || "New chat", harnessId: h?.displayName ?? c.harnessId, workspace: c.workspace.name }, cards: railCards(), selected: railSelected(), project: gitSummaryLine(app.git()), on: { close: () => setRailOpen(false), select: setRailSelected, pick: (index) => { const entry = railList()[index]; if (entry) pickRail(entry); } } }) : undefined;
      const delegatedShown = delegated() !== null && c ? delegatedNode({ rows: delegatedRows(), selected: delegatedSelected(), opened: delegatedRow(), review: reviewFacts(), reading: delegatedReading(), actions: delegatedActions(), changes: delegatedChanges(), note: delegatedNote(), writing: delegatedWriting(), confirming: delegatedConfirm()?.label ?? null, busy: delegatedBusy(), error: delegatedError(), supports: (k) => session.caps.kinds.includes(k), on: { close: () => setDelegated(null), back: () => setDelegatedOpened(null), select: setDelegatedSelected, open: (index) => setDelegatedOpened(delegatedRows()[index]?.key ?? null), act: delegatedAct, cancel: () => { const row = delegatedRow(); if (row) delegatedCancel(row); }, editNote: (from, to, text) => setDelegatedNote((value) => value.slice(0, from) + text + value.slice(to)), openChat: (chatId) => void app.openChat(chatId) } }) : undefined;
      const boardShown = boardOpen() ? boardNode({ cards: boardCardsNow(), counts: boardCountsNow(), cursor: boardCursor(), filter: boardFilter(), projectName: (id) => app.overview().workspaces.find((w) => w.id === id)?.name ?? "", harnessName, prs: boardPrs(), reading: boardReading(), on: { close: () => setBoardOpen(false), select: (column, at) => setBoardCursor({ column, at }), open: (s) => { setBoardOpen(false); void app.openSession(s); } } }) : undefined;
      const teamShown = teamOpen() ? teamNode({ model: teamModel(), folded: teamFolded(), at: teamAt(), reading: app.bots() === null && app.teamError() === null, error: app.teamError(), on: { close: () => setTeamOpen(false), select: setTeamAt, activate: activateTeam } }) : undefined;
      // The Usage, Timing, context, and every screen (the rail, a worker, the board, git, review, GitHub) hold the keys:
      // the composer's menu, whatever its text says, waits behind them.
      const kind = screen || timed || details || railShown || delegatedShown || boardShown || teamShown || gitting() || reviewing() || githubing() ? null : (m?.kind ?? caretKind());
      if (screen) {
        layer.push(
          usageNode({
            screen,
            limits: app.limits(),
            name: (id) => app.boot()?.harnesses.find((x) => x.id === id)?.displayName ?? id,
            supports: (k) => session.caps.kinds.includes(k),
            now: Date.now(),
            on: { close: () => setUsage(null), range: (days) => readUsage(days) },
          }),
        );
      } else if (timed) {
        layer.push(
          timingNode({
            turn: timed,
            workspace: c?.workspace.path ?? "",
            now: Date.now(),
            supports: (k) => session.caps.kinds.includes(k),
            on: { close: () => setTiming(null) },
          }),
        );
      } else if (details) {
        layer.push(details);
      } else if (railShown) {
        layer.push(railShown);
      } else if (delegatedShown) {
        layer.push(delegatedShown);
      } else if (boardShown) {
        layer.push(boardShown);
      } else if (teamShown) {
        layer.push(teamShown);
      } else if (gitting()) {
        layer.push(
          gitNode({
            status: app.git(),
            screen: gitting() as GitScreenState,
            busy: gitBusy(),
            on: {
              close: () => setGitting(null),
              write: (kind, paths) => void gitWrite(kind, paths),
              commit: () => void gitCommit(),
              message: (text) => setGitting((s) => (s ? { ...s, message: text } : s)),
              focusMessage: () => setGitting((s) => (s ? { ...s, writing: true } : s)),
              diff: (path, side) => void gitDiff(path, side),
              closeDiff: () => setGitting((s) => (s ? { ...s, diff: null } : s)),
              refresh: () => void app.refreshGit(),
            },
          }),
        );
      } else if (reviewing()) {
        const r = app.chat();
        const files = reviewFiles();
        const rows = reviewRows(files);
        const threads = r ? app.reviewComments(r.chatId) : [];
        layer.push(
          reviewNode({
            screen: reviewing() as ReviewScreenState,
            rows,
            files,
            placed: placeThreads(files, threads),
            marks: reviewMarks()?.chatId === (r?.chatId ?? "") ? (reviewMarks()?.marks ?? null) : null,
            open: threads.filter((t) => t.status === "open").length,
            resolved: threads.filter((t) => t.status === "resolved").length,
            sending: sendingReview(),
            on: {
              close: () => setReviewing(null),
              cursor: (at) => moveCursorBy(rows, at - (reviewing()?.at ?? at)),
              comment: () => startComment(),
              text: (text) => setReviewing((s) => (s?.writing ? { ...s, writing: { ...s.writing, text } } : s)),
              save: () => void saveComment(),
              cancelWriting: () => setReviewing((s) => (s ? { ...s, writing: null } : s)),
              resolve: (thread) => {
                if (r) void app.resolveReviewThread(r.chatId, thread.id, thread.status === "open" ? "resolved" : "open");
              },
              remove: (thread) => {
                if (r) void app.deleteReviewThread(r.chatId, thread.id);
              },
              send: () => void sendReviewComments(),
            },
          }),
        );
      } else if (githubing()) {
        const g = githubing() as GithubState;
        if (g.tour) {
          layer.push(
            tourNode({
              view: g.tour,
              on: {
                close: () => setGithubing((s) => (s ? { ...s, tour: null } : s)),
                step: githubStep,
                rebuild: () => void githubTour(true),
              },
            }),
          );
        } else {
          layer.push(
            githubNode({
              state: g,
              hasSession: Boolean(app.chat()?.sessionId),
              harnessId: app.chat()?.harnessId ?? null,
              readOnlyHarness: app.chat()?.capabilities.readOnlyHarness ?? false,
              on: {
                close: () => setGithubing(null),
                refresh: () => void refreshGithub(),
                push: () => void githubPush(),
                watch: () => void githubWatch(true),
                unwatch: () => void githubWatch(false),
                repair: () => void githubRepair(),
                merge: () => void githubMerge(),
                copyPr: () => {
                  const url = (githubing() as GithubState | null)?.pr?.url;
                  if (url) copy(url);
                },
                tour: () => void githubTour(false),
                form: (kind) => setGithubing((s) => (s ? { ...s, form: githubForm(kind) } : s)),
                text: (text) => setGithubing((s) => (s?.form ? { ...s, form: editForm(s.form, text) } : s)),
                submit: () => void githubSubmit(),
                cancelForm: () => setGithubing((s) => (s ? { ...s, form: null } : s)),
              },
            }),
          );
        }
      } else if (kind) {
        const items = menuItems();
        const shownMenu: Menu = m ?? { kind, query: "", selected: caretIndex() };
        layer.push(
          menuNode({
            menu: { ...shownMenu, selected: Math.min(shownMenu.selected, Math.max(0, items.length - 1)) },
            items,
            ...(m?.kind === "model" ? { scopes: modelScopes(app.pickerModels()), effort: menuEffort(m, items[Math.min(m.selected, items.length - 1)]?.id) } : {}),
            on: {
              pick,
              select: (i) => (m ? setMenu({ ...m, selected: i }) : setCaretIndex(i)),
              close: () => (m ? setMenu(null) : setCaretDismissed(true)),
              scope: (id) => m && setScope(m, id),
              effort: (level) => m && setMenu({ ...m, effort: level }),
            },
          }),
        );
      } else if (leader()) {
        layer.push(
          ui.overlay(
            { key: "leader", anchor: "bottom", size: "lg", head: "C-x" },
            ui.row(
              { key: "keys", gap: "lg", wrap: true },
              LEADER.map((k) =>
                ui.row(
                  {
                    key: `k${k.key}`,
                    gap: "xs",
                    align: "center",
                    onClick: () => {
                      runLeader(k.key);
                    },
                  },
                  ui.kbd({ key: "k", keys: [k.key] }),
                  ui.text({ key: "t" }, span(k.label, "muted")),
                ),
              ),
            ),
          ),
        );
      }
      const n = notice();
      if (n) layer.push(noticeToast(n));
      if (banner) layer.push(ui.toast({ key: `b${banner.text}`, text: banner.text, tone: banner.level === "error" ? "error" : "info" }));

      return {
        main: ui.col(ui.col({ key: PAGE_KEY, role: "awui.page" }, main)),
        dock: dockNode,
        layer: ui.col({ key: "layer", role: "awui.layer" }, layer),
      };
    };

    /**
     * The empty chat: the web UI's start screen (its question, three things to try that fill the box), the
     * harness picked from the composer's chip; and, with no sidebar here, this project's recent sessions under it.
     */
    const welcome = (): Node => {
      const h = harness();
      const here = app.workspace();
      const recent = app.overview().sessions.filter((s) => s.workspaceId === here?.id && (!h || s.harnessId === h.id)).slice(0, 6);
      const heading = startHeading(startSetup(app.boot()?.harnesses ?? [], h?.id ?? null, here?.name ?? null, "", 0, false));
      const sub = h?.id === "awui" ? "It reads, searches, and computes — it never edits your files." : here ? "It runs with its normal tools, as you, in this folder." : "Start awui tern in a project folder to work there.";
      return ui.col(
        { key: "welcome", role: "awui.welcome" },
        ui.text({ key: "mark", role: "awui.brand", text: ">_" }),
        ui.text(
          { key: "ask", role: "awui.start-title" },
          heading.project ? [span(heading.before), span(heading.project, "accent"), span(heading.after)] : [span(heading.title)],
        ),
        ui.text({ key: "sub" }, span(sub, "muted")),
        // The three things to try as Tern's own suggested prompts (its chips, with the click that puts the
        // words in the composer), rather than buttons of ours that only look like buttons.
        ui.suggestions({
          key: "try",
          role: "awui.harnesses",
          variant: "chips",
          items: startExamples(h?.id ?? null).map((text, i) => ({ id: String(i), text })),
          onActivate: (e) => {
            const text = startExamples(h?.id ?? null)[Number(e.item)];
            if (text) void setDraft((s) => setText(s, text));
          },
        }),
        // The composer's keys sit with the things to try, which go into that composer, not under the recents as their caption.
        ui.text({ key: "keys" }, span("Enter sends · / commands · @ files · # saved prompts", "dim")),
        // The recents get a head of their own, so they read as this project's chats rather than more suggestions.
        recent.length > 0 && here ? ui.text({ key: "recent-head", role: "awui.recent-head" }, span(`Recent in ${here.name}`, "dim")) : null,
        recent.length > 0
          ? ui.list(
              {
                key: "recent",
                role: "awui.recent",
                onActivate: (e) => {
                  const s = recent[Number(/\.s(\d+)$/.exec(e.item)?.[1] ?? -1)];
                  if (s) void app.openSession(s);
                },
                onSelect: (e) => {
                  const s = recent[Number(/\.s(\d+)$/.exec(e.item)?.[1] ?? -1)];
                  if (s) void app.openSession(s);
                },
              },
              // A row names its harness only when it is not the one this screen starts, which the heading names already.
              recent.map((s, i) => ui.item({ key: `s${i}`, label: s.title ? plainTitle(s.title) : "Untitled", ...(s.harnessId === harness()?.id ? {} : { detail: app.boot()?.harnesses.find((x) => x.id === s.harnessId)?.displayName ?? s.harnessId }), value: s.updatedAt ? shortAgo(new Date(s.updatedAt).getTime()) : "", icon: "session" })),
            )
          : null,
      );
    };

    // The caret goes where the keys go, once the field it names is drawn (the same frame, after the view).
    let focused: string | null = null;
    createEffect(() => {
      if (closed) return;
      try {
        surface.render(view());
        // Tern holds what is typed until the client can take input for a real screen: connected, with the chat or
        // the start screen (and its data) what is drawn. That is cleared once, here, after the frame that shows it.
        if (untrack(typeahead) && inputReady({ chat: app.chat(), conn: app.conn(), booted: app.boot() !== null, opening: app.opening() !== null })) setTypeahead(false);
      } catch (error) {
        // A view that cannot be drawn says why, in place of the chat, and the keys still work (C-c C-c quits);
        // one failure must not take the pane and its terminal modes down with it.
        const text = error instanceof Error ? (error.stack ?? error.message) : String(error);
        log?.({ t: Date.now(), renderError: text });
        surface.render({
          main: ui.col(ui.card({ key: "broken", tone: "error", head: [span("awui tern could not draw this chat", "error")] }, ui.code({ key: "e", text }))),
          dock: ui.col(ui.text({ key: "keys" }, span("C-c C-c quits · C-x s opens another session", "muted"))),
        });
      }
      // The Git screen's commit message takes the caret while it is being written; the dock's fields otherwise.
      const want = gitting()?.writing ? GIT_INPUT_ID : reviewing()?.writing ? REVIEW_INPUT_ID : githubing()?.form ? GITHUB_INPUT_ID : focus() === "answer" && app.chat()?.pending[0] ? ANSWER_ID : EDITOR_ID;
      if (want !== focused) {
        focused = want;
        surface.focus(want);
      }
    });

    // ---- keys ------------------------------------------------------------------------------
    const editText = (fn: (s: DraftState) => DraftState) => (focus() === "answer" ? setAnswer(fn) : setDraft(fn));

    const onMenuKey = (key: Key, m: Menu): boolean => {
      const items = menuItems();
      const { name, ctrl } = key;
      if (name === "escape" || (ctrl && name === "g")) return setMenu(null), true;
      if (m.kind === "model") {
        // Tab walks the providers and the arrows the effort, as omp's picker does; ↑/↓ walk the models.
        if (name === "tab") return setScope(m, stepScope(modelScopes(app.pickerModels()), m.scope ?? "all", key.shift ? -1 : 1)), true;
        if (name === "left" || name === "right") {
          const effort = menuEffort(m, items[Math.min(m.selected, items.length - 1)]?.id);
          return effort && setMenu({ ...m, effort: stepEffort(effort, name === "left" ? -1 : 1) }), true;
        }
      }
      if (name === "up" || (ctrl && name === "p")) return setMenu(moveSelection(m, items.length, -1)), true;
      if (name === "down" || (ctrl && name === "n") || (name === "tab" && !key.shift)) return setMenu(moveSelection(m, items.length, 1)), true;
      if (name === "tab" && key.shift) return setMenu(moveSelection(m, items.length, -1)), true;
      if (name === "page_down") return setMenu(moveSelection(m, items.length, 8)), true;
      if (name === "page_up") return setMenu(moveSelection(m, items.length, -8)), true;
      if (name === "enter") {
        const item = items[Math.min(m.selected, items.length - 1)];
        if (item) pick(item);
        return true;
      }
      if (m.kind === "leader" && !ctrl && key.text) return runLeader(key.text), true;
      if (!SHEETS.has(m.kind)) return true;
      if (name === "backspace") return setMenu({ ...m, query: m.query.slice(0, -1), selected: 0 }), true;
      if (ctrl && name === "u") return setMenu({ ...m, query: "", selected: 0 }), true;
      if (key.text && !ctrl && !key.alt && !key.meta) return setMenu({ ...m, query: m.query + key.text, selected: 0 }), true;
      if (name === "space") return setMenu({ ...m, query: `${m.query} `, selected: 0 }), true;
      return true;
    };

    /** The Usage screen's keys: Esc closes, the arrows change the range and scroll, the rest is swallowed. */
    const onUsageKey = (key: Key, screen: UsageScreen) => {
      const { name, ctrl } = key;
      if (name === "escape" || (ctrl && name === "g")) return setUsage(null);
      if (name === "left" || name === "right") {
        const days = stepRange(screen.days, name === "left" ? -1 : 1);
        return days === screen.days ? undefined : readUsage(days);
      }
      const to = name === "up" || (ctrl && name === "p") ? "line-up" : name === "down" || (ctrl && name === "n") ? "line-down" : name === "page_up" ? "page-up" : name === "page_down" || name === "space" ? "page-down" : name === "home" ? "start" : name === "end" ? "end" : null;
      if (to) surface.scroll(USAGE_SCROLL_ID, to);
    };

    /** The context panel's keys: Esc closes, the arrows and paging scroll its body. */
    const onContextKey = (key: Key) => {
      const { name, ctrl } = key;
      if (name === "escape" || (ctrl && name === "g")) return setContextOpen(false);
      const to = name === "up" || (ctrl && name === "p") ? "line-up" : name === "down" || (ctrl && name === "n") ? "line-down" : name === "page_up" ? "page-up" : name === "page_down" || name === "space" ? "page-down" : name === "home" ? "start" : name === "end" ? "end" : null;
      if (to) surface.scroll(CONTEXT_SCROLL_ID, to);
    };

    /** The Timing overlay's keys: Esc closes, the arrows and paging scroll its table. */
    const onTimingKey = (key: Key) => {
      const { name, ctrl } = key;
      if (name === "escape" || (ctrl && name === "g")) return setTiming(null);
      const to = name === "up" || (ctrl && name === "p") ? "line-up" : name === "down" || (ctrl && name === "n") ? "line-down" : name === "page_up" ? "page-up" : name === "page_down" || name === "space" ? "page-down" : name === "home" ? "start" : name === "end" ? "end" : null;
      if (to) surface.scroll(TIMING_SCROLL_ID, to);
    };

    const onCaretMenuKey = (key: Key): boolean => {
      const items = caretItems();
      if (items.length === 0) return false;
      const { name } = key;
      if (name === "escape") return setCaretDismissed(true), true;
      if (name === "up" || (key.ctrl && name === "p")) return setCaretIndex((i) => (i - 1 + items.length) % items.length), true;
      if (name === "down" || (key.ctrl && name === "n")) return setCaretIndex((i) => (i + 1) % items.length), true;
      const item = items[Math.min(caretIndex(), items.length - 1)];
      if (!item) return false;
      if (name === "tab" && !key.shift) return completeCaret(item), true;
      if (name === "enter" && !key.shift) {
        // A command typed in full that takes nothing runs on Enter, and so does a bare `/btw` (it
        // reopens the latest side chat); otherwise Enter completes it.
        const typed = draft().draft.text.trim();
        if (caretKind() === "slash" && item.id === typed && (!item.value || sideCommand(typed) !== null)) return false;
        return completeCaret(item), true;
      }
      return false;
    };

    const onRequestKey = (key: Key, r: InteractionRequest): boolean => {
      const textual = r.kind === "input" || r.kind === "editor";
      if (denying() && focus() === "answer") {
        if (key.name === "enter" && !key.shift) return submitDenial(r), true;
        if (key.name === "escape") {
          setDenying(false);
          setAnswer(draftState());
          setFocus("editor");
          return true;
        }
        if (key.name === "tab") return setFocus("editor"), true;
        return false;
      }
      if (textual && focus() === "answer") {
        if (key.name === "enter" && !key.shift && r.kind === "input") return submitText(r), true;
        if (key.name === "enter" && (key.ctrl || key.meta)) return submitText(r), true;
        if (key.name === "escape") return cancelRequest(r), true;
        if (key.name === "tab") return setFocus("editor"), true;
        return false;
      }
      // With an empty composer, digits answer and Esc skips (or denies).
      if (draft().draft.text !== "") return false;
      const n = Number(key.text);
      if (!key.ctrl && !key.alt && Number.isInteger(n) && n >= 1 && n <= 9 && optionsOf(r)[n - 1]) return answerRequest(r, n - 1), true;
      if (key.name === "escape") return cancelRequest(r), true;
      if (textual && key.name === "tab") return setFocus("answer"), true;
      return false;
    };

    const onKey = (raw: Key) => {
      // Tern takes Ctrl and ⌘ as one primary modifier and may report either; a ⌘ chord that reaches us is one
      // Tern left alone, so it reads as the Ctrl chord (C-k, C-x, the Emacs keys).
      const key: Key = raw.meta && !raw.ctrl ? { ...raw, ctrl: true, meta: false } : raw;
      const { name, ctrl, alt, shift, meta } = key;
      const now = Date.now();

      if (ctrl && name === "c") {
        if (usage()) return setUsage(null);
        if (timing() !== null) return setTiming(null);
        if (contextOpen()) return setContextOpen(false);
        if (railOpen()) return setRailOpen(false);
        if (delegated() !== null) return setDelegated(null);
        if (boardOpen()) return setBoardOpen(false);
        if (teamOpen()) return setTeamOpen(false);
        if (gitting()) return setGitting(null);
        if (reviewing()) return setReviewing(null);
        if (githubing()) return setGithubing(null);
        if (menu()) return setMenu(null);
        if (draft().draft.text) return setDraft((s) => setText(s, ""));
        if (now - lastCtrlC < DOUBLE_MS * 2) return quit();
        lastCtrlC = now;
        return say("C-c again quits (the chat keeps running on the server)");
      }
      const screen = usage();
      if (screen) return onUsageKey(key, screen);
      if (timing() !== null) return onTimingKey(key);
      if (contextOpen()) return onContextKey(key);
      if (railOpen()) return onRailKey(key);
      if (delegated() !== null) return onDelegatedKey(key);
      if (boardOpen()) return onBoardKey(key);
      if (teamOpen()) return onTeamKey(key);
      if (gitting()) return onGitKey(key);
      if (reviewing()) return onReviewKey(key);
      if (githubing()) return onGithubKey(key);
      if (leader()) {
        if (name === "escape" || (ctrl && name === "g")) return setLeader(false);
        return runLeader(key.text ?? name);
      }
      const m = menu();
      if (m) return void onMenuKey(key, m);
      // A model writing a handoff's summary can be stopped: no chat is made, and the banner says so.
      if (name === "escape" && !ctrl && app.handoffWriting()) return void app.stopHandoff();
      if (ctrl && name === "k") return openMenu("palette");
      if (ctrl && name === "x") return setLeader(true);
      if (ctrl && name === "r") return void app.refreshSessions(), openMenu("sessions");
      if (alt && !ctrl && /^[1-9]$/.test(name)) return void app.switchTab(Number(name) - 1);

      const r = app.chat()?.pending[0];
      if (r && onRequestKey(key, r)) return;
      if (focus() === "answer") {
        const next = editKey(answer(), key);
        if (next) setAnswer(next);
        return;
      }
      if (caretKind() && onCaretMenuKey(key)) return;

      if (name === "escape") {
        if (queueEdit()) {
          setQueueEdit(null);
          setDraft(draftState());
          return say("The queued message is unchanged");
        }
        if (app.editing()) {
          app.setEditing(null);
          return setDraft(draftState());
        }
        if (picked()) return setPicked(null);
        if (isBusy(app.chat()?.status)) {
          if (now - lastEsc < DOUBLE_MS) {
            lastEsc = 0;
            return app.stop();
          }
          lastEsc = now;
          return say("Esc again stops the agent");
        }
        return;
      }
      if (name === "enter" && !shift && !alt && !ctrl && !meta) return void sendDraft();
      if (name === "enter" || (ctrl && name === "j")) return setDraft((s) => ({ ...s, draft: insert(s.draft, "\n"), last: "other", undo: [...s.undo, s.draft] }));
      if (ctrl && name === "d" && draft().draft.text === "") return quit();

      if ((name === "up" || name === "down") && !ctrl && !alt && !shift) {
        const d = draft().draft;
        const line = lineStep(d, name === "up" ? -1 : 1);
        if (line !== null) return setDraft((s) => ({ ...s, draft: moveTo(s.draft, line) }));
        const prompts = sentPrompts(app.chat()?.items ?? []);
        const step = recallStep(prompts, recall, name === "up" ? "up" : "down", d.text, d.cursor);
        if (step) {
          recall = step.recall;
          return setDraft((s) => setText(s, step.text));
        }
        return;
      }
      if (name === "tab") {
        const d = draft().draft;
        const blank = nextBlank(d.text, shift ? d.cursor : Math.max(d.cursor, d.anchor ?? 0), shift);
        if (blank) return setDraft((s) => ({ ...s, draft: { text: d.text, cursor: blank.end, anchor: blank.start } }));
        return;
      }
      // ← ← in an empty composer goes into the tray. Tern reads the pair itself only while nothing is on the layer, and the
      // sidebar lives there.
      if (name === "left" && !ctrl && !alt && !shift && draft().draft.text === "" && hasTray()) {
        if (now - lastLeft >= DOUBLE_MS) lastLeft = now;
        else {
          lastLeft = 0;
          setTrayAsks((n) => n + 1);
        }
        return;
      }
      const next = editKey(draft(), key);
      if (next) {
        // Typing into a recalled prompt makes it a draft: the walk ends there.
        recall = null;
        editText(() => next);
      }
    };


    /**
     * Tern draws what is typed into the composer before we answer, and keeps it up to five seconds when no frame shows
     * it: a digit that approved a request, or C-x's second key, sat in the box as if it had been typed. So a key that
     * was a command is shown as typed for one frame, which settles Tern's guess, and then taken back.
     */
    const giveBack = (key: Key, before: Draft) => {
      const typed = key.text ?? "";
      if (!typed || /\p{Cc}/u.test(typed) || key.ctrl || key.alt || key.meta || key.name === "paste") return;
      if (focused !== EDITOR_ID || draft().draft !== before) return;
      setTaken(insert(before, typed));
      clearTimeout(takenTimer);
      takenTimer = setTimeout(() => setTaken(null), GIVE_BACK_MS);
    };
    onCleanup(() => clearTimeout(takenTimer));

    /** Read keys and events until the client quits; resolves then. */
    const run = async (): Promise<void> => {
      const done = new Promise<void>((resolve) => {
        quit = () => {
          closed = true;
          resolve();
        };
      });
      const loop = (async () => {
        for await (const input of session) {
          if (closed) break;
          // A clipboard packet answers a read awui never makes; left out of the log too, since it holds what was copied.
          if (input.type === "clipboard") continue;
          try {
            log?.({ t: Date.now(), ...input });
            // Events reach the handlers the view attached before this loop sees them; the rest need nothing.
            if (input.type === "key") {
              const before = draft().draft;
              // The next key ends the last one's give-back, so fast typing never waits behind it.
              setTaken(null);
              onKey(input.key);
              giveBack(input.key, before);
            }
            else if (input.event.ev === "theme") setDark(input.event.dark);
            else if (input.event.ev === "features") setHasTray(session.caps.features.includes("tray"));
            else if (input.event.ev === "resize") {
              const before = paneCols() >= SIDEBAR_AUTO_FOLD;
              setPaneCols(input.event.cols);
              if (before !== paneCols() >= SIDEBAR_AUTO_FOLD) setSidebarToggled(null);
            }
          } catch (error) {
            say(error instanceof Error ? error.message : String(error), "error");
          }
        }
        closed = true;
      })();
      await Promise.race([done, loop]);
      dispose();
    };

    return { run, surface };
  });
}

/** A notification through the terminal, for a background session's news (Tern files it in its inbox). */
/** A button on a notice: an action name, its label, the C-x key that does the same, and what a press does. */
interface NoticeAction {
  name: string;
  label: string;
  key: "o" | "z";
  run: () => void;
}
interface Notice {
  n: number;
  text: string;
  tone: "success" | "info" | "error";
  action?: NoticeAction;
}

/**
 * A notice as Tern's toast: a button for what it offers (`action`, `label`, answered by onAction; Tern keeps such
 * a toast up longer) and, as its `sub` line, the C-x key that does the same from the keyboard.
 */
function noticeToast(n: Notice): Node {
  const tone = n.tone === "error" ? "error" : n.tone === "success" ? "success" : "info";
  const button = n.action ? { action: n.action.name, label: n.action.label, onAction: { [n.action.name]: n.action.run } } : {};
  const hint = n.action ? { sub: `C-x ${n.action.key}: ${n.action.label.toLowerCase()}` } : {};
  return ui.toast({ key: `n${n.n}`, text: n.text, tone, ...hint, ...button });
}
